//! Async Scratch API client.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use reqwest::header::{
    CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, SET_COOKIE, USER_AGENT,
};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::cancel::CancelToken;
use crate::download::{self, DownloadedProject, Plan};
use crate::error::{Result, ScapiError};
use crate::limiter::RateLimiter;
use crate::project::{MetadataPatch, Project, ProjectKind};
use crate::sb3::{self, UnpackedSb3};
use crate::session::{AccountSession, SessionInfo, decode_session_id};

const USER_AGENT_VALUE: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/75.0.3770.142 Safari/537.36";
/// How many asset requests one download or upload keeps going at once. The shared
/// [`RateLimiter`] decides how fast they actually leave.
const ASSET_CONCURRENCY: usize = 64;
/// How many project-list pages are asked for at once while listing.
const LIST_PAGE_WINDOW: u32 = 10;
/// The most pages a listing reads.
const LIST_MAX_PAGES: u32 = 500;
/// How many times a request is tried again after a 429, a 5xx or a dropped connection.
const DEFAULT_MAX_RETRIES: u32 = 4;
/// How long one download may take. Big projects over a slow line need more than the minute other
/// requests get; a connection that goes quiet is still dropped after [`QUIET_TIMEOUT`].
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// The longest a response may go without sending anything.
const QUIET_TIMEOUT: Duration = Duration::from_secs(60);
/// How many fresh tokens a project download asks for before its refusal counts.
const TOKEN_TRIES: u32 = 4;
/// How often an asset that doesn't match its name is fetched again.
const ASSET_CHECKS: u32 = 4;
/// The first wait before trying again; it doubles with each attempt.
const RETRY_BASE: Duration = Duration::from_millis(500);
/// The longest a 429 holds every request back.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);
/// The first pause after a 429; it doubles with each 429 in a row.
const RATE_LIMIT_BASE: Duration = Duration::from_secs(1);
/// 429s get this many tries more than other failures, since waiting is all they need.
const EXTRA_RATE_LIMIT_RETRIES: u32 = 2;

/// How project creation is paced, measured against the real site in December 2026.
///
/// Scratch limits `POST projects.scratch.mit.edu` far harder than anything else, in two layers:
/// the project server answers 403 (with an empty message, exactly like an expired session) to
/// the seventh creation in a quick run, and the CDN in front answers 429 once there are more
/// than about six in a minute. The CDN then refuses every creation for ten minutes from that
/// moment; asking again meanwhile neither helps nor makes it longer. Staying under the limit
/// is much faster than running into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateLimits {
    /// The shortest gap between two creations.
    pub min_gap: Duration,
    /// The stretch of time `per_window` counts over.
    pub window: Duration,
    /// How many creations may go out within `window`.
    pub per_window: usize,
    /// How long to stay quiet after a 403 while the session still works.
    pub refused_wait: Duration,
    /// How long to wait between tries after a 429. The limit may have closed long before this
    /// app ran into it, so asking now and then beats always waiting the full ten minutes.
    pub limited_wait: Duration,
    /// How many times one creation sits a limit out before giving up.
    pub max_waits: u32,
}

impl Default for CreateLimits {
    fn default() -> Self {
        Self {
            min_gap: Duration::from_secs(3),
            window: Duration::from_secs(62),
            per_window: 5,
            refused_wait: Duration::from_secs(75),
            limited_wait: Duration::from_secs(120),
            max_waits: 7,
        }
    }
}

/// 403s in a row, each after a wait and with a working session, before a creation counts as
/// really refused rather than sent too early.
const CREATE_MAX_REFUSALS: u32 = 3;
/// Dropped connections or server errors one creation tries again after.
const CREATE_MAX_DROPS: u32 = 3;

/// Costumes and sounds already fetched, shared between the projects of one export so an asset
/// several projects use is downloaded once.
pub type AssetCache = Arc<Mutex<HashMap<String, Arc<Vec<u8>>>>>;
const LOGIN_COOKIE: &str = "scratchcsrftoken=a; scratchlanguage=en";

/// Base URLs used by the Scratch API client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScratchEndpoints {
    /// Main site base URL (default `https://scratch.mit.edu`).
    pub site: String,
    /// API base URL (default `https://api.scratch.mit.edu`).
    pub api: String,
    /// Project server base URL (default `https://projects.scratch.mit.edu`).
    pub projects: String,
    /// Uploads base URL (default `https://uploads.scratch.mit.edu`).
    pub uploads: String,
    /// Asset server base URL for costumes and sounds (default `https://assets.scratch.mit.edu`).
    pub assets: String,
}

impl Default for ScratchEndpoints {
    fn default() -> Self {
        Self {
            site: "https://scratch.mit.edu".to_string(),
            api: "https://api.scratch.mit.edu".to_string(),
            projects: "https://projects.scratch.mit.edu".to_string(),
            uploads: "https://uploads.scratch.mit.edu".to_string(),
            assets: "https://assets.scratch.mit.edu".to_string(),
        }
    }
}

/// Async client for Scratch session/auth and project management endpoints.
#[derive(Clone, Debug)]
pub struct ScratchClient {
    http: Client,
    endpoints: ScratchEndpoints,
    session_id: Option<String>,
    token: Arc<RwLock<Option<String>>>,
    max_retries: u32,
    asset_cache: Option<AssetCache>,
    /// Assets already on the asset server, so a batch sends a shared costume once.
    sent_assets: Arc<Mutex<HashSet<String>>>,
    create_limits: CreateLimits,
    /// A pace of its own for creations, set with [`Self::with_create_limits`]. Without one,
    /// every client aimed at the same project server shares a pace.
    own_gate: Option<Arc<CreateGate>>,
}

impl Default for ScratchClient {
    fn default() -> Self {
        Self {
            http: build_http_client(),
            endpoints: ScratchEndpoints::default(),
            session_id: None,
            token: Arc::new(RwLock::new(None)),
            max_retries: DEFAULT_MAX_RETRIES,
            asset_cache: None,
            sent_assets: Arc::default(),
            create_limits: CreateLimits::default(),
            own_gate: None,
        }
    }
}

