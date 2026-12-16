use std::io::Write;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde_json::json;
use wiremock::matchers::{
    body_bytes, body_json, header, method, path, query_param, query_param_is_missing,
};
use wiremock::{Mock, MockServer, ResponseTemplate};

use scapi::session::decode_session_id;
use scapi::{
    CreateLimits, MetadataPatch, ProjectFormat, ProjectKind, ScapiError, ScratchClient,
    ScratchEndpoints,
};

fn endpoints_for(server: &MockServer) -> ScratchEndpoints {
    let uri = server.uri();
    ScratchEndpoints {
        site: uri.clone(),
        api: uri.clone(),
        projects: uri.clone(),
        uploads: uri.clone(),
        assets: uri,
    }
}

fn make_session_id(payload: serde_json::Value) -> String {
    let raw = serde_json::to_vec(&payload).unwrap();
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).unwrap();
    let compressed = encoder.finish().unwrap();
    let encoded = URL_SAFE_NO_PAD.encode(compressed);
    format!("{encoded}:dummy:session")
}

fn test_session_id() -> String {
    make_session_id(json!({
        "token": "tok123",
        "username": "alice",
        "_auth_user_id": "42"
    }))
}

#[test]
fn decode_session_id_decompresses_and_parses_payload() {
    let raw = serde_json::to_vec(&json!({
        "token": "xtoken-value",
        "username": "alice",
        "login-ip": "127.0.0.1",
        "_auth_user_id": "12345"
    }))
    .unwrap();
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).unwrap();
    let compressed = encoder.finish().unwrap();
    // Include extra padding to verify padding tolerance.
    let encoded = format!("{}==", URL_SAFE_NO_PAD.encode(compressed));
    let session_id = format!("{encoded}:something:else");

    let decoded = decode_session_id(&session_id).expect("session id should decode");
    assert_eq!(decoded.token.as_deref(), Some("xtoken-value"));
    assert_eq!(decoded.username.as_deref(), Some("alice"));
    assert_eq!(decoded.user_id, Some(12345));

    let invalid = decode_session_id("not-valid:abc");
    assert!(invalid.is_err());
}

#[tokio::test]
async fn login_success_extracts_quoted_cookie_and_loads_session_info() {
    let server = MockServer::start().await;
    let session_id = test_session_id();

    Mock::given(method("POST"))
        .and(path("/login/"))
        .and(header("x-csrftoken", "a"))
        .and(header("x-requested-with", "XMLHttpRequest"))
        .and(header("referer", "https://scratch.mit.edu/"))
        .and(header("cookie", "scratchcsrftoken=a; scratchlanguage=en"))
        .and(body_json(json!({
            "username": "alice",
            "password": "secret"
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "set-cookie",
                    format!("scratchsessionsid=\"{session_id}\"; Path=/; HttpOnly"),
                )
                .set_body_json(json!({
                    "username": "alice",
                    "token": "tok123",
                    "success": 1,
                    "msg": "",
                    "id": 42
                })),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/session/"))
        .and(header("x-token", "tok123"))
        .and(header(
            "cookie",
            format!("scratchsessionsid={session_id}; scratchcsrftoken=a; scratchlanguage=en"),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user": {
                "id": 42,
                "username": "alice",
                "token": "tok123",
                "email": "alice@example.com",
                "banned": false
            },
            "permissions": { "scratchteam": true }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let session = ScratchClient::login_with_endpoints("alice", "secret", endpoints_for(&server))
        .await
        .expect("login should succeed");
    let requests = server.received_requests().await.unwrap();
    let login_request = requests
        .iter()
        .find(|r| r.method == "POST" && r.url.path() == "/login/")
        .expect("login POST captured");
    let expected_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/75.0.3770.142 Safari/537.36";
    assert_eq!(
        login_request
            .headers
            .get("user-agent")
            .and_then(|v| v.to_str().ok()),
        Some(expected_ua)
    );
    assert_eq!(session.session_id, session_id);
    assert_eq!(session.info.user_id, 42);
    assert_eq!(session.info.username, "alice");
    assert_eq!(session.info.token.as_deref(), Some("tok123"));
    assert_eq!(session.info.email.as_deref(), Some("alice@example.com"));
    assert!(session.info.scratchteam);
    assert!(!session.info.banned);
    assert_eq!(session.client.session_id(), Some(session_id.as_str()));
}

#[tokio::test]
async fn login_failure_json_returns_login_failed_with_message() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/login/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "username": "alice",
            "success": 0,
            "msg": "Incorrect username or password",
            "id": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = ScratchClient::login_with_endpoints("alice", "wrong", endpoints_for(&server))
        .await
        .unwrap_err();
    match err {
        ScapiError::LoginFailed(msg) => {
            assert!(msg.contains("Incorrect username or password"), "{msg}");
        }
        other => panic!("expected LoginFailed, got {other:?}"),
    }
}

#[tokio::test]
async fn login_http_403_returns_login_failed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/login/"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": 0,
            "msg": "blocked"
        })))
        .mount(&server)
        .await;
    let err = ScratchClient::login_with_endpoints("alice", "wrong", endpoints_for(&server))
        .await
        .unwrap_err();
    assert!(matches!(err, ScapiError::LoginFailed(_)));
}

