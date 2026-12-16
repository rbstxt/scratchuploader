//! Packing and unpacking Scratch 3 project files (`.sb3`).
//!
//! The Scratch project server does not store `.sb3` archives. It stores the
//! project's `project.json`, and every costume and sound lives separately on
//! the asset server under its `md5ext` (the MD5 of the file plus its
//! extension). Downloading a project therefore means fetching `project.json`
//! and each referenced asset and zipping them together, and uploading means
//! the reverse: send each asset to the asset server, then send `project.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};

use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{Result, ScapiError};

/// A Scratch 3 project split into its `project.json` and asset files.
#[derive(Clone, Debug, PartialEq)]
pub struct UnpackedSb3 {
    /// Parsed `project.json`, with asset ids corrected to match file contents.
    pub project: Value,
    /// Asset files keyed by `md5ext`, each referenced by `project`.
    pub assets: BTreeMap<String, Vec<u8>>,
}

impl UnpackedSb3 {
    /// Serializes `project` back to JSON bytes for the project server.
    pub fn project_json(&self) -> Vec<u8> {
        serde_json::to_vec(&self.project).unwrap_or_default()
    }
}

fn invalid(message: impl Into<String>) -> ScapiError {
    ScapiError::InvalidProject(message.into())
}

/// Returns `true` when `bytes` look like a ZIP archive.
pub fn looks_like_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

/// Returns `true` for a safe `md5ext`: 32 lowercase hex digits, a dot and a
/// short alphanumeric extension. Anything else is rejected so that names taken
/// from `project.json` can't reach other URL paths or archive locations.
pub fn is_valid_md5ext(md5ext: &str) -> bool {
    let Some((hash, ext)) = md5ext.split_once('.') else {
        return false;
    };
    hash.len() == 32
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !ext.is_empty()
        && ext.len() <= 8
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Returns `true` when `project` is a Scratch 3 `project.json` (it has `targets`).
pub fn is_scratch3(project: &Value) -> bool {
    project.get("targets").is_some_and(Value::is_array)
}

fn asset_md5ext(asset: &Value) -> Option<String> {
    if let Some(md5ext) = asset.get("md5ext").and_then(Value::as_str) {
        return Some(md5ext.to_ascii_lowercase());
    }
    let id = asset.get("assetId").and_then(Value::as_str)?;
    let format = asset.get("dataFormat").and_then(Value::as_str)?;
    Some(format!("{id}.{format}").to_ascii_lowercase())
}

fn for_each_asset_mut(
    project: &mut Value,
    mut f: impl FnMut(&mut Value) -> Result<()>,
) -> Result<()> {
    let targets = project
        .get_mut("targets")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            invalid("project.json has no targets (Scratch 2.0 projects are not supported)")
        })?;
    for target in targets {
        for key in ["costumes", "sounds"] {
            if let Some(list) = target.get_mut(key).and_then(Value::as_array_mut) {
                for asset in list {
                    f(asset)?;
                }
            }
        }
    }
    Ok(())
}

/// Lists the distinct `md5ext` names of every costume and sound in a
/// Scratch 3 `project.json`, in sorted order.
pub fn asset_md5exts(project: &Value) -> Result<Vec<String>> {
    let mut project = project.clone();
    let mut names = BTreeSet::new();
    for_each_asset_mut(&mut project, |asset| {
        let md5ext = asset_md5ext(asset).ok_or_else(|| invalid("an asset has no md5ext"))?;
        if !is_valid_md5ext(&md5ext) {
            return Err(invalid(format!(
                "invalid asset name: {}",
                truncate(&md5ext)
            )));
        }
        names.insert(md5ext);
        Ok(())
    })?;
    Ok(names.into_iter().collect())
}

fn truncate(s: &str) -> String {
    s.chars().take(60).collect()
}

/// Builds an `.sb3` archive from `project.json` bytes and its asset files.
pub fn pack_sb3(project_json: &[u8], assets: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let io = |e: std::io::Error| ScapiError::Io(e.to_string());
    let zerr = |e: zip::result::ZipError| ScapiError::Io(e.to_string());
    writer.start_file("project.json", options).map_err(zerr)?;
    writer.write_all(project_json).map_err(io)?;
    for (name, bytes) in assets {
        if !is_valid_md5ext(name) {
            return Err(invalid(format!("invalid asset name: {}", truncate(name))));
        }
        writer.start_file(name.as_str(), options).map_err(zerr)?;
        writer.write_all(bytes).map_err(io)?;
    }
    let cursor = writer.finish().map_err(zerr)?;
    Ok(cursor.into_inner())
}

