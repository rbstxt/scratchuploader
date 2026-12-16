//! Project models and metadata patches.

use serde::Serialize;
use serde_json::Value;

use crate::error::{Result, ScapiError};

/// Which group of the authenticated user's projects to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectKind {
    /// All projects.
    All,
    /// Shared (public) projects.
    Shared,
    /// Unshared projects.
    NotShared,
    /// Projects in the trash.
    Trashed,
}

impl ProjectKind {
    /// Path segment used by the old `site-api` projects endpoint.
    pub fn list_segment(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Shared => "shared",
            Self::NotShared => "notshared",
            Self::Trashed => "trashed",
        }
    }
}

/// A Scratch project as returned by the old project listing API.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Project {
    /// Project id.
    pub id: u64,
    /// Project title.
    pub title: String,
    /// Notes and credits.
    pub description: String,
    /// Instructions.
    pub instructions: String,
    /// Whether the project is published (`fields.isPublished`).
    pub public: bool,
    /// Whether the project is in the user's trash (`fields.visibility == "trshbyusr"`).
    pub trashed: bool,
    /// Thumbnail URL, normalized to `https://...` when possible.
    pub thumbnail_url: String,
    /// Creation timestamp string, if present.
    pub created_at: Option<String>,
    /// Last modification timestamp string, if present.
    pub modified_at: Option<String>,
    /// Sharing timestamp string, if present.
    pub shared_at: Option<String>,
    /// View count.
    pub view_count: u64,
    /// Favorite count.
    pub favorite_count: u64,
    /// Love count.
    pub love_count: u64,
    /// Remix count (`fields.remixers_count`).
    pub remix_count: u64,
    /// Author username.
    pub author: String,
}

impl Project {
    /// Returns `true` when the project is public and not in the trash.
    pub fn is_shared(&self) -> bool {
        self.public && !self.trashed
    }

    /// Builds the project's page URL for a given site base URL.
    pub fn page_url(&self, site: &str) -> String {
        format!("{}/projects/{}", site.trim_end_matches('/'), self.id)
    }

    /// Builds the standard 480x360 thumbnail URL for a given uploads base URL.
    pub fn thumbnail_url_for(&self, uploads: &str) -> String {
        format!(
            "{}/get_image/project/{}_480x360.png",
            uploads.trim_end_matches('/'),
            self.id
        )
    }

    /// Parses one entry of the old `site-api/projects/{segment}/` array response.
    pub(crate) fn from_old_item(item: &Value, uploads: &str) -> Result<Self> {
        let obj = item
            .as_object()
            .ok_or_else(|| ScapiError::InvalidResponse("project entry is not an object".into()))?;
        let empty = serde_json::Map::new();
        let fields = obj
            .get("fields")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let id = obj
            .get("pk")
            .and_then(value_u64)
            .or_else(|| fields.get("id").and_then(value_u64))
            .or_else(|| fields.get("projectId").and_then(value_u64))
            .ok_or_else(|| ScapiError::InvalidResponse("project entry is missing pk".into()))?;
        let public = fields
            .get("isPublished")
            .and_then(value_bool)
            .unwrap_or(false);
        let trashed = fields
            .get("visibility")
            .and_then(value_str)
            .map(|v| v == "trshbyusr")
            .unwrap_or(false);
        let thumbnail = fields
            .get("thumbnail_url")
            .and_then(value_opt_string)
            .map(|s| normalize_thumbnail(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                format!(
                    "{}/get_image/project/{}_480x360.png",
                    uploads.trim_end_matches('/'),
                    id
                )
            });
        let author = fields
            .get("creator")
            .and_then(|c| match c {
                Value::Object(m) => m.get("username").and_then(value_str),
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .or_else(|| {
                fields.get("author").and_then(|a| match a {
                    Value::Object(m) => m.get("username").and_then(value_str),
                    Value::String(s) => Some(s.clone()),
                    _ => None,
                })
            })
            .unwrap_or_default();
        Ok(Self {
            id,
            title: fields.get("title").and_then(value_str).unwrap_or_default(),
            description: fields
                .get("description")
                .and_then(value_str)
                .unwrap_or_default(),
            instructions: fields
                .get("instructions")
                .and_then(value_str)
                .unwrap_or_default(),
            public,
            trashed,
            thumbnail_url: thumbnail,
            created_at: fields.get("datetime_created").and_then(value_opt_string),
            modified_at: fields.get("datetime_modified").and_then(value_opt_string),
            shared_at: fields.get("datetime_shared").and_then(value_opt_string),
            view_count: fields.get("view_count").and_then(value_u64).unwrap_or(0),
            favorite_count: fields
                .get("favorite_count")
                .and_then(value_u64)
                .unwrap_or(0),
            love_count: fields.get("love_count").and_then(value_u64).unwrap_or(0),
            remix_count: fields
                .get("remixers_count")
                .and_then(value_u64)
                .unwrap_or(0),
            author,
        })
    }
}

impl Project {
    /// Parses `api.scratch.mit.edu/projects/{id}`.
    pub(crate) fn from_api(item: &Value) -> Result<Self> {
        let id = item
            .get("id")
            .and_then(value_u64)
            .ok_or_else(|| ScapiError::InvalidResponse("project is missing its id".into()))?;
        let text = |at: &str| item.pointer(at).and_then(value_opt_string);
        let count = |at: &str| item.pointer(at).and_then(value_u64).unwrap_or(0);
        Ok(Self {
            id,
            title: text("/title").unwrap_or_default(),
            description: text("/description").unwrap_or_default(),
            instructions: text("/instructions").unwrap_or_default(),
            public: item.get("public").and_then(value_bool).unwrap_or(false),
            trashed: false,
            thumbnail_url: text("/image")
                .map(|s| normalize_thumbnail(&s))
                .unwrap_or_default(),
            created_at: text("/history/created"),
            modified_at: text("/history/modified"),
            shared_at: text("/history/shared"),
            view_count: count("/stats/views"),
            favorite_count: count("/stats/favorites"),
            love_count: count("/stats/loves"),
            remix_count: count("/stats/remixes"),
            author: text("/author/username").unwrap_or_default(),
        })
    }
}

/// Partial project metadata update; unset fields are omitted when sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MetadataPatch {
    /// New title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// New notes and credits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// New instructions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Whether comments are allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments_allowed: Option<bool>,
}

impl MetadataPatch {
    /// Creates an empty patch.
    pub fn new() -> Self {
        Self::default()
    }
}

fn normalize_thumbnail(url: &str) -> String {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        url.to_string()
    }
}

fn value_str(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn value_opt_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn value_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        Value::Bool(b) => Some(u64::from(*b)),
        _ => None,
    }
}

fn value_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => Some(n.as_i64().unwrap_or(0) != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}