#[tokio::test]
async fn session_info_401_is_an_auth_error_but_a_stray_html_page_is_not() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/session/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string("<html>please log in</html>"),
        )
        .mount(&server)
        .await;

    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    // An error page from the CDN says nothing about the session.
    let err = client.session_info().await.unwrap_err();
    assert!(matches!(err, ScapiError::InvalidResponse(_)));
    assert!(!err.is_auth_error());

    let server2 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/session/"))
        .respond_with(ResponseTemplate::new(401).set_body_string("unauthorized"))
        .mount(&server2)
        .await;
    let client2 = ScratchClient::from_session(&test_session_id(), endpoints_for(&server2)).unwrap();
    let err2 = client2.session_info().await.unwrap_err();
    assert!(matches!(err2, ScapiError::Unauthorized(_)));
    assert!(err2.is_auth_error());
}

#[tokio::test]
async fn session_info_missing_user_is_invalid_session() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/session/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "user": null })))
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let err = client.session_info().await.unwrap_err();
    assert!(matches!(err, ScapiError::InvalidSession(_)));
}

#[tokio::test]
async fn session_info_redirect_to_login_is_unauthorized() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/session/"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "/accounts/login/?next=/session/"),
        )
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let err = client.session_info().await.unwrap_err();
    assert!(matches!(err, ScapiError::Unauthorized(_)));
}

