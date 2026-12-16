//! Turning what the project server sends into a file Scratch can open.
//!
//! The server answers with whatever was last saved: usually a bare `project.json`, sometimes a
//! ZIP holding only `project.json` or lacking some assets, and for old projects Scratch 2.0 JSON
//! or a whole Scratch 1.4 file. A [`Plan`] works out which files are still needed and puts them
//! together. `project.json` itself is never rewritten, because hacked projects depend on
//! details a JSON round trip loses; only the file numbers of a Scratch 2.0 project are filled in.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{Result, ScapiError};
use crate::loose::{Loose, Span};
use crate::sb3::looks_like_zip;

/// Which Scratch version a project file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectFormat {
    /// Scratch 1.4.
    Sb,
    /// Scratch 2.0.
    Sb2,
    /// Scratch 3.0.
    Sb3,
}

impl ProjectFormat {
    /// The file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Sb => "sb",
            Self::Sb2 => "sb2",
            Self::Sb3 => "sb3",
        }
    }
}

/// A downloaded project, ready to be written to disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadedProject {
    /// The kind of file `bytes` is.
    pub format: ProjectFormat,
    /// The project file.
    pub bytes: Vec<u8>,
    /// Costumes and sounds the project names that Scratch doesn't have. Scratch shows the same
    /// gaps, so they don't stop a download.
    pub missing: Vec<String>,
}

/// A file the project still needs: `name` on the asset server, `path` in the archive.
#[derive(Debug, PartialEq)]
struct Wanted {
    name: String,
    path: String,
}

/// What a download has so far and what is left to fetch.
#[derive(Debug)]
pub(crate) struct Plan {
    format: ProjectFormat,
    /// The server's answer when it already was a whole file.
    archive: Option<Vec<u8>>,
    /// `archive` can be saved as it is unless something gets added to it.
    tidy: bool,
    json: Vec<u8>,
    wanted: Vec<Wanted>,
}

fn broken(what: &str) -> ScapiError {
    ScapiError::InvalidProject(what.into())
}

fn zip_error(err: impl std::fmt::Display) -> ScapiError {
    ScapiError::InvalidProject(format!("unreadable project archive: {err}"))
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether `name` can be asked for and stored. Asset names are MD5 hashes, but projects edited
/// by hand use others and the asset server has some of those, so only names that could point
/// somewhere else are turned down.
pub(crate) fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && !name.eq_ignore_ascii_case("project.json")
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

/// Whether `data` is what `name` promises. Names that aren't an MD5 hash promise nothing.
pub(crate) fn matches_name(name: &str, data: &[u8]) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    stem.len() != 32
        || !stem.bytes().all(|b| b.is_ascii_hexdigit())
        || format!("{:x}", md5::compute(data)).eq_ignore_ascii_case(stem)
}

impl Plan {
    /// Reads the project server's answer.
    pub fn read(payload: Vec<u8>) -> Result<Self> {
        if payload.starts_with(b"ScratchV") {
            return Ok(Self {
                format: ProjectFormat::Sb,
                archive: Some(payload),
                tidy: true,
                json: Vec::new(),
                wanted: Vec::new(),
            });
        }
        let mut have = HashSet::new();
        let mut tidy = true;
        let (json, archive) = if looks_like_zip(&payload) {
            let mut zip = ZipArchive::new(Cursor::new(payload.as_slice())).map_err(zip_error)?;
            // Scratch looks for assets next to project.json; a folder in between hides them.
            tidy = !zip.file_names().any(|name| name.contains(['/', '\\']));
            have.extend(zip.file_names().map(|name| base_name(name).to_string()));
            let index = project_json_index(&zip).ok_or_else(|| broken("missing project.json"))?;
            let mut json = Vec::new();
            zip.by_index(index)
                .map_err(zip_error)?
                .read_to_end(&mut json)
                .map_err(zip_error)?;
            (json, Some(payload))
        } else {
            (payload, None)
        };

        let doc = Loose(&json);
        let unreadable = || broken("project.json is cut off or unreadable");
        let root = doc.root().ok_or_else(unreadable)?;
        let members = doc.members(&root).ok_or_else(unreadable)?;
        let has = |key: &str| members.iter().any(|(k, _)| k == key);
        if has("targets") {
            let wanted = sb3_wanted(doc, &members, &have).ok_or_else(unreadable)?;
            Ok(Self {
                format: ProjectFormat::Sb3,
                archive,
                tidy,
                json,
                wanted,
            })
        } else if has("objName") || has("children") {
            let (wanted, edits) = sb2_wanted(doc, &root, &members, &have).ok_or_else(unreadable)?;
            Ok(Self {
                format: ProjectFormat::Sb2,
                archive,
                tidy: tidy && edits.is_empty(),
                json: apply(&json, edits),
                wanted,
            })
        } else {
            Err(broken("not a Scratch project"))
        }
    }

