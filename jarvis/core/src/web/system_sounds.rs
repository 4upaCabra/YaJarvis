use super::{App, bad, ok, reply};
use crate::sounds::system::{bank, lookup};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
use serde_json::json;

pub async fn list() -> Response {
    match tokio::task::spawn_blocking(|| bank().list()).await {
        Ok(value) => reply(StatusCode::OK, value),
        Err(_) => bad("Не удалось прочитать список звуков."),
    }
}

pub async fn replace(Path(id): Path<String>, bytes: Bytes) -> Response {
    change(id, Some(bytes)).await
}

pub async fn reset(Path(id): Path<String>) -> Response {
    change(id, None).await
}

async fn change(id: String, data: Option<Bytes>) -> Response {
    let Some(kind) = lookup(&id) else {
        return bad("Неизвестный сигнал.");
    };
    match tokio::task::spawn_blocking(move || {
        bank().change(kind, data.as_deref())?;
        Ok::<_, String>(bank().list())
    })
    .await
    {
        Ok(Ok(value)) => reply(StatusCode::OK, value),
        Ok(Err(message)) => bad(message),
        Err(_) => bad("Не удалось изменить сигнал."),
    }
}

pub async fn play(State(app): State<App>, Path(id): Path<String>) -> Response {
    let Some(kind) = lookup(&id) else {
        return bad("Неизвестный сигнал.");
    };
    match tokio::task::spawn_blocking(move || app.engine.preview_system_sound(kind)).await {
        Ok(Ok(())) => ok(),
        Ok(Err(error)) => reply(StatusCode::CONFLICT, json!({"error": error})),
        Err(_) => bad("Не удалось воспроизвести сигнал."),
    }
}
