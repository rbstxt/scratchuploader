//! Background work: Scratch API calls, disk I/O, credential storage and archive building.
//! Everything here runs on a small tokio runtime and reports back through `Emit`; the UI thread
//! never blocks on network, keychain or filesystem calls.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rune::credentials::Credentials;
use scapi::{
    CancelToken, DownloadedProject, MetadataPatch, Project, ProjectKind, ScapiError, ScratchClient,
    ScratchEndpoints,
};
use tokio::sync::{Mutex, Semaphore, mpsc};

use crate::archive::{self, ExportItem, RawCandidate};
use crate::model::{
    AccountIndex, AccountMeta, AuthKind, BulkAction, CacheFile, HistoryEntry, HistoryFile,
    PROJECT_KINDS, Settings,
};
use crate::store::{self, Store};

pub const CRED_SERVICE: &str = store::APP_ID;
const THUMB_MAX_W: u32 = 240;
const THUMB_MAX_H: u32 = 180;
/// Thumbnails fetched at once. Every request also goes through scapi's shared rate limiter
/// (200 a second), so these numbers only bound how much work is queued.
const THUMB_CONCURRENCY: usize = 32;
/// Projects downloaded at once during a ZIP export.
const EXPORT_CONCURRENCY: usize = 12;
/// Projects changed at once in a bulk share, unshare, trash, restore or delete.
const BULK_CONCURRENCY: usize = 8;

pub type Emit = Arc<dyn Fn(AppEvent) + Send + Sync>;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginErrorKind {
    InvalidCredentials,
    SessionInvalid,
    Blocked,
    Network,
    Store,
    Unknown,
}

impl LoginErrorKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::InvalidCredentials => "login.error.invalid_credentials",
            Self::SessionInvalid => "login.error.session_invalid",
            Self::Blocked => "login.error.blocked",
            Self::Network => "login.error.network",
            Self::Store => "login.error.store",
            Self::Unknown => "login.error.unknown",
        }
    }
}

#[derive(Clone)]
pub struct BootAccount {
    pub meta: AccountMeta,
    pub session_id: Option<String>,
    pub credential_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadTarget {
    New,
    Update(u64),
}

/// Identifies one queued download or upload, so progress and cancels reach the right entry.
pub type JobId = u64;

#[derive(Clone, Debug)]
pub struct UploadJob {
    pub title: String,
    pub bytes: Arc<[u8]>,
    pub target: UploadTarget,
}

#[derive(Clone, Debug)]
pub struct UploadResult {
    pub title: String,
    pub target: UploadTarget,
    pub project_id: Option<u64>,
    /// Kept typed so the dialog can explain the failure in the user's language.
    pub error: Option<ScapiError>,
    pub auth: bool,
}

/// Events delivered to the UI thread through `AppHandle::update`.
pub enum AppEvent {
    Bootstrapped {
        settings: Settings,
        history: HistoryFile,
        accounts: Vec<BootAccount>,
        active: Option<String>,
        cache: Option<CacheFile>,
    },
    LoginOk {
        username: String,
        user_id: u64,
        auth: AuthKind,
        session_id: String,
    },
    LoginFailed {
        kind: LoginErrorKind,
        detail: String,
    },
    CacheLoaded {
        username: String,
        cache: CacheFile,
    },
    ProjectsLoaded {
        username: String,
        tabs: BTreeMap<ProjectKind, Vec<Project>>,
        fetched_at: String,
    },
    ProjectsFailed {
        username: String,
        auth: bool,
        message: String,
    },
    Thumbnail {
        id: u64,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    ThumbnailFailed {
        id: u64,
    },
    /// A queued download or upload moved on: `done` of `total`, now on `title`.
    JobProgress {
        job: JobId,
        done: usize,
        total: usize,
        title: String,
    },
    /// An upload is waiting out Scratch's limit on creating projects for `secs` seconds.
    JobWaiting {
        job: JobId,
        secs: u64,
    },
    /// A download stopped because it was cancelled; nothing was written.
    JobCancelled {
        job: JobId,
    },
    ExportFinished {
        job: JobId,
        path: String,
        ok: usize,
        failed: Vec<(u64, String, String)>,
        /// Costumes and sounds that projects name but Scratch doesn't have.
        missing: usize,
        history: HistoryFile,
    },
    ExportFailed {
        job: JobId,
        message: String,
    },
    SingleDownloadFinished {
        job: JobId,
        path: String,
        /// How many costumes and sounds Scratch doesn't have, or why the download failed.
        result: Result<usize, String>,
        history: HistoryFile,
    },
    /// The projects asked for by link or id, as far as they could be found.
    ProjectsFound {
        request: u64,
        found: Vec<Project>,
        not_found: Vec<u64>,
        error: Option<String>,
    },
    BulkProgress {
        username: String,
        action: BulkAction,
        done: usize,
        total: usize,
    },
    BulkFinished {
        username: String,
        action: BulkAction,
        succeeded: Vec<u64>,
        failed: Vec<(u64, String)>,
        auth: bool,
    },
    UploadPrepared {
        request_id: u64,
        candidates: Vec<RawCandidate>,
    },
    UploadFinished {
        job: JobId,
        results: Vec<UploadResult>,
        auth_failed: bool,
    },
    EditMetadataFinished {
        project_id: u64,
        result: Result<(), String>,
    },
    CredentialDeleted {
        username: String,
        result: Result<(), String>,
    },
}

enum PersistCmd {
    Settings(Settings),
    Accounts(AccountIndex),
}

#[derive(Clone)]
pub struct Backend {
    rt: Arc<tokio::runtime::Runtime>,
    pub store: Store,
    pub creds: Credentials,
    pub emit: Emit,
    history_lock: Arc<Mutex<()>>,
    persist_tx: mpsc::UnboundedSender<PersistCmd>,
    /// Cancel flags for the downloads and uploads that are running now.
    cancels: Arc<std::sync::Mutex<HashMap<JobId, CancelToken>>>,
}

impl Backend {
    pub fn new(store: Store, creds: Credentials, emit: Emit) -> Self {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("scratchuploader-net")
                .enable_all()
                .build()
                .expect("failed to start the background network runtime"),
        );
        let (persist_tx, mut persist_rx) = mpsc::unbounded_channel::<PersistCmd>();
        let persist_store = store.clone();
        rt.spawn(async move {
            while let Some(cmd) = persist_rx.recv().await {
                let store = persist_store.clone();
                let outcome = tokio::task::spawn_blocking(move || match cmd {
                    PersistCmd::Settings(settings) => store.save_settings(&settings),
                    PersistCmd::Accounts(index) => store.save_accounts(&index),
                })
                .await;
                match outcome {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => {
                        eprintln!("ScratchUploader: could not save state: {err}");
                    }
                    Err(err) => {
                        eprintln!("ScratchUploader: state save task failed: {err}");
                    }
                }
            }
        });
        Self {
            rt,
            store,
            creds,
            emit,
            history_lock: Arc::new(Mutex::new(())),
            persist_tx,
            cancels: Arc::default(),
        }
    }