impl ScratchClient {
    /// Creates a client targeting the real Scratch endpoints.
    pub fn new() -> Result<Self> {
        Self::with_endpoints(ScratchEndpoints::default())
    }

    /// Creates a client targeting custom endpoints.
    pub fn with_endpoints(endpoints: ScratchEndpoints) -> Result<Self> {
        Ok(Self {
            http: build_http_client(),
            endpoints,
            session_id: None,
            token: Arc::new(RwLock::new(None)),
            max_retries: DEFAULT_MAX_RETRIES,
            asset_cache: None,
            sent_assets: Arc::default(),
            create_limits: CreateLimits::default(),
            own_gate: None,
        })
    }

    /// Creates a client configured with a session id using real Scratch endpoints.
    pub fn session_from_id(session_id: &str) -> Result<Self> {
        Self::with_session_id(session_id)
    }

    /// Creates a client configured with a session id using real Scratch endpoints.
    pub fn with_session_id(session_id: &str) -> Result<Self> {
        Self::from_session(session_id, ScratchEndpoints::default())
    }

    /// Creates a client configured with a session id and custom endpoints.
    pub fn from_session(session_id: &str, endpoints: ScratchEndpoints) -> Result<Self> {
        let token = decode_session_id(session_id).ok().and_then(|d| d.token);
        Ok(Self {
            http: build_http_client(),
            endpoints,
            session_id: Some(session_id.to_string()),
            token: Arc::new(RwLock::new(token)),
            max_retries: DEFAULT_MAX_RETRIES,
            asset_cache: None,
            sent_assets: Arc::default(),
            create_limits: CreateLimits::default(),
            own_gate: None,
        })
    }

    /// Sets how many times a request is tried again after a 429, a 5xx or a network error.
    pub fn with_max_retries(mut self, retries: u32) -> Self {
        self.max_retries = retries;
        self
    }

    /// Replaces how project creation is paced. The client then keeps its own record of what it
    /// created, apart from other clients aimed at the same server.
    pub fn with_create_limits(mut self, limits: CreateLimits) -> Self {
        self.create_limits = limits;
        self.own_gate = Some(Arc::new(CreateGate::new()));
        self
    }

    /// Shares downloaded costumes and sounds through `cache`, so projects that use the same
    /// asset fetch it once.
    pub fn with_asset_cache(mut self, cache: AssetCache) -> Self {
        self.asset_cache = Some(cache);
        self
    }

