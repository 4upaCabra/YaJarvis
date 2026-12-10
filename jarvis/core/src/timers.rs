//! Нативные таймеры, будильники и напоминания на колонке (полностью без Алисы и облака).

use crate::settings::{rand_hex, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Timer,
    Alarm,
    Reminder,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DismissMode {
    #[default]
    Both,
    Button,
    Voice,
}

impl DismissMode {
    pub fn allows_voice(self) -> bool {
        matches!(self, Self::Both | Self::Voice)
    }

    pub fn allows_button(self) -> bool {
        matches!(self, Self::Both | Self::Button)
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "both" => Some(Self::Both),
            "button" => Some(Self::Button),
            "voice" => Some(Self::Voice),
            _ => None,
        }
    }
}

pub const DEFAULT_ALARM_FADE_IN_S: u16 = 30;
pub const MAX_ALARM_FADE_IN_S: u16 = 300;
pub const MIN_ALARM_VOLUME: u8 = 1;
pub const MAX_ALARM_VOLUME: u8 = 10;
pub const DEFAULT_ALARM_VOLUME: u8 = 10;
pub const ALARM_VOICE_ONLY_REPLY: &str = "Этот будильник выключается только голосом.";

fn default_alarm_volume() -> u8 {
    DEFAULT_ALARM_VOLUME
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub fire_at: i64,
    pub duration_s: i64,
    pub label: String,
    /// Дни недели 0=Пн..6=Вс (пусто = одноразовый).
    pub repeat_days: Vec<u8>,
    pub enabled: bool,
    pub dismiss_mode: DismissMode,
    pub fade_in_s: u16,
    pub stream_url: String,
    #[serde(default = "default_alarm_volume")]
    pub volume: u8,
}

impl Item {
    /// Целевая громкость будильника (1..=10).
    pub fn effective_volume(&self) -> u8 {
        self.volume.clamp(MIN_ALARM_VOLUME, MAX_ALARM_VOLUME)
    }
}

impl Default for Item {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: Kind::Timer,
            fire_at: 0,
            duration_s: 0,
            label: String::new(),
            repeat_days: vec![],
            enabled: true,
            dismiss_mode: DismissMode::Both,
            fade_in_s: 0,
            stream_url: String::new(),
            volume: DEFAULT_ALARM_VOLUME,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TimerCmd {
    SetTimer { secs: i64, label: String },
    SetAlarm { hour: u8, minute: u8, repeat_days: Vec<u8>, label: String },
    SetReminder { fire_at: i64, label: String },
    List { kind: Option<Kind> },
    Cancel { kind: Option<Kind>, all: bool },
    Dismiss,
}

struct State {
    items: Vec<Item>,
    ringing: Option<(Item, Instant)>,
}

pub type OnReminder = Box<dyn Fn(Item) + Send + Sync>;

pub struct Timers {
    path: PathBuf,
    st: Mutex<State>,
    on_reminder: OnceLock<OnReminder>,
}

/// Что Джарвис скажет, когда придёт время напоминания.
pub fn reminder_speech(label: &str) -> String {
    let label = label.trim().trim_end_matches(['.', '!']);
    if label.is_empty() {
        "Напоминаю: пора, вы просили напомнить.".into()
    } else {
        let mut chars = label.chars();
        let first = chars.next().map(|c| c.to_lowercase().collect::<String>()).unwrap_or_default();
        format!("Напоминаю: {first}{}.", chars.as_str())
    }
}

pub const ALARM_BUTTON_ONLY_REPLY: &str = "Будильник выключается только кнопкой паузы на колонке.";

impl Timers {
    pub fn open(path: impl AsRef<Path>) -> Arc<Self> {
        let path = path.as_ref().to_path_buf();
        let mut items: Vec<Item> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for item in &mut items {
            item.volume = item.effective_volume();
        }
        Arc::new(Self {
            path,
            st: Mutex::new(State { items, ringing: None }),
            on_reminder: OnceLock::new(),
        })
    }

    /// Новое напоминание: ядро заранее озвучивает его текст, чтобы в срок сказать сразу.
    pub fn set_on_reminder(&self, f: OnReminder) {
        let _ = self.on_reminder.set(f);
    }

    /// Напоминание ещё ждёт своего времени (не удалено и не сработало).
    pub fn is_pending(&self, id: &str) -> bool {
        self.st.lock().unwrap().items.iter().any(|i| i.id == id)
    }

    fn save_items(&self, items: &[Item]) {
        if let Ok(bytes) = serde_json::to_vec_pretty(items) {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = write_atomic(&self.path, &bytes, 0o600);
        }
    }

    pub fn list(&self) -> Vec<Item> {
        self.st.lock().unwrap().items.clone()
    }

    pub fn is_ringing(&self) -> bool {
        self.st.lock().unwrap().ringing.is_some()
    }

    pub fn ringing_is_alarm(&self) -> bool {
        self.st
            .lock()
            .unwrap()
            .ringing
            .as_ref()
            .is_some_and(|(i, _)| i.kind == Kind::Alarm)
    }

    pub fn ringing_dismiss_mode(&self) -> Option<DismissMode> {
        self.st.lock().unwrap().ringing.as_ref().map(|(i, _)| match i.kind {
            Kind::Alarm => i.dismiss_mode,
            Kind::Timer | Kind::Reminder => DismissMode::Both,
        })
    }

    pub fn ringing_item(&self) -> Option<Item> {
        self.st.lock().unwrap().ringing.as_ref().map(|(i, _)| i.clone())
    }

    pub fn get(&self, id: &str) -> Option<Item> {
        self.st.lock().unwrap().items.iter().find(|i| i.id == id).cloned()
    }

    pub fn dismiss(&self) -> bool {
        let mut st = self.st.lock().unwrap();
        st.ringing.take().is_some()
    }

