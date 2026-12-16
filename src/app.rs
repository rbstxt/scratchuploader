//! Application state, event handling and all state transitions for ScratchUploader.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::{
    AppHandle, ColorScheme, FileDialogOptions, Key, KeyEvent, Pixels, SecretInput, TextEdit, Tx,
};
use scapi::{MetadataPatch, ProjectFormat};

use crate::archive::{self, RawCandidate};
use crate::backend::{
    AppEvent, Backend, BootAccount, Emit, JobId, UploadJob, UploadResult, UploadTarget,
};
use crate::i18n::{t, tf};
use crate::model::{
    AccountIndex, AccountMeta, AuthKind, BulkAction, CacheFile, HistoryEntry, HistoryFile, Lang,
    PROJECT_KINDS, Project, ProjectKind, SORT_KEYS, Settings, SortKey, ThemePref, ViewMode,
    format_iso_short, parse_project_refs, visible_projects,
};
use crate::store;

const TOAST_DURATION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Boot,
    Login,
    Explorer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoginTab {
    #[default]
    Password,
    Session,
}

#[derive(Clone)]
pub struct AccountRuntime {
    pub meta: AccountMeta,
    pub session_id: Option<String>,
    pub needs_login: bool,
    pub credential_error: Option<String>,
}

pub enum Modal {
    Accounts,
    History,
    Settings,
    Confirm(ConfirmState),
    Upload(UploadState),
    Edit(EditState),
    FromUrl(FromUrlState),
}

pub struct ConfirmState {
    pub action: BulkAction,
    pub ids: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadPhase {
    Picking,
    Ready,
    /// Results of a finished upload, opened from the queue.
    Done,
}

pub struct UploadState {
    pub phase: UploadPhase,
    pub candidates: Vec<UploadCandidate>,
    pub results: Vec<UploadResult>,
    pub auth_failed: bool,
    pub error: Option<String>,
    pub preparing: bool,
    /// The last look before anything is sent to Scratch: what will be created and replaced.
    pub confirming: bool,
}

impl UploadState {
    pub fn picking() -> Self {
        Self {
            phase: UploadPhase::Picking,
            candidates: Vec::new(),
            results: Vec::new(),
            auth_failed: false,
            error: None,
            preparing: false,
            confirming: false,
        }
    }
}

pub struct UploadCandidate {
    pub source_name: String,
    pub title: String,
    pub project_id: Option<u64>,
    pub from_meta: bool,
    pub size: usize,
    pub bytes: Option<Arc<[u8]>>,
    pub error: Option<String>,
    pub selected: bool,
    pub target: UploadTarget,
}

pub struct EditState {
    pub project_id: u64,
    /// The title on Scratch when the dialog opened, to show what the save replaces.
    pub original_title: String,
    pub title: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    /// The last look before the new title is sent to Scratch.
    pub confirming: bool,
}

/// Saving projects by link or id, including other people's shared projects.
pub struct FromUrlState {
    pub input: TextEdit,
    /// The ids being looked up, in the order they were entered.
    pub ids: Vec<u64>,
    pub request: u64,
    pub busy: bool,
    pub error: Option<String>,
}

impl FromUrlState {
    pub fn new(text: &str) -> Self {
        Self {
            input: TextEdit::new(text.to_string()),
            ids: Vec::new(),
            request: 0,
            busy: false,
            error: None,
        }
    }
}

pub enum OpProgress {
    Bulk {
        action: BulkAction,
        done: usize,
        total: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Export,
    Single,
    Upload,
}

impl JobKind {
    pub fn is_upload(self) -> bool {
        self == JobKind::Upload
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Running,
    /// Waiting out Scratch's limit on creating projects, until this wall-clock time (ms).
    Waiting {
        until_ms: i64,
    },
    Cancelling,
    Done,
    Partial,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            JobStatus::Queued
                | JobStatus::Running
                | JobStatus::Waiting { .. }
                | JobStatus::Cancelling
        )
    }

    /// Started and not yet finished: the one job its lane is busy with.
    pub fn is_started(self) -> bool {
        self.is_active() && self != JobStatus::Queued
    }
}

pub enum JobPayload {
    Export {
        projects: Vec<Project>,
        path: PathBuf,
    },
    Single {
        project: Project,
        path: PathBuf,
    },
    Upload {
        items: Vec<UploadJob>,
    },
}

/// One download or upload in the queue at the bottom right. Downloads and uploads each run
/// one job at a time in the order they were added, side by side with each other.
pub struct Job {
    pub id: JobId,
    pub kind: JobKind,
    pub label: String,
    pub account: String,
    session: String,
    pub status: JobStatus,
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub summary: Option<String>,
    payload: Option<JobPayload>,
    /// What an upload sent, kept so its results can be opened and failed files sent again.
    pub sent: Vec<UploadJob>,
    pub results: Vec<UploadResult>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
}

pub struct State {
    pub backend: Backend,
    pub lang: Lang,
    pub theme_pref: ThemePref,
    pub booted: bool,
    pub phase: Phase,
    pub accounts: Vec<AccountRuntime>,
    pub active: Option<String>,
    pub settings: Settings,
    pub history: HistoryFile,
    pub login_gate: bool,
    pub login_tab: LoginTab,
    pub login_username: TextEdit,
    pub login_password: SecretInput,
    /// Whether the password field shows its characters (off again after each attempt).
    pub login_password_revealed: bool,
    pub login_session: TextEdit,
    pub login_busy: bool,
    pub login_error: Option<String>,
    pub pending_relogin: Option<String>,
    pub tab: ProjectKind,
    pub projects: BTreeMap<ProjectKind, Vec<Project>>,
    pub lists_loading: bool,
    pub lists_refreshing: bool,
    pub lists_error: Option<String>,
    pub lists_auth_error: bool,
    pub lists_offline: bool,
    pub live_loaded: bool,
    pub pending_reload: bool,
    pub fetched_at: Option<String>,
    pub manual_refresh: bool,
    pub query: TextEdit,
    pub sort: SortKey,
    pub sort_asc: bool,
    /// The in-app sort menu, on platforms without native pop-up menus.
    pub sort_menu_open: bool,
    /// Width of the project list area, for the number of grid columns.
    pub grid_w: f32,
    pub selection: HashSet<u64>,
    pub focused: Option<u64>,
    pub anchor: Option<u64>,
    pub thumbs: HashMap<u64, Pixels>,
    pub thumb_pending: HashSet<u64>,
    pub thumb_failed: HashSet<u64>,
    pub modal: Option<Modal>,
    pub op: Option<OpProgress>,
    pub jobs: Vec<Job>,
    pub next_job: JobId,
    pub jobs_open: bool,
    pub toast: Option<Toast>,
    pub toast_deadline: Option<Instant>,
    pub drop_hover: bool,
    pub upload_request_seq: u64,
    pub find_request_seq: u64,
    pub pending_upload_request: Option<u64>,
    pub remove_pending: Option<String>,
    pub edit_pending_title: Option<(u64, String)>,
}

impl State {
    /// Real application state, wired to the system store, credential store and background runtime.
    pub fn new(handle: AppHandle<State>) -> State {
        let emit: Emit = Arc::new(move |ev: AppEvent| {
            let handle = handle.clone();
            handle.update(move |s, tx| {
                s.handle_event(ev, tx);
            });
        });
        Self::empty(Backend::system(emit))
    }

    /// Headless state with an in-memory backend and no network/bootstrap activity.
    pub fn demo() -> State {
        let emit: Emit = Arc::new(|_ev: AppEvent| {});
        Self::empty(Backend::memory(emit))
    }

    fn empty(backend: Backend) -> State {
        State {
            backend,
            lang: Lang::default(),
            theme_pref: ThemePref::default(),
            booted: false,
            phase: Phase::Boot,
            accounts: Vec::new(),
            active: None,
            settings: Settings::default(),
            history: HistoryFile::default(),
            login_gate: false,
            login_tab: LoginTab::default(),
            login_username: TextEdit::new(String::new()),
            login_password: SecretInput::empty(),
            login_password_revealed: false,
            login_session: TextEdit::new(String::new()),
            login_busy: false,
            login_error: None,
            pending_relogin: None,
            tab: ProjectKind::All,
            projects: BTreeMap::new(),
            lists_loading: false,
            lists_refreshing: false,
            lists_error: None,
            lists_auth_error: false,
            lists_offline: false,
            live_loaded: false,
            pending_reload: false,
            fetched_at: None,
            manual_refresh: false,
            query: TextEdit::new(String::new()),
            sort: SortKey::default(),
            sort_asc: SortKey::default().default_asc(),
            sort_menu_open: false,
            grid_w: 0.0,
            selection: HashSet::new(),
            focused: None,
            anchor: None,
            thumbs: HashMap::new(),
            thumb_pending: HashSet::new(),
            thumb_failed: HashSet::new(),
            modal: None,
            op: None,
            jobs: Vec::new(),
            next_job: 1,
            jobs_open: false,
            toast: None,
            toast_deadline: None,
            drop_hover: false,
            upload_request_seq: 0,
            find_request_seq: 0,
            pending_upload_request: None,
            remove_pending: None,
            edit_pending_title: None,
        }
    }

    pub fn start_bootstrap(&mut self, _tx: &mut Tx) {
        self.backend.spawn_bootstrap();
    }

    // ------------------------------------------------------------------ helpers

    fn account_index(&self) -> AccountIndex {
        AccountIndex {
            accounts: self.accounts.iter().map(|a| a.meta.clone()).collect(),
            active: self.active.clone(),
        }
    }

    pub fn active_account(&self) -> Option<&AccountRuntime> {
        let active = self.active.as_deref()?;
        self.accounts
            .iter()
            .find(|a| a.meta.username.eq_ignore_ascii_case(active))
    }

    fn active_username(&self) -> Option<String> {
        let active = self.active.as_deref()?;
        Some(
            self.accounts
                .iter()
                .find(|a| a.meta.username.eq_ignore_ascii_case(active))
                .map(|a| a.meta.username.clone())
                .unwrap_or_else(|| active.to_string()),
        )
    }

    fn active_session(&self) -> Option<String> {
        let active = self.active.as_deref()?;
        self.accounts
            .iter()
            .find(|a| a.meta.username.eq_ignore_ascii_case(active))
            .and_then(|a| a.session_id.clone())
    }

    fn mark_active_needs_relogin(&mut self) {
        let Some(active) = self.active.clone() else {
            return;
        };
        if let Some(acc) = self
            .accounts
            .iter_mut()
            .find(|a| a.meta.username.eq_ignore_ascii_case(&active))
        {
            acc.needs_login = true;
            acc.session_id = None;
        }
    }

    fn push_toast(&mut self, text: String, kind: ToastKind, tx: &mut Tx) {
        self.toast = Some(Toast { text, kind });
        self.toast_deadline = Some(Instant::now() + TOAST_DURATION);
        tx.wake_after(TOAST_DURATION);
        tx.instant();
    }

    pub fn dismiss_toast(&mut self, tx: &mut Tx) {
        self.toast = None;
        self.toast_deadline = None;
        tx.instant();
    }

    fn prune_selection(&mut self) {
        let ids: HashSet<u64> = self.tab_projects().iter().map(|p| p.id).collect();
        self.selection.retain(|id| ids.contains(id));
        if self.focused.is_some_and(|id| !ids.contains(&id)) {
            self.focused = None;
        }
        if self.anchor.is_some_and(|id| !ids.contains(&id)) {
            self.anchor = None;
        }
    }

    pub fn ensure_thumbnails(&mut self) {
        if self.phase != Phase::Explorer {
            return;
        }
        let Some(session) = self.active_session() else {
            return;
        };
        let mut ids = Vec::new();
        for p in self.tab_projects() {
            if !self.thumbs.contains_key(&p.id)
                && !self.thumb_pending.contains(&p.id)
                && !self.thumb_failed.contains(&p.id)
            {
                ids.push(p.id);
            }
        }
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            self.thumb_pending.insert(*id);
        }
        self.backend.spawn_thumbnails(session, ids);
    }

    // ------------------------------------------------------------------ login

    pub fn login_set_tab(&mut self, tab: LoginTab) {
        self.login_tab = tab;
        self.login_error = None;
    }

    pub fn login_submit(&mut self, tx: &mut Tx) {
        if self.login_busy {
            return;
        }
        match self.login_tab {
            LoginTab::Password => {
                let username = self.login_username.text.trim().to_string();
                let password = self.login_password.expose_secret(|p| p.to_string());
                if username.is_empty() || password.trim().is_empty() {
                    self.login_error = Some("login.error.empty_credentials".to_string());
                    tx.instant();
                    return;
                }
                self.login_busy = true;
                self.login_error = None;
                self.backend.spawn_login_password(username, password);
            }
            LoginTab::Session => {
                let session = self.login_session.text.trim().trim_matches('"').to_string();
                if session.is_empty() {
                    self.login_error = Some("login.error.empty_session".to_string());
                    tx.instant();
                    return;
                }
                self.login_busy = true;
                self.login_error = None;
                self.backend.spawn_login_session(session);
            }
        }
        tx.instant();
    }

