//! «Что изменилось»: описания релизов плагина новее установленной версии.

use super::{Host, catalog, newer};
use serde_json::{Value, json};

const MAX_CHARS: usize = 16_000;
const STOCK: &str = "Устанавливается из каталога в панели колонки";

/// Стандартная подпись сборки ничего не рассказывает об изменениях.
fn clean(body: &str) -> String {
    let lines: Vec<&str> = body.lines()
        .filter(|l| !(l.starts_with("Плагин для YaJarvis") && l.to_lowercase().contains(&STOCK.to_lowercase())))
        .collect();
    lines.join("\n").trim().to_owned()
}

fn select(releases: &Value, installed: &str) -> Result<Vec<Value>, String> {
    let all = releases.as_array().ok_or("GitHub вернул неожиданный ответ")?;
    let mut left = MAX_CHARS;
    Ok(all.iter().filter_map(|r| {
        let tag = r["tag_name"].as_str()?;
        if r["draft"] == true || r["prerelease"] == true || !newer(tag, installed) {
            return None;
        }
        let text = crate::updates::trim_release_notes(&clean(r["body"].as_str().unwrap_or("")), left);
        left = left.saturating_sub(text.chars().count());
        (!text.is_empty() && left > 0).then(|| json!({"version": tag.trim_start_matches('v'), "notes": text}))
    }).collect())
}

async fn fetch(api: &str, repo: &str, installed: &str) -> Result<Vec<Value>, String> {
    let url = format!("{}/repos/{repo}/releases?per_page=20", api.trim_end_matches('/'));
    select(&crate::net::get_json(&url).await?, installed)
}

impl Host {
    /// Репозиторий берётся из установленного плагина: панель передаёт только его имя.
    fn release_source(&self, id: &str) -> Result<(String, String), String> {
        let g = self.inner.lock().unwrap();
        let version = g.plugins.get(id).ok_or("Плагин не установлен")?.manifest.version.clone();
        let state = g.state.get(id);
        let repo = if state.is_some_and(|s| s.official) {
            catalog::official_source(id)
        } else {
            state.map(|s| s.source.clone()).unwrap_or_default()
        };
        if !catalog::valid_repo(&repo) {
            return Err("Плагин установлен из файла: описания изменений нет".into());
        }
        Ok((repo, version))
    }

    pub async fn release_notes(&self, id: &str) -> Result<Value, String> {
        let (repo, version) = self.release_source(id)?;
        let items = fetch(&catalog::github_api(), &repo, &version).await
            .map_err(|e| format!("Не удалось получить описание с GitHub: {e}"))?;
        Ok(json!({"items": items, "url": format!("https://github.com/{repo}/releases")}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, body: &str) -> Value { json!({"tag_name": tag, "body": body, "draft": false, "prerelease": false}) }

    #[test]
    fn shows_every_newer_stable_version_with_a_description() {
        let mut draft = release("v3.0.0", "черновик");
        draft["draft"] = true.into();
        let mut beta = release("v2.9.0", "проба");
        beta["prerelease"] = true.into();
        let list = json!([draft, beta, release("v1.10.0", "- новое"), release("v1.9.0", "- раньше\r\n"), release("v1.8.0", ""),
            release("v1.7.0", "Плагин для YaJarvis. Устанавливается из каталога в панели колонки."),
            release("v1.6.0", "установлено"), release("v1.5.0", "старое"), json!({"body": "без версии"})]);
        let got = select(&list, "1.6.0").unwrap();
        assert_eq!(got, vec![json!({"version":"1.10.0","notes":"- новое"}), json!({"version":"1.9.0","notes":"- раньше"})]);
        assert!(select(&list, "1.10.0").unwrap().is_empty());
        assert!(select(&json!({"message":"rate limit"}), "1.0.0").is_err());
    }

    #[test]
    fn stock_line_is_dropped_but_the_rest_stays() {
        assert_eq!(clean("Что нового:\n\n- Shorts\n\nПлагин для YaJarvis, устанавливается из каталога в панели колонки."), "Что нового:\n\n- Shorts");
        assert_eq!(clean("Плагин для YaJarvis теперь умеет больше"), "Плагин для YaJarvis теперь умеет больше");
    }

    #[test]
    fn long_descriptions_are_cut_in_total() {
        let big = "строка\n".repeat(2000);
        let list = json!([release("v3.0.0", &big), release("v2.0.0", &big), release("v1.1.0", &big)]);
        let total: usize = select(&list, "1.0.0").unwrap().iter().map(|r| r["notes"].as_str().unwrap().chars().count()).sum();
        assert!(total > 13_000 && total <= MAX_CHARS + 10, "{total}");
    }

    #[tokio::test]
    async fn source_is_taken_from_the_installed_plugin() {
        let dir = std::env::temp_dir().join(format!("jarvis-notes-{}", crate::settings::rand_hex(6)));
        for id in ["mine", "official", "local"] {
            let p = dir.join("plugins").join(id);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("plugin.json"), json!({"id":id,"name":id,"version":"1.2.0","kind":"lua","category":"info","main":"main.lua"}).to_string()).unwrap();
            std::fs::write(p.join("main.lua"), "return {}").unwrap();
        }
        let host = Host::new(dir.clone(), crate::plugins::Hooks::default());
        host.load().await;
        {
            let mut g = host.inner.lock().unwrap();
            for (id, source, official) in [("mine", "author/radio", false), ("official", "newfpv/YaJarvis", true), ("local", "file", false)] {
                let s = g.state.entry(id.into()).or_default();
                s.source = source.into();
                s.official = official;
            }
        }
        assert_eq!(host.release_source("mine"), Ok(("author/radio".into(), "1.2.0".into())));
        assert_eq!(host.release_source("official"), Ok(("newfpv/yajarvis-plugin-official".into(), "1.2.0".into())));
        assert!(host.release_source("local").unwrap_err().contains("из файла"));
        assert!(host.release_source("other/../../x").is_err());
        host.stop_all().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