#[tokio::test]
async fn list_projects_parses_shared_payload_and_stops_at_empty_page() {
    let server = MockServer::start().await;
    let endpoints = endpoints_for(&server);

    Mock::given(method("GET"))
        .and(path("/site-api/projects/shared/"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "pk": 101,
                "fields": {
                    "title": "First",
                    "isPublished": true,
                    "visibility": "visible",
                    "datetime_created": "2024-01-01T00:00:00.000Z",
                    "datetime_modified": null,
                    "datetime_shared": "2024-01-02T00:00:00.000Z",
                    "thumbnail_url": "//uploads.scratch.mit.edu/get_image/project/101_480x360.png",
                    "view_count": "12",
                    "favorite_count": 3,
                    "love_count": "4",
                    "remixers_count": 5,
                    "creator": { "username": "alice" }
                }
            },
            {
                "pk": 102,
                "fields": {
                    "title": "Second",
                    "isPublished": false,
                    "visibility": "visible",
                    "thumbnail_url": null,
                    "view_count": null,
                    "favorite_count": "7",
                    "love_count": 8,
                    "remixers_count": "9",
                    "creator": { "username": "bob" }
                }
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/site-api/projects/shared/"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;

    let client = ScratchClient::with_endpoints(endpoints.clone()).unwrap();
    let projects = client.list_projects(ProjectKind::Shared).await.unwrap();
    assert_eq!(projects.len(), 2);

    let first = &projects[0];
    assert_eq!(first.id, 101);
    assert_eq!(first.title, "First");
    assert_eq!(first.description, "");
    assert_eq!(first.instructions, "");
    assert!(first.public);
    assert!(!first.trashed);
    assert!(first.is_shared());
    assert_eq!(
        first.thumbnail_url,
        "https://uploads.scratch.mit.edu/get_image/project/101_480x360.png"
    );
    assert_eq!(
        first.created_at.as_deref(),
        Some("2024-01-01T00:00:00.000Z")
    );
    assert_eq!(first.modified_at, None);
    assert_eq!(first.shared_at.as_deref(), Some("2024-01-02T00:00:00.000Z"));
    assert_eq!(first.view_count, 12);
    assert_eq!(first.favorite_count, 3);
    assert_eq!(first.love_count, 4);
    assert_eq!(first.remix_count, 5);
    assert_eq!(first.author, "alice");
    assert_eq!(
        first.page_url(&endpoints.site),
        format!("{}/projects/101", endpoints.site)
    );

    let second = &projects[1];
    assert_eq!(second.id, 102);
    assert!(!second.public);
    assert!(!second.is_shared());
    assert_eq!(
        second.thumbnail_url,
        format!("{}/get_image/project/102_480x360.png", endpoints.uploads)
    );
    assert_eq!(
        second.thumbnail_url_for(&endpoints.uploads),
        second.thumbnail_url
    );
    assert_eq!(second.view_count, 0);
    assert_eq!(second.favorite_count, 7);
    assert_eq!(second.love_count, 8);
    assert_eq!(second.remix_count, 9);
    assert_eq!(second.author, "bob");
}

#[tokio::test]
async fn list_projects_trashed_uses_trashed_endpoint_and_marks_trashed() {
    let server = MockServer::start().await;
    let endpoints = endpoints_for(&server);

    Mock::given(method("GET"))
        .and(path("/site-api/projects/trashed/"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "pk": 7,
                "fields": {
                    "title": "Old thing",
                    "isPublished": true,
                    "visibility": "trshbyusr",
                    "thumbnail_url": "https://uploads.scratch.mit.edu/x.png",
                    "creator": { "username": "alice" }
                }
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/site-api/projects/trashed/"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;

    let client = ScratchClient::from_session(&test_session_id(), endpoints).unwrap();
    let projects = client.list_projects(ProjectKind::Trashed).await.unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].id, 7);
    assert!(projects[0].trashed);
    assert!(projects[0].public);
    assert!(!projects[0].is_shared());
}

#[tokio::test]
async fn list_projects_404_returns_empty() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/site-api/projects/notshared/"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let projects = client.list_projects(ProjectKind::NotShared).await.unwrap();
    assert!(projects.is_empty());
}

#[tokio::test]
async fn list_projects_page_non_array_is_invalid_response() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/site-api/projects/all/"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"error": "nope"})))
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let err = client
        .list_projects_page(ProjectKind::All, 1)
        .await
        .unwrap_err();
    assert!(matches!(err, ScapiError::InvalidResponse(_)));
}

const SVG: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
const WAV: &[u8] = b"RIFF....WAVEfmt ";

fn md5ext(data: &[u8], ext: &str) -> String {
    format!("{:x}.{ext}", md5::compute(data))
}

fn demo_project_json() -> serde_json::Value {
    let svg = md5ext(SVG, "svg");
    let wav = md5ext(WAV, "wav");
    json!({
        "targets": [
            {
                "isStage": true,
                "name": "Stage",
                "costumes": [{"name": "backdrop1", "assetId": &svg[..32], "md5ext": svg, "dataFormat": "svg"}],
                "sounds": [{"name": "pop", "assetId": &wav[..32], "md5ext": wav, "dataFormat": "wav"}]
            },
            {
                "isStage": false,
                "name": "Sprite1",
                "costumes": [{"name": "same", "assetId": &svg[..32], "md5ext": svg, "dataFormat": "svg"}],
                "sounds": []
            }
        ],
        "meta": {"semver": "3.0.0"}
    })
}

fn demo_sb3() -> Vec<u8> {
    let mut assets = std::collections::BTreeMap::new();
    assets.insert(md5ext(SVG, "svg"), SVG.to_vec());
    assets.insert(md5ext(WAV, "wav"), WAV.to_vec());
    scapi::sb3::pack_sb3(&serde_json::to_vec(&demo_project_json()).unwrap(), &assets).unwrap()
}

async fn mount_asset_gets(server: &MockServer) {
    for (data, ext) in [(SVG, "svg"), (WAV, "wav")] {
        Mock::given(method("GET"))
            .and(path(format!(
                "/internalapi/asset/{}/get/",
                md5ext(data, ext)
            )))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(data.to_vec()))
            .expect(1)
            .mount(server)
            .await;
    }
}

