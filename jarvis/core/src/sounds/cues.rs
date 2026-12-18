//! Один выход ALSA на серию сигналов. Новое нажатие вступает в следующий блок PCM.
use super::{DecodedSound, NATIVE_RATE, Sound};
use crate::audio::Player;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FRAME: usize = NATIVE_RATE / 100;
const VOICES: usize = 12;

#[derive(Default)]
pub(crate) struct Mixer(Mutex<Mix>);

#[derive(Default)]
struct Mix {
    active: bool,
    tracks: Vec<(Arc<DecodedSound>, usize)>,
}

impl Mix {
    /// The caller that starts the first track owns the output until it drains.
    fn push(&mut self, clip: Arc<DecodedSound>) -> bool {
        if self.tracks.len() == VOICES {
            self.tracks.remove(0);
        }
        self.tracks.push((clip, 0));
        !std::mem::replace(&mut self.active, true)
    }

    fn render(&mut self, out: &mut [i16; FRAME]) -> bool {
        if self.tracks.is_empty() {
            out.fill(0);
            return false;
        }
        let mut sum = [0i32; FRAME];
        self.tracks.retain_mut(|(clip, pos)| {
            let tail = &clip.pcm[*pos..];
            for (dst, sample) in sum.iter_mut().zip(tail) {
                *dst += i32::from(*sample);
            }
            *pos += tail.len().min(FRAME);
            *pos < clip.pcm.len()
        });
        // Keep a single clip bit-exact. Compress only peaks exceeding the PCM range.
        let peak = sum.iter().map(|x| x.abs()).max().unwrap_or(0);
        for (dst, x) in out.iter_mut().zip(sum) {
            *dst = if peak <= 32768 {
                x.min(32767) as i16
            } else {
                (i64::from(x) * 32767 / i64::from(peak)) as i16
            };
        }
        true
    }
}

fn clip(kind: Sound, step: Option<(f64, i64)>) -> Arc<DecodedSound> {
    let source = super::load(kind, NATIVE_RATE);
    if source.native && source.rate == NATIVE_RATE {
        return source;
    }
    let pcm = if let Some((level, dir)) = step.filter(|_| !source.native) {
        crate::engine::volume_tick(level, dir, NATIVE_RATE)
    } else {
        let mut pcm = super::resample_linear(&source.pcm, source.rate, NATIVE_RATE);
        if !source.native {
            let mut limiter = jarvis_dsp::audio::Limiter::new(NATIVE_RATE);
            for sample in &mut pcm {
                *sample = limiter.next_f32(*sample as f32 * crate::audio::PLAY_GAIN as f32);
            }
        }
        pcm
    };
    Arc::new(DecodedSound {
        pcm,
        rate: NATIVE_RATE,
        native: true,
    })
}

impl Mixer {
    pub fn submit(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        data: PathBuf,
        kind: Sound,
        step: Option<(f64, i64)>,
    ) {
        let mixer = self.clone();
        rt.spawn_blocking(move || {
            let sound = clip(kind, step);
            if !mixer.0.lock().unwrap().push(sound) {
                return;
            }
            loop {
                if let Err(e) = mixer.play(&data) {
                    log::warn!("сигналы: {e}");
                    *mixer.0.lock().unwrap() = Mix::default();
                    return;
                }
                // A new cue can arrive while aplay drains. Never race it with a second aplay.
                let mut mix = mixer.0.lock().unwrap();
                if mix.tracks.is_empty() {
                    mix.active = false;
                    return;
                }
            }
        });
    }

    fn play(&self, data: &Path) -> Result<(), String> {
        let player = Player::new(data, Box::new(|| 50), Box::new(|| 1.0));
        player
            .start_with_role(NATIVE_RATE, crate::bluetooth::AudioRole::SystemSound)
            .map_err(|e| e.to_string())?;
        player.set_direct(true);
        let mut frame = [0; FRAME];
        let mut next = Instant::now();
        let mut idle = 0;
        // A little pre-roll wakes the amplifier. Pace writes so new tracks can join
        // before the tail of the previous signal has reached the output.
        player.write(&[0; FRAME * 2])?;
        loop {
            if self.0.lock().unwrap().render(&mut frame) {
                idle = 0;
            } else {
                idle += 1;
                if idle > 12 {
                    break;
                }
            }
            if let Err(e) = player.write(&frame) {
                player.stop(true);
                return Err(e.into());
            }
            next += Duration::from_millis(10);
            let now = Instant::now();
            std::thread::sleep(next.saturating_duration_since(now));
            next = next.max(now);
        }
        player
            .finish_checked(Duration::from_secs(2))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(value: i16, len: usize) -> Arc<DecodedSound> {
        Arc::new(DecodedSound {
            pcm: vec![value; len],
            rate: NATIVE_RATE,
            native: true,
        })
    }

    #[test]
    fn repeats_start_next_frame_and_leave_each_tail_intact() {
        let mut mix = Mix::default();
        let mut out = [0; FRAME];
        let sound = tone(2300, FRAME * 2 + 5);
        assert!(mix.push(sound.clone()));
        assert!(mix.render(&mut out));
        assert_eq!(out, [2300; FRAME]);
        assert!(!mix.push(sound));
        assert!(mix.render(&mut out));
        assert_eq!(out, [4600; FRAME]);
        assert!(!mix.push(tone(-100, 6)));
        assert!(mix.render(&mut out));
        assert_eq!(&out[..7], &[4500, 4500, 4500, 4500, 4500, 2200, 2300]);
        assert!(mix.render(&mut out));
        assert_eq!(&out[..6], &[2300, 2300, 2300, 2300, 2300, 0]);
        assert!(!mix.render(&mut out));
        assert_eq!(out, [0; FRAME]);
        assert!(!mix.push(tone(i16::MIN, 1)));
        assert!(mix.render(&mut out));
        assert_eq!(out[0], i16::MIN);
    }

    #[test]
    fn rapid_steps_bound_the_mix_and_keep_the_newest_without_overflow() {
        let mut mix = Mix::default();
        let mut out = [0; FRAME];
        for i in 0..50 {
            mix.push(tone(
                if i == 49 { i16::MIN } else { i16::MAX },
                if i == 49 { 2 } else { 1 },
            ));
        }
        assert_eq!(mix.tracks.len(), VOICES);
        assert!(mix.render(&mut out));
        assert_eq!(out[0], i16::MAX);
        assert!(out[1] < 0);
        assert!(!mix.render(&mut out));
    }
}
