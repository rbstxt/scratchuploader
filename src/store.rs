//! Durable app state on disk: settings, the account index, per-account project caches, thumbnail
//! cache and backup history. All functions are blocking; call them from background tasks, never
//! from the UI frame loop. Secrets never go here — they live in the OS credential store.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rune::dirs::AppDirs;

use crate::model::{
    AccountIndex, CacheFile, HistoryEntry, HistoryFile, Project, ProjectKind, Settings,
};

/// Reverse-DNS identifier used for the app's folders and credential service.
pub const APP_ID: &str = "com.scratchuploader.app";

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default)]
pub struct Store {
    dirs: Option<AppDirs>,
}

impl Store {
    /// The real per-user folders, preferring `RUNE_DIRS_ROOT` when set (Rune's AppDirs).
    pub fn system() -> Self {
        Self {
            dirs: AppDirs::new(APP_ID),
        }
    }

    pub fn at(dirs: AppDirs) -> Self {
        Self { dirs: Some(dirs) }
    }

    /// Explicit directories, handy for tests and for a custom data location.
    pub fn rooted(root: impl Into<PathBuf>) -> Self {
        Self {
            dirs: Some(AppDirs::rooted(root, APP_ID)),
        }
    }

    pub fn dirs(&self) -> Option<&AppDirs> {
        self.dirs.as_ref()
    }

    fn settings_path(&self) -> Option<PathBuf> {
        self.dirs.as_ref().map(|d| d.config().join("settings.json"))
    }

    fn accounts_path(&self) -> Option<PathBuf> {
        self.dirs.as_ref().map(|d| d.data().join("accounts.json"))
    }

    fn history_path(&self) -> Option<PathBuf> {
        self.dirs.as_ref().map(|d| d.data().join("history.json"))
    }

    fn cache_path(&self, username: &str) -> Option<PathBuf> {
        self.dirs.as_ref().map(|d| {
            d.cache()
                .join("accounts")
                .join(format!("{}.json", user_key(username)))
        })
    }

    pub fn thumb_path(&self, project_id: u64) -> Option<PathBuf> {
        self.dirs.as_ref().map(|d| {
            d.cache()
                .join("thumbnails")
                .join(format!("{project_id}.png"))
        })
    }

    pub fn load_settings(&self) -> Settings {
        self.settings_path()
            .and_then(|p| read_json::<Settings>(&p))
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        match self.settings_path() {
            Some(p) => write_json_atomic(&p, settings),
            None => Ok(()),
        }
    }

    pub fn load_accounts(&self) -> AccountIndex {
        self.accounts_path()
            .and_then(|p| read_json::<AccountIndex>(&p))
            .unwrap_or_default()
    }

    pub fn save_accounts(&self, index: &AccountIndex) -> Result<(), String> {
        match self.accounts_path() {
            Some(p) => write_json_atomic(&p, index),
            None => Ok(()),
        }
    }

    pub fn load_cache(&self, username: &str) -> Option<CacheFile> {
        let path = self.cache_path(username)?;
        let cache: CacheFile = read_json(&path)?;
        if cache.username.eq_ignore_ascii_case(username) {
            Some(cache)
        } else {
            None
        }
    }

    pub fn save_cache(
        &self,
        username: &str,
        fetched_at: &str,
        tabs: &std::collections::BTreeMap<ProjectKind, Vec<Project>>,
    ) -> Result<(), String> {
        let Some(path) = self.cache_path(username) else {
            return Ok(());
        };
        let file = CacheFile::from_tabs(username, fetched_at, tabs);
        write_json_atomic(&path, &file)
    }

    pub fn read_thumb(&self, project_id: u64) -> Option<Vec<u8>> {
        let path = self.thumb_path(project_id)?;
        fs::read(path).ok().filter(|b| !b.is_empty())
    }

    pub fn write_thumb(&self, project_id: u64, png: &[u8]) -> Result<(), String> {
        let Some(path) = self.thumb_path(project_id) else {
            return Ok(());
        };
        write_bytes_atomic(&path, png)
    }

    pub fn load_history(&self) -> HistoryFile {
        self.history_path()
            .and_then(|p| read_json::<HistoryFile>(&p))
            .unwrap_or_default()
    }

    pub fn save_history(&self, history: &HistoryFile) -> Result<(), String> {
        match self.history_path() {
            Some(p) => write_json_atomic(&p, history),
            None => Ok(()),
        }
    }

    /// Add an entry at the front and keep the newest 100.
    pub fn append_history(&self, entry: HistoryEntry) -> HistoryFile {
        let mut history = self.load_history();
        history.entries.retain(|e| e.id != entry.id);
        history.entries.insert(0, entry);
        history.entries.truncate(100);
        if let Err(err) = self.save_history(&history) {
            eprintln!("ScratchUploader: could not save history: {err}");
        }
        history
    }
}

