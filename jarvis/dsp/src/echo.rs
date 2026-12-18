//! Остаточное эхо после VQE. Оба потока моно, 16 кГц.
const FRAME: usize = 320;

// Проверяем каждую задержку, включая нечётные. На первом проходе хватает
// каждого десятого отсчёта. Сдвиг на 3 бита оставляет запас для суммы
// 32 произведений в i32 даже на максимальной громкости.
#[inline(never)]
fn delay(mic: &[i16], reference: &[i16]) -> usize {
    let n = mic.len();
    let mut best = 0.0;
    let mut offset = 0;
    for (lag, block) in reference.windows(n).enumerate() {
        let (mut power, mut dot) = (0i32, 0i32);
        let mut i = 0;
        while i < n {
            let x = i32::from(block[i] >> 3);
            let y = i32::from(mic[i] >> 3);
            power += x * x;
            dot += x * y;
            i += 10;
        }
        let dot2 = (dot as f32) * (dot as f32);
        if power >= 16 * (n / 10) as i32 && dot2 > best * power as f32 {
            best = dot2 / power as f32;
            offset = lag;
        }
    }
    offset
}

// Уточняем задержку по полному кадру. Порог задаётся долей энергии,
// которую должна объяснять одна и та же копия голоса динамика.
fn matching_block<'a>(
    mic: &[i16],
    reference: &'a [i16],
    offset: usize,
    mut score: f64,
) -> Option<(usize, &'a [i16], f64)> {
    let n = mic.len();
    let mut best = None;
    for lag in offset.saturating_sub(2)..=(offset + 2).min(reference.len() - n) {
        let block = &reference[lag..lag + n];
        let r2 = dot(block, block);
        if r2 < (32 * 32 * n) as f64 {
            continue;
        }
        let cross = dot(block, mic);
        if cross * cross > score * r2 {
            score = cross * cross / r2;
            best = Some((lag, block, cross / r2));
        }
    }
    best
}

fn dot(a: &[i16], b: &[i16]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| i64::from(x) * i64::from(y))
        .sum::<i64>() as f64
}

// Сначала проверяем продолжение уже найденной копии. Позиция задаётся в
// отсчётах с начала воспроизведения, независимо от размеров пакетов плеера.
#[derive(Default)]
pub struct EchoCanceller {
    next: Option<u64>,
    reflection: Option<isize>,
}

impl EchoCanceller {
    /// `first` — номер первого отсчёта истории после ресемплинга в 16 кГц.
    /// Возвращает true, если в большей части пакета преобладало эхо.
    pub fn process(&mut self, input: &mut [i16], reference: &[i16], first: u64) -> bool {
        let mut matched = 0;
        for mic in input.chunks_mut(FRAME) {
            let n = mic.len();
            let predicted = self
                .next
                .and_then(|pos| pos.checked_sub(first))
                .filter(|&i| i + n as u64 <= reference.len() as u64)
                .map(|pos| pos as usize);
            self.next = self.next.map(|pos| pos + n as u64);
            if n < FRAME / 2 || n > reference.len() {
                continue;
            }
            let minimum = (32 * 32 * n) as f64;
            let energy = dot(mic, mic);
            if energy < minimum {
                continue;
            }
            let found = predicted
                .and_then(|i| matching_block(mic, reference, i, 0.52 * energy))
                .or_else(|| matching_block(mic, reference, delay(mic, reference), 0.45 * energy));
            let Some((lag, direct, gain)) = found else {
                continue;
            };
            self.next = Some(first + (lag + n) as u64);
            for (sample, &played) in mic.iter_mut().zip(direct) {
                *sample = (f64::from(*sample) - gain * f64::from(played)).round() as i16;
            }
            let residual = dot(mic, mic);
            // Не принимаем похожую гласную в произвольном месте ответа
            // за устойчивое эхо. При смене задержки нужна более точная копия.
            let stable = predicted.is_some_and(|i| i.abs_diff(lag) <= 320);
            if residual < (if stable { 0.34 } else { 0.15 }) * energy {
                matched += n;
            }
            if residual < minimum {
                continue;
            }
            // Ищем отражение только в пределах 40 мс от первой задержки.
            let start = lag.saturating_sub(640);
            let local = &reference[start..(lag + n + 640).min(reference.len())];
            let found = self
                .reflection
                .and_then(|d| (lag - start).checked_add_signed(d))
                .filter(|&i| i + n <= local.len())
                .and_then(|i| matching_block(mic, local, i, 0.28 * residual))
                .or_else(|| matching_block(mic, local, delay(mic, local), 0.42 * residual));
            let Some((i, reflected, _)) = found else {
                continue;
            };
            // Ортогонализация исключает повторное добавление прямого эха.
            let cross = dot(reflected, direct);
            let projection = cross / dot(direct, direct);
            let power = dot(reflected, reflected) - projection * cross;
            if power < minimum {
                continue;
            }
            self.reflection = Some((start + i) as isize - lag as isize);
            let scale = dot(mic, reflected) / power;
            for ((sample, &x), &y) in mic.iter_mut().zip(direct).zip(reflected) {
                let tail = f64::from(y) - projection * f64::from(x);
                *sample = (f64::from(*sample) - scale * tail).round() as i16;
            }
        }
        matched > input.len() / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(n: usize) -> Vec<i16> {
        let mut seed = 43u32;
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) as i16
            })
            .collect()
    }

    #[test]
    fn follows_two_paths_across_render_bursts_and_delay_changes() {
        let reference = render(22000);
        for size in [160, 320] {
            let mut filter = EchoCanceller::default();
            for frame in 0..30 {
                let pos = 1367 + frame * size + if frame < 15 { 0 } else { 809 };
                let first = frame / 4 * 4 * size;
                let mut mic: Vec<_> = (pos..pos + size)
                    .map(|i| reference[i] / 5 + reference[i - 157] / 18)
                    .collect();
                assert!(filter.process(&mut mic, &reference[first..first + 10240], first as u64));
                assert!(
                    dot(&mic, &mic) < 9.0 * size as f64,
                    "size={size}, frame={frame}"
                );
            }
        }
    }

    #[test]
    fn loud_unrelated_audio_and_missing_history_are_safe() {
        let reference = render(11000);
        let mut mic = reference[10400..10720].to_vec();
        let original = mic.clone();
        let mut filter = EchoCanceller::default();
        for history in [&reference[..0], &reference[..159], &reference[..10240]] {
            assert!(!filter.process(&mut mic, history, 0));
            assert_eq!(mic, original);
        }
        let mut full = [i16::MIN; 320];
        assert!(filter.process(&mut full, &[i16::MAX; 320], 0));
        assert_eq!(full, [0; 320]);
    }
}