    pub fn login_back_to_gate(&mut self, tx: &mut Tx) {
        if !self.accounts.is_empty() && !self.login_busy {
            self.login_gate = true;
            self.login_error = None;
            self.pending_relogin = None;
            self.login_password = SecretInput::empty();
            self.login_password_revealed = false;
            tx.instant();
        }
    }

    pub fn gate_pick(&mut self, username: &str, tx: &mut Tx) {
        if self.login_busy {
            return;
        }
        let Some(account) = self
            .accounts
            .iter()
            .find(|a| a.meta.username.eq_ignore_ascii_case(username))
            .cloned()
        else {
            return;
        };
        if account.session_id.is_some() {
            self.modal = None;
            self.remove_pending = None;
            self.enter_account(&account.meta.username);
        } else {
            let canonical = account.meta.username.clone();
            self.modal = None;
            self.phase = Phase::Login;
            self.login_gate = false;
            self.login_tab = LoginTab::Password;
            self.login_username = TextEdit::new(canonical.clone());
            self.login_password = SecretInput::empty();
            self.login_session = TextEdit::new(String::new());
            self.login_busy = false;
            self.login_error = None;
            self.pending_relogin = Some(canonical);
        }
        tx.instant();
    }

    fn enter_account(&mut self, username: &str) {
        let Some(account) = self
            .accounts
            .iter()
            .find(|a| a.meta.username.eq_ignore_ascii_case(username))
            .cloned()
        else {
            return;
        };
        let Some(session) = account.session_id.clone() else {
            return;
        };
        let canonical = account.meta.username.clone();
        self.active = Some(canonical.clone());
        self.settings.last_account = Some(canonical.clone());
        self.phase = Phase::Explorer;
        self.login_gate = false;
        self.login_busy = false;
        self.login_error = None;
        self.pending_relogin = None;
        self.tab = ProjectKind::All;
        self.selection.clear();
        self.focused = None;
        self.anchor = None;
        self.projects.clear();
        self.fetched_at = None;
        self.lists_loading = true;
        self.lists_refreshing = false;
        self.lists_error = None;
        self.lists_auth_error = false;
        self.lists_offline = false;
        self.live_loaded = false;
        self.pending_reload = false;
        self.manual_refresh = false;
        self.thumbs.clear();
        self.thumb_pending.clear();
        self.thumb_failed.clear();
        self.edit_pending_title = None;
        self.backend
            .spawn_fetch_projects(canonical.clone(), session);
        self.backend.spawn_load_cache(canonical);
        let index = self.account_index();
        self.backend.spawn_save_accounts(index);
        self.backend.spawn_save_settings(self.settings.clone());
    }

    pub fn gate_add_account(&mut self, tx: &mut Tx) {
        self.phase = Phase::Login;
        self.login_gate = false;
        self.login_tab = LoginTab::Password;
        self.login_username = TextEdit::new(String::new());
        self.login_password = SecretInput::empty();
        self.login_session = TextEdit::new(String::new());
        self.login_busy = false;
        self.login_error = None;
        self.pending_relogin = None;
        self.modal = None;
        tx.instant();
    }

    pub fn relogin_active(&mut self, tx: &mut Tx) {
        let Some(username) = self.active_username() else {
            return;
        };
        self.modal = None;
        self.remove_pending = None;
        self.phase = Phase::Login;
        self.login_gate = false;
        self.login_tab = LoginTab::Password;
        self.login_username = TextEdit::new(username.clone());
        self.pending_relogin = Some(username);
        self.login_password = SecretInput::empty();
        self.login_session = TextEdit::new(String::new());
        self.login_busy = false;
        self.login_error = None;
        tx.instant();
    }

    // ------------------------------------------------------------------ accounts / settings

    pub fn set_lang(&mut self, lang: Lang, tx: &mut Tx) {
        self.lang = lang;
        self.settings.lang = lang;
        self.backend.spawn_save_settings(self.settings.clone());
        tx.instant();
    }

    pub fn set_theme(&mut self, pref: ThemePref, tx: &mut Tx) {
        self.theme_pref = pref;
        self.settings.theme = pref;
        self.backend.spawn_save_settings(self.settings.clone());
        tx.set_color_scheme(color_scheme_for(pref));
        tx.instant();
    }

    pub fn open_accounts(&mut self, tx: &mut Tx) {
        self.modal = Some(Modal::Accounts);
        self.remove_pending = None;
        tx.instant();
    }

    pub fn open_history(&mut self, tx: &mut Tx) {
        self.modal = Some(Modal::History);
        tx.instant();
    }

    pub fn open_settings(&mut self, tx: &mut Tx) {
        self.modal = Some(Modal::Settings);
        tx.instant();
    }

    pub fn close_modal(&mut self, tx: &mut Tx) {
        if matches!(self.modal, Some(Modal::Upload(_))) {
            self.pending_upload_request = None;
        }
        self.modal = None;
        self.remove_pending = None;
        tx.instant();
    }

    pub fn request_close_modal(&mut self, tx: &mut Tx) {
        match &self.modal {
            Some(Modal::Edit(edit)) if edit.busy => return,
            _ => {}
        }
        self.close_modal(tx);
    }

    pub fn account_ask_remove(&mut self, username: &str) {
        self.remove_pending = Some(username.to_string());
    }

    pub fn account_cancel_remove(&mut self) {
        self.remove_pending = None;
    }

    pub fn account_confirm_remove(&mut self, tx: &mut Tx) {
        let Some(username) = self.remove_pending.take() else {
            return;
        };
        if let Some(session) = self
            .accounts
            .iter()
            .find(|a| a.meta.username.eq_ignore_ascii_case(&username))
            .and_then(|a| a.session_id.clone())
        {
            self.backend.spawn_logout_remote(session);
        }
        self.backend.spawn_remove_credential(username);
        tx.instant();
    }

    pub fn add_account(&mut self, tx: &mut Tx) {
        self.modal = None;
        self.remove_pending = None;
        self.phase = Phase::Login;
        self.login_gate = false;
        self.login_tab = LoginTab::Password;
        self.login_username = TextEdit::new(String::new());
        self.login_password = SecretInput::empty();
        self.login_session = TextEdit::new(String::new());
        self.login_busy = false;
        self.login_error = None;
        self.pending_relogin = None;
        tx.instant();
    }

    // ------------------------------------------------------------------ tabs / selection / sort

    pub fn set_tab(&mut self, kind: ProjectKind, tx: &mut Tx) {
        self.tab = kind;
        self.selection.clear();
        self.focused = None;
        self.anchor = None;
        self.ensure_thumbnails();
        tx.instant();
    }

    pub fn refresh(&mut self, tx: &mut Tx) {
        self.request_lists_reload(tx, true);
    }

    fn request_lists_reload(&mut self, tx: &mut Tx, manual: bool) {
        let Some(username) = self.active_username() else {
            if manual {
                self.lists_auth_error = true;
                self.lists_error = None;
                self.lists_offline = false;
                self.lists_loading = false;
                self.lists_refreshing = false;
                self.manual_refresh = false;
                tx.instant();
            }
            return;
        };
        let Some(session) = self.active_session() else {
            if manual {
                self.mark_active_needs_relogin();
                self.lists_auth_error = true;
                self.lists_error = None;
                self.lists_offline = false;
                self.lists_loading = false;
                self.lists_refreshing = false;
                self.manual_refresh = false;
                tx.instant();
            }
            return;
        };
        if self.lists_refreshing || self.lists_loading {
            self.pending_reload = true;
            if manual {
                self.manual_refresh = true;
            }
            tx.instant();
            return;
        }
        self.pending_reload = false;
        self.lists_refreshing = true;
        self.manual_refresh = manual;
        self.lists_auth_error = false;
        self.lists_error = None;
        self.lists_offline = false;
        self.thumb_failed.clear();
        self.backend.spawn_fetch_projects(username, session);
        tx.instant();
    }

    /// A row click: plain selects only that row, Shift extends from the anchor, and
    /// Cmd (Ctrl off macOS) toggles the row, as in Finder and Explorer.
    pub fn click_project(&mut self, id: u64, tx: &mut Tx) {
        let mods = tx.mods();
        if mods.shift && self.anchor.is_some() {
            self.select_range_to(id);
            tx.instant();
            return;
        }
        if mods.cmd {
            self.toggle_project(id, tx);
            return;
        }
        self.selection.clear();
        self.selection.insert(id);
        self.focused = Some(id);
        self.anchor = Some(id);
        tx.instant();
    }

    /// Close the detail inspector, keeping whatever is ticked.
    pub fn close_detail(&mut self, tx: &mut Tx) {
        self.focused = None;
        tx.instant();
    }

    /// Replaces the selection with the visible rows between the anchor and `id`.
    fn select_range_to(&mut self, id: u64) {
        let ids: Vec<u64> = self.visible().iter().map(|p| p.id).collect();
        let Some(to) = ids.iter().position(|v| *v == id) else {
            return;
        };
        let from = self
            .anchor
            .and_then(|a| ids.iter().position(|v| *v == a))
            .unwrap_or(to);
        let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
        self.selection.clear();
        self.selection.extend(ids[lo..=hi].iter().copied());
        self.focused = Some(id);
        if self.anchor.is_none() {
            self.anchor = Some(id);
        }
    }

    /// Moves the focused row by `delta` (clamped to the list), or to the first / last row
    /// for `i32::MIN` / `i32::MAX`. With `extend` the selection grows from the anchor;
    /// otherwise the new row becomes the only selection.
    pub fn move_focus(&mut self, delta: i32, extend: bool, tx: &mut Tx) {
        let ids: Vec<u64> = self.visible().iter().map(|p| p.id).collect();
        if ids.is_empty() {
            return;
        }
        let last = ids.len() as i64 - 1;
        let current = self
            .focused
            .and_then(|f| ids.iter().position(|v| *v == f))
            .map(|i| i as i64);
        let next = match (delta, current) {
            (i32::MIN, _) => 0,
            (i32::MAX, _) => last,
            (d, Some(i)) => (i + d as i64).clamp(0, last),
            (d, None) => {
                if d < 0 {
                    last
                } else {
                    0
                }
            }
        };
        let id = ids[next as usize];
        if extend {
            if self.anchor.is_none() {
                self.anchor = self.focused.or(Some(id));
            }
            self.select_range_to(id);
        } else {
            self.selection.clear();
            self.selection.insert(id);
            self.focused = Some(id);
            self.anchor = Some(id);
        }
        tx.scroll_into_view_in("list-scroll", format!("project-{id}"));
        tx.instant();
    }

    /// Space on the focused row toggles whether it is in the selection.
    pub fn toggle_focused(&mut self, tx: &mut Tx) {
        if let Some(id) = self.focused {
            self.toggle_project(id, tx);
        }
    }

    pub fn toggle_project(&mut self, id: u64, tx: &mut Tx) {
        if self.selection.remove(&id) {
            // Keep focus on the row that was toggled off; the selection itself no longer has it.
        } else {
            self.selection.insert(id);
            self.focused = Some(id);
            self.anchor = Some(id);
        }
        tx.instant();
    }

    pub fn toggle_select_all(&mut self, tx: &mut Tx) {
        let vis_ids: Vec<u64> = self.visible().iter().map(|p| p.id).collect();
        if vis_ids.is_empty() {
            tx.instant();
            return;
        }
        let all_selected = vis_ids.iter().all(|id| self.selection.contains(id));
        if all_selected {
            self.selection.clear();
        } else {
            for id in &vis_ids {
                self.selection.insert(*id);
            }
            let first = vis_ids.first().copied();
            if self.focused.is_none() {
                self.focused = first;
            }
            self.anchor = first;
        }
        tx.instant();
    }

    pub fn clear_selection(&mut self, tx: &mut Tx) {
        self.selection.clear();
        self.focused = None;
        self.anchor = None;
        tx.instant();
    }

    pub fn cycle_sort(&mut self, tx: &mut Tx) {
        self.sort = self.sort.next();
        self.sort_asc = self.sort.default_asc();
        tx.instant();
    }

    pub fn toggle_sort_dir(&mut self, tx: &mut Tx) {
        self.sort_asc = !self.sort_asc;
        tx.instant();
    }

    /// Sort by `key`; picking the key already in use flips the direction, as a column header
    /// does.
    pub fn sort_by_column(&mut self, key: SortKey, tx: &mut Tx) {
        if self.sort == key {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort = key;
            self.sort_asc = key.default_asc();
        }
        tx.instant();
    }

    /// The sort dropdown: a native menu where the platform has one, the app's own otherwise.
    pub fn open_sort_menu(&mut self, tx: &mut Tx) {
        if rune::popup_menu_supported() {
            let menu = sort_menu(self.lang, self.sort, self.sort_asc);
            tx.popup_menu(menu, "sort-menu-btn", |s: &mut State, picked, tx| {
                if let Some(id) = picked {
                    s.pick_sort(id, tx);
                }
            });
        } else {
            self.sort_menu_open = !self.sort_menu_open;
            tx.instant();
        }
    }

