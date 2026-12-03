use super::*;
use sha2::{Digest, Sha256};

impl Client {
    /// Save a persistent scene through the same config endpoint as HA's scene editor.
    pub(crate) async fn create_scene(&self, args: &Value) -> Result<String, String> {
        let name = args["scene_name"].as_str().unwrap_or("").trim();
        if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
            return Err("Введите название сцены (до 100 символов).".into());
        }
        let items = args["scene_entities"].as_array().filter(|v| (1..=64).contains(&v.len()))
            .ok_or("Выберите от 1 до 64 устройств для сцены.")?;
        let catalog = self.catalog(true).await?;
        if catalog.iter().any(|e| e.domain() == "scene" && norm(e.name()) == norm(name)) {
            return Err(format!("Сцена «{name}» уже существует."));
        }
        let mut entities = serde_json::Map::new();
        for row in items {
            let id = row["entity_id"].as_str().unwrap_or("");
            if !valid_entity(id) || !catalog.iter().any(|e| e.entity_id == id && !self.is_excluded(e)) {
                return Err(format!("Устройство сцены не найдено: {id}"));
            }
            let state = row["state"].as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= 255)
                .ok_or("Укажите целевое состояние каждого устройства.")?;
            let mut attrs = match row.get("attributes") {
                None => serde_json::Map::new(),
                Some(Value::Object(obj)) => obj.clone(),
                _ => return Err("Атрибуты устройства должны быть объектом JSON.".into()),
            };
            attrs.insert("state".into(), state.into());
            if entities.insert(id.into(), Value::Object(attrs)).is_some() {
                return Err(format!("Устройство дважды добавлено в сцену: {id}"));
            }
        }
        // The same request always addresses the same configuration, including after a lost reply.
        let key = format!("jarvis_{:x}", Sha256::digest(name.to_lowercase().as_bytes()));
        let result = self.request(reqwest::Method::POST, &format!("config/scene/config/{key}"),
            Some(json!({"name": name, "entities": entities}))).await.map_err(|e| {
                if e == "Home Assistant ответил 403" {
                    "Для сохранения сцены нужен токен администратора Home Assistant.".to_string()
                } else { e }
            })?;
        if result["result"] != "ok" {
            return Err("Home Assistant не подтвердил сохранение сцены.".into());
        }
        self.cache.lock().unwrap().fetched = None;
        Ok(format!("Сцена «{name}» сохранена в Home Assistant."))
    }
}