async fn mount_asset_posts(server: &MockServer) {
    for (data, ext) in [(SVG, "svg"), (WAV, "wav")] {
        Mock::given(method("POST"))
            .and(path(format!("/{}", md5ext(data, ext))))
            .and(header("x-token", "tok123"))
            .and(body_bytes(data.to_vec()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "ok"})))
            .expect(1)
            .mount(server)
            .await;
    }
}

fn assert_is_demo_sb3(bytes: &[u8]) {
    let unpacked = scapi::sb3::unpack_sb3(bytes).expect("valid sb3");
    assert_eq!(unpacked.project, demo_project_json());
    assert_eq!(unpacked.assets.len(), 2);
    assert_eq!(unpacked.assets[&md5ext(SVG, "svg")], SVG);
    assert_eq!(unpacked.assets[&md5ext(WAV, "wav")], WAV);
}

#[tokio::test]
async fn download_project_falls_back_to_project_token() {
    let server = MockServer::start().await;
    let endpoints = endpoints_for(&server);

    Mock::given(method("GET"))
        .and(path("/555"))
        .and(query_param_is_missing("token"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/projects/555"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 555,
            "project_token": "tok-555"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/555"))
        .and(query_param("token", "tok-555"))
        .respond_with(ResponseTemplate::new(200).set_body_json(demo_project_json()))
        .expect(1)
        .mount(&server)
        .await;
    mount_asset_gets(&server).await;

    let client = ScratchClient::from_session(&test_session_id(), endpoints).unwrap();
    let project = client.download_project(555).await.unwrap();
    assert_is_demo_sb3(&project.bytes);
}

#[tokio::test]
async fn download_project_assembles_sb3_from_project_json_and_assets() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/88"))
        .respond_with(ResponseTemplate::new(200).set_body_json(demo_project_json()))
        .expect(1)
        .mount(&server)
        .await;
    mount_asset_gets(&server).await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    assert_is_demo_sb3(&client.download_project(88).await.unwrap().bytes);
}

#[tokio::test]
async fn download_project_passes_through_zip_payload() {
    let server = MockServer::start().await;
    let sb3 = demo_sb3();
    Mock::given(method("GET"))
        .and(path("/89"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(sb3.clone()))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    assert_eq!(client.download_project(89).await.unwrap().bytes, sb3);
}

async fn mount_project(server: &MockServer, id: u64, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path(format!("/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(server)
        .await;
}

fn asset_path(name: &str) -> String {
    format!("/internalapi/asset/{name}/get/")
}

#[tokio::test]
async fn a_missing_asset_is_reported_but_an_outage_is_an_error() {
    let server = MockServer::start().await;
    let json = serde_json::to_vec(&demo_project_json()).unwrap();
    mount_project(&server, 91, json).await;
    let (svg, wav) = (md5ext(SVG, "svg"), md5ext(WAV, "wav"));
    // The WAV has no mock: the asset server answers 404.
    Mock::given(method("GET"))
        .and(path(asset_path(&svg)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(SVG))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_max_retries(0);
    let project = client.download_project(91).await.unwrap();
    assert_eq!(project.format, ProjectFormat::Sb3);
    assert_eq!(project.missing, [wav]);

    Mock::given(method("GET"))
        .and(path(asset_path(&svg)))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    assert!(matches!(
        client.download_project(91).await,
        Err(ScapiError::Http { status: 503, .. })
    ));
}

#[tokio::test]
async fn a_zip_holding_only_project_json_gets_its_assets() {
    let server = MockServer::start().await;
    let json = serde_json::to_vec(&demo_project_json()).unwrap();
    let bare = scapi::sb3::pack_sb3(&json, &Default::default()).unwrap();
    mount_project(&server, 92, bare).await;
    mount_asset_gets(&server).await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let project = client.download_project(92).await.unwrap();
    assert_is_demo_sb3(&project.bytes);
    assert!(project.missing.is_empty());
}

#[tokio::test]
async fn scratch_2_projects_download_as_sb2() {
    let server = MockServer::start().await;
    let svg = md5ext(SVG, "svg");
    let json = json!({"objName": "Stage", "costumes": [{"baseLayerID": -1, "baseLayerMD5": svg}]});
    mount_project(&server, 90, serde_json::to_vec(&json).unwrap()).await;
    mount_project(&server, 93, b"<html>busy</html>".to_vec()).await;
    Mock::given(method("GET"))
        .and(path(asset_path(&svg)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(SVG))
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let project = client.download_project(90).await.unwrap();
    assert_eq!(project.format, ProjectFormat::Sb2);
    let zip = zip::ZipArchive::new(std::io::Cursor::new(project.bytes)).unwrap();
    assert_eq!(
        zip.file_names().collect::<Vec<_>>(),
        ["project.json", "0.svg"]
    );
    assert!(matches!(
        client.download_project(93).await,
        Err(ScapiError::InvalidProject(_))
    ));
}

#[tokio::test]
async fn a_damaged_asset_is_fetched_again_and_an_odd_one_is_kept() {
    let server = MockServer::start().await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let (svg, wav) = (md5ext(SVG, "svg"), md5ext(WAV, "wav"));
    Mock::given(method("GET"))
        .and(path(asset_path(&svg)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(&SVG[..9]))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(asset_path(&svg)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(SVG))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(client.fetch_asset(&svg).await.unwrap(), SVG);
    // The server really holds something else under this name, and says so twice.
    Mock::given(method("GET"))
        .and(path(asset_path(&wav)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"other"))
        .expect(2)
        .mount(&server)
        .await;
    assert_eq!(client.fetch_asset(&wav).await.unwrap(), b"other");
}

#[tokio::test]
async fn a_refused_token_is_replaced_and_an_unshared_project_is_not_found() {
    let server = MockServer::start().await;
    for token in ["old", "new"] {
        Mock::given(method("GET"))
            .and(path("/projects/94"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 94, "title": "Hack", "author": {"username": "cat"}, "project_token": token
            })))
            .up_to_n_times(if token == "old" { 1 } else { 9 })
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/94"))
        .and(query_param("token", "new"))
        .respond_with(ResponseTemplate::new(200).set_body_json(demo_project_json()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/94"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    mount_asset_gets(&server).await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    assert_is_demo_sb3(&client.download_project(94).await.unwrap().bytes);
    let info = client.fetch_project(94).await.unwrap();
    assert_eq!((info.title.as_str(), info.author.as_str()), ("Hack", "cat"));

    assert!(matches!(
        client.download_project(95).await,
        Err(ScapiError::NotFound(_))
    ));
}

#[tokio::test]
async fn upload_project_sends_assets_then_project_json() {
    let server = MockServer::start().await;
    mount_asset_posts(&server).await;
    Mock::given(method("PUT"))
        .and(path("/456"))
        .and(header("content-type", "application/json"))
        .and(header("x-token", "tok123"))
        .and(body_json(demo_project_json()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "ok"})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    client.upload_project(456, &demo_sb3()).await.unwrap();

    // project.json must be saved only after every asset is on the server.
    let requests = server.received_requests().await.unwrap();
    let put_index = requests.iter().position(|r| r.method == "PUT").unwrap();
    let post_count = requests[..put_index]
        .iter()
        .filter(|r| r.method == "POST")
        .count();
    assert_eq!(post_count, 2);
}

#[tokio::test]
async fn upload_project_stops_when_an_asset_is_rejected() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_string("bad md5"))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let err = client.upload_project(456, &demo_sb3()).await.unwrap_err();
    assert!(matches!(err, ScapiError::Http { status: 400, .. }));
}

#[tokio::test]
async fn upload_project_rejects_non_sb3_without_network() {
    let server = MockServer::start().await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let err = client
        .upload_project(1, b"PK\x03\x04fake-sb3")
        .await
        .unwrap_err();
    assert!(matches!(err, ScapiError::InvalidProject(_)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn create_project_parses_content_name_and_encodes_title() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .and(query_param("is_remix", "0"))
        .and(query_param("title", "My Project: 1"))
        .and(header("content-type", "application/json"))
        .and(body_json(demo_project_json()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"content-name": "987"})))
        .expect(1)
        .mount(&server)
        .await;

    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let id = client
        .create_project("My Project: 1", &demo_sb3())
        .await
        .unwrap();
    assert_eq!(id, 987);

    let requests = server.received_requests().await.unwrap();
    let request = requests
        .iter()
        .find(|r| r.method == "POST" && r.url.path() == "/")
        .expect("POST request captured");
    let query = request.url.query().unwrap_or("");
    assert!(
        query.contains("is_remix=0") && query.contains("title=My%20Project%3A%201"),
        "unexpected query: {query}"
    );
}

#[tokio::test]
async fn create_project_accepts_numeric_content_name() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"content-name": 321})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let id = client.create_project("Demo", &demo_sb3()).await.unwrap();
    assert_eq!(id, 321);
}

#[tokio::test]
async fn set_shared_and_unshare_hit_proxy_paths() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/proxy/projects/12/share"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/proxy/projects/12/unshare"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    client.set_shared(12, true).await.unwrap();
    client.set_shared(12, false).await.unwrap();
}

#[tokio::test]
async fn set_trashed_restore_and_delete_forever() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/site-api/projects/all/12/"))
        .and(body_json(json!({"visibility": "trshbyusr"})))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/site-api/projects/all/12/"))
        .and(body_json(json!({"visibility": "visible"})))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/site-api/projects/all/12/"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    client.set_trashed(12, true).await.unwrap();
    client.restore_project(12).await.unwrap();
    client.delete_project_forever(12).await.unwrap();
}

#[tokio::test]
async fn update_metadata_sends_only_set_fields() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/projects/5"))
        .and(header("x-token", "tok123"))
        .and(body_json(json!({
            "title": "New title",
            "comments_allowed": false
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let patch = MetadataPatch {
        title: Some("New title".into()),
        comments_allowed: Some(false),
        ..MetadataPatch::default()
    };
    client.update_metadata(5, patch).await.unwrap();
}

#[tokio::test]
async fn empty_trash_returns_deleted_count() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/site-api/projects/trashed/empty/"))
        .and(body_json(json!({
            "csrfmiddlewaretoken": "a",
            "password": "hunter2"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"trashed": 4})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let count = client.empty_trash("hunter2").await.unwrap();
    assert_eq!(count, 4);
}

#[tokio::test]
async fn logout_posts_csrf_json() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/accounts/logout/"))
        .and(body_json(json!({"csrfmiddlewaretoken": "a"})))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    client.logout().await.unwrap();
}

#[tokio::test]
async fn fetch_thumbnail_gets_standard_upload_url() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/get_image/project/99_480x360.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0x89, b'P', b'N', b'G']))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::with_endpoints(endpoints_for(&server)).unwrap();
    let bytes = client.fetch_thumbnail(99).await.unwrap();
    assert_eq!(bytes, vec![0x89, b'P', b'N', b'G']);
}