    pub fn add(&self, kind: Kind, fire_at: i64, duration_s: i64, label: String, repeat_days: Vec<u8>) -> Item {
        let fade_in_s = if kind == Kind::Alarm { DEFAULT_ALARM_FADE_IN_S } else { 0 };
        self.insert_item(Item {
            id: rand_hex(4),
            kind,
            fire_at,
            duration_s,
            label,
            repeat_days,
            enabled: true,
            dismiss_mode: DismissMode::Both,
            fade_in_s,
            stream_url: String::new(),
            volume: DEFAULT_ALARM_VOLUME,
        })
    }

    pub fn add_alarm(
        &self,
        fire_at: i64,
        label: String,
        repeat_days: Vec<u8>,
        dismiss_mode: DismissMode,
        fade_in_s: u16,
        enabled: bool,
    ) -> Item {
        self.add_alarm_with_stream(
            fire_at,
            label,
            repeat_days,
            dismiss_mode,
            fade_in_s,
            enabled,
            String::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_alarm_with_stream(
        &self,
        fire_at: i64,
        label: String,
        repeat_days: Vec<u8>,
        dismiss_mode: DismissMode,
        fade_in_s: u16,
        enabled: bool,
        stream_url: String,
    ) -> Item {
        self.add_alarm_with_options(
            fire_at,
            label,
            repeat_days,
            dismiss_mode,
            fade_in_s,
            enabled,
            stream_url,
            DEFAULT_ALARM_VOLUME,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_alarm_with_options(
        &self,
        fire_at: i64,
        label: String,
        repeat_days: Vec<u8>,
        dismiss_mode: DismissMode,
        fade_in_s: u16,
        enabled: bool,
        stream_url: String,
        volume: u8,
    ) -> Item {
        self.insert_item(Item {
            id: rand_hex(4),
            kind: Kind::Alarm,
            fire_at,
            duration_s: 0,
            label,
            repeat_days,
            enabled,
            dismiss_mode,
            fade_in_s: fade_in_s.min(MAX_ALARM_FADE_IN_S),
            stream_url,
            volume: volume.clamp(MIN_ALARM_VOLUME, MAX_ALARM_VOLUME),
        })
    }

    fn insert_item(&self, item: Item) -> Item {
        {
            let mut st = self.st.lock().unwrap();
            st.items.push(item.clone());
            st.items.sort_by_key(|i| i.fire_at);
            self.save_items(&st.items);
        }
        if item.kind == Kind::Reminder
            && let Some(f) = self.on_reminder.get()
        {
            f(item.clone());
        }
        item
    }

    pub fn update(&self, id: &str, f: impl FnOnce(&mut Item) -> Result<(), String>) -> Result<Item, String> {
        let mut st = self.st.lock().unwrap();
        let Some(idx) = st.items.iter().position(|i| i.id == id) else {
            return Err("Элемент не найден.".into());
        };
        let mut draft = st.items[idx].clone();
        f(&mut draft)?;
        st.items[idx] = draft.clone();
        st.items.sort_by_key(|i| i.fire_at);
        self.save_items(&st.items);
        Ok(draft)
    }

    pub fn remove(&self, id: &str) -> bool {
        let mut st = self.st.lock().unwrap();
        let before = st.items.len();
        st.items.retain(|i| i.id != id);
        let changed = st.items.len() != before;
        if changed {
            self.save_items(&st.items);
        }
        changed
    }

    /// Проверяет сработавшие элементы на момент `now_unix`. Возвращает сработавший элемент.
    pub fn check_due(&self, now_unix: i64, now_zoned: &jiff::Zoned) -> Option<Item> {
        let mut st = self.st.lock().unwrap();
        if let Some((_, since)) = &st.ringing
            && since.elapsed() > Duration::from_secs(180)
        {
            st.ringing = None;
        }
        let mut fired: Option<Item> = None;
        let mut dirty = false;
        let mut remove_ids = vec![];
        for item in &mut st.items {
            if !item.enabled || item.fire_at > now_unix {
                continue;
            }
            if fired.is_none() {
                fired = Some(item.clone());
            }
            if !item.repeat_days.is_empty() {
                if let Some(next) = next_repeat_fire(now_zoned, item.fire_at, &item.repeat_days) {
                    item.fire_at = next;
                } else {
                    item.enabled = false;
                }
            } else if item.kind == Kind::Timer {
                remove_ids.push(item.id.clone());
            } else {
                item.enabled = false;
            }
            dirty = true;
        }
        if !remove_ids.is_empty() {
            st.items.retain(|i| !remove_ids.contains(&i.id));
        }
        if dirty {
            self.save_items(&st.items);
        }
        if let Some(ref item) = fired {
            st.ringing = Some((item.clone(), Instant::now()));
        }
        fired
    }

    pub fn start<F>(self: &Arc<Self>, tz_fn: impl Fn() -> jiff::Zoned + Send + 'static, on_fire: F)
    where
        F: Fn(Item) + Send + Sync + 'static,
    {
        let this = self.clone();
        let on_fire = Arc::new(on_fire);
        std::thread::Builder::new()
            .name("timers".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let now_z = tz_fn();
                    let now_u = now_z.timestamp().as_second();
                    if let Some(item) = this.check_due(now_u, &now_z) {
                        let cb = on_fire.clone();
                        std::thread::spawn(move || cb(item));
                    }
                }
            })
            .ok();
    }

    pub fn matches_voice(&self, text: &str, now: &jiff::Zoned) -> bool {
        parse_voice_command(text, now).is_some()
    }

    pub fn handle_voice(&self, text: &str, now: &jiff::Zoned) -> Option<String> {
        self.handle_voice_with(text, now, DismissMode::Both)
    }

    pub fn handle_voice_with(&self, text: &str, now: &jiff::Zoned, default_alarm_dismiss: DismissMode) -> Option<String> {
        let cmd = parse_voice_command(text, now)?;
        let now_u = now.timestamp().as_second();
        match cmd {
            TimerCmd::Dismiss => {
                if self.ringing_dismiss_mode().is_some_and(|m| !m.allows_voice()) {
                    return Some(ALARM_BUTTON_ONLY_REPLY.into());
                }
                if self.dismiss() {
                    Some("Выключил сигнал.".into())
                } else {
                    None
                }
            }
            TimerCmd::SetTimer { secs, label } => {
                if secs <= 0 || secs > 24 * 3600 {
                    return Some("Могу поставить таймер от 1 секунды до 24 часов.".into());
                }
                self.add(Kind::Timer, now_u + secs, secs, label.clone(), vec![]);
                Some(timer_set_reply(secs, &label))
            }
            TimerCmd::SetAlarm { hour, minute, repeat_days, label } => {
                let fire_at = next_clock_fire(now, hour, minute, &repeat_days)?;
                self.add_alarm(
                    fire_at,
                    label,
                    repeat_days.clone(),
                    default_alarm_dismiss,
                    DEFAULT_ALARM_FADE_IN_S,
                    true,
                );
                let rep = if repeat_days.len() == 5 && repeat_days == [0, 1, 2, 3, 4] {
                    " по будням"
                } else if !repeat_days.is_empty() {
                    " с повтором"
                } else {
                    ""
                };
                Some(format!("Поставил будильник на {hour:02}:{minute:02}{rep}."))
            }
            TimerCmd::SetReminder { fire_at, label } => {
                let target_z = jiff::Timestamp::from_second(fire_at)
                    .ok()?
                    .to_zoned(now.time_zone().clone());
                self.add(Kind::Reminder, fire_at, 0, label.clone(), vec![]);
                let what = if label.is_empty() { "дела".into() } else { format!("«{label}»") };
                Some(format!(
                    "Напомню про {what} в {:02}:{:02}.",
                    target_z.hour(),
                    target_z.minute()
                ))
            }
            TimerCmd::List { kind } => {
                let items: Vec<Item> = self
                    .list()
                    .into_iter()
                    .filter(|i| i.enabled && kind.is_none_or(|k| i.kind == k))
                    .collect();
                if items.is_empty() {
                    return Some(match kind {
                        Some(Kind::Timer) => "Активных таймеров нет.".into(),
                        Some(Kind::Alarm) => "Активных будильников нет.".into(),
                        Some(Kind::Reminder) => "Напоминаний нет.".into(),
                        None => "Таймеров, будильников и напоминаний нет.".into(),
                    });
                }
                let parts: Vec<String> = items
                    .into_iter()
                    .take(4)
                    .map(|i| match i.kind {
                        Kind::Timer => format!("таймер ({})", format_duration_ru((i.fire_at - now_u).max(0))),
                        Kind::Alarm | Kind::Reminder => {
                            let z = jiff::Timestamp::from_second(i.fire_at)
                                .map(|t| t.to_zoned(now.time_zone().clone()))
                                .unwrap_or_else(|_| now.clone());
                            let prefix = if i.kind == Kind::Alarm { "будильник" } else { "напоминание" };
                            if i.label.is_empty() {
                                format!("{prefix} на {:02}:{:02}", z.hour(), z.minute())
                            } else {
                                format!("{prefix} «{}» на {:02}:{:02}", i.label, z.hour(), z.minute())
                            }
                        }
                    })
                    .collect();
                Some(format!("Сейчас стоят: {}.", parts.join(", ")))
            }
            TimerCmd::Cancel { kind, all } => {
                let mut st = self.st.lock().unwrap();
                if let Some((ref item, _)) = st.ringing
                    && kind.is_none_or(|k| item.kind == k)
                {
                    if item.kind == Kind::Alarm && !item.dismiss_mode.allows_voice() {
                        return Some(ALARM_BUTTON_ONLY_REPLY.into());
                    }
                    st.ringing = None;
                    return Some("Сигнал выключен.".into());
                }
                let before = st.items.len();
                if all {
                    st.items.retain(|i| kind.is_some_and(|k| i.kind != k));
                } else if let Some(pos) = st
                    .items
                    .iter()
                    .rposition(|i| i.enabled && kind.is_none_or(|k| i.kind == k))
                {
                    st.items.remove(pos);
                }
                let removed = before - st.items.len();
                self.save_items(&st.items);
                if removed == 0 {
                    Some("Отменять нечего — активных нет.".into())
                } else {
                    Some(match kind {
                        Some(Kind::Alarm) => "Отменил будильник.".into(),
                        Some(Kind::Reminder) => "Удалил напоминание.".into(),
                        _ => "Отменил таймер.".into(),
                    })
                }
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn handle_tool(&self, args: &Value, now: &jiff::Zoned) -> String {
        self.handle_tool_with(args, now, DismissMode::Both)
    }

    pub fn handle_tool_with(&self, args: &Value, now: &jiff::Zoned, default_alarm_dismiss: DismissMode) -> String {
        let act = args["action"].as_str().unwrap_or("");
        let label = args["label"].as_str().unwrap_or("").trim().to_string();
        let now_u = now.timestamp().as_second();
        match act {
            "dismiss" => {
                if self.ringing_dismiss_mode().is_some_and(|m| !m.allows_voice()) {
                    return ALARM_BUTTON_ONLY_REPLY.into();
                }
                if self.dismiss() { "Сигнал выключен.".into() } else { "Сейчас ничего не звенит.".into() }
            }
            "list" => {
                let active: Vec<Value> = self
                    .list()
                    .into_iter()
                    .filter(|i| i.enabled)
                    .map(|i| {
                        let z = jiff::Timestamp::from_second(i.fire_at)
                            .map(|t| t.to_zoned(now.time_zone().clone()))
                            .ok();
                        json!({
                            "id": i.id, "kind": i.kind, "label": i.label,
                            "remaining_s": (i.fire_at - now_u).max(0),
                            "at": z.map(|z| format!("{:02}:{:02}", z.hour(), z.minute()))
                        })
                    })
                    .collect();
                json!(active).to_string()
            }
            "cancel" => {
                if let Some(id) = args["id"].as_str() {
                    return if self.remove(id) { "Удалено.".into() } else { "Элемент не найден.".into() };
                }
                let kind = match args["kind"].as_str() {
                    Some("timer") => Some(Kind::Timer),
                    Some("alarm") => Some(Kind::Alarm),
                    Some("reminder") => Some(Kind::Reminder),
                    _ => None,
                };
                let mut st = self.st.lock().unwrap();
                let before = st.items.len();
                st.items.retain(|i| kind.is_some_and(|k| i.kind != k));
                self.save_items(&st.items);
                if st.items.len() < before { "Отменено.".into() } else { "Ничего не найдено.".into() }
            }
            "set_timer" => {
                let secs = args["seconds"].as_i64().unwrap_or(0)
                    + args["minutes"].as_i64().unwrap_or(0) * 60
                    + args["hours"].as_i64().unwrap_or(0) * 3600;
                if !(1..=86400).contains(&secs) {
                    return "Укажи длительность таймера от 1 секунды до 24 часов.".into();
                }
                self.add(Kind::Timer, now_u + secs, secs, label.clone(), vec![]);
                timer_set_reply(secs, &label)
            }
            "set_alarm" => {
                let days: Vec<u8> = args["repeat_days"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_u64().and_then(|d| u8::try_from(d).ok()).filter(|d| *d < 7))
                    .collect();
                let rel_secs = args["seconds"].as_i64().unwrap_or(0)
                    + args["minutes"].as_i64().unwrap_or(0) * 60
                    + args["in_minutes"].as_i64().unwrap_or(0) * 60
                    + args["hours"].as_i64().unwrap_or(0) * 3600;
                let (fire_at, hour, minute) = if let Some(t) = args["time"].as_str().and_then(parse_hhmm) {
                    let Some(ts) = next_clock_fire(now, t.0, t.1, &days) else {
                        return "Не удалось вычислить время будильника.".into();
                    };
                    (ts, t.0, t.1)
                } else if (1..=86400).contains(&rel_secs) {
                    let target = (now.timestamp() + jiff::Span::new().seconds(rel_secs))
                        .to_zoned(now.time_zone().clone());
                    let (h, m) = (target.hour() as u8, target.minute() as u8);
                    let fire = if days.is_empty() {
                        now_u + rel_secs
                    } else {
                        let Some(ts) = next_clock_fire(now, h, m, &days) else {
                            return "Не удалось вычислить время будильника.".into();
                        };
                        ts
                    };
                    (fire, h, m)
                } else {
                    return "Укажи время будильника ЧЧ:ММ или через сколько разбудить (hours/minutes).".into();
                };
                let volume = args["volume"]
                    .as_i64()
                    .map(|v| v.clamp(i64::from(MIN_ALARM_VOLUME), i64::from(MAX_ALARM_VOLUME)) as u8)
                    .unwrap_or(DEFAULT_ALARM_VOLUME);
                self.add_alarm_with_options(
                    fire_at,
                    label,
                    days,
                    default_alarm_dismiss,
                    DEFAULT_ALARM_FADE_IN_S,
                    true,
                    String::new(),
                    volume,
                );
                format!("Будильник поставлен на {hour:02}:{minute:02}.")
            }
            "set_reminder" => {
                let fire_at = if let Some(mins) = args["in_minutes"].as_i64().filter(|m| *m > 0) {
                    now_u + mins * 60
                } else if let Some((h, m)) = args["time"].as_str().and_then(parse_hhmm) {
                    let Some(ts) = next_clock_fire(now, h, m, &[]) else {
                        return "Не удалось вычислить время напоминания.".into();
                    };
                    ts
                } else {
                    return "Укажи in_minutes или time (ЧЧ:ММ) для напоминания.".into();
                };
                self.add(Kind::Reminder, fire_at, 0, label, vec![]);
                "Напоминание сохранено.".into()
            }
            _ => "Неизвестное действие schedule.".into(),
        }
    }
}

/// Готовый синтезированный сигнал таймера/будильника (16 кГц моно).
pub fn chime() -> Vec<i16> {
    let rate = 16000.0;
    let mut out = vec![];
    for _ in 0..3 {
        for f in [880.0, 1174.66, 1567.98] {
            let n = (0.12 * rate) as usize;
            for i in 0..n {
                let env = (i.min(n - i) as f64 / (0.01 * rate)).min(1.0);
                out.push((10000.0 * env * (2.0 * std::f64::consts::PI * f * i as f64 / rate).sin()) as i16);
            }
            out.extend(std::iter::repeat_n(0, 16000 / 30));
        }
        out.extend(std::iter::repeat_n(0, 16000 / 4));
    }
    out
}

pub(crate) fn parse_hhmm(s: &str) -> Option<(u8, u8)> {
    let (a, b) = s.trim().split_once(':')?;
    let h = a.trim().parse::<u8>().ok()?;
    let m = b.trim().parse::<u8>().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}

pub(crate) fn item_clock_hm(fire_at: i64, tz: &jiff::tz::TimeZone) -> Option<(u8, u8)> {
    let z = jiff::Timestamp::from_second(fire_at)
        .ok()?
        .to_zoned(tz.clone());
    Some((z.hour() as u8, z.minute() as u8))
}

pub(crate) fn next_clock_fire(now: &jiff::Zoned, hour: u8, minute: u8, repeat_days: &[u8]) -> Option<i64> {
    let base_date = now.date();
    for day_off in 0..=7 {
        let d = base_date.checked_add(jiff::Span::new().days(day_off)).ok()?;
        let wd = (d.weekday().to_monday_zero_offset()) as u8;
        if !repeat_days.is_empty() && !repeat_days.contains(&wd) {
            continue;
        }
        let dt = d.at(hour as i8, minute as i8, 0, 0);
        let z = dt.to_zoned(now.time_zone().clone()).ok()?;
        let ts = z.timestamp().as_second();
        if ts > now.timestamp().as_second() {
            return Some(ts);
        }
    }
    None
}

pub(crate) fn next_repeat_fire(now: &jiff::Zoned, prev_fire: i64, repeat_days: &[u8]) -> Option<i64> {
    let (h, m) = item_clock_hm(prev_fire, now.time_zone())?;
    next_clock_fire(now, h, m, repeat_days)
}

pub fn format_duration_ru(secs: i64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    let mut parts = vec![];
    if h > 0 {
        parts.push(format!("{h} ч"));
    }
    if m > 0 {
        parts.push(format!("{m} мин"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} сек"));
    }
    parts.join(" ")
}

fn ru_plural(n: i64, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    let m100 = n.abs() % 100;
    let m10 = n.abs() % 10;
    if (11..=14).contains(&m100) {
        many
    } else if m10 == 1 {
        one
    } else if (2..=4).contains(&m10) {
        few
    } else {
        many
    }
}

pub fn format_duration_spoken_ru(secs: i64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    let mut parts = vec![];
    if h > 0 {
        parts.push(format!("{h} {}", ru_plural(h, "час", "часа", "часов")));
    }
    if m > 0 {
        parts.push(format!("{m} {}", ru_plural(m, "минута", "минуты", "минут")));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} {}", ru_plural(s, "секунда", "секунды", "секунд")));
    }
    parts.join(" ")
}

fn timer_set_reply(secs: i64, label: &str) -> String {
    let span = format_duration_spoken_ru(secs);
    if label.is_empty() {
        format!("Хорошо, {span}, отсчёт пошёл.")
    } else {
        format!("Хорошо, {span} на «{label}», отсчёт пошёл.")
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() || c == ':' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn ru_num(w: &str) -> Option<i64> {
    if let Ok(n) = w.parse::<i64>() {
        return Some(n);
    }
    match w {
        "ноль" => Some(0),
        "один" | "одна" | "одну" => Some(1),
        "два" | "две" => Some(2),
        "три" => Some(3),
        "четыре" => Some(4),
        "пять" => Some(5),
        "шесть" => Some(6),
        "семь" => Some(7),
        "восемь" => Some(8),
        "девять" => Some(9),
        "десять" => Some(10),
        "одиннадцать" => Some(11),
        "двенадцать" => Some(12),
        "тринадцать" => Some(13),
        "четырнадцать" => Some(14),
        "пятнадцать" => Some(15),
        "шестнадцать" => Some(16),
        "семнадцать" => Some(17),
        "восемнадцать" => Some(18),
        "девятнадцать" => Some(19),
        "двадцать" => Some(20),
        "тридцать" => Some(30),
        "сорок" => Some(40),
        "пятьдесят" => Some(50),
        _ => None,
    }
}

fn consume_ru_num(words: &[&str]) -> Option<(i64, usize)> {
    let a = ru_num(words.first()?)?;
    if (20..=50).contains(&a) && a % 10 == 0
        && let Some(b) = words.get(1).and_then(|w| ru_num(w)).filter(|b| (1..=9).contains(b))
    {
        return Some((a + b, 2));
    }
    Some((a, 1))
}

fn parse_duration_slice(words: &[&str]) -> Option<(i64, usize)> {
    let mut i = 0;
    let mut total = 0i64;
    let mut matched_any = false;
    while i < words.len() {
        let w = words[i];
        if w == "полчаса" || w == "пол часа" {
            total += 1800;
            i += 1;
            matched_any = true;
            continue;
        }
        if w == "полминуты" {
            total += 30;
            i += 1;
            matched_any = true;
            continue;
        }
        if w.starts_with("полтор") && i + 1 < words.len() {
            let u = words[i + 1];
            let mul = if u.starts_with("час") { 3600 } else if u.starts_with("минут") { 60 } else { 0 };
            if mul > 0 {
                total += mul + mul / 2;
                i += 2;
                matched_any = true;
                continue;
            }
        }
        if w.starts_with("час") {
            total += 3600;
            i += 1;
            matched_any = true;
            continue;
        }
        if w.starts_with("минут") {
            total += 60;
            i += 1;
            matched_any = true;
            continue;
        }
        if let Some((n, used)) = consume_ru_num(&words[i..])
            && i + used < words.len()
        {
            let u = words[i + used];
            let mul = if u.starts_with("час") {
                Some(3600)
            } else if u.starts_with("минут") {
                Some(60)
            } else if u.starts_with("секунд") {
                Some(1)
            } else {
                None
            };
            if let Some(m) = mul {
                total += n * m;
                i += used + 1;
                matched_any = true;
                continue;
            }
        }
        break;
    }
    matched_any.then_some((total, i))
}

fn parse_clock_slice(words: &[&str]) -> Option<(u8, u8, usize)> {
    if words.is_empty() {
        return None;
    }
    if let Some((h, m)) = parse_hhmm(words[0]) {
        let mut used = 1;
        let mut hour = h;
        if let Some(daypart) = words.get(1).copied() {
            if matches!(daypart, "вечера" | "дня") && (1..=11).contains(&hour) {
                hour += 12;
                used = 2;
            } else if daypart == "ночи" && hour == 12 {
                hour = 0;
                used = 2;
            } else if daypart == "утра" {
                used = 2;
            }
        }
        return Some((hour, m, used));
    }
    let (mut h, mut used) = consume_ru_num(words)?;
    let mut m = 0i64;
    if words.get(used).is_some_and(|w| w.starts_with("час")) {
        used += 1;
    }
    if let Some((m_val, m_used)) = consume_ru_num(&words[used..]) {
        if !words.get(used).is_some_and(|w| matches!(*w, "утра" | "дня" | "вечера" | "ночи")) {
            m = m_val;
            used += m_used;
            if words.get(used).is_some_and(|w| w.starts_with("минут")) {
                used += 1;
            }
        }
    }
    if let Some(daypart) = words.get(used).copied() {
        if matches!(daypart, "вечера" | "дня") && (1..=11).contains(&h) {
            h += 12;
            used += 1;
        } else if daypart == "ночи" && h == 12 {
            h = 0;
            used += 1;
        } else if daypart == "утра" {
            used += 1;
        }
    }
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h as u8, m as u8, used))
}

/// Возвращает `true`, если во фразе просят именно разбудить / поставить будильник, а не таймер.
pub fn wants_alarm_not_timer(text: &str) -> bool {
    let n = norm(text);
    let asks_wake = n.contains("разбуд") || n.contains("будильник");
    let asks_timer = n.contains("таймер") || n.contains("засек");
    asks_wake && !asks_timer
}

pub fn parse_voice_command(text: &str, now: &jiff::Zoned) -> Option<TimerCmd> {
    let raw = norm(text);
    let mut words: Vec<&str> = raw.split_whitespace().collect();
    while words
        .first()
        .is_some_and(|w| matches!(*w, "эй" | "слушай" | "так" | "ну" | "джарвис" | "jarvis" | "алиса" | "пожалуйста"))
    {
        words.remove(0);
    }
    while words.last().is_some_and(|w| *w == "пожалуйста") {
        words.pop();
    }
    if words.is_empty() {
        return None;
    }
    let clean = words.join(" ");

    if ["хватит звенеть", "отключи сигнал", "выключи сигнал"]
        .iter()
        .any(|p| clean == *p)
    {
        return Some(TimerCmd::Dismiss);
    }

    // Отмена / удаление
    if ["отмени", "удали", "убери", "сбрось", "останови", "выключи", "отключи"]
        .iter()
        .any(|v| words[0] == *v)
        && ["таймер", "будильник", "напомин"].iter().any(|k| clean.contains(k))
    {
        let kind = if clean.contains("будильник") {
            Some(Kind::Alarm)
        } else if clean.contains("напомин") {
            Some(Kind::Reminder)
        } else {
            Some(Kind::Timer)
        };
        let all = clean.contains("все ") || clean.contains("всех");
        return Some(TimerCmd::Cancel { kind, all });
    }

    // Статус / список
    if ["сколько осталось", "какие", "когда будильник", "список таймер", "список будильник", "есть ли таймер"]
        .iter()
        .any(|p| clean.starts_with(p))
        && ["таймер", "будильник", "напомин"].iter().any(|k| clean.contains(k))
    {
        let kind = if clean.contains("будильник") {
            Some(Kind::Alarm)
        } else if clean.contains("напомин") {
            Some(Kind::Reminder)
        } else if clean.contains("таймер") {
            Some(Kind::Timer)
        } else {
            None
        };
        return Some(TimerCmd::List { kind });
    }

    // Таймер: "поставь таймер на ...", "засеки ...", "таймер на ..."
    if clean.contains("таймер") || clean.starts_with("засеки") {
        let idx = words.iter().position(|w| matches!(*w, "на" | "через") || parse_duration_slice(&[*w]).is_some())?;
        let start = if matches!(words[idx], "на" | "через") { idx + 1 } else { idx };
        let (secs, used) = parse_duration_slice(&words[start..])?;
        let label = words[start + used..].join(" ");
        return Some(TimerCmd::SetTimer { secs, label });
    }

    // Будильник: "разбуди ...", "поставь будильник на ..."
    if clean.contains("будильник") || words.iter().any(|w| matches!(*w, "разбуди" | "разбудить")) {
        let repeat_days = if clean.contains("по будням") || clean.contains("в будни") {
            vec![0, 1, 2, 3, 4]
        } else if clean.contains("по выходным") || clean.contains("в выходные") {
            vec![5, 6]
        } else if clean.contains("каждый день") || clean.contains("ежедневно") {
            vec![0, 1, 2, 3, 4, 5, 6]
        } else {
            vec![]
        };
        if let Some(pos) = words.iter().position(|w| matches!(*w, "через" | "спустя")) {
            let (secs, used) = parse_duration_slice(&words[pos + 1..])?;
            let target = (now.timestamp() + jiff::Span::new().seconds(secs)).to_zoned(now.time_zone().clone());
            let label = words[pos + 1 + used..].join(" ");
            return Some(TimerCmd::SetAlarm {
                hour: target.hour() as u8,
                minute: target.minute() as u8,
                repeat_days,
                label,
            });
        }
        let pos = words.iter().position(|w| matches!(*w, "на" | "в" | "к"))?;
        let (hour, minute, _) = parse_clock_slice(&words[pos + 1..])?;
        return Some(TimerCmd::SetAlarm { hour, minute, repeat_days, label: String::new() });
    }

    // Напоминание: "напомни через ..." / "напомни в ..."
    if clean.starts_with("напомни") {
        if let Some(pos) = words.iter().position(|w| matches!(*w, "через" | "спустя")) {
            let (secs, used) = parse_duration_slice(&words[pos + 1..])?;
            let label = words[pos + 1 + used..].join(" ");
            return Some(TimerCmd::SetReminder {
                fire_at: now.timestamp().as_second() + secs,
                label,
            });
        }
        if let Some(pos) = words.iter().position(|w| matches!(*w, "в" | "на")) {
            let (hour, minute, used) = parse_clock_slice(&words[pos + 1..])?;
            let fire_at = next_clock_fire(now, hour, minute, &[])?;
            let label = words[pos + 1 + used..].join(" ");
            return Some(TimerCmd::SetReminder { fire_at, label });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_now() -> jiff::Zoned {
        "2026-11-28T10:00:00+03:00[Europe/Moscow]".parse().unwrap()
    }

    #[test]
    fn parses_timers_alarms_reminders_and_cancels() {
        let now = test_now();
        assert_eq!(
            parse_voice_command("Джарвис, поставь таймер на 5 минут", &now),
            Some(TimerCmd::SetTimer { secs: 300, label: String::new() })
        );
        assert_eq!(
            parse_voice_command("засеки 1 минуту 30 секунд яйца", &now),
            Some(TimerCmd::SetTimer { secs: 90, label: "яйца".into() })
        );
        assert_eq!(
            parse_voice_command("поставь будильник на 7:30 по будням", &now),
            Some(TimerCmd::SetAlarm { hour: 7, minute: 30, repeat_days: vec![0, 1, 2, 3, 4], label: String::new() })
        );
        assert_eq!(
            parse_voice_command("разбуди меня в восемь вечера", &now),
            Some(TimerCmd::SetAlarm { hour: 20, minute: 0, repeat_days: vec![], label: String::new() })
        );
        assert_eq!(
            parse_voice_command("напомни через 15 минут проверить духовку", &now),
            Some(TimerCmd::SetReminder {
                fire_at: now.timestamp().as_second() + 900,
                label: "проверить духовку".into()
            })
        );
        assert_eq!(
            parse_voice_command("отмени все будильники", &now),
            Some(TimerCmd::Cancel { kind: Some(Kind::Alarm), all: true })
        );
    }

    #[test]
    fn stores_fires_and_dismisses_timers() {
        let p = std::env::temp_dir().join(format!("jarvis-timers-{}.json", rand_hex(6)));
        let t = Timers::open(&p);
        let now = test_now();
        let now_u = now.timestamp().as_second();
        let msg = t.handle_voice("поставь таймер на 10 секунд чай", &now).unwrap();
        assert!(msg.contains("10 сек"));
        assert!(t.check_due(now_u + 5, &now).is_none());
        let fired = t.check_due(now_u + 11, &now).unwrap();
        assert_eq!(fired.label, "чай");
        assert!(t.is_ringing());
        assert!(t.dismiss());
        assert!(!t.is_ringing());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn spoken_timer_replies_use_russian_pluralization() {
        let p = std::env::temp_dir().join(format!("jarvis-timers-spoken-{}.json", rand_hex(6)));
        let t = Timers::open(&p);
        let now = test_now();
        assert_eq!(
            t.handle_voice("поставь таймер на 30 минут", &now).unwrap(),
            "Хорошо, 30 минут, отсчёт пошёл."
        );
        assert_eq!(
            t.handle_voice("поставь таймер на 1 минуту", &now).unwrap(),
            "Хорошо, 1 минута, отсчёт пошёл."
        );
        assert_eq!(
            t.handle_voice("поставь таймер на 2 минуты", &now).unwrap(),
            "Хорошо, 2 минуты, отсчёт пошёл."
        );
        assert_eq!(
            t.handle_voice("поставь таймер на 10 секунд чай", &now).unwrap(),
            "Хорошо, 10 секунд на «чай», отсчёт пошёл."
        );
        assert_eq!(format_duration_spoken_ru(3660), "1 час 1 минута");
        assert_eq!(format_duration_spoken_ru(7500), "2 часа 5 минут");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn alarm_button_only_blocks_voice_and_tool_dismiss_for_alarm_only() {
        let p = std::env::temp_dir().join(format!("jarvis-timers-btn-{}.json", rand_hex(6)));
        let t = Timers::open(&p);
        let now = test_now();
        let now_u = now.timestamp().as_second();

        t.add_alarm(now_u - 1, "Подъём".into(), vec![], DismissMode::Button, DEFAULT_ALARM_FADE_IN_S, true);
        assert!(t.check_due(now_u, &now).is_some());
        assert!(t.ringing_is_alarm());
        assert_eq!(t.ringing_dismiss_mode(), Some(DismissMode::Button));

        assert_eq!(
            t.handle_voice_with("выключи сигнал", &now, DismissMode::Button).as_deref(),
            Some(ALARM_BUTTON_ONLY_REPLY)
        );
        assert!(t.is_ringing());
        assert_eq!(
            t.handle_voice_with("выключи будильник", &now, DismissMode::Button).as_deref(),
            Some(ALARM_BUTTON_ONLY_REPLY)
        );
        assert!(t.is_ringing());
        assert_eq!(
            t.handle_tool_with(&json!({"action": "dismiss"}), &now, DismissMode::Button),
            ALARM_BUTTON_ONLY_REPLY
        );
        assert!(t.is_ringing());
        assert!(t.dismiss());
        assert!(!t.is_ringing());

        // Режим «Только голос»: голос выключает, а кнопка запрещена политикой
        t.add_alarm(now_u - 1, "Голосовой".into(), vec![], DismissMode::Voice, 15, true);
        assert!(t.check_due(now_u, &now).is_some());
        assert_eq!(t.ringing_dismiss_mode(), Some(DismissMode::Voice));
        assert!(DismissMode::Voice.allows_voice());
        assert!(!DismissMode::Voice.allows_button());
        assert_eq!(
            t.handle_voice_with("отключи будильник", &now, DismissMode::Both).as_deref(),
            Some("Сигнал выключен.")
        );
        assert!(!t.is_ringing());

        // Обновление будильника сохраняется на диск
        let added = t.add_alarm(now_u + 3600, "Утро".into(), vec![0, 1], DismissMode::Both, 30, true);
        let updated = t
            .update(&added.id, |it| {
                it.enabled = false;
                it.dismiss_mode = DismissMode::Voice;
                it.fade_in_s = 60;
                Ok(())
            })
            .unwrap();
        assert!(!updated.enabled);
        assert_eq!(updated.dismiss_mode, DismissMode::Voice);
        assert_eq!(updated.fade_in_s, 60);
        let reloaded = Timers::open(&p);
        assert_eq!(reloaded.get(&added.id).unwrap().dismiss_mode, DismissMode::Voice);

        // Обычный таймер продолжает выключаться голосом даже при режиме Button по умолчанию
        t.add(Kind::Timer, now_u - 1, 5, "".into(), vec![]);
        assert!(t.check_due(now_u, &now).is_some());
        assert!(!t.ringing_is_alarm());
        assert_eq!(
            t.handle_voice_with("отключи сигнал", &now, DismissMode::Button).as_deref(),
            Some("Выключил сигнал.")
        );
        assert!(!t.is_ringing());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn alarm_stream_url_persists_and_legacy_json_loads_empty() {
        let now = jiff::Timestamp::from_second(1_770_000_000)
            .unwrap()
            .to_zoned(jiff::tz::TimeZone::UTC);
        let now_u = now.timestamp().as_second();
        let p = std::env::temp_dir().join(format!("jarvis-timers-stream-{}.json", rand_hex(6)));
        std::fs::write(
            &p,
            r#"[{"id":"legacy1","kind":"alarm","fire_at":1770003600,"duration_s":0,"label":"Старый","repeat_days":[],"enabled":true,"dismiss_mode":"both","fade_in_s":30}]"#,
        )
        .unwrap();

        let t = Timers::open(&p);
        let legacy = t.get("legacy1").unwrap();
        assert_eq!(legacy.stream_url, "");

        let added = t.add_alarm_with_stream(
            now_u + 7200,
            "Бодрое утро".into(),
            vec![0, 1],
            DismissMode::Button,
            45,
            true,
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        );
        assert_eq!(added.stream_url, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");

        let reloaded = Timers::open(&p);
        assert_eq!(
            reloaded.get(&added.id).unwrap().stream_url,
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        assert_eq!(reloaded.get("legacy1").unwrap().stream_url, "");
        assert_eq!(reloaded.get("legacy1").unwrap().volume, DEFAULT_ALARM_VOLUME);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn alarm_volume_defaults_clamps_and_persists() {
        let p = std::env::temp_dir().join(format!("jarvis-timers-vol-{}.json", rand_hex(6)));
        std::fs::write(
            &p,
            r#"[
              {"id":"leg","kind":"alarm","fire_at":1770003600,"duration_s":0,"label":"Старый","repeat_days":[],"enabled":true,"dismiss_mode":"both","fade_in_s":30},
              {"id":"low","kind":"alarm","fire_at":1770007200,"duration_s":0,"label":"Тихий","repeat_days":[],"enabled":true,"dismiss_mode":"both","fade_in_s":30,"volume":0},
              {"id":"high","kind":"alarm","fire_at":1770010800,"duration_s":0,"label":"Громкий","repeat_days":[],"enabled":true,"dismiss_mode":"both","fade_in_s":30,"volume":99}
            ]"#,
        )
        .unwrap();
        let t = Timers::open(&p);
        assert_eq!(t.get("leg").unwrap().volume, DEFAULT_ALARM_VOLUME);
        assert_eq!(t.get("leg").unwrap().effective_volume(), 10);
        assert_eq!(t.get("low").unwrap().volume, 1);
        assert_eq!(t.get("low").unwrap().effective_volume(), 1);
        assert_eq!(t.get("high").unwrap().volume, 10);
        assert_eq!(t.get("high").unwrap().effective_volume(), 10);

        let now = test_now();
        t.handle_tool_with(&json!({"action": "set_alarm", "time": "07:15", "volume": 7}), &now, DismissMode::Both);
        t.handle_tool_with(&json!({"action": "set_alarm", "time": "08:00"}), &now, DismissMode::Both);
        let items = t.list();
        assert!(items.iter().any(|it| it.kind == Kind::Alarm && it.volume == 7));
        assert!(items.iter().any(|it| it.kind == Kind::Alarm && it.id.len() == 8 && it.volume == 10));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn relative_wakeup_sets_alarm_instead_of_timer() {
        let now_1300: jiff::Zoned = "2026-12-10T13:00:00+03:00[Europe/Moscow]".parse().unwrap();
        let now_u = now_1300.timestamp().as_second();

        assert_eq!(
            parse_voice_command("Jarvis, разбуди меня через 10 часов.", &now_1300),
            Some(TimerCmd::SetAlarm {
                hour: 23,
                minute: 0,
                repeat_days: vec![],
                label: String::new(),
            })
        );
        assert_eq!(
            parse_voice_command("можешь разбудить меня через 2 часа 30 минут", &now_1300),
            Some(TimerCmd::SetAlarm {
                hour: 15,
                minute: 30,
                repeat_days: vec![],
                label: String::new(),
            })
        );

        assert!(wants_alarm_not_timer("Jarvis, разбуди меня через 10 часов."));
        assert!(!wants_alarm_not_timer("поставь таймер на 10 часов"));

        let p = std::env::temp_dir().join(format!("jarvis-timers-relalarm-{}.json", rand_hex(6)));
        let t = Timers::open(&p);
        let reply = t.handle_tool_with(
            &json!({"action": "set_alarm", "hours": 10}),
            &now_1300,
            DismissMode::Both,
        );
        assert_eq!(reply, "Будильник поставлен на 23:00.");
        let items = t.list();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, Kind::Alarm);
        assert_eq!(items[0].fire_at, now_u + 36_000);
        let _ = std::fs::remove_file(&p);
    }
}
