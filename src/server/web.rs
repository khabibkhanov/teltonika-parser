// Web panel va HTTP API.
//
//   GET  /                              - panel (web/index.html)
//   GET  /api/devices                   - ulangan qurilmalar
//   GET  /api/events/recent             - oxirgi hodisalar
//   GET  /api/events                    - jonli hodisalar (SSE)
//   POST /api/devices/{imei}/command    - buyruq yuborish {"command": "getinfo"}

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::oneshot;
use tokio::time::timeout;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};

use super::device::COMMAND_TIMEOUT;
use super::state::{AppState, CommandRequest};

const INDEX_HTML: &str = include_str!("../../web/index.html");
const MAX_COMMAND_LEN: usize = 512;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route("/api/devices", get(devices))
        .route("/api/events/recent", get(recent))
        .route("/api/events", get(events))
        .route("/api/devices/{imei}/command", post(command))
        .with_state(state)
}

async fn devices(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(state.devices())
}

async fn recent(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(state.recent())
}

async fn events(
    State(state): State<Arc<AppState>>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let stream = BroadcastStream::new(state.subscribe()).filter_map(|event| {
        // Sekin klient hodisalarni o'tkazib yuborsa (Lagged) - shunchaki davom etamiz.
        let event = event.ok()?;
        Some(Ok(SseEvent::default().json_data(event).ok()?))
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

#[derive(Deserialize)]
struct CommandBody {
    command: String,
}

async fn command(
    State(state): State<Arc<AppState>>,
    Path(imei): Path<String>,
    Json(body): Json<CommandBody>,
) -> Response {
    let command = body.command.trim().to_string();
    if command.is_empty() || command.len() > MAX_COMMAND_LEN || !command.is_ascii() {
        return error(
            StatusCode::BAD_REQUEST,
            "buyruq bo'sh, juda uzun yoki ASCII emas",
        );
    }

    let Some(sender) = state.command_sender(&imei) else {
        return error(StatusCode::NOT_FOUND, "qurilma ulanmagan");
    };

    let (reply, rx) = oneshot::channel();
    if sender
        .send(CommandRequest { command, reply })
        .await
        .is_err()
    {
        return error(StatusCode::GONE, "qurilma uzildi");
    }

    // Navbatda kutish ham hisobga olinsin deb timeout biroz kattaroq.
    match timeout(COMMAND_TIMEOUT * 3, rx).await {
        Ok(Ok(Ok(response))) => Json(json!({ "response": response })).into_response(),
        Ok(Ok(Err(e))) => error(StatusCode::GATEWAY_TIMEOUT, &e),
        Ok(Err(_)) => error(StatusCode::GONE, "qurilma uzildi"),
        Err(_) => error(StatusCode::GATEWAY_TIMEOUT, "javob kelmadi (timeout)"),
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}