    /// Non-persistent setup for headless tests and snapshots.
    pub fn memory(emit: Emit) -> Self {
        Self::new(Store::default(), Credentials::memory(), emit)
    }

    /// Real credential store and real per-user folders (headless runs get Rune's in-memory store).
    pub fn system(emit: Emit) -> Self {
        Self::new(Store::system(), Credentials::system(), emit)
    }

    fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.rt.spawn(fut);
    }

    /// Stops a running download or upload. A request already on the wire still finishes, so
    /// nothing on Scratch is left half-written.
    pub fn cancel_job(&self, job: JobId) {
        if let Some(token) = self.cancels.lock().ok().and_then(|m| m.get(&job).cloned()) {
            token.cancel();
        }
    }

    fn job_token(&self, job: JobId) -> CancelToken {
        let token = CancelToken::new();
        if let Ok(mut map) = self.cancels.lock() {
            map.insert(job, token.clone());
        }
        token
    }

    fn forget_job(&self, job: JobId) {
        if let Ok(mut map) = self.cancels.lock() {
            map.remove(&job);
        }
    }

    async fn current_history(&self) -> HistoryFile {
        let store = self.store.clone();
        let _guard = self.history_lock.lock().await;
        tokio::task::spawn_blocking(move || store.load_history())
            .await
            .unwrap_or_default()
    }

    fn send(&self, event: AppEvent) {
        (self.emit)(event);
    }

    // ------------------------------------------------------------------ boot / accounts

    pub fn spawn_bootstrap(&self) {
        let back = self.clone();
        self.spawn(async move {
            let store = back.store.clone();
            let creds = back.creds.clone();
            let loaded = tokio::task::spawn_blocking(move || {
                let settings = store.load_settings();
                let index = store.load_accounts();
                let history = store.load_history();
                let mut accounts = Vec::with_capacity(index.accounts.len());
                for meta in &index.accounts {
                    let key = store::user_key(&meta.username);
                    let (session_id, credential_error) =
                        match creds.read_account(CRED_SERVICE, &key) {
                            Ok(Some(cred)) => (
                                Some(
                                    String::from_utf8_lossy(cred.secret())
                                        .trim()
                                        .trim_matches('"')
                                        .to_string(),
                                ),
                                None,
                            ),
                            Ok(None) => (None, None),
                            Err(err) => (None, Some(err.to_string())),
                        };
                    accounts.push(BootAccount {
                        meta: meta.clone(),
                        session_id: session_id.filter(|s| !s.is_empty()),
                        credential_error,
                    });
                }
                let active = index
                    .active
                    .clone()
                    .filter(|name| {
                        accounts
                            .iter()
                            .any(|a| a.meta.username.eq_ignore_ascii_case(name))
                    })
                    .or_else(|| accounts.first().map(|a| a.meta.username.clone()));
                let cache = active.as_deref().and_then(|u| store.load_cache(u));
                (settings, history, accounts, active, cache)
            })
            .await;
            let (settings, history, accounts, active, cache) = match loaded {
                Ok(loaded) => loaded,
                Err(_) => (
                    Settings::default(),
                    HistoryFile::default(),
                    Vec::new(),
                    None,
                    None,
                ),
            };
            back.send(AppEvent::Bootstrapped {
                settings,
                history,
                accounts,
                active,
                cache,
            });
        });
    }

