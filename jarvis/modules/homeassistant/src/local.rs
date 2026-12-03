use super::*;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Deserialize, Serialize, PartialEq)]
pub(crate) struct LocalRule {
    pub entity: Entity,
    pub config: Value,
}

#[derive(Default)]
pub(crate) struct LocalRules {
    path: Option<PathBuf>,
    entries: Mutex<BTreeMap<String, LocalRule>>,
}

impl LocalRules {
    pub fn open(dir: Option<&Path>, url: &str) -> Self {
        let path = dir.zip(validate_url(url).ok()).map(|(dir, url)| {
            let hash = Sha256::digest(url.as_bytes());
            dir.join(format!("scenarios-{hash:x}.json"))
        });
        let entries = path.as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { path, entries: Mutex::new(entries) }
    }

    pub fn entries(&self) -> BTreeMap<String, LocalRule> {
        self.entries.lock().unwrap().clone()
    }

    pub fn update(&self, edit: impl FnOnce(&mut BTreeMap<String, LocalRule>)) -> Result<(), String> {
        let mut current = self.entries.lock().unwrap();
        let mut next = current.clone();
        edit(&mut next);
        if next == *current { return Ok(()); }
        if let Some(path) = self.path.as_ref() {
            use std::io::Write;
            let temporary = path.with_extension("tmp");
            let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
            let result = (|| -> std::io::Result<()> {
                let mut file = std::fs::File::create(&temporary)?;
                file.write_all(&bytes)?;
                file.sync_all()?;
                drop(file);
                std::fs::rename(&temporary, path)?;
                #[cfg(unix)]
                if let Some(dir) = path.parent() { std::fs::File::open(dir)?.sync_all()?; }
                Ok(())
            })();
            if let Err(e) = result { return Err(format!("Не удалось сохранить сценарий на колонке: {e}")); }
        }
        *current = next;
        Ok(())
    }
}
