//! Дополнительная очистка сигнала после аппаратного VQE. Работает на моно 16 кГц.
//! Модели активации остаются на своих исходных каналах.
use super::{BargeGate, RATE};

pub(super) struct Cleanup {
    last: f32,
    hp: f32,
    gain: f32,
}

impl Default for Cleanup {
    fn default() -> Self {
        Self {
            last: 0.,
            hp: 0.,
            gain: 1.,
        }
    }
}

impl Cleanup {
    // Suppress steady low-frequency rumble, then attenuate only frames close
    // to the measured room floor. Fast attack preserves quiet word onsets.
    pub(super) fn process(&mut self, pcm: &mut [i16], background: f32, speech: bool) {
        for frame in pcm.chunks_mut(RATE / 100) {
            let mut power = 0f32;
            for x in frame.iter_mut() {
                let v = f32::from(*x);
                self.hp = 0.971 * (self.hp + v - self.last);
                self.last = v;
                power += self.hp * self.hp;
                *x = self.hp as i16;
            }
            let rms = (power / frame.len() as f32).sqrt();
            let floor = background.clamp(5., 100.) * 1.25;
            let target = if speech {
                1.
            } else {
                (rms / floor - 1.).clamp(0.14, 1.)
            };
            let speed = if target > self.gain { 0.06 } else { 0.002 };
            for sample in frame {
                self.gain += (target - self.gain) * speed;
                *sample = (f32::from(*sample) * self.gain) as i16;
            }
        }
    }
}

// A second cue for soft speech: repeated glottal pulses across a 20 ms window.
// Reject constant hum, DC, unvoiced noise and isolated peaks. This does not
// identify a speaker and never replaces the explicit microphone mute.
pub(super) fn voiced(pcm: &[i16]) -> bool {
    if pcm.len() < RATE / 100 {
        return false;
    }
    let level = BargeGate::rms(pcm);
    let peak = super::peak(pcm);
    if level < 40. || peak < 1.62 * level || peak > 7. * level {
        return false;
    }
    let crossings = pcm.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count();
    if crossings < 2 || crossings > pcm.len() / 4 {
        return false;
    }
    for lag in (RATE / 380..=(RATE / 75).min(pcm.len() * 2 / 3)).step_by(2) {
        let (mut ab, mut aa, mut bb) = (0i64, 0i64, 0i64);
        for (&a, &b) in pcm[lag..].iter().zip(pcm).step_by(3) {
            let (a, b) = (i64::from(a), i64::from(b));
            ab += a * b;
            aa += a * a;
            bb += b * b;
        }
        if ab > 0 && (ab as f64).powi(2) > 0.38 * aa as f64 * bb as f64 {
            return true;
        }
    }
    false
}

// Гласные отделены согласными и паузами. Ищем несколько звучных отрезков
// в последних 300 мс, даже если ни один не тянется непрерывно целую четверть секунды.
#[derive(Default)]
pub(super) struct SpeechWindow {
    recent: Vec<i16>,
    frames: std::collections::VecDeque<(usize, bool, bool)>,
    samples: usize,
    floor: f64,
}

impl SpeechWindow {
    pub(super) const KEEP: usize = RATE * 300 / 1000;

    pub(super) fn observe(&mut self, pcm: &[i16], human: bool, echo: bool) -> (bool, bool, f64) {
        let mut threshold = 0.;
        let mut pitched = false;
        for chunk in pcm.chunks(RATE / 100) {
            let n = chunk.len();
            let expired = (self.recent.len() + n).saturating_sub(RATE / 50);
            self.recent.drain(..expired);
            self.recent.extend_from_slice(chunk);
            let level = BargeGate::rms(chunk);
            threshold = if human {
                (self.floor * 2.4).max(36.)
            } else {
                (self.floor * 3.).max(46.)
            };
            let active = !echo && level > threshold;
            let pulse = active && voiced(&self.recent);
            pitched |= pulse;
            // Learn the residual floor from gaps. A plosive must not raise
            // the threshold for the following quiet vowel.
            if !pulse {
                let change = (level - self.floor).clamp(-self.floor, self.floor.max(12.));
                self.floor += change * if change < 0. { 0.10 } else { 0.035 };
            }
            self.frames.push_back((n, active, pulse));
            self.samples += n;
            while self.samples > Self::KEEP {
                self.samples -= self.frames.pop_front().unwrap().0;
            }
        }
        let (mut sound, mut voice) = (0, 0);
        for &(n, active, pulse) in &self.frames {
            if active {
                sound += n;
            }
            if pulse {
                voice += n;
            }
        }
        let ms = RATE / 1000;
        let confirmed = if human {
            (voice >= 50 * ms && sound >= 70 * ms) || (voice >= 30 * ms && sound >= 100 * ms)
        } else {
            voice >= 70 * ms && sound >= 90 * ms
        };
        (confirmed, pitched, threshold)
    }