    pub fn spawn_save_settings(&self, settings: Settings) {
        let _ = self.persist_tx.send(PersistCmd::Settings(settings));
    }

    pub fn spawn_save_accounts(&self, index: AccountIndex) {
        let _ = self.persist_tx.send(PersistCmd::Accounts(index));
    }

    pub fn spawn_remove_credential(&self, username: String) {
        let back = self.clone();
        self.spawn(async move {
            let creds = back.creds.clone();
            let key = store::user_key(&username);
            let result = tokio::task::spawn_blocking(move || {
                creds
                    .delete_account(CRED_SERVICE, &key)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("credential task failed: {e}")));
            back.send(AppEvent::CredentialDeleted { username, result });
        });
    }

    pub fn spawn_logout_remote(&self, session_id: String) {
        self.spawn(async move {
            if let Ok(client) =
                ScratchClient::from_session(&session_id, ScratchEndpoints::default())
            {
                let _ = client.logout().await;
            }
        });
    }

    // ------------------------------------------------------------------ login

    pub fn spawn_login_password(&self, username: String, password: String) {
        let back = self.clone();
        self.spawn(async move {
            let username = username.trim().to_string();
            let result = ScratchClient::login(&username, &password).await;
            back.finish_login(result, AuthKind::Password, &username)
                .await;
        });
    }

    pub fn spawn_login_session(&self, session_id: String) {
        let back = self.clone();
        self.spawn(async move {
            let session_id = session_id.trim().trim_matches('"').to_string();
            let result = ScratchClient::with_session_id_info(&session_id).await;
            back.finish_login(result, AuthKind::Session, "").await;
        });
    }

    async fn finish_login(
        &self,
        result: scapi::Result<scapi::AccountSession>,
        auth: AuthKind,
        fallback_name: &str,
    ) {
        match result {
            Ok(session) => {
                let username = if session.info.username.trim().is_empty() {
                    fallback_name.to_string()
                } else {
                    session.info.username.clone()
                };
                let key = store::user_key(&username);
                let creds = self.creds.clone();
                let secret = session.session_id.clone().into_bytes();
                let stored = tokio::task::spawn_blocking(move || {
                    creds
                        .write_account(CRED_SERVICE, &key, &secret)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                match stored {
                    Ok(()) => self.send(AppEvent::LoginOk {
                        username,
                        user_id: session.info.user_id,
                        auth,
                        session_id: session.session_id,
                    }),
                    Err(err) => self.send(AppEvent::LoginFailed {
                        kind: LoginErrorKind::Store,
                        detail: err,
                    }),
                }
            }
            Err(err) => {
                let kind = classify_login_error(&err);
                self.send(AppEvent::LoginFailed {
                    kind,
                    detail: err.to_string(),
                });
            }
        }
    }

    // ------------------------------------------------------------------ projects

    pub fn spawn_load_cache(&self, username: String) {
        let back = self.clone();
        self.spawn(async move {
            let store = back.store.clone();
            let name = username.clone();
            let cache = tokio::task::spawn_blocking(move || store.load_cache(&name))
                .await
                .ok()
                .flatten();
            if let Some(cache) = cache {
                back.send(AppEvent::CacheLoaded { username, cache });
            }
        });
    }

    pub fn spawn_fetch_projects(&self, username: String, session_id: String) {
        let back = self.clone();
        self.spawn(async move {
            let client = match ScratchClient::from_session(&session_id, ScratchEndpoints::default())
            {
                Ok(c) => c,
                Err(err) => {
                    back.send(AppEvent::ProjectsFailed {
                        username,
                        auth: false,
                        message: err.to_string(),
                    });
                    return;
                }
            };
            let (all, shared, notshared, trashed) = tokio::join!(
                client.list_projects(ProjectKind::All),
                client.list_projects(ProjectKind::Shared),
                client.list_projects(ProjectKind::NotShared),
                client.list_projects(ProjectKind::Trashed),
            );
            let results = [all, shared, notshared, trashed];
            let mut tabs: BTreeMap<ProjectKind, Vec<Project>> = BTreeMap::new();
            let mut first_error: Option<ScapiError> = None;
            for (kind, res) in PROJECT_KINDS.into_iter().zip(results) {
                match res {
                    Ok(list) => {
                        tabs.insert(kind, list);
                    }
                    Err(err) => pick_project_error(&mut first_error, err),
                }
            }
            if let Some(err) = first_error {
                // A 403 alone doesn't mean the session is gone; make sure before signing out.
                let err = client.check_auth_error(err).await;
                back.send(AppEvent::ProjectsFailed {
                    username,
                    auth: err.is_auth_error(),
                    message: err.to_string(),
                });
                return;
            }
            let fetched_at = crate::model::now_iso();
            let store = back.store.clone();
            let (u, fa, tabs_for_disk) = (username.clone(), fetched_at.clone(), tabs.clone());
            let _ = tokio::task::spawn_blocking(move || store.save_cache(&u, &fa, &tabs_for_disk))
                .await;
            back.send(AppEvent::ProjectsLoaded {
                username,
                tabs,
                fetched_at,
            });
        });
    }

    /// Fetch thumbnails for `ids`, using the disk cache first. Duplicate ids are ignored.
    pub fn spawn_thumbnails(&self, session_id: String, ids: Vec<u64>) {
        let back = self.clone();
        self.spawn(async move {
            let client = ScratchClient::from_session(&session_id, ScratchEndpoints::default()).ok();
            let sem = Arc::new(Semaphore::new(THUMB_CONCURRENCY));
            let mut seen = std::collections::HashSet::new();
            for id in ids {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(path) = back.store.thumb_path(id) {
                    // A cached file is served without touching the network.
                    if let Ok(png) = tokio::fs::read(&path).await {
                        if !png.is_empty() {
                            if let Some((width, height, rgba)) =
                                decode_thumbnail_blocking(png).await
                            {
                                back.send(AppEvent::Thumbnail {
                                    id,
                                    width,
                                    height,
                                    rgba,
                                });
                                continue;
                            }
                            // Corrupt cache entry: drop it and try the network below.
                            let _ = tokio::fs::remove_file(&path).await;
                        }
                    }
                }
                let Some(client) = client.clone() else {
                    back.send(AppEvent::ThumbnailFailed { id });
                    continue;
                };
                let back = back.clone();
                let sem = sem.clone();
                tokio::spawn(async move {
                    let permit = match sem.acquire_owned().await {
                        Ok(permit) => permit,
                        Err(_) => {
                            back.send(AppEvent::ThumbnailFailed { id });
                            return;
                        }
                    };
                    match client.fetch_thumbnail(id).await {
                        Ok(png) if !png.is_empty() => {
                            let store = back.store.clone();
                            let png_for_disk = png.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                store.write_thumb(id, &png_for_disk)
                            })
                            .await;
                            match decode_thumbnail_blocking(png).await {
                                Some((width, height, rgba)) => back.send(AppEvent::Thumbnail {
                                    id,
                                    width,
                                    height,
                                    rgba,
                                }),
                                None => back.send(AppEvent::ThumbnailFailed { id }),
                            }
                        }
                        _ => back.send(AppEvent::ThumbnailFailed { id }),
                    }
                    drop(permit);
                });
            }
        });
    }

