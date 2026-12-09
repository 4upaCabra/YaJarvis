//! Сценарии Home Assistant, которые Джарвис создаёт голосом: скрипты (последовательность
//! действий, запускается по имени) и автоматизации (сами срабатывают по времени, датчику,
//! солнцу). Сохраняются тем же config API, что и редактор HA, и видны там сразу.
use super::*;
use control::is_blocked_service;
use sha2::{Digest, Sha256};

const MAX_STEPS: usize = 30;
const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

pub(crate) fn valid_config_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty()
        && id.len() <= 100
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Время ЧЧ:ММ или ЧЧ:ММ:СС → ЧЧ:ММ:СС. Знак «-» разрешён для смещений относительно солнца.
fn hms(raw: &str, signed: bool) -> Option<String> {
    let t = raw.trim();
    let (sign, t) = match t.strip_prefix('-') {
        Some(rest) if signed => ("-", rest),
        _ => ("", t),
    };
    let parts: Vec<u32> = t.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (h, m, s) = match parts[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    (h < 24 && m < 60 && s < 60).then(|| format!("{sign}{h:02}:{m:02}:{s:02}"))
}

fn short_hm(hms_str: &str) -> String {
    if hms_str.len() == 8 && hms_str.ends_with(":00") {
        hms_str[..5].to_string()
    } else {
        hms_str.to_string()
    }
}

fn duration_value_to_hms(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return hms(s, false);
    }
    if let Some(secs) = v.as_u64() {
        if secs >= 86_400 {
            return None;
        }
        return Some(format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60));
    }
    let obj = v.as_object()?;
    let mut total: u64 = 0;
    for (key, mult) in [("hours", 3600u64), ("minutes", 60), ("seconds", 1)] {
        if let Some(val) = obj.get(key) {
            total = total.saturating_add(val.as_u64()?.saturating_mul(mult));
        }
    }
    for k in obj.keys() {
        if !matches!(k.as_str(), "hours" | "minutes" | "seconds") {
            return None;
        }
    }
    if obj.is_empty() || total >= 86_400 {
        return None;
    }
    Some(format!("{:02}:{:02}:{:02}", total / 3600, (total % 3600) / 60, total % 60))
}

fn as_list(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(obj @ Value::Object(_)) => vec![obj],
        _ => vec![],
    }
}

fn entity_label(catalog: &[Entity], id: &str) -> String {
    catalog
        .iter()
        .find(|e| e.entity_id == id)
        .map(|e| e.name().to_string())
        .unwrap_or_else(|| id.to_string())
}

fn parse_triggers(cfg: &Value, catalog: &[Entity]) -> (Vec<Value>, bool) {
    let items = as_list(cfg.get("triggers").or_else(|| cfg.get("trigger")));
    let conditions = as_list(cfg.get("conditions").or_else(|| cfg.get("condition")));
    let and_triggers = matching_state_triggers(&conditions);
    if and_triggers.len() >= 2 && items.iter().copied().eq(and_triggers.iter()) {
        return (vec![json!({"kind": "all_states"})], true);
    }
    if items.is_empty() {
        return (vec![], false);
    }
    let mut out = Vec::with_capacity(items.len());
    let mut visual = true;
    for t in items {
        let kind = t["trigger"].as_str().or_else(|| t["platform"].as_str()).unwrap_or("");
        match kind {
            "conversation" => {
                let phrases: Vec<String> = match &t["command"] {
                    Value::String(s) => vec![s.clone()],
                    Value::Array(arr) => arr.iter().filter_map(Value::as_str).map(str::to_string).collect(),
                    _ => vec![],
                };
                if phrases.is_empty() {
                    visual = false;
                    out.push(json!({"kind": "raw", "summary": "Голосовая команда"}));
                } else {
                    out.push(json!({"kind": "phrases", "phrases": phrases}));
                }
            }
            "time" => {
                if let Some(at) = t["at"].as_str().and_then(|s| hms(s, false)) {
                    out.push(json!({"kind": "time", "at": short_hm(&at)}));
                } else {
                    visual = false;
                    out.push(json!({"kind": "raw", "summary": "По расписанию"}));
                }
            }
            "sun" => {
                let ev = t["event"].as_str().unwrap_or("");
                if matches!(ev, "sunset" | "sunrise") {
                    let mut item = json!({"kind": "sun", "event": ev});
                    if let Some(off) = t["offset"].as_str().and_then(|s| hms(s, true)) {
                        item["offset"] = json!(off);
                    }
                    out.push(item);
                } else {
                    visual = false;
                    out.push(json!({"kind": "raw", "summary": "По солнцу"}));
                }
            }
            "state" => {
                let id = t["entity_id"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let simple_to = t.get("to").is_none_or(|v| v.is_null() || v.is_string());
                let simple_from = t.get("from").is_none_or(|v| v.is_null() || v.is_string());
                let extra = ["attribute", "not_to", "not_from"].iter().any(|k| !t[*k].is_null());
                let parsed_for = match t.get("for").filter(|v| !v.is_null()) {
                    None => Ok(None),
                    Some(v) => duration_value_to_hms(v).map(Some).ok_or(()),
                };
                if let (Some(id), true, true, false, Ok(for_hms)) = (id, simple_to, simple_from, extra, parsed_for) {
                    let mut item = json!({"kind": "state", "entity_id": id});
                    if let Some(to) = t["to"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        item["to"] = json!(to);
                    }
                    if let Some(from) = t["from"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        item["from"] = json!(from);
                    }
                    if let Some(f) = for_hms {
                        item["for"] = json!(f);
                    }
                    out.push(item);
                } else {
                    visual = false;
                    let name = match &t["entity_id"] {
                        Value::String(id) => entity_label(catalog, id),
                        Value::Array(arr) => arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|id| entity_label(catalog, id))
                            .collect::<Vec<_>>()
                            .join(", "),
                        _ => "устройство".into(),
                    };
                    out.push(json!({"kind": "raw", "summary": format!("Событие: {name}")}));
                }
            }
            _ => {
                visual = false;
                let summary = match kind {
                    "" => "Сложное условие запуска".to_string(),
                    other => format!("Триггер HA ({other})"),
                };
                out.push(json!({"kind": "raw", "summary": summary}));
            }
        }
    }
    (out, visual)
}