    pub fn close_sort_menu(&mut self, tx: &mut Tx) {
        if self.sort_menu_open {
            self.sort_menu_open = false;
            tx.instant();
        }
    }

    /// Apply a sort menu item: `key:<key>` picks what to sort by (with its usual direction),
    /// `dir:asc` / `dir:desc` the direction.
    pub fn pick_sort(&mut self, id: &str, tx: &mut Tx) {
        match id {
            "dir:asc" => self.sort_asc = true,
            "dir:desc" => self.sort_asc = false,
            other => {
                if let Some(key) = other
                    .strip_prefix("key:")
                    .and_then(|k| SORT_KEYS.into_iter().find(|s| s.id() == k))
                    && key != self.sort
                {
                    self.sort = key;
                    self.sort_asc = key.default_asc();
                }
            }
        }
        self.sort_menu_open = false;
        tx.instant();
    }

    pub fn set_view(&mut self, view: ViewMode, tx: &mut Tx) {
        if self.settings.view != view {
            self.settings.view = view;
            self.backend.spawn_save_settings(self.settings.clone());
        }
        tx.instant();
    }

    /// Columns in the project grid for the list area's current width.
    pub fn grid_cols(&self) -> usize {
        grid_columns(self.grid_w)
    }

    pub fn set_grid_width(&mut self, w: f32, tx: &mut Tx) {
        if (self.grid_w - w).abs() >= 1.0 {
            self.grid_w = w;
            tx.instant();
        }
    }

    // ------------------------------------------------------------------ queries

    pub fn visible(&self) -> Vec<&Project> {
        visible_projects(
            self.tab_projects(),
            &self.query.text,
            self.sort,
            self.sort_asc,
        )
    }

    pub fn tab_projects(&self) -> &[Project] {
        self.projects
            .get(&self.tab)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn tab_count(&self, kind: ProjectKind) -> usize {
        self.projects.get(&kind).map(|v| v.len()).unwrap_or(0)
    }

    pub fn focused_project(&self) -> Option<&Project> {
        let id = self.focused?;
        self.visible().into_iter().find(|p| p.id == id)
    }

    pub fn op_busy(&self) -> bool {
        self.op.is_some()
    }

    pub fn find_project(&self, id: u64) -> Option<&Project> {
        for kind in PROJECT_KINDS {
            if let Some(p) = self
                .projects
                .get(&kind)
                .and_then(|list| list.iter().find(|p| p.id == id))
            {
                return Some(p);
            }
        }
        None
    }

    pub fn project_exists(&self, id: u64) -> bool {
        self.find_project(id).is_some()
    }

    pub fn selected_projects(&self) -> Vec<Project> {
        self.visible()
            .into_iter()
            .filter(|p| self.selection.contains(&p.id))
            .cloned()
            .collect()
    }

    pub fn upload_selected_count(&self) -> usize {
        match &self.modal {
            Some(Modal::Upload(up)) => up
                .candidates
                .iter()
                .filter(|c| c.selected && c.error.is_none() && c.bytes.is_some())
                .count(),
            _ => 0,
        }
    }

    pub fn title_exists(&self, title: &str, except_id: Option<u64>) -> bool {
        let needle = title.trim().to_lowercase();
        if needle.is_empty() {
            return false;
        }
        self.projects
            .values()
            .flatten()
            .any(|p| Some(p.id) != except_id && p.title.trim().to_lowercase() == needle)
    }

    pub fn op_text(&self, lang: Lang) -> Option<String> {
        match &self.op {
            None => None,
            Some(OpProgress::Bulk {
                action,
                done,
                total,
            }) => {
                let done = done.to_string();
                let total = total.to_string();
                Some(tf(
                    lang,
                    "bulk.progress",
                    &[
                        ("action", t(lang, action.label_key())),
                        ("done", done.as_str()),
                        ("total", total.as_str()),
                    ],
                ))
            }
        }
    }

    /// The status bar's idle text. A signed-out session is already explained in the list and
    /// the sidebar, so the bar keeps showing how fresh the cached list is.
    pub fn status_text(&self, lang: Lang) -> Option<String> {
        if self.lists_refreshing {
            return Some(t(lang, "status.refreshing").to_string());
        }
        if self.lists_loading && self.projects.is_empty() {
            return Some(t(lang, "status.loading").to_string());
        }
        if let Some(err) = &self.lists_error {
            return Some(err.clone());
        }
        if let Some(fetched) = &self.fetched_at {
            let time = format_iso_short(fetched);
            return Some(tf(lang, "status.updated", &[("time", time.as_str())]));
        }
        None
    }

    // ------------------------------------------------------------------ upload

    pub fn start_upload_dialog(&mut self, tx: &mut Tx) {
        if self.active_session().is_none() {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        self.modal = Some(Modal::Upload(UploadState::picking()));
        self.upload_pick_files(tx);
        tx.instant();
    }

    pub fn upload_pick_files(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: t(self.lang, "upload.choose_files").to_string(),
            filters: vec![(
                "Scratch (.sb3, .zip)".to_string(),
                vec!["sb3".to_string(), "zip".to_string()],
            )],
            ..Default::default()
        };
        tx.open_files(options, |s: &mut State, result, tx: &mut Tx| match result {
            Ok(Some(paths)) => {
                s.begin_upload_paths(paths, tx);
            }
            Ok(None) => {}
            Err(err) => {
                // The dialog's own error is for developers; people get a plain message.
                eprintln!("file dialog failed: {err}");
                let msg = t(s.lang, "error.file_dialog").to_string();
                if let Some(Modal::Upload(up)) = &mut s.modal {
                    up.error = Some(msg);
                    up.preparing = false;
                    tx.instant();
                } else {
                    s.push_toast(msg, ToastKind::Error, tx);
                }
            }
        });
    }

    pub fn files_dropped(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        if self.phase != Phase::Explorer {
            return;
        }
        let files: Vec<PathBuf> = paths
            .iter()
            .filter(|p| {
                if p.is_dir() {
                    return false;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_lowercase())
                    .unwrap_or_default();
                ext == "sb3" || ext == "zip"
            })
            .cloned()
            .collect();
        if files.is_empty() {
            let msg = t(self.lang, "drop.unsupported").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        if let Some(modal) = &self.modal {
            match modal {
                Modal::Upload(up) => {
                    if !matches!(up.phase, UploadPhase::Picking | UploadPhase::Ready) {
                        return;
                    }
                }
                _ => return,
            }
        }
        if self.active_session().is_none() {
            let msg = t(self.lang, "toast.session_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        if !matches!(self.modal, Some(Modal::Upload(_))) {
            self.modal = Some(Modal::Upload(UploadState::picking()));
        }
        self.begin_upload_paths(files, tx);
    }

    fn begin_upload_paths(&mut self, paths: Vec<PathBuf>, tx: &mut Tx) {
        self.upload_request_seq = self.upload_request_seq.wrapping_add(1);
        let seq = self.upload_request_seq;
        self.pending_upload_request = Some(seq);
        self.modal = Some(Modal::Upload(UploadState {
            phase: UploadPhase::Picking,
            candidates: Vec::new(),
            results: Vec::new(),
            auth_failed: false,
            error: None,
            preparing: true,
            confirming: false,
        }));
        self.backend.spawn_prepare_upload(seq, paths);
        tx.instant();
    }

    pub fn upload_toggle_candidate(&mut self, idx: usize, tx: &mut Tx) {
        if let Some(Modal::Upload(up)) = &mut self.modal {
            if let Some(c) = up.candidates.get_mut(idx) {
                if c.error.is_none() && c.bytes.is_some() {
                    c.selected = !c.selected;
                }
            }
        }
        tx.instant();
    }

    pub fn upload_set_target_new(&mut self, idx: usize, tx: &mut Tx) {
        if let Some(Modal::Upload(up)) = &mut self.modal {
            if let Some(c) = up.candidates.get_mut(idx) {
                c.target = UploadTarget::New;
            }
        }
        tx.instant();
    }

    pub fn upload_set_target_update(&mut self, idx: usize, tx: &mut Tx) {
        if let Some(Modal::Upload(up)) = &mut self.modal {
            if let Some(c) = up.candidates.get_mut(idx) {
                if let Some(id) = c.project_id {
                    c.target = UploadTarget::Update(id);
                }
            }
        }
        tx.instant();
    }

    /// The upload button in the file list: show what will be created and replaced on Scratch
    /// first. The confirm step's own button sends the files.
    pub fn upload_review(&mut self, tx: &mut Tx) {
        if let Some(Modal::Upload(up)) = &mut self.modal {
            let ready = up
                .candidates
                .iter()
                .any(|c| c.selected && c.error.is_none() && c.bytes.is_some());
            if up.phase == UploadPhase::Ready && ready {
                up.confirming = true;
            }
        }
        tx.instant();
    }

    /// Back from the upload's last look to the file list, keeping every choice.
    pub fn upload_review_back(&mut self, tx: &mut Tx) {
        if let Some(Modal::Upload(up)) = &mut self.modal {
            up.confirming = false;
        }
        tx.instant();
    }

    pub fn upload_start(&mut self, tx: &mut Tx) {
        let items: Vec<UploadJob> = match &self.modal {
            Some(Modal::Upload(up)) => up
                .candidates
                .iter()
                .filter(|c| c.selected && c.error.is_none())
                .filter_map(|c| {
                    c.bytes.as_ref().map(|bytes| UploadJob {
                        title: c.title.clone(),
                        bytes: bytes.clone(),
                        target: c.target,
                    })
                })
                .collect(),
            _ => return,
        };
        if items.is_empty() {
            return;
        }
        let total = items.len();
        let label = if total == 1 {
            items[0].title.clone()
        } else {
            let n = total.to_string();
            tf(self.lang, "jobs.upload_label", &[("n", n.as_str())])
        };
        if self.enqueue_job(
            JobKind::Upload,
            label,
            total,
            JobPayload::Upload { items },
            tx,
        ) {
            self.modal = None;
            self.pending_upload_request = None;
            tx.instant();
        }
    }

    /// After a run with failures, go back to the file list with only the failed files ticked,
    /// so they can be sent again without creating the successful ones a second time.
    pub fn upload_retry_failed(&mut self, tx: &mut Tx) {
        let Some(Modal::Upload(up)) = &mut self.modal else {
            return;
        };
        // Results come back in the same order as the jobs, which are the ticked, readable
        // candidates that still had their bytes.
        let sent: Vec<usize> = up
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.selected && c.error.is_none() && c.bytes.is_some())
            .map(|(i, _)| i)
            .collect();
        if sent.len() != up.results.len() {
            return;
        }
        let failed: Vec<bool> = up.results.iter().map(|r| r.error.is_some()).collect();
        for c in up.candidates.iter_mut() {
            c.selected = false;
        }
        for (idx, failed) in sent.into_iter().zip(failed) {
            up.candidates[idx].selected = failed;
        }
        up.phase = UploadPhase::Ready;
        up.confirming = false;
        up.results.clear();
        up.auth_failed = false;
        up.error = None;
        tx.instant();
    }

    pub fn upload_back_to_pick(&mut self, tx: &mut Tx) {
        if let Some(Modal::Upload(up)) = &mut self.modal {
            up.phase = UploadPhase::Picking;
            up.confirming = false;
            up.candidates.clear();
            up.results.clear();
            up.error = None;
            up.preparing = false;
            up.auth_failed = false;
        }
        tx.instant();
    }

    // ------------------------------------------------------------------ export / single download

    pub fn export_selected_zip(&mut self, tx: &mut Tx) {
        let Some(username) = self.active_username() else {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        };
        if self.active_session().is_none() {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        let projects = self.selected_projects();
        if projects.is_empty() {
            return;
        }
        self.pick_export_path(username, projects, tx);
    }

    fn pick_export_path(&mut self, username: String, projects: Vec<Project>, tx: &mut Tx) {
        let default_name = format!(
            "scratchuploader-{}-{}.zip",
            store::user_key(&username),
            chrono::Local::now().format("%Y%m%d-%H%M")
        );
        let options = FileDialogOptions {
            title: t(self.lang, "toolbar.export_zip").to_string(),
            file_name: Some(default_name),
            filters: vec![("ZIP".to_string(), vec!["zip".to_string()])],
            ..Default::default()
        };
        tx.save_file(
            options,
            move |s: &mut State, result, tx: &mut Tx| match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("zip");
                    }
                    s.start_export(projects, path, tx);
                }
                Ok(None) => {}
                Err(err) => {
                    let err = err.to_string();
                    let msg = tf(s.lang, "export.failed", &[("err", err.as_str())]);
                    s.push_toast(msg, ToastKind::Error, tx);
                }
            },
        );
    }

    pub fn start_export(&mut self, projects: Vec<Project>, path: PathBuf, tx: &mut Tx) {
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let total = projects.len();
        self.enqueue_job(
            JobKind::Export,
            file,
            total,
            JobPayload::Export { projects, path },
            tx,
        );
    }

