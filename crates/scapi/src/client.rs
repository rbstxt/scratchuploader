//! Async Scratch API client.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use reqwest::header::{
    CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, SET_COOKIE, USER_AGENT,
};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

use crate::error::{Result, ScapiError};
use crate::project::{MetadataPatch, Project, ProjectKind};
use crate::sb3::{self, UnpackedSb3};
use crate::session::{AccountSession, SessionInfo, decode_session_id};

const USER_AGENT_VALUE: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/75.0.3770.142 Safari/537.36";
/// How many asset requests run at the same time during a download or upload.
const ASSET_CONCURRENCY: usize = 8;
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
}

impl Default for ScratchClient {
    fn default() -> Self {
        Self {
            http: build_http_client(),
            endpoints: ScratchEndpoints::default(),
            session_id: None,
            token: Arc::new(RwLock::new(None)),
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
        })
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
            .http
            .post(&url)
            .headers(headers)
            .json(&json!({ "username": username, "password": password }))
            .send()
            .await
            .map_err(network_error)?;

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
            .http
            .get(&url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
        if response.status().is_redirection() && is_login_redirect(&response) {
            return Err(ScapiError::Unauthorized("redirected to login".into()));
        }
        let status = response.status();
        let body = response.text().await.map_err(network_error)?;
        if !status.is_success() {
            return Err(status_error(status, &body));
        }
        let value: Value = serde_json::from_str(&body)
            .map_err(|_| ScapiError::InvalidSession("session response is not valid JSON".into()))?;
        let info = SessionInfo::from_json(&value)?;
        if let Some(token) = info.token.clone() {
            self.set_token(Some(token));
        }
        Ok(info)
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
            .http
            .get(&url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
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
    pub async fn list_projects(&self, kind: ProjectKind) -> Result<Vec<Project>> {
        let mut all = Vec::new();
        for page in 1..=500 {
            let batch = self.list_projects_page(kind, page).await?;
            if batch.is_empty() {
                break;
            }
            all.extend(batch);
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
            .http
            .get(&url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
        let response = check_response(response).await?;
        let bytes = response.bytes().await.map_err(network_error)?;
        Ok(bytes.to_vec())
    }

    /// Downloads a project's `project.json`, retrying with a `project_token` if needed.
    pub async fn fetch_project_json(&self, project_id: u64) -> Result<Vec<u8>> {
        let url = format!(
            "{}/{}",
            self.endpoints.projects.trim_end_matches('/'),
            project_id
        );
        let response = self
            .http
            .get(&url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
        let status = response.status();
        if status.is_success() {
            let bytes = response.bytes().await.map_err(network_error)?;
            return Ok(bytes.to_vec());
        }
        if !matches!(status.as_u16(), 401 | 403 | 404) {
            let body = response.text().await.unwrap_or_default();
            return Err(status_error(status, &body));
        }

        let meta_url = format!(
            "{}/projects/{}",
            self.endpoints.api.trim_end_matches('/'),
            project_id
        );
        let meta_response = self
            .http
            .get(&meta_url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
        let meta_response = check_response(meta_response).await?;
        let meta_body = meta_response.text().await.map_err(network_error)?;
        let meta: Value = serde_json::from_str(&meta_body)
            .map_err(|e| ScapiError::InvalidResponse(format!("invalid project JSON: {e}")))?;
        let token = meta
            .get("project_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ScapiError::InvalidResponse("project metadata missing project_token".into())
            })?;
        let token_url = format!("{}?token={}", url, urlencoding::encode(token));
        let response = self
            .http
            .get(&token_url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
        let response = check_response(response).await?;
        let bytes = response.bytes().await.map_err(network_error)?;
        Ok(bytes.to_vec())
    }

    /// Downloads one costume or sound file from the asset server by its `md5ext`.
    pub async fn fetch_asset(&self, md5ext: &str) -> Result<Vec<u8>> {
        if !sb3::is_valid_md5ext(md5ext) {
            return Err(ScapiError::InvalidProject(format!(
                "invalid asset name: {md5ext}"
            )));
        }
        let url = format!(
            "{}/internalapi/asset/{}/get/",
            self.endpoints.assets.trim_end_matches('/'),
            md5ext
        );
        let response = self
            .http
            .get(&url)
            .headers(self.headers(false, None))
            .send()
            .await
            .map_err(network_error)?;
        let response = check_response(response).await?;
        let bytes = response.bytes().await.map_err(network_error)?;
        Ok(bytes.to_vec())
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
        let response = self
            .http
            .post(&url)
            .headers(self.headers(true, None))
            .body(data.to_vec())
            .send()
            .await
            .map_err(network_error)?;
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
        Ok(())
    }

    /// Downloads a project as `.sb3` bytes.
    ///
    /// The project server only holds `project.json`, so this also fetches every
    /// costume and sound from the asset server and packs them into an archive.
    /// Scratch 2.0 projects are reported as [`ScapiError::InvalidProject`].
    pub async fn download_project(&self, project_id: u64) -> Result<Vec<u8>> {
        let project_json = self.fetch_project_json(project_id).await?;
        if sb3::looks_like_zip(&project_json) {
            return Ok(project_json);
        }
        let project: Value = serde_json::from_slice(&project_json)
            .map_err(|e| ScapiError::InvalidResponse(format!("invalid project.json: {e}")))?;
        if !sb3::is_scratch3(&project) {
            return Err(ScapiError::InvalidProject(
                "Scratch 2.0 projects can't be exported yet; open and save it once in Scratch 3.0"
                    .into(),
            ));
        }
        let names = sb3::asset_md5exts(&project)?;
        let fetched = self
            .run_asset_jobs(names, |client, name| async move {
                let data = client.fetch_asset(&name).await?;
                Ok((name, data))
            })
            .await?;
        let assets: BTreeMap<String, Vec<u8>> = fetched.into_iter().collect();
        sb3::pack_sb3(&project_json, &assets)
    }

    /// Uploads every asset of an unpacked project to the asset server.
    async fn upload_assets(&self, unpacked: &UnpackedSb3) -> Result<()> {
        let jobs: Vec<(String, Vec<u8>)> = unpacked
            .assets
            .iter()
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
        let unpacked = sb3::unpack_sb3(sb3)?;
        self.upload_assets(&unpacked).await?;
        let url = format!(
            "{}/{}",
            self.endpoints.projects.trim_end_matches('/'),
            project_id
        );
        let response = self
            .http
            .put(&url)
            .headers(self.headers(true, None))
            .header(CONTENT_TYPE, "application/json")
            .body(unpacked.project_json())
            .send()
            .await
            .map_err(network_error)?;
        check_response(response).await.map(|_| ())
    }

    /// Creates a new project from `.sb3` bytes and returns its project id.
    ///
    /// Sends each costume and sound to the asset server first, then posts the
    /// project's `project.json` to create it.
    pub async fn create_project(&self, title: &str, sb3: &[u8]) -> Result<u64> {
        let unpacked = sb3::unpack_sb3(sb3)?;
        self.upload_assets(&unpacked).await?;
        let url = format!(
            "{}/?is_remix=0&title={}",
            self.endpoints.projects.trim_end_matches('/'),
            urlencoding::encode(title)
        );
        let response = self
            .http
            .post(&url)
            .headers(self.headers(true, None))
            .header(CONTENT_TYPE, "application/json")
            .body(unpacked.project_json())
            .send()
            .await
            .map_err(network_error)?;
        let response = check_response(response).await?;
        let body = response.text().await.map_err(network_error)?;
        let value: Value = serde_json::from_str(&body)
            .map_err(|e| ScapiError::InvalidResponse(format!("invalid create response: {e}")))?;
        let id = match value.get("content-name") {
            Some(Value::Number(n)) => n
                .as_u64()
                .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
            Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
            _ => None,
        }
        .ok_or_else(|| {
            ScapiError::InvalidResponse("create response missing numeric content-name".into())
        })?;
        Ok(id)
    }

    /// Updates project metadata fields that are set in the patch.
    pub async fn update_metadata(&self, project_id: u64, patch: MetadataPatch) -> Result<()> {
        let url = format!(
            "{}/projects/{}",
            self.endpoints.api.trim_end_matches('/'),
            project_id
        );
        let response = self
            .http
            .put(&url)
            .headers(self.headers(true, None))
            .json(&patch)
            .send()
            .await
            .map_err(network_error)?;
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
            .http
            .put(&url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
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
            .http
            .put(&url)
            .headers(self.headers(true, None))
            .json(&json!({ "visibility": visibility }))
            .send()
            .await
            .map_err(network_error)?;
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
            .http
            .delete(&url)
            .headers(self.headers(true, None))
            .send()
            .await
            .map_err(network_error)?;
        check_response(response).await.map(|_| ())
    }

    /// Empties the authenticated user's trash and returns the deleted count.
    pub async fn empty_trash(&self, password: &str) -> Result<u64> {
        let url = format!(
            "{}/site-api/projects/trashed/empty/",
            self.endpoints.site.trim_end_matches('/')
        );
        let response = self
            .http
            .put(&url)
            .headers(self.headers(true, None))
            .json(&json!({ "csrfmiddlewaretoken": "a", "password": password }))
            .send()
            .await
            .map_err(network_error)?;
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
            .http
            .post(&url)
            .headers(self.headers(true, None))
            .json(&json!({ "csrfmiddlewaretoken": "a" }))
            .send()
            .await
            .map_err(network_error)?;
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

fn build_http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(60))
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