    /// Sends one request through the shared rate limiter, trying again on 429s, server errors
    /// and dropped connections.
    ///
    /// A 429 pauses every request in the process, longer each time. Requests that aren't safe
    /// to repeat (POSTs) are only retried after a 429, which Scratch sends before doing
    /// anything, or when the connection was never made.
    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        let repeatable = request
            .try_clone()
            .and_then(|r| r.build().ok())
            .is_some_and(|r| matches!(r.method().as_str(), "GET" | "HEAD" | "PUT" | "DELETE"));
        self.send_with(request, repeatable).await
    }

    /// [`send`](Self::send) for a request the caller knows is (or isn't) safe to repeat.
    async fn send_with(&self, request: RequestBuilder, repeatable: bool) -> Result<Response> {
        let limiter = RateLimiter::global();
        let max_rate_limits = match self.max_retries {
            0 => 0,
            n => n + EXTRA_RATE_LIMIT_RETRIES,
        };
        let mut attempt = 0u32;
        let mut rate_limits = 0u32;
        let mut pending = Some(request);
        loop {
            let current = pending.take().expect("a request is always pending");
            let spare = current.try_clone();
            let result = self.send_once(current).await;
            let retry = match &result {
                Ok(response) if response.status() == StatusCode::TOO_MANY_REQUESTS => {
                    limiter.back_off(rate_limit_pause(retry_after(response), rate_limits));
                    rate_limits += 1;
                    rate_limits <= max_rate_limits
                }
                Ok(response) => repeatable && is_transient(response.status()),
                Err(err) => err.is_connect() || (repeatable && is_dropped(err)),
            };
            let limited = matches!(&result, Ok(r) if r.status() == StatusCode::TOO_MANY_REQUESTS);
            match spare {
                // The shared limiter already holds the next try back.
                Some(spare) if retry && limited => pending = Some(spare),
                Some(spare) if retry && attempt < self.max_retries => {
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                    pending = Some(spare);
                }
                _ => return result.map_err(network_error),
            }
        }
    }

    /// Sends a request exactly once, taking its turn in the shared rate limiter.
    async fn send_once(&self, request: RequestBuilder) -> reqwest::Result<Response> {
        let _slot = RateLimiter::global().acquire().await;
        request.send().await
    }

    /// Returns the endpoints the client is configured to use.
    pub fn endpoints(&self) -> &ScratchEndpoints {
        &self.endpoints
    }

    /// Returns the configured session id, if any.
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// Logs in with username and password against the real Scratch endpoints.
    pub async fn login(username: &str, password: &str) -> Result<AccountSession> {
        Self::login_with_endpoints(username, password, ScratchEndpoints::default()).await
    }

    /// Logs in with username and password against custom endpoints.
    pub async fn login_with_endpoints(
        username: &str,
        password: &str,
        endpoints: ScratchEndpoints,
    ) -> Result<AccountSession> {
        let base = Self::with_endpoints(endpoints.clone())?;
        let url = format!("{}/login/", endpoints.site.trim_end_matches('/'));
        let headers = base.headers(false, Some(LOGIN_COOKIE));
        let response = base
            .send(
                base.http
                    .post(&url)
                    .headers(headers)
                    .json(&json!({ "username": username, "password": password })),
            )
            .await?;

        let status = response.status();
        let session_cookie = extract_session_cookie(response.headers());
        let body = response.text().await.unwrap_or_default();
        let parsed: Option<Value> = serde_json::from_str(&body).ok();
        let server_msg = parsed
            .as_ref()
            .and_then(|v| v.get("msg"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);

        if matches!(status.as_u16(), 400 | 401 | 403) {
            return Err(ScapiError::LoginFailed(
                server_msg.unwrap_or_else(|| format!("HTTP {}", status.as_u16())),
            ));
        }
        if !status.is_success() {
            return Err(status_error(status, &body));
        }
        let failed = match parsed.as_ref().and_then(|v| v.get("success")) {
            Some(Value::Number(n)) => n.as_i64() == Some(0),
            Some(Value::Bool(b)) => !*b,
            _ => false,
        };
        if failed {
            return Err(ScapiError::LoginFailed(
                server_msg.unwrap_or_else(|| "login failed".to_string()),
            ));
        }
        let Some(session_id) = session_cookie else {
            return Err(ScapiError::LoginFailed(
                server_msg.unwrap_or_else(|| "missing scratchsessionsid cookie".to_string()),
            ));
        };

        let client = Self::from_session(&session_id, endpoints)?;
        let info = client.session_info().await?;
        if let Some(token) = info.token.clone() {
            client.set_token(Some(token));
        }
        Ok(AccountSession {
            client,
            session_id,
            info,
        })
    }

    /// Validates a session id against the real Scratch endpoints via `GET /session/`.
    pub async fn with_session_id_info(session_id: &str) -> Result<AccountSession> {
        Self::session_from_id_with_endpoints(session_id, ScratchEndpoints::default()).await
    }

    /// Validates a session id against custom endpoints via `GET /session/`.
    pub async fn session_from_id_with_endpoints(
        session_id: &str,
        endpoints: ScratchEndpoints,
    ) -> Result<AccountSession> {
        let client = Self::from_session(session_id, endpoints)?;
        let info = client.session_info().await?;
        if let Some(token) = info.token.clone() {
            client.set_token(Some(token));
        }
        Ok(AccountSession {
            client,
            session_id: session_id.to_string(),
            info,
        })
    }

    /// Fetches and parses `GET {site}/session/`.
    pub async fn session_info(&self) -> Result<SessionInfo> {
        let url = format!("{}/session/", self.endpoints.site.trim_end_matches('/'));
        let response = self
            .send(self.http.get(&url).headers(self.headers(true, None)))
            .await?;
        if response.status().is_redirection() && is_login_redirect(&response) {
            return Err(ScapiError::Unauthorized("redirected to login".into()));
        }
        let status = response.status();
        let body = response.text().await.map_err(network_error)?;
        if !status.is_success() {
            return Err(status_error(status, &body));
        }
        let value: Value = serde_json::from_str(&body).map_err(|_| {
            ScapiError::InvalidResponse("session response is not valid JSON".into())
        })?;
        let info = SessionInfo::from_json(&value)?;
        if let Some(token) = info.token.clone() {
            self.set_token(Some(token));
        }
        Ok(info)
    }

    /// Asks Scratch whether this client's session still works. `None` means it couldn't be
    /// told (no connection, rate limited, server error), which is no reason to sign out.
    pub async fn session_alive(&self) -> Option<bool> {
        match self.session_info().await {
            Ok(_) => Some(true),
            Err(err) if err.is_auth_error() => Some(false),
            Err(_) => None,
        }
    }

    /// Settles what a 401 or 403 really means by asking `GET /session/`.
    ///
    /// Scratch answers an expired session and an account that is going too fast with the very
    /// same empty 403, so only `/session/` can tell them apart. Returns
    /// [`ScapiError::Unauthorized`] when the session is really gone and
    /// [`ScapiError::Forbidden`] otherwise. Other errors come back unchanged.
    pub async fn check_auth_error(&self, err: ScapiError) -> ScapiError {
        let (ScapiError::Unauthorized(message)
        | ScapiError::InvalidSession(message)
        | ScapiError::Forbidden(message)) = &err
        else {
            return err;
        };
        match self.session_alive().await {
            Some(false) => ScapiError::Unauthorized(message.clone()),
            _ => ScapiError::Forbidden(message.clone()),
        }
    }

    /// Lists one page of the authenticated user's projects.
    pub async fn list_projects_page(&self, kind: ProjectKind, page: u32) -> Result<Vec<Project>> {
        let url = format!(
            "{}/site-api/projects/{}/?page={}",
            self.endpoints.site.trim_end_matches('/'),
            kind.list_segment(),
            page
        );
        let response = self
            .send(self.http.get(&url).headers(self.headers(true, None)))
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        let response = check_response(response).await?;
        let body = response.text().await.map_err(network_error)?;
        let value: Value = serde_json::from_str(&body)
            .map_err(|e| ScapiError::InvalidResponse(format!("invalid project list JSON: {e}")))?;
        let items = value
            .as_array()
            .ok_or_else(|| ScapiError::InvalidResponse("project list is not an array".into()))?;
        let mut projects = Vec::with_capacity(items.len());
        for item in items {
            projects.push(Project::from_old_item(item, &self.endpoints.uploads)?);
        }
        Ok(projects)
    }

    /// Lists all pages of the authenticated user's projects (up to 500 pages).
    ///
    /// After the first page, pages are asked for [`LIST_PAGE_WINDOW`] at a time. The list ends
    /// at the first empty page, or at a page shorter than the first one.
    pub async fn list_projects(&self, kind: ProjectKind) -> Result<Vec<Project>> {
        let first = self.list_projects_page(kind, 1).await?;
        let page_size = first.len();
        let mut all = first;
        if page_size == 0 {
            return Ok(all);
        }
        let mut next = 2u32;
        while next <= LIST_MAX_PAGES {
            let last = (next + LIST_PAGE_WINDOW - 1).min(LIST_MAX_PAGES);
            let mut set = tokio::task::JoinSet::new();
            for page in next..=last {
                let client = self.clone();
                set.spawn(async move { (page, client.list_projects_page(kind, page).await) });
            }
            let mut pages: BTreeMap<u32, Vec<Project>> = BTreeMap::new();
            while let Some(joined) = set.join_next().await {
                let (page, result) =
                    joined.map_err(|e| ScapiError::Io(format!("listing task failed: {e}")))?;
                match result {
                    Ok(list) => {
                        pages.insert(page, list);
                    }
                    Err(err) => {
                        set.abort_all();
                        return Err(err);
                    }
                }
            }
            for (_, list) in pages {
                let len = list.len();
                all.extend(list);
                if len < page_size {
                    return Ok(all);
                }
            }
            next = last + 1;
        }
        Ok(all)
    }

    /// Downloads a project's 480x360 thumbnail PNG.
    pub async fn fetch_thumbnail(&self, project_id: u64) -> Result<Vec<u8>> {
        let url = format!(
            "{}/get_image/project/{}_480x360.png",
            self.endpoints.uploads.trim_end_matches('/'),
            project_id
        );
        let response = self
            .send(self.http.get(&url).headers(self.headers(true, None)))
            .await?;
        let response = check_response(response).await?;
        let bytes = response.bytes().await.map_err(network_error)?;
        Ok(bytes.to_vec())
    }

    /// Reads a whole response, starting over when the connection breaks part way through.
    async fn get_bytes(&self, url: &str, include_session: bool) -> Result<Vec<u8>> {
        let mut attempt = 0;
        loop {
            let request = self
                .http
                .get(url)
                .headers(self.headers(include_session, None))
                .timeout(DOWNLOAD_TIMEOUT);
            let response = check_response(self.send(request).await?).await?;
            match response.bytes().await {
                Ok(bytes) => return Ok(bytes.to_vec()),
                Err(_) if attempt < self.max_retries => {
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
                Err(err) => return Err(network_error(err)),
            }
        }
    }

    /// Looks up any project the account may see by its id, for its title and author.
    pub async fn fetch_project(&self, project_id: u64) -> Result<Project> {
        Project::from_api(&self.fetch_metadata(project_id, false).await?)
    }

    /// `fresh` gets around copies in Scratch's CDN, which may hold an expired token.
    async fn fetch_metadata(&self, project_id: u64, fresh: bool) -> Result<Value> {
        let mut url = format!(
            "{}/projects/{}",
            self.endpoints.api.trim_end_matches('/'),
            project_id
        );
        if fresh {
            url = uncached(&url);
        }
        serde_json::from_slice(&self.get_bytes(&url, true).await?)
            .map_err(|e| ScapiError::InvalidResponse(format!("invalid project metadata: {e}")))
    }

    /// Downloads what the project server has for a project: `project.json`, or a whole file for
    /// some projects. Asks for a `project_token` when the project needs one, and for another
    /// when that one is refused.
    pub async fn fetch_project_json(&self, project_id: u64) -> Result<Vec<u8>> {
        let url = format!(
            "{}/{}",
            self.endpoints.projects.trim_end_matches('/'),
            project_id
        );
        let mut refused = match self.get_bytes(&url, true).await {
            Err(err) if is_refusal(&err) => err,
            result => return result,
        };
        for attempt in 0..TOKEN_TRIES {
            if attempt > 0 {
                tokio::time::sleep(backoff(attempt - 1)).await;
            }
            let meta = match self.fetch_metadata(project_id, attempt > 0).await {
                // Unshared or gone. One fresh look, in case the CDN hasn't caught up.
                Err(err) if attempt == 0 && is_refusal(&err) => {
                    refused = err;
                    continue;
                }
                result => result?,
            };
            let token = meta
                .get("project_token")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ScapiError::InvalidResponse("project metadata missing project_token".into())
                })?;
            let mut token_url = format!("{url}?token={}", urlencoding::encode(token));
            if attempt > 0 {
                token_url = uncached(&token_url);
            }
            match self.get_bytes(&token_url, true).await {
                Err(err) if is_refusal(&err) => refused = err,
                result => return result,
            }
        }
        Err(refused)
    }

    /// Downloads one costume or sound file from the asset server by its `md5ext`.
    ///
    /// With an asset cache set, an asset already fetched comes from the cache.
    pub async fn fetch_asset(&self, md5ext: &str) -> Result<Vec<u8>> {
        if let Some(cache) = &self.asset_cache
            && let Some(hit) = cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(md5ext)
                .cloned()
        {
            return Ok(hit.as_ref().clone());
        }
        let data = self.fetch_asset_uncached(md5ext).await?;
        if let Some(cache) = &self.asset_cache {
            cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(md5ext.to_string(), Arc::new(data.clone()));
        }
        Ok(data)
    }

    async fn fetch_asset_uncached(&self, name: &str) -> Result<Vec<u8>> {
        if !download::is_safe_asset_name(name) {
            return Err(ScapiError::InvalidProject(format!(
                "invalid asset name: {name}"
            )));
        }
        let url = format!(
            "{}/internalapi/asset/{}/get/",
            self.endpoints.assets.trim_end_matches('/'),
            urlencoding::encode(name)
        );
        let mut data = self.get_bytes(&url, false).await?;
        // A file that doesn't match its name was damaged on the way, or is simply like that on
        // the server. Getting the same bytes twice tells the two apart.
        for _ in 0..ASSET_CHECKS {
            if download::matches_name(name, &data) {
                return Ok(data);
            }
            let again = self.get_bytes(&uncached(&url), false).await?;
            if again == data {
                return Ok(data);
            }
            data = again;
        }
        Err(ScapiError::InvalidResponse(format!(
            "asset {name} arrives damaged"
        )))
    }

    /// Uploads one costume or sound file to the asset server under its `md5ext`.
    ///
    /// The server checks that the MD5 in the name matches the contents.
    pub async fn upload_asset(&self, md5ext: &str, data: &[u8]) -> Result<()> {
        if !sb3::is_valid_md5ext(md5ext) {
            return Err(ScapiError::InvalidProject(format!(
                "invalid asset name: {md5ext}"
            )));
        }
        let url = format!("{}/{}", self.endpoints.assets.trim_end_matches('/'), md5ext);
        // Named after its own contents, so sending it twice does no harm.
        let response = self
            .send_with(
                self.http
                    .post(&url)
                    .headers(self.headers(true, None))
                    .body(data.to_vec()),
                true,
            )
            .await?;
        let response = check_response(response).await?;
        let body = response.text().await.unwrap_or_default();
        if let Ok(value) = serde_json::from_str::<Value>(&body)
            && let Some(status) = value.get("status").and_then(Value::as_str)
            && !status.eq_ignore_ascii_case("ok")
        {
            return Err(ScapiError::InvalidResponse(format!(
                "asset upload for {md5ext} returned status {status}"
            )));
        }
        self.sent_assets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(md5ext.to_string());
        Ok(())
    }

    /// Downloads a project as a file Scratch can open: `.sb3`, or `.sb2` / `.sb` for projects
    /// last saved in an older version.
    ///
    /// The project server rarely holds more than `project.json`, so this also fetches every
    /// costume and sound from the asset server and packs them into an archive. Assets Scratch
    /// doesn't have are listed in [`DownloadedProject::missing`] instead of failing the project.
    pub async fn download_project(&self, project_id: u64) -> Result<DownloadedProject> {
        let payload = self.fetch_project_json(project_id).await?;
        let plan = blocking(move || Plan::read(payload)).await?;
        let fetched = self
            .run_asset_jobs(plan.names(), |client, name| async move {
                match client.fetch_asset(&name).await {
                    Err(err) if !is_missing(&err) => Err(err),
                    result => Ok((name, result)),
                }
            })
            .await?;
        let mut files = HashMap::new();
        let mut outage = None;
        for (name, result) in fetched {
            match result {
                Ok(data) => {
                    files.insert(name, data);
                }
                Err(err @ ScapiError::Http { status: 503, .. }) => outage = Some(err),
                Err(_) => {}
            }
        }
        // The asset server has answered 503 for files it doesn't have, but 503 for everything
        // is the server being down.
        if files.is_empty()
            && let Some(err) = outage
        {
            return Err(err);
        }
        blocking(move || plan.finish(files)).await
    }

    /// Uploads every asset of an unpacked project to the asset server, skipping those this
    /// client (or a clone of it) already sent for another project.
    async fn upload_assets(&self, unpacked: &UnpackedSb3) -> Result<()> {
        let sent = self
            .sent_assets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let jobs: Vec<(String, Vec<u8>)> = unpacked
            .assets
            .iter()
            .filter(|(name, _)| !sent.contains(*name))
            .map(|(name, data)| (name.clone(), data.clone()))
            .collect();
        self.run_asset_jobs(jobs, |client, (name, data)| async move {
            client.upload_asset(&name, &data).await
        })
        .await?;
        Ok(())
    }

    /// Runs asset requests with bounded concurrency and stops at the first error.
    async fn run_asset_jobs<I, O, F, Fut>(&self, items: Vec<I>, job: F) -> Result<Vec<O>>
    where
        I: Send + 'static,
        O: Send + 'static,
        F: Fn(ScratchClient, I) -> Fut,
        Fut: std::future::Future<Output = Result<O>> + Send + 'static,
    {
        let semaphore = Arc::new(tokio::sync::Semaphore::new(ASSET_CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        for item in items {
            let permit = semaphore.clone();
            let fut = job(self.clone(), item);
            set.spawn(async move {
                let _permit = permit.acquire_owned().await;
                fut.await
            });
        }
        let mut out = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(value)) => out.push(value),
                Ok(Err(err)) => {
                    set.abort_all();
                    return Err(err);
                }
                Err(err) => {
                    set.abort_all();
                    return Err(ScapiError::Io(format!("asset task failed: {err}")));
                }
            }
        }
        Ok(out)
    }

    /// Uploads `.sb3` bytes to an existing project id.
    ///
    /// Sends each costume and sound to the asset server first, then replaces
    /// the project's `project.json`.
    pub async fn upload_project(&self, project_id: u64, sb3: &[u8]) -> Result<()> {
        self.upload_project_with(project_id, sb3, &CancelToken::new())
            .await
    }

    /// [`upload_project`](Self::upload_project) that `cancel` can stop.
    ///
    /// Cancelling stops the asset uploads at once (stray assets are harmless). Once the
    /// project's own `project.json` is on its way it is allowed to land, so a cancel never
    /// leaves the project half replaced.
    pub async fn upload_project_with(
        &self,
        project_id: u64,
        sb3: &[u8],
        cancel: &CancelToken,
    ) -> Result<()> {
        let unpacked = sb3::unpack_sb3(sb3)?;
        cancel
            .run(self.upload_assets(&unpacked))
            .await
            .ok_or(ScapiError::Cancelled)??;
        if cancel.is_cancelled() {
            return Err(ScapiError::Cancelled);
        }
        let url = format!(
            "{}/{}",
            self.endpoints.projects.trim_end_matches('/'),
            project_id
        );
        let response = self
            .send(
                self.http
                    .put(&url)
                    .headers(self.headers(true, None))
                    .header(CONTENT_TYPE, "application/json")
                    .body(unpacked.project_json()),
            )
            .await?;
        check_response(response).await.map(|_| ())
    }

    /// Creates a new project from `.sb3` bytes and returns its project id.
    ///
    /// Sends each costume and sound to the asset server first, then posts the
    /// project's `project.json` to create it.
    pub async fn create_project(&self, title: &str, sb3: &[u8]) -> Result<u64> {
        self.create_project_with(title, sb3, &CancelToken::new(), &|_| {})
            .await
    }

    /// [`create_project`](Self::create_project) paced for Scratch's strict creation limit.
    ///
    /// Creations across the whole process go one at a time and stay within
    /// [`CreateLimits`]. When Scratch refuses one anyway, with a 429 or with a 403 while the
    /// session still works, nothing is sent until the limit has had time to lift; `on_wait`
    /// hears each wait so the UI can show it. `cancel` stops the asset uploads and any wait,
    /// but never a creation request already sent, so a cancel can't leave a project created
    /// without anyone knowing.
    ///
    /// Returns [`ScapiError::Unauthorized`] only when the session is really gone.
    pub async fn create_project_with(
        &self,
        title: &str,
        sb3: &[u8],
        cancel: &CancelToken,
        on_wait: &(dyn Fn(Duration) + Send + Sync),
    ) -> Result<u64> {
        let unpacked = sb3::unpack_sb3(sb3)?;
        cancel
            .run(self.upload_assets(&unpacked))
            .await
            .ok_or(ScapiError::Cancelled)??;
        let project_json = unpacked.project_json();
        let url = format!(
            "{}/?is_remix=0&title={}",
            self.endpoints.projects.trim_end_matches('/'),
            urlencoding::encode(title)
        );
        let gate = match &self.own_gate {
            Some(gate) => gate.clone(),
            None => CreateGate::for_server(&self.endpoints.projects),
        };
        let _turn = cancel
            .run(gate.turn.lock())
            .await
            .ok_or(ScapiError::Cancelled)?;
        // Project ids only ever grow, so after a dropped connection anything newer than this
        // with the same title is the project that request made.
        let newest = match gate.newest_id() {
            Some(id) => Some(id),
            None => cancel
                .run(self.newest_unshared_id())
                .await
                .ok_or(ScapiError::Cancelled)?,
        };
        let limits = &self.create_limits;
        let (mut waits, mut refusals, mut drops) = (0u32, 0u32, 0u32);
        loop {
            let wait = gate.wait_needed(limits);
            if !wait.is_zero() {
                on_wait(wait);
                cancel
                    .run(tokio::time::sleep(wait))
                    .await
                    .ok_or(ScapiError::Cancelled)?;
            }
            if cancel.is_cancelled() {
                return Err(ScapiError::Cancelled);
            }
            let result = self
                .send_once(
                    self.http
                        .post(&url)
                        .headers(self.headers(true, None))
                        .header(CONTENT_TYPE, "application/json")
                        .body(project_json.clone()),
                )
                .await;
            gate.sent();
            let err = match result {
                Ok(response) if response.status().is_success() => match response.text().await {
                    Ok(body) => {
                        let id = created_id(&body)?;
                        gate.created(id);
                        return Ok(id);
                    }
                    Err(err) => network_error(err),
                },
                Ok(response) => {
                    let status = response.status();
                    let asked = retry_after(&response);
                    let body = response.text().await.unwrap_or_default();
                    let err = status_error(status, &body);
                    match status.as_u16() {
                        429 => {
                            refusals = 0;
                            waits += 1;
                            if waits > limits.max_waits {
                                return Err(err);
                            }
                            gate.hold(limits.limited_wait.max(asked.unwrap_or_default()));
                            continue;
                        }
                        401 | 403 => {
                            let err = self.check_auth_error(err).await;
                            if err.is_auth_error() {
                                return Err(err);
                            }
                            refusals += 1;
                            waits += 1;
                            if refusals >= CREATE_MAX_REFUSALS || waits > limits.max_waits {
                                return Err(err);
                            }
                            gate.hold(limits.refused_wait * refusals);
                            continue;
                        }
                        _ if is_transient(status) => err,
                        _ => return Err(err),
                    }
                }
                Err(err) => network_error(err),
            };
            // The answer got lost, so the project may exist: look before making another.
            drops += 1;
            tokio::time::sleep(backoff(drops)).await;
            match self.find_created(title, newest).await {
                Some(Some(id)) => {
                    gate.created(id);
                    return Ok(id);
                }
                Some(None) if drops < CREATE_MAX_DROPS => {}
                // Not there after every try, or no way to tell: never risk a duplicate.
                _ => return Err(err),
            }
        }
    }

    /// The newest project id on the first page of unshared projects (0 when there are none).
    async fn newest_unshared_id(&self) -> Option<u64> {
        let page = self.list_projects_page(ProjectKind::NotShared, 1).await;
        page.ok()
            .map(|list| list.iter().map(|p| p.id).max().unwrap_or(0))
    }

    /// Looks for a project called `title` made after `newest`. The outer `None` means the list
    /// couldn't be read, so nobody knows.
    async fn find_created(&self, title: &str, newest: Option<u64>) -> Option<Option<u64>> {
        let newest = newest?;
        let page = self
            .list_projects_page(ProjectKind::NotShared, 1)
            .await
            .ok()?;
        Some(
            page.iter()
                .filter(|p| p.id > newest && p.title == title)
                .map(|p| p.id)
                .max(),
        )
    }

    /// Updates project metadata fields that are set in the patch.
    pub async fn update_metadata(&self, project_id: u64, patch: MetadataPatch) -> Result<()> {
        let url = format!(
            "{}/projects/{}",
            self.endpoints.api.trim_end_matches('/'),
            project_id
        );
        let response = self
            .send(
                self.http
                    .put(&url)
                    .headers(self.headers(true, None))
                    .json(&patch),
            )
            .await?;
        check_response(response).await.map(|_| ())
    }

    /// Shares or unshares a project via the proxy endpoint.
    pub async fn set_shared(&self, project_id: u64, shared: bool) -> Result<()> {
        let action = if shared { "share" } else { "unshare" };
        let url = format!(
            "{}/proxy/projects/{}/{}",
            self.endpoints.api.trim_end_matches('/'),
            project_id,
            action
        );
        let response = self
            .send(self.http.put(&url).headers(self.headers(true, None)))
            .await?;
        check_response(response).await.map(|_| ())
    }

    /// Moves a project to the trash (`true`) or restores it (`false`).
    pub async fn set_trashed(&self, project_id: u64, trashed: bool) -> Result<()> {
        let url = format!(
            "{}/site-api/projects/all/{}/",
            self.endpoints.site.trim_end_matches('/'),
            project_id
        );
        let visibility = if trashed { "trshbyusr" } else { "visible" };
        let response = self
            .send(
                self.http
                    .put(&url)
                    .headers(self.headers(true, None))
                    .json(&json!({ "visibility": visibility })),
            )
            .await?;
        check_response(response).await.map(|_| ())
    }

    /// Restores a project from the trash.
    pub async fn restore_project(&self, project_id: u64) -> Result<()> {
        self.set_trashed(project_id, false).await
    }

    /// Permanently deletes a project using the old site API.
    ///
    /// This endpoint is best-effort: Scratch may reject or ignore requests to
    /// delete trashed projects permanently, and success depends on server policy.
    pub async fn delete_project_forever(&self, project_id: u64) -> Result<()> {
        let url = format!(
            "{}/site-api/projects/all/{}/",
            self.endpoints.site.trim_end_matches('/'),
            project_id
        );
        let response = self
            .send(self.http.delete(&url).headers(self.headers(true, None)))
            .await?;
        check_response(response).await.map(|_| ())
    }

    /// Empties the authenticated user's trash and returns the deleted count.
    pub async fn empty_trash(&self, password: &str) -> Result<u64> {
        let url = format!(
            "{}/site-api/projects/trashed/empty/",
            self.endpoints.site.trim_end_matches('/')
        );
        let response = self
            .send(
                self.http
                    .put(&url)
                    .headers(self.headers(true, None))
                    .json(&json!({ "csrfmiddlewaretoken": "a", "password": password })),
            )
            .await?;
        let response = check_response(response).await?;
        let body = response.text().await.map_err(network_error)?;
        let value: Value = serde_json::from_str(&body)
            .map_err(|e| ScapiError::InvalidResponse(format!("invalid empty trash JSON: {e}")))?;
        Ok(value
            .get("trashed")
            .and_then(|v| match v {
                Value::Number(n) => n
                    .as_u64()
                    .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
                Value::String(s) => s.trim().parse::<u64>().ok(),
                _ => None,
            })
            .unwrap_or(0))
    }

    /// Posts to the logout endpoint with the current session.
    pub async fn logout(&self) -> Result<()> {
        let url = format!(
            "{}/accounts/logout/",
            self.endpoints.site.trim_end_matches('/')
        );
        let response = self
            .send(
                self.http
                    .post(&url)
                    .headers(self.headers(true, None))
                    .json(&json!({ "csrfmiddlewaretoken": "a" })),
            )
            .await?;
        check_response(response).await.map(|_| ())
    }

    fn set_token(&self, token: Option<String>) {
        let mut guard = self.token.write().unwrap_or_else(|e| e.into_inner());
        *guard = token;
    }

    fn headers(&self, include_session: bool, cookie_override: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(USER_AGENT_VALUE));
        headers.insert(
            HeaderName::from_static("x-csrftoken"),
            HeaderValue::from_static("a"),
        );
        headers.insert(
            HeaderName::from_static("x-requested-with"),
            HeaderValue::from_static("XMLHttpRequest"),
        );
        headers.insert(
            HeaderName::from_static("referer"),
            HeaderValue::from_static("https://scratch.mit.edu/"),
        );
        if include_session {
            if let Some(session_id) = &self.session_id {
                let cookie = format!(
                    "scratchsessionsid={session_id}; scratchcsrftoken=a; scratchlanguage=en"
                );
                if let Ok(value) = HeaderValue::from_str(&cookie) {
                    headers.insert(COOKIE, value);
                }
                let token = self.token.read().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
                    if let Ok(value) = HeaderValue::from_str(token.trim()) {
                        headers.insert(HeaderName::from_static("x-token"), value);
                    }
                }
            }
        }
        if let Some(cookie) = cookie_override {
            if let Ok(value) = HeaderValue::from_str(cookie) {
                headers.insert(COOKIE, value);
            }
        }
        headers
    }
}