    /// The assets to fetch.
    pub fn names(&self) -> Vec<String> {
        self.wanted
            .iter()
            .map(|w| w.name.clone())
            .filter(|name| is_safe_asset_name(name))
            .collect()
    }

    /// Builds the project file from the assets that could be fetched, by name.
    pub fn finish(self, mut files: HashMap<String, Vec<u8>>) -> Result<DownloadedProject> {
        let mut added = Vec::new();
        let mut missing = Vec::new();
        for Wanted { name, path } in self.wanted {
            match files.remove(&name) {
                Some(data) => added.push((path, data)),
                None => missing.push(name),
            }
        }
        let bytes = match self.archive {
            Some(archive) if self.tidy && added.is_empty() => archive,
            archive => build(&self.json, archive.as_deref(), &added)?,
        };
        Ok(DownloadedProject {
            format: self.format,
            bytes,
            missing,
        })
    }
}

/// The `project.json` closest to the top of the archive.
fn project_json_index(zip: &ZipArchive<Cursor<&[u8]>>) -> Option<usize> {
    (0..zip.len())
        .filter_map(|i| Some((i, zip.name_for_index(i)?)))
        .filter(|(_, name)| base_name(name) == "project.json")
        .min_by_key(|(_, name)| name.len())
        .map(|(i, _)| i)
}

fn build(json: &[u8], archive: Option<&[u8]>, added: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let io = |e: std::io::Error| ScapiError::Io(e.to_string());
    let failed = |e: zip::result::ZipError| ScapiError::Io(e.to_string());
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let mut used = HashSet::from(["project.json".to_string()]);
    writer.start_file("project.json", options).map_err(failed)?;
    writer.write_all(json).map_err(io)?;
    if let Some(archive) = archive {
        let mut zip = ZipArchive::new(Cursor::new(archive)).map_err(zip_error)?;
        for i in 0..zip.len() {
            let file = zip.by_index_raw(i).map_err(zip_error)?;
            let name = base_name(file.name()).to_string();
            if !name.is_empty() && used.insert(name.clone()) {
                writer.raw_copy_file_rename(file, name).map_err(failed)?;
            }
        }
    }
    for (path, data) in added {
        if used.insert(path.clone()) {
            writer.start_file(path.as_str(), options).map_err(failed)?;
            writer.write_all(data).map_err(io)?;
        }
    }
    Ok(writer.finish().map_err(failed)?.into_inner())
}

/// The last member called `key`, the one JavaScript keeps when a key is repeated.
fn find<'a>(members: &'a [(String, Span)], key: &str) -> Option<&'a Span> {
    members.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Every asset of a Scratch 3.0 project that isn't in `have`, once each.
