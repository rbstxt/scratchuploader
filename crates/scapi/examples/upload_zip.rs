//! Uploads every project of a ScratchUploader export ZIP that the account doesn't have yet,
//! for checking the pacing against the real site.
//!
//! `cargo run -p scapi --example upload_zip -- <export.zip>`, with the session id on stdin so
//! it never shows up in the process list or shell history.

use std::collections::HashSet;
use std::io::Read;
use std::time::Instant;

use scapi::{CancelToken, ProjectKind, ScratchClient};

type AnyError = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() -> Result<(), AnyError> {
    let path = std::env::args().nth(1).ok_or("usage: upload_zip <zip>")?;
    let mut session = String::new();
    std::io::stdin().read_to_string(&mut session)?;
    let client = ScratchClient::with_session_id(session.trim().trim_matches('"'))?;
    let info = client.session_info().await?;
    println!("signed in as {}", info.username);

    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let meta: serde_json::Value = serde_json::from_reader(archive.by_name("meta.json")?)?;
    let have: HashSet<String> = client
        .list_projects(ProjectKind::All)
        .await?
        .into_iter()
        .map(|p| p.title)
        .collect();
    let started = Instant::now();
    for project in meta["projects"].as_array().ok_or("no projects")? {
        let title = project["title"].as_str().ok_or("no title")?;
        if have.contains(title) {
            continue;
        }
        let mut sb3 = Vec::new();
        archive
            .by_name(project["file"].as_str().ok_or("no file")?)?
            .read_to_end(&mut sb3)?;
        let result = client
            .create_project_with(title, &sb3, &CancelToken::new(), &|wait| {
                println!("  waiting {:.1}s", wait.as_secs_f64());
            })
            .await;
        let at = started.elapsed().as_secs_f64();
        match result {
            Ok(id) => println!("{at:7.1}s {title} -> {id}"),
            Err(err) => {
                println!("{at:7.1}s {title} FAILED: {err:?}");
                return Err(err.into());
            }
        }
    }
    Ok(())
}
