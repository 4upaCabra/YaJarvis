//! Плагин `api: 2`: инструмент, который читает спектр музыки и зовёт инструмент другого плагина.
//! plugin.json: `"kind": "rust", "api": 2, "permissions": ["plugins", "spectrum"], "min_core": "0.11.2"`.
use jarvis_plugin_sdk::{Plugin, Response, Value, json, process};

struct Bridge {
    host: process::HostLink,
}

impl Plugin for Bridge {
    fn tools(&self) -> Vec<Value> {
        vec![json!({
            "type": "function",
            "name": "music_mood",
            "description": "Насколько громко и ритмично сейчас играет музыка.",
            "parameters": {"type": "object", "properties": {}}
        })]
    }

    fn request(&self, method: &str, params: Value) -> Response<'_> {
        let method = method.to_owned();
        Box::pin(async move {
            match method.as_str() {
                "tool" if params["name"] == "music_mood" => {
                    let s = self.host.spectrum().await?;
                    if s["playing"] != true {
                        return Ok(json!("Музыка сейчас не играет."));
                    }
                    let level = s["level"].as_f64().unwrap_or(0.0);
                    Ok(json!(format!("Громкость {:.0}%, ударов: {}", level * 100.0, s["beat_count"])))
                }
                "tool" => Err("Нет такого инструмента".into()),
                _ => Ok(Value::Null),
            }
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    process::serve_rpc(|_init, host| Ok(Box::new(Bridge { host }))).await
}