    pub fn download_single(&mut self, id: u64, tx: &mut Tx) {
        let Some(project) = self.find_project(id).cloned() else {
            return;
        };
        if self.active_session().is_none() {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        self.pick_download_path(project, tx);
    }

    fn pick_download_path(&mut self, project: Project, tx: &mut Tx) {
        let default_name =
            archive::export_file_name(project.id, &project.title, ProjectFormat::Sb3);
        let options = FileDialogOptions {
            title: t(self.lang, "detail.download").to_string(),
            file_name: Some(default_name),
            filters: vec![("Scratch 3 (.sb3)".to_string(), vec!["sb3".to_string()])],
            ..Default::default()
        };
        tx.save_file(
            options,
            move |s: &mut State, result, tx: &mut Tx| match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("sb3");
                    }
                    s.start_single_download(project, path, tx);
                }
                Ok(None) => {}
                Err(err) => {
                    let err = err.to_string();
                    let msg = tf(s.lang, "export.single_failed", &[("err", err.as_str())]);
                    s.push_toast(msg, ToastKind::Error, tx);
                }
            },
        );
    }

    pub fn start_single_download(&mut self, project: Project, path: PathBuf, tx: &mut Tx) {
        let label = project.title.clone();
        self.enqueue_job(
            JobKind::Single,
            label,
            1,
            JobPayload::Single { project, path },
            tx,
        );
    }

    // ------------------------------------------------------------------ save by link or id

    pub fn open_from_url(&mut self, tx: &mut Tx) {
        self.modal = Some(Modal::FromUrl(FromUrlState::new("")));
        tx.instant();
    }

    /// Looks up what was entered, then asks where to save it.
    pub fn from_url_submit(&mut self, tx: &mut Tx) {
        let lang = self.lang;
        let session = self.active_session();
        let Some(Modal::FromUrl(form)) = &mut self.modal else {
            return;
        };
        if form.busy {
            return;
        }
        form.error = None;
        let ids = match parse_project_refs(&form.input.text) {
            Ok(ids) if ids.is_empty() => {
                form.error = Some(t(lang, "from_url.empty").to_string());
                Vec::new()
            }
            Ok(ids) => ids,
            Err(text) => {
                form.error = Some(tf(lang, "from_url.invalid", &[("text", text.as_str())]));
                Vec::new()
            }
        };
        if session.is_none() && form.error.is_none() {
            form.error = Some(t(lang, "error.auth_expired").to_string());
        }
        let (Some(session), false) = (session, ids.is_empty()) else {
            tx.instant();
            return;
        };
        self.find_request_seq += 1;
        form.request = self.find_request_seq;
        form.ids = ids.clone();
        form.busy = true;
        // The account's own unshared projects can't be looked up, but they are in the lists.
        let unknown: Vec<u64> = ids
            .into_iter()
            .filter(|id| !self.project_exists(*id))
            .collect();
        let request = self.find_request_seq;
        if unknown.is_empty() {
            self.save_found_projects(request, Vec::new(), tx);
        } else {
            self.backend.spawn_find_projects(request, session, unknown);
        }
        tx.instant();
    }

    fn save_found_projects(&mut self, request: u64, found: Vec<Project>, tx: &mut Tx) {
        let ids = match &self.modal {
            Some(Modal::FromUrl(form)) if form.request == request => form.ids.clone(),
            _ => return,
        };
        let mut projects: Vec<Project> = ids
            .iter()
            .filter_map(|id| {
                self.find_project(*id)
                    .or_else(|| found.iter().find(|p| p.id == *id))
                    .cloned()
            })
            .collect();
        self.modal = None;
        tx.instant();
        if projects.len() > 1 {
            if let Some(username) = self.active_username() {
                self.pick_export_path(username, projects, tx);
            }
        } else if let Some(project) = projects.pop() {
            self.pick_download_path(project, tx);
        }
    }

    // ------------------------------------------------------------------ download / upload queue

    /// Adds a download or upload to the queue for the account that is signed in now. Returns
    /// false (with a message) when nobody is signed in.
    pub fn enqueue_job(
        &mut self,
        kind: JobKind,
        label: String,
        total: usize,
        payload: JobPayload,
        tx: &mut Tx,
    ) -> bool {
        let (Some(account), Some(session)) = (self.active_username(), self.active_session()) else {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return false;
        };
        let behind_others = self
            .jobs
            .iter()
            .any(|j| j.kind.is_upload() == kind.is_upload() && j.status.is_active());
        let id = self.next_job;
        self.next_job += 1;
        self.jobs.push(Job {
            id,
            kind,
            label,
            account,
            session,
            status: JobStatus::Queued,
            done: 0,
            total,
            current: String::new(),
            summary: None,
            payload: Some(payload),
            sent: Vec::new(),
            results: Vec::new(),
        });
        self.trim_finished_jobs();
        self.jobs_open = true;
        self.pump_jobs();
        if behind_others {
            let msg = t(self.lang, "jobs.added_waiting").to_string();
            self.push_toast(msg, ToastKind::Info, tx);
        }
        tx.instant();
        true
    }

    /// Starts the next queued job in each lane that is free. Downloads and uploads are separate
    /// lanes, so a long upload never holds up a download.
    fn pump_jobs(&mut self) {
        for upload_lane in [false, true] {
            let lane_busy = self
                .jobs
                .iter()
                .any(|j| j.kind.is_upload() == upload_lane && j.status.is_started());
            if lane_busy {
                continue;
            }
            let Some(job) = self
                .jobs
                .iter_mut()
                .find(|j| j.kind.is_upload() == upload_lane && j.status == JobStatus::Queued)
            else {
                continue;
            };
            let Some(payload) = job.payload.take() else {
                job.status = JobStatus::Failed;
                continue;
            };
            job.status = JobStatus::Running;
            let (id, account, session) = (job.id, job.account.clone(), job.session.clone());
            match payload {
                JobPayload::Export { projects, path } => {
                    self.backend
                        .spawn_export_zip(id, account, session, projects, path);
                }
                JobPayload::Single { project, path } => {
                    self.backend
                        .spawn_download_single(id, account, session, project, path);
                }
                JobPayload::Upload { items } => {
                    job.sent = items.clone();
                    self.backend.spawn_upload(id, account, session, items);
                }
            }
        }
    }

    fn missing_assets_message(&self, missing: usize, path: &str) -> String {
        let n = missing.to_string();
        tf(
            self.lang,
            "export.missing_assets",
            &[("n", n.as_str()), ("path", path)],
        )
    }

    fn finish_job(&mut self, id: JobId, status: JobStatus, summary: String) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
            job.status = status;
            job.summary = Some(summary);
            job.done = job.total.max(job.done);
            job.current.clear();
        }
        self.pump_jobs();
    }

    /// Keeps the list short: only the 30 most recent finished entries stay.
    fn trim_finished_jobs(&mut self) {
        const KEEP: usize = 30;
        let finished = self.jobs.iter().filter(|j| !j.status.is_active()).count();
        let mut drop = finished.saturating_sub(KEEP);
        self.jobs.retain(|j| {
            if drop > 0 && !j.status.is_active() {
                drop -= 1;
                false
            } else {
                true
            }
        });
    }

    /// A queued job is just taken off; a running one is asked to stop and finishes as soon as
    /// the request it is in the middle of comes back.
    pub fn cancel_job(&mut self, id: JobId, tx: &mut Tx) {
        let lang = self.lang;
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        match job.status {
            JobStatus::Queued => {
                job.payload = None;
                job.status = JobStatus::Cancelled;
                job.summary = Some(t(lang, "jobs.cancelled_before_start").to_string());
            }
            JobStatus::Running | JobStatus::Waiting { .. } => {
                job.status = JobStatus::Cancelling;
                self.backend.cancel_job(id);
            }
            _ => {}
        }
        tx.instant();
    }

    pub fn clear_finished_jobs(&mut self, tx: &mut Tx) {
        self.jobs.retain(|j| j.status.is_active());
        tx.instant();
    }

    pub fn toggle_jobs_panel(&mut self, tx: &mut Tx) {
        self.jobs_open = !self.jobs_open;
        tx.instant();
    }

    pub fn jobs_active_count(&self) -> usize {
        self.jobs.iter().filter(|j| j.status.is_active()).count()
    }

    /// Opens a finished upload's per-file results, where failed files can be sent again.
    pub fn open_job_results(&mut self, id: JobId, tx: &mut Tx) {
        if self.modal.is_some() {
            return;
        }
        let Some(job) = self.jobs.iter().find(|j| j.id == id) else {
            return;
        };
        if !job.kind.is_upload() || job.results.is_empty() {
            return;
        }
        let candidates = job
            .sent
            .iter()
            .map(|item| UploadCandidate {
                source_name: item.title.clone(),
                title: item.title.clone(),
                project_id: match item.target {
                    UploadTarget::Update(id) => Some(id),
                    UploadTarget::New => None,
                },
                from_meta: false,
                size: item.bytes.len(),
                bytes: Some(item.bytes.clone()),
                error: None,
                selected: true,
                target: item.target,
            })
            .collect();
        self.modal = Some(Modal::Upload(UploadState {
            phase: UploadPhase::Done,
            candidates,
            results: job.results.clone(),
            auth_failed: job.results.iter().any(|r| r.auth),
            error: None,
            preparing: false,
            confirming: false,
        }));
        tx.instant();
    }

    pub fn open_in_scratch(&mut self, id: u64, tx: &mut Tx) {
        if let Err(err) = tx.open_url(&format!("https://scratch.mit.edu/projects/{id}")) {
            let msg = err.to_string();
            self.push_toast(msg, ToastKind::Error, tx);
        }
    }

    // ------------------------------------------------------------------ bulk actions

    pub fn request_bulk(&mut self, action: BulkAction, tx: &mut Tx) {
        if self.op.is_some() {
            return;
        }
        let ids: Vec<u64> = self.selected_projects().into_iter().map(|p| p.id).collect();
        if ids.is_empty() {
            return;
        }
        // Everything here changes the projects on Scratch, so it always gets a last look.
        self.sort_menu_open = false;
        self.modal = Some(Modal::Confirm(ConfirmState { action, ids }));
        tx.instant();
    }

    pub fn confirm_accept(&mut self, tx: &mut Tx) {
        if self.op.is_some() {
            return;
        }
        if !matches!(self.modal, Some(Modal::Confirm(_))) {
            tx.instant();
            return;
        }
        if let Some(Modal::Confirm(confirm)) = self.modal.take() {
            self.start_bulk(confirm.action, confirm.ids, tx);
        }
    }

    pub fn start_bulk(&mut self, action: BulkAction, ids: Vec<u64>, tx: &mut Tx) {
        if self.op.is_some() {
            return;
        }
        let Some(username) = self.active_username() else {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        };
        let Some(session) = self.active_session() else {
            let msg = t(self.lang, "error.auth_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        };
        self.op = Some(OpProgress::Bulk {
            action,
            done: 0,
            total: ids.len(),
        });
        self.backend.spawn_bulk(username, session, action, ids);
        tx.instant();
    }

    // ------------------------------------------------------------------ history / edit

    pub fn history_reveal(&mut self, idx: usize, tx: &mut Tx) {
        let Some(entry) = self.history.entries.get(idx) else {
            return;
        };
        let path = entry.path.clone();
        if !Path::new(&path).exists() {
            let msg = t(self.lang, "history.missing").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        if let Err(err) = tx.reveal_path(path.as_str()) {
            let msg = err.to_string();
            self.push_toast(msg, ToastKind::Error, tx);
        }
    }

    pub fn history_reimport(&mut self, idx: usize, tx: &mut Tx) {
        if self.active_session().is_none() {
            let msg = t(self.lang, "toast.session_expired").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        let Some(entry) = self.history.entries.get(idx) else {
            return;
        };
        let path = entry.path.clone();
        if !Path::new(&path).exists() {
            let msg = t(self.lang, "history.missing").to_string();
            self.push_toast(msg, ToastKind::Error, tx);
            return;
        }
        if !matches!(self.modal, Some(Modal::Upload(_))) {
            self.modal = Some(Modal::Upload(UploadState::picking()));
        }
        self.begin_upload_paths(vec![PathBuf::from(path)], tx);
    }

    pub fn open_edit_modal(&mut self, id: u64, tx: &mut Tx) {
        let Some(project) = self.find_project(id) else {
            return;
        };
        let title = project.title.clone();
        self.modal = Some(Modal::Edit(EditState {
            project_id: id,
            original_title: title.clone(),
            title: TextEdit::new(title),
            busy: false,
            error: None,
            confirming: false,
        }));
        tx.instant();
    }

    /// Save in the edit dialog: check the title, then show what will change on Scratch before
    /// anything is sent. An unchanged title just closes the dialog.
    pub fn edit_save(&mut self, tx: &mut Tx) {
        let Some(Modal::Edit(edit)) = &mut self.modal else {
            return;
        };
        if edit.busy {
            return;
        }
        if edit.confirming {
            self.edit_commit(tx);
            return;
        }
        let title = edit.title.text.trim().to_string();
        if title.is_empty() {
            edit.error = Some(t(self.lang, "edit.empty_title").to_string());
            tx.instant();
            return;
        }
        if title == edit.original_title.trim() {
            self.modal = None;
            tx.instant();
            return;
        }
        edit.error = None;
        edit.confirming = true;
        tx.instant();
    }

    /// Back from the edit dialog's last look to the title field.
    pub fn edit_back(&mut self, tx: &mut Tx) {
        if let Some(Modal::Edit(edit)) = &mut self.modal {
            if !edit.busy {
                edit.confirming = false;
                tx.focus("edit-title-input", true);
            }
        }
        tx.instant();
    }

    /// Send the new title to Scratch.
    pub fn edit_commit(&mut self, tx: &mut Tx) {
        let Some(Modal::Edit(mut edit)) = self.modal.take() else {
            return;
        };
        if edit.busy {
            self.modal = Some(Modal::Edit(edit));
            return;
        }
        let title = edit.title.text.trim().to_string();
        if title.is_empty() {
            edit.error = Some(t(self.lang, "edit.empty_title").to_string());
            edit.confirming = false;
            self.modal = Some(Modal::Edit(edit));
            tx.instant();
            return;
        }
        let Some(session) = self.active_session() else {
            edit.error = Some(t(self.lang, "login.error.session_invalid").to_string());
            self.modal = Some(Modal::Edit(edit));
            tx.instant();
            return;
        };
        let project_id = edit.project_id;
        edit.busy = true;
        edit.error = None;
        self.modal = Some(Modal::Edit(edit));
        self.edit_pending_title = Some((project_id, title.clone()));
        let patch = MetadataPatch {
            title: Some(title),
            ..Default::default()
        };
        self.backend.spawn_edit_metadata(session, project_id, patch);
        tx.instant();
    }

    // ------------------------------------------------------------------ events

    pub fn handle_event(&mut self, ev: AppEvent, tx: &mut Tx) {
        match ev {
            AppEvent::Bootstrapped {
                settings,
                history,
                accounts,
                active,
                cache,
            } => self.on_bootstrapped(settings, history, accounts, active, cache, tx),

            AppEvent::LoginOk {
                username,
                user_id,
                auth,
                session_id,
            } => {
                let existing_idx = self
                    .accounts
                    .iter()
                    .position(|a| a.meta.username.eq_ignore_ascii_case(&username));
                let relogin_idx = existing_idx.or_else(|| {
                    let pending = self.pending_relogin.as_deref()?;
                    if pending.eq_ignore_ascii_case(&username) {
                        self.accounts
                            .iter()
                            .position(|a| a.meta.username.eq_ignore_ascii_case(pending))
                    } else {
                        None
                    }
                });
                let added_at = relogin_idx
                    .and_then(|idx| self.accounts.get(idx))
                    .map(|a| a.meta.added_at)
                    .filter(|t| *t != 0)
                    .unwrap_or_else(|| chrono::Utc::now().timestamp());
                let meta = AccountMeta {
                    username: username.clone(),
                    user_id,
                    auth,
                    added_at,
                };
                if let Some(idx) = relogin_idx {
                    let runtime = &mut self.accounts[idx];
                    runtime.meta = meta;
                    runtime.session_id = Some(session_id.clone());
                    runtime.needs_login = false;
                    runtime.credential_error = None;
                } else {
                    self.accounts.push(AccountRuntime {
                        meta,
                        session_id: Some(session_id.clone()),
                        needs_login: false,
                        credential_error: None,
                    });
                }
                self.active = Some(username.clone());
                self.settings.last_account = Some(username.clone());
                self.modal = None;
                self.remove_pending = None;
                self.phase = Phase::Explorer;
                self.login_busy = false;
                self.login_password.clear();
                self.login_session = TextEdit::new(String::new());
                self.login_error = None;
                self.login_gate = false;
                self.pending_relogin = None;
                self.tab = ProjectKind::All;
                self.selection.clear();
                self.focused = None;
                self.anchor = None;
                self.projects.clear();
                self.fetched_at = None;
                self.lists_loading = true;
                self.lists_refreshing = false;
                self.lists_error = None;
                self.lists_auth_error = false;
                self.lists_offline = false;
                self.live_loaded = false;
                self.pending_reload = false;
                self.manual_refresh = false;
                self.thumbs.clear();
                self.thumb_pending.clear();
                self.thumb_failed.clear();
                self.edit_pending_title = None;
                let index = self.account_index();
                self.backend.spawn_save_accounts(index);
                self.backend.spawn_save_settings(self.settings.clone());
                self.backend
                    .spawn_fetch_projects(username.clone(), session_id);
                self.backend.spawn_load_cache(username);
                tx.instant();
            }

            AppEvent::LoginFailed { kind, detail: _ } => {
                self.login_busy = false;
                self.login_error = Some(kind.key().to_string());
                tx.instant();
            }

            AppEvent::CacheLoaded { username, cache } => {
                if self
                    .active
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&username))
                    && !self.live_loaded
                {
                    self.projects = cache.to_tabs();
                    self.fetched_at = Some(cache.fetched_at.clone());
                    self.lists_offline = false;
                    self.lists_error = None;
                    self.lists_auth_error = false;
                    self.prune_selection();
                    self.ensure_thumbnails();
                    if !(self.lists_loading || self.lists_refreshing) {
                        self.lists_offline = true;
                    }
                    tx.instant();
                }
            }

            AppEvent::ProjectsLoaded {
                username,
                tabs,
                fetched_at,
            } => {
                if self
                    .active
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&username))
                {
                    self.projects = tabs;
                    self.fetched_at = Some(fetched_at);
                    self.live_loaded = true;
                    self.lists_loading = false;
                    self.lists_refreshing = false;
                    self.lists_error = None;
                    self.lists_auth_error = false;
                    self.lists_offline = false;
                    self.prune_selection();
                    self.ensure_thumbnails();
                    let was_manual = self.manual_refresh;
                    self.manual_refresh = false;
                    if self.pending_reload {
                        self.pending_reload = false;
                        self.request_lists_reload(tx, was_manual);
                    } else if was_manual {
                        let msg = t(self.lang, "toast.refreshed").to_string();
                        self.push_toast(msg, ToastKind::Success, tx);
                    } else {
                        tx.instant();
                    }
                }
            }

            AppEvent::ProjectsFailed {
                username,
                auth,
                message: _,
            } => {
                if self
                    .active
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&username))
                {
                    self.lists_loading = false;
                    self.lists_refreshing = false;
                    self.manual_refresh = false;
                    self.pending_reload = false;
                    if auth {
                        self.mark_active_needs_relogin();
                        self.lists_auth_error = true;
                        self.lists_error = None;
                        self.lists_offline = false;
                    } else if !self.projects.is_empty() || self.fetched_at.is_some() {
                        self.lists_offline = true;
                        self.lists_error = None;
                        self.lists_auth_error = false;
                    } else {
                        self.lists_error = Some(t(self.lang, "error.load").to_string());
                        self.lists_auth_error = false;
                        self.lists_offline = false;
                    }
                    tx.instant();
                }
            }

            AppEvent::Thumbnail {
                id,
                width,
                height,
                rgba,
            } => {
                if !self.thumb_pending.contains(&id) {
                    return;
                }
                let px = Pixels::from_rgba(width, height, rgba);
                self.thumbs.insert(id, px);
                self.thumb_pending.remove(&id);
                self.thumb_failed.remove(&id);
                tx.instant();
            }

            AppEvent::ThumbnailFailed { id } => {
                if !self.thumb_pending.contains(&id) {
                    return;
                }
                self.thumb_pending.remove(&id);
                self.thumb_failed.insert(id);
                tx.instant();
            }

            AppEvent::JobProgress {
                job,
                done,
                total,
                title,
            } => {
                if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job) {
                    j.done = done;
                    j.total = total;
                    if !title.is_empty() {
                        j.current = title;
                    }
                    if matches!(j.status, JobStatus::Waiting { .. }) {
                        j.status = JobStatus::Running;
                    }
                }
                tx.instant();
            }

            AppEvent::JobWaiting { job, secs } => {
                let until_ms = crate::model::now_ms() + (secs as i64) * 1000;
                if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job) {
                    if matches!(j.status, JobStatus::Running | JobStatus::Waiting { .. }) {
                        j.status = JobStatus::Waiting { until_ms };
                    }
                }
                tx.instant();
            }

            AppEvent::JobCancelled { job } => {
                let msg = t(self.lang, "jobs.cancelled").to_string();
                self.finish_job(job, JobStatus::Cancelled, msg.clone());
                self.push_toast(msg, ToastKind::Info, tx);
            }

            AppEvent::ExportFinished {
                job,
                path,
                ok: _,
                failed,
                missing,
                history,
            } => {
                self.history = history;
                let (msg, kind, status) = if failed.is_empty() && missing > 0 {
                    (
                        self.missing_assets_message(missing, &path),
                        ToastKind::Info,
                        JobStatus::Partial,
                    )
                } else if failed.is_empty() {
                    (
                        tf(self.lang, "export.done", &[("path", path.as_str())]),
                        ToastKind::Success,
                        JobStatus::Done,
                    )
                } else {
                    let failed_n = failed.len().to_string();
                    (
                        tf(
                            self.lang,
                            "export.done_partial",
                            &[("failed", failed_n.as_str()), ("path", path.as_str())],
                        ),
                        ToastKind::Info,
                        JobStatus::Partial,
                    )
                };
                self.finish_job(job, status, msg.clone());
                self.push_toast(msg, kind, tx);
            }

            AppEvent::ExportFailed { job, message } => {
                let msg = tf(self.lang, "export.failed", &[("err", message.as_str())]);
                self.finish_job(job, JobStatus::Failed, msg.clone());
                self.push_toast(msg, ToastKind::Error, tx);
            }

            AppEvent::SingleDownloadFinished {
                job,
                path,
                result,
                history,
            } => {
                self.history = history;
                let (msg, kind, status) = match result {
                    Ok(0) => (
                        tf(self.lang, "export.single_done", &[("path", path.as_str())]),
                        ToastKind::Success,
                        JobStatus::Done,
                    ),
                    Ok(missing) => (
                        self.missing_assets_message(missing, &path),
                        ToastKind::Info,
                        JobStatus::Partial,
                    ),
                    Err(err) => (
                        tf(self.lang, "export.single_failed", &[("err", err.as_str())]),
                        ToastKind::Error,
                        JobStatus::Failed,
                    ),
                };
                self.finish_job(job, status, msg.clone());
                self.push_toast(msg, kind, tx);
            }

            AppEvent::ProjectsFound {
                request,
                found,
                not_found,
                error,
            } => {
                let lang = self.lang;
                let problem = if let Some(err) = error {
                    Some(tf(lang, "from_url.failed", &[("err", err.as_str())]))
                } else if not_found.is_empty() {
                    None
                } else {
                    let ids: Vec<String> = not_found.iter().map(u64::to_string).collect();
                    Some(tf(
                        lang,
                        "from_url.not_found",
                        &[("ids", ids.join(", ").as_str())],
                    ))
                };
                let Some(problem) = problem else {
                    self.save_found_projects(request, found, tx);
                    return;
                };
                if let Some(Modal::FromUrl(form)) = &mut self.modal {
                    if form.request == request {
                        form.busy = false;
                        form.error = Some(problem);
                        tx.instant();
                    }
                }
            }

            AppEvent::BulkProgress {
                username,
                action,
                done,
                total,
            } => {
                if !self
                    .active
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&username))
                {
                    return;
                }
                if let Some(OpProgress::Bulk {
                    action: a,
                    done: d,
                    total: t_,
                }) = &mut self.op
                {
                    *a = action;
                    *d = done;
                    *t_ = total;
                }
                tx.instant();
            }

            AppEvent::BulkFinished {
                username,
                action,
                succeeded,
                failed,
                auth,
            } => {
                if !self
                    .active
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&username))
                {
                    return;
                }
                self.op = None;
                let ok = succeeded.len();
                let failed_n = failed.len();
                let action_label = t(self.lang, action.label_key());
                let ok_s = ok.to_string();
                let (mut msg, kind) = if failed_n == 0 {
                    (
                        tf(
                            self.lang,
                            "bulk.done",
                            &[("action", action_label), ("ok", ok_s.as_str())],
                        ),
                        ToastKind::Success,
                    )
                } else {
                    let failed_s = failed_n.to_string();
                    (
                        tf(
                            self.lang,
                            "bulk.done_partial",
                            &[
                                ("action", action_label),
                                ("ok", ok_s.as_str()),
                                ("failed", failed_s.as_str()),
                            ],
                        ),
                        if ok > 0 {
                            ToastKind::Info
                        } else {
                            ToastKind::Error
                        },
                    )
                };
                if failed_n > 0 {
                    let separator = match self.lang {
                        Lang::Ja => "、",
                        Lang::En => ", ",
                    };
                    let names: Vec<String> = failed
                        .iter()
                        .take(3)
                        .map(|(id, _)| {
                            self.find_project(*id)
                                .map(|p| p.title.clone())
                                .unwrap_or_else(|| format!("#{id}"))
                        })
                        .collect();
                    let mut names_text = names.join(separator);
                    if failed_n > 3 {
                        names_text.push('…');
                    }
                    let detail = tf(
                        self.lang,
                        "bulk.failed_detail",
                        &[("names", names_text.as_str())],
                    );
                    msg = format!("{msg} / {detail}");
                }
                for id in &succeeded {
                    self.selection.remove(id);
                    if self.focused == Some(*id) {
                        self.focused = None;
                    }
                    if self.anchor == Some(*id) {
                        self.anchor = None;
                    }
                }
                if auth {
                    self.mark_active_needs_relogin();
                    self.lists_auth_error = true;
                    self.lists_error = None;
                    self.lists_offline = false;
                }
                if ok > 0 {
                    self.request_lists_reload(tx, false);
                }
                self.push_toast(msg, kind, tx);
            }

            AppEvent::UploadPrepared {
                request_id,
                candidates,
            } => {
                if self.pending_upload_request != Some(request_id) {
                    return;
                }
                self.pending_upload_request = None;
                let mapped: Vec<UploadCandidate> = candidates
                    .into_iter()
                    .map(|raw| self.upload_candidate_from_raw(raw))
                    .collect();
                if let Some(Modal::Upload(up)) = &mut self.modal {
                    let has_valid = mapped
                        .iter()
                        .any(|c| c.error.is_none() && c.bytes.is_some());
                    let empty = mapped.is_empty();
                    up.candidates = mapped;
                    up.preparing = false;
                    up.phase = UploadPhase::Ready;
                    up.auth_failed = false;
                    if !has_valid && empty {
                        up.error = Some(t(self.lang, "upload.no_files").to_string());
                    } else {
                        up.error = None;
                    }
                    tx.instant();
                }
            }

            AppEvent::UploadFinished {
                job,
                results,
                auth_failed,
            } => {
                let cancelled_n = results
                    .iter()
                    .filter(|r| matches!(r.error, Some(scapi::ScapiError::Cancelled)))
                    .count();
                let failed_n = results.iter().filter(|r| r.error.is_some()).count() - cancelled_n;
                let ok = results.len() - failed_n - cancelled_n;
                let ok_s = ok.to_string();
                let failed_s = failed_n.to_string();
                let cancelled_s = cancelled_n.to_string();
                let (msg, kind, status) = if cancelled_n > 0 {
                    let key = if failed_n > 0 {
                        "upload.done_cancelled_failed"
                    } else {
                        "upload.done_cancelled"
                    };
                    (
                        tf(
                            self.lang,
                            key,
                            &[
                                ("ok", ok_s.as_str()),
                                ("failed", failed_s.as_str()),
                                ("cancelled", cancelled_s.as_str()),
                            ],
                        ),
                        ToastKind::Info,
                        JobStatus::Cancelled,
                    )
                } else if failed_n == 0 {
                    (
                        tf(self.lang, "upload.done_all", &[("ok", ok_s.as_str())]),
                        ToastKind::Success,
                        JobStatus::Done,
                    )
                } else {
                    (
                        tf(
                            self.lang,
                            "upload.done",
                            &[("ok", ok_s.as_str()), ("failed", failed_s.as_str())],
                        ),
                        if ok > 0 {
                            ToastKind::Info
                        } else {
                            ToastKind::Error
                        },
                        if ok > 0 {
                            JobStatus::Partial
                        } else {
                            JobStatus::Failed
                        },
                    )
                };
                if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job) {
                    j.results = results;
                }
                if auth_failed {
                    self.mark_active_needs_relogin();
                    self.lists_auth_error = true;
                    self.lists_error = None;
                    self.lists_offline = false;
                }
                if ok > 0 {
                    self.request_lists_reload(tx, false);
                }
                self.finish_job(job, status, msg.clone());
                self.push_toast(msg, kind, tx);
            }

            AppEvent::EditMetadataFinished { project_id, result } => match result {
                Ok(()) => {
                    let new_title = if self
                        .edit_pending_title
                        .as_ref()
                        .is_some_and(|(id, _)| *id == project_id)
                    {
                        self.edit_pending_title.take().map(|(_, title)| title)
                    } else {
                        None
                    };
                    if let Some(title) = new_title {
                        for list in self.projects.values_mut() {
                            for p in list.iter_mut() {
                                if p.id == project_id {
                                    p.title = title.clone();
                                }
                            }
                        }
                    }
                    let close = matches!(
                        &self.modal,
                        Some(Modal::Edit(e)) if e.project_id == project_id
                    );
                    if close {
                        self.modal = None;
                    }
                    let msg = t(self.lang, "edit.done").to_string();
                    self.push_toast(msg, ToastKind::Success, tx);
                }
                Err(err) => {
                    if self
                        .edit_pending_title
                        .as_ref()
                        .is_some_and(|(id, _)| *id == project_id)
                    {
                        self.edit_pending_title = None;
                    }
                    let lang = self.lang;
                    if let Some(Modal::Edit(e)) = &mut self.modal {
                        if e.project_id == project_id {
                            e.busy = false;
                            e.error = Some(tf(lang, "edit.failed", &[("err", err.as_str())]));
                        }
                    }
                    tx.instant();
                }
            },

            AppEvent::CredentialDeleted { username, result } => match result {
                Ok(()) => {
                    let was_active = self
                        .active
                        .as_deref()
                        .is_some_and(|a| a.eq_ignore_ascii_case(&username));
                    self.accounts
                        .retain(|a| !a.meta.username.eq_ignore_ascii_case(&username));
                    if self
                        .remove_pending
                        .as_deref()
                        .is_some_and(|u| u.eq_ignore_ascii_case(&username))
                    {
                        self.remove_pending = None;
                    }
                    if was_active {
                        let next = self.accounts.first().map(|a| a.meta.username.clone());
                        self.active = next.clone();
                        self.settings.last_account = next.clone();
                        if let Some(name) = next {
                            let has_session = self
                                .accounts
                                .iter()
                                .find(|a| a.meta.username.eq_ignore_ascii_case(&name))
                                .is_some_and(|a| a.session_id.is_some());
                            if has_session {
                                self.enter_account(&name);
                            } else {
                                self.phase = Phase::Login;
                                self.login_gate = true;
                                self.modal = None;
                                self.reset_lists();
                            }
                        } else {
                            self.phase = Phase::Login;
                            self.login_gate = false;
                            self.modal = None;
                            self.active = None;
                            self.reset_lists();
                        }
                        let index = self.account_index();
                        self.backend.spawn_save_accounts(index);
                        self.backend.spawn_save_settings(self.settings.clone());
                    } else {
                        let index = self.account_index();
                        self.backend.spawn_save_accounts(index);
                    }
                    let msg = t(self.lang, "toast.removed_account").to_string();
                    self.push_toast(msg, ToastKind::Info, tx);
                }
                Err(err) => {
                    let msg = tf(
                        self.lang,
                        "account.remove_secret_failed",
                        &[("err", err.as_str())],
                    );
                    self.push_toast(msg, ToastKind::Error, tx);
                }
            },
        }
    }

    fn upload_candidate_from_raw(&self, raw: RawCandidate) -> UploadCandidate {
        let valid = raw.is_valid();
        let target = if valid {
            match raw.project_id {
                Some(id) if self.project_exists(id) => UploadTarget::Update(id),
                _ => UploadTarget::New,
            }
        } else {
            UploadTarget::New
        };
        UploadCandidate {
            source_name: raw.source_name,
            title: raw.title,
            project_id: raw.project_id,
            from_meta: raw.from_meta,
            size: raw.size,
            bytes: raw.bytes,
            error: raw.error,
            selected: valid,
            target,
        }
    }

    fn reset_lists(&mut self) {
        self.projects.clear();
        self.fetched_at = None;
        self.lists_loading = false;
        self.lists_refreshing = false;
        self.lists_error = None;
        self.lists_auth_error = false;
        self.lists_offline = false;
        self.live_loaded = false;
        self.pending_reload = false;
        self.manual_refresh = false;
        self.selection.clear();
        self.focused = None;
        self.anchor = None;
        self.thumbs.clear();
        self.thumb_pending.clear();
        self.thumb_failed.clear();
        self.edit_pending_title = None;
    }

    fn on_bootstrapped(
        &mut self,
        settings: Settings,
        history: HistoryFile,
        accounts: Vec<BootAccount>,
        active: Option<String>,
        cache: Option<CacheFile>,
        tx: &mut Tx,
    ) {
        self.lang = settings.lang;
        self.theme_pref = settings.theme;
        self.settings = settings;
        self.history = history;
        self.accounts = accounts
            .into_iter()
            .map(|a| {
                let session_id = a.session_id.filter(|s| !s.trim().is_empty());
                let needs_login = session_id.is_none();
                AccountRuntime {
                    meta: a.meta,
                    session_id,
                    needs_login,
                    credential_error: a.credential_error,
                }
            })
            .collect();
        self.active = active.and_then(|name| {
            self.accounts
                .iter()
                .find(|a| a.meta.username.eq_ignore_ascii_case(&name))
                .map(|a| a.meta.username.clone())
        });
        self.settings.last_account = self.active.clone();
        self.modal = None;
        self.remove_pending = None;
        self.op = None;
        self.toast = None;
        self.toast_deadline = None;
        self.selection.clear();
        self.focused = None;
        self.anchor = None;
        self.tab = ProjectKind::All;
        self.projects.clear();
        self.fetched_at = None;
        self.lists_loading = false;
        self.lists_refreshing = false;
        self.lists_error = None;
        self.lists_auth_error = false;
        self.lists_offline = false;
        self.live_loaded = false;
        self.pending_reload = false;
        self.manual_refresh = false;
        self.thumbs.clear();
        self.thumb_pending.clear();
        self.thumb_failed.clear();
        self.edit_pending_title = None;

        let active_has_session = self.active_session().is_some();
        if active_has_session {
            self.phase = Phase::Explorer;
            self.login_gate = false;
            self.lists_loading = true;
            if let Some(cache) = cache {
                let matches = self
                    .active
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&cache.username));
                if matches {
                    self.projects = cache.to_tabs();
                    self.fetched_at = Some(cache.fetched_at.clone());
                    self.lists_offline = false;
                }
            }
            if let (Some(username), Some(session)) = (self.active_username(), self.active_session())
            {
                self.backend.spawn_fetch_projects(username, session);
            }
            self.ensure_thumbnails();
        } else if !self.accounts.is_empty() {
            self.phase = Phase::Login;
            self.login_gate = true;
        } else {
            self.phase = Phase::Login;
            self.login_gate = false;
        }
        self.booted = true;
        tx.set_color_scheme(color_scheme_for(self.theme_pref));
        tx.instant();
    }
}