#[tokio::test]
async fn status_codes_map_to_expected_errors() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/proxy/projects/1/share"))
        .respond_with(ResponseTemplate::new(429).set_body_string("slow down"))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/proxy/projects/2/share"))
        .respond_with(ResponseTemplate::new(500).set_body_string("server exploded"))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/proxy/projects/3/share"))
        .respond_with(ResponseTemplate::new(403).set_body_string("forbidden"))
        .mount(&server)
        .await;

    // No retries here, so each status comes straight back as its error.
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_max_retries(0);
    assert!(matches!(
        client.set_shared(1, true).await.unwrap_err(),
        ScapiError::RateLimited(_)
    ));
    match client.set_shared(2, true).await.unwrap_err() {
        ScapiError::Http { status, message } => {
            assert_eq!(status, 500);
            assert!(message.contains("server exploded"));
        }
        other => panic!("expected Http, got {other:?}"),
    }
    let forbidden = client.set_shared(3, true).await.unwrap_err();
    assert!(matches!(forbidden, ScapiError::Forbidden(_)));
    // Scratch also sends 403 for going too fast, so it isn't proof of a lost session.
    assert!(!forbidden.is_auth_error());
    assert!(ScapiError::Unauthorized("x".into()).is_auth_error());
    assert!(ScapiError::InvalidSession("x".into()).is_auth_error());
    assert!(!ScapiError::NotFound("x".into()).is_auth_error());
}

