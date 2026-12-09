//! Standalone HTTP API для локальных подсистем без Алисы: таймеры/будильники, Bluetooth, Wi-Fi, биометрия, VQE и режим «Без Алисы».

use super::{App, bad, ok, reply};
use crate::timers::Kind;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::Response,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn parse_hhmm(s: &str) -> Option<(u8, u8)> {
    let (a, b) = s.trim().split_once(':')?;
    let h = a.trim().parse::<u8>().ok()?;
    let m = b.trim().parse::<u8>().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}

fn next_clock_fire(now: &jiff::Zoned, hour: u8, minute: u8) -> Option<i64> {
    let base = now.date();
    let time = jiff::civil::time(hour as i8, minute as i8, 0, 0);
    let dt = base.at(time.hour(), time.minute(), 0, 0);
    let cand = now.time_zone().to_ambiguous_zoned(dt).compatible().ok()?;
    if cand.timestamp().as_second() > now.timestamp().as_second() {
        Some(cand.timestamp().as_second())
    } else {
        let next = base.tomorrow().ok()?.at(hour as i8, minute as i8, 0, 0);
        Some(now.time_zone().to_ambiguous_zoned(next).compatible().ok()?.timestamp().as_second())
    }
}

pub async fn timers_list(State(app): State<App>) -> Json<Value> {
    let now_u = app.store.with(|s| s.now().timestamp().as_second());
    Json(json!({
        "ringing": app.timers.ringing_item(),
        "items": app.timers.list(),
        "now": now_u,
    }))
}

pub async fn timers_add(State(app): State<App>, Json(v): Json<Value>) -> Response {
    let now_z = app.store.with(|s| s.now());
    let now_u = now_z.timestamp().as_second();
    let kind_str = v["kind"].as_str().unwrap_or("");
    let label = v["label"].as_str().unwrap_or("").trim().to_string();

    if kind_str == "alarm" || (kind_str.is_empty() && v["time"].is_string()) {
        let Some((h, m)) = v["time"].as_str().and_then(parse_hhmm) else {
            return bad("Укажите время будильника ЧЧ:ММ");
        };
        let days: Vec<u8> = v["repeat_days"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d.as_u64().and_then(|x| u8::try_from(x).ok()).filter(|x| *x < 7))
            .collect();
        let Some(fire_at) = next_clock_fire(&now_z, h, m) else {
            return bad("Не удалось вычислить время будильника");
        };
        let item = app.timers.add(Kind::Alarm, fire_at, 0, label, days);
        return reply(StatusCode::OK, json!({"item": item, "items": app.timers.list()}));
    }

    if kind_str == "reminder" {
        let fire_at = if let Some(mins) = v["in_minutes"].as_i64().filter(|m| *m > 0) {
            now_u + mins * 60
        } else if let Some((h, m)) = v["time"].as_str().and_then(parse_hhmm) {
            let Some(ts) = next_clock_fire(&now_z, h, m) else {
                return bad("Не удалось вычислить время напоминания");
            };
            ts
        } else {
            return bad("Укажите time (ЧЧ:ММ) или in_minutes");
        };
        let item = app.timers.add(Kind::Reminder, fire_at, 0, label, vec![]);
        return reply(StatusCode::OK, json!({"item": item, "items": app.timers.list()}));
    }

    let secs = v["seconds"].as_i64().unwrap_or(0)
        + v["minutes"].as_i64().unwrap_or(0) * 60
        + v["hours"].as_i64().unwrap_or(0) * 3600;
    if !(1..=86400).contains(&secs) {
        return bad("Укажите длительность таймера от 1 секунды до 24 часов");
    }
    let item = app.timers.add(Kind::Timer, now_u + secs, secs, label, vec![]);
    reply(StatusCode::OK, json!({"item": item, "items": app.timers.list()}))
}

pub async fn timers_delete(State(app): State<App>, Path(id): Path<String>) -> Response {
    if app.timers.remove(&id) {
        ok()
    } else {
        bad("Таймер или будильник не найден")
    }
}

pub async fn timers_dismiss(State(app): State<App>) -> Json<Value> {
    let dismissed = app.engine.dismiss_timer_force("панель");
    Json(json!({"dismissed": dismissed}))
}

#[derive(serde::Deserialize)]
pub struct AlarmSoundQuery {
    name: Option<String>,
}

pub async fn alarm_sound_get(State(app): State<App>) -> Json<Value> {
    Json(crate::sounds::alarm_sound_info(&app.data_dir))
}