fn color_scheme_for(pref: ThemePref) -> ColorScheme {
    match pref {
        ThemePref::System => ColorScheme::System,
        ThemePref::Light => ColorScheme::Light,
        ThemePref::Dark => ColorScheme::Dark,
    }
}

// ---------------------------------------------------------------------- sort menu / grid

/// The native sort dropdown: what to sort by, then which way, each with a tick on the current
/// choice. Directions are named for the key ("newest first"), not as bare "ascending".
fn sort_menu(lang: Lang, sort: SortKey, asc: bool) -> rune::PopupMenu {
    let mut menu = rune::PopupMenu::new();
    for key in SORT_KEYS {
        menu = menu.item(
            rune::PopupItem::new(format!("key:{}", key.id()), t(lang, key.label_key()))
                .checked(key == sort),
        );
    }
    let first_asc = sort.default_asc();
    menu = menu.separator();
    for dir_asc in [first_asc, !first_asc] {
        let id = if dir_asc { "dir:asc" } else { "dir:desc" };
        menu = menu.item(
            rune::PopupItem::new(id, t(lang, sort.dir_label_key(dir_asc))).checked(dir_asc == asc),
        );
    }
    menu
}

/// Smallest width of a card in the project grid, and the gap between cards.
pub const GRID_CARD_MIN: f32 = 184.0;
pub const GRID_GAP: f32 = 12.0;
/// Side padding of the project grid.
pub const GRID_PAD: f32 = 16.0;

