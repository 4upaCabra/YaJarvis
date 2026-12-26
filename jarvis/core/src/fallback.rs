//! Запасной ассистент: отвечает, пока у основного лимит или его сервис недоступен.
//! Одна ступень: запасной запасного не вызывается, поэтому круга не бывает.

use crate::settings::{Profile, Settings};
use crate::voice_error::{FailureKind, VoiceFailure};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Mutex,
    time::{Duration, Instant},
};

const MINUTE: Duration = Duration::from_secs(60);

struct Pause {
    until: Instant,
    /// Отпечаток настроек: новый ключ или другая модель снимают паузу сразу.
    setup: u64,
    failure: VoiceFailure,
}

#[derive(Default)]
pub struct Pauses(Mutex<HashMap<String, Pause>>);

/// Динамик и запрет промпта другой ассистент не исправит (промпт обычно общий).
fn helps(kind: FailureKind) -> bool {
    !matches!(kind, FailureKind::AudioError | FailureKind::PolicyBlocked)
}

/// Сколько не обращаться к отказавшему сервису.
fn rest(failure: &VoiceFailure) -> Duration {
    use FailureKind::*;
    let limited = matches!(failure.kind, QuotaMinute | QuotaDaily | QuotaUnknown | ChatGptVoiceLimit | BillingRequired);
    let told = failure.retry_after_s.or_else(|| {
        failure.reset_at.map(|at| (at - crate::chatgpt_accounts::now()).max(0) as u64)
    });
    match told {
        Some(secs) => Duration::from_secs(secs).clamp(MINUTE, 60 * MINUTE),
        None if limited => 10 * MINUTE,
        None => MINUTE,
    }
}

fn setup(s: &Settings, p: &Profile) -> u64 {
    let mut h = DefaultHasher::new();
    serde_json::to_string(p).unwrap_or_default().hash(&mut h);
    (&s.openai_key, &s.gemini_key, &s.gemini_keys, &s.grok_key, &s.elevenlabs_key, &s.chatgpt_active).hash(&mut h);
    h.finish()
}

/// Назначенный запасной: существует и это не он сам.
pub fn assigned<'a>(s: &'a Settings, id: &str) -> Option<&'a Profile> {
    let p = s.profiles.iter().find(|p| p.id == id)?;
    s.profiles.iter().find(|f| !p.fallback.is_empty() && f.id == p.fallback && f.id != p.id)
}

/// Ассистента удалили: ссылок на него не остаётся.
pub fn forget(s: &mut Settings, id: &str) {
    for p in s.profiles.iter_mut().filter(|p| p.fallback == id) {
        p.fallback.clear();
    }
}

impl Pauses {
    fn resting(&self, s: &Settings, id: &str, now: Instant) -> bool {
        let Some(p) = s.profiles.iter().find(|p| p.id == id) else { return false };
        let mut all = self.0.lock().unwrap();
        if all.get(id).is_some_and(|x| x.until > now && x.setup == setup(s, p)) {
            return true;
        }
        all.remove(id);
        false
    }

    fn free(&self, s: &Settings, id: &str, now: Instant, ready: &dyn Fn(&Profile) -> bool) -> Option<String> {
        let f = assigned(s, id)?;
        (!self.resting(s, &f.id, now) && ready(f)).then(|| f.id.clone())
    }

    /// Кому отдать обращение к `id` прямо сейчас. `None`: ему самому.
    pub fn instead_of(&self, s: &Settings, id: &str, now: Instant, ready: &dyn Fn(&Profile) -> bool) -> Option<String> {
        self.resting(s, id, now).then(|| self.free(s, id, now, ready)).flatten()
    }

    /// `id` отказал: запомнить паузу и вернуть, кто может ответить на тот же вопрос.
    pub fn failed(&self, s: &Settings, id: &str, failure: &VoiceFailure, now: Instant, ready: &dyn Fn(&Profile) -> bool) -> Option<String> {
        if failure.expected || !helps(failure.kind) {
            return None;
        }
        let p = s.profiles.iter().find(|p| p.id == id)?;
        let pause = Pause { until: now + rest(failure), setup: setup(s, p), failure: failure.clone() };
        self.0.lock().unwrap().insert(id.into(), pause);
        self.free(s, id, now, ready)
    }

    pub fn answered(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }

    /// Почему молчит основной: эту причину и называем, если не смог и запасной.
    pub fn reason(&self, id: &str) -> Option<VoiceFailure> {
        self.0.lock().unwrap().get(id).map(|p| p.failure.clone())
    }
}

/// Звук разговора, пока ассистент ещё не ответил: если он откажет, это услышит запасной.
#[derive(Default)]
pub struct Replay {
    pcm: Vec<i16>,
    /// Сколько отсчётов с начала мог звучать отклик («Да?»).
    pub echo: usize,
}

impl Replay {
    const MAX: usize = 30 * crate::engine::RATE;

    pub fn new(pcm: Vec<i16>, echo: usize) -> Self {
        Self { pcm, echo }
    }

    pub fn push(&mut self, pcm: &[i16]) {
        let room = Self::MAX.saturating_sub(self.pcm.len());
        self.pcm.extend_from_slice(&pcm[..pcm.len().min(room)]);
    }

