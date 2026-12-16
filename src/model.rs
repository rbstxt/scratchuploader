//! App-level data model shared by the UI, the archive helpers and the backend.
//! Nothing here touches the network, the filesystem or Rune, so it is cheap to unit test.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use scapi::{Project, ProjectKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Ja,
    En,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub theme: ThemePref,
    pub last_account: Option<String>,
    pub view: ViewMode,
}

/// How the project list lays its items out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    /// Thumbnail cards in as many columns as fit.
    #[default]
    Grid,
    /// One compact row per project, with columns.
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthKind {
    Password,
    Session,
}

/// Non-secret account bookkeeping. The session secret lives in the OS credential store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMeta {
    pub username: String,
    pub user_id: u64,
    pub auth: AuthKind,
    /// Unix seconds when the account was first added.
    #[serde(default)]
    pub added_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountIndex {
    pub accounts: Vec<AccountMeta>,
    pub active: Option<String>,
}

impl AccountIndex {
    pub fn find(&self, username: &str) -> Option<&AccountMeta> {
        self.accounts
            .iter()
            .find(|a| a.username.eq_ignore_ascii_case(username))
    }

    pub fn upsert(&mut self, meta: AccountMeta) {
        if let Some(existing) = self
            .accounts
            .iter_mut()
            .find(|a| a.username.eq_ignore_ascii_case(&meta.username))
        {
            existing.user_id = meta.user_id;
            existing.auth = meta.auth;
            return;
        }
        self.accounts.push(meta);
    }

    pub fn remove(&mut self, username: &str) -> bool {
        let before = self.accounts.len();
        self.accounts
            .retain(|a| !a.username.eq_ignore_ascii_case(username));
        if self
            .active
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(username))
        {
            self.active = self.accounts.first().map(|a| a.username.clone());
        }
        self.accounts.len() != before
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortKey {
    #[default]
    Modified,
    Title,
    Id,
    Views,
}

/// Every sort key, in menu order.
pub const SORT_KEYS: [SortKey; 4] = [
    SortKey::Modified,
    SortKey::Title,
    SortKey::Id,
    SortKey::Views,
];

impl SortKey {
    /// A stable id for menus.
    pub fn id(self) -> &'static str {
        match self {
            Self::Modified => "modified",
            Self::Title => "title",
            Self::Id => "id",
            Self::Views => "views",
        }
    }

    /// The i18n key naming a direction for this key in plain words ("newest first").
    pub fn dir_label_key(self, asc: bool) -> &'static str {
        match (self, asc) {
            (Self::Modified, false) => "sort.dir.newest",
            (Self::Modified, true) => "sort.dir.oldest",
            (Self::Title, true) => "sort.dir.az",
            (Self::Title, false) => "sort.dir.za",
            (Self::Id, true) => "sort.dir.small",
            (Self::Id, false) => "sort.dir.large",
            (Self::Views, false) => "sort.dir.most",
            (Self::Views, true) => "sort.dir.least",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Modified => Self::Title,
            Self::Title => Self::Id,
            Self::Id => Self::Views,
            Self::Views => Self::Modified,
        }
    }

    /// The direction a key naturally wants when first picked.
    pub fn default_asc(self) -> bool {
        match self {
            Self::Title => true,
            _ => false,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Modified => "sort.modified",
            Self::Title => "sort.title",
            Self::Id => "sort.id",
            Self::Views => "sort.views",
        }
    }
}

/// Filter by title or numeric id, then sort. Returns references so the caller keeps ownership.
pub fn visible_projects<'a>(
    projects: &'a [Project],
    query: &str,
    sort: SortKey,
    asc: bool,
) -> Vec<&'a Project> {
    let needle = query.trim().to_lowercase();
    let mut out: Vec<&Project> = projects
        .iter()
        .filter(|p| {
            if needle.is_empty() {
                return true;
            }
            p.title.to_lowercase().contains(&needle) || p.id.to_string().contains(&needle)
        })
        .collect();
    out.sort_by(|a, b| {
        let missing = if sort == SortKey::Modified {
            match (a.modified_at.is_some(), b.modified_at.is_some()) {
                // Missing dates stay last regardless of direction.
                (false, true) => Some(std::cmp::Ordering::Greater),
                (true, false) => Some(std::cmp::Ordering::Less),
                _ => None,
            }
        } else {
            None
        };
        let ord = if let Some(ord) = missing {
            ord
        } else {
            let ord = match sort {
                SortKey::Modified => cmp_opt_date(&a.modified_at, &b.modified_at),
                SortKey::Title => cmp_title(&a.title, &b.title),
                SortKey::Id => a.id.cmp(&b.id),
                SortKey::Views => a.view_count.cmp(&b.view_count),
            };
            if asc { ord } else { ord.reverse() }
        };
        // Stable tiebreak on id keeps ordering deterministic for equal keys.
        ord.then_with(|| {
            if asc {
                a.id.cmp(&b.id)
            } else {
                b.id.cmp(&a.id)
            }
        })
    });
    out
}

