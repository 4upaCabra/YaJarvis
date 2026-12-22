//! Вход в Яндекс Музыку по коду: колонка получает короткий код, человек вводит его на странице Яндекса,
//! колонка сама забирает токен. Копировать ссылку из адресной строки не нужно.
//! Приложение — «Яндекс Музыка», то же, что и при входе по ссылке. Его «секрет» опубликован в открытых
//! библиотеках (MarshalX/yandex-music-api) и сам по себе ни к чьему аккаунту доступа не даёт.
//! Код устройства и токен в панель и журнал не попадают.

use super::{App, bad, reply};
use axum::{extract::State, http::StatusCode, response::Response};
use serde_json::{Map, Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const CLIENT_ID: &str = "23cabbbdc6cd418abb4b39c32c41195d";
const CLIENT_SECRET: &str = "53bc75238f0c4d08a118e51fe9203300";
const OAUTH: &str = "https://oauth.yandex.ru";

struct Login {
    /// Номер попытки: новая или отменённая останавливает прежний опрос.
    attempt: u64,
    code: String,
    url: String,
    error: String,
}

static LOGIN: Mutex<Login> =
    Mutex::new(Login { attempt: 0, code: String::new(), url: String::new(), error: String::new() });

/// Для страницы подключения: код и адрес, пока вход не завершён, или причина неудачи.
pub fn status() -> Value {
    let login = LOGIN.lock().unwrap();
    json!({"code": login.code, "url": login.url, "error": login.error})
}

#[derive(Debug, PartialEq)]
enum Answer {
    Token(String),
    Wait,
    Slower,
    Failed(String),
}

fn answer(body: &Value) -> Answer {
    if let Some(token) = body["access_token"].as_str().filter(|t| !t.is_empty()) {
        return Answer::Token(token.to_owned());
    }
    match body["error"].as_str() {
        None | Some("authorization_pending") => Answer::Wait,
        Some("slow_down") => Answer::Slower,
        Some("invalid_grant" | "expired_token") => Answer::Failed("Код устарел — получите новый".into()),
        Some(other) => Answer::Failed(format!("Яндекс отказал: {}", other.chars().take(60).collect::<String>())),
    }
}

struct Code {
    device: String,
    user: String,
    url: String,
    pause: u64,
    lifetime: u64,
}

fn code(body: &Value) -> Option<Code> {
    let text = |key: &str| body[key].as_str().filter(|v| !v.is_empty() && v.len() <= 200).map(str::to_owned);
    Some(Code {
        device: text("device_code")?,
        user: text("user_code")?,
        // адрес станет ссылкой в панели
        url: text("verification_url").filter(|u| u.starts_with("https://"))?,
        pause: body["interval"].as_u64().unwrap_or(5).clamp(2, 30),
        lifetime: body["expires_in"].as_u64().unwrap_or(300).clamp(30, 900),
    })
}

async fn post(path: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let response = crate::net::direct()
        .post(format!("{OAUTH}{path}"))
        .form(form)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| crate::net::short(&e))?;
    // Ошибки OAuth приходят с кодом 400 и JSON в теле.
    response.json().await.map_err(|e| crate::net::short(&e))
}

pub async fn start(State(app): State<App>) -> Response {
    if !app.data_dir.join("plugins/yandex-music/plugin.json").exists() {
        return bad("Сначала установите плагин «Яндекс Музыка»");
    }
    let body = match post("/device/code", &[("client_id", CLIENT_ID), ("device_name", "Джарвис")]).await {
        Ok(body) => body,
        Err(e) => return bad(format!("Яндекс недоступен: {e}")),
    };
    let Some(code) = code(&body) else { return bad("Яндекс не выдал код входа") };
    let attempt = {
        let mut login = LOGIN.lock().unwrap();
        login.attempt += 1;
        (login.code, login.url, login.error) = (code.user.clone(), code.url.clone(), String::new());
        login.attempt
    };
    tokio::spawn(wait(app, code, attempt));
    reply(StatusCode::OK, json!({"ok": true, "login": status()}))
}

pub async fn cancel() -> Response {
    let mut login = LOGIN.lock().unwrap();
    login.attempt += 1;
    login.code.clear();
    login.url.clear();
    login.error.clear();
    reply(StatusCode::OK, json!({"ok": true}))
}

fn current(attempt: u64) -> bool {
    LOGIN.lock().unwrap().attempt == attempt
}

async fn wait(app: App, code: Code, attempt: u64) {
    let deadline = Instant::now() + Duration::from_secs(code.lifetime);
    let mut pause = code.pause;
    let form = [
        ("grant_type", "device_code"),
        ("code", code.device.as_str()),
        ("client_id", CLIENT_ID),
        ("client_secret", CLIENT_SECRET),
    ];
    let outcome = loop {
        tokio::time::sleep(Duration::from_secs(pause)).await;
        if !current(attempt) {
            return;
        }
        if Instant::now() >= deadline {
            break Err("Код устарел — получите новый".to_string());
        }
        // Обрыв связи не конец: код ещё действует.
        let Ok(body) = post("/token", &form).await else { continue };
        match answer(&body) {
            Answer::Token(token) => break Ok(token),
            Answer::Wait => {}
            Answer::Slower => pause += 5,
            Answer::Failed(why) => break Err(why),
        }
    };
    if !current(attempt) {
        return;
    }
    let error = match outcome {
        Ok(token) => {
            let settings: Map<String, Value> = [("token".to_string(), Value::String(token))].into_iter().collect();
            app.plugins.set_settings("yandex-music", &settings).err()
        }
        Err(why) => Some(why),
    };
    log::info!("Яндекс Музыка: вход по коду {}", if error.is_none() { "выполнен" } else { "не завершён" });
    let mut login = LOGIN.lock().unwrap();
    if login.attempt == attempt {
        login.code.clear();
        login.url.clear();
        login.error = error.unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_device_flow_answers() {
        assert_eq!(answer(&json!({"error": "authorization_pending"})), Answer::Wait);
        assert_eq!(answer(&json!({"error": "slow_down"})), Answer::Slower);
        assert_eq!(answer(&json!({"access_token": "t-123"})), Answer::Token("t-123".into()));
        assert!(matches!(answer(&json!({"error": "invalid_grant"})), Answer::Failed(e) if e.contains("устарел")));
        assert!(matches!(answer(&json!({"error": "invalid_client"})), Answer::Failed(e) if e.contains("invalid_client")));
    }

    #[test]
    fn accepts_only_https_verification_pages() {
        let body = |url: &str| json!({"device_code": "d", "user_code": "abcd1234", "verification_url": url, "interval": 5, "expires_in": 300});
        let ok = code(&body("https://ya.ru/device")).unwrap();
        assert_eq!((ok.user.as_str(), ok.pause, ok.lifetime), ("abcd1234", 5, 300));
        assert!(code(&body("javascript:alert(1)")).is_none());
        assert!(code(&json!({"error": "invalid_client"})).is_none());
    }
}
