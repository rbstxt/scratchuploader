//! ZIP export / import planning for ScratchUploader.
//!
//! Export layout (format `scratchuploader-export`, version 1):
//! ```text
//! 123456_My Project.sb3
//! 654321_Another.sb3
//! meta.json
//! ```
//! `meta.json` maps every file back to its Scratch project id and title, so re-uploading an
//! export can offer "update existing project" instead of creating duplicates.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use scapi::ProjectFormat;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const EXPORT_FORMAT: &str = "scratchuploader-export";
pub const EXPORT_VERSION: u32 = 1;
/// Upper bound for a single project file accepted by the importer (256 MiB).
pub const MAX_SB3_BYTES: usize = 256 * 1024 * 1024;
/// Upper bound for files considered from one import.
pub const MAX_IMPORT_CANDIDATES: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMeta {
    pub format: String,
    pub version: u32,
    pub exported_at: String,
    pub account: String,
    pub projects: Vec<ExportMetaProject>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMetaProject {
    pub id: u64,
    pub title: String,
    pub file: String,
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub trashed: bool,
}

#[derive(Clone, Debug)]
pub struct ExportItem {
    pub id: u64,
    pub title: String,
    pub shared: bool,
    pub trashed: bool,
    pub format: ProjectFormat,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sb3Summary {
    pub target_count: usize,
}

/// A file found in our export that can be uploaded, or a friendly error for the upload dialog.
#[derive(Clone, Debug)]
pub struct RawCandidate {
    pub source_name: String,
    pub title: String,
    pub project_id: Option<u64>,
    pub from_meta: bool,
    pub size: usize,
    pub bytes: Option<Arc<[u8]>>,
    pub error: Option<String>,
}

impl RawCandidate {
    pub fn is_valid(&self) -> bool {
        self.bytes.is_some() && self.error.is_none()
    }

    fn invalid(source_name: &str, title: &str, error: impl Into<String>) -> Self {
        Self {
            source_name: source_name.to_string(),
            title: title.to_string(),
            project_id: None,
            from_meta: false,
            size: 0,
            bytes: None,
            error: Some(error.into()),
        }
    }
}

/// Make a project title safe as a file name on macOS, Windows and Linux.
pub fn sanitize_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len().min(64));
    let mut last_space = false;
    for ch in title.chars() {
        if out.chars().count() >= 64 {
            break;
        }
        let is_bad =
            ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
        let ch = if is_bad { ' ' } else { ch };
        if ch == ' ' {
            if last_space || out.is_empty() {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(ch);
    }
    let trimmed = out.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        "project".to_string()
    } else {
        trimmed.to_string()
    }
}

/// `<id>_<sanitized title>.sb3`, the file name used inside exports and for single downloads.
pub fn export_file_name(id: u64, title: &str, format: ProjectFormat) -> String {
    format!("{id}_{}.{}", sanitize_title(title), format.extension())
}

/// Where a project picked to be saved at `path` really goes. Only the download tells which
/// Scratch version a project is from, and Scratch goes by the extension, so a `.sb3` name
/// changes for an older one, to a name that isn't taken.
pub fn path_for_format(path: &Path, format: ProjectFormat) -> PathBuf {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == format.extension() || !matches!(ext.as_str(), "sb" | "sb2" | "sb3") {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    (1u32..)
        .map(|n| match n {
            1 => format!("{stem}.{}", format.extension()),
            n => format!("{stem} {n}.{}", format.extension()),
        })
        .map(|name| path.with_file_name(name))
        .find(|candidate| !candidate.exists())
        .expect("some number is free")
}

fn zip_options() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644)
}

/// Build the complete export ZIP in memory.
pub fn build_export_zip(
    items: &[ExportItem],
    account: &str,
    exported_at: &str,
) -> Result<Vec<u8>, String> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let mut meta_projects = Vec::with_capacity(items.len());
    let mut used: HashMap<String, usize> = HashMap::new();
    for item in items {
        let base = export_file_name(item.id, &item.title, item.format);
        let count = used.entry(base.clone()).or_insert(0);
        let file = if *count == 0 {
            base
        } else {
            let ext = item.format.extension();
            let stem = base.trim_end_matches(ext).trim_end_matches('.');
            format!("{stem}_{}.{ext}", *count + 1)
        };
        *count += 1;
        writer
            .start_file(file.as_str(), zip_options())
            .map_err(|e| format!("ZIP を作成できません: {e}"))?;
        writer
            .write_all(&item.bytes)
            .map_err(|e| format!("ZIP に書き込めません: {e}"))?;
        meta_projects.push(ExportMetaProject {
            id: item.id,
            title: item.title.clone(),
            file,
            shared: item.shared,
            trashed: item.trashed,
        });
    }
    let meta = ExportMeta {
        format: EXPORT_FORMAT.to_string(),
        version: EXPORT_VERSION,
        exported_at: exported_at.to_string(),
        account: account.to_string(),
        projects: meta_projects,
    };
    let meta_json =
        serde_json::to_vec_pretty(&meta).map_err(|e| format!("meta.json を作成できません: {e}"))?;
    writer
        .start_file("meta.json", zip_options())
        .map_err(|e| format!("ZIP を作成できません: {e}"))?;
    writer
        .write_all(&meta_json)
        .map_err(|e| format!("ZIP に書き込めません: {e}"))?;
    let cursor = writer
        .finish()
        .map_err(|e| format!("ZIP を完了できません: {e}"))?;
    Ok(cursor.into_inner())
}