fn matching_state_triggers(conditions: &[&Value]) -> Vec<Value> {
    conditions.iter().filter(|c| c["condition"] == "state" && c["for"].is_null())
        .filter_map(|c| {
            let id = c["entity_id"].as_str()?;
            let state = c["state"].as_str()?;
            Some(json!({"trigger":"state","id":"yajarvis_all_states","entity_id":id,"to":state}))
        })
        .collect()
}

fn parse_conditions(cfg: &Value, catalog: &[Entity]) -> (Vec<Value>, bool) {
    let items = as_list(cfg.get("conditions").or_else(|| cfg.get("condition")));
    let mut out = Vec::with_capacity(items.len());
    let mut visual = true;
    for c in items {
        let kind = c["condition"].as_str().unwrap_or("");
        match kind {
            "time" => {
                let mut recognized = false;
                if let Some(days) = c.get("weekday").and_then(Value::as_array) {
                    let list: Vec<&str> = days.iter().filter_map(Value::as_str).collect();
                    if !list.is_empty() && list.iter().all(|d| WEEKDAYS.contains(d)) {
                        out.push(json!({"kind": "weekdays", "weekdays": list}));
                        recognized = true;
                    }
                }
                let after = c["after"].as_str().and_then(|s| hms(s, false));
                let before = c["before"].as_str().and_then(|s| hms(s, false));
                if after.is_some() || before.is_some() {
                    let mut item = json!({"kind": "time_range"});
                    if let Some(a) = after {
                        item["after"] = json!(short_hm(&a));
                    }
                    if let Some(b) = before {
                        item["before"] = json!(short_hm(&b));
                    }
                    out.push(item);
                    recognized = true;
                }
                if !recognized {
                    visual = false;
                    out.push(json!({"kind": "raw", "summary": "Условие по времени"}));
                }
            }
            "state" => {
                let id = c["entity_id"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let st = c["state"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let extra = ["attribute", "match", "for"].iter().any(|k| !c[*k].is_null());
                if let (Some(id), Some(st), false) = (id, st, extra) {
                    out.push(json!({"kind": "state", "entity_id": id, "state": st}));
                } else {
                    visual = false;
                    let who = c["entity_id"].as_str().map(|id| entity_label(catalog, id)).unwrap_or_else(|| "устройство".into());
                    out.push(json!({"kind": "raw", "summary": format!("Состояние: {who}")}));
                }
            }
            _ => {
                visual = false;
                let summary = if kind.is_empty() {
                    "Условие Home Assistant".to_string()
                } else {
                    format!("Условие HA ({kind})")
                };
                out.push(json!({"kind": "raw", "summary": summary}));
            }
        }
    }
    (out, visual)
}

fn summarize_raw_step(s: &Value, catalog: &[Entity]) -> String {
    if let Some(then_steps) = s.get("then").and_then(Value::as_array) {
        let first_act = then_steps
            .iter()
            .filter_map(|x| x["action"].as_str().or_else(|| x["service"].as_str()))
            .collect::<Vec<_>>();
        if first_act.is_empty() {
            return "Условный блок HA (если → то)".into();
        }
        return format!("Если условие → {}", first_act.join(", "));
    }
    if s.get("choose").is_some() {
        return "Ветвление (choose) в HA".into();
    }
    if s.get("repeat").is_some() {
        return "Повторение действий".into();
    }
    if let Some(svc) = s["action"].as_str().or_else(|| s["service"].as_str()) {
        if let Some(id) = s["target"]["entity_id"].as_str().or_else(|| s["entity_id"].as_str()) {
            return format!("{svc} → {}", entity_label(catalog, id));
        }
        return svc.to_string();
    }
    "Сложное действие Home Assistant".into()
}

fn parse_steps(cfg: &Value, catalog: &[Entity]) -> (Vec<Value>, bool) {
    let items = as_list(cfg.get("actions").or_else(|| cfg.get("action")));
    if items.is_empty() {
        return (vec![], false);
    }
    let mut out = Vec::with_capacity(items.len());
    let mut visual = true;
    for s in items {
        if s["event"] == "yajarvis_sound"
            && let Some(id) = s["event_data"]["sound"].as_str()
            && s.as_object().is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "alias" | "event" | "event_data")))
        {
            let mut cue = json!({"kind": "sound", "sound": id, "volume": s["event_data"]["volume"].as_u64().unwrap_or(100)});
            if s["event_data"]["use_current_volume"] == true { cue["use_current_volume"] = true.into(); }
            out.push(cue);
            continue;
        }
        if !s["delay"].is_null() {
            let only_delay = s.as_object().is_some_and(|o| o.keys().all(|k| k == "delay" || k == "alias"));
            if only_delay && let Some(d) = duration_value_to_hms(&s["delay"]) {
                out.push(json!({"kind": "delay", "delay": d}));
                continue;
            }
            visual = false;
            out.push(json!({"kind": "raw", "summary": "Пауза"}));
            continue;
        }
        if let Some(svc) = s["action"].as_str().or_else(|| s["service"].as_str()) {
            let svc = svc.trim();
            let simple_target = match s.get("target").filter(|v| !v.is_null()) {
                None => true,
                Some(Value::Object(t)) => t.keys().all(|k| k == "entity_id"),
                _ => false,
            };
            let unsupported = ["if", "then", "else", "choose", "repeat", "parallel", "variables", "continue_on_error", "response_variable"]
                .iter()
                .any(|k| !s[*k].is_null())
                || s["enabled"].as_bool() == Some(false);
            let target_id = s["target"].get("entity_id").or_else(|| s.get("entity_id")).cloned();
            let valid_target = match &target_id {
                None | Some(Value::Null) => true,
                Some(Value::String(id)) => !id.trim().is_empty(),
                Some(Value::Array(arr)) => !arr.is_empty() && arr.iter().all(|v| v.as_str().is_some_and(|id| !id.trim().is_empty())),
                _ => false,
            };
            if !unsupported && simple_target && valid_target && valid_entity(svc) {
                let mut item = json!({"kind": "service", "service": svc});
                if let Some(id) = target_id.filter(|v| !v.is_null()) {
                    item["entity_id"] = id;
                }
                if let Some(data) = s.get("data").filter(|v| v.is_object() && !v.as_object().unwrap().is_empty()) {
                    item["data"] = data.clone();
                }
                out.push(item);
                continue;
            }
        }
        visual = false;
        out.push(json!({"kind": "raw", "summary": summarize_raw_step(s, catalog)}));
    }
    (out, visual)
}

