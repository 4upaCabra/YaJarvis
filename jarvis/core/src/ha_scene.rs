//! Сцены и устройства Home Assistant для жеста на колонке и подготовки к будильнику:
//! всё, что делается без голоса и без подтверждения. Ворота, гараж и замок сюда не попадают.

use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const WORDS: [&str; 6] = ["gate", "garage", "ворот", "гараж", "калитк", "замок"];

fn find<'a>(catalog: &'a [Value], id: &str) -> Option<&'a Value> {
    catalog.iter().find(|e| e["entity_id"] == id)
}

/// Замок или то, что открывает въезд. Светильники по названию не отбираем: «свет в гараже» — свет.
pub fn is_gate_or_lock(id: &str, catalog: &[Value]) -> bool {
    let domain = id.split_once('.').map_or("", |(d, _)| d);
    if domain == "lock" {
        return true;
    }
    if !matches!(domain, "cover" | "switch" | "input_boolean" | "button" | "script") {
        return false;
    }
    let entity = find(catalog, id);
    let class = entity.and_then(|e| e["attributes"]["device_class"].as_str()).unwrap_or("");
    if domain == "cover" && matches!(class, "garage" | "gate" | "door") {
        return true;
    }
    let name = entity.and_then(|e| e["attributes"]["friendly_name"].as_str()).unwrap_or("");
    let text = format!("{id} {name}").to_lowercase();
    WORDS.iter().any(|word| text.contains(word))
}

/// Сцену можно запускать жестом, только если в ней нет ворот, гаража и замков.
pub fn scene_allowed(catalog: &[Value], id: &str) -> Result<(), String> {
    if !id.starts_with("scene.") {
        return Err("Жестом запускается только сцена.".into());
    }
    let scene = find(catalog, id).ok_or_else(|| format!("Сцена «{id}» не найдена."))?;
    let members = scene["attributes"]["entity_id"].as_array().into_iter().flatten().filter_map(Value::as_str);
    for member in members {
        if is_gate_or_lock(member, catalog) {
            return Err("В сцене есть ворота, гараж или замок — запускать её без голоса нельзя.".into());
        }
    }
    Ok(())
}

async fn call(host: &Arc<crate::plugins::Host>, config: &Value, op: &str, args: Value) -> Result<Value, String> {
    let params = json!({"op": op, "config": config, "args": args});
    host.provider("homeassistant")?.request("homeassistant", params, Duration::from_secs(20)).await
}

/// Все устройства и сцены, как их видит плагин Home Assistant.
pub async fn catalog(host: &Arc<crate::plugins::Host>, config: &Value) -> Result<Vec<Value>, String> {
    match call(host, config, "catalog", json!(false)).await? {
        Value::Array(entities) => Ok(entities),
        _ => Err("Home Assistant не отдал список устройств.".into()),
    }
}

/// Команда одному устройству тем же путём, что и карточки панели.
pub async fn control(host: &Arc<crate::plugins::Host>, config: &Value, args: Value) -> Result<(), String> {
    call(host, config, "panel_control", args).await.map(|_| ())
}

pub async fn run(host: &Arc<crate::plugins::Host>, config: &Value, scene: &str) -> Result<(), String> {
    scene_allowed(&catalog(host, config).await?, scene)?;
    call(host, config, "run_scene", json!(scene)).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<Value> {
        serde_json::from_value(json!([
            {"entity_id": "scene.evening", "attributes": {"entity_id": ["light.hall", "cover.curtain"]}},
            {"entity_id": "scene.leave", "attributes": {"entity_id": ["light.hall", "cover.yard"]}},
            {"entity_id": "scene.lockup", "attributes": {"entity_id": ["lock.front"]}},
            {"entity_id": "scene.plain", "attributes": {}},
            {"entity_id": "cover.curtain", "attributes": {"device_class": "curtain", "friendly_name": "Шторы"}},
            {"entity_id": "cover.yard", "attributes": {"device_class": "gate", "friendly_name": "Въезд"}},
            {"entity_id": "switch.relay_2", "attributes": {"friendly_name": "Ворота"}},
            {"entity_id": "light.hall", "attributes": {"friendly_name": "Свет в гараже"}},
        ]))
        .unwrap()
    }

    #[test]
    fn gates_and_locks_are_recognised() {
        let c = catalog();
        for id in ["cover.yard", "switch.relay_2", "lock.front", "cover.garage_door", "switch.gate"] {
            assert!(is_gate_or_lock(id, &c), "{id}");
        }
        for id in ["cover.curtain", "light.hall", "switch.kettle"] {
            assert!(!is_gate_or_lock(id, &c), "{id}");
        }
    }

    #[test]
    fn gesture_runs_only_safe_scenes() {
        let c = catalog();
        assert!(scene_allowed(&c, "scene.evening").is_ok());
        assert!(scene_allowed(&c, "scene.plain").is_ok());
        for id in ["scene.leave", "scene.lockup", "scene.missing", "script.open", "cover.yard"] {
            assert!(scene_allowed(&c, id).is_err(), "{id}");
        }
    }
}