    pub(super) fn clear(&mut self) {
        self.frames.clear();
        self.recent.clear();
        self.samples = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::BargeFrame;
    use std::time::{Duration, Instant};

    fn speech(i: usize) -> i16 {
        let t = i as f32 * std::f32::consts::TAU * 135. / RATE as f32;
        (125. * t.sin() + 85. * (2. * t).sin() + 58. * (3. * t).sin()) as i16
    }

    #[test]
    fn quiet_voice_during_reply_opens_without_a_blind_first_syllable() {
        for (frame, human) in [(160, true), (320, true), (320, false)] {
            let mut gate = BargeGate::default();
            let mut t = Instant::now();
            let mut opened = false;
            let mut expected = Vec::new();
            for index in 0..(RATE / 4 / frame) {
                let pcm: Vec<i16> = (index * frame..(index + 1) * frame).map(speech).collect();
                expected.extend_from_slice(&pcm);
                if let BargeFrame::Onset(v) = gate.filter(&pcm, t, human, false) {
                    assert_eq!(v, expected);
                    opened = true;
                    break;
                }
                t += Duration::from_secs_f64(frame as f64 / RATE as f64);
            }
            assert!(opened, "frame={frame}, human={human}");
        }
    }

    #[test]
    fn hum_noise_and_single_click_do_not_open_the_gate() {
        let mut gate = BargeGate::default();
        let mut t = Instant::now();
        let mut seed = 53u32;
        for i in 0..160 {
            let mut frame = [0; 320];
            for (j, x) in frame.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *x = if i < 80 {
                    (170. * (j as f32 * 0.03927).sin()) as i16
                } else {
                    ((seed >> 24) as i16 - 128) * 2
                };
            }
            if i == 42 {
                frame[88] = 27000;
            }
            assert!(!matches!(
                gate.filter(&frame, t, true, false),
                BargeFrame::Live | BargeFrame::Onset(_)
            ));
            t += Duration::from_millis(20);
        }
    }

    #[test]
    fn floor_is_attenuated_and_voice_recovers_without_a_cut() {
        let mut filter = Cleanup::default();
        let mut noise: Vec<i16> = [10, -12, 12, -10].repeat(1600);
        filter.process(&mut noise, 22., false);
        assert!(BargeGate::rms(&noise[5000..]) < 3.);
        let mut near: Vec<_> = (0..640).map(speech).collect();
        filter.process(&mut near, 22., false);
        assert!(BargeGate::rms(&near[160..]) > 85.);
    }

    #[test]
    fn short_syllables_across_unvoiced_gap_keep_the_consonants() {
        let mut gate = BargeGate::default();
        let mut t = Instant::now();
        let mut expected = Vec::new();
        for i in 0..16 {
            let part: Vec<i16> = (i * 160..(i + 1) * 160)
                .map(|n| {
                    if (4..9).contains(&i) {
                        (n % 11) as i16 - 5
                    } else {
                        speech(n)
                    }
                })
                .collect();
            expected.extend_from_slice(&part);
            if let BargeFrame::Onset(samples) = gate.filter(&part, t, true, false) {
                assert!(i >= 9);
                assert_eq!(samples, expected);
                return;
            }
            t += Duration::from_millis(10);
        }
        panic!("lost syllables separated by a 50 ms gap");
    }

    #[test]
    fn correlated_voice_cannot_trigger_barge_in_even_when_vad_fires() {
        let mut gate = BargeGate::default();
        let mut t = Instant::now();
        for i in 0..50 {
            let part: Vec<_> = (i * 320..(i + 1) * 320).map(speech).collect();
            assert!(matches!(
                gate.filter(&part, t, true, true),
                BargeFrame::Silence(320)
            ));
            t += Duration::from_millis(20);
        }
        gate.reset();
        for i in 0..4 {
            let part: Vec<_> = (i * 160..(i + 1) * 160).map(speech).collect();
            assert!(!matches!(
                gate.filter(&part, t, true, false),
                BargeFrame::Onset(_)
            ));
            t += Duration::from_millis(10);
        }
        gate.reset();
        assert!(matches!(
            gate.filter(&[0; 160], t, true, false),
            BargeFrame::Silence(160)
        ));
    }
}