    pub fn into_pcm(self) -> Vec<i16> {
        self.pcm
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_error::{Stage, classify};

    fn settings() -> Settings {
        let p = |id: &str, fallback: &str| Profile { id: id.into(), name: id.into(), fallback: fallback.into(), ..Default::default() };
        Settings { profiles: vec![p("main", "spare"), p("spare", "third"), p("third", ""), p("self", "self"), p("lost", "deleted")], ..Default::default() }
    }
    fn fail(raw: &str) -> VoiceFailure { classify("chatgpt", Stage::Connect, raw, None, false) }
    const YES: &dyn Fn(&Profile) -> bool = &|_| true;

    #[test]
    fn every_outage_hands_the_question_over_but_speaker_and_policy_do_not() {
        let s = settings();
        for raw in ["HTTP 429 [retry=35s]", "voice_usage_limit_reached", "HTTP 402", "HTTP 401", "HTTP 403", "location is not supported",
            "vpn: нет узла", "timed out", "[rtc_ice_dtls] нет связи", "HTTP 404"] {
            assert_eq!(Pauses::default().failed(&s, "main", &fail(raw), Instant::now(), YES).as_deref(), Some("spare"), "{raw}");
        }
        let missing = classify("gemini", Stage::Config, "Нет ключа Gemini", None, false);
        assert_eq!(Pauses::default().failed(&s, "main", &missing, Instant::now(), YES).as_deref(), Some("spare"));
        for f in [classify("chatgpt", Stage::Audio, "aplay", None, false), fail("violates our content policy")] {
            let pauses = Pauses::default();
            assert_eq!(pauses.failed(&s, "main", &f, Instant::now(), YES), None, "{f:?}");
            assert_eq!(pauses.instead_of(&s, "main", Instant::now(), YES), None);
        }
    }

    #[test]
    fn main_rests_as_long_as_the_service_said_and_then_returns() {
        let s = settings();
        for (raw, secs) in [("HTTP 429 [retry=5s]", 60), ("HTTP 429 [retry=1200s]", 1200), ("HTTP 429 [retry=80000s]", 3600),
            ("HTTP 429", 600), ("HTTP 402", 600), ("timed out", 60)] {
            let (pauses, now) = (Pauses::default(), Instant::now());
            pauses.failed(&s, "main", &fail(raw), now, YES);
            let at = |n: u64| pauses.instead_of(&s, "main", now + Duration::from_secs(n), YES);
            assert_eq!(at(secs - 1).as_deref(), Some("spare"), "{raw}");
            assert_eq!(at(secs), None, "{raw}");
        }
        let mut daily = fail("HTTP 429");
        daily.reset_at = Some(crate::chatgpt_accounts::now() + 1800);
        assert!(rest(&daily).as_secs().abs_diff(1800) <= 2);
    }

    #[test]
    fn a_good_answer_or_new_settings_end_the_rest() {
        let mut s = settings();
        let (pauses, now) = (Pauses::default(), Instant::now());
        pauses.failed(&s, "main", &fail("HTTP 429"), now, YES);
        pauses.answered("main");
        assert_eq!(pauses.instead_of(&s, "main", now, YES), None);
        pauses.failed(&s, "main", &fail("HTTP 429"), now, YES);
        s.profiles[0].live_model = "другая".into();
        assert_eq!(pauses.instead_of(&s, "main", now, YES), None);
        pauses.failed(&s, "main", &fail("HTTP 429"), now, YES);
        s.volume += 1;
        assert!(pauses.instead_of(&s, "main", now, YES).is_some(), "громкость паузу не снимает");
        s.gemini_keys.push("новый".into());
        assert_eq!(pauses.instead_of(&s, "main", now, YES), None);
    }

    #[test]
    fn there_is_one_step_and_never_a_circle() {
        let mut s = settings();
        let (pauses, now) = (Pauses::default(), Instant::now());
        assert_eq!(pauses.failed(&s, "self", &fail("HTTP 429"), now, YES), None);
        assert_eq!(pauses.failed(&s, "lost", &fail("HTTP 429"), now, YES), None);
        assert_eq!(pauses.failed(&s, "third", &fail("HTTP 429"), now, YES), None);
        s.profiles[1].fallback = "main".into();
        assert_eq!(pauses.failed(&s, "main", &fail("HTTP 429"), now, YES).as_deref(), Some("spare"));
        // Запасной тоже отказал: обращение снова у основного, с его причиной.
        assert_eq!(pauses.failed(&s, "spare", &fail("timed out"), now, YES), None);
        assert_eq!(pauses.instead_of(&s, "main", now, YES), None);
        assert_eq!(pauses.reason("main").unwrap().kind, FailureKind::QuotaUnknown);
        assert_eq!(pauses.reason("third-not-failed").map(|f| f.kind), None);
    }

    #[test]
    fn a_spare_that_is_not_set_up_is_not_called() {
        let s = settings();
        let (pauses, now) = (Pauses::default(), Instant::now());
        let no: &dyn Fn(&Profile) -> bool = &|_| false;
        assert_eq!(pauses.failed(&s, "main", &fail("HTTP 429"), now, no), None);
        assert_eq!(pauses.instead_of(&s, "main", now, no), None);
        assert!(pauses.instead_of(&s, "main", now, YES).is_some());
    }

    #[test]
    fn replay_is_bounded() {
        let mut r = Replay::new(vec![1; 10], 4);
        for _ in 0..40 { r.push(&vec![2; crate::engine::RATE]); }
        assert_eq!(r.echo, 4);
        let pcm = r.into_pcm();
        assert_eq!(pcm.len(), Replay::MAX);
        assert_eq!(&pcm[..11], &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2]);
    }
}
