//! Фразы-активаторы из сценариев Home Assistant: автоматизации с триггером «Предложение»
//! (conversation). Ядро слушает их через Vosk сразу после «Джарвис» и запускает через Assist.
use super::*;

const MAX_VARIANTS: usize = 10;
const CACHE_FOR: Duration = Duration::from_secs(120);

/// Разворачивает шаблон предложения HA в простые фразы: «[включи] пылесос» → «включи пылесос»,
/// «пылесос»; «(включи|запусти) пылесос» → обе. Шаблоны со слотами {name} пропускаем.
pub(crate) fn expand(template: &str) -> Vec<String> {
    if template.contains('{') || template.contains('<') {
        return vec![];
    }
    let mut out = vec![String::new()];
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '(' || c == '[' {
            let close = if c == '(' { ')' } else { ']' };
            let Some(end) = chars[i + 1..].iter().position(|&x| x == close).map(|p| p + i + 1) else {
                return vec![];
            };
            let inner: String = chars[i + 1..end].iter().collect();
            if inner.contains(['(', '[']) {
                return vec![]; // вложенные шаблоны не разворачиваем
            }
            let mut alts: Vec<String> = inner.split('|').map(|s| s.trim().to_string()).collect();
            if c == '[' {
                alts.push(String::new());
            }
            out = out
                .iter()
                .flat_map(|prefix| alts.iter().map(move |a| format!("{prefix} {a}")))
                .take(MAX_VARIANTS * 4)
                .collect();
            i = end + 1;
        } else {
            for s in &mut out {
                s.push(c);
            }
            i += 1;
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.into_iter()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
        .map(|s| s.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .take(MAX_VARIANTS)
        .collect()
}

fn commands(trigger: &Value) -> Vec<String> {
    let kind = trigger["trigger"].as_str().or_else(|| trigger["platform"].as_str()).unwrap_or("");
    if kind != "conversation" {
        return vec![];
    }
    match &trigger["command"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(list) => list.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => vec![],
    }
}

fn phrase_entry(entity_id: &str, name: &str, id: &str, cfg: &Value) -> Option<Value> {
    let list = cfg.get("triggers").or_else(|| cfg.get("trigger"));
    let triggers: Vec<&Value> = match list {
        Some(Value::Array(rows)) => rows.iter().collect(),
        Some(row @ Value::Object(_)) => vec![row],
        _ => vec![],
    };
    let mut phrases: Vec<String> = triggers.into_iter().flat_map(commands).flat_map(|c| expand(&c)).collect();
    phrases.sort();
    phrases.dedup();
    if phrases.is_empty() { return None; }
    Some(json!({
        "entity_id": entity_id, "id": id, "name": name, "phrases": phrases,
        "direct": id.starts_with("jarvis_"),
        "feedback": cfg.get("actions").or_else(|| cfg.get("action"))
            .and_then(Value::as_array).is_some_and(|steps| steps.iter().any(|a| {
                a["event"] == "yajarvis_sound" || a["target"]["entity_id"] == "script.yajarvis_say"
            })),
    }))
}

fn phrase_matches(entry: &Value, query: &str) -> bool {
    entry["phrases"].as_array().is_some_and(|phrases| phrases.iter().any(|p| {
        p.as_str().is_some_and(|p| norm(p).split_whitespace().collect::<Vec<_>>().join(" ") == query)
    }))
}

impl Client {
    pub(crate) fn local_phrases(&self) -> Value {
        Value::Array(self.local.entries().iter()
            .filter(|(_, rule)| rule.entity.state == "on" && !self.is_excluded(&rule.entity))
            .filter_map(|(id, rule)| phrase_entry(&rule.entity.entity_id, rule.entity.name(), id, &rule.config))
            .collect())
    }

    /// [{entity_id, name, phrases:[…]}] для всех включённых автоматизаций с фразами.
    pub(crate) async fn phrases(&self, force: bool) -> Result<Value, String> {
        if !force
            && let Some((at, v)) = &self.cache.lock().unwrap().phrases
            && at.elapsed() < CACHE_FOR
        {
            return Ok(v.clone());
        }
        let catalog = tokio::time::timeout(Duration::from_secs(3), self.catalog(force))
            .await.map_err(|_| "Home Assistant не ответил вовремя.")??;
        let candidates: Vec<_> = catalog.into_iter()
            .filter(|e| e.domain() == "automation")
            .collect();
        let persisted = self.local.entries();
        let ids: Vec<_> = candidates.iter()
            .map(|e| e.attributes["id"].as_str().filter(|s| !s.is_empty()))
            .collect();
        let fetch: Vec<_> = candidates.iter().zip(&ids).map(|(entity, id)| {
            id.filter(|id| !persisted.contains_key(*id)
                && (id.starts_with("jarvis_") || (entity.state == "on" && !self.is_excluded(entity))))
        }).collect();
        let cfgs = self.automation_configs(&fetch).await;
        self.remember_rules(&candidates, &ids, &cfgs);
        let mut out: Vec<_> = self.local_phrases().as_array().cloned().unwrap_or_default();
        for ((entity, id), cfg) in candidates.iter().zip(ids).zip(cfgs) {
            let (Some(id), Some(cfg)) = (id, cfg) else { continue };
            if id.starts_with("jarvis_") || entity.state != "on" || self.is_excluded(entity) { continue; }
            if let Some(row) = phrase_entry(&entity.entity_id, entity.name(), id, &cfg) {
                out.push(row);
            }
        }
        let v = Value::Array(out);
        self.cache.lock().unwrap().phrases = Some((Instant::now(), v.clone()));
        Ok(v)
    }

    async fn trigger_phrase(&self, id: &str, feedback: &Value) -> Result<Value, String> {
        let request = self.request_builder(reqwest::Method::POST, "services/automation/trigger",
            Some(json!({"entity_id": id, "skip_condition": false})))?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        // HA answers when the last action finishes. Keep the RPC free for sounds and other actions.
        tokio::spawn(async move {
            let result = Self::send(request).await.map(|_| ());
            if let Err(Err(e)) = tx.send(result) {
                eprintln!("Home Assistant: запуск сценария: {e}");
            }
        });
        if let Ok(result) = tokio::time::timeout(Duration::from_millis(300), rx).await {
            result.map_err(|_| "Не удалось запустить сценарий")??;
        }
        Ok(json!({"ok": true, "speech": "", "feedback": feedback}))
    }

    /// Отдать фразу Assist: HA сам найдёт автоматизацию с этим предложением и выполнит её.
    pub(crate) async fn run_phrase(&self, text: &str) -> Result<Value, String> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 200 {
            return Err("Пустая фраза".into());
        }
        let normalize = |s: &str| norm(s).split_whitespace().collect::<Vec<_>>().join(" ");
        let query = normalize(text);
        let local = self.local_phrases();
        let cached = self.cache.lock().unwrap().phrases.as_ref()
            .filter(|(at, _)| at.elapsed() < CACHE_FOR)
            .map(|(_, rows)| rows.clone());
        let entries = if let Some(cached) = cached {
            cached
        } else if local.as_array().is_some_and(|rows| rows.iter().any(|e| phrase_matches(e, &query))) {
            local
        } else {
            self.phrases(false).await.unwrap_or_default()
        };
        if let Some(entries) = entries.as_array() {
            let mut matching = entries.iter().filter(|e| phrase_matches(e, &query));
            if let Some(auto) = matching.next().filter(|a| a["direct"] == true)
                && matching.next().is_none()
                && let Some(id) = auto["id"].as_str()
            {
                let catalog = self.catalog(false).await?;
                if let Some(entity) = catalog.iter().find(|e| {
                    e.domain() == "automation" && e.attributes["id"] == id
                        && e.state == "on" && !self.is_excluded(e)
                }) {
                    return self.trigger_phrase(&entity.entity_id, &auto["feedback"]).await;
                }
            }
        }
        let r = self
            .request(reqwest::Method::POST, "conversation/process", Some(json!({"text": text, "language": "ru"})))
            .await?;
        let kind = r["response"]["response_type"].as_str().unwrap_or("");
        let speech = r["response"]["speech"]["plain"]["speech"].as_str().unwrap_or("").to_string();
        if kind == "error" {
            return Err(if speech.is_empty() { "Home Assistant не понял фразу".into() } else { speech });
        }
        self.cache.lock().unwrap().fetched = None;
        Ok(json!({"ok": true, "speech": speech}))
    }
}

#[cfg(test)]
mod unit {
    use super::expand;

    #[test]
    fn sentence_templates_expand_to_plain_phrases() {
        assert_eq!(expand("Включи пылесос"), ["включи пылесос"]);
        assert_eq!(expand("[включи] пылесос"), ["включи пылесос", "пылесос"]);
        assert_eq!(expand("(включи|запусти) пылесос!"), ["включи пылесос", "запусти пылесос"]);
        assert!(expand("включи {name}").is_empty());
        assert!(expand("сломанный (шаблон").is_empty());
        assert_eq!(expand("Ёлка, гори"), ["ёлка, гори"]);
    }
}