fn list_item(id: u64) -> serde_json::Value {
    json!({
        "pk": id,
        "fields": {
            "title": format!("P{id}"),
            "isPublished": false,
            "visibility": "visible",
            "creator": { "username": "alice" }
        }
    })
}

#[tokio::test]
async fn list_projects_fetches_pages_in_parallel_and_keeps_their_order() {
    let server = MockServer::start().await;
    // Three full pages of 3, then a short fourth page that ends the list.
    for page in 1..=4u64 {
        let ids: Vec<u64> = if page < 4 {
            (0..3).map(|i| page * 10 + i).collect()
        } else {
            vec![41]
        };
        let items: Vec<_> = ids.into_iter().map(list_item).collect();
        Mock::given(method("GET"))
            .and(path("/site-api/projects/all/"))
            .and(query_param("page", page.to_string()))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(items)
                    // Later pages answer sooner, so order has to come from the page number.
                    .set_delay(std::time::Duration::from_millis(80 / page)),
            )
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = ScratchClient::with_endpoints(endpoints_for(&server)).unwrap();
    let projects = client.list_projects(ProjectKind::All).await.unwrap();
    let ids: Vec<u64> = projects.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![10, 11, 12, 20, 21, 22, 30, 31, 32, 41]);
}

#[tokio::test]
async fn rate_limited_request_is_tried_again() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/get_image/project/7_480x360.png"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/get_image/project/7_480x360.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3]))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::with_endpoints(endpoints_for(&server)).unwrap();
    assert_eq!(client.fetch_thumbnail(7).await.unwrap(), vec![1, 2, 3]);
}

