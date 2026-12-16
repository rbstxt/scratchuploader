//! Downloads every shared project of the given Scratch users, to check that downloads work on
//! real projects. Needs no sign-in.
//!
//! ```sh
//! cargo run -p scapi --release --example download_user -- OUT_DIR USER...
//! ```

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use scapi::{ProjectFormat, ScratchClient};
use serde_json::Value;
use tokio::sync::Semaphore;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().ok_or("usage: download_user OUT_DIR USER...")?);
    let users: Vec<String> = args.collect();
    std::fs::create_dir_all(&out)?;
    let http = reqwest::Client::new();
    let client = ScratchClient::new()?;
    let slots = Arc::new(Semaphore::new(8));
    let mut tasks = Vec::new();
    for user in &users {
        let mut offset = 0;
        loop {
            let url = format!(
                "https://api.scratch.mit.edu/users/{user}/projects?limit=40&offset={offset}"
            );
            let page: Vec<Value> = http
                .get(&url)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            if page.is_empty() {
                break;
            }
            offset += page.len();
            for item in page {
                let id = item["id"].as_u64().unwrap_or_default();
                let (client, slots, out, user) =
                    (client.clone(), slots.clone(), out.clone(), user.clone());
                tasks.push(tokio::spawn(async move {
                    let _slot = slots.acquire().await.unwrap();
                    let line = match client.download_project(id).await {
                        Ok(p) => {
                            let ext = p.format.extension();
                            std::fs::write(out.join(format!("{id}.{ext}")), &p.bytes).unwrap();
                            let check = check(p.format, &p.bytes);
                            format!(
                                "{user}\t{id}\tok\t{ext}\t{}\tmissing={}\t{check}",
                                p.bytes.len(),
                                p.missing.join(",")
                            )
                        }
                        Err(err) => format!("{user}\t{id}\tFAILED\t{err}"),
                    };
                    println!("{line}");
                    line
                }));
            }
        }
    }
    let mut ok = 0;
    let mut failed = 0;
    for task in tasks {
        if task.await?.contains("\tok\t") {
            ok += 1;
        } else {
            failed += 1;
        }
    }
    eprintln!("done: {ok} ok, {failed} failed");
    Ok(())
}

/// How many files the archive holds, or what is wrong with it.
fn check(format: ProjectFormat, bytes: &[u8]) -> String {
    if format == ProjectFormat::Sb {
        return "sb".into();
    }
    match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut zip) => {
            let has_json = zip.by_name("project.json").is_ok();
            format!("files={} project.json={has_json}", zip.len())
        }
        Err(err) => format!("BAD ZIP: {err}"),
    }
}
