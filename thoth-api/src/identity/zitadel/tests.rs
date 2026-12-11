use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;

/// A token source that counts its fetches.
struct Counting {
    fetches: Arc<AtomicUsize>,
}

impl TokenSource for Counting {
    fn fetch(&self) -> DirectoryFuture<'_, String> {
        let n = self.fetches.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(format!("token-{n}")) })
    }
}

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    authorization: Option<String>,
    protocol: Option<String>,
    body: String,
}

/// A loopback HTTP server that answers each connection from a queue and
/// records what it saw. No external network is used.
struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

fn serve(responses: Vec<(u16, String)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_thread = Arc::clone(&seen);
    std::thread::spawn(move || {
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head_end, content_length) = loop {
                let n = stream.read(&mut chunk).unwrap();
                buffer.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buffer[..pos]).to_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map(|v| v.trim().parse::<usize>().unwrap())
                        .unwrap_or(0);
                    break (pos + 4, length);
                }
            };
            while buffer.len() < head_end + content_length {
                let n = stream.read(&mut chunk).unwrap();
                buffer.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
            let header = |name: &str| {
                head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                })
            };
            seen_thread.lock().unwrap().push(Seen {
                path: head
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string(),
                authorization: header("authorization"),
                protocol: header("connect-protocol-version"),
                body: String::from_utf8_lossy(&buffer[head_end..]).to_string(),
            });
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    Server { url, seen }
}

fn directory(server: &Server, fetches: &Arc<AtomicUsize>) -> ZitadelDirectory {
    ZitadelDirectory::for_test(
        &server.url,
        "111",
        Box::new(Counting {
            fetches: Arc::clone(fetches),
        }),
    )
}

fn auth_row(user: &str, org: &str, project: &str, roles: &[&str]) -> Value {
    json!({
        "id": "9",
        "project": { "id": project, "name": "Thoth" },
        "organization": { "id": org, "name": "Org" },
        "user": { "id": user, "preferredLoginName": "x@y", "displayName": "X" },
        "roles": roles.iter().map(|r| json!({ "key": r })).collect::<Vec<_>>(),
        "extraFieldFromTheFuture": true
    })
}

fn page(rows: Vec<Value>, total: Value) -> String {
    json!({ "authorizations": rows, "pagination": { "totalResult": total } }).to_string()
}

fn org_filter() -> AuthorizationFilter {
    AuthorizationFilter::Organisation("org-a".to_string())
}

#[tokio::test]
async fn reads_a_page_sends_the_expected_request_and_ignores_unknown_fields() {
    let server = serve(vec![(
        200,
        page(
            vec![auth_row(
                "1",
                "org-a",
                "111",
                &["PUBLISHER_USER", "CDN_WRITE"],
            )],
            json!("1"),
        ),
    )]);
    let fetches = Arc::new(AtomicUsize::new(0));
    let rows = directory(&server, &fetches)
        .list_authorizations(&org_filter())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].roles, vec!["PUBLISHER_USER", "CDN_WRITE"]);

    let seen = server.seen.lock().unwrap();
    assert_eq!(seen[0].path, AUTHORIZATIONS_PATH);
    assert_eq!(seen[0].authorization.as_deref(), Some("Bearer token-0"));
    assert_eq!(seen[0].protocol.as_deref(), Some("1"));
    let body: Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(body["filters"][0]["projectId"]["id"], "111");
    assert_eq!(body["filters"][1]["organizationId"]["id"], "org-a");
}

#[tokio::test]
async fn rows_of_other_projects_and_organisations_are_dropped() {
    let server = serve(vec![(
        200,
        page(
            vec![
                auth_row("1", "org-a", "111", &["PUBLISHER_USER"]),
                auth_row("2", "org-a", "OTHER-PROJECT", &["SUPERUSER"]),
                auth_row("3", "org-b", "111", &["PUBLISHER_USER"]),
            ],
            json!(3),
        ),
    )]);
    let rows = directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].user_id, "1");
}

#[tokio::test]
async fn pages_are_followed_until_the_total_is_read() {
    let first: Vec<Value> = (0..PAGE_LIMIT)
        .map(|i| auth_row(&format!("{i}"), "org-a", "111", &["PUBLISHER_USER"]))
        .collect();
    let second = vec![auth_row("500", "org-a", "111", &["PUBLISHER_USER"])];
    let total = json!((PAGE_LIMIT + 1).to_string());
    let server = serve(vec![
        (200, page(first, total.clone())),
        (200, page(second, total)),
    ]);
    let rows = directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .unwrap();
    assert_eq!(rows.len(), PAGE_LIMIT + 1);
    let seen = server.seen.lock().unwrap();
    let second_body: Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(second_body["pagination"]["offset"], PAGE_LIMIT);
}

