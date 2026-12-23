//! Голосом без модели: «включи свет в спальне», «яркость на 30», «сделай тёплый свет»,
//! «какая температура в детской», фразы сценариев. И инструмент home_control для модели.

use super::{Device, Home};
use crate::fastcmd::norm_text;
use serde_json::{Value, json};

pub struct Reply {
    pub answer: String,
    pub ok: bool,
    pub silent: bool,
}

pub fn kind_title(k: &str) -> &'static str {
    match k {
        "light" => "свет",
        "socket" => "розетка",
        "switch" => "реле",
        "sensor" => "датчик",
        "button" => "кнопка",
        _ => "устройство",
    }
}

fn num(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{}", v.round() as i64) } else { format!("{v:.1}").replace('.', ",") }
}

pub fn state_brief(d: &Device) -> String {
    let s = &d.state;
    let mut parts = vec![];
    if let Some(on) = s.get("on").and_then(Value::as_bool) {
        parts.push(if on { "включено".to_string() } else { "выключено".to_string() });
        if on && let Some(b) = s.get("brightness").and_then(Value::as_i64) {
            parts.push(format!("яркость {b}%"));
        }
    }
    for (k, unit) in [("temperature", " °C"), ("humidity", " %"), ("pressure", " мм рт. ст."), ("illuminance", " лк"), ("power", " Вт")] {
        if let Some(v) = s.get(k).and_then(Value::as_f64) {
            let label = match k {
                "humidity" => "влажность ",
                "pressure" => "давление ",
                "illuminance" => "освещённость ",
                "power" => "мощность ",
                _ => "",
            };
            parts.push(format!("{label}{}{unit}", num(v)));
        }
    }
    for (k, yes, no) in [("contact_open", "открыто", "закрыто"), ("motion", "есть движение", "движения нет"), ("leak", "ПРОТЕЧКА", "сухо"), ("smoke", "ДЫМ", "дыма нет")] {
        if let Some(v) = s.get(k).and_then(Value::as_bool) {
            parts.push(if v { yes } else { no }.into());
        }
    }
    if let Some(b) = s.get("battery").and_then(Value::as_i64).filter(|b| *b <= 20) {
        parts.push(format!("батарейка {b}%"));
    }
    parts.join(", ")
}

/// Основа слова для сравнения с падежами: «спальня» ~ «спальне», «лампа» ~ «лампу».
pub(super) fn stem(w: &str) -> String {
    let n = w.chars().count();
    let keep = if n >= 6 { n - 2 } else if n >= 4 { n - 1 } else { n };
    w.chars().take(keep).collect()
}

fn words_match(phrase: &str, words: &[&str]) -> bool {
    let p = norm_text(phrase);
    let pw: Vec<&str> = p.split_whitespace().collect();
    !pw.is_empty()
        && pw.iter().all(|x| {
            let s = stem(x);
            words.iter().any(|w| if x.chars().all(|c| c.is_ascii_digit()) { w == x } else { w.starts_with(&s) })
        })
}

fn has(words: &[&str], stems: &[&str]) -> bool {
    words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)))
}

#[derive(Debug, PartialEq)]
enum Ask {
    Do(Value),
    Query,
}

fn number(words: &[&str]) -> Option<f64> {
    words.iter().find_map(|w| w.trim_end_matches('%').parse::<f64>().ok())
}