/// Every My Stuff tab, in the order the sidebar shows them.
pub const PROJECT_KINDS: [ProjectKind; 4] = [
    ProjectKind::All,
    ProjectKind::Shared,
    ProjectKind::NotShared,
    ProjectKind::Trashed,
];

fn cmp_title(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// Missing dates sort before real ones in ascending order (so last when descending).
fn cmp_opt_date(a: &Option<String>, b: &Option<String>) -> std::cmp::Ordering {
    match (a.as_deref(), b.as_deref()) {
        (Some(a), Some(b)) => a.cmp(b),
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

/// Cached project list for one account, keyed by tab segment ("all", "shared", ...).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheFile {
    pub username: String,
    pub fetched_at: String,
    pub tabs: BTreeMap<String, Vec<CachedProject>>,
}

/// Serializable mirror of `scapi::Project` (kept local so cache files are versioned here).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedProject {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub trashed: bool,
    #[serde(default)]
    pub thumbnail_url: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub modified_at: Option<String>,
    #[serde(default)]
    pub shared_at: Option<String>,
    #[serde(default)]
    pub view_count: u64,
    #[serde(default)]
    pub favorite_count: u64,
    #[serde(default)]
    pub love_count: u64,
    #[serde(default)]
    pub remix_count: u64,
    #[serde(default)]
    pub author: String,
}

impl From<&Project> for CachedProject {
    fn from(p: &Project) -> Self {
        Self {
            id: p.id,
            title: p.title.clone(),
            description: p.description.clone(),
            instructions: p.instructions.clone(),
            public: p.public,
            trashed: p.trashed,
            thumbnail_url: p.thumbnail_url.clone(),
            created_at: p.created_at.clone(),
            modified_at: p.modified_at.clone(),
            shared_at: p.shared_at.clone(),
            view_count: p.view_count,
            favorite_count: p.favorite_count,
            love_count: p.love_count,
            remix_count: p.remix_count,
            author: p.author.clone(),
        }
    }
}

impl From<CachedProject> for Project {
    fn from(p: CachedProject) -> Self {
        Self {
            id: p.id,
            title: p.title,
            description: p.description,
            instructions: p.instructions,
            public: p.public,
            trashed: p.trashed,
            thumbnail_url: p.thumbnail_url,
            created_at: p.created_at,
            modified_at: p.modified_at,
            shared_at: p.shared_at,
            view_count: p.view_count,
            favorite_count: p.favorite_count,
            love_count: p.love_count,
            remix_count: p.remix_count,
            author: p.author,
        }
    }
}

impl CacheFile {
    pub fn from_tabs(
        username: &str,
        fetched_at: &str,
        tabs: &BTreeMap<ProjectKind, Vec<Project>>,
    ) -> Self {
        Self {
            username: username.to_string(),
            fetched_at: fetched_at.to_string(),
            tabs: tabs
                .iter()
                .map(|(kind, list)| {
                    (
                        kind.list_segment().to_string(),
                        list.iter().map(CachedProject::from).collect(),
                    )
                })
                .collect(),
        }
    }

    pub fn to_tabs(&self) -> BTreeMap<ProjectKind, Vec<Project>> {
        let mut out = BTreeMap::new();
        for kind in PROJECT_KINDS {
            let list = self
                .tabs
                .get(kind.list_segment())
                .map(|list| list.iter().cloned().map(Project::from).collect())
                .unwrap_or_default();
            out.insert(kind, list);
        }
        out
    }
}

/// Visual state of a project relative to its tab, used for badges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Shared,
    Unshared,
    Trash,
}

impl Badge {
    pub fn of(project: &Project, tab: ProjectKind) -> Self {
        if tab == ProjectKind::Trashed || project.trashed {
            Self::Trash
        } else if project.public {
            Self::Shared
        } else {
            Self::Unshared
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Shared => "badge.shared",
            Self::Unshared => "badge.unshared",
            Self::Trash => "badge.trash",
        }
    }
}

/// Bulk operation available from the selection bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkAction {
    Share,
    Unshare,
    Trash,
    Restore,
    DeleteForever,
}