/// Filesystem-safe key for a Scratch username (they are ASCII alphanumeric plus `_`/`-`).
pub fn user_key(username: &str) -> String {
    username
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn tmp_sibling(path: &Path) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    path.with_file_name(format!(".{name}.tmp-{pid}-{seq}"))
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let tmp = tmp_sibling(path);
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.flush()?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write {}: {e}", tmp.display()));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("rename {}: {e}", path.display()));
    }
    Ok(())
}

fn write_json_atomic<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| format!("serialize: {e}"))?;
    write_bytes_atomic(path, &bytes)
}

/// Decode a cached PNG thumbnail into RGB A pixels for Rune's `Pixels` texture, at card size.
pub fn decode_thumbnail_png(
    png: &[u8],
    max_w: u32,
    max_h: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(png).map_err(|e| format!("decode thumbnail: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let resized = if w > max_w || h > max_h {
        let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        rgba
    };
    Ok((resized.width(), resized.height(), resized.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccountMeta, AuthKind, PROJECT_KINDS, Project};
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU64;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_store() -> (Store, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "scratchuploader-store-test-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        (Store::rooted(&root), root)
    }

    fn p(id: u64, title: &str) -> Project {
        Project {
            id,
            title: title.to_string(),
            public: true,
            ..Project::default()
        }
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        let (store, root) = temp_store();
        let s = Settings {
            lang: crate::model::Lang::En,
            theme: crate::model::ThemePref::Dark,
            last_account: Some("alice".into()),
            view: crate::model::ViewMode::List,
        };
        store.save_settings(&s).unwrap();
        assert_eq!(store.load_settings(), s);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn accounts_roundtrip() {
        let (store, root) = temp_store();
        let mut idx = AccountIndex::default();
        idx.upsert(AccountMeta {
            username: "Alice".into(),
            user_id: 7,
            auth: AuthKind::Password,
            added_at: 10,
        });
        idx.active = Some("Alice".into());
        store.save_accounts(&idx).unwrap();
        assert_eq!(store.load_accounts(), idx);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cache_roundtrip_maps_all_tabs() {
        let (store, root) = temp_store();
        let mut tabs = BTreeMap::new();
        for k in PROJECT_KINDS {
            tabs.insert(k, Vec::new());
        }
        tabs.get_mut(&ProjectKind::Shared)
            .unwrap()
            .push(p(1, "One"));
        tabs.get_mut(&ProjectKind::Trashed)
            .unwrap()
            .push(p(2, "Two"));
        store
            .save_cache("Alice", "2026-01-01T00:00:00.000Z", &tabs)
            .unwrap();
        let cache = store.load_cache("alice").unwrap();
        assert_eq!(cache.username, "Alice");
        assert_eq!(cache.tabs.len(), 4);
        let back = cache.to_tabs();
        assert_eq!(back[&ProjectKind::Shared][0].title, "One");
        assert_eq!(back[&ProjectKind::Trashed][0].id, 2);
        assert!(store.load_cache("bob").is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn history_is_newest_first_deduped_and_capped() {
        let (store, root) = temp_store();
        for i in 0..105u64 {
            store.append_history(HistoryEntry {
                id: format!("h{i}"),
                time: format!("t{i}"),
                path: format!("/tmp/{i}.zip"),
                account: "a".into(),
                kind: "zip".into(),
                count: 1,
                project_ids: vec![i],
                titles: vec!["x".into()],
            });
        }
        let hist = store.load_history();
        assert_eq!(hist.entries.len(), 100);
        assert_eq!(hist.entries[0].id, "h104");
        assert_eq!(hist.entries[99].id, "h5");
        // Re-appending an existing id moves it to the front without duplicating.
        store.append_history(HistoryEntry {
            id: "h5".into(),
            time: "now".into(),
            path: "/tmp/5.zip".into(),
            account: "a".into(),
            kind: "zip".into(),
            count: 1,
            project_ids: vec![5],
            titles: vec!["x".into()],
        });
        let hist = store.load_history();
        assert_eq!(hist.entries.len(), 100);
        assert_eq!(hist.entries[0].id, "h5");
        assert_eq!(hist.entries[0].time, "now");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn thumbnails_roundtrip() {
        let (store, root) = temp_store();
        assert!(store.read_thumb(42).is_none());
        store.write_thumb(42, b"png-bytes").unwrap();
        assert_eq!(store.read_thumb(42).as_deref(), Some(&b"png-bytes"[..]));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn user_key_is_safe() {
        assert_eq!(user_key("Alice_01-x"), "alice_01-x");
        assert_eq!(user_key(" ../evil "), "___evil");
    }

    #[test]
    fn decode_thumbnail_scales_down() {
        let mut img = image::RgbaImage::new(480, 360);
        for px in img.pixels_mut() {
            *px = image::Rgba([255, 128, 0, 255]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (w, h, rgba) = decode_thumbnail_png(&png, 240, 180).unwrap();
        assert_eq!((w, h), (240, 180));
        assert_eq!(rgba.len(), 240 * 180 * 4);
        assert_eq!(&rgba[0..4], &[255, 128, 0, 255]);
    }
}