/// How many cards fit across a list area `w` points wide (at least one).
pub fn grid_columns(w: f32) -> usize {
    if w <= 0.0 {
        return 4;
    }
    let room = w - GRID_PAD * 2.0 + GRID_GAP;
    ((room / (GRID_CARD_MIN + GRID_GAP)).floor() as usize).max(1)
}

// ---------------------------------------------------------------------- keyboard / poll

pub fn on_key_capture(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.phase != Phase::Explorer || s.modal.is_some() {
        return false;
    }
    let command_only =
        ev.mods.cmd && !ev.mods.shift && !ev.mods.alt && !(ev.mods.ctrl && ev.mods.logo);
    if command_only && ev.is_command('f') {
        tx.focus("search-input", true);
        return true;
    }
    if command_only && ev.is_command('r') {
        s.refresh(tx);
        return true;
    }
    if command_only && ev.is_command('o') {
        s.start_upload_dialog(tx);
        return true;
    }
    if command_only && ev.is_command('e') {
        s.export_selected_zip(tx);
        return true;
    }
    if command_only && ev.is_command('a') && !tx.text_focused() {
        s.toggle_select_all(tx);
        return true;
    }
    if matches!(ev.key, Key::Delete | Key::Backspace)
        && ev.mods.is_empty()
        && !tx.text_focused()
        && !s.selection.is_empty()
        && s.tab != ProjectKind::Trashed
    {
        s.request_bulk(BulkAction::Trash, tx);
        return true;
    }
    if matches!(ev.key, Key::Up | Key::Down) && !ev.mods.cmd && !ev.mods.alt && !tx.text_focused() {
        // In the grid, up and down go a whole row of cards.
        let step = if s.settings.view == ViewMode::Grid {
            s.grid_cols() as i32
        } else {
            1
        };
        let delta = if matches!(ev.key, Key::Up) {
            -step
        } else {
            step
        };
        s.move_focus(delta, ev.mods.shift, tx);
        return true;
    }
    if matches!(ev.key, Key::Left | Key::Right)
        && s.settings.view == ViewMode::Grid
        && !ev.mods.cmd
        && !ev.mods.alt
        && !tx.text_focused()
    {
        let delta = if matches!(ev.key, Key::Left) { -1 } else { 1 };
        s.move_focus(delta, ev.mods.shift, tx);
        return true;
    }
    if matches!(ev.key, Key::Home | Key::End) && !ev.mods.cmd && !ev.mods.alt && !tx.text_focused()
    {
        let delta = if matches!(ev.key, Key::Home) {
            i32::MIN
        } else {
            i32::MAX
        };
        s.move_focus(delta, ev.mods.shift, tx);
        return true;
    }
    // Space toggles the focused row only while no control has keyboard focus, so a
    // focused button or checkbox still gets its own Space press.
    if matches!(&ev.key, Key::Text(t) if t == " ")
        && ev.mods.is_empty()
        && tx.focused().is_none()
        && s.focused.is_some()
    {
        s.toggle_focused(tx);
        return true;
    }
    if matches!(ev.key, Key::Escape) && ev.mods.is_empty() {
        if s.sort_menu_open {
            s.close_sort_menu(tx);
            return true;
        }
        if !s.selection.is_empty() && !tx.text_focused() {
            s.clear_selection(tx);
            return true;
        }
        if !s.query.text.is_empty() {
            s.query.replace_text("");
            tx.instant();
            return true;
        }
    }
    false
}