fn parse_ask(words: &[&str]) -> Option<Ask> {
    // «через 5 минут», «в 7 утра», «завтра» — это таймер или напоминание, не мгновенная команда
    if has(words, &["через", "минут", "секунд", "час", "утра", "вечера", "завтра", "будильн", "таймер", "напомн", "когда"]) {
        return None;
    }
    let mut cmd = serde_json::Map::new();
    let off = has(words, &["выключ", "погас", "отключ", "выруб", "потуш"]);
    let on = !off && has(words, &["включ", "зажг", "зажеч", "вруб"]);
    if off {
        cmd.insert("on".into(), json!(false));
    } else if on {
        cmd.insert("on".into(), json!(true));
    }
    if !off {
        if has(words, &["яркост", "процент"]) || number(words).is_some() {
            let v = if has(words, &["максим", "полную"]) {
                Some(100.0)
            } else if has(words, &["миним"]) {
                Some(5.0)
            } else if has(words, &["половин"]) {
                Some(50.0)
            } else {
                number(words)
            };
            if let Some(v) = v {
                cmd.insert("brightness".into(), json!(v.clamp(1.0, 100.0)));
            }
        }
        if has(words, &["ярче", "прибав"]) {
            cmd.insert("brightness_step".into(), json!(25));
        }
        if has(words, &["темнее", "тусклее", "приглуш", "убав"]) {
            cmd.insert("brightness_step".into(), json!(-25));
        }
        const COLORS: &[(&str, &str)] = &[
            ("красн", "#FF0000"),
            ("зелен", "#00FF00"),
            ("син", "#0000FF"),
            ("голуб", "#00BFFF"),
            ("желт", "#FFD000"),
            ("оранж", "#FF7A00"),
            ("фиолет", "#8B00FF"),
            ("розов", "#FF4D9A"),
            ("бирюз", "#00E5C0"),
        ];
        if let Some((_, hex)) = COLORS.iter().find(|(s, _)| has(words, &[s])) {
            cmd.insert("color".into(), json!(hex));
        }
        const TEMPS: &[(&str, i64)] = &[("тепл", 2700), ("тёпл", 2700), ("нейтрал", 4000), ("бел", 4000), ("дневн", 5000), ("холодн", 6500)];
        if !cmd.contains_key("color")
            && let Some((_, k)) = TEMPS.iter().find(|(s, _)| has(words, &[s]))
        {
            cmd.insert("temperature_k".into(), json!(k));
        }
    }
    if !cmd.is_empty() {
        return Some(Ask::Do(Value::Object(cmd)));
    }
    let asks = has(words, &["какая", "какой", "какое", "сколько", "открыт", "закрыт", "есть"]);
    let about = has(words, &["температур", "градус", "влажн", "давлен", "открыт", "закрыт", "движен", "протеч", "заряд", "батаре", "жарко", "холодно"]);
    (asks && about).then_some(Ask::Query)
}

const LIGHT: &[&str] = &["свет", "ламп", "люстр", "лент", "подсвет", "торшер", "бра", "светильн", "ночник"];
const SOCKET: &[&str] = &["розетк"];
const RELAY: &[&str] = &["реле", "выключател"];

fn targets(home: &Home, words: &[&str], speaker_room: &str, for_query: bool) -> Vec<Device> {
    let all = home.devices();
    let usable = |d: &&Device| if for_query { d.kind == "sensor" || !d.state.is_empty() } else { matches!(d.kind.as_str(), "light" | "socket" | "switch" | "other") };
    // по имени: «торшер», «гирлянда», «лампа 2»
    let mut named: Vec<&Device> = all.iter().filter(usable).filter(|d| words_match(&d.name, words)).collect();
    if !named.is_empty() {
        let longest = named.iter().map(|d| d.name.split_whitespace().count()).max().unwrap_or(0);
        named.retain(|d| d.name.split_whitespace().count() == longest);
        let rooms: Vec<&str> = named.iter().map(|d| d.room.as_str()).filter(|r| !r.is_empty()).collect();
        if rooms.len() > 1 && let Some(r) = rooms.iter().find(|r| words_match(r, words)) {
            let r = r.to_string();
            named.retain(|d| d.room == r);
        }
        return named.into_iter().cloned().collect();
    }
    let everywhere = has(words, &["весь", "все", "всё", "везде", "всем", "всех"]);
    let category: Option<&[&str]> = if has(words, LIGHT) {
        Some(&["light"])
    } else if has(words, SOCKET) {
        Some(&["socket"])
    } else if has(words, RELAY) {
        Some(&["switch"])
    } else if for_query {
        Some(&["sensor"])
    } else {
        None
    };
    let Some(kinds) = category else { return vec![] };
    let mut pool: Vec<&Device> = all.iter().filter(|d| kinds.contains(&d.kind.as_str()) || (for_query && !d.state.is_empty())).collect();
    let mut rooms: Vec<String> = all.iter().map(|d| d.room.clone()).filter(|r| !r.is_empty()).collect();
    rooms.sort();
    rooms.dedup();
    let said_rooms: Vec<&String> = rooms.iter().filter(|r| words_match(r, words)).collect();
    if for_query && said_rooms.is_empty() && !has(words, &["дома", "доме", "квартир", "комнат", "датчик"]) {
        // «какая температура» без места — это скорее про погоду
        return vec![];
    }
    if !said_rooms.is_empty() {
        pool.retain(|d| said_rooms.contains(&&d.room));
    } else if !everywhere && !speaker_room.is_empty() && pool.iter().any(|d| d.room == speaker_room) {
        pool.retain(|d| d.room == speaker_room);
    }
    pool.into_iter().cloned().collect()
}