#[tokio::test]
async fn a_listing_that_does_not_add_up_is_an_error_not_a_shorter_list() {
    // The server says three rows exist but ends the listing after one.
    let server = serve(vec![
        (
            200,
            page(
                vec![auth_row("1", "org-a", "111", &["PUBLISHER_USER"])],
                json!("3"),
            ),
        ),
        (200, page(vec![], json!("3"))),
    ]);
    let result = directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_row_that_cannot_be_read_with_certainty_fails_the_listing() {
    for broken in [
        json!({ "project": {"id":"111"}, "user": {"id":"1"}, "roles": [] }),
        json!({ "project": {"id":"111"}, "organization": {"id":"org-a"}, "roles": [] }),
        json!({ "project": {"id":"111"}, "organization": {"id":"org-a"}, "user": {"id":"1"} }),
        json!({ "project": {"id":"111"}, "organization": {"id":"org-a"}, "user": {"id":"1"}, "roles": [{}] }),
        // No project: cannot be tied to the managed project, so never trusted.
        json!({ "organization": {"id":"org-a"}, "user": {"id":"1"}, "roles": [] }),
    ] {
        let server = serve(vec![(200, page(vec![broken], json!(1)))]);
        let result = directory(&server, &Arc::new(AtomicUsize::new(0)))
            .list_authorizations(&org_filter())
            .await;
        assert!(result.is_err());
    }
}

#[tokio::test]
async fn http_failure_and_garbage_are_errors_that_carry_no_body_or_token() {
    for (status, body) in [
        (500, "SECRET-BODY-TEXT".to_string()),
        (403, "SECRET-BODY-TEXT".to_string()),
        (200, "SECRET-BODY-TEXT not json".to_string()),
    ] {
        let server = serve(vec![(status, body)]);
        let error = directory(&server, &Arc::new(AtomicUsize::new(0)))
            .list_authorizations(&org_filter())
            .await
            .unwrap_err()
            .to_string();
        assert!(!error.contains("SECRET-BODY-TEXT"), "{error}");
        assert!(!error.contains("token-0"), "{error}");
    }
}

#[tokio::test]
async fn the_token_is_cached_and_refreshed_once_after_a_401() {
    let ok = page(vec![], json!(0));
    let server = serve(vec![
        (200, ok.clone()),
        (200, ok.clone()),
        (401, "{}".to_string()),
        (200, ok),
    ]);
    let fetches = Arc::new(AtomicUsize::new(0));
    let dir = directory(&server, &fetches);
    dir.list_authorizations(&org_filter()).await.unwrap();
    dir.list_authorizations(&org_filter()).await.unwrap();
    assert_eq!(
        fetches.load(Ordering::SeqCst),
        1,
        "second call uses the cache"
    );
    dir.list_authorizations(&org_filter()).await.unwrap();
    assert_eq!(fetches.load(Ordering::SeqCst), 2, "a 401 refreshes once");
    let seen = server.seen.lock().unwrap();
    assert_eq!(seen[2].authorization.as_deref(), Some("Bearer token-0"));
    assert_eq!(seen[3].authorization.as_deref(), Some("Bearer token-1"));
}

#[tokio::test]
async fn a_second_401_is_an_error() {
    let server = serve(vec![(401, "{}".into()), (401, "{}".into())]);
    assert!(directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .is_err());
}

#[tokio::test]
async fn users_are_read_by_id_and_kinds_are_told_apart() {
    let body = json!({
        "details": { "totalResult": "4" },
        "result": [
            { "userId": "1", "state": "USER_STATE_ACTIVE", "preferredLoginName": "a@x",
              "human": { "profile": { "displayName": "Amy" },
                         "email": { "email": "a@x", "isVerified": true } } },
            { "userId": "2", "username": "bot", "machine": { "name": "A bot" } },
            { "userId": "3" },
            { "userId": "999", "human": {} }
        ]
    })
    .to_string();
    let server = serve(vec![(200, body)]);
    let ids: Vec<String> = ["1", "2", "3", "4"].iter().map(|s| s.to_string()).collect();
    let users = directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_users(&ids)
        .await
        .unwrap();
    // 999 was not asked for and is dropped.
    assert_eq!(users.len(), 3);
    assert!(matches!(
        &users[0].kind,
        RawUserKind::Human {
            email_verified: true,
            ..
        }
    ));
    assert!(matches!(&users[1].kind, RawUserKind::Machine { .. }));
    assert_eq!(users[1].login_name.as_deref(), Some("bot"));
    assert_eq!(users[2].kind, RawUserKind::Unknown);
    let seen = server.seen.lock().unwrap();
    assert_eq!(seen[0].path, USERS_PATH);
    let sent: Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(
        sent["queries"][0]["inUserIdsQuery"]["userIds"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[tokio::test]
async fn a_user_listing_shorter_than_its_total_is_an_error() {
    let body = json!({ "details": {"totalResult": 5}, "result": [{"userId":"1","machine":{}}] })
        .to_string();
    let server = serve(vec![(200, body)]);
    let ids = vec!["1".to_string()];
    assert!(directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_users(&ids)
        .await
        .is_err());
}

#[test]
fn the_constructor_refuses_a_bad_url_project_or_key_without_echoing_them() {
    let key =
        STANDARD.encode(r#"{"type":"serviceaccount","keyId":"1","key":"PEM-SECRET","userId":"2"}"#);
    assert!(ZitadelDirectory::from_base64_key("https://z.example", "123", &key).is_ok());
    for (url, project, key) in [
        ("http://z.example", "123", key.as_str()),
        ("https://z.example", "12a", key.as_str()),
        ("https://z.example", "", key.as_str()),
        ("https://z.example", "123", "!!!not-base64 PEM-SECRET"),
        ("https://z.example", "123", "e30="), // {} is not a key
    ] {
        let error =
            ZitadelDirectory::from_base64_key(url, project, key).expect_err("must be refused");
        assert!(!error.to_string().contains("PEM-SECRET"));
    }
    let directory = ZitadelDirectory::from_base64_key("https://z.example", "123", &key).unwrap();
    assert!(!format!("{directory:?}").contains("PEM-SECRET"));
}

#[tokio::test]
async fn a_listing_without_a_total_is_an_error_for_both_reads() {
    let row = auth_row("1", "org-a", "111", &["PUBLISHER_USER"]);
    let server = serve(vec![(200, json!({ "authorizations": [row] }).to_string())]);
    assert!(directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .is_err());

    let server = serve(vec![(
        200,
        json!({ "result": [{ "userId": "1", "machine": {} }] }).to_string(),
    )]);
    assert!(directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_users(&["1".to_string()])
        .await
        .is_err());
}

#[tokio::test]
async fn an_empty_listing_without_a_total_is_empty_for_both_reads() {
    // Shapes seen live on auth.thoth.pub: the total is left out when no row matches.
    let server = serve(vec![(
        200,
        json!({ "authorizations": [], "pagination": { "appliedLimit": "100" } }).to_string(),
    )]);
    let rows = directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .unwrap();
    assert!(rows.is_empty());

    let server = serve(vec![(
        200,
        json!({ "result": [], "details": { "timestamp": "2026-12-11T00:00:00Z" } }).to_string(),
    )]);
    let users = directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_users(&["1".to_string()])
        .await
        .unwrap();
    assert!(users.is_empty());

    // Rows with no total, or no pagination object at all, stay an error.
    let row = auth_row("1", "org-a", "111", &["PUBLISHER_USER"]);
    let server = serve(vec![(
        200,
        json!({ "authorizations": [row], "pagination": {} }).to_string(),
    )]);
    assert!(directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .is_err());
    let server = serve(vec![(200, json!({ "authorizations": [] }).to_string())]);
    assert!(directory(&server, &Arc::new(AtomicUsize::new(0)))
        .list_authorizations(&org_filter())
        .await
        .is_err());
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_the_token_goes_nowhere_else() {
    let other = serve(vec![(200, page(vec![], json!(0)))]);
    let target = format!("{}{}", other.url, AUTHORIZATIONS_PATH);
    // Hand-built reply with a Location header.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 8192];
        let _ = stream.read(&mut buf);
        let reply = format!(
            "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(reply.as_bytes()).unwrap();
    });
    let dir = ZitadelDirectory::for_test(
        &url,
        "111",
        Box::new(Counting {
            fetches: Arc::new(AtomicUsize::new(0)),
        }),
    );
    assert!(dir.list_authorizations(&org_filter()).await.is_err());
    assert!(
        other.seen.lock().unwrap().is_empty(),
        "no request reached the redirect target"
    );
}