/// Reads an `.sb3` archive into its `project.json` and the assets it uses.
///
/// Each asset's MD5 is computed from the file itself. When it differs from the
/// id in `project.json` (some editors write stale ids), the id in the returned
/// project is corrected, because the asset server rejects mismatched uploads.
pub fn unpack_sb3(bytes: &[u8]) -> Result<UnpackedSb3> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| invalid(format!("not a valid sb3 archive: {e}")))?;

    // Index entries by lowercase base name, so assets stored in a folder or
    // with uppercase names are still found.
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else {
            continue;
        };
        if file.is_dir() {
            continue;
        }
        let base = file
            .name()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        index.entry(base).or_insert(i);
    }

    let read_entry = |archive: &mut ZipArchive<Cursor<&[u8]>>, i: usize| -> Result<Vec<u8>> {
        let mut file = archive
            .by_index(i)
            .map_err(|e| invalid(format!("unreadable entry: {e}")))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .map_err(|e| invalid(format!("unreadable entry: {e}")))?;
        Ok(buf)
    };

    let project_index = *index
        .get("project.json")
        .ok_or_else(|| invalid("missing project.json"))?;
    let project_bytes = read_entry(&mut archive, project_index)?;
    let mut project: Value = serde_json::from_slice(&project_bytes)
        .map_err(|e| invalid(format!("corrupt project.json: {e}")))?;

    let mut contents: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for_each_asset_mut(&mut project, |asset| {
        let original = asset_md5ext(asset).ok_or_else(|| invalid("an asset has no md5ext"))?;
        let ext = original
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_string())
            .filter(|ext| {
                !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            .ok_or_else(|| invalid(format!("invalid asset name: {}", truncate(&original))))?;
        if !contents.contains_key(&original) {
            let i = *index
                .get(&original)
                .ok_or_else(|| invalid(format!("missing asset file: {}", truncate(&original))))?;
            let data = read_entry(&mut archive, i)?;
            contents.insert(original.clone(), data);
        }
        let data = &contents[&original];
        let hash = format!("{:x}", md5::compute(data));
        let md5ext = format!("{hash}.{ext}");
        if let Some(obj) = asset.as_object_mut() {
            obj.insert("assetId".into(), Value::String(hash));
            obj.insert("md5ext".into(), Value::String(md5ext.clone()));
        }
        assets.entry(md5ext).or_insert_with(|| data.clone());
        Ok(())
    })?;

    Ok(UnpackedSb3 { project, assets })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn md5ext_of(data: &[u8], ext: &str) -> String {
        format!("{:x}.{ext}", md5::compute(data))
    }

    #[test]
    fn unpacking_keeps_block_order_and_every_digit() {
        // Scratch runs scripts in block order, so "z" has to stay ahead of "a".
        let json = r#"{"targets":[{"costumes":[],"sounds":[],"blocks":{"z":{"x":119.99999999999993},"a":{"x":1.0200004577636719}}}],"meta":{}}"#;
        let sb3 = pack_sb3(json.as_bytes(), &BTreeMap::new()).unwrap();
        let sent = unpack_sb3(&sb3).unwrap().project_json();
        assert_eq!(String::from_utf8(sent).unwrap(), json);
    }

    #[test]
    fn md5ext_validation_rejects_paths_and_odd_names() {
        assert!(is_valid_md5ext("0123456789abcdef0123456789abcdef.svg"));
        assert!(!is_valid_md5ext("0123456789ABCDEF0123456789abcdef.svg"));
        assert!(!is_valid_md5ext("../etc/passwd"));
        assert!(!is_valid_md5ext("0123456789abcdef0123456789abcdef.sv/g"));
        assert!(!is_valid_md5ext("0123456789abcdef0123456789abcdef"));
        assert!(!is_valid_md5ext("abc.png"));
    }

    #[test]
    fn asset_md5exts_dedupes_and_supports_asset_id_form() {
        let a = md5ext_of(b"a", "svg");
        let b_hash = format!("{:x}", md5::compute(b"b"));
        let project = json!({
            "targets": [
                {"costumes": [{"md5ext": a}], "sounds": [{"assetId": b_hash, "dataFormat": "wav"}]},
                {"costumes": [{"md5ext": a}], "sounds": []}
            ]
        });
        assert_eq!(asset_md5exts(&project).unwrap(), {
            let mut v = vec![a.clone(), format!("{b_hash}.wav")];
            v.sort();
            v
        });
    }

    #[test]
    fn scratch2_project_is_rejected() {
        let project = json!({"objName": "Stage", "children": []});
        assert!(!is_scratch3(&project));
        assert!(matches!(
            asset_md5exts(&project),
            Err(ScapiError::InvalidProject(_))
        ));
    }

    #[test]
    fn bad_asset_name_in_project_json_is_rejected() {
        let project = json!({"targets": [{"costumes": [{"md5ext": "../../x.svg"}]}]});
        assert!(asset_md5exts(&project).is_err());
    }

    #[test]
    fn pack_then_unpack_roundtrips() {
        let svg = b"<svg/>".to_vec();
        let wav = b"RIFFwav".to_vec();
        let svg_name = md5ext_of(&svg, "svg");
        let wav_name = md5ext_of(&wav, "wav");
        let project = json!({
            "targets": [{"costumes": [{"assetId": svg_name[..32], "md5ext": svg_name, "dataFormat": "svg"}],
                         "sounds": [{"assetId": wav_name[..32], "md5ext": wav_name, "dataFormat": "wav"}]}]
        });
        let mut assets = BTreeMap::new();
        assets.insert(svg_name.clone(), svg.clone());
        assets.insert(wav_name.clone(), wav.clone());
        let sb3 = pack_sb3(&serde_json::to_vec(&project).unwrap(), &assets).unwrap();
        assert!(looks_like_zip(&sb3));

        let unpacked = unpack_sb3(&sb3).unwrap();
        assert_eq!(unpacked.project, project);
        assert_eq!(unpacked.assets, assets);
    }

    #[test]
    fn unpack_fixes_stale_ids_and_finds_nested_uppercase_entries() {
        let svg = b"<svg>real</svg>".to_vec();
        let stale = "ffffffffffffffffffffffffffffffff.svg";
        let project = json!({"targets": [{"costumes": [{"assetId": &stale[..32], "md5ext": stale, "dataFormat": "svg"}]}]});

        let options = SimpleFileOptions::default();
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("project.json", options).unwrap();
        w.write_all(&serde_json::to_vec(&project).unwrap()).unwrap();
        w.start_file(
            format!(
                "folder/{}",
                stale.to_ascii_uppercase().replace(".SVG", ".svg")
            ),
            options,
        )
        .unwrap();
        w.write_all(&svg).unwrap();
        let sb3 = w.finish().unwrap().into_inner();

        let unpacked = unpack_sb3(&sb3).unwrap();
        let real = md5ext_of(&svg, "svg");
        let costume = &unpacked.project["targets"][0]["costumes"][0];
        assert_eq!(costume["md5ext"], json!(real));
        assert_eq!(costume["assetId"], json!(&real[..32]));
        assert_eq!(unpacked.assets.get(&real), Some(&svg));
    }

    #[test]
    fn unpack_reports_missing_asset_and_missing_project_json() {
        let project = json!({"targets": [{"costumes": [{"md5ext": md5ext_of(b"x", "png")}]}]});
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("project.json", SimpleFileOptions::default())
            .unwrap();
        w.write_all(&serde_json::to_vec(&project).unwrap()).unwrap();
        let sb3 = w.finish().unwrap().into_inner();
        assert!(
            matches!(unpack_sb3(&sb3), Err(ScapiError::InvalidProject(m)) if m.contains("missing asset"))
        );

        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("other.txt", SimpleFileOptions::default())
            .unwrap();
        let zip = w.finish().unwrap().into_inner();
        assert!(
            matches!(unpack_sb3(&zip), Err(ScapiError::InvalidProject(m)) if m.contains("project.json"))
        );
    }
}