impl BulkAction {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Share => "bulk.share",
            Self::Unshare => "bulk.unshare",
            Self::Trash => "bulk.trash",
            Self::Restore => "bulk.restore",
            Self::DeleteForever => "bulk.delete",
        }
    }
}

/// One row of the backup history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    /// ISO-8601 timestamp.
    pub time: String,
    pub path: String,
    pub account: String,
    /// "zip" or "single"
    pub kind: String,
    pub count: usize,
    #[serde(default)]
    pub project_ids: Vec<u64>,
    #[serde(default)]
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryFile {
    pub entries: Vec<HistoryEntry>,
}

/// Format a timestamp for compact UI display in the computer's own time zone:
/// "2026-12-15 23:03". Anything that isn't a timestamp comes back unchanged.
pub fn format_iso_short(iso: &str) -> String {
    match parse_iso_to_ms(iso).and_then(chrono::DateTime::from_timestamp_millis) {
        Some(utc) => utc
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        None => iso.to_string(),
    }
}

/// The date part of [`format_iso_short`]: "2026-12-15".
pub fn format_iso_date(iso: &str) -> String {
    match parse_iso_to_ms(iso).and_then(chrono::DateTime::from_timestamp_millis) {
        Some(utc) => utc
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string(),
        None => iso.to_string(),
    }
}

/// Human-friendly relative time from an ISO timestamp against "now" (ISO/epoch millis).
pub fn relative_time(iso: &str, now_ms: i64, lang: Lang) -> String {
    let Some(ts) = parse_iso_to_ms(iso) else {
        return iso.to_string();
    };
    let diff_s = ((now_ms - ts) / 1000).max(0);
    match diff_s {
        0..60 => crate::i18n::t(lang, "time.just_now").to_string(),
        60..3600 => {
            crate::i18n::t(lang, "time.minutes_ago").replace("{n}", &(diff_s / 60).to_string())
        }
        3600..86400 => {
            crate::i18n::t(lang, "time.hours_ago").replace("{n}", &(diff_s / 3600).to_string())
        }
        _ => {
            let days = diff_s / 86400;
            if days < 30 {
                crate::i18n::t(lang, "time.days_ago").replace("{n}", &days.to_string())
            } else {
                format_iso_date(iso)
            }
        }
    }
}

