//! Real TCP tests against the built binary. No external network or fixed ports.
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::Duration,
};

use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};

const TOKEN: &str = "test-only-loopback";

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pink-board-server"));
    command
        .env("PINK_BOARD_TOKEN", TOKEN)
        .env("PINK_BOARD_BIND", "127.0.0.1:0")
        // A legacy path that cannot be opened: memory-only servers ignore it.
        .env("PINK_BOARD_DATA", "/dev/null/pink-board-state.json")
        .stderr(Stdio::piped());
    command
}

struct Server {
    process: Child,
    origin: String,
    client: Client,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    fn start() -> Self {
        let mut server = Self {
            process: command().spawn().unwrap(),
            origin: String::new(),
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
        };
        let mut line = String::new();
        BufReader::new(server.process.stderr.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        let addr = line
            .trim()
            .strip_prefix("Pink Board listening on ")
            .expect(&line);
        server.origin = format!("http://{addr}");
        server
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1/{path}", self.origin)
    }

    async fn get(&self, path: &str) -> Response {
        self.client
            .get(self.url(path))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
    }

    async fn post(&self, value: &Value) -> Response {
        self.client
            .post(self.url("tasks"))
            .bearer_auth(TOKEN)
            .json(value)
            .send()
            .await
            .unwrap()
    }
}

fn task(id: &str, progress: u8) -> Value {
    json!({"id":id,"content":"Compile server\nVerify API","difficulty":"medium","progress":progress,"completed":progress==100})
}

async fn snapshot(stream: &mut Response) -> Value {
    let mut buf = vec![];
    while !buf.ends_with(b"\n\n") {
        buf.extend_from_slice(&stream.chunk().await.unwrap().unwrap());
        assert!(buf.len() <= 1024 * 1024);
    }
    let event = std::str::from_utf8(&buf).unwrap();
    assert!(event.contains("event: snapshot\n"), "{event}");
    serde_json::from_str(
        event
            .lines()
            .find_map(|l| l.strip_prefix("data: "))
            .unwrap(),
    )
    .unwrap()
}

fn board(server_tasks: &[Value]) -> Value {
    json!({"tasks":server_tasks})
}

async fn accepted(server: &Server, update: &Value) {
    let response = server.post(update).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.json::<Value>().await.unwrap(), *update);
}

async fn current(server: &Server) -> Value {
    server.get("tasks").await.json().await.unwrap()
}

#[tokio::test]
async fn two_clients_get_ordered_replacements_clear_and_restart_empty() {
    let server = Server::start();
    let mut a = server.get("events").await;
    let mut b = server.get("events").await;
    let empty = board(&[]);
    for stream in [&mut a, &mut b] {
        assert_eq!(snapshot(stream).await, empty);
    }

    let first = board(&[task("old-b", 100), task("old-a", 3)]);
    let release = board(&[task("new-z", 100), task("old-a", 65)]);
    let reorder = board(&[task("old-a", 65), task("new-z", 100)]);
    for update in [&first, &release, &reorder, &empty, &first] {
        accepted(&server, update).await;
        assert_eq!(current(&server).await, *update);
        for stream in [&mut a, &mut b] {
            assert_eq!(snapshot(stream).await, *update);
        }
    }
    accepted(&server, &first).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(80), a.chunk())
            .await
            .is_err()
    );
    drop(server);

    let server = Server::start();
    assert_eq!(current(&server).await, empty);
    let mut reconnected = server.get("events").await;
    assert_eq!(snapshot(&mut reconnected).await, empty);
    accepted(&server, &reorder).await;
    assert_eq!(snapshot(&mut reconnected).await, reorder);
}

#[tokio::test]
async fn optional_model_metadata_round_trips_to_both_clients() {
    let server = Server::start();
    let mut a = server.get("events").await;
    let mut b = server.get("events").await;
    for stream in [&mut a, &mut b] {
        assert_eq!(snapshot(stream).await, board(&[]));
    }

    let legacy = task("legacy", 10);
    let legacy_board = board(std::slice::from_ref(&legacy));
    accepted(&server, &legacy_board).await;
    for stream in [&mut a, &mut b] {
        assert_eq!(snapshot(stream).await, legacy_board);
    }

    let mut both = task("both", 65);
    both["model"] = json!("Astra 6.3");
    both["thinking_level"] = json!("High");
    let mut model_only = task("model-only", 50);
    model_only["model"] = json!("模".repeat(64));
    let mut level_only = task("level-only", 20);
    level_only["thinking_level"] = json!("思".repeat(24));
    let mut legacy_null = legacy.clone();
    legacy_null["model"] = Value::Null;
    legacy_null["thinking_level"] = Value::Null;

    let incoming = board(&[
        both.clone(),
        model_only.clone(),
        level_only.clone(),
        legacy_null,
    ]);
    let expected = board(&[both, model_only, level_only, legacy]);
    let response = server.post(&incoming).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.json::<Value>().await.unwrap(), expected);
    assert_eq!(current(&server).await, expected);
    for stream in [&mut a, &mut b] {
        assert_eq!(snapshot(stream).await, expected);
    }
}