#[tokio::test]
async fn post_is_not_repeated_after_a_server_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/accounts/logout/"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    assert!(client.logout().await.is_err());
}

#[tokio::test]
async fn asset_upload_is_repeated_after_a_server_error() {
    let server = MockServer::start().await;
    let name = md5ext(SVG, "svg");
    Mock::given(method("POST"))
        .and(path(format!("/{name}")))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/{name}")))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    client.upload_asset(&name, SVG).await.unwrap();
}

#[tokio::test]
async fn shared_asset_cache_downloads_each_asset_once() {
    let server = MockServer::start().await;
    for id in [88u64, 89] {
        Mock::given(method("GET"))
            .and(path(format!("/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(demo_project_json()))
            .expect(1)
            .mount(&server)
            .await;
    }
    // Both projects use the same two assets; each is fetched once.
    mount_asset_gets(&server).await;
    let cache = scapi::AssetCache::default();
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_asset_cache(cache);
    assert_is_demo_sb3(&client.download_project(88).await.unwrap().bytes);
    assert_is_demo_sb3(&client.download_project(89).await.unwrap().bytes);
}

#[tokio::test]
async fn create_project_waits_out_a_429_and_tries_again() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"content-name": 55})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    let waits = std::sync::Mutex::new(Vec::new());
    let started = std::time::Instant::now();
    let id = client
        .create_project_with("Demo", &demo_sb3(), &scapi::CancelToken::new(), &|d| {
            waits.lock().unwrap().push(d)
        })
        .await
        .unwrap();
    assert_eq!(id, 55);
    assert!(started.elapsed() >= std::time::Duration::from_millis(900));
    assert_eq!(waits.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn cancelling_a_create_during_its_wait_sends_nothing_more() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "30"))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    let cancel = scapi::CancelToken::new();
    let trigger = cancel.clone();
    let err = client
        .create_project_with("Demo", &demo_sb3(), &cancel, &move |_| trigger.cancel())
        .await
        .unwrap_err();
    assert_eq!(err, ScapiError::Cancelled);
}

#[tokio::test]
async fn cancelled_upload_never_replaces_project_json() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/77"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let cancel = scapi::CancelToken::new();
    cancel.cancel();
    let err = client
        .upload_project_with(77, &demo_sb3(), &cancel)
        .await
        .unwrap_err();
    assert_eq!(err, ScapiError::Cancelled);
}

/// The real waits are minutes long.
/// A server on a port of its own. Creations are paced per server address, and the pooled servers
/// `MockServer::start` hands out would bring along what an earlier test sent there.
async fn creation_server() -> MockServer {
    MockServer::builder().start().await
}

fn quick_limits() -> CreateLimits {
    CreateLimits {
        min_gap: Duration::from_millis(5),
        window: Duration::from_millis(300),
        per_window: 5,
        refused_wait: Duration::from_millis(60),
        limited_wait: Duration::from_millis(60),
        max_waits: 4,
    }
}