fn run_on(home: &Home, devices: &[Device], cmd: &Value) -> Reply {
    let mut fails = vec![];
    for d in devices {
        let mut c = cmd.clone();
        if let Some(step) = c.get("brightness_step").and_then(Value::as_i64) {
            let cur = d.state.get("brightness").and_then(Value::as_i64).unwrap_or(50);
            c["brightness"] = json!((cur + step).clamp(1, 100));
            c.as_object_mut().unwrap().remove("brightness_step");
        }
        if let Err(e) = home.control(&d.id, &c) {
            fails.push(format!("{} — {e}", d.name));
        }
    }
    if fails.is_empty() {
        Reply { answer: "Готово.".into(), ok: true, silent: true }
    } else if fails.len() == devices.len() {
        Reply { answer: format!("Не получилось: {}.", fails.join("; ")), ok: false, silent: false }
    } else {
        Reply { answer: format!("Часть устройств не ответила: {}.", fails.join("; ")), ok: false, silent: false }
    }
}

fn answer_query(devices: &[Device], words: &[&str]) -> Option<String> {
    let want: &[&str] = if has(words, &["влажн"]) {
        &["humidity"]
    } else if has(words, &["давлен"]) {
        &["pressure"]
    } else if has(words, &["открыт", "закрыт"]) {
        &["contact_open"]
    } else if has(words, &["движен"]) {
        &["motion"]
    } else if has(words, &["протеч"]) {
        &["leak"]
    } else if has(words, &["заряд", "батаре"]) {
        &["battery"]
    } else {
        &["temperature", "humidity"]
    };
    let mut lines = vec![];
    for d in devices {
        let mut bits = vec![];
        for k in want {
            let Some(v) = d.state.get(*k) else { continue };
            bits.push(match *k {
                "temperature" => format!("{} °C", num(v.as_f64()?)),
                "humidity" => format!("влажность {} %", num(v.as_f64()?)),
                "pressure" => format!("{} мм ртутного столба", num(v.as_f64()?)),
                "contact_open" => if v.as_bool()? { "открыто" } else { "закрыто" }.into(),
                "motion" => if v.as_bool()? { "есть движение" } else { "движения нет" }.into(),
                "leak" => if v.as_bool()? { "протечка!" } else { "сухо" }.into(),
                "battery" => format!("заряд {} %", v.as_i64()?),
                _ => continue,
            });
        }
        if !bits.is_empty() {
            let place = if d.room.is_empty() { d.name.clone() } else { format!("{} ({})", d.name, d.room) };
            lines.push(format!("{place}: {}", bits.join(", ")));
        }
    }
    (!lines.is_empty()).then(|| lines.join(". ") + ".")
}

/// Быстрая команда дома без модели. None — это не нам.
pub fn fast(home: &Home, text: &str, speaker_room: &str) -> Option<Reply> {
    if let Some(s) = super::scenarios::phrase_match(&home.scenarios(), text) {
        let name = home.run_scenario(&s.id, "голосом").ok()?;
        log::info!("сценарий «{name}» по фразе");
        return Some(if s.reply.trim().is_empty() {
            Reply { answer: "Готово.".into(), ok: true, silent: true }
        } else {
            Reply { answer: s.reply.clone(), ok: true, silent: false }
        });
    }
    // «отключи сценарий …», «удали сценарий …»
    if let Some(reply) = super::manage::voice(home, text) {
        return Some(reply);
    }
    let n = norm_text(text);
    let words: Vec<&str> = n.split_whitespace().collect();
    match parse_ask(&words)? {
        Ask::Do(cmd) => {
            let list = targets(home, &words, speaker_room, false);
            if list.is_empty() {
                return None;
            }
            Some(run_on(home, &list, &cmd))
        }
        Ask::Query => {
            let list = targets(home, &words, speaker_room, true);
            let answer = answer_query(&list, &words)?;
            Some(Reply { answer, ok: true, silent: false })
        }
    }
}