/// One HTTP client for the whole process, so every [`ScratchClient`] shares its connection pool.
/// It keeps no cookies of its own; each request carries its account's session in its headers.
fn build_http_client() -> Client {
    static SHARED: OnceLock<Client> = OnceLock::new();
    SHARED.get_or_init(new_http_client).clone()
}

fn new_http_client() -> Client {
    Client::builder()
        .pool_max_idle_per_host(64)
        .timeout(Duration::from_secs(60))
        .read_timeout(QUIET_TIMEOUT)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.stop();
            }
            let url = attempt.url().as_str().to_ascii_lowercase();
            if url.contains("/accounts/login") || url.contains("/login/") || url.ends_with("/login")
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// Reads the new project's id out of a creation response.
fn created_id(body: &str) -> Result<u64> {
    let value: Value = serde_json::from_str(body)
        .map_err(|e| ScapiError::InvalidResponse(format!("invalid create response: {e}")))?;
    match value.get("content-name") {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
    .ok_or_else(|| {
        ScapiError::InvalidResponse("create response missing numeric content-name".into())
    })
}

/// Keeps project creations one at a time and spaced out across the whole process.
#[derive(Debug)]
struct CreateGate {
    turn: tokio::sync::Mutex<()>,
    pace: Mutex<CreatePace>,
}

#[derive(Debug, Default)]
struct CreatePace {
    /// When recent creations went out, oldest first.
    sent: VecDeque<Instant>,
    /// Nothing goes out before this, after Scratch refused one.
    hold_until: Option<Instant>,
    /// The id of the last project created here.
    newest_id: Option<u64>,
}

impl CreateGate {
    /// The gate for one project server; every client of this process aimed at it shares it.
    fn for_server(server: &str) -> Arc<CreateGate> {
        static GATES: OnceLock<Mutex<HashMap<String, Arc<CreateGate>>>> = OnceLock::new();
        let gates = GATES.get_or_init(Default::default);
        gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(server.to_string())
            .or_insert_with(|| Arc::new(CreateGate::new()))
            .clone()
    }

    fn new() -> Self {
        CreateGate {
            turn: tokio::sync::Mutex::new(()),
            pace: Mutex::default(),
        }
    }

    fn pace(&self) -> std::sync::MutexGuard<'_, CreatePace> {
        self.pace.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How long to wait before the next creation may go out.
    fn wait_needed(&self, limits: &CreateLimits) -> Duration {
        self.pace().wait_needed(limits, Instant::now())
    }

    /// A creation request just went out. Refused ones count too.
    fn sent(&self) {
        let mut pace = self.pace();
        pace.sent.push_back(Instant::now());
        while pace.sent.len() > 64 {
            pace.sent.pop_front();
        }
    }

    /// Scratch refused a creation: send nothing at all for `quiet`.
    fn hold(&self, quiet: Duration) {
        let until = Instant::now() + quiet;
        let mut pace = self.pace();
        if pace.hold_until.is_none_or(|t| t < until) {
            pace.hold_until = Some(until);
        }
    }

    fn created(&self, id: u64) {
        let mut pace = self.pace();
        pace.newest_id = pace.newest_id.max(Some(id));
    }

    fn newest_id(&self) -> Option<u64> {
        self.pace().newest_id
    }
}

impl CreatePace {
    fn wait_needed(&self, limits: &CreateLimits, now: Instant) -> Duration {
        let after_last = self.sent.back().map(|t| *t + limits.min_gap);
        // The creation `per_window` back has to leave the window first.
        let after_window = self
            .sent
            .len()
            .checked_sub(limits.per_window.max(1))
            .map(|i| self.sent[i] + limits.window);
        [after_last, after_window, self.hold_until]
            .into_iter()
            .flatten()
            .max()
            .map(|t| t.saturating_duration_since(now))
            .unwrap_or(Duration::ZERO)
    }
}

/// Runs work that keeps a thread busy, like packing a big archive, away from the network tasks.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ScapiError::Io(format!("download task failed: {e}")))?
}

