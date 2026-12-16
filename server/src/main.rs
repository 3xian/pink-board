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
    routing::get,
};
use board::{JsonObject, SNAPSHOT_LIMIT, Snapshot};
use serde_json::json;
use subtle::ConstantTimeEq;
use tokio::sync::watch;
use tokio_stream::{StreamExt, wrappers::WatchStream};

type App = watch::Sender<Arc<str>>;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = env::var("PINK_BOARD_TOKEN").unwrap_or_default();
    if token.is_empty() || token.len() > 512 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(
            "set PINK_BOARD_TOKEN to 1–512 printable ASCII characters without spaces".into(),
        );
    }
    let bind: SocketAddr = env::var("PINK_BOARD_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse()?;
    let latest = watch::Sender::new(Snapshot::default().encode()?);
    let api = Router::new()
        .route("/tasks", get(tasks).post(replace))
        .route("/events", get(events))
        .layer(DefaultBodyLimit::max(SNAPSHOT_LIMIT))
        .layer(middleware::from_fn_with_state(
            Arc::<str>::from(token),
            authorize,
        ))
        .with_state(latest);
    let router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .nest("/v1", api);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!("Pink Board listening on {}", listener.local_addr()?);
    axum::serve(listener, router).await?;
    Ok(())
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
    let current = latest.borrow().clone();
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
    let snapshot = match body {
        Ok(Json(JsonObject(snapshot))) => snapshot,
        Err(err) => {
            return error(
                err.status(),
                "expected a complete JSON board with a tasks array",
            );
        }
    };
    if let Err(message) = snapshot.validate() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, message);
    }
    let Ok(json) = snapshot.encode() else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unable to encode task list",
        );
    };
    latest.send_if_modified(|current| {
        if current == &json {
            return false;
        }
        *current = json.clone();
        true
    });
    snapshot_response(&json)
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