fn sb3_wanted(doc: Loose, root: &[(String, Span)], have: &HashSet<String>) -> Option<Vec<Wanted>> {
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    for target in doc.elements(find(root, "targets")?)? {
        let target = doc.members(&target)?;
        for (key, default_format) in [("costumes", Some("png")), ("sounds", None)] {
            let Some(list) = find(&target, key) else {
                continue;
            };
            for asset in doc.elements(list)? {
                let asset = doc.members(&asset)?;
                let text = |key| {
                    find(&asset, key)
                        .and_then(|v| doc.text(v))
                        .filter(|s| !s.is_empty())
                };
                // The editor goes by md5ext and makes one up from the id without it.
                let name = text("md5ext").or_else(|| {
                    let format = text("dataFormat").or(default_format.map(str::to_string))?;
                    Some(format!("{}.{format}", text("assetId")?))
                });
                if let Some(name) = name
                    && !have.contains(&name)
                    && seen.insert(name.clone())
                {
                    wanted.push(Wanted {
                        path: name.clone(),
                        name,
                    });
                }
            }
        }
    }
    Some(wanted)
}

/// A value to replace in `project.json`.
struct Edit {
    at: Span,
    with: String,
}

fn apply(json: &[u8], mut edits: Vec<Edit>) -> Vec<u8> {
    edits.sort_by_key(|e| e.at.start);
    let mut out = Vec::with_capacity(json.len() + edits.len() * 24);
    let mut from = 0;
    for edit in edits {
        out.extend_from_slice(&json[from..edit.at.start]);
        out.extend_from_slice(edit.with.as_bytes());
        from = edit.at.end;
    }
    out.extend_from_slice(&json[from..]);
    out
}

/// One image or sound of a Scratch 2.0 project.
struct Layer {
    name: String,
    ext: String,
    id_key: &'static str,
    /// Where the object's number is, if it has one, and where it would go otherwise.
    id_at: Option<Span>,
    insert_at: usize,
    id: Option<u64>,
}

impl Layer {
    fn has_file(&self, have: &HashSet<String>) -> bool {
        self.id
            .is_some_and(|id| have.contains(&format!("{id}.{}", self.ext)))
    }
}