/// Parse a timestamp into Unix milliseconds. Accepts RFC 3339 ("2026-12-15T14:03:22.123Z")
/// and the zone-less form Scratch's project lists send ("2026-10-05T20:18:35", with a `T` or a
/// space), which is UTC.
pub fn parse_iso_to_ms(iso: &str) -> Option<i64> {
    let iso = iso.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(iso) {
        return Some(d.timestamp_millis());
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
    ] {
        if let Ok(n) = chrono::NaiveDateTime::parse_from_str(iso, fmt) {
            return Some(n.and_utc().timestamp_millis());
        }
    }
    None
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Reads project ids out of pasted Scratch or TurboWarp links and bare ids, separated by spaces
/// or commas. The error is the first piece that is neither.
pub fn parse_project_refs(text: &str) -> Result<Vec<u64>, String> {
    let mut ids = Vec::new();
    for piece in text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '、'))
        .filter(|piece| !piece.is_empty())
    {
        let after_link = ["/projects/", "turbowarp.org/"]
            .iter()
            .find_map(|mark| piece.split_once(mark))
            .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default());
        let id = after_link
            .unwrap_or(piece)
            .parse::<u64>()
            .map_err(|_| piece.to_string())?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: u64, title: &str, public: bool, modified: Option<&str>, views: u64) -> Project {
        Project {
            id,
            title: title.to_string(),
            public,
            modified_at: modified.map(str::to_string),
            view_count: views,
            ..Project::default()
        }
    }

    #[test]
    fn filter_matches_title_case_insensitively_and_id() {
        let items = vec![
            p(101, "Space Race", true, None, 3),
            p(202, "Ocean Quiz", false, None, 9),
        ];
        assert_eq!(
            visible_projects(&items, "space", SortKey::Id, true).len(),
            1
        );
        assert_eq!(
            visible_projects(&items, "OCEAN", SortKey::Id, true)[0].id,
            202
        );
        assert_eq!(visible_projects(&items, "10", SortKey::Id, true)[0].id, 101);
        assert!(visible_projects(&items, "zzz", SortKey::Id, true).is_empty());
    }

    #[test]
    fn sorting_modified_defaults_newest_first_and_missing_last() {
        let items = vec![
            p(1, "Old", true, Some("2024-01-01T00:00:00.000Z"), 5),
            p(2, "New", true, Some("2025-01-01T00:00:00.000Z"), 1),
            p(3, "None", true, None, 9),
        ];
        let out = visible_projects(&items, "", SortKey::Modified, false);
        let ids: Vec<u64> = out.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![2, 1, 3]);
        let out = visible_projects(&items, "", SortKey::Modified, true);
        let ids: Vec<u64> = out.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn sorting_title_and_views() {
        let items = vec![
            p(1, "banana", true, None, 5),
            p(2, "Apple", true, None, 50),
            p(3, "cherry", true, None, 20),
        ];
        let by_title = visible_projects(&items, "", SortKey::Title, true);
        let ids: Vec<u64> = by_title.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![2, 1, 3]);
        let by_views = visible_projects(&items, "", SortKey::Views, false);
        let ids: Vec<u64> = by_views.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![2, 3, 1]);
    }

    #[test]
    fn cache_round_trip_preserves_projects() {
        let mut tabs = BTreeMap::new();
        tabs.insert(
            ProjectKind::Shared,
            vec![p(7, "Hello", true, Some("2025-02-02T10:00:00.000Z"), 12)],
        );
        tabs.insert(ProjectKind::Trashed, vec![p(8, "Bye", false, None, 0)]);
        let file = CacheFile::from_tabs("alice", "2025-02-02T10:00:00.000Z", &tabs);
        let json = serde_json::to_string(&file).unwrap();
        let back: CacheFile = serde_json::from_str(&json).unwrap();
        let restored = back.to_tabs();
        assert_eq!(restored[&ProjectKind::Shared][0].title, "Hello");
        assert_eq!(restored[&ProjectKind::Trashed][0].id, 8);
        assert!(restored[&ProjectKind::All].is_empty());
    }

    #[test]
    fn account_index_upsert_and_remove() {
        let mut idx = AccountIndex::default();
        idx.upsert(AccountMeta {
            username: "Alice".into(),
            user_id: 1,
            auth: AuthKind::Password,
            added_at: 1,
        });
        idx.upsert(AccountMeta {
            username: "alice".into(),
            user_id: 2,
            auth: AuthKind::Session,
            added_at: 2,
        });
        assert_eq!(idx.accounts.len(), 1);
        assert_eq!(idx.accounts[0].user_id, 2);
        idx.upsert(AccountMeta {
            username: "bob".into(),
            user_id: 3,
            auth: AuthKind::Session,
            added_at: 3,
        });
        idx.active = Some("bob".into());
        assert!(idx.remove("BOB"));
        assert_eq!(idx.active.as_deref(), Some("Alice"));
        assert!(!idx.remove("nobody"));
    }

    #[test]
    fn iso_short_format() {
        let local = |ms: i64| {
            chrono::DateTime::from_timestamp_millis(ms)
                .unwrap()
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        };
        let ms = parse_iso_to_ms("2026-12-15T14:03:22.123Z").unwrap();
        assert_eq!(format_iso_short("2026-12-15T14:03:22.123Z"), local(ms));
        // Scratch's own lists leave the zone off; those times are UTC too.
        assert_eq!(parse_iso_to_ms("2026-12-15T14:03:22"), Some(ms - 123));
        assert_eq!(parse_iso_to_ms("2026-12-15 14:03:22"), Some(ms - 123));
        assert_eq!(format_iso_short("2026-12-15T14:03:22"), local(ms));
        assert_eq!(format_iso_short("n/a"), "n/a");
        assert_eq!(
            format_iso_short("あいうえおかきくけこ"),
            "あいうえおかきくけこ"
        );
        assert_eq!(format_iso_date("n/a"), "n/a");
        assert_eq!(format_iso_date("2026-12-15T14:03:22").len(), 10);
    }

    #[test]
    fn sort_key_cycle_and_title_default_direction() {
        assert_eq!(SortKey::Modified.next(), SortKey::Title);
        assert!(SortKey::Title.default_asc());
        assert!(!SortKey::Modified.default_asc());
    }

    #[test]
    fn project_links_and_ids_are_read() {
        assert_eq!(
            parse_project_refs(
                " https://scratch.mit.edu/projects/1015038561/ 42,https://turbowarp.org/7?fps=60\n\
                 scratch.mit.edu/projects/8/editor#x 42"
            ),
            Ok(vec![1015038561, 42, 7, 8])
        );
        assert_eq!(parse_project_refs("  "), Ok(vec![]));
        for bad in ["https://scratch.mit.edu/studios/5", "cat", "-1"] {
            assert_eq!(parse_project_refs(bad), Err(bad.to_string()));
        }
    }
}
