mod board;

use std::{convert::Infallible, env, net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post},
};
use board::{Board, JsonObject, ReplaceError, SNAPSHOT_LIMIT, Snapshot, Source};
use serde_json::json;
use subtle::ConstantTimeEq;
use tokio_stream::{StreamExt, wrappers::WatchStream};

type App = Arc<Board>;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = env::var("PINK_BOARD_TOKEN").unwrap_or_default();
    if !valid_token(&token) {
        return Err(
            "set PINK_BOARD_TOKEN to 1–512 printable ASCII characters without spaces".into(),
        );
    }
    let bind: SocketAddr = env::var("PINK_BOARD_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse()?;
    let report_token = match env::var("PINK_BOARD_REPORT_TOKEN") {
        Ok(value) if valid_token(&value) && value.len() >= 32 && value != token => Some(value),
        Err(env::VarError::NotPresent) => None,
        _ => return Err("PINK_BOARD_REPORT_TOKEN must be distinct and 32–512 printable ASCII characters without spaces".into()),
    };
    let board = Arc::new(Board::new(report_token.is_some())?);
    let mut api = Router::new()
        .route("/tasks", get(tasks).post(replace))
        .route("/events", get(events))
        .layer(DefaultBodyLimit::max(SNAPSHOT_LIMIT))
        .layer(middleware::from_fn_with_state(
            Arc::<str>::from(token),
            authorize,
        ));
    if let Some(report_token) = report_token {
        // Do not share the legacy authorization middleware or credential.
        api = api.merge(
            Router::new()
                .route("/report", post(report))
                .layer(DefaultBodyLimit::max(SNAPSHOT_LIMIT))
                .layer(middleware::from_fn_with_state(
                    Arc::<str>::from(report_token),
                    authorize,
                )),
        );
    }
    let router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .nest("/v1", api.with_state(board));
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!("Pink Board listening on {}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 512 && token.bytes().all(|b| b.is_ascii_graphic())
}

fn error(status: StatusCode, message: &'static str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

async fn authorize(State(token): State<Arc<str>>, request: Request, next: Next) -> Response {
    let mut values = request.headers().get_all(header::AUTHORIZATION).iter();
    let valid = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .is_some_and(|(scheme, value)| {
            scheme.eq_ignore_ascii_case("bearer")
                && bool::from(value.as_bytes().ct_eq(token.as_bytes()))
        });
    if !valid || values.next().is_some() {
        let mut response = error(StatusCode::UNAUTHORIZED, "missing or invalid bearer token");
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return response;
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-transform"),
    );
    response
}

async fn tasks(State(latest): State<App>) -> Response {
    let current = latest.snapshot();
    snapshot_response(&current)
}

fn snapshot_response(json: &str) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        json.to_owned(),
    )
        .into_response()
}

async fn replace(
    State(latest): State<App>,
    body: Result<Json<JsonObject<Snapshot>>, JsonRejection>,
) -> Response {
    replace_from(&latest, body, Source::Legacy)
}

async fn report(
    State(latest): State<App>,
    body: Result<Json<JsonObject<Snapshot>>, JsonRejection>,
) -> Response {
    replace_from(&latest, body, Source::Dot)
}

fn replace_from(
    board: &Board,
    body: Result<Json<JsonObject<Snapshot>>, JsonRejection>,
    source: Source,
) -> Response {
    let mut snapshot = match body {
        Ok(Json(JsonObject(snapshot))) => snapshot,
        Err(err) => {
            return error(
                err.status(),
                "expected a complete JSON board with a tasks array",
            );
        }
    };
    if let Err(message) = snapshot.validate_and_normalize() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, message);
    }
    match board.replace(snapshot, source) {
        Ok(Some(json)) => snapshot_response(&json),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(ReplaceError::Scope) => error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "task id outside publisher scope",
        ),
        Err(ReplaceError::Capacity) => error(
            StatusCode::CONFLICT,
            "reported list would exceed board capacity",
        ),
        Err(ReplaceError::Encode) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unable to encode task list",
        ),
    }
}

async fn events(State(latest): State<App>) -> impl IntoResponse {
    // Each subscriber gets a fresh snapshot, then the newest complete board.
    // Slow readers can skip intermediate versions without building a backlog.
    let stream = WatchStream::new(latest.subscribe())
        .map(|json| Ok::<_, Infallible>(Event::default().event("snapshot").data(json.as_ref())));
    (
        [("x-accel-buffering", "no")],
        Sse::new(stream).keep_alive(KeepAlive::default()),
    )
}
