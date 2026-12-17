//! Real TCP tests against the built binary. No external network or fixed ports.
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::Duration,
};

use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};

const TOKEN: &str = "test-only-loopback";
const REPORT_TOKEN: &str = "synthetic-loopback-report-token-32";

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pink-board-server"));
    command
        .env("PINK_BOARD_TOKEN", TOKEN)
        .env_remove("PINK_BOARD_REPORT_TOKEN")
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
        Self::with_command(command())
    }

    fn with_report() -> Self {
        let mut command = command();
        command.env("PINK_BOARD_REPORT_TOKEN", REPORT_TOKEN);
        Self::with_command(command)
    }

    fn with_command(mut command: Command) -> Self {
        let mut server = Self {
            process: command.spawn().unwrap(),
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

    async fn report(&self, value: &Value) -> Response {
        self.client
            .post(self.url("report"))
            .bearer_auth(REPORT_TOKEN)
            .json(value)
            .send()
            .await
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
async fn current_step_is_normalized_and_broadcast_by_both_publishers() {
    let server = Server::with_report();
    let mut stream = server.get("events").await;
    assert_eq!(snapshot(&mut stream).await, board(&[]));

    let mut legacy = task("build", 20);
    let mut dot = task("dot:test", 50);
    let mut posted = legacy.clone();
    posted["current_step"] = json!(format!("  {}\u{3000}", "🚀".repeat(100)));
    legacy["current_step"] = json!("🚀".repeat(100));
    let response = server.post(&board(&[posted])).await;
    assert_eq!(response.status(), StatusCode::OK);
    let expected = board(std::slice::from_ref(&legacy));
    assert_eq!(response.json::<Value>().await.unwrap(), expected);
    assert_eq!(snapshot(&mut stream).await, expected);

    for step in ["Preparing tests", "Checking API responses"] {
        dot["current_step"] = json!(step);
        let response = server.report(&board(std::slice::from_ref(&dot))).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let combined = board(&[legacy.clone(), dot.clone()]);
        assert_eq!(current(&server).await, combined);
        assert_eq!(snapshot(&mut stream).await, combined);
    }

    let cleared = board(&[task("build", 20), task("dot:test", 50)]);
    dot["current_step"] = Value::Null;
    assert_eq!(
        server.report(&board(&[dot])).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        snapshot(&mut stream).await,
        board(&[legacy.clone(), task("dot:test", 50)])
    );
    for blank in ["", "   ", "\u{3000}"] {
        legacy["current_step"] = json!(blank);
        let response = server.post(&board(std::slice::from_ref(&legacy))).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.json::<Value>().await.unwrap(),
            board(&[task("build", 20)])
        );
    }
    assert_eq!(snapshot(&mut stream).await, cleared);
    assert_eq!(current(&server).await, cleared);
}

#[tokio::test]
async fn invalid_step_keeps_both_lists_and_sends_no_event() {
    let server = Server::with_report();
    let legacy = task("original", 20);
    let dot = task("dot:running", 45);
    accepted(&server, &board(std::slice::from_ref(&legacy))).await;
    assert_eq!(
        server
            .report(&board(std::slice::from_ref(&dot)))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    let original = board(&[legacy, dot]);
    let mut stream = server.get("events").await;
    assert_eq!(snapshot(&mut stream).await, original);

    for bad in [
        json!(42),
        json!(false),
        json!([]),
        json!({}),
        json!("\t"),
        json!("text\r"),
        json!("\ntext"),
        json!("left\u{0000}right"),
        json!("left\u{0085}right"),
        json!("left\u{2028}right"),
        json!("\u{2029}"),
        json!("🔥".repeat(101)),
    ] {
        for prefix in ["", "dot:"] {
            let mut invalid = task(&format!("{prefix}bad"), 60);
            invalid["current_step"] = bad.clone();
            let update = board(&[task(&format!("{prefix}valid"), 1), invalid]);
            let response = if prefix.is_empty() {
                server.post(&update).await
            } else {
                server.report(&update).await
            };
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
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

#[tokio::test]
async fn report_is_opt_in_and_independent_of_legacy_tokens_and_ids() {
    let disabled = Server::start();
    let reserved = board(&[task("dot:ordinary-id-before-enable", 1)]);
    accepted(&disabled, &reserved).await;
    assert_eq!(
        disabled.report(&board(&[])).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(current(&disabled).await, reserved);

    let server = Server::with_report();
    let legacy = task("legacy:build", 5);
    let legacy_board = board(std::slice::from_ref(&legacy));
    accepted(&server, &legacy_board).await;
    let mut update = task("dot:build", 42);
    update["model"] = json!("Astra 6.3");
    update["thinking_level"] = json!("High");
    let response = server.report(&board(std::slice::from_ref(&update))).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(response.bytes().await.unwrap().is_empty());

    for request in [
        server
            .client
            .get(server.url("tasks"))
            .bearer_auth(REPORT_TOKEN),
        server
            .client
            .get(server.url("events"))
            .bearer_auth(REPORT_TOKEN),
        server
            .client
            .post(server.url("tasks"))
            .bearer_auth(REPORT_TOKEN)
            .json(&board(&[])),
        server
            .client
            .post(server.url("report"))
            .bearer_auth(TOKEN)
            .json(&board(&[])),
        server.client.post(server.url("report")).json(&board(&[])),
    ] {
        assert_eq!(
            request.send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }

    let combined = board(&[legacy, update.clone()]);
    assert_eq!(current(&server).await, combined);
    let mut desktop = server.get("events").await;
    assert_eq!(snapshot(&mut desktop).await, combined);
    for bad in [
        board(&[task("legacy:build", 10)]),
        board(&[task("dot:", 20)]),
        board(&[update.clone(), update]),
    ] {
        assert_eq!(
            server.report(&bad).await.status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        server.post(&reserved).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(current(&server).await, combined);

    assert_eq!(
        server.report(&board(&[])).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(snapshot(&mut desktop).await, legacy_board);
    assert_eq!(current(&server).await, legacy_board);
}

#[tokio::test]
async fn concurrent_sources_replace_their_own_snapshots_without_lost_updates() {
    let server = Server::with_report();
    for i in 0..16 {
        let dot = [
            task(&format!("dot:{i}-b"), 80),
            task(&format!("dot:{i}-a"), 90),
        ];
        let legacy = [
            task(&format!("legacy:{i}-a"), 10),
            task(&format!("legacy:{i}-b"), 100),
        ];
        let legacy_list = board(&legacy);
        let dot_list = board(&dot);
        let (legacy_response, dot_response) =
            tokio::join!(server.post(&legacy_list), server.report(&dot_list));
        assert_eq!(legacy_response.status(), StatusCode::OK);
        assert_eq!(legacy_response.json::<Value>().await.unwrap(), legacy_list);
        assert_eq!(dot_response.status(), StatusCode::NO_CONTENT);
        let merged = board(&[
            legacy[0].clone(),
            legacy[1].clone(),
            dot[0].clone(),
            dot[1].clone(),
        ]);
        assert_eq!(current(&server).await, merged);
        assert_eq!(snapshot(&mut server.get("events").await).await, merged);
    }
    accepted(&server, &board(&[])).await;
    assert_eq!(
        current(&server).await,
        board(&[task("dot:15-b", 80), task("dot:15-a", 90)])
    );
    drop(server);
    assert_eq!(current(&Server::with_report()).await, board(&[]));
}

#[tokio::test]
async fn report_overflow_never_drops_any_legacy_task_or_commits() {
    let server = Server::with_report();
    let mut legacy = (0..255)
        .map(|i| task(&format!("legacy:{i}"), 1))
        .collect::<Vec<_>>();
    accepted(&server, &board(&legacy)).await;
    assert_eq!(
        server
            .report(&board(&[task("dot:keep", 10)]))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server
            .report(&board(&[
                task("dot:overflow-a", 20),
                task("dot:overflow-b", 20)
            ]))
            .await
            .status(),
        StatusCode::CONFLICT
    );
    let mut combined = legacy.clone();
    combined.push(task("dot:keep", 10));
    assert_eq!(current(&server).await, board(&combined));

    legacy.push(task("legacy:full", 5));
    accepted(&server, &board(&legacy)).await;
    assert_eq!(current(&server).await, board(&legacy));
    legacy.pop();
    accepted(&server, &board(&legacy)).await;
    assert_eq!(current(&server).await, board(&combined));
}

#[test]
fn startup_rejects_empty_or_reused_reporting_token() {
    for bad in ["", "short", REPORT_TOKEN] {
        assert!(
            !command()
                .env("PINK_BOARD_TOKEN", REPORT_TOKEN)
                .env("PINK_BOARD_REPORT_TOKEN", bad)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}