async fn mount_session(server: &MockServer, signed_in: bool) {
    let body = if signed_in {
        json!({ "user": { "id": 42, "username": "alice", "token": "tok123" } })
    } else {
        json!({ "flags": {} })
    };
    Mock::given(method("GET"))
        .and(path("/session/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// What Scratch really answers to the seventh creation in a quick run.
fn empty_403() -> ResponseTemplate {
    ResponseTemplate::new(403).set_body_json(json!({ "code": "Forbidden", "message": "" }))
}

#[tokio::test]
async fn create_waits_out_a_403_while_the_session_still_works() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    mount_session(&server, true).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(empty_403())
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"content-name": "56"})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    assert_eq!(
        client.create_project("Demo", &demo_sb3()).await.unwrap(),
        56
    );
}

#[tokio::test]
async fn create_reports_a_lost_session_at_once() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    mount_session(&server, false).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(empty_403())
        .expect(1)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    let err = client
        .create_project("Demo", &demo_sb3())
        .await
        .unwrap_err();
    assert!(err.is_auth_error(), "{err:?}");
}

#[tokio::test]
async fn endless_429s_end_as_rate_limited_never_as_a_lost_session() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    Mock::given(method("POST"))
        .and(path("/"))
        // The CDN's own header, which must not turn into an instant retry.
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .expect(5)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    let started = std::time::Instant::now();
    let err = client
        .create_project("Demo", &demo_sb3())
        .await
        .unwrap_err();
    assert!(matches!(err, ScapiError::RateLimited(_)), "{err:?}");
    assert!(!client.check_auth_error(err).await.is_auth_error());
    // Four waits of 60 ms between the five tries.
    assert!(started.elapsed() >= Duration::from_millis(240));
}

#[tokio::test]
async fn creations_stay_inside_the_window() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"content-name": 57})))
        .expect(6)
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    let started = std::time::Instant::now();
    for _ in 0..6 {
        client.create_project("Demo", &demo_sb3()).await.unwrap();
    }
    // The sixth has to wait for the first to leave the window.
    assert!(started.elapsed() >= Duration::from_millis(300));
    // The shared assets went up once, not six times.
    let posts = server.received_requests().await.unwrap();
    let assets = posts
        .iter()
        .filter(|r| r.method == "POST" && r.url.path() != "/")
        .count();
    assert_eq!(assets, 2);
}

#[tokio::test]
async fn a_lost_create_answer_is_looked_up_instead_of_sent_again() {
    let server = creation_server().await;
    mount_asset_posts(&server).await;
    // 502: the project was made, but the answer never arrived.
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;
    let item = |id: u64| json!({ "pk": id, "fields": { "title": "Demo", "isPublished": false } });
    Mock::given(method("GET"))
        .and(path("/site-api/projects/notshared/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([item(10)])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/site-api/projects/notshared/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([item(11), item(10)])))
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_create_limits(quick_limits());
    assert_eq!(
        client.create_project("Demo", &demo_sb3()).await.unwrap(),
        11
    );
}

#[tokio::test]
async fn list_redirected_to_login_is_an_auth_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/site-api/projects/all/"))
        .respond_with(ResponseTemplate::new(302).insert_header(
            "location",
            format!("{}/accounts/login/?next=/site-api/", server.uri()),
        ))
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
    let err = client.list_projects(ProjectKind::All).await.unwrap_err();
    assert!(matches!(err, ScapiError::Unauthorized(_)), "{err:?}");
}

#[tokio::test]
async fn a_403_only_counts_as_signed_out_when_session_says_so() {
    for (signed_in, expect_auth) in [(true, false), (false, true)] {
        let server = MockServer::start().await;
        mount_session(&server, signed_in).await;
        let client =
            ScratchClient::from_session(&test_session_id(), endpoints_for(&server)).unwrap();
        let err = client
            .check_auth_error(ScapiError::Forbidden(String::new()))
            .await;
        assert_eq!(err.is_auth_error(), expect_auth, "{err:?}");
    }
    // Scratch is rate limiting `/session/` too: nobody knows, so nobody is signed out.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/session/"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let client = ScratchClient::from_session(&test_session_id(), endpoints_for(&server))
        .unwrap()
        .with_max_retries(0);
    let err = client
        .check_auth_error(ScapiError::Forbidden(String::new()))
        .await;
    assert!(!err.is_auth_error(), "{err:?}");
}
