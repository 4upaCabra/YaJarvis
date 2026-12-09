//! Голосовая биометрия (ECAPA-TDNN + возраст/пол) и локальная контрактивация на базе `jarvis-bio` (`libtflite.so`).

use crate::settings::{rand_hex, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

pub const GUEST_THRESHOLD: f32 = 0.66;
pub const CONFIDENCE_THRESHOLD: f32 = 0.815;
pub const CONFIDENCE_DIFF_THRESHOLD: f32 = 0.02;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Voiceprint {
    pub id: String,
    pub name: String,
    pub profile_id: String,
    pub embeddings: Vec<Vec<f32>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BioAnalysis {
    pub emb: Vec<f32>,
    pub age: f32,
    pub gender: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeakerMatch {
    pub id: String,
    pub name: String,
    pub profile_id: String,
    pub score: f32,
    pub confident: bool,
}

pub struct BioStore {
    bin: PathBuf,
    path: PathBuf,
    prints: Mutex<Vec<Voiceprint>>,
}

impl BioStore {
    pub fn open(data_dir: &Path) -> Self {
        let bin = data_dir.join("jarvis-bio");
        let path = data_dir.join("voiceprints.json");
        let prints: Vec<Voiceprint> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self { bin, path, prints: Mutex::new(prints) }
    }

    pub fn available(&self) -> bool {
        cfg!(unix) && self.bin.exists()
    }

    fn save(&self, prints: &[Voiceprint]) {
        if let Ok(bytes) = serde_json::to_vec_pretty(prints) {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = write_atomic(&self.path, &bytes, 0o600);
        }
    }

    pub fn list_view(&self) -> Value {
        let prints = self.prints.lock().unwrap();
        let list: Vec<Value> = prints
            .iter()
            .map(|p| json!({"id": p.id, "name": p.name, "profile_id": p.profile_id, "samples": p.embeddings.len()}))
            .collect();
        json!({"available": self.available(), "voiceprints": list})
    }

    pub fn enroll(&self, name: &str, profile_id: &str, emb: Vec<f32>) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty() || emb.is_empty() {
            return Err("Нужно имя и голосовой слепок.".into());
        }
        let mut prints = self.prints.lock().unwrap();
        if let Some(existing) = prints.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
            if existing.embeddings.len() >= 5 {
                existing.embeddings.remove(0);
            }
            existing.embeddings.push(emb);
            if !profile_id.is_empty() {
                existing.profile_id = profile_id.into();
            }
            let view = json!({"id": existing.id, "name": existing.name, "samples": existing.embeddings.len()});
            self.save(&prints);
            return Ok(view);
        }
        let vp = Voiceprint {
            id: rand_hex(4),
            name: name.into(),
            profile_id: profile_id.into(),
            embeddings: vec![emb],
        };
        let view = json!({"id": vp.id, "name": vp.name, "samples": 1});
        prints.push(vp);
        self.save(&prints);
        Ok(view)
    }

    pub fn remove(&self, id: &str) -> bool {
        let mut prints = self.prints.lock().unwrap();
        let before = prints.len();
        prints.retain(|p| p.id != id);
        if prints.len() != before {
            self.save(&prints);
            return true;
        }
        false
    }

    pub fn analyze(&self, pcm: &[i16]) -> Option<BioAnalysis> {
        if !self.available() || pcm.len() < 8000 {
            return None;
        }
        let mut child = Command::new(&self.bin)
            .arg("--bio")
            .env(
                "LD_LIBRARY_PATH",
                crate::cmdspot::quasar_ld_library_path(std::env::var("LD_LIBRARY_PATH").ok().as_deref()),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let n = (pcm.len() as u32).to_le_bytes();
            let _ = stdin.write_all(&n);
            let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
            let _ = stdin.write_all(&bytes);
        }
        let out = child.wait_with_output().ok()?;
        if !out.status.success() {
            return None;
        }
        let v: Value = serde_json::from_slice(&out.stdout).ok()?;
        if v["ok"] != true {
            return None;
        }
        serde_json::from_value(v).ok()
    }

    pub fn counteractivation_score(&self, vqe: &[i16], raw: &[i16]) -> Option<f32> {
        if !self.available() || vqe.len() < 3200 || vqe.len() != raw.len() {
            return None;
        }
        let mut child = Command::new(&self.bin)
            .arg("--ca")
            .env(
                "LD_LIBRARY_PATH",
                crate::cmdspot::quasar_ld_library_path(std::env::var("LD_LIBRARY_PATH").ok().as_deref()),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let n = (vqe.len() as u32).to_le_bytes();
            let _ = stdin.write_all(&n);
            let mut bytes = Vec::with_capacity(vqe.len() * 4);
            bytes.extend(vqe.iter().flat_map(|s| s.to_le_bytes()));
            bytes.extend(raw.iter().flat_map(|s| s.to_le_bytes()));
            let _ = stdin.write_all(&bytes);
        }
        let out = child.wait_with_output().ok()?;
        if !out.status.success() {
            return None;
        }
        let v: Value = serde_json::from_slice(&out.stdout).ok()?;
        if v["ok"] != true {
            return None;
        }
        v["score"].as_f64().map(|x| x as f32)
    }

    pub fn match_speaker(&self, emb: &[f32]) -> Option<SpeakerMatch> {
        let prints = self.prints.lock().unwrap();
        match_embedding(&prints, emb)
    }
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    for (&x, &y) in a.iter().zip(b.iter()) {
        let (x, y) = (f64::from(x), f64::from(y));
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = (na * nb).sqrt();
    if denom <= 1e-12 { 0.0 } else { (dot / denom) as f32 }
}

pub fn match_embedding(prints: &[Voiceprint], emb: &[f32]) -> Option<SpeakerMatch> {
    let mut scored: Vec<(&Voiceprint, f32)> = prints
        .iter()
        .filter_map(|p| {
            let best = p
                .embeddings
                .iter()
                .map(|e| cosine_similarity(e, emb))
                .fold(-1.0f32, f32::max);
            (best >= GUEST_THRESHOLD).then_some((p, best))
        })
        .collect();
    if scored.is_empty() {
        return None;
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (best_vp, best) = scored[0];
    let second = scored.get(1).map(|s| s.1).unwrap_or(0.0);
    let confident = best >= CONFIDENCE_THRESHOLD && (best - second) >= CONFIDENCE_DIFF_THRESHOLD;
    Some(SpeakerMatch {
        id: best_vp.id.clone(),
        name: best_vp.name.clone(),
        profile_id: best_vp.profile_id.clone(),
        score: best,
        confident,
    })
}

pub fn is_child(age_prob: f32) -> bool {
    age_prob >= 0.60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voiceprint_matching_enforces_guest_and_margin_thresholds() {
        let vp1 = Voiceprint {
            id: "1".into(),
            name: "Иван".into(),
            profile_id: "p1".into(),
            embeddings: vec![vec![1.0, 0.0, 0.0]],
        };
        let vp2 = Voiceprint {
            id: "2".into(),
            name: "Анна".into(),
            profile_id: "p2".into(),
            embeddings: vec![vec![0.0, 1.0, 0.0]],
        };
        let prints = vec![vp1, vp2];
        // Чёткое совпадение с первым
        let m = match_embedding(&prints, &[0.99, 0.05, 0.0]).unwrap();
        assert_eq!(m.name, "Иван");
        assert!(m.confident);
        // Незнакомец ниже GUEST_THRESHOLD -> None
        assert!(match_embedding(&prints, &[0.1, 0.1, 0.99]).is_none());
        // Двое близко без отрыва CONFIDENCE_DIFF_THRESHOLD -> confident=false
        let ambig = match_embedding(&prints, &[0.71, 0.70, 0.0]).unwrap();
        assert!(!ambig.confident);
        assert!(is_child(0.65));
        assert!(!is_child(0.4));
    }

    #[test]
    fn enrollment_persists_to_disk() {
        let dir = std::env::temp_dir().join(format!("jarvis-bio-{}", rand_hex(6)));
        let st = BioStore::open(&dir);
        st.enroll("Тест", "p1", vec![1.0, 0.0]).unwrap();
        let st2 = BioStore::open(&dir);
        assert!(st2.match_speaker(&[1.0, 0.0]).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