pub async fn alarm_sound_upload(
    State(app): State<App>,
    Query(query): Query<AlarmSoundQuery>,
    bytes: axum::body::Bytes,
) -> Response {
    app.engine.stop_alarm_preview();
    let name = query.name.unwrap_or_default();
    let dir = app.data_dir.clone();
    match tokio::task::spawn_blocking(move || crate::sounds::save_alarm_sound(&dir, &name, &bytes)).await {
        Ok(Ok(info)) => reply(StatusCode::OK, info),
        Ok(Err(msg)) => bad(msg),
        Err(e) => bad(e.to_string()),
    }
}

pub async fn alarm_sound_delete(State(app): State<App>) -> Response {
    app.engine.stop_alarm_preview();
    match crate::sounds::delete_alarm_sound(&app.data_dir) {
        Ok(()) => reply(StatusCode::OK, json!({"custom": false})),
        Err(e) => bad(e),
    }
}

pub async fn alarm_sound_test(State(app): State<App>) -> Response {
    match app.engine.toggle_alarm_preview() {
        Ok(playing) => reply(StatusCode::OK, json!({"ok": true, "playing": playing})),
        Err(msg) => bad(msg),
    }
}

pub async fn bt_get(State(app): State<App>) -> Json<Value> {
    let st = tokio::task::spawn_blocking(crate::bluetooth::status)
        .await
        .unwrap_or_default();
    let mut v = json!(st);
    v["name"] = json!(app.store.with(|s| s.bt_name.clone()));
    Json(v)
}

pub async fn bt_post(State(app): State<App>, Json(v): Json<Value>) -> Response {
    let action = v["action"].as_str().unwrap_or("").to_string();
    let name = v["name"].as_str().map(str::to_string);
    if action == "name" {
        let Some(name) = name.as_deref().and_then(crate::bluetooth::clean_name) else {
            return bad("Имя должно быть от 1 до 32 символов");
        };
        if let Err(e) = app.store.update(|s| -> Result<(), std::io::Error> {
            s.bt_name.clone_from(&name);
            Ok(())
        }) {
            return bad(e.to_string());
        }
    }
    let act_copy = action.clone();
    let res = tokio::task::spawn_blocking(move || match act_copy.as_str() {
        "pair" | "on" => crate::bluetooth::enable_pairing(name.as_deref()),
        "name" => crate::bluetooth::set_alias(name.as_deref().unwrap_or_default()),
        "off" => crate::bluetooth::disable(),
        _ => Err("Неизвестное действие Bluetooth".into()),
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(msg) => {
            if matches!(action.as_str(), "pair" | "on") {
                app.engine.leds.flash_bluetooth();
            }
            let st = tokio::task::spawn_blocking(crate::bluetooth::status)
                .await
                .unwrap_or_default();
            reply(StatusCode::OK, json!({"ok": true, "message": msg, "status": st}))
        }
        Err(e) => bad(e),
    }
}

pub async fn wifi_get() -> Json<Value> {
    let (status, networks) = tokio::task::spawn_blocking(|| {
        (
            crate::wifi::status(),
            crate::wifi::list_networks().unwrap_or_default(),
        )
    })
    .await
    .unwrap_or_default();
    Json(json!({"status": status, "networks": networks}))
}

pub async fn wifi_scan() -> Response {
    match tokio::task::spawn_blocking(crate::wifi::scan).await {
        Ok(Ok(list)) => reply(StatusCode::OK, json!({"networks": list})),
        Ok(Err(e)) => bad(e),
        Err(e) => bad(e.to_string()),
    }
}

pub async fn wifi_connect(Json(v): Json<Value>) -> Response {
    let ssid = v["ssid"].as_str().unwrap_or("").to_string();
    let psk = v["psk"].as_str().unwrap_or("").to_string();
    match tokio::task::spawn_blocking(move || crate::wifi::connect(&ssid, &psk)).await {
        Ok(Ok(msg)) => reply(StatusCode::OK, json!({"ok": true, "message": msg})),
        Ok(Err(e)) => bad(e),
        Err(e) => bad(e.to_string()),
    }
}

pub async fn wifi_delete(Path(id): Path<u32>) -> Response {
    match tokio::task::spawn_blocking(move || crate::wifi::remove(id)).await {
        Ok(Ok(())) => ok(),
        Ok(Err(e)) => bad(e),
        Err(e) => bad(e.to_string()),
    }
}

pub async fn wifi_setup_get(State(app): State<App>) -> Json<Value> {
    Json(json!(app.wifi_setup.state()))
}

pub async fn wifi_setup_start(State(app): State<App>) -> Response {
    if !cfg!(target_os = "linux") {
        return bad("Точка доступа Wi-Fi доступна только на колонке");
    }
    if app.wifi_setup.is_active() {
        return reply(
            StatusCode::OK,
            json!({"ok": true, "ssid": crate::wifi_ap::AP_SSID, "already_active": true}),
        );
    }
    let mgr = app.wifi_setup.clone();
    let eng = app.engine.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        if let Err(e) = mgr.start_ap(true).await {
            log::warn!("wifi_ap: не удалось запустить точку доступа из панели: {e}");
            eng.leds.flash_error();
        }
    });
    reply(StatusCode::OK, json!({"ok": true, "ssid": crate::wifi_ap::AP_SSID}))
}