/// Validate that `bytes` is a real Scratch 3 project archive (`.sb3`).
pub fn validate_sb3(bytes: &[u8]) -> Result<Sb3Summary, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "ZIP として開けません / not a ZIP archive".to_string())?;
    let mut file = archive
        .by_name("project.json")
        .map_err(|_| "project.json がありません / missing project.json".to_string())?;
    let mut json = String::new();
    file.read_to_string(&mut json)
        .map_err(|e| format!("project.json を読めません / unreadable project.json: {e}"))?;
    let value: serde_json::Value = serde_json::from_str(&json)
        .map_err(|_| "project.json が壊れています / corrupt project.json".to_string())?;
    let targets = value
        .get("targets")
        .and_then(|t| t.as_array())
        .ok_or_else(|| "project.json に targets がありません / missing targets".to_string())?;
    let has_stage = targets
        .iter()
        .any(|t| t.get("isStage").and_then(|v| v.as_bool()) == Some(true));
    if !has_stage {
        return Err("ステージが見つかりません / no stage target".to_string());
    }
    Ok(Sb3Summary {
        target_count: targets.len(),
    })
}

fn is_ignored_entry(name: &str) -> bool {
    if name.ends_with('/') {
        return true;
    }
    let base = name.rsplit('/').next().unwrap_or(name);
    name.starts_with("__MACOSX/") || name.contains("/__MACOSX/") || base.starts_with('.')
}

fn file_stem_lossy(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let lower = base.to_lowercase();
    let stem = if lower.ends_with(".sb3") || lower.ends_with(".sb2") || lower.ends_with(".zip") {
        &base[..base.len() - 4]
    } else if lower.ends_with(".sb") {
        &base[..base.len() - 3]
    } else {
        base
    };
    stem.trim().to_string()
}

fn extension_of(name: &str) -> String {
    name.rsplit('.')
        .next()
        .map(|e| e.to_lowercase())
        .unwrap_or_default()
}

/// Parse a `.sb3` file or our exported `.zip` into upload candidates.
pub fn parse_import_file(file_name: &str, bytes: &[u8]) -> Vec<RawCandidate> {
    let ext = extension_of(file_name);
    match ext.as_str() {
        "sb3" => {
            let title = file_stem_lossy(file_name);
            let title = if title.is_empty() {
                "project".to_string()
            } else {
                title
            };
            match validate_sb3(bytes) {
                Ok(_) => vec![RawCandidate {
                    source_name: file_name.to_string(),
                    title,
                    project_id: None,
                    from_meta: false,
                    size: bytes.len(),
                    bytes: Some(Arc::from(bytes)),
                    error: None,
                }],
                Err(err) => vec![RawCandidate::invalid(file_name, &title, err)],
            }
        }
        "zip" => parse_import_zip(file_name, bytes),
        _ => Vec::new(),
    }
}