#[tokio::test]
async fn invalid_model_metadata_rejects_entire_snapshot() {
    let server = Server::start();
    let original = board(&[task("original", 45)]);
    accepted(&server, &original).await;
    let mut stream = server.get("events").await;
    assert_eq!(snapshot(&mut stream).await, original);

    for (key, limit) in [("model", 64), ("thinking_level", 24)] {
        for bad in [
            json!(27),
            json!(true),
            json!([]),
            json!(""),
            json!("   "),
            json!(" Astra"),
            json!("Astra\u{3000}"),
            json!("Astra\nHigh"),
            json!("Astra\u{007f}High"),
            json!("模".repeat(limit + 1)),
        ] {
            let mut invalid = task("invalid", 1);
            invalid[key] = bad;
            let candidate = board(&[task("valid", 10), invalid]);
            assert_eq!(
                server.post(&candidate).await.status(),
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }
    assert_eq!(current(&server).await, original);
    assert!(
        tokio::time::timeout(Duration::from_millis(80), stream.chunk())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn invalid_unauthorized_and_legacy_requests_keep_latest_snapshot() {
    let server = Server::start();
    let client = &server.client;
    let first = board(&[task("existing", 20)]);
    accepted(&server, &first).await;
    let mut stream = server.get("events").await;
    assert_eq!(snapshot(&mut stream).await, first);

    for request in [
        client.get(server.url("tasks")),
        client.get(server.url("events")).bearer_auth("wrong"),
        client.post(server.url("tasks")).json(&board(&[])),
    ] {
        assert_eq!(
            request.send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let removed_delete = client
        .delete(server.url("tasks/existing"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(removed_delete.status(), StatusCode::NOT_FOUND);

    for bad in [
        task("legacy-single-task", 15),
        json!({}),
        json!({"tasks":null}),
        json!([[]]),
        json!({"tasks":[["tuple", "invalid", "easy", 0, false]]}),
        json!({"tasks":[],"unknown":true}),
        board(&[task("duplicate", 3), task("duplicate", 19)]),
        board(&[task("valid", 10), task("x", 101)]),
        board(&[task("", 1)]),
        board(&[task("x/y", 32)]),
        board(&[task(".", 1)]),
        board(&[task("..", 1)]),
    ] {
        assert_eq!(
            server.post(&bad).await.status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    for (key, value) in [
        ("completed", json!(true)),
        ("content", json!("  ")),
        ("difficulty", json!("low")),
        ("token", json!("wrong")),
    ] {
        let mut bad = task("x", 1);
        bad[key] = value;
        assert_eq!(
            server.post(&board(&[bad])).await.status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let malformed = client
        .post(server.url("tasks"))
        .bearer_auth(TOKEN)
        .header("Content-Type", "application/json")
        .body("{")
        .send()
        .await
        .unwrap();
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
    let duplicate_field = client
        .post(server.url("tasks"))
        .bearer_auth(TOKEN)
        .header("Content-Type", "application/json")
        .body(r#"{"tasks":[],"tasks":[]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate_field.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let mut large = task("x", 1);
    large["content"] = json!("x".repeat(1024 * 1024 + 1));
    assert_eq!(
        server.post(&board(&[large])).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let too_many = (0..257)
        .map(|i| task(&format!("task-{i}"), 1))
        .collect::<Vec<_>>();
    assert_eq!(
        server.post(&board(&too_many)).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(current(&server).await, first);
    assert!(
        tokio::time::timeout(Duration::from_millis(80), stream.chunk())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn independent_processes_do_not_share_a_board_or_legacy_file_lock() {
    let first = Server::start();
    let update = board(&[task("first", 20)]);
    accepted(&first, &update).await;
    let second = Server::start();
    assert_eq!(current(&second).await, board(&[]));
    assert_eq!(current(&first).await, update);
}

#[tokio::test]
async fn concurrent_writes_are_complete_never_merged() {
    let server = Server::start();
    let mut writes = tokio::task::JoinSet::new();
    let sent = (0..16)
        .map(|i| {
            board(&[
                task(&format!("batch-{i}-2"), 100),
                task(&format!("batch-{i}-1"), 30),
            ])
        })
        .collect::<Vec<_>>();
    for update in &sent {
        let request = server
            .client
            .post(server.url("tasks"))
            .bearer_auth(TOKEN)
            .json(update);
        let expected = update.clone();
        writes.spawn(async move {
            let received = request
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            assert_eq!(received, expected);
        });
    }
    while let Some(result) = writes.join_next().await {
        result.unwrap();
    }
    let latest = current(&server).await;
    assert!(sent.contains(&latest));
    assert_eq!(snapshot(&mut server.get("events").await).await, latest);
}

#[test]
fn startup_rejects_missing_token() {
    assert!(
        !command()
            .env_remove("PINK_BOARD_TOKEN")
            .output()
            .unwrap()
            .status
            .success()
    );
}