pub async fn wifi_setup_stop(State(app): State<App>) -> Response {
    match app.wifi_setup.stop_ap().await {
        Ok(()) => ok(),
        Err(e) => bad(e),
    }
}

pub async fn bio_list(State(app): State<App>) -> Json<Value> {
    Json(app.bio.list_view())
}

pub async fn bio_enroll(State(app): State<App>, Json(v): Json<Value>) -> Response {
    let name = v["name"].as_str().unwrap_or("").trim().to_string();
    let profile_id = v["profile_id"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return bad("Введите имя");
    }
    if !app.bio.available() {
        return bad("Модуль биометрии jarvis-bio недоступен на этой системе");
    }
    let res = tokio::task::spawn_blocking(move || {
        let (sub_id, rx) = app.engine.mic.subscribe(300);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut pcm: Vec<i16> = Vec::with_capacity(48000);
        while pcm.len() < 40000 && Instant::now() < deadline {
            if let Ok(frame) = rx.recv_timeout(Duration::from_millis(200)) {
                pcm.extend_from_slice(&frame);
            }
        }
        app.engine.mic.unsubscribe(sub_id);
        let Some(analysis) = app.bio.analyze(&pcm) else {
            return Err("Не удалось снять голосовой слепок — говорите 2–3 секунды во время записи".into());
        };
        app.bio.enroll(&name, &profile_id, analysis.emb)
    })
    .await;
    match res {
        Ok(Ok(view)) => reply(StatusCode::OK, json!({"ok": true, "voiceprint": view})),
        Ok(Err(e)) => bad(e),
        Err(e) => bad(e.to_string()),
    }
}

pub async fn bio_delete(State(app): State<App>, Path(id): Path<String>) -> Response {
    if app.bio.remove(&id) {
        ok()
    } else {
        bad("Слепок не найден")
    }
}

pub async fn vqe_get() -> Json<Value> {
    let st = tokio::task::spawn_blocking(crate::vqe_ctl::status)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    Json(json!(st))
}

pub async fn hw_loopback() -> Response {
    match tokio::task::spawn_blocking(crate::vqe_ctl::loopback_test).await {
        Ok(Ok(v)) => reply(StatusCode::OK, v),
        Ok(Err(e)) => bad(e),
        Err(e) => bad(e.to_string()),
    }
}

pub async fn no_alice(State(app): State<App>, Json(v): Json<Value>) -> Response {
    let Some(enabled) = v["enabled"].as_bool() else {
        return bad("Нужно enabled: true/false");
    };
    if enabled && let Err(msg) = crate::vqe_ctl::verify_no_alice_ready(&app.data_dir) {
        return bad(msg);
    }
    #[cfg(unix)]
    {
        let script = app.data_dir.join("jarvisd.sh");
        if script.is_file() {
            let arg = if enabled { "on" } else { "off" };
            match tokio::process::Command::new("sh")
                .arg(&script)
                .args(["no-alice", arg])
                .status()
                .await
            {
                Ok(status) if status.success() => {}
                Ok(status) => {
                    return bad(format!("Служба запуска не переключила режим без Алисы ({status})"));
                }
                Err(e) => {
                    return bad(format!("Не удалось запустить jarvisd.sh: {e}"));
                }
            }
            let marker = app.data_dir.join("no-alice");
            if enabled && !marker.exists() {
                return bad("Служба запуска jarvisd.sh не создала флаг no-alice — обновите Джарвиса");
            }
            if !enabled && marker.exists() {
                if let Err(e) = std::fs::remove_file(&marker) {
                    return bad(format!("Не удалось убрать флаг no-alice: {e}"));
                }
            }
        }
    }
    if let Err(e) = app.store.update(|s| -> Result<(), std::io::Error> {
        s.standalone_no_alice = enabled;
        Ok(())
    }) {
        return bad(e.to_string());
    }
    reply(StatusCode::OK, json!({"ok": true, "standalone_no_alice": enabled}))
}

pub async fn reboot() -> Response {
    #[cfg(target_os = "linux")]
    {
        if !std::path::Path::new("/sbin/reboot").exists() {
            return bad("Команда /sbin/reboot не найдена");
        }
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            log::info!("веб-настройки: перезагрузка колонки по запросу из панели");
            let _ = tokio::process::Command::new("/sbin/reboot").status().await;
        });
        return reply(StatusCode::OK, json!({"ok": true, "rebooting": true}));
    }
    #[cfg(not(target_os = "linux"))]
    bad("Перезагрузка доступна только на колонке")
}