/// Инструмент модели home_control.
pub fn tool(home: &Home, a: &Value) -> String {
    if let Some(id) = a.get("scenario_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        return match home.run_scenario(id, "по просьбе") {
            Ok(name) => format!("Сценарий «{name}» запущен."),
            Err(e) => format!("Не получилось: {e}."),
        };
    }
    let ids: Vec<String> = a.get("device_ids").and_then(Value::as_array).map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if ids.is_empty() {
        return "Укажи device_ids или scenario_id.".into();
    }
    let mut cmd = serde_json::Map::new();
    for k in ["on", "brightness", "color", "temperature_k", "toggle"] {
        if let Some(v) = a.get(k).filter(|v| !v.is_null()) {
            cmd.insert(k.into(), v.clone());
        }
    }
    if cmd.is_empty() {
        let states: Vec<String> = ids.iter().filter_map(|id| home.device(id)).map(|d| format!("{}: {}", d.name, state_brief(&d))).collect();
        return if states.is_empty() { "Устройства не найдены.".into() } else { states.join("; ") };
    }
    let devices: Vec<Device> = ids.iter().filter_map(|id| home.device(id)).collect();
    if devices.is_empty() {
        return "Устройства не найдены.".into();
    }
    let r = run_on(home, &devices, &Value::Object(cmd));
    if r.ok { "Выполнено. Скажи коротко.".into() } else { r.answer }
}

pub fn tool_def() -> Value {
    json!({
        "type": "function",
        "name": "home_control",
        "description": "Умный дом Джарвиса (свои Zigbee-устройства и сценарии): включить/выключить, яркость, цвет, температура света; узнать состояние датчиков (передай только device_ids); запустить сценарий. Указывай только то, что просили.",
        "parameters": {"type": "object", "additionalProperties": false, "properties": {
            "device_ids": {"type": "array", "items": {"type": "string"}, "description": "id устройств из списка"},
            "on": {"type": "boolean", "description": "true — включить, false — выключить"},
            "brightness": {"type": "integer", "description": "яркость 1–100"},
            "color": {"type": "string", "description": "цвет #RRGGBB"},
            "temperature_k": {"type": "integer", "description": "температура белого: тёплый 2700, нейтральный 4000, холодный 6500"},
            "toggle": {"type": "boolean", "description": "переключить"},
            "scenario_id": {"type": "string", "description": "id сценария, если просили его запустить"}
        }}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        norm_text(s).split_whitespace().map(String::from).collect()
    }

    fn ask(s: &str) -> Option<Ask> {
        let v = w(s);
        let r: Vec<&str> = v.iter().map(String::as_str).collect();
        parse_ask(&r)
    }

    #[test]
    fn parses_commands() {
        assert_eq!(ask("выключи свет"), Some(Ask::Do(json!({"on": false}))));
        assert_eq!(ask("включи свет на 30%"), Some(Ask::Do(json!({"on": true, "brightness": 30.0}))));
        assert_eq!(ask("сделай свет тёплым"), Some(Ask::Do(json!({"temperature_k": 2700}))));
        assert_eq!(ask("включи красный свет"), Some(Ask::Do(json!({"on": true, "color": "#FF0000"}))));
        assert_eq!(ask("какая температура в спальне"), Some(Ask::Query));
        assert_eq!(ask("выключи свет через 5 минут"), None);
        assert_eq!(ask("яркость на максимум"), Some(Ask::Do(json!({"brightness": 100.0}))));
        assert_eq!(ask("расскажи анекдот"), None);
    }

    #[test]
    fn stems_match_cases() {
        let v = w("выключи торшер в спальне");
        let r: Vec<&str> = v.iter().map(String::as_str).collect();
        assert!(words_match("Спальня", &r));
        assert!(words_match("торшер", &r));
        assert!(!words_match("Кухня", &r));
        let v = w("включи лампу 2");
        let r: Vec<&str> = v.iter().map(String::as_str).collect();
        assert!(words_match("Лампа 2", &r));
        assert!(!words_match("Лампа 3", &r));
    }

    #[test]
    fn brief() {
        let mut d = Device::default();
        d.state.insert("temperature".into(), json!(21.5));
        d.state.insert("humidity".into(), json!(40.0));
        assert_eq!(state_brief(&d), "21,5 °C, влажность 40 %");
    }
}