/// Ключ конфига: одно имя всегда даёт один и тот же ключ, повтор после потерянного ответа
/// перезапишет ту же запись, а не создаст дубль.
fn config_key(kind: &str, name: &str) -> String {
    let digest = Sha256::digest(format!("{kind}:{}", name.to_lowercase()).as_bytes());
    let hex: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("jarvis_{hex}")
}

fn clean_name(raw: &Value, what: &str) -> Result<String, String> {
    let name = raw.as_str().unwrap_or("").trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(format!("Назови {what} (до 100 символов)."));
    }
    Ok(name.to_string())
}

impl Client {
    fn known_entity<'a>(&self, catalog: &'a [Entity], id: &str, allow_excluded: bool) -> Result<&'a Entity, String> {
        if !valid_entity(id) {
            return Err(format!("Неверный entity_id: {id}"));
        }
        catalog
            .iter()
            .find(|e| e.entity_id == id && (allow_excluded || !self.is_excluded(e)))
            .ok_or_else(|| format!("Устройство не найдено: {id}. Найди его через search."))
    }

    fn entity_ids(&self, catalog: &[Entity], v: &Value, allow_excluded: bool) -> Result<Value, String> {
        match v {
            Value::String(id) => {
                self.known_entity(catalog, id.trim(), allow_excluded)?;
                Ok(json!(id.trim()))
            }
            Value::Array(list) if !list.is_empty() && list.len() <= 32 => {
                let mut ids = Vec::with_capacity(list.len());
                for id in list {
                    let id = id.as_str().unwrap_or("").trim();
                    self.known_entity(catalog, id, allow_excluded)?;
                    ids.push(json!(id));
                }
                Ok(Value::Array(ids))
            }
            _ => Err("entity_id должен быть строкой или списком до 32 устройств.".into()),
        }
    }

    /// Шаг {service, entity_id?, data?} или {delay} → действие HA.
    fn build_steps(&self, catalog: &[Entity], raw: &Value, allow_excluded: bool) -> Result<Vec<Value>, String> {
        let steps = raw
            .as_array()
            .filter(|s| (1..=MAX_STEPS).contains(&s.len()))
            .ok_or(format!("Нужен список steps: от 1 до {MAX_STEPS} действий."))?;
        let mut out = Vec::with_capacity(steps.len());
        for step in steps {
            if let Some(sound) = step.get("sound") {
                let id = sound.as_str().filter(|s| !s.is_empty() && s.len() <= 32
                    && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
                    .ok_or("Неверный сигнал колонки.")?;
                let target = step["sound_target"].as_str().filter(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or("Выберите колонку для сигнала.")?;
                let volume = step["volume"].as_u64().unwrap_or(100).min(100);
                let mut event = json!({"target": target, "sound": id, "volume": volume});
                if step["use_current_volume"] == true { event["use_current_volume"] = true.into(); }
                out.push(json!({"event": "yajarvis_sound", "event_data": event}));
                continue;
            }
            if let Some(delay) = step.get("delay") {
                let d = delay
                    .as_str()
                    .and_then(|d| hms(d, false))
                    .ok_or("Пауза delay — в формате ЧЧ:ММ:СС.")?;
                out.push(json!({"delay": d}));
                continue;
            }
            let service = step["service"].as_str().unwrap_or("").trim();
            let Some((domain, svc)) = service.split_once('.') else {
                return Err("У каждого шага нужен service в формате domain.service или delay.".into());
            };
            if !valid_entity(service) || is_blocked_service(domain, svc) {
                return Err(format!("Сервис {service} в сценарии использовать нельзя."));
            }
            let mut action = json!({"action": service});
            if let Some(ids) = step.get("entity_id").filter(|v| !v.is_null()) {
                action["target"] = json!({"entity_id": self.entity_ids(catalog, ids, allow_excluded)?});
            }
            match step.get("data") {
                None | Some(Value::Null) => {}
                Some(Value::Object(data)) => {
                    if data.contains_key("entity_id") {
                        return Err("entity_id указывай в шаге, а не в data.".into());
                    }
                    if !data.is_empty() {
                        action["data"] = Value::Object(data.clone());
                    }
                }
                Some(_) => return Err("data шага должен быть объектом.".into()),
            }
            out.push(action);
        }
        Ok(out)
    }

    fn build_triggers(&self, catalog: &[Entity], raw: &Value, allow_excluded: bool) -> Result<Vec<Value>, String> {
        let list = raw
            .as_array()
            .filter(|t| (1..=8).contains(&t.len()))
            .ok_or("Нужен список triggers: от 1 до 8 условий запуска.")?;
        let mut out = Vec::with_capacity(list.len());
        for t in list {
            if let Some(at) = t.get("time") {
                let at = at.as_str().and_then(|s| hms(s, false)).ok_or("time — в формате ЧЧ:ММ.")?;
                out.push(json!({"trigger": "time", "at": at}));
            } else if let Some(event) = t.get("sun") {
                let event = event.as_str().unwrap_or("");
                if !matches!(event, "sunset" | "sunrise") {
                    return Err("sun — sunset или sunrise.".into());
                }
                let mut trig = json!({"trigger": "sun", "event": event});
                if let Some(offset) = t["offset"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    trig["offset"] = json!(hms(offset, true).ok_or("offset — в формате ЧЧ:ММ:СС, можно с минусом.")?);
                }
                out.push(trig);
            } else if let Some(list) = t.get("phrases") {
                // фраза-активатор: HA запустит сценарий по предложению, Джарвис — через Vosk
                let phrases: Vec<String> = list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty() && p.chars().count() <= 100 && !p.chars().any(char::is_control))
                    .collect();
                if phrases.is_empty() || phrases.len() > 10 {
                    return Err("phrases — от 1 до 10 фраз-активаторов (до 100 символов).".into());
                }
                out.push(json!({"trigger": "conversation", "command": phrases}));
            } else if let Some(id) = t["entity_id"].as_str() {
                self.known_entity(catalog, id.trim(), allow_excluded)?;
                let mut trig = json!({"trigger": "state", "entity_id": id.trim()});
                for key in ["to", "from"] {
                    if let Some(v) = t[key].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        trig[key] = json!(v);
                    }
                }
                if let Some(f) = t["for"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    trig["for"] = json!(hms(f, false).ok_or("for — в формате ЧЧ:ММ:СС.")?);
                }
                out.push(trig);
            } else {
                return Err("Условие запуска: time, sun, phrases или entity_id (с to/from).".into());
            }
        }
        Ok(out)
    }

    fn build_conditions(&self, catalog: &[Entity], raw: &Value, allow_excluded: bool) -> Result<Vec<Value>, String> {
        let Some(list) = raw.as_array() else {
            return if raw.is_null() { Ok(vec![]) } else { Err("conditions — список.".into()) };
        };
        if list.len() > 8 {
            return Err("Не больше 8 дополнительных условий.".into());
        }
        let mut out = Vec::with_capacity(list.len());
        for c in list {
            if let Some(days) = c.get("weekdays") {
                let days: Vec<&str> = days.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                if days.is_empty() || days.iter().any(|d| !WEEKDAYS.contains(d)) {
                    return Err("weekdays — список из mon, tue, wed, thu, fri, sat, sun.".into());
                }
                out.push(json!({"condition": "time", "weekday": days}));
            } else if c.get("after").is_some() || c.get("before").is_some() {
                let mut cond = json!({"condition": "time"});
                for key in ["after", "before"] {
                    if let Some(v) = c[key].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        cond[key] = json!(hms(v, false).ok_or("after/before — в формате ЧЧ:ММ.")?);
                    }
                }
                if cond.get("after").is_none() && cond.get("before").is_none() {
                    return Err("Укажи время after или before.".into());
                }
                out.push(cond);
            } else if let Some(id) = c["entity_id"].as_str() {
                self.known_entity(catalog, id.trim(), allow_excluded)?;
                let state = c["state"].as_str().map(str::trim).filter(|s| !s.is_empty())
                    .ok_or("У условия по устройству нужен state.")?;
                out.push(json!({"condition": "state", "entity_id": id.trim(), "state": state}));
            } else {
                return Err("Условие: weekdays, after/before или entity_id со state.".into());
            }
        }
        Ok(out)
    }

    async fn save_config(&self, kind: &str, key: &str, body: Value) -> Result<(), String> {
        let stored = (kind == "automation").then(|| body.clone());
        let result = self
            .request(reqwest::Method::POST, &format!("config/{kind}/config/{key}"), Some(body))
            .await
            .map_err(|e| {
                if e == "Home Assistant ответил 403" {
                    "Чтобы создавать сценарии, нужен токен администратора Home Assistant.".to_string()
                } else {
                    e
                }
            })?;
        if result["result"] != "ok" {
            return Err("Home Assistant не подтвердил сохранение.".into());
        }
        if let Some(config) = stored {
            self.local.update(|entries| {
                let mut entity = entries.get(key).map(|rule| rule.entity.clone()).unwrap_or_else(|| Entity {
                    entity_id: format!("automation.{key}"),
                    state: "on".into(),
                    ..Default::default()
                });
                entity.attributes = json!({"id": key, "friendly_name": config["alias"]});
                entries.insert(key.into(), local::LocalRule { entity, config });
            })?;
        }
        {
            let mut cache = self.cache.lock().unwrap();
            cache.fetched = None;
            if kind == "automation" {
                cache.phrases = None;
                cache.automation_configs.remove(key);
            }
        }
        Ok(())
    }

    fn name_taken(catalog: &[Entity], domain: &str, name: &str, key: &str) -> bool {
        catalog.iter().any(|e| {
            e.domain() == domain
                && e.entity_id != format!("{domain}.{key}")
                && e.attributes["id"].as_str() != Some(key)
                && norm(e.name()) == norm(name)
        })
    }

    /// Скрипт: запускается по имени голосом, из панели или из другой автоматизации.
    pub(crate) async fn create_script(&self, args: &Value) -> Result<String, String> {
        let name = clean_name(&args["name"], "скрипт")?;
        let catalog = self.catalog(true).await?;
        let key = config_key("script", &name);
        if Self::name_taken(&catalog, "script", &name, &key) {
            return Err(format!("Скрипт «{name}» уже есть в Home Assistant."));
        }
        let sequence = self.build_steps(&catalog, &args["steps"], false)?;
        let count = sequence.len();
        self.save_config(
            "script",
            &key,
            json!({"alias": name, "description": "Создано Джарвисом", "mode": "single", "sequence": sequence}),
        )
        .await?;
        Ok(format!("Скрипт «{name}» сохранён в Home Assistant ({count} шагов). Запуск: script.{key}."))
    }

    /// Автоматизация: HA сам запускает её по времени, солнцу или изменению устройства.
    pub(crate) async fn create_automation(&self, args: &Value) -> Result<String, String> {
        let name = clean_name(&args["name"], "автоматизацию")?;
        let catalog = self.catalog(true).await?;
        let key = config_key("automation", &name);
        if Self::name_taken(&catalog, "automation", &name, &key) {
            return Err(format!("Автоматизация «{name}» уже есть в Home Assistant."));
        }
        let triggers = self.build_triggers(&catalog, &args["triggers"], false)?;
        let conditions = self.build_conditions(&catalog, &args["conditions"], false)?;
        let actions = self.build_steps(&catalog, &args["steps"], false)?;
        self.save_config(
            "automation",
            &key,
            json!({
                "id": key,
                "alias": name,
                "description": "Создано Джарвисом",
                "mode": "single",
                "triggers": triggers,
                "conditions": conditions,
                "actions": actions,
            }),
        )
        .await?;
        Ok(format!("Автоматизация «{name}» сохранена и включена в Home Assistant."))
    }

    /// Каталог панели и распознаватель фраз читают одни и те же конфиги HA.
    pub(crate) async fn automation_configs(&self, ids: &[Option<&str>]) -> Vec<Option<Arc<Value>>> {
        let ttl = Duration::from_secs(30);
        {
            let mut cache = self.cache.lock().unwrap();
            cache.automation_configs.retain(|_, (at, _)| at.elapsed() < ttl * 4);
        }
        let sem = Arc::new(tokio::sync::Semaphore::new(4));
        futures_util::future::join_all(ids.iter().map(|id| {
            let sem = sem.clone();
            async move {
                let id = id.filter(|id| valid_config_id(id))?;
                let cached = self.cache.lock().unwrap().automation_configs.get(id).cloned();
                if let Some((at, config)) = &cached
                    && at.elapsed() < ttl
                {
                    return Some(config.clone());
                }
                let _permit = sem.acquire().await.ok()?;
                let path = format!("config/automation/config/{id}");
                match tokio::time::timeout(Duration::from_secs(3), self.request(reqwest::Method::GET, &path, None)).await {
                    Ok(Ok(value)) => {
                        let config = Arc::new(value);
                        self.cache.lock().unwrap().automation_configs.insert(id.into(), (Instant::now(), config.clone()));
                        Some(config)
                    }
                    Ok(Err(err)) if matches!(err.as_str(), "Home Assistant ответил 403" | "Home Assistant ответил 404") => None,
                    _ => cached.map(|(_, config)| config),
                }
            }
        })).await
    }

    pub(crate) fn remember_rules(&self, entities: &[Entity], ids: &[Option<&str>], configs: &[Option<Arc<Value>>]) {
        if let Err(err) = self.local.update(|entries| {
            for ((entity, id), config) in entities.iter().zip(ids).zip(configs) {
                let Some(id) = *id else { continue };
                if !id.starts_with("jarvis_") && !entries.contains_key(id) { continue; }
                let mut entity = entity.clone();
                entity.last_reported.clear();
                entity.last_updated.clear();
                entity.attributes = json!({"id": id, "friendly_name": entity.name()});
                if let Some(rule) = entries.get_mut(id) {
                    if rule.entity.entity_id != entity.entity_id || rule.entity.state != entity.state {
                        rule.entity.entity_id = entity.entity_id;
                        rule.entity.state = entity.state;
                    }
                } else if let Some(config) = config {
                    entries.insert(id.into(), local::LocalRule { entity, config: (**config).clone() });
                }
            }
        }) {
            eprintln!("{err}");
        }
    }

    /// Список автоматизаций с разобранными условиями и действиями.
    pub(crate) async fn list_automations(&self, local_only: bool) -> Result<Value, String> {
        let persisted = self.local.entries();
        let (catalog, online) = if local_only {
            (vec![], false)
        } else {
            match tokio::time::timeout(Duration::from_secs(3), self.catalog(false)).await {
                Ok(Ok(entities)) => (entities, true),
                Ok(Err(err)) if persisted.is_empty() => return Err(err),
                Err(_) if persisted.is_empty() => return Err("Home Assistant не ответил вовремя.".into()),
                _ => (vec![], false),
            }
        };
        let mut autos: Vec<Entity> = catalog.iter().filter(|e| e.domain() == "automation").cloned().collect();
        for (id, rule) in &persisted {
            if !autos.iter().any(|e| e.attributes["id"] == id.as_str()) {
                let mut e = rule.entity.clone();
                if online {
                    e.state = "unavailable".into();
                }
                autos.push(e);
            }
        }
        let ids: Vec<_> = autos.iter().map(|e| e.attributes["id"].as_str().filter(|s| !s.is_empty())).collect();
        let cfgs = if online {
            let fetch: Vec<_> = ids.iter().map(|id| id.filter(|id| !persisted.contains_key(*id))).collect();
            let configs = self.automation_configs(&fetch).await;
            let live_count = catalog.iter().filter(|e| e.domain() == "automation").count();
            self.remember_rules(&autos[..live_count], &ids, &configs);
            configs
        } else {
            vec![None; ids.len()]
        };
        let mut out = Vec::with_capacity(autos.len());
        for ((e, id_opt), cfg_opt) in autos.iter().zip(ids).zip(cfgs) {
            let cfg_opt = cfg_opt.as_deref().or_else(|| id_opt.and_then(|id| persisted.get(id)).map(|rule| &rule.config));
            let (triggers, conditions, steps, description, mode, editable, editable_visual) =
                if let (Some(id), Some(cfg)) = (id_opt, cfg_opt) {
                    let (tr, v_tr) = parse_triggers(&cfg, &catalog);
                    let (co, v_co) = parse_conditions(&cfg, &catalog);
                    let (st, v_st) = parse_steps(&cfg, &catalog);
                    let desc = cfg["description"].as_str().unwrap_or("").to_string();
                    let mode = cfg["mode"].as_str().unwrap_or("single").to_string();
                    let can_edit = valid_config_id(id);
                    let saves_without_loss = tr.len() == 1
                        && co.iter().filter(|c| c["kind"] == "weekdays").count() <= 1
                        && co.iter().filter(|c| c["kind"] == "time_range").count() <= 1;
                    (tr, co, st, desc, mode, can_edit, can_edit && v_tr && v_co && v_st && saves_without_loss)
                } else {
                    (vec![], vec![], vec![], String::new(), "single".into(), false, false)
                };
            out.push(json!({
                "entity_id": e.entity_id,
                "id": id_opt.unwrap_or(""),
                "name": e.name(),
                "description": description,
                "mode": mode,
                "state": e.state,
                "last_triggered": e.attributes["last_triggered"],
                "excluded": self.is_excluded(e),
                "editable": editable,
                "editable_visual": editable_visual,
                "triggers": triggers,
                "conditions": conditions,
                "steps": steps,
            }));
        }
        Ok(Value::Array(out))
    }

    /// Создать или обновить автоматизацию из визуального конструктора «ЕСЛИ → ТО».
    pub(crate) async fn save_automation(&self, args: &Value) -> Result<Value, String> {
        let name = clean_name(&args["name"], "сценария")?;
        let catalog = self.catalog(true).await?;
        let raw_id = args["id"].as_str().unwrap_or("").trim();
        let key = if !raw_id.is_empty() {
            if !valid_config_id(raw_id) {
                return Err("Неверный идентификатор сценария.".into());
            }
            if Self::name_taken(&catalog, "automation", &name, raw_id) {
                return Err(format!("Сценарий «{name}» уже есть в Home Assistant."));
            }
            raw_id.to_string()
        } else {
            let base = config_key("automation", &name);
            if Self::name_taken(&catalog, "automation", &name, &base) {
                return Err(format!("Сценарий «{name}» уже есть в Home Assistant."));
            }
            let id_exists = |k: &str| catalog.iter().any(|e| e.domain() == "automation" && e.attributes["id"].as_str() == Some(k));
            let mut chosen = base.clone();
            if id_exists(&chosen) {
                for n in 2..=50 {
                    let cand = format!("{base}_{n}");
                    if !id_exists(&cand) {
                        chosen = cand;
                        break;
                    }
                }
            }
            chosen
        };
        let description = args["description"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Создано Джарвисом");
        if description.chars().count() > 400 || description.chars().any(|c| c.is_control() && c != '\n') {
            return Err("Описание слишком длинное или содержит недопустимые символы.".into());
        }
        let mode = match args["mode"].as_str().unwrap_or("single").trim() {
            m @ ("single" | "restart" | "queued" | "parallel") => m,
            _ => "single",
        };
        let conditions = self.build_conditions(&catalog, &args["conditions"], true)?;
        let triggers = if args["all_states"] == true {
            let sources = matching_state_triggers(&conditions.iter().collect::<Vec<_>>());
            let devices: std::collections::BTreeSet<_> = sources.iter().filter_map(|trigger| trigger["entity_id"].as_str()).collect();
            if devices.len() < 2 || devices.len() != sources.len() {
                return Err("Для запуска по всем условиям выберите минимум два разных устройства.".into());
            }
            sources
        } else {
            self.build_triggers(&catalog, &args["triggers"], true)?
        };
        let actions = self.build_steps(&catalog, &args["steps"], true)?;
        self.save_config(
            "automation",
            &key,
            json!({
                "id": key,
                "alias": name,
                "description": description,
                "mode": mode,
                "triggers": triggers,
                "conditions": conditions,
                "actions": actions,
            }),
        )
        .await?;
        let entity_id = catalog
            .iter()
            .find(|e| e.domain() == "automation" && e.attributes["id"].as_str() == Some(key.as_str()))
            .map(|e| e.entity_id.clone())
            .unwrap_or_else(|| format!("automation.{key}"));
        Ok(json!({
            "ok": true,
            "id": key,
            "entity_id": entity_id,
            "name": name,
            "message": format!("Сценарий «{name}» сохранён."),
        }))
    }

    /// Удалить автоматизацию по её config id из Home Assistant.
    pub(crate) async fn delete_automation(&self, id: &str) -> Result<Value, String> {
        let id = id.trim();
        if !valid_config_id(id) {
            return Err("Неверный идентификатор сценария.".into());
        }
        self.request(reqwest::Method::DELETE, &format!("config/automation/config/{id}"), None)
            .await
            .map_err(|e| match e.as_str() {
                "Home Assistant ответил 403" => "Чтобы удалять сценарии, нужен токен администратора Home Assistant.".to_string(),
                "Home Assistant ответил 404" | "Home Assistant ответил 405" => {
                    "Этот сценарий нельзя удалить через API (возможно, он задан вручную в YAML).".to_string()
                }
                _ => e,
            })?;
        {
            let mut cache = self.cache.lock().unwrap();
            cache.fetched = None;
            cache.phrases = None;
            cache.automation_configs.remove(id);
        }
        self.local.update(|entries| { entries.remove(id); })?;
        Ok(json!({"ok": true, "message": "Сценарий удалён."}))
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn times_are_normalized_and_validated() {
        assert_eq!(hms("7:05", false).as_deref(), Some("07:05:00"));
        assert_eq!(hms("23:59:59", false).as_deref(), Some("23:59:59"));
        assert_eq!(hms("-00:30", true).as_deref(), Some("-00:30:00"));
        assert_eq!(hms("-00:30", false), None);
        assert_eq!(hms("24:00", false), None);
        assert_eq!(hms("утром", false), None);
        assert_eq!(config_key("script", "Кино"), config_key("script", "кино"));
        assert_ne!(config_key("script", "Кино"), config_key("automation", "Кино"));
    }
}
