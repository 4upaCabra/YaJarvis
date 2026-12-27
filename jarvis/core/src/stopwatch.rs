use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Start,
    Pause,
    Resume,
    Reset,
    Status,
}

pub fn parse(text: &str) -> Option<Action> {
    let cmd = crate::fastcmd::canon_name(text);
    let cmd = cmd.strip_prefix("джарвис ").unwrap_or(&cmd);
    let cmd = cmd.strip_suffix(" пожалуйста").unwrap_or(cmd);
    let cmd = cmd.strip_prefix("пожалуйста ").unwrap_or(cmd);
    Some(match cmd {
        "запусти секундомер"
        | "включи секундомер"
        | "начни отсчет"
        | "запусти отсчет"
        | "включи отсчет"
        | "старт секундомера"
        | "секундомер старт" => Action::Start,
        "поставь секундомер на паузу"
        | "поставь на паузу секундомер"
        | "поставь отсчет на паузу"
        | "поставь на паузу отсчет"
        | "приостанови секундомер"
        | "секундомер пауза" => Action::Pause,
        "продолжи секундомер"
        | "возобнови секундомер"
        | "продолжай секундомер"
        | "продолжи отсчет"
        | "сними с паузы секундомер"
        | "сними секундомер с паузы" => Action::Resume,
        "останови секундомер"
        | "выключи секундомер"
        | "секундомер стоп"
        | "стоп секундомер"
        | "останови отсчет"
        | "сбрось секундомер"
        | "сбрось отсчет"
        | "обнули отсчет"
        | "обнули секундомер"
        | "сброс секундомера"
        | "секундомер сброс" => Action::Reset,
        "секундомер"
        | "покажи секундомер"
        | "сколько на секундомере"
        | "сколько времени на секундомере"
        | "сколько прошло на секундомере"
        | "сколько времени прошло на секундомере"
        | "что на секундомере" => Action::Status,
        _ => return None,
    })
}

#[derive(Default)]
struct State {
    started: Option<Instant>,
    accumulated: Duration,
    paused: Option<Instant>,
}

impl State {
    fn elapsed(&self, now: Instant) -> Duration {
        self.accumulated + self.started.map_or(Duration::ZERO, |start| now - start)
    }

    fn apply(&mut self, action: Action, now: Instant) -> String {
        match action {
            Action::Reset => {
                *self = Self::default();
                "Секундомер сброшен.".into()
            }
            Action::Start | Action::Resume if self.started.is_some() => {
                "Секундомер уже идёт.".into()
            }
            Action::Resume | Action::Pause | Action::Status
                if self.started.is_none() && self.paused.is_none() =>
            {
                "Секундомер не запущен.".into()
            }
            Action::Start | Action::Resume => {
                self.started = Some(now);
                if self.paused.take().is_some() {
                    "Продолжаю отсчёт.".into()
                } else {
                    "Секундомер запущен.".into()
                }
            }
            Action::Pause | Action::Status => {
                let elapsed = self.elapsed(now);
                if action == Action::Pause || self.paused.is_some() {
                    self.accumulated = elapsed;
                    self.started = None;
                    self.paused = Some(now);
                }
                let time = crate::timers::format_duration_spoken_ru(elapsed.as_secs() as i64);
                if self.paused.is_some() {
                    format!("Секундомер на паузе. {time}.")
                } else {
                    format!("На секундомере {time}.")
                }
            }
        }
    }

    fn digits(&self, now: Instant) -> Option<(u8, u8)> {
        if self.started.is_some()
            || self
                .paused
                .is_some_and(|at| now - at < Duration::from_secs(5))
        {
            Some(crate::led_midi::elapsed_digits(
                self.elapsed(now).as_secs_f64(),
            ))
        } else {
            None
        }
    }
}

#[derive(Default)]
pub struct Stopwatch(Mutex<State>);

impl Stopwatch {
    pub fn active(&self) -> bool {
        let state = self.0.lock().unwrap();
        state.started.is_some() || state.paused.is_some()
    }

    pub fn paused_at(&self) -> Option<Instant> {
        self.0.lock().unwrap().paused
    }

    pub fn resume_paused(&self, expected: Option<Instant>) -> Option<String> {
        let mut state = self.0.lock().unwrap();
        let paused = state.paused?;
        if expected.is_some_and(|at| at != paused) {
            return None;
        }
        Some(state.apply(Action::Resume, Instant::now()))
    }

    pub fn pause_running(&self) -> Option<String> {
        let mut state = self.0.lock().unwrap();
        state.started?;
        Some(state.apply(Action::Pause, Instant::now()))
    }

    pub fn reset_active(&self) -> Option<String> {
        let mut state = self.0.lock().unwrap();
        state.started.or(state.paused)?;
        Some(state.apply(Action::Reset, Instant::now()))
    }

    pub fn apply(&self, action: Action) -> String {
        self.0.lock().unwrap().apply(action, Instant::now())
    }

    pub fn digits(&self) -> Option<(u8, u8)> {
        self.0.lock().unwrap().digits(Instant::now())
    }

    pub fn snapshot(&self) -> serde_json::Value {
        let state = self.0.lock().unwrap();
        serde_json::json!({
            "running": state.started.is_some(),
            "paused": state.paused.is_some(),
            "elapsed_ms": state.elapsed(Instant::now()).as_millis(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwatch_voice_and_display() {
        let mut state = State::default();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert_eq!(parse("Джарвис, запусти секундомер!"), Some(Action::Start));
        assert_eq!(parse("Джарвис, начни отсчёт"), Some(Action::Start));
        assert_eq!(parse("начни отсчет"), Some(Action::Start));
        assert_eq!(parse("начни отсчёт на пять минут"), None);
        assert_eq!(parse("Джарвис. Поставь на паузу секундомер"), Some(Action::Pause));
        assert_eq!(parse("Сбрось секундомер"), Some(Action::Reset));
        assert_eq!(parse("Сбрось отсчёт"), Some(Action::Reset));
        assert_eq!(parse("стоп секундомер"), Some(Action::Reset));
        assert_eq!(parse("секундомер стоп"), Some(Action::Reset));
        assert_eq!(parse("стоп"), None);
        assert_eq!(parse("не запускай секундомер"), None);
        assert_eq!(parse("останови таймер"), None);
        state.apply(parse("запусти секундомер").unwrap(), start);
        state.apply(Action::Start, at(10));
        assert_eq!(state.digits(at(65)), Some((1, 5)));
        state.apply(parse("поставь секундомер на паузу").unwrap(), at(65));
        assert_eq!(state.digits(at(69)), Some((1, 5)));
        assert_eq!(state.digits(at(70)), None);
        assert!(
            state
                .apply(parse("сколько на секундомере").unwrap(), at(80))
                .contains("1 минута 5 секунд")
        );
        state.apply(parse("продолжи секундомер").unwrap(), at(90));
        assert_eq!(state.digits(at(91)), Some((1, 6)));
        assert_eq!(state.digits(at(3625)), Some((1, 0)));
        state.apply(parse("останови секундомер").unwrap(), at(3626));
        assert_eq!(state.digits(at(3626)), None);
        assert_eq!(state.elapsed(at(3627)), Duration::ZERO);
    }
}
