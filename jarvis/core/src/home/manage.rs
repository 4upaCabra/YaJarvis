//! Сценарии Джарвиса голосом: список, отключить, включить и удалить без модели
//! (удаление — с повтором фразы), создать — инструментом speaker_scenario.
//! Ворота, гаражи и замки в голосовые сценарии не попадают.

use super::{Home, scenarios::Scenario, voice::Reply, voice::stem};
use crate::fastcmd::{norm_text, strip_lead};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const LIMIT: usize = 50;
const CONFIRM_FOR: Duration = Duration::from_secs(90);
pub const DANGEROUS_REPLY: &str = "Ворота, гаражи и замки в голосовые сценарии не добавляю.";

/// Что ждёт повторного «удали сценарий …».
static PENDING: Mutex<Option<(String, Instant)>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Enable,
    Disable,
    Delete,
}

#[derive(Debug, PartialEq)]
enum Ask {
    List,
    Change(Op, String),
}

fn parse(text: &str) -> Option<Ask> {
    let said = strip_lead(&norm_text(text));
    let words: Vec<&str> = said.split_whitespace().filter(|w| *w != "пожалуйста").collect();
    let first = *words.first()?;
    let noun = words.iter().position(|w| w.starts_with("сценари"))?;
    let about_speaker = |w: &str| matches!(w, "на" | "колонке" | "колонки" | "у" | "тебя" | "есть" | "мои" | "меня" | "все");
    if matches!(first, "какие" | "перечисли" | "список" | "назови" | "покажи") {
        let plain = words.iter().enumerate().all(|(i, w)| i == 0 || i == noun || about_speaker(w));
        return plain.then_some(Ask::List);
    }
    let op = match first {
        "отключи" | "отключить" | "выключи" | "выключить" | "выруби" | "деактивируй" => Op::Disable,
        "включи" | "включить" | "активируй" => Op::Enable,
        "удали" | "удалить" | "сотри" => Op::Delete,
        _ => return None,
    };
    // Между глаголом и словом «сценарий» — только «обратно», «снова», «мой».
    if words[1..noun].iter().any(|w| !matches!(*w, "обратно" | "снова" | "опять" | "мой" | "этот")) {
        return None;
    }
    let mut name = &words[noun + 1..];
    while let [rest @ .., "обратно" | "снова" | "опять"] = name {
        name = rest;
    }
    if let [rest @ .., "на", "колонке"] = name {
        name = rest;
    }
    (!name.is_empty()).then(|| Ask::Change(op, name.join(" ")))
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (norm_text(a), norm_text(b));
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split_whitespace().collect(), b.split_whitespace().collect());
    !a.is_empty() && a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| {
        x == y || (x.chars().count() >= 4 && y.starts_with(&stem(x)) && x.starts_with(&stem(y)))
    })
}

