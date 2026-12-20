//! Автоусиление голоса для звонка между колонками. Дальний микрофон слышит говорящего
//! тихо (−35…−45 дБFS), поэтому речь подтягиваем к ровному уровню, а паузы и фон не
//! раздуваем: усиление растёт только на речи и плавно, падает быстро. Выход ограничен
//! мягким лимитером без щелчков.

/// Кадр 10 мс при 16 кГц.
const FRAME: usize = 160;
/// Целевой уровень речи (RMS) ≈ −16 дБFS.
const TARGET_RMS: f32 = 5200.0;
/// Не громче +24 дБ: иначе шум комнаты в паузах между словами становится заметен.
const MAX_GAIN: f32 = 16.0;
const MIN_GAIN: f32 = 1.0;
/// Ниже этого уровня кадр — тишина или остаток шумодава, усиление не трогаем.
const SPEECH_FLOOR: f32 = 120.0;
/// Рост усиления за кадр (медленно, ~1.5 с на 20 дБ) и спад (быстро, ~50 мс).
const RISE: f32 = 0.012;
const FALL: f32 = 0.25;
/// Порог мягкого ограничителя.
const KNEE: f32 = 24000.0;

pub struct Agc {
    gain: f32,
    /// Медленная оценка фона: речь должна быть заметно громче.
    floor: f32,
    pending: Vec<i16>,
}

impl Default for Agc {
    fn default() -> Self {
        Self::new()
    }
}

impl Agc {
    pub fn new() -> Self {
        Self { gain: 4.0, floor: SPEECH_FLOOR, pending: Vec::with_capacity(FRAME * 2) }
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Обрабатывает кусок любой длины. Отдаёт столько же отсчётов, сколько набралось
    /// целых кадров; остаток ждёт следующего куска.
    pub fn process(&mut self, input: &[i16], out: &mut Vec<i16>) {
        out.clear();
        self.pending.extend_from_slice(input);
        let whole = self.pending.len() / FRAME * FRAME;
        for frame in self.pending[..whole].chunks_exact(FRAME) {
            let rms = (frame.iter().map(|&s| f32::from(s) * f32::from(s)).sum::<f32>() / FRAME as f32).sqrt();
            // фон отслеживаем по тихим кадрам: вниз сразу, вверх медленно
            if rms < self.floor {
                self.floor = rms.max(20.0);
            } else {
                self.floor += (rms - self.floor) * 0.001;
            }
            let speech = rms > SPEECH_FLOOR && rms > self.floor * 2.5;
            if speech {
                let want = (TARGET_RMS / rms).clamp(MIN_GAIN, MAX_GAIN);
                let k = if want < self.gain { FALL } else { RISE };
                self.gain += (want - self.gain) * k;
            }
            // громкий кадр не должен уйти в перегруз, даже если речь ещё не распознана
            let peak = frame.iter().map(|&s| f32::from(s).abs()).fold(0.0, f32::max);
            if peak * self.gain > 32000.0 * 1.5 {
                self.gain = (32000.0 * 1.5 / peak.max(1.0)).max(MIN_GAIN);
            }
            let g = self.gain;
            out.extend(frame.iter().map(|&s| limit(f32::from(s) * g)));
        }
        self.pending.drain(..whole);
    }
}

/// Мягкое ограничение выше KNEE: асимптотически к 32767, без жёсткого среза.
fn limit(x: f32) -> i16 {
    let a = x.abs();
    let y = if a <= KNEE {
        a
    } else {
        let room = 32767.0 - KNEE;
        KNEE + room * (1.0 - (-(a - KNEE) / room).exp())
    };
    (y.min(32767.0) * x.signum()) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, n: usize) -> Vec<i16> {
        (0..n)
            .map(|i| (amp * (std::f32::consts::TAU * 300.0 * i as f32 / 16000.0).sin()) as i16)
            .collect()
    }

    fn rms(x: &[i16]) -> f32 {
        (x.iter().map(|&s| f32::from(s) * f32::from(s)).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn quiet_far_speech_is_raised_towards_target() {
        let mut agc = Agc::new();
        let mut out = Vec::new();
        let mut last = Vec::new();
        // ~ −38 дБFS речь слогами по 250 мс с паузами, как живая, в течение 3 с
        for _ in 0..8 {
            for chunk in tone(550.0, 4000).chunks(320) {
                agc.process(chunk, &mut out);
                last.clone_from(&out);
            }
            for chunk in tone(20.0, 1600).chunks(320) {
                agc.process(chunk, &mut out);
            }
        }
        let level = rms(&last);
        assert!(level > 3500.0 && level < 7000.0, "уровень {level}");
        assert!(agc.gain() > 8.0);
    }

    #[test]
    fn loud_speech_is_not_clipped_and_silence_keeps_gain() {
        let mut agc = Agc::new();
        let mut out = Vec::new();
        for chunk in tone(30000.0, 16000).chunks(160) {
            agc.process(chunk, &mut out);
            assert!(out.iter().all(|&s| s.unsigned_abs() <= 32767));
        }
        assert!(agc.gain() < 1.2);
        let before = agc.gain();
        for chunk in vec![0i16; 16000].chunks(160) {
            agc.process(chunk, &mut out);
        }
        assert_eq!(agc.gain(), before, "в тишине усиление не растёт");
    }

    #[test]
    fn keeps_sample_count_across_odd_chunks() {
        let mut agc = Agc::new();
        let mut out = Vec::new();
        let mut total = 0;
        for chunk in tone(1000.0, 1000).chunks(77) {
            agc.process(chunk, &mut out);
            total += out.len();
        }
        assert_eq!(total, 1000 / FRAME * FRAME);
    }
}