    // ------------------------------------------------------------------ export / download

    pub fn spawn_export_zip(
        &self,
        job: JobId,
        username: String,
        session_id: String,
        projects: Vec<Project>,
        path: PathBuf,
    ) {
        let back = self.clone();
        let cancel = self.job_token(job);
        self.spawn(async move {
            back.run_export_zip(job, &cancel, username, session_id, projects, path)
                .await;
            back.forget_job(job);
        });
    }

    async fn run_export_zip(
        &self,
        job: JobId,
        cancel: &CancelToken,
        username: String,
        session_id: String,
        projects: Vec<Project>,
        path: PathBuf,
    ) {
        let back = self;
        let client = match ScratchClient::from_session(&session_id, ScratchEndpoints::default()) {
            Ok(c) => c,
            Err(err) => {
                back.send(AppEvent::ExportFailed {
                    job,
                    message: err.to_string(),
                });
                return;
            }
        };
        let total = projects.len();
        back.send(AppEvent::JobProgress {
            job,
            done: 0,
            total,
            title: String::new(),
        });
        // Projects download side by side and share one asset cache, so a costume several
        // projects use is fetched once. Results go back in the order they were picked.
        let client = client.with_asset_cache(scapi::AssetCache::default());
        let download = async {
            let sem = Arc::new(Semaphore::new(EXPORT_CONCURRENCY));
            let mut set = tokio::task::JoinSet::new();
            for (index, p) in projects.into_iter().enumerate() {
                let client = client.clone();
                let sem = sem.clone();
                set.spawn(async move {
                    let _permit = sem.acquire_owned().await;
                    let result = client.download_project(p.id).await;
                    (index, p, result)
                });
            }
            let mut finished: Vec<(usize, Project, scapi::Result<DownloadedProject>)> =
                Vec::with_capacity(total);
            while let Some(joined) = set.join_next().await {
                let Ok(entry) = joined else { continue };
                back.send(AppEvent::JobProgress {
                    job,
                    done: finished.len() + 1,
                    total,
                    title: entry.1.title.clone(),
                });
                finished.push(entry);
            }
            finished
        };
        // Cancelling drops the JoinSet, which stops every download still running.
        let Some(mut finished) = cancel.run(download).await else {
            back.send(AppEvent::JobCancelled { job });
            return;
        };
        finished.sort_by_key(|(index, _, _)| *index);
        let mut items: Vec<ExportItem> = Vec::with_capacity(total);
        let mut failed: Vec<(u64, String, String)> = Vec::new();
        let mut missing = 0;
        for (_, p, result) in finished {
            match result {
                Ok(project) => {
                    missing += project.missing.len();
                    items.push(ExportItem {
                        id: p.id,
                        title: p.title.clone(),
                        shared: p.is_shared(),
                        trashed: p.trashed,
                        format: project.format,
                        bytes: project.bytes,
                    });
                }
                Err(err) => failed.push((p.id, p.title.clone(), err.to_string())),
            }
        }
        if items.is_empty() {
            let message = failed
                .first()
                .map(|(_, _, e)| e.clone())
                .unwrap_or_else(|| "no projects to export".to_string());
            back.send(AppEvent::ExportFailed { job, message });
            return;
        }
        let exported_at = crate::model::now_iso();
        let account = username.clone();
        let ids: Vec<u64> = items.iter().map(|i| i.id).collect();
        let titles: Vec<String> = items.iter().map(|i| i.title.clone()).collect();
        let ok = items.len();
        let zip_bytes = match tokio::task::spawn_blocking(move || {
            archive::build_export_zip(&items, &account, &exported_at)
        })
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(message)) => {
                back.send(AppEvent::ExportFailed { job, message });
                return;
            }
            Err(e) => {
                back.send(AppEvent::ExportFailed {
                    job,
                    message: e.to_string(),
                });
                return;
            }
        };
        // Last chance to stop: once the file is being written it is finished, not left half done.
        if cancel.is_cancelled() {
            back.send(AppEvent::JobCancelled { job });
            return;
        }
        let path_for_write = path.clone();
        let write =
            tokio::task::spawn_blocking(move || write_bytes_atomic(&path_for_write, &zip_bytes))
                .await;
        match write {
            Ok(Ok(())) => {}
            Ok(Err(message)) => {
                back.send(AppEvent::ExportFailed { job, message });
                return;
            }
            Err(e) => {
                back.send(AppEvent::ExportFailed {
                    job,
                    message: e.to_string(),
                });
                return;
            }
        }
        let now = crate::model::now_ms();
        let entry = HistoryEntry {
            id: format!("{now}-zip-{ok}"),
            time: crate::model::now_iso(),
            path: path.display().to_string(),
            account: username,
            kind: "zip".to_string(),
            count: ok,
            project_ids: ids,
            titles,
        };
        let store = back.store.clone();
        let history = {
            let _guard = back.history_lock.lock().await;
            tokio::task::spawn_blocking(move || store.append_history(entry))
                .await
                .unwrap_or_default()
        };
        back.send(AppEvent::ExportFinished {
            job,
            path: path.display().to_string(),
            ok,
            failed,
            missing,
            history,
        });
    }

    pub fn spawn_download_single(
        &self,
        job: JobId,
        username: String,
        session_id: String,
        project: Project,
        path: PathBuf,
    ) {
        let back = self.clone();
        let cancel = self.job_token(job);
        self.spawn(async move {
            back.send(AppEvent::JobProgress {
                job,
                done: 0,
                total: 1,
                title: project.title.clone(),
            });
            let result = match ScratchClient::from_session(&session_id, ScratchEndpoints::default())
            {
                Ok(client) => match cancel.run(client.download_project(project.id)).await {
                    None => {
                        back.forget_job(job);
                        back.send(AppEvent::JobCancelled { job });
                        return;
                    }
                    Some(Ok(file)) => {
                        let picked = path.clone();
                        tokio::task::spawn_blocking(move || {
                            let path = archive::path_for_format(&picked, file.format);
                            write_bytes_atomic(&path, &file.bytes)?;
                            Ok((path, file.missing.len()))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    }
                    Some(Err(err)) => Err(err.to_string()),
                },
                Err(err) => Err(err.to_string()),
            };
            back.forget_job(job);
            match result {
                Ok((path, missing)) => {
                    let now = crate::model::now_ms();
                    let entry = HistoryEntry {
                        id: format!("{now}-single-{}", project.id),
                        time: crate::model::now_iso(),
                        path: path.display().to_string(),
                        account: username,
                        kind: "single".to_string(),
                        count: 1,
                        project_ids: vec![project.id],
                        titles: vec![project.title.clone()],
                    };
                    let store = back.store.clone();
                    let history = {
                        let _guard = back.history_lock.lock().await;
                        tokio::task::spawn_blocking(move || store.append_history(entry))
                            .await
                            .unwrap_or_default()
                    };
                    back.send(AppEvent::SingleDownloadFinished {
                        job,
                        path: path.display().to_string(),
                        result: Ok(missing),
                        history,
                    });
                }
                Err(error) => {
                    let history = back.current_history().await;
                    back.send(AppEvent::SingleDownloadFinished {
                        job,
                        path: path.display().to_string(),
                        result: Err(error),
                        history,
                    });
                }
            }
        });
    }

    /// Looks up projects that aren't in the account's lists, for saving them by link or id.
    pub fn spawn_find_projects(&self, request: u64, session_id: String, ids: Vec<u64>) {
        let back = self.clone();
        self.spawn(async move {
            let (mut found, mut not_found, mut error) = (Vec::new(), Vec::new(), None);
            match ScratchClient::from_session(&session_id, ScratchEndpoints::default()) {
                Ok(client) => {
                    let lookups: Vec<_> = ids
                        .into_iter()
                        .map(|id| {
                            let client = client.clone();
                            (
                                id,
                                tokio::spawn(async move { client.fetch_project(id).await }),
                            )
                        })
                        .collect();
                    for (id, lookup) in lookups {
                        match lookup.await {
                            Ok(Ok(project)) => found.push(project),
                            Ok(Err(ScapiError::NotFound(_))) => not_found.push(id),
                            Ok(Err(err)) => error = Some(err.to_string()),
                            Err(err) => error = Some(err.to_string()),
                        }
                    }
                }
                Err(err) => error = Some(err.to_string()),
            }
            back.send(AppEvent::ProjectsFound {
                request,
                found,
                not_found,
                error,
            });
        });
    }

    // ------------------------------------------------------------------ bulk actions

    pub fn spawn_bulk(
        &self,
        username: String,
        session_id: String,
        action: BulkAction,
        ids: Vec<u64>,
    ) {
        let back = self.clone();
        self.spawn(async move {
            let total = ids.len();
            let client = match ScratchClient::from_session(&session_id, ScratchEndpoints::default())
            {
                Ok(c) => c,
                Err(err) => {
                    let failed = ids.into_iter().map(|id| (id, err.to_string())).collect();
                    back.send(AppEvent::BulkProgress {
                        username: username.clone(),
                        action,
                        done: total,
                        total,
                    });
                    back.send(AppEvent::BulkFinished {
                        username,
                        action,
                        succeeded: Vec::new(),
                        failed,
                        auth: false,
                    });
                    return;
                }
            };
            let mut succeeded = Vec::new();
            let mut failed = Vec::new();
            let mut refused: Option<ScapiError> = None;
            back.send(AppEvent::BulkProgress {
                username: username.clone(),
                action,
                done: 0,
                total,
            });
            // A few changes run side by side; scapi's shared limiter paces them and backs off
            // together if Scratch answers 429.
            let sem = Arc::new(Semaphore::new(BULK_CONCURRENCY));
            let mut set = tokio::task::JoinSet::new();
            for id in ids {
                let client = client.clone();
                let sem = sem.clone();
                set.spawn(async move {
                    let _permit = sem.acquire_owned().await;
                    let res: scapi::Result<()> = match action {
                        BulkAction::Share => client.set_shared(id, true).await,
                        BulkAction::Unshare => client.set_shared(id, false).await,
                        BulkAction::Trash => client.set_trashed(id, true).await,
                        BulkAction::Restore => client.restore_project(id).await,
                        BulkAction::DeleteForever => client.delete_project_forever(id).await,
                    };
                    (id, res)
                });
            }
            let mut done = 0;
            while let Some(joined) = set.join_next().await {
                let Ok((id, res)) = joined else { continue };
                match res {
                    Ok(()) => succeeded.push(id),
                    Err(err) => {
                        failed.push((id, err.to_string()));
                        if err.is_auth_error() || matches!(err, ScapiError::Forbidden(_)) {
                            refused = Some(err);
                        }
                    }
                }
                done += 1;
                back.send(AppEvent::BulkProgress {
                    username: username.clone(),
                    action,
                    done,
                    total,
                });
            }
            // Ask Scratch once whether a refusal means the session is gone.
            let auth = match refused {
                Some(err) => client.check_auth_error(err).await.is_auth_error(),
                None => false,
            };
            back.send(AppEvent::BulkProgress {
                username: username.clone(),
                action,
                done: total,
                total,
            });
            back.send(AppEvent::BulkFinished {
                username,
                action,
                succeeded,
                failed,
                auth,
            });
        });
    }

    // ------------------------------------------------------------------ upload

    pub fn spawn_prepare_upload(&self, request_id: u64, paths: Vec<PathBuf>) {
        let back = self.clone();
        self.spawn(async move {
            let candidates = tokio::task::spawn_blocking(move || read_import_paths(&paths))
                .await
                .unwrap_or_default();
            back.send(AppEvent::UploadPrepared {
                request_id,
                candidates,
            });
        });
    }

    /// Sends files to Scratch one after another. New projects go through scapi's create pacing,
    /// which spaces them out and waits when Scratch answers 429; each wait is reported so the
    /// queue can show it. Cancelling skips the files not yet sent; one already on its way
    /// finishes so Scratch never keeps half a project.
    pub fn spawn_upload(
        &self,
        job: JobId,
        _username: String,
        session_id: String,
        jobs: Vec<UploadJob>,
    ) {
        let back = self.clone();
        let cancel = self.job_token(job);
        self.spawn(async move {
            let total = jobs.len();
            let client = match ScratchClient::from_session(&session_id, ScratchEndpoints::default())
            {
                Ok(c) => c,
                Err(err) => {
                    let results = jobs
                        .into_iter()
                        .map(|j| UploadResult {
                            title: j.title,
                            target: j.target,
                            project_id: None,
                            error: Some(err.clone()),
                            auth: err.is_auth_error(),
                        })
                        .collect();
                    back.forget_job(job);
                    back.send(AppEvent::UploadFinished {
                        job,
                        results,
                        auth_failed: false,
                    });
                    return;
                }
            };
            let waiter = back.clone();
            let on_wait = move |wait: Duration| {
                waiter.send(AppEvent::JobWaiting {
                    job,
                    secs: wait.as_secs_f64().ceil() as u64,
                });
            };
            let mut results = Vec::with_capacity(total);
            // Set once nothing more can go through: the session is gone, or Scratch is still
            // refusing after every wait. The rest is reported with the same reason.
            let mut stopped: Option<ScapiError> = None;
            for (i, item) in jobs.into_iter().enumerate() {
                back.send(AppEvent::JobProgress {
                    job,
                    done: i,
                    total,
                    title: item.title.clone(),
                });
                let skip = if cancel.is_cancelled() {
                    Some(ScapiError::Cancelled)
                } else {
                    stopped.clone()
                };
                if let Some(err) = skip {
                    let auth = err.is_auth_error();
                    results.push(UploadResult {
                        title: item.title,
                        target: item.target,
                        project_id: None,
                        error: Some(err),
                        auth,
                    });
                    continue;
                }
                let res: scapi::Result<u64> = match item.target {
                    UploadTarget::New => {
                        client
                            .create_project_with(&item.title, &item.bytes, &cancel, &on_wait)
                            .await
                    }
                    UploadTarget::Update(id) => client
                        .upload_project_with(id, &item.bytes, &cancel)
                        .await
                        .map(|()| id),
                };
                match res {
                    Ok(project_id) => results.push(UploadResult {
                        title: item.title,
                        target: item.target,
                        project_id: Some(project_id),
                        error: None,
                        auth: false,
                    }),
                    Err(err) => {
                        // Scratch answers "too fast" and "signed out" with the same 403, so
                        // only call it a lost session once `/session/` agrees.
                        let err = client.check_auth_error(err).await;
                        let is_auth = err.is_auth_error();
                        if is_auth || matches!(err, ScapiError::RateLimited(_)) {
                            stopped = Some(err.clone());
                        }
                        results.push(UploadResult {
                            title: item.title,
                            target: item.target,
                            project_id: None,
                            error: Some(err),
                            auth: is_auth,
                        });
                    }
                }
            }
            back.forget_job(job);
            back.send(AppEvent::JobProgress {
                job,
                done: total,
                total,
                title: String::new(),
            });
            back.send(AppEvent::UploadFinished {
                job,
                results,
                auth_failed: stopped.is_some_and(|err| err.is_auth_error()),
            });
        });
    }

    // ------------------------------------------------------------------ metadata edit

    pub fn spawn_edit_metadata(&self, session_id: String, project_id: u64, patch: MetadataPatch) {
        let back = self.clone();
        self.spawn(async move {
            let result = match ScratchClient::from_session(&session_id, ScratchEndpoints::default())
            {
                Ok(client) => client
                    .update_metadata(project_id, patch)
                    .await
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            back.send(AppEvent::EditMetadataFinished { project_id, result });
        });
    }
}

async fn decode_thumbnail_blocking(png: Vec<u8>) -> Option<(u32, u32, Vec<u8>)> {
    tokio::task::spawn_blocking(move || store::decode_thumbnail_png(&png, THUMB_MAX_W, THUMB_MAX_H))
        .await
        .ok()
        .and_then(|res| res.ok())
}

/// Keep the first error, unless a later one is an auth error (which the UI handles specially).
fn pick_project_error(first: &mut Option<ScapiError>, err: ScapiError) {
    if first
        .as_ref()
        .is_none_or(|existing| !existing.is_auth_error() && err.is_auth_error())
    {
        *first = Some(err);
    }
}

fn classify_login_error(err: &ScapiError) -> LoginErrorKind {
    match err {
        ScapiError::LoginFailed(msg) => {
            let lower = msg.to_lowercase();
            if lower.contains("captcha") || lower.contains("blocked") || lower.contains("banned") {
                LoginErrorKind::Blocked
            } else {
                LoginErrorKind::InvalidCredentials
            }
        }
        ScapiError::Unauthorized(_) => LoginErrorKind::InvalidCredentials,
        ScapiError::InvalidSession(_) => LoginErrorKind::SessionInvalid,
        ScapiError::Forbidden(_) => LoginErrorKind::Blocked,
        ScapiError::Network(_) => LoginErrorKind::Network,
        _ => LoginErrorKind::Unknown,
    }
}

fn read_import_paths(paths: &[PathBuf]) -> Vec<RawCandidate> {
    // Supported extensions only; skip anything else quietly.
    let mut supported: Vec<&PathBuf> = paths
        .iter()
        .filter(|p| {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_default();
            ext == "sb3" || ext == "zip"
        })
        .collect();
    supported.sort();
    supported.dedup();
    let mut all = Vec::new();
    for path in supported {
        if all.len() >= archive::MAX_IMPORT_CANDIDATES {
            break;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("import.sb3")
            .to_string();
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut cands = archive::parse_import_file(&name, &bytes);
                all.append(&mut cands);
            }
            Err(err) => {
                all.push(RawCandidate {
                    source_name: name.clone(),
                    title: name,
                    project_id: None,
                    from_meta: false,
                    size: 0,
                    bytes: None,
                    error: Some(format!("ファイルを読めません / cannot read file: {err}")),
                });
            }
        }
    }
    all.truncate(archive::MAX_IMPORT_CANDIDATES);
    all
}

fn tmp_sibling(path: &Path) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export");
    path.with_file_name(format!(".{name}.part-{pid}-{seq}"))
}

