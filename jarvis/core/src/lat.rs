//! Метки времени отклика: от активации до первого звука. Только лог (`⏱ +N мс …`), на работу не влияет.
use std::sync::Mutex;
use std::time::Instant;

static ANCHOR: Mutex<Option<Instant>> = Mutex::new(None);

/// Начало отсчёта (момент активации).
pub fn start(at: Instant) {
    *ANCHOR.lock().unwrap() = Some(at);
}

/// Записать в лог, сколько прошло с активации.
pub fn mark(label: &str) {
    let at = *ANCHOR.lock().unwrap();
    if let Some(at) = at {
        log::info!("⏱ +{} мс {label}", at.elapsed().as_millis());
    }
}
