//! Слова активации на колонке: встроенные («Джарвис» — openWakeWord/KWS) и обученные.
//! Если разным ассистентам назначены разные слова активации, все OWW-головы работают
//! параллельно поверх одного общего потока признаков `oww.bin`.

use crate::{fastcmd::norm_text, settings::Store, wake_profiles::DEFAULT_PHRASE};
use jarvis_dsp::{Wake, kws::Kws, oww::MultiOww};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};

#[derive(Clone, Debug, PartialEq)]
pub struct WakeHit {
    pub key: String,
    pub phrase: String,
    pub profile_id: Option<String>,
    pub prob: f32,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
struct WakeSlot {
    key: String,
    phrase: String,
    profile_id: Option<String>,
    is_default: bool,
}

pub struct Detector {
    multi_oww: Option<(MultiOww, Vec<WakeSlot>)>,
    extra_kws: Vec<(Box<dyn Wake>, WakeSlot)>,
    last_prob: f32,
    default_prob: f32,
}

impl Detector {
    pub fn empty() -> Self {
        Self {
            multi_oww: None,
            extra_kws: Vec::new(),
            last_prob: 0.0,
            default_prob: 0.0,
        }
    }

    pub fn has_slots(&self) -> bool {
        self.multi_oww.as_ref().is_some_and(|(_, slots)| !slots.is_empty())
            || !self.extra_kws.is_empty()
    }

    pub fn last_prob(&self) -> f32 {
        self.last_prob
    }

    pub fn default_prob(&self) -> f32 {
        self.default_prob
    }

    pub fn reset(&mut self) {
        if let Some((oww, _)) = &mut self.multi_oww {
            oww.reset();
        }
        for (kws, _) in &mut self.extra_kws {
            kws.reset();
        }
    }