/// Один сценарий по названию или фразе; None — такого нет или их несколько.
fn find(list: &[Scenario], name: &str) -> Option<Scenario> {
    let by_id: Vec<&Scenario> = list.iter().filter(|s| s.id == name).collect();
    let by_name: Vec<&Scenario> = list.iter().filter(|s| same(&s.name, name)).collect();
    let by_phrase: Vec<&Scenario> = list
        .iter()
        .filter(|s| s.triggers.iter().any(|t| matches!(t, super::scenarios::Trigger::Phrase { phrases } if phrases.iter().any(|p| same(p, name)))))
        .collect();
    let hits = [by_id, by_name, by_phrase].into_iter().find(|h| !h.is_empty())?;
    match hits.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

fn set_enabled(home: &Home, mut s: Scenario, enabled: bool) -> Result<String, String> {
    s.enabled = enabled;
    let name = home.save_scenario(s)?.name;
    home.push_log(&format!("Сценарий «{name}» {} голосом", if enabled { "включён" } else { "отключён" }));
    Ok(format!("Сценарий «{name}» {}.", if enabled { "включён" } else { "отключён" }))
}

fn listing(list: &[Scenario]) -> String {
    let names: Vec<String> = list
        .iter()
        .map(|s| format!("«{}»{}", s.name, if s.enabled { "" } else { " (отключён)" }))
        .collect();
    format!("Сценарии колонки: {}.", names.join(", "))
}

fn reply(answer: String, ok: bool) -> Reply {
    Reply { answer, ok, silent: false }
}

/// Ответит ли колонка на эту фразу сама (без побочных действий).
pub fn matches(home: &Home, text: &str) -> bool {
    let Some(ask) = parse(text) else { return false };
    let list = home.scenarios();
    match ask {
        Ask::List => !list.is_empty(),
        Ask::Change(op, name) => find(&list, &name).is_some_and(|s| op != Op::Enable || !s.enabled),
    }
}

/// Быстрая фраза про сценарии. None — это не нам (сценарии другого умного дома, модель).
pub fn voice(home: &Home, text: &str) -> Option<Reply> {
    let ask = parse(text)?;
    let list = home.scenarios();
    if list.is_empty() {
        return None;
    }
    let (op, name) = match ask {
        Ask::List => return Some(reply(listing(&list), true)),
        Ask::Change(op, name) => (op, name),
    };
    let s = find(&list, &name)?;
    let done = |r: Result<String, String>| match r {
        Ok(answer) => reply(answer, true),
        Err(e) => reply(format!("Не получилось: {e}"), false),
    };
    Some(match op {
        // Включённый «включи сценарий …» — это запуск, а не правка: идёт дальше по обычному пути.
        Op::Enable if s.enabled => return None,
        Op::Enable => done(set_enabled(home, s, true)),
        Op::Disable => done(set_enabled(home, s, false)),
        Op::Delete => {
            let mut pending = PENDING.lock().unwrap();
            let confirmed = pending.as_ref().is_some_and(|(id, at)| *id == s.id && at.elapsed() < CONFIRM_FOR);
            if confirmed {
                *pending = None;
                done(home.delete_scenario(&s.id).map(|()| format!("Сценарий «{}» удалён.", s.name)))
            } else {
                *pending = Some((s.id.clone(), Instant::now()));
                reply(format!("Удалить сценарий «{0}» насовсем? Чтобы подтвердить, повторите: удали сценарий {0}.", s.name), true)
            }
        }
    })
}

/// Привод ворот, гаража или замок — по названию устройства или тексту команды.
fn dangerous(home: &Home, text: &str) -> bool {
    let devices = home.devices();
    crate::delayed::dangerous(text) || devices.iter().any(|d| d.id == text && crate::delayed::dangerous(&d.name))
}

fn build(home: &Home, a: &Value) -> Result<Scenario, String> {
    let text = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
    let name = text(&a["name"]);
    if name.is_empty() {
        return Err("Назовите сценарий.".into());
    }
    let mut phrases: Vec<String> = a["phrases"].as_array().map(|v| v.iter().map(text).filter(|p| !p.is_empty()).collect()).unwrap_or_default();
    let time = text(&a["time"]);
    if phrases.is_empty() && time.is_empty() {
        phrases.push(name.clone());
    }
    let mut triggers = vec![];
    if !phrases.is_empty() {
        triggers.push(json!({"type": "phrase", "phrases": phrases}));
    }
    if !time.is_empty() {
        triggers.push(json!({"type": "time", "at": time, "days": a["days"].as_array().cloned().unwrap_or_default()}));
    }
    if phrases.iter().chain([&name]).any(|p| dangerous(home, p)) {
        return Err(DANGEROUS_REPLY.into());
    }
    let mut actions = vec![];
    for step in a["steps"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let command = text(&step["command"]);
        let action = if !command.is_empty() {
            if dangerous(home, &command) {
                return Err(DANGEROUS_REPLY.into());
            }
            json!({"type": "command", "text": command})
        } else if let Some(ids) = step["device_ids"].as_array().filter(|v| !v.is_empty()) {
            let ids: Vec<String> = ids.iter().map(text).collect();
            if ids.iter().any(|id| home.device(id).is_none()) {
                return Err("В сценарии указано неизвестное устройство.".into());
            }
            if ids.iter().any(|id| dangerous(home, id)) {
                return Err(DANGEROUS_REPLY.into());
            }
            let command: serde_json::Map<String, Value> = ["on", "brightness", "color", "temperature_k", "toggle"]
                .iter()
                .filter_map(|k| step.get(*k).filter(|v| !v.is_null()).map(|v| (k.to_string(), v.clone())))
                .collect();
            if command.is_empty() {
                return Err("Для устройств укажите, что сделать.".into());
            }
            json!({"type": "device", "devices": ids, "command": command})
        } else if !text(&step["say"]).is_empty() {
            json!({"type": "say", "text": text(&step["say"])})
        } else if !text(&step["music"]).is_empty() {
            json!({"type": "music", "query": text(&step["music"])})
        } else if !text(&step["music_control"]).is_empty() {
            json!({"type": "music_control", "command": text(&step["music_control"])})
        } else if let Some(level) = step["volume"].as_i64() {
            json!({"type": "volume", "level": level.clamp(0, 10)})
        } else if let Some(seconds) = step["delay_seconds"].as_f64() {
            json!({"type": "delay", "seconds": seconds})
        } else {
            return Err("Не понял один из шагов сценария.".into());
        };
        actions.push(action);
    }
    serde_json::from_value(json!({"name": name, "triggers": triggers, "actions": actions, "reply": text(&a["reply"])}))
        .map_err(|_| "Не понял сценарий.".to_string())
}

/// Инструмент модели speaker_scenario.
pub fn tool(home: &Home, a: &Value) -> String {
    let list = home.scenarios();
    let field = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
    let wanted = || {
        let key = if field("id").is_empty() { field("name") } else { field("id") };
        find(&list, &key).ok_or_else(|| {
            if list.is_empty() { "Сценариев на колонке нет.".to_string() } else { format!("Не нашёл один такой сценарий. {}", listing(&list)) }
        })
    };
    let result = match field("action").as_str() {
        "list" => Ok(if list.is_empty() { "Сценариев на колонке нет.".into() } else { listing(&list) }),
        "enable" => wanted().and_then(|s| set_enabled(home, s, true)),
        "disable" => wanted().and_then(|s| set_enabled(home, s, false)),
        "delete" => wanted().map(|s| {
            format!("Ничего не удалено. Чтобы удалить, хозяин должен сам сказать «удали сценарий {}» (колонка переспросит) или удалить в панели.", s.name)
        }),
        "create" => build(home, a).and_then(|s| {
            if list.len() >= LIMIT {
                Err("Сценариев уже слишком много.".into())
            } else if list.iter().any(|x| same(&x.name, &s.name)) {
                Err(format!("Сценарий «{}» уже есть.", s.name))
            } else {
                let name = home.save_scenario(s)?.name;
                home.push_log(&format!("Сценарий «{name}» создан голосом"));
                Ok(format!("Сценарий «{name}» сохранён и включён."))
            }
        }),
        _ => Err("Укажи action: list, create, enable, disable или delete.".into()),
    };
    result.unwrap_or_else(|e| e)
}

pub fn tool_def() -> Value {
    json!({
        "type": "function",
        "name": "speaker_scenario",
        "description": "Свои сценарии колонки: создать, включить, отключить, перечислить. Запуск — по фразе или по времени каждый день (не разовый: для разового «через 10 минут» есть delayed_action). Ворота, гаражи и замки нельзя.",
        "parameters": {"type": "object", "additionalProperties": false, "properties": {
            "action": {"type": "string", "enum": ["list", "create", "enable", "disable", "delete"]},
            "id": {"type": "string", "description": "id существующего сценария"},
            "name": {"type": "string", "description": "название"},
            "phrases": {"type": "array", "items": {"type": "string"}, "description": "фразы запуска; без них и без time фразой будет название"},
            "time": {"type": "string", "description": "запуск по времени, ЧЧ:ММ"},
            "days": {"type": "array", "items": {"type": "integer"}, "description": "дни недели 1–7 (пн–вс); пусто — каждый день"},
            "steps": {"type": "array", "description": "действия по порядку, в каждом шаге одно", "items": {"type": "object", "properties": {
                "command": {"type": "string", "description": "команда умному дому, как её сказали бы голосом: «выключи свет в спальне», «задерни шторы»"},
                "device_ids": {"type": "array", "items": {"type": "string"}, "description": "устройства умного дома Джарвиса"},
                "on": {"type": "boolean"},
                "brightness": {"type": "integer"},
                "say": {"type": "string"},
                "music": {"type": "string", "description": "что включить"},
                "music_control": {"type": "string", "description": "стоп, пауза, дальше"},
                "volume": {"type": "integer", "description": "0–10"},
                "delay_seconds": {"type": "number", "description": "пауза перед следующим шагом, до 3600"}
            }}},
            "reply": {"type": "string", "description": "что сказать после запуска голосом"}
        }, "required": ["action"]}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scenario_phrases() {
        let change = |op, name: &str| Some(Ask::Change(op, name.into()));
        assert_eq!(parse("Джарвис, отключи сценарий доброе утро"), change(Op::Disable, "доброе утро"));
        assert_eq!(parse("выключи сценарий ночь на колонке"), change(Op::Disable, "ночь"));
        assert_eq!(parse("включи обратно сценарий ночь"), change(Op::Enable, "ночь"));
        assert_eq!(parse("удали сценарий доброе утро"), change(Op::Delete, "доброе утро"));
        assert_eq!(parse("какие сценарии на колонке"), Some(Ask::List));
        assert_eq!(parse("перечисли мои сценарии"), Some(Ask::List));
        for said in ["выключи свет", "удали будильник", "как удалить сценарий", "отключи свет по сценарию ночь",
            "какие сценарии фильмов бывают", "удали сценарий", "сценарий ночь"] {
            assert_eq!(parse(said), None, "{said}");
        }
    }

    #[test]
    fn create_disable_delete_and_refuse_gates() {
        let dir = std::env::temp_dir().join(format!("jarvis-manage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let home = Home::open(dir.clone());
        assert!(voice(&home, "какие сценарии на колонке").is_none(), "без своих сценариев отвечают другие");

        let made = tool(&home, &json!({"action": "create", "name": "Кино", "steps": [
            {"command": "выключи свет"}, {"command": "задерни шторы"}, {"volume": 14}]}));
        assert_eq!(made, "Сценарий «Кино» сохранён и включён.");
        assert_eq!(home.phrases(), ["Кино"]);
        assert!(tool(&home, &json!({"action": "create", "name": "кино", "steps": [{"say": "а"}]})).contains("уже есть"));
        for bad in [
            json!({"action": "create", "name": "Приезд", "steps": [{"command": "открой ворота"}]}),
            json!({"action": "create", "name": "Приезд", "steps": [{"command": "открой гараж"}]}),
            json!({"action": "create", "name": "Открой замок", "steps": [{"say": "а"}]}),
        ] {
            assert_eq!(tool(&home, &bad), DANGEROUS_REPLY, "{bad}");
        }
        assert!(tool(&home, &json!({"action": "create", "name": "Пусто", "steps": []})).contains("действие"));
        assert_eq!(home.scenarios().len(), 1);

        assert!(voice(&home, "включи сценарий кино").is_none(), "включённый сценарий запускается обычным путём");
        assert_eq!(voice(&home, "отключи сценарий кино").unwrap().answer, "Сценарий «Кино» отключён.");
        assert!(!home.scenarios()[0].enabled);
        assert_eq!(voice(&home, "какие сценарии на колонке").unwrap().answer, "Сценарии колонки: «Кино» (отключён).");
        assert_eq!(voice(&home, "включи сценарий кино").unwrap().answer, "Сценарий «Кино» включён.");
        assert!(voice(&home, "отключи сценарий отпуск").is_none());
        assert!(matches(&home, "отключи сценарий кино") && !matches(&home, "включи сценарий кино"));
        assert!(!matches(&home, "отключи сценарий отпуск") && !matches(&home, "выключи свет"));

        assert!(tool(&home, &json!({"action": "delete", "name": "Кино"})).starts_with("Ничего не удалено."));
        assert!(voice(&home, "удали сценарий кино").unwrap().answer.starts_with("Удалить сценарий «Кино» насовсем?"));
        assert_eq!(home.scenarios().len(), 1);
        assert_eq!(voice(&home, "удали сценарий кино").unwrap().answer, "Сценарий «Кино» удалён.");
        assert!(home.scenarios().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