/// The same address with something new at the end, so no cache between here and Scratch answers.
fn uncached(url: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}v={now}")
}

/// The project server's answers to a missing, wrong or expired token.
fn is_refusal(err: &ScapiError) -> bool {
    matches!(
        err,
        ScapiError::Unauthorized(_) | ScapiError::Forbidden(_) | ScapiError::NotFound(_)
    )
}

/// The asset server's answers for a file it doesn't have.
fn is_missing(err: &ScapiError) -> bool {
    matches!(
        err,
        ScapiError::NotFound(_)
            | ScapiError::Http {
                status: 400 | 410 | 503,
                ..
            }
    )
}

/// Server-side failures worth one more try.
fn is_transient(status: StatusCode) -> bool {
    matches!(status.as_u16(), 500 | 502 | 503 | 504)
}

/// Waits 0.5 s, 1 s, 2 s, 4 s… with a little jitter so retries don't line up.
fn backoff(attempt: u32) -> Duration {
    let base = RETRY_BASE * 2u32.saturating_pow(attempt.min(6));
    let jitter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() % 250)
        .unwrap_or(0);
    base + Duration::from_millis(u64::from(jitter))
}

/// A connection that broke or timed out, as opposed to a request that couldn't be built.
fn is_dropped(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_request()
}