pub fn poll(s: &mut State, _now: f64, tx: &mut Tx) -> bool {
    let Some(deadline) = s.toast_deadline else {
        return false;
    };
    if Instant::now() >= deadline {
        s.toast = None;
        s.toast_deadline = None;
        tx.instant();
        return true;
    }
    false
}

// ---------------------------------------------------------------------- demo scenes

const DEMO_ACCOUNT: &str = "alice";
const DEMO_SESSION: &str = "demo-session-token";
const DEMO_UPDATE_ID: u64 = 1001;

fn demo_accounts() -> Vec<AccountRuntime> {
    vec![
        AccountRuntime {
            meta: AccountMeta {
                username: DEMO_ACCOUNT.to_string(),
                user_id: 12_345_678,
                auth: AuthKind::Password,
                added_at: 1_760_000_000,
            },
            session_id: Some(DEMO_SESSION.to_string()),
            needs_login: false,
            credential_error: None,
        },
        AccountRuntime {
            meta: AccountMeta {
                username: "bob".to_string(),
                user_id: 23_456_789,
                auth: AuthKind::Password,
                added_at: 1_760_100_000,
            },
            session_id: None,
            needs_login: true,
            credential_error: None,
        },
    ]
}

fn seed_projects() -> BTreeMap<ProjectKind, Vec<Project>> {
    let make = |id: u64,
                title: &str,
                description: &str,
                instructions: &str,
                public: bool,
                trashed: bool,
                created: &str,
                modified: &str,
                shared: Option<&str>,
                views: u64,
                favs: u64,
                loves: u64,
                remixes: u64| Project {
        id,
        title: title.to_string(),
        description: description.to_string(),
        instructions: instructions.to_string(),
        public,
        trashed,
        thumbnail_url: String::new(),
        created_at: Some(created.to_string()),
        modified_at: Some(modified.to_string()),
        shared_at: shared.map(str::to_string),
        view_count: views,
        favorite_count: favs,
        love_count: loves,
        remix_count: remixes,
        author: DEMO_ACCOUNT.to_string(),
    };

    let shared = vec![
        make(
            1001,
            "Pixel Painter",
            "A tiny paint program with layers and a colour palette.",
            "Click to draw. Press C to clear the canvas.",
            true,
            false,
            "2025-03-12T09:15:00.000Z",
            "2026-12-14T18:42:00.000Z",
            Some("2025-03-14T10:00:00.000Z"),
            12_480,
            231,
            412,
            37,
        ),
        make(
            1002,
            "Space Race",
            "Dodge asteroids and race your rocket to the finish line.",
            "Use the arrow keys to steer. Avoid every asteroid!",
            true,
            false,
            "2025-06-01T08:00:00.000Z",
            "2026-11-30T21:10:00.000Z",
            Some("2025-06-02T12:30:00.000Z"),
            8_540,
            120,
            260,
            19,
        ),
        make(
            1003,
            "Ocean Quiz",
            "Test your knowledge of the deep sea.",
            "Pick an answer for each question. Try to beat your high score.",
            true,
            false,
            "2025-08-20T14:20:00.000Z",
            "2026-10-18T07:05:00.000Z",
            Some("2025-08-21T09:00:00.000Z"),
            4_321,
            64,
            88,
            5,
        ),
        make(
            1004,
            "Beat Maker",
            "Make a beat with six drum pads and a tempo slider.",
            "Click the pads or use the 1-6 keys.",
            true,
            false,
            "2025-01-05T11:45:00.000Z",
            "2026-09-05T16:30:00.000Z",
            Some("2025-01-06T10:15:00.000Z"),
            22_100,
            510,
            930,
            74,
        ),
        make(
            1005,
            "Cave Explorer",
            "Explore a procedurally generated cave in search of gems.",
            "Move with WASD. Press space to jump.",
            true,
            false,
            "2026-02-10T13:00:00.000Z",
            "2026-08-22T19:50:00.000Z",
            Some("2026-02-11T08:40:00.000Z"),
            1_980,
            31,
            47,
            2,
        ),
    ];

    let unshared = vec![
        make(
            1006,
            "Draft Platformer",
            "A work-in-progress platformer with three test levels.",
            "",
            false,
            false,
            "2026-04-02T10:00:00.000Z",
            "2026-12-10T22:15:00.000Z",
            None,
            12,
            0,
            1,
            0,
        ),
        make(
            1007,
            "Math Challenge",
            "Quick-fire multiplication practice.",
            "Answer as many questions as you can in 60 seconds.",
            false,
            false,
            "2025-11-11T09:30:00.000Z",
            "2026-07-01T12:00:00.000Z",
            None,
            3,
            0,
            0,
            0,
        ),
        make(
            1008,
            "Tower Defense WIP",
            "Place towers along the path and defend the base.",
            "",
            false,
            false,
            "2026-05-19T15:20:00.000Z",
            "2026-06-14T17:45:00.000Z",
            None,
            0,
            0,
            0,
            0,
        ),
        make(
            1009,
            "Storybook",
            "An interactive story with two endings.",
            "Click the page to turn it.",
            false,
            false,
            "2026-03-03T18:00:00.000Z",
            "2026-05-28T20:05:00.000Z",
            None,
            7,
            1,
            2,
            0,
        ),
    ];

    let trashed = vec![
        make(
            1010,
            "Old Test",
            "An early prototype that was moved to the trash.",
            "",
            false,
            true,
            "2024-12-01T08:00:00.000Z",
            "2025-01-10T11:30:00.000Z",
            None,
            2,
            0,
            0,
            0,
        ),
        make(
            1011,
            "Broken Clone",
            "A remix experiment with a few rough edges.",
            "",
            false,
            true,
            "2025-02-14T16:45:00.000Z",
            "2025-03-01T09:20:00.000Z",
            None,
            1,
            0,
            0,
            0,
        ),
    ];

    let mut all = Vec::new();
    all.extend(shared.iter().cloned());
    all.extend(unshared.iter().cloned());

    let mut tabs = BTreeMap::new();
    tabs.insert(ProjectKind::All, all);
    tabs.insert(ProjectKind::Shared, shared);
    tabs.insert(ProjectKind::NotShared, unshared);
    tabs.insert(ProjectKind::Trashed, trashed);
    tabs
}

fn demo_pixels(seed: u64) -> Pixels {
    // Muted, low-chroma cover art that sits calmly on both light and dark panels.
    // Medium-dark OKLCH duotone per project id with a soft glow, subtle band and fixed noise.
    let (w, h) = (256u32, 144u32);
    let hue = crate::theme::placeholder_hue(seed);
    let a = rune::oklch(0.62, 0.075, hue);
    let b = rune::oklch(0.47, 0.065, hue + 38.0);
    let sheen = rune::oklch(0.80, 0.06, hue + 12.0);
    let mut state = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(0xA5A5_5A5A_1234_5678);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let ty = y as f32 / (h - 1) as f32;
        for x in 0..w {
            let tx = x as f32 / (w - 1) as f32;
            let diag = (ty * 0.65 + tx * 0.35).clamp(0.0, 1.0);

            // Soft radial highlight drifting near the upper-left of each tile.
            let dx = (tx - 0.28) / 0.55;
            let dy = (ty - 0.22) / 0.62;
            let glow = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let glow = glow * glow * 0.28;

            // Faint diagonal sheen band for a hint of depth.
            let band = ((tx * 3.1 + ty * 1.7 + hue * 0.01).sin() * 0.5 + 0.5) * 0.05;

            let mut r = a.r + (b.r - a.r) * diag;
            let mut g = a.g + (b.g - a.g) * diag;
            let mut bl = a.b + (b.b - a.b) * diag;
            let mix = (glow + band).clamp(0.0, 0.55);
            r += (sheen.r - r) * mix;
            g += (sheen.g - g) * mix;
            bl += (sheen.b - bl) * mix;

            // Deterministic per-pixel grain (xorshift), very low amplitude.
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let grain = ((state >> 32) as u32 as f32 / u32::MAX as f32 - 0.5) * 0.022;
            r += grain;
            g += grain;
            bl += grain;

            rgba.push((r.clamp(0.0, 1.0) * 255.0).round() as u8);
            rgba.push((g.clamp(0.0, 1.0) * 255.0).round() as u8);
            rgba.push((bl.clamp(0.0, 1.0) * 255.0).round() as u8);
            rgba.push(255);
        }
    }
    Pixels::from_rgba(w, h, rgba)
}

fn seed_explorer(s: &mut State) {
    s.booted = true;
    s.phase = Phase::Explorer;
    s.lang = Lang::Ja;
    s.theme_pref = ThemePref::System;
    s.settings = Settings {
        lang: Lang::Ja,
        theme: ThemePref::System,
        last_account: Some(DEMO_ACCOUNT.to_string()),
        ..Settings::default()
    };
    s.accounts = demo_accounts();
    s.active = Some(DEMO_ACCOUNT.to_string());
    s.login_gate = false;
    s.login_tab = LoginTab::Password;
    s.login_username = TextEdit::new(String::new());
    s.login_password = SecretInput::empty();
    s.login_session = TextEdit::new(String::new());
    s.login_busy = false;
    s.login_error = None;
    s.pending_relogin = None;
    s.history = HistoryFile::default();
    s.tab = ProjectKind::All;
    s.projects = seed_projects();
    s.lists_loading = false;
    s.lists_refreshing = false;
    s.lists_error = None;
    s.lists_auth_error = false;
    s.lists_offline = false;
    s.live_loaded = true;
    s.pending_reload = false;
    s.fetched_at = Some("2026-12-15T13:40:00.000Z".to_string());
    s.manual_refresh = false;
    s.query = TextEdit::new(String::new());
    s.sort = SortKey::Modified;
    s.sort_asc = false;
    s.selection.clear();
    s.focused = None;
    s.anchor = None;
    s.thumbs.clear();
    for id in [
        1001u64, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011,
    ] {
        s.thumbs.insert(id, demo_pixels(id));
    }
    s.thumb_pending.clear();
    s.thumb_failed.clear();
    s.modal = None;
    s.op = None;
    s.jobs.clear();
    s.jobs_open = false;
    s.toast = None;
    s.toast_deadline = None;
    s.drop_hover = false;
    s.upload_request_seq = 0;
    s.pending_upload_request = None;
    s.remove_pending = None;
    s.edit_pending_title = None;
}