fn parse_import_zip(file_name: &str, bytes: &[u8]) -> Vec<RawCandidate> {
    let mut archive = match ZipArchive::new(Cursor::new(bytes)) {
        Ok(a) => a,
        Err(_) => {
            return vec![RawCandidate::invalid(
                file_name,
                &file_stem_lossy(file_name),
                "ZIP として開けません / not a ZIP archive",
            )];
        }
    };
    let meta = read_meta_from_archive(&mut archive);
    // Match meta entries by full path or by base name.
    let mut meta_by_file: HashMap<String, ExportMetaProject> = HashMap::new();
    if let Some(meta) = meta.as_ref() {
        for p in &meta.projects {
            meta_by_file.insert(p.file.clone(), p.clone());
            if let Some(base) = p.file.rsplit('/').next() {
                meta_by_file.insert(base.to_string(), p.clone());
            }
        }
    }
    let mut out = Vec::new();
    let mut saw_project = false;
    for i in 0..archive.len() {
        if out.len() >= MAX_IMPORT_CANDIDATES {
            break;
        }
        let (name, data): (String, Result<Vec<u8>, String>) = {
            let entry = match archive.by_index(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let name = entry.name().to_string();
            if is_ignored_entry(&name) {
                continue;
            }
            match extension_of(&name).as_str() {
                "sb3" => {}
                "sb" | "sb2" => {
                    saw_project = true;
                    out.push(RawCandidate::invalid(
                        &name,
                        &file_stem_lossy(&name),
                        "アップロードできるのは Scratch 3.0 の .sb3 だけです / only Scratch 3.0 .sb3 files can be uploaded",
                    ));
                    continue;
                }
                _ => continue,
            }
            if entry.size() as usize > MAX_SB3_BYTES {
                (
                    name,
                    Err("ファイルが大きすぎます / file is too large".to_string()),
                )
            } else {
                let mut data = Vec::with_capacity(entry.size() as usize);
                match entry
                    .take((MAX_SB3_BYTES + 1) as u64)
                    .read_to_end(&mut data)
                {
                    Ok(_) if data.len() <= MAX_SB3_BYTES => (name, Ok(data)),
                    Ok(_) => (
                        name,
                        Err("ファイルが大きすぎます / file is too large".to_string()),
                    ),
                    Err(e) => (
                        name,
                        Err(format!("ZIP を展開できません / unzip failed: {e}")),
                    ),
                }
            }
        };
        saw_project = true;
        let base = name.rsplit('/').next().unwrap_or(&name);
        let meta_hit = meta_by_file.get(&name).or_else(|| meta_by_file.get(base));
        let fallback_title = file_stem_lossy(base);
        let title = meta_hit
            .map(|m| m.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(fallback_title);
        let project_id = meta_hit.map(|m| m.id);
        let from_meta = meta_hit.is_some();
        match data {
            Ok(bytes) => match validate_sb3(&bytes) {
                Ok(_) => {
                    out.push(RawCandidate {
                        source_name: name,
                        title,
                        project_id,
                        from_meta,
                        size: bytes.len(),
                        bytes: Some(Arc::from(bytes)),
                        error: None,
                    });
                }
                Err(err) => out.push(RawCandidate::invalid(&name, &title, err)),
            },
            Err(err) => out.push(RawCandidate::invalid(&name, &title, err)),
        }
    }
    if !saw_project && file_name.to_lowercase().ends_with(".zip") {
        out.push(RawCandidate::invalid(
            file_name,
            &file_stem_lossy(file_name),
            "ZIP に .sb3 ファイルがありません / no .sb3 files in the ZIP",
        ));
    }
    out
}

fn read_meta_from_archive(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Option<ExportMeta> {
    let mut file = archive.by_name("meta.json").ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let meta: ExportMeta = serde_json::from_str(&text).ok()?;
    (meta.format == EXPORT_FORMAT).then_some(meta)
}

/// Read `meta.json` from an export ZIP, if present and from ScratchUploader.
pub fn read_export_meta(bytes: &[u8]) -> Option<ExportMeta> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    read_meta_from_archive(&mut archive)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sb3(target_name: &str) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("project.json", zip_options()).unwrap();
        let json = format!(
            r#"{{"targets":[{{"isStage":true,"name":"Stage","blocks":{{}}}},{{"isStage":false,"name":"{target_name}","blocks":{{}}}}],"monitors":[],"extensions":[],"meta":{{"semver":"3.0.0"}}}}"#
        );
        w.write_all(json.as_bytes()).unwrap();
        w.start_file("asset.svg", zip_options()).unwrap();
        w.write_all(b"<svg/>").unwrap();
        w.finish().unwrap().into_inner()
    }

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            w.start_file(*name, zip_options()).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn sanitize_strips_path_and_reserved_characters() {
        assert_eq!(
            sanitize_title("a/b\\c:d*e?f\"g<h>i|j"),
            "a b c d e f g h i j"
        );
        assert_eq!(sanitize_title("  hello   world.  "), "hello world");
        assert_eq!(sanitize_title("///"), "project");
        assert_eq!(sanitize_title(""), "project");
        assert_eq!(sanitize_title(&"x".repeat(100)).chars().count(), 64);
        assert_eq!(sanitize_title("日本語 タイトル"), "日本語 タイトル");
    }

    #[test]
    fn validate_sb3_accepts_real_shape_and_rejects_garbage() {
        let sb3 = make_sb3("Sprite1");
        assert_eq!(validate_sb3(&sb3).unwrap().target_count, 2);
        assert!(validate_sb3(b"not a zip").is_err());
        let no_stage = make_zip(&[(
            "project.json",
            br#"{"targets":[{"isStage":false,"name":"S"}]}"#,
        )]);
        assert!(validate_sb3(&no_stage).is_err());
        let missing = make_zip(&[("other.txt", b"hi")]);
        assert!(validate_sb3(&missing).is_err());
    }

    #[test]
    fn export_then_reimport_roundtrip() {
        let a = make_sb3("SpriteA");
        let b = make_sb3("SpriteB");
        let items = vec![
            ExportItem {
                id: 123,
                title: "My / Cool: Project".into(),
                shared: true,
                trashed: false,
                format: ProjectFormat::Sb3,
                bytes: a.clone(),
            },
            ExportItem {
                id: 456,
                title: "Second".into(),
                shared: false,
                trashed: false,
                format: ProjectFormat::Sb3,
                bytes: b.clone(),
            },
        ];
        let zip = build_export_zip(&items, "alice", "2026-12-15T00:00:00.000Z").unwrap();
        let meta = read_export_meta(&zip).unwrap();
        assert_eq!(meta.format, EXPORT_FORMAT);
        assert_eq!(meta.account, "alice");
        assert_eq!(meta.projects.len(), 2);
        assert_eq!(meta.projects[0].file, "123_My Cool Project.sb3");
        let cands = parse_import_file("backup.zip", &zip);
        assert_eq!(cands.len(), 2);
        assert!(cands.iter().all(|c| c.is_valid() && c.from_meta));
        let first = cands.iter().find(|c| c.project_id == Some(123)).unwrap();
        assert_eq!(first.title, "My / Cool: Project");
        assert_eq!(first.bytes.as_deref().unwrap(), a.as_slice());
        let second = cands.iter().find(|c| c.project_id == Some(456)).unwrap();
        assert_eq!(second.title, "Second");
    }

    #[test]
    fn single_sb3_import_has_no_id_and_uses_file_stem() {
        let sb3 = make_sb3("Stage");
        let cands = parse_import_file("My Game.sb3", &sb3);
        assert_eq!(cands.len(), 1);
        assert!(cands[0].is_valid());
        assert_eq!(cands[0].title, "My Game");
        assert_eq!(cands[0].project_id, None);
        assert!(!cands[0].from_meta);
    }

    #[test]
    fn invalid_sb3_is_reported_as_invalid_candidate() {
        let cands = parse_import_file("broken.sb3", b"nope");
        assert_eq!(cands.len(), 1);
        assert!(!cands[0].is_valid());
        assert!(cands[0].error.is_some());
    }

    #[test]
    fn plain_zip_without_meta_lists_nested_sb3_and_ignores_junk() {
        let sb3 = make_sb3("Sprite");
        let zip = make_zip(&[
            ("folder/Game One.sb3", &sb3),
            ("__MACOSX/folder/._Game One.sb3", b"junk"),
            ("folder/.hidden.sb3", b"junk"),
            ("readme.txt", b"hi"),
        ]);
        let cands = parse_import_file("bundle.zip", &zip);
        assert_eq!(cands.len(), 1);
        assert!(cands[0].is_valid());
        assert_eq!(cands[0].title, "Game One");
        assert_eq!(cands[0].project_id, None);
        assert!(!cands[0].from_meta);
    }

    #[test]
    fn zip_without_sb3_reports_helpful_error() {
        let zip = make_zip(&[("readme.txt", b"hi")]);
        let cands = parse_import_file("empty.zip", &zip);
        assert_eq!(cands.len(), 1);
        assert!(!cands[0].is_valid());
    }

    #[test]
    fn unsupported_extension_is_ignored() {
        assert!(parse_import_file("notes.txt", b"hello").is_empty());
        assert!(parse_import_file("image.png", b"hello").is_empty());
    }

    #[test]
    fn duplicate_export_names_stay_unique() {
        let sb3 = make_sb3("S");
        let items = vec![
            ExportItem {
                id: 1,
                title: "Same".into(),
                shared: false,
                trashed: false,
                format: ProjectFormat::Sb3,
                bytes: sb3.clone(),
            },
            ExportItem {
                id: 1,
                title: "Same".into(),
                shared: false,
                trashed: false,
                format: ProjectFormat::Sb3,
                bytes: sb3.clone(),
            },
        ];
        let zip = build_export_zip(&items, "bob", "t").unwrap();
        let meta = read_export_meta(&zip).unwrap();
        assert_ne!(meta.projects[0].file, meta.projects[1].file);
        assert!(meta.projects[1].file.ends_with(".sb3"));
        let cands = parse_import_file("dup.zip", &zip);
        assert_eq!(cands.len(), 2);
    }
}