/// The pause a response asks for, in whole seconds.
///
/// Scratch's CDN puts `Retry-After: 0` on everything, 200s and 429s alike. Taking that at its
/// word means hammering a limit that is still closed, so a zero counts as no answer.
fn retry_after(response: &Response) -> Option<Duration> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
}

/// How long everything waits after the `count`th 429 in a row (from 0).
fn rate_limit_pause(asked: Option<Duration>, count: u32) -> Duration {
    (RATE_LIMIT_BASE * 2u32.saturating_pow(count.min(6)))
        .max(asked.unwrap_or_default())
        .min(MAX_RETRY_AFTER)
}

fn network_error(err: reqwest::Error) -> ScapiError {
    ScapiError::Network(err.to_string())
}

fn body_snippet(body: &str) -> String {
    body.trim().chars().take(200).collect()
}

fn status_error(status: StatusCode, body: &str) -> ScapiError {
    let message = body_snippet(body);
    match status.as_u16() {
        401 => ScapiError::Unauthorized(message),
        403 => ScapiError::Forbidden(message),
        404 => ScapiError::NotFound(message),
        429 => ScapiError::RateLimited(message),
        code => ScapiError::Http {
            status: code,
            message,
        },
    }
}

async fn check_response(response: reqwest::Response) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    // The old site API sends an expired session to the login page instead of a 401.
    if status.is_redirection() && is_login_redirect(&response) {
        return Err(ScapiError::Unauthorized("redirected to login".into()));
    }
    let body = response.text().await.unwrap_or_default();
    Err(status_error(status, &body))
}

fn is_login_redirect(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(|loc| {
            let loc = loc.to_ascii_lowercase();
            loc.contains("/accounts/login") || loc.contains("/login/") || loc.ends_with("/login")
        })
        .unwrap_or(false)
}

fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(SET_COOKIE).iter() {
        let Ok(text) = value.to_str() else { continue };
        if let Some(pos) = text.find("scratchsessionsid=") {
            let rest = &text[pos + "scratchsessionsid=".len()..];
            let raw = if let Some(after_quote) = rest.strip_prefix('"') {
                after_quote.split('"').next().unwrap_or("")
            } else {
                rest.split([';', ',']).next().unwrap_or("").trim()
            };
            if !raw.is_empty() {
                return Some(raw.to_string());
            }
        }
    }
    None
}