fn scene_login(s: &mut State) {
    s.booted = true;
    s.phase = Phase::Login;
    s.login_gate = false;
    s.lang = Lang::Ja;
    s.theme_pref = ThemePref::System;
    s.settings = Settings {
        lang: Lang::Ja,
        theme: ThemePref::System,
        last_account: None,
        ..Settings::default()
    };
    s.accounts.clear();
    s.active = None;
    s.history = HistoryFile::default();
    s.login_tab = LoginTab::Password;
    s.login_username = TextEdit::new(String::new());
    s.login_password = SecretInput::empty();
    s.login_session = TextEdit::new(String::new());
    s.login_busy = false;
    s.login_error = None;
    s.pending_relogin = None;
    s.tab = ProjectKind::All;
    s.projects.clear();
    s.lists_loading = false;
    s.lists_refreshing = false;
    s.lists_error = None;
    s.lists_auth_error = false;
    s.lists_offline = false;
    s.live_loaded = false;
    s.pending_reload = false;
    s.fetched_at = None;
    s.manual_refresh = false;
    s.query = TextEdit::new(String::new());
    s.sort = SortKey::Modified;
    s.sort_asc = false;
    s.selection.clear();
    s.focused = None;
    s.anchor = None;
    s.thumbs.clear();
    s.thumb_pending.clear();
    s.thumb_failed.clear();
    s.modal = None;
    s.op = None;
    s.toast = None;
    s.toast_deadline = None;
    s.drop_hover = false;
    s.upload_request_seq = 0;
    s.pending_upload_request = None;
    s.remove_pending = None;
    s.edit_pending_title = None;
}

fn scene_gate(s: &mut State) {
    scene_login(s);
    s.login_gate = true;
    s.accounts = demo_accounts();
    s.active = Some(DEMO_ACCOUNT.to_string());
}

fn scene_explorer(s: &mut State) {
    seed_explorer(s);
}

fn scene_toast(s: &mut State) {
    seed_explorer(s);
    s.toast = Some(Toast {
        text: t(Lang::Ja, "toast.refreshed").to_string(),
        kind: ToastKind::Info,
    });
    s.toast_deadline = None;
}

fn scene_selected(s: &mut State) {
    seed_explorer(s);
    let ids: Vec<u64> = s.visible().iter().map(|p| p.id).collect();
    if let Some(first) = ids.first().copied() {
        s.focused = Some(first);
        s.anchor = Some(first);
        s.selection.insert(first);
    }
    if let Some(second) = ids.get(1).copied() {
        s.selection.insert(second);
    }
}

fn scene_trash(s: &mut State) {
    seed_explorer(s);
    s.tab = ProjectKind::Trashed;
    let ids: Vec<u64> = s.visible().iter().map(|p| p.id).collect();
    if let Some(first) = ids.first().copied() {
        s.focused = Some(first);
        s.anchor = Some(first);
        s.selection.insert(first);
    }
}

fn scene_confirm_delete(s: &mut State) {
    seed_explorer(s);
    s.tab = ProjectKind::Trashed;
    let ids: Vec<u64> = s.visible().iter().map(|p| p.id).collect();
    if let Some(first) = ids.first().copied() {
        s.focused = Some(first);
        s.anchor = Some(first);
    }
    for id in &ids {
        s.selection.insert(*id);
    }
    s.modal = Some(Modal::Confirm(ConfirmState {
        action: BulkAction::DeleteForever,
        ids,
    }));
}

fn scene_confirm_share(s: &mut State) {
    seed_explorer(s);
    let ids: Vec<u64> = s.visible().iter().take(7).map(|p| p.id).collect();
    for id in &ids {
        s.selection.insert(*id);
    }
    s.modal = Some(Modal::Confirm(ConfirmState {
        action: BulkAction::Share,
        ids,
    }));
}

fn scene_list(s: &mut State) {
    scene_selected(s);
    s.settings.view = ViewMode::List;
}

fn scene_sort_menu(s: &mut State) {
    seed_explorer(s);
    s.sort_menu_open = true;
}

fn scene_upload(s: &mut State) {
    seed_explorer(s);
    let update_id = DEMO_UPDATE_ID;
    let update_title = s
        .find_project(update_id)
        .map(|p| p.title.clone())
        .unwrap_or_else(|| "Pixel Painter".to_string());
    let candidates = vec![
        UploadCandidate {
            source_name: "New Game.sb3".to_string(),
            title: "New Game".to_string(),
            project_id: None,
            from_meta: false,
            size: 4,
            bytes: Some(Arc::<[u8]>::from(b"demo".as_slice())),
            error: None,
            selected: true,
            target: UploadTarget::New,
        },
        UploadCandidate {
            source_name: format!("{update_id}_{update_title}.sb3"),
            title: update_title,
            project_id: Some(update_id),
            from_meta: true,
            size: 9,
            bytes: Some(Arc::<[u8]>::from(b"demo-meta".as_slice())),
            error: None,
            selected: true,
            target: UploadTarget::Update(update_id),
        },
        UploadCandidate {
            source_name: "Broken.sb3".to_string(),
            title: "Broken".to_string(),
            project_id: None,
            from_meta: false,
            size: 0,
            bytes: None,
            error: Some("project.json が見つかりません".to_string()),
            selected: false,
            target: UploadTarget::New,
        },
    ];
    s.modal = Some(Modal::Upload(UploadState {
        phase: UploadPhase::Ready,
        candidates,
        results: Vec::new(),
        auth_failed: false,
        error: None,
        preparing: false,
        confirming: false,
    }));
}

fn demo_job(
    id: JobId,
    kind: JobKind,
    label: &str,
    status: JobStatus,
    done: usize,
    total: usize,
    current: &str,
    summary: Option<String>,
) -> Job {
    Job {
        id,
        kind,
        label: label.to_string(),
        account: "griffpatch".to_string(),
        session: String::new(),
        status,
        done,
        total,
        current: current.to_string(),
        summary,
        payload: None,
        sent: Vec::new(),
        results: Vec::new(),
    }
}

fn seed_jobs(s: &mut State) {
    let lang = s.lang;
    let wait_until = crate::model::now_ms() + 42_000;
    s.jobs = vec![
        demo_job(
            1,
            JobKind::Single,
            "Pixel Painter",
            JobStatus::Done,
            1,
            1,
            "",
            Some(tf(
                lang,
                "export.single_done",
                &[("path", "~/Downloads/1004-Pixel Painter.sb3")],
            )),
        ),
        demo_job(
            2,
            JobKind::Export,
            "scratchuploader-griffpatch-20261216-1402.zip",
            JobStatus::Running,
            7,
            12,
            "Beat Maker",
            None,
        ),
        demo_job(
            3,
            JobKind::Upload,
            &tf(lang, "jobs.upload_label", &[("n", "3")]),
            JobStatus::Waiting {
                until_ms: wait_until,
            },
            1,
            3,
            "New Game",
            None,
        ),
        demo_job(
            4,
            JobKind::Single,
            "Space Run",
            JobStatus::Queued,
            0,
            1,
            "",
            None,
        ),
    ];
    s.next_job = 5;
}

fn scene_jobs(s: &mut State) {
    seed_explorer(s);
    seed_jobs(s);
    s.jobs_open = true;
}

fn scene_jobs_collapsed(s: &mut State) {
    seed_explorer(s);
    seed_jobs(s);
    s.jobs_open = false;
}

fn scene_upload_done(s: &mut State) {
    seed_explorer(s);
    let update_id = DEMO_UPDATE_ID;
    let update_title = s
        .find_project(update_id)
        .map(|p| p.title.clone())
        .unwrap_or_else(|| "Pixel Painter".to_string());
    let results = vec![
        UploadResult {
            title: "New Game".to_string(),
            target: UploadTarget::New,
            project_id: Some(9001),
            error: None,
            auth: false,
        },
        UploadResult {
            title: update_title,
            target: UploadTarget::Update(update_id),
            project_id: Some(update_id),
            error: None,
            auth: false,
        },
        UploadResult {
            title: "Broken".to_string(),
            target: UploadTarget::New,
            project_id: None,
            error: Some(scapi::ScapiError::Http {
                status: 500,
                message: "Internal Server Error".to_string(),
            }),
            auth: false,
        },
    ];
    s.modal = Some(Modal::Upload(UploadState {
        phase: UploadPhase::Done,
        candidates: Vec::new(),
        results,
        auth_failed: false,
        error: None,
        preparing: false,
        confirming: false,
    }));
}

fn scene_accounts(s: &mut State) {
    seed_explorer(s);
    s.modal = Some(Modal::Accounts);
}

fn demo_history() -> HistoryFile {
    HistoryFile {
        entries: vec![
            HistoryEntry {
                id: "h1".to_string(),
                time: "2026-12-15T14:10:00.000Z".to_string(),
                path: "~/Downloads/scratchuploader-alice-20261215-1410.zip".to_string(),
                account: DEMO_ACCOUNT.to_string(),
                kind: "zip".to_string(),
                count: 3,
                project_ids: vec![1001, 1002, 1003],
                titles: vec![
                    "Pixel Painter".to_string(),
                    "Space Race".to_string(),
                    "Ocean Quiz".to_string(),
                ],
            },
            HistoryEntry {
                id: "h2".to_string(),
                time: "2026-12-13T09:25:00.000Z".to_string(),
                path: "~/Downloads/1004_Beat Maker.sb3".to_string(),
                account: DEMO_ACCOUNT.to_string(),
                kind: "single".to_string(),
                count: 1,
                project_ids: vec![1004],
                titles: vec!["Beat Maker".to_string()],
            },
            HistoryEntry {
                id: "h3".to_string(),
                time: "2026-12-10T18:45:00.000Z".to_string(),
                path: "~/Downloads/scratchuploader-alice-20261210-1845.zip".to_string(),
                account: DEMO_ACCOUNT.to_string(),
                kind: "zip".to_string(),
                count: 2,
                project_ids: vec![1005, 1006],
                titles: vec!["Cave Explorer".to_string(), "Draft Platformer".to_string()],
            },
        ],
    }
}

fn scene_history(s: &mut State) {
    seed_explorer(s);
    s.history = demo_history();
    s.modal = Some(Modal::History);
}

fn scene_settings(s: &mut State) {
    seed_explorer(s);
    s.modal = Some(Modal::Settings);
}

fn scene_edit(s: &mut State) {
    seed_explorer(s);
    let id = DEMO_UPDATE_ID;
    if let Some(title) = s.find_project(id).map(|p| p.title.clone()) {
        s.focused = Some(id);
        s.anchor = Some(id);
        s.selection.insert(id);
        s.modal = Some(Modal::Edit(EditState {
            project_id: id,
            original_title: title.clone(),
            title: TextEdit::new(title),
            busy: false,
            error: None,
            confirming: false,
        }));
    }
}

fn scene_from_url(s: &mut State) {
    seed_explorer(s);
    s.modal = Some(Modal::FromUrl(FromUrlState::new(
        "https://scratch.mit.edu/projects/1015038561/",
    )));
}

fn scene_offline(s: &mut State) {
    seed_explorer(s);
    s.lists_offline = true;
    s.lists_error = None;
}

fn scene_empty(s: &mut State) {
    seed_explorer(s);
    let mut tabs = BTreeMap::new();
    for kind in PROJECT_KINDS {
        tabs.insert(kind, Vec::<Project>::new());
    }
    s.projects = tabs;
    s.fetched_at = Some("2026-12-15T13:40:00.000Z".to_string());
    s.thumbs.clear();
    s.thumb_pending.clear();
    s.thumb_failed.clear();
}

fn scene_search_empty(s: &mut State) {
    seed_explorer(s);
    s.query = TextEdit::new("zzz".to_string());
}

fn scene_auth_error(s: &mut State) {
    seed_explorer(s);
    if let Some(acc) = s
        .accounts
        .iter_mut()
        .find(|a| a.meta.username.eq_ignore_ascii_case(DEMO_ACCOUNT))
    {
        acc.session_id = None;
        acc.needs_login = true;
    }
    let mut tabs = BTreeMap::new();
    for kind in PROJECT_KINDS {
        tabs.insert(kind, Vec::<Project>::new());
    }
    s.projects = tabs;
    s.fetched_at = None;
    s.lists_loading = false;
    s.lists_refreshing = false;
    s.lists_offline = false;
    s.lists_auth_error = true;
    s.lists_error = None;
    s.live_loaded = false;
    s.selection.clear();
    s.focused = None;
    s.anchor = None;
    s.thumbs.clear();
    s.thumb_pending.clear();
    s.thumb_failed.clear();
}

pub const SCENES: &'static [(&'static str, fn(&mut State))] = &[
    ("login", scene_login),
    ("gate", scene_gate),
    ("explorer", scene_explorer),
    ("selected", scene_selected),
    ("trash", scene_trash),
    ("confirm-delete", scene_confirm_delete),
    ("confirm-share", scene_confirm_share),
    ("list", scene_list),
    ("sort-menu", scene_sort_menu),
    ("upload", scene_upload),
    ("jobs", scene_jobs),
    ("jobs-collapsed", scene_jobs_collapsed),
    ("upload-done", scene_upload_done),
    ("toast", scene_toast),
    ("accounts", scene_accounts),
    ("history", scene_history),
    ("settings", scene_settings),
    ("edit", scene_edit),
    ("from-url", scene_from_url),
    ("offline", scene_offline),
    ("empty", scene_empty),
    ("search-empty", scene_search_empty),
    ("auth-error", scene_auth_error),
];