/// Write `bytes` to `path` via a sibling temp file and rename (works across platforms).
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
    }
    let tmp = tmp_sibling(path);
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", tmp.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_errors_are_classified() {
        assert_eq!(
            classify_login_error(&ScapiError::LoginFailed(
                "Incorrect username or password".into()
            )),
            LoginErrorKind::InvalidCredentials
        );
        assert_eq!(
            classify_login_error(&ScapiError::LoginFailed("captcha required".into())),
            LoginErrorKind::Blocked
        );
        assert_eq!(
            classify_login_error(&ScapiError::Forbidden("blocked".into())),
            LoginErrorKind::Blocked
        );
        assert_eq!(
            classify_login_error(&ScapiError::InvalidSession("bad".into())),
            LoginErrorKind::SessionInvalid
        );
        assert_eq!(
            classify_login_error(&ScapiError::Network("offline".into())),
            LoginErrorKind::Network
        );
        assert_eq!(
            classify_login_error(&ScapiError::Unauthorized("no".into())),
            LoginErrorKind::InvalidCredentials
        );
        assert_eq!(
            classify_login_error(&ScapiError::Http {
                status: 500,
                message: String::new()
            }),
            LoginErrorKind::Unknown
        );
    }

    #[test]
    fn atomic_write_replaces_existing_file_and_cleans_up() {
        let dir =
            std::env::temp_dir().join(format!("scratchuploader-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nested/out.zip");
        write_bytes_atomic(&path, b"first").unwrap();
        write_bytes_atomic(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".part-"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tiny_sb3(name: &str) -> Vec<u8> {
        use std::io::{Cursor, Write};
        use zip::write::SimpleFileOptions;
        use zip::{CompressionMethod, ZipWriter};
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        w.start_file("project.json", opts).unwrap();
        let json = format!(
            r#"{{"targets":[{{"isStage":true,"name":"Stage"}},{{"isStage":false,"name":"{name}"}}]}}"#
        );
        w.write_all(json.as_bytes()).unwrap();
        w.finish().unwrap().into_inner()
    }

    fn tiny_zip_of_sb3(name: &str, sb3: &[u8]) -> Vec<u8> {
        use std::io::{Cursor, Write};
        use zip::write::SimpleFileOptions;
        use zip::{CompressionMethod, ZipWriter};
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        w.start_file(name, opts).unwrap();
        w.write_all(sb3).unwrap();
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn read_import_paths_filters_dedups_and_reports_bad_files() {
        let dir = std::env::temp_dir().join(format!(
            "scratchuploader-imports-{}-{}",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sb3 = tiny_sb3("Circle");
        let bundle = tiny_zip_of_sb3("nested/Round.sb3", &sb3);
        std::fs::write(dir.join("B.SB3"), &sb3).unwrap();
        std::fs::write(dir.join("a.sb3"), &sb3).unwrap();
        std::fs::write(dir.join("bundle.zip"), &bundle).unwrap();
        std::fs::write(dir.join("notes.txt"), b"ignore me").unwrap();
        let paths = vec![
            dir.join("notes.txt"),
            dir.join("a.sb3"),
            dir.join("a.sb3"),
            dir.join("B.SB3"),
            dir.join("bundle.zip"),
            dir.join("missing.sb3"),
        ];
        let cands = read_import_paths(&paths);
        // a.sb3, B.SB3 and nested/Round.sb3 are valid; missing.sb3 fails with a message.
        assert_eq!(cands.len(), 4);
        let valid: Vec<&RawCandidate> = cands.iter().filter(|c| c.is_valid()).collect();
        assert_eq!(valid.len(), 3);
        let mut titles: Vec<&str> = valid.iter().map(|c| c.title.as_str()).collect();
        titles.sort_unstable();
        assert_eq!(titles, vec!["B", "Round", "a"]);
        let invalid: Vec<&RawCandidate> = cands.iter().filter(|c| !c.is_valid()).collect();
        assert_eq!(invalid.len(), 1);
        assert_eq!(invalid[0].source_name, "missing.sb3");
        assert!(invalid[0].error.as_deref().unwrap().contains("cannot read"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_error_prefers_auth_and_otherwise_keeps_first() {
        let mut first = None;
        pick_project_error(&mut first, ScapiError::Network("first".into()));
        pick_project_error(&mut first, ScapiError::Network("second".into()));
        assert!(matches!(first, Some(ScapiError::Network(ref m)) if m == "first"));
        pick_project_error(&mut first, ScapiError::InvalidSession("expired".into()));
        assert!(matches!(first, Some(ScapiError::InvalidSession(_))));
        pick_project_error(&mut first, ScapiError::Forbidden("later".into()));
        assert!(matches!(first, Some(ScapiError::InvalidSession(_))));
    }

    #[test]
    fn memory_bootstrap_emits_default_state() {
        let (tx, rx) = std::sync::mpsc::channel();
        let emit: Emit = Arc::new(move |event: AppEvent| {
            let _ = tx.send(event);
        });
        let backend = Backend::memory(emit);
        backend.spawn_bootstrap();
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("bootstrapped event");
        match event {
            AppEvent::Bootstrapped {
                settings,
                history,
                accounts,
                active,
                cache,
            } => {
                assert_eq!(settings, Settings::default());
                assert!(history.entries.is_empty());
                assert!(accounts.is_empty());
                assert_eq!(active, None);
                assert!(cache.is_none());
            }
            _ => panic!("unexpected event"),
        }
        // Let the spawned task finish and drop its clone of the runtime before the test does.
        std::thread::sleep(Duration::from_millis(50));
    }
}