/// Every asset of a Scratch 2.0 project that isn't in `have`.
///
/// Inside a `.sb2`, files are numbered and the JSON refers to the numbers, but a project saved
/// online has -1 everywhere, so the numbers are handed out here.
fn sb2_wanted(
    doc: Loose,
    root: &Span,
    stage: &[(String, Span)],
    have: &HashSet<String>,
) -> Option<(Vec<Wanted>, Vec<Edit>)> {
    let mut targets = vec![doc.members(root)?];
    if let Some(children) = find(stage, "children") {
        for child in doc.elements(children)? {
            let child = doc.members(&child)?;
            // The rest are list and variable monitors.
            if find(&child, "listName").is_none() && find(&child, "target").is_none() {
                targets.push(child);
            }
        }
    }
    let mut layers = Vec::new();
    for target in &targets {
        for (list, name_key, id_key, default_ext) in [
            ("costumes", "baseLayerMD5", "baseLayerID", "png"),
            ("costumes", "textLayerMD5", "textLayerID", "png"),
            ("sounds", "md5", "soundID", "wav"),
        ] {
            let Some(list) = find(target, list) else {
                continue;
            };
            for object in doc.elements(list)? {
                let members = doc.members(&object)?;
                let Some(name) = find(&members, name_key)
                    .and_then(|v| doc.text(v))
                    .filter(|name| !name.is_empty())
                else {
                    continue;
                };
                let id_at = find(&members, id_key).cloned();
                let ext = name.rsplit_once('.').map(|(_, ext)| ext);
                layers.push(Layer {
                    ext: ext
                        .filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric()))
                        .unwrap_or(default_ext)
                        .to_string(),
                    name,
                    id_key,
                    id: id_at
                        .clone()
                        .and_then(|at| std::str::from_utf8(&doc.0[at]).ok()?.parse().ok()),
                    id_at,
                    insert_at: object.start + 1,
                });
            }
        }
    }

    let mut ids: HashMap<&str, u64> = HashMap::new();
    for layer in layers.iter().filter(|l| l.has_file(have)) {
        ids.entry(&layer.name).or_insert(layer.id?);
    }
    let mut next = have
        .iter()
        .filter_map(|name| name.split('.').next()?.parse::<u64>().ok())
        .max()
        .map_or(0, |max| max.saturating_add(1));
    let mut wanted = Vec::new();
    let mut edits = Vec::new();
    for layer in layers.iter().filter(|l| !l.has_file(have)) {
        let id = *ids.entry(&layer.name).or_insert_with(|| {
            let id = next;
            next += 1;
            wanted.push(Wanted {
                name: layer.name.clone(),
                path: format!("{id}.{}", layer.ext),
            });
            id
        });
        if layer.id != Some(id) {
            edits.push(match layer.id_at.clone() {
                Some(at) => Edit {
                    at,
                    with: id.to_string(),
                },
                None => Edit {
                    at: layer.insert_at..layer.insert_at,
                    with: format!("\"{}\":{id},", layer.id_key),
                },
            });
        }
    }
    Some((wanted, edits))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0cc175b9c0f1b6a831c399e269772661"; // "a"
    const B: &str = "92eb5ffee6ae2fec3ad71c777531578f"; // "b"

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut file = zip.by_index(i).unwrap();
                let mut data = Vec::new();
                file.read_to_end(&mut data).unwrap();
                (file.name().to_string(), data)
            })
            .collect()
    }

    fn files(list: &[(&str, &[u8])]) -> HashMap<String, Vec<u8>> {
        list.iter()
            .map(|(n, d)| (n.to_string(), d.to_vec()))
            .collect()
    }

    #[test]
    fn hacked_sb3_json_is_kept_byte_for_byte() {
        let json = format!(
            r#"{{"targets":[{{"lists":{{"_":["\ud800","\u\b0008",Infinity,1e999]}},"blocks":{{"z":1,"a":119.99999999999993}},
            "costumes":[{{"md5ext":"{A}.svg"}},{{"assetId":"{A}","dataFormat":"svg"}},{{"assetId":"{B}"}}],
            "sounds":[{{"md5ext":"hello.wav"}},{{"md5ext":"../x.wav"}},{{"name":"no file"}},null]}}]}}"#
        );
        let plan = Plan::read(json.clone().into_bytes()).unwrap();
        assert_eq!(
            plan.names(),
            [format!("{A}.svg"), format!("{B}.png"), "hello.wav".into()]
        );
        let done = plan
            .finish(files(&[(&format!("{A}.svg"), b"a"), ("hello.wav", b"hi")]))
            .unwrap();
        assert_eq!(done.format, ProjectFormat::Sb3);
        // What Scratch doesn't have is reported, names that can't be asked for included.
        assert_eq!(done.missing, [format!("{B}.png"), "../x.wav".into()]);
        assert_eq!(
            unzip(&done.bytes),
            [
                ("project.json".to_string(), json.into_bytes()),
                (format!("{A}.svg"), b"a".to_vec()),
                ("hello.wav".to_string(), b"hi".to_vec()),
            ]
        );
    }

    #[test]
    fn a_zip_without_its_assets_is_completed() {
        let json = format!(
            r#"{{"targets":[{{"costumes":[{{"md5ext":"{A}.svg"}},{{"md5ext":"{B}.svg"}}]}}]}}"#
        );
        let (a, b) = (format!("{A}.svg"), format!("{B}.svg"));
        let half = zip_of(&[("project.json", json.as_bytes()), (&a, b"a")]);
        let plan = Plan::read(half).unwrap();
        assert_eq!(plan.names(), [b.clone()]);
        let done = plan.finish(files(&[(&b, b"b")])).unwrap();
        let whole = [
            ("project.json".to_string(), json.clone().into_bytes()),
            (a.clone(), b"a".to_vec()),
            (b.clone(), b"b".to_vec()),
        ];
        assert_eq!(unzip(&done.bytes), whole);
        assert!(done.missing.is_empty());

        // A complete one is passed on untouched, unless a folder hides its files.
        let plan = Plan::read(done.bytes.clone()).unwrap();
        assert!(plan.names().is_empty());
        assert_eq!(plan.finish(HashMap::new()).unwrap().bytes, done.bytes);
        let nested = zip_of(&[
            ("game/", b""),
            (&format!("game/{a}"), b"a"),
            ("game/project.json", json.as_bytes()),
            (&format!("game/{b}"), b"b"),
        ]);
        let plan = Plan::read(nested).unwrap();
        assert!(plan.names().is_empty());
        assert_eq!(unzip(&plan.finish(HashMap::new()).unwrap().bytes), whole);
    }

    #[test]
    fn sb2_files_are_numbered() {
        let json = format!(
            r#"{{"objName":"Stage","costumes":[{{"baseLayerID":-1,"baseLayerMD5":"{A}.svg","textLayerMD5":"{B}.png"}}],
            "sounds":[{{"soundID": -1 ,"md5":"{B}.wav"}}], // note
            "children":[{{"objName":"Cat","costumes":[{{"baseLayerMD5":"{A}.svg","baseLayerID":-1}}]}},
            {{"listName":"l","contents":["\ud800"]}},{{"target":"Stage"}}]}}"#
        );
        let plan = Plan::read(json.into_bytes()).unwrap();
        let (svg, png, wav) = (format!("{A}.svg"), format!("{B}.png"), format!("{B}.wav"));
        assert_eq!(plan.names(), [svg.clone(), png.clone(), wav.clone()]);
        let done = plan
            .finish(files(&[(&svg, b"a"), (&png, b"b"), (&wav, b"b")]))
            .unwrap();
        assert_eq!(done.format, ProjectFormat::Sb2);
        let out = unzip(&done.bytes);
        let names: Vec<&str> = out.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["project.json", "0.svg", "1.png", "2.wav"]);
        assert_eq!(
            String::from_utf8(out[0].1.clone()).unwrap(),
            format!(
                r#"{{"objName":"Stage","costumes":[{{"textLayerID":1,"baseLayerID":0,"baseLayerMD5":"{A}.svg","textLayerMD5":"{B}.png"}}],
            "sounds":[{{"soundID": 2 ,"md5":"{B}.wav"}}], // note
            "children":[{{"objName":"Cat","costumes":[{{"baseLayerMD5":"{A}.svg","baseLayerID":0}}]}},
            {{"listName":"l","contents":["\ud800"]}},{{"target":"Stage"}}]}}"#
            )
        );
        // Read back, nothing is left to do.
        let again = Plan::read(done.bytes.clone()).unwrap();
        assert!(again.names().is_empty());
        assert_eq!(again.finish(HashMap::new()).unwrap().bytes, done.bytes);
    }

    #[test]
    fn scratch_1_files_pass_through_and_junk_is_refused() {
        let sb = b"ScratchV02 rest of the file".to_vec();
        let done = Plan::read(sb.clone()).unwrap().finish(HashMap::new());
        assert_eq!(
            done.unwrap(),
            DownloadedProject {
                format: ProjectFormat::Sb,
                bytes: sb,
                missing: Vec::new()
            }
        );
        for junk in [
            &b"<html></html>"[..],
            b"{}",
            b"",
            b"{\"targets\":[{\"costumes\":[",
            b"PK\x03\x04junk",
        ] {
            assert!(matches!(
                Plan::read(junk.to_vec()),
                Err(ScapiError::InvalidProject(_))
            ));
        }
    }

    #[test]
    fn contents_are_checked_against_md5_names_only() {
        assert!(matches_name(&format!("{A}.svg"), b"a"));
        assert!(matches_name(&format!("{}.svg", A.to_uppercase()), b"a"));
        assert!(!matches_name(&format!("{A}.svg"), b"b"));
        assert!(matches_name("hello.png", b"anything"));
    }
}
