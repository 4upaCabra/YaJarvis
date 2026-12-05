//! Догнать микрофон после подключения разговора, не трогая речь.
//!
//! Пока звонок поднимается (2–3 с после слова), фраза копится в очереди. Раньше очередь
//! догонялась сжатием времени — речь уходила в модель в 1,5–1,9 раза быстрее, и первую фразу
//! после слова модель не разбирала. Теперь выбрасывается только тишина: длинные паузы
//! укорачиваются до KEEP_PAUSE, а сама речь идёт кадр за кадром как есть. Темп RTP не меняется.
//!
//! Тишину считаем по шуму этой же очереди, а не по нулям: живой микрофон нулей не даёт, и
//! раньше очередь не догонялась вовсе — весь разговор шёл с отставанием на время открытия звонка.
//! Порог низкий (до QUIET_MAX), чтобы тихая речь издалека не выпадала (#46).

const FRAME: usize = 320;
const BLOCK: usize = 80;
/// Догоняем, только если в очереди больше этого (60 мс): живой звук не трогаем.
const CATCH_UP_ABOVE: usize = 960;
/// Сколько тишины оставить перед речью и в паузе между словами (100 мс).
const KEEP_PAUSE: usize = 1_600;
/// Тишина — блок не громче шума очереди ×QUIET_RATIO (по RMS), но не выше QUIET_MAX:
/// тихая речь издалека громче. Ниже QUIET_MIN — тишина всегда (цифровая тишина, очень тихая комната).
const QUIET_RATIO: f64 = 2.5;
const QUIET_MIN: f64 = 24.0;
const QUIET_MAX: f64 = 160.0;

#[derive(Default)]
pub struct MicClock {
    pub skipped_zero_samples: usize,
    /// Порог тишины последнего догоняния (RMS) — для журнала.
    pub quiet_level: f64,
}

fn rms(block: &[i16]) -> f64 {
    (block.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / block.len().max(1) as f64).sqrt()
}

/// Порог тишины по очереди: шум — десятая доля самых тихих блоков.
fn quiet_threshold(queue: &[i16]) -> f64 {
    let mut levels: Vec<f64> = queue.chunks_exact(BLOCK).map(rms).collect();
    if levels.is_empty() {
        return QUIET_MIN;
    }
    levels.sort_by(f64::total_cmp);
    let floor = levels[levels.len() / 10];
    (floor * QUIET_RATIO).clamp(QUIET_MIN, QUIET_MAX)
}

fn quiet_lead(queue: &[i16], threshold: f64) -> usize {
    queue
        .chunks_exact(BLOCK)
        .take_while(|b| rms(b) <= threshold)
        .count()
        * BLOCK
}

impl MicClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take(&mut self, queue: &mut Vec<i16>) -> [i16; FRAME] {
        let mut frame = [0; FRAME];
        let mut skip = 0;
        if queue.len() > CATCH_UP_ABOVE {
            let threshold = quiet_threshold(queue);
            self.quiet_level = threshold;
            skip = quiet_lead(queue, threshold).saturating_sub(KEEP_PAUSE);
        }
        let count = (queue.len() - skip).min(FRAME);
        frame[..count].copy_from_slice(&queue[skip..skip + count]);
        self.skipped_zero_samples += skip;
        queue.drain(..skip + count);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(n: usize) -> Vec<i16> {
        (0..n).map(|i| ((i as f64 * std::f64::consts::TAU / 80.0).sin() * 5000.0) as i16).collect()
    }

    #[test]
    fn buffered_speech_is_sent_unchanged() {
        let speech = voice(32_000);
        let mut queue = speech.clone();
        let mut mic = MicClock::new();
        for i in 0..100 {
            let frame = mic.take(&mut queue);
            assert_eq!(frame[..], speech[i * FRAME..(i + 1) * FRAME], "кадр {i}");
        }
        assert!(queue.is_empty());
    }

    #[test]
    fn quiet_first_phrase_survives_connection_backlog() {
        let speech: Vec<_> = voice(16_000).into_iter().map(|v| v / 13).collect();
        let mut queue = speech.clone();
        let mut mic = MicClock::new();
        for expected in speech.chunks_exact(FRAME) {
            assert_eq!(&mic.take(&mut queue)[..], expected);
        }
    }

    #[test]
    fn leading_silence_shrinks_to_a_short_pause() {
        let mut queue = vec![0i16; 16_000];
        queue.extend(voice(3_200));
        let mut mic = MicClock::new();
        let mut out = vec![];
        while !queue.is_empty() {
            out.extend(mic.take(&mut queue));
        }
        let first_loud = out.iter().position(|v| *v != 0).unwrap();
        assert!(first_loud <= KEEP_PAUSE + BLOCK, "тишины перед речью осталось {first_loud}");
        let speech = voice(3_200);
        let start = out.len() - 3_200;
        assert_eq!(out[start..], speech[..], "речь не тронута");
    }

    #[test]
    fn long_pause_between_words_shrinks_short_pause_stays() {
        let mut queue = voice(3_200);
        queue.extend(vec![0i16; 9_600]); // 600 мс
        queue.extend(voice(3_200));
        queue.extend(vec![0i16; 800]); // 50 мс — не трогаем
        queue.extend(voice(1_600));
        let mut mic = MicClock::new();
        let mut out = vec![];
        while !queue.is_empty() {
            out.extend(mic.take(&mut queue));
        }
        // Последний кадр добит нулями до 20 мс.
        assert_eq!(out.len(), (3_200 + KEEP_PAUSE + 3_200 + 800 + 1_600_usize).div_ceil(FRAME) * FRAME);
    }

    fn noise(n: usize, amp: i16) -> Vec<i16> {
        let mut x: u32 = 12345;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((x >> 16) as i16 % (2 * amp + 1)) - amp
            })
            .collect()
    }

    #[test]
    fn room_noise_backlog_catches_up() {
        // 2,5 с шума комнаты, фраза, ещё шум: раньше ничего не выбрасывалось.
        let mut queue = noise(40_000, 40);
        queue.extend(voice(16_000).into_iter().map(|v| v / 13));
        queue.extend(noise(8_000, 40));
        let total = queue.len();
        let mut mic = MicClock::new();
        let mut sent = 0;
        while !queue.is_empty() {
            mic.take(&mut queue);
            sent += FRAME;
        }
        assert!(sent < total - 40_000, "очередь не догналась: отправлено {sent} из {total}");
        assert!(mic.skipped_zero_samples >= 40_000);
    }

    #[test]
    fn quiet_speech_in_noise_is_kept_whole() {
        let speech: Vec<_> = voice(16_000).into_iter().map(|v| v / 13).collect();
        let mut queue = noise(16_000, 40);
        queue.extend(speech.iter().copied());
        let mut mic = MicClock::new();
        let mut out = vec![];
        while !queue.is_empty() {
            out.extend(mic.take(&mut queue));
        }
        let start = out.len() - speech.len();
        assert_eq!(out[start..], speech[..], "тихая речь не тронута");
    }

    #[test]
    fn live_audio_is_never_skipped() {
        let mut mic = MicClock::new();
        let mut live = vec![0i16; 320];
        assert_eq!(mic.take(&mut live), [0; FRAME]);
        assert!(live.is_empty());
        let mut small = vec![0i16; CATCH_UP_ABOVE];
        mic.take(&mut small);
        assert_eq!(small.len(), CATCH_UP_ABOVE - FRAME);
    }
}