    pub fn feed(&mut self, pcm: &[i16]) -> Option<WakeHit> {
        let mut oww_hit: Option<WakeHit> = None;
        let mut max_p = 0.0f32;
        let mut default_p = 0.0f32;

        if let Some((oww, slots)) = &mut self.multi_oww {
            if let Some((idx, prob)) = oww.feed(pcm)
                && let Some(slot) = slots.get(idx)
            {
                oww_hit = Some(WakeHit {
                    key: slot.key.clone(),
                    phrase: slot.phrase.clone(),
                    profile_id: slot.profile_id.clone(),
                    prob,
                    is_default: slot.is_default,
                });
            }
            max_p = max_p.max(oww.last_prob());
            for (idx, slot) in slots.iter().enumerate() {
                if slot.is_default {
                    default_p = default_p.max(oww.head_last_prob(idx));
                }
            }
        }

        let mut kws_hit: Option<(usize, WakeHit)> = None;
        for (idx, (kws, slot)) in self.extra_kws.iter_mut().enumerate() {
            let hit = kws.feed(pcm);
            let lp = kws.last_prob();
            max_p = max_p.max(lp);
            if slot.is_default {
                default_p = default_p.max(lp);
            }
            if hit {
                let wp = kws.wake_prob();
                if kws_hit.as_ref().is_none_or(|(_, prev)| wp > prev.prob) {
                    kws_hit = Some((
                        idx,
                        WakeHit {
                            key: slot.key.clone(),
                            phrase: slot.phrase.clone(),
                            profile_id: slot.profile_id.clone(),
                            prob: wp,
                            is_default: slot.is_default,
                        },
                    ));
                }
            }
        }

        self.last_prob = max_p;
        self.default_prob = default_p;

        match (oww_hit, kws_hit) {
            (Some(oh), Some((win_idx, kh))) => {
                if kh.prob > oh.prob {
                    if let Some((oww, _)) = &mut self.multi_oww {
                        oww.reset();
                    }
                    for (idx, (kws, _)) in self.extra_kws.iter_mut().enumerate() {
                        if idx != win_idx {
                            kws.reset();
                        }
                    }
                    Some(kh)
                } else {
                    for (kws, _) in &mut self.extra_kws {
                        kws.reset();
                    }
                    Some(oh)
                }
            }
            (Some(oh), None) => {
                for (kws, _) in &mut self.extra_kws {
                    kws.reset();
                }
                Some(oh)
            }
            (None, Some((win_idx, kh))) => {
                if let Some((oww, _)) = &mut self.multi_oww {
                    oww.reset();
                }
                for (idx, (kws, _)) in self.extra_kws.iter_mut().enumerate() {
                    if idx != win_idx {
                        kws.reset();
                    }
                }
                Some(kh)
            }
            (None, None) => None,
        }
    }
}

pub struct Loaded {
    pub det: Detector,
    pub ready: bool,
    pub phrase: String,
    pub phrases: Vec<String>,
    pub custom: bool,
}

fn load_builtin_jarvis(data: &Path, training: bool) -> Option<(Vec<u8>, bool)> {
    if training
        && let Ok(bin) = std::fs::read(data.join(crate::wake_profiles::TUNED_MODEL))
    {
        return Some((bin, true));
    }
    if !data.join("disable-oww").exists()
        && data.join("oww.bin").is_file()
        && let Ok(head) = std::fs::read(data.join("wake_oww.bin"))
    {
        return Some((head, false));
    }
    std::fs::read(data.join("wake.bin")).ok().map(|b| (b, false))
}

fn is_oww_head(bytes: &[u8]) -> bool {
    bytes.starts_with(b"OWWH") || bytes.starts_with(b"OWH2")
}

fn load(data: &Path, store: &Store, training: bool) -> Loaded {
    use crate::wake_profiles;
    let s = store.get();
    let sens = |store: &Store| {
        let s = store.clone();
        Box::new(move || s.wake_sensitivity()) as Box<dyn Fn() -> i64 + Send>
    };

    let bound_ids: BTreeSet<&str> = s
        .profiles
        .iter()
        .flat_map(|p| p.wake_words.iter())
        .filter_map(|w| w.strip_prefix("profile:"))
        .collect();
    let jarvis_owner = s.profile_for_wake("jarvis").map(|p| p.id);

    let mut entries: Vec<(WakeSlot, Vec<u8>)> = Vec::new();
    let mut primary_phrase = DEFAULT_PHRASE.to_string();
    let mut any_custom = false;
    let mut builtin_jarvis_loaded = false;

    if training && !s.wake_profile.is_empty() {
        match wake_profiles::get(data, &s.wake_profile) {
            Ok((phrase, bytes)) => {
                if norm_text(&phrase) == norm_text(DEFAULT_PHRASE) {
                    if jarvis_owner.is_some() {
                        entries.push((
                            WakeSlot {
                                key: "jarvis".into(),
                                phrase: DEFAULT_PHRASE.into(),
                                profile_id: jarvis_owner.clone(),
                                is_default: true,
                            },
                            bytes,
                        ));
                        any_custom = true;
                        builtin_jarvis_loaded = true;
                    }
                } else {
                    primary_phrase = phrase.clone();
                    if !bound_ids.contains(s.wake_profile.as_str()) {
                        entries.push((
                            WakeSlot {
                                key: format!("profile:{}", s.wake_profile),
                                phrase,
                                profile_id: None,
                                is_default: false,
                            },
                            bytes,
                        ));
                        any_custom = true;
                    }
                }
            }
            Err(error) => log::warn!("Слово активации: {error}. Загружаю штатную модель"),
        }
    }

    if !builtin_jarvis_loaded && jarvis_owner.is_some() {
        if let Some((bytes, custom_tuned)) = load_builtin_jarvis(data, training) {
            any_custom |= custom_tuned;
            entries.push((
                WakeSlot {
                    key: "jarvis".into(),
                    phrase: DEFAULT_PHRASE.into(),
                    profile_id: jarvis_owner,
                    is_default: true,
                },
                bytes,
            ));
        } else {
            log::info!(
                "слово активации: модели {} нет — только кнопка в настройках",
                data.join("wake.bin").display()
            );
        }
    }

    if training {
        for profile in &s.profiles {
            for word in &profile.wake_words {
                let Some(id) = word.strip_prefix("profile:") else {
                    continue;
                };
                match wake_profiles::get(data, id) {
                    Ok((phrase, bytes)) => {
                        any_custom = true;
                        entries.push((
                            WakeSlot {
                                key: word.clone(),
                                phrase,
                                profile_id: Some(profile.id.clone()),
                                is_default: false,
                            },
                            bytes,
                        ));
                    }
                    Err(error) => {
                        log::warn!("Слово активации ассистента «{}»: {error}", profile.name);
                    }
                }
            }
        }
    }

    let mut oww_slots: Vec<WakeSlot> = Vec::new();
    let mut oww_heads: Vec<Vec<u8>> = Vec::new();
    let mut extra_kws: Vec<(Box<dyn Wake>, WakeSlot)> = Vec::new();

    for (slot, bytes) in entries {
        if is_oww_head(&bytes) {
            oww_slots.push(slot);
            oww_heads.push(bytes);
        } else {
            match Kws::load(&bytes, sens(store)) {
                Ok(det) => extra_kws.push((Box::new(det), slot)),
                Err(error) => {
                    log::warn!("слово активации «{}»: {error}", slot.phrase);
                }
            }
        }
    }

    let multi_oww = if !oww_heads.is_empty() {
        match std::fs::read(data.join("oww.bin")) {
            Ok(feat) => {
                let slices: Vec<&[u8]> = oww_heads.iter().map(Vec::as_slice).collect();
                match MultiOww::load(&feat, &slices, sens(store)) {
                    Ok(multi) => {
                        let oww_kb = (feat.len() + oww_heads.iter().map(Vec::len).sum::<usize>()) / 1024;
                        let labels: Vec<String> = oww_slots
                            .iter()
                            .map(|slot| match &slot.profile_id {
                                Some(pid) => format!("«{}» ({pid})", slot.phrase),
                                None => format!("«{}»", slot.phrase),
                            })
                            .collect();
                        log::info!(
                            "слово активации: openWakeWord загружен ({oww_kb} КБ): {}",
                            labels.join(", ")
                        );
                        Some((multi, oww_slots))
                    }
                    Err(error) => {
                        log::warn!("слово активации: openWakeWord: {error} — пробую wake.bin");
                        // Если сломалась штатная OWW при отсутствии запасной, пробуем wake.bin хотя бы для «Джарвис».
                        if oww_slots.iter().any(|slot| slot.is_default)
                            && let Ok(bin) = std::fs::read(data.join("wake.bin"))
                            && let Ok(det) = Kws::load(&bin, sens(store))
                            && let Some(def) = oww_slots.into_iter().find(|s| s.is_default)
                        {
                            extra_kws.push((Box::new(det), def));
                        }
                        None
                    }
                }
            }
            Err(error) => {
                log::warn!("слово активации: нет oww.bin ({error}) — пробую wake.bin");
                if oww_slots.iter().any(|slot| slot.is_default)
                    && let Ok(bin) = std::fs::read(data.join("wake.bin"))
                    && let Ok(det) = Kws::load(&bin, sens(store))
                    && let Some(def) = oww_slots.into_iter().find(|s| s.is_default)
                {
                    extra_kws.push((Box::new(det), def));
                }
                None
            }
        }
    } else {
        None
    };

    let mut phrases: Vec<String> = Vec::new();
    if let Some((_, slots)) = &multi_oww {
        for slot in slots {
            if !phrases.contains(&slot.phrase) {
                phrases.push(slot.phrase.clone());
            }
        }
    }
    for (_, slot) in &extra_kws {
        if !phrases.contains(&slot.phrase) {
            phrases.push(slot.phrase.clone());
        }
    }

    let det = Detector {
        multi_oww,
        extra_kws,
        last_prob: 0.0,
        default_prob: 0.0,
    };
    let ready = det.has_slots();
    Loaded {
        det,
        ready,
        phrase: primary_phrase,
        phrases,
        custom: any_custom,
    }
}

/// Проверка на колонке без микрофона: прогнать WAV (16 кГц моно) через модель и замерить скорость.
pub fn check_file(data: &Path, wav: &Path, store: &Store) -> Result<(), String> {
    let raw = std::fs::read(wav).map_err(|e| e.to_string())?;
    let pcm: Vec<i16> = if raw.len() > 44 && &raw[..4] == b"RIFF" {
        raw[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    } else {
        raw.chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    };
    let mut w = load(data, store, true);
    let t0 = std::time::Instant::now();
    let mut hits = vec![];
    let mut peak = 0f32;
    for (i, chunk) in pcm.chunks(160).enumerate() {
        if let Some(hit) = w.det.feed(chunk) {
            hits.push(format!("{} {:.2} с ({:.2})", hit.phrase, i as f64 * 0.01, hit.prob));
        }
        peak = peak.max(w.det.last_prob());
    }
    let el = t0.elapsed();
    let secs = pcm.len() as f64 / 16000.0;
    println!(
        "{:.1} с звука за {:?} ({:.1}% реального времени), пик {:.3}, срабатываний {}: {}",
        secs,
        el,
        100.0 * el.as_secs_f64() / secs,
        peak,
        hits.len(),
        hits.join(", ")
    );
    Ok(())
}

/// Состояние слова для панели; сам детектор крутится в цикле движка разговора.
pub struct Listener {
    pub ready: AtomicBool,
    pub last_prob: AtomicU32,
    reload: AtomicBool,
    training: AtomicBool,
    loaded_custom: AtomicBool,
    default_phrase: AtomicBool,
    phrase: std::sync::RwLock<String>,
    phrases: std::sync::RwLock<Vec<String>>,
}

impl Listener {
    pub fn new(data: &Path, store: &Store, training: bool) -> (std::sync::Arc<Listener>, Detector) {
        let w = load(data, store, training);
        let default_phrase = w.phrase == DEFAULT_PHRASE;
        let me = std::sync::Arc::new(Listener {
            ready: w.ready.into(),
            last_prob: 0.into(),
            reload: false.into(),
            training: training.into(),
            loaded_custom: w.custom.into(),
            default_phrase: default_phrase.into(),
            phrase: w.phrase.into(),
            phrases: w.phrases.into(),
        });
        (me, w.det)
    }
    pub fn is_default_phrase(&self) -> bool {
        self.default_phrase.load(Ordering::Acquire)
    }
    pub fn phrase(&self) -> String {
        self.phrase.read().unwrap().clone()
    }
    pub fn phrases(&self) -> Vec<String> {
        self.phrases.read().unwrap().clone()
    }
    pub fn request_reload(&self) {
        self.reload.store(true, Ordering::Release);
    }
    pub fn take_reload(&self, data: &Path, store: &Store, training: bool) -> Option<Detector> {
        let forced = self.reload.swap(false, Ordering::AcqRel);
        let changed = self.training.swap(training, Ordering::Relaxed) != training;
        if !forced && !changed {
            return None;
        }
        if !forced {
            let had_custom = self.loaded_custom.load(Ordering::Acquire);
            let wants_custom = training
                && (store.with(|s| {
                    !s.wake_profile.is_empty()
                        || s.profiles
                            .iter()
                            .any(|p| p.wake_words.iter().any(|w| w.starts_with("profile:")))
                }) || data.join(crate::wake_profiles::TUNED_MODEL).is_file());
            if !had_custom && !wants_custom {
                return None;
            }
        }
        let loaded = load(data, store, training);
        let default_phrase = loaded.phrase == DEFAULT_PHRASE;
        *self.phrase.write().unwrap() = loaded.phrase;
        *self.phrases.write().unwrap() = loaded.phrases;
        self.loaded_custom.store(loaded.custom, Ordering::Release);
        self.default_phrase.store(default_phrase, Ordering::Release);
        self.ready.store(loaded.ready, Ordering::Release);
        self.last_prob.store(0, Ordering::Relaxed);
        Some(loaded.det)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_toggle_without_custom_model_does_not_reload_default_detector() {
        let dir = std::env::temp_dir().join(format!("jarvis-wake-noreload-{}", crate::settings::rand_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(dir.join("settings.json")).unwrap();
        let (listener, _) = Listener::new(&dir, &store, false);
        assert!(listener.take_reload(&dir, &store, true).is_none());
        assert!(listener.take_reload(&dir, &store, false).is_none());
        listener.request_reload();
        assert!(listener.take_reload(&dir, &store, true).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn multi_profile_oww_loads_default_and_bound_custom_heads_together() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let feat = std::fs::read(root.join("models/oww.bin")).unwrap();
        let head = std::fs::read(root.join("models/wake_oww.bin")).unwrap();

        let dir = std::env::temp_dir().join(format!("jarvis-wake-multi-{}", crate::settings::rand_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("oww.bin"), &feat).unwrap();
        std::fs::write(dir.join("wake_oww.bin"), &head).unwrap();

        let store = Store::open(dir.join("settings.json")).unwrap();
        let saved = crate::wake_profiles::save(&dir, "Орион", &head, &store).unwrap();
        store
            .update(|s| {
                s.profiles[0].wake_words = vec!["jarvis".into()];
                s.profiles.push(crate::settings::Profile {
                    id: "p2".into(),
                    name: "Орион AI".into(),
                    wake_words: vec![format!("profile:{}", saved.id)],
                    ..Default::default()
                });
                Ok::<(), std::io::Error>(())
            })
            .unwrap();

        let (listener, mut det) = Listener::new(&dir, &store, true);
        assert!(listener.ready.load(Ordering::Relaxed));
        assert_eq!(listener.phrase(), DEFAULT_PHRASE);
        assert_eq!(listener.phrases(), vec![DEFAULT_PHRASE.to_string(), "Орион".to_string()]);
        let (_, slots) = det.multi_oww.as_ref().unwrap();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0].profile_id.as_deref(), Some("p1"));
        assert!(slots[0].is_default);
        assert_eq!(slots[1].profile_id.as_deref(), Some("p2"));
        assert!(!slots[1].is_default);
        assert!(det.feed(&vec![0i16; 1280]).is_none());

        // When training plugin turns off, custom profile head unloads and default remains
        let _ = listener.take_reload(&dir, &store, false).unwrap();
        assert_eq!(listener.phrases(), vec![DEFAULT_PHRASE.to_string()]);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn oww_without_jarvis_owner_skips_builtin_jarvis() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let feat = std::fs::read(root.join("models/oww.bin")).unwrap();
        let head = std::fs::read(root.join("models/wake_oww.bin")).unwrap();

        let dir = std::env::temp_dir().join(format!("jarvis-wake-nojarvis-{}", crate::settings::rand_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("oww.bin"), &feat).unwrap();
        std::fs::write(dir.join("wake_oww.bin"), &head).unwrap();

        let store = Store::open(dir.join("settings.json")).unwrap();
        let saved = crate::wake_profiles::save(&dir, "Орион", &head, &store).unwrap();
        store
            .update(|s| {
                s.profiles[0].wake_words = vec!["alice".into()];
                s.profiles.push(crate::settings::Profile {
                    id: "p2".into(),
                    name: "Орион AI".into(),
                    wake_words: vec![format!("profile:{}", saved.id)],
                    ..Default::default()
                });
                Ok::<(), std::io::Error>(())
            })
            .unwrap();

        let (listener, det) = Listener::new(&dir, &store, true);
        assert!(listener.ready.load(Ordering::Relaxed));
        assert_eq!(listener.phrases(), vec!["Орион".to_string()]);
        let (_, slots) = det.multi_oww.as_ref().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].profile_id.as_deref(), Some("p2"));

        store
            .update(|s| {
                s.profiles[1].wake_words = vec!["yandex".into()];
                Ok::<(), std::io::Error>(())
            })
            .unwrap();
        listener.request_reload();
        let _ = listener.take_reload(&dir, &store, true).unwrap();
        assert!(!listener.ready.load(Ordering::Relaxed));
        assert!(listener.phrases().is_empty());

        std::fs::remove_dir_all(dir).unwrap();
    }
}
