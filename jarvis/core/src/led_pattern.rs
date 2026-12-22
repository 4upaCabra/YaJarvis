//! Чистый парсер `.led` анимаций прошивки колонки и подбор паттернов в runtime.
//! Файлы `.led` в репозиторий не копируются: читаются с колонки динамически из
//! `/data/opt/jarvisd/ledpatterns` (пользовательские) и `/system/vendor/quasar/ledpatterns`.

use crate::led::Mode;
use std::collections::HashMap;
use std::path::Path;

pub const OVERRIDE_PATTERNS_DIR: &str = "/data/opt/jarvisd/ledpatterns";
pub const VENDOR_PATTERNS_DIR: &str = "/system/vendor/quasar/ledpatterns";
pub const CLOCK_BINSCLED_DIR: &str = "/system/vendor/quasar/ledpatterns/clock";

const SMOOTH_STEP_MS: u32 = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct LedFrame {
    pub leds: Vec<[f64; 4]>,
    pub duration_ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LedPattern {
    // Кадры до loop проигрываются только при входе в режим.
    repeat: Option<(usize, u64)>,
    pub gamma: bool,
    pub frames: Vec<LedFrame>,
    pub total_ms: u64,
    pub max_luma: f64,
}

#[derive(Clone, Debug, Default)]
pub struct LedCatalog {
    pub listening: Option<LedPattern>,
    pub thinking: Option<LedPattern>,
    pub speaking: Option<LedPattern>,
    pub alarm: Option<LedPattern>,
    pub error: Option<LedPattern>,
    pub bluetooth: Option<LedPattern>,
    pub volume: Option<LedPattern>,
    pub available_names: Vec<String>,
    pub has_clock_binscled: bool,
}

fn parse_color(tok: &str) -> Option<[f64; 4]> {
    let s = tok.trim().trim_start_matches('#');
    if !matches!(s.len(), 6 | 8) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(s, 16).ok()?;
    let rgbw = if s.len() == 6 { value << 8 } else { value };
    Some(rgbw.to_be_bytes().map(|v| f64::from(v) / 255.0))
}

fn lerp<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn rgb([r, g, b, w]: [f64; 4]) -> [f64; 3] {
    [r, g, b].map(|c| (c + w).min(1.0))
}

fn push_transition(
    frames: &mut Vec<LedFrame>,
    next_frame: LedFrame,
    pending_smooth: Option<(bool, u32)>,
) {
    if let Some((log_mode, dur_ms)) = pending_smooth
        && dur_ms > 0
        && let Some(prev) = frames.last().cloned()
    {
        let steps = (dur_ms / SMOOTH_STEP_MS).clamp(1, 50);
        let step_ms = (dur_ms / steps).max(10);
        let width = prev.leds.len().max(next_frame.leds.len()).max(1);
        for s in 1..steps {
            let linear = s as f64 / steps as f64;
            let k = if log_mode {
                (1.0 + 9.0 * linear).ln() / 10.0f64.ln()
            } else {
                linear
            };
            let leds = (0..width)
                .map(|i| {
                    let a = prev.leds[i % prev.leds.len()];
                    let b = next_frame.leds[i % next_frame.leds.len()];
                    lerp(a, b, k)
                })
                .collect();
            frames.push(LedFrame {
                leds,
                duration_ms: step_ms,
            });
        }
    }
    frames.push(next_frame);
}

#[derive(Clone, Debug)]
enum ParsedLine {
    Loop,
    Gamma,
    Background,
    Smooth(bool, u32),
    Gradient([f64; 4], [f64; 4], u32),
    RawFrame(Vec<[f64; 4]>, u32),
}

pub fn parse_led(raw: &str) -> Option<LedPattern> {
    let mut items = Vec::new();
    let mut inferred_leds: usize = 0;

    for raw_line in raw.lines() {
        let no_comment = raw_line.split('#').next().unwrap_or("").trim();
        if no_comment.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = no_comment.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let head = tokens[0].to_ascii_lowercase();
        match head.as_str() {
            "loop" => items.push(ParsedLine::Loop),
            "gammacorrection" => items.push(ParsedLine::Gamma),
            "no_size_optimization" | "rotate" | "unfill" | "step1" | "step2" | "step3" => {}
            "smooth" => {
                if let Some(ms) = tokens.get(1).and_then(|s| s.parse::<u32>().ok()) {
                    items.push(ParsedLine::Smooth(false, ms.min(5000)));
                }
            }
            "logsmooth" => {
                if let Some(ms) = tokens.get(1).and_then(|s| s.parse::<u32>().ok()) {
                    items.push(ParsedLine::Smooth(true, ms.min(5000)));
                }
            }
            "background" => {
                if tokens.get(1).and_then(|s| parse_color(s)).is_some() {
                    items.push(ParsedLine::Background);
                }
            }
            "gradient" => {
                // gradient <pos0> <RRGGBB> <pos1> <RRGGBB> <duration_ms>
                if tokens.len() >= 6
                    && let (Some(c0), Some(c1), Some(dur)) = (
                        parse_color(tokens[2]),
                        parse_color(tokens[4]),
                        tokens[5].parse::<u32>().ok(),
                    )
                {
                    items.push(ParsedLine::Gradient(c0, c1, dur.clamp(10, 60_000)));
                }
            }
            _ => {
                if tokens.len() >= 2
                    && let Some(dur) = tokens.last().and_then(|s| s.parse::<u32>().ok())
                {
                    let mut leds = Vec::with_capacity(tokens.len() - 1);
                    let mut all_ok = true;
                    for tok in &tokens[..tokens.len() - 1] {
                        if let Some(rgb) = parse_color(tok) {
                            leds.push(rgb);
                        } else {
                            all_ok = false;
                            break;
                        }
                    }
                    if all_ok && !leds.is_empty() {
                        inferred_leds = inferred_leds.max(leds.len());
                        items.push(ParsedLine::RawFrame(leds, dur.clamp(10, 60_000)));
                    }
                }
            }
        }
    }

    let led_count = inferred_leds.max(3);
    let mut loop_at = None;
    let mut gamma = false;
    let mut pending_smooth: Option<(bool, u32)> = None;
    let mut frames = Vec::new();

    for item in items {
        match item {
            ParsedLine::Loop => loop_at = Some(frames.len()),
            ParsedLine::Gamma => gamma = true,
            ParsedLine::Background => {}
            ParsedLine::Smooth(log_mode, ms) => {
                pending_smooth = (ms > 0).then_some((log_mode, ms));
            }
            ParsedLine::Gradient(c0, c1, dur) => {
                let leds: Vec<[f64; 4]> = (0..led_count)
                    .map(|i| {
                        let t = if led_count <= 1 {
                            0.0
                        } else {
                            i as f64 / (led_count - 1) as f64
                        };
                        lerp(c0, c1, t)
                    })
                    .collect();
                let smooth = pending_smooth.take();
                push_transition(
                    &mut frames,
                    LedFrame {
                        leds,
                        duration_ms: dur,
                    },
                    smooth,
                );
            }
            ParsedLine::RawFrame(leds, dur) => {
                let smooth = pending_smooth.take();
                push_transition(
                    &mut frames,
                    LedFrame {
                        leds,
                        duration_ms: dur,
                    },
                    smooth,
                );
            }
        }
    }

    if frames.is_empty() {
        return None;
    }

    let total_ms: u64 = frames.iter().map(|f| u64::from(f.duration_ms)).sum();
    let repeat = loop_at.map(|i| {
        let start = if i < frames.len() { i } else { 0 };
        let ms = frames[..start].iter().map(|f| u64::from(f.duration_ms)).sum();
        (start, ms)
    });
    let max_luma = frames
        .iter()
        .flat_map(|f| f.leds.iter())
        .map(|rgbw| rgbw.iter().copied().fold(0.0, f64::max))
        .fold(0.0f64, f64::max)
        .max(0.05);

    Some(LedPattern {
        repeat,
        gamma,
        frames,
        total_ms: total_ms.max(10),
        max_luma,
    })
}

fn resample_groups(leds: &[[f64; 4]], out_groups: usize) -> Vec<[f64; 3]> {
    let n = out_groups.max(1);
    if leds.is_empty() {
        return vec![[0.0; 3]; n];
    }
    if leds.len() == n {
        return leds.iter().copied().map(rgb).collect();
    }
    if leds.len() == 1 {
        return vec![rgb(leds[0]); n];
    }
    let m = leds.len();
    (0..n)
        .map(|g| {
            let pos = g as f64 * m as f64 / n as f64;
            let idx = (pos.floor() as usize) % m;
            let next = (idx + 1) % m;
            let frac = pos - pos.floor();
            lerp(rgb(leds[idx]), rgb(leds[next]), frac)
        })
        .collect()
}

impl LedPattern {
    fn position(&self, elapsed_ms: u64) -> Option<(usize, f64)> {
        let pos = if elapsed_ms < self.total_ms {
            elapsed_ms
        } else {
            let (_, start) = self.repeat?;
            start + (elapsed_ms - start) % (self.total_ms - start)
        };
        let mut cursor = 0u64;
        let mut idx = 0usize;
        let mut frac = 0.0f64;
        for (i, frame) in self.frames.iter().enumerate() {
            let dur = u64::from(frame.duration_ms.max(1));
            if pos < cursor + dur || i + 1 == self.frames.len() {
                idx = i;
                frac = ((pos - cursor) as f64 / dur as f64).clamp(0.0, 1.0);
                break;
            }
            cursor += dur;
        }
        Some((idx, frac))
    }

    /// Покадровый RGBW без интерполяции и пересчёта геометрии панели.
    pub fn frame_at(&self, elapsed_ms: u64) -> Option<&LedFrame> {
        let (idx, _) = self.position(elapsed_ms)?;
        self.frames.get(idx)
    }

    pub fn sample(&self, elapsed_ms: u64, out_groups: usize) -> Option<Vec<[f64; 3]>> {
        let (idx, frac) = self.position(elapsed_ms)?;
        let cur = resample_groups(&self.frames[idx].leds, out_groups);
        let next_idx = if idx + 1 < self.frames.len() {
            idx + 1
        } else if let Some((start, _)) = self.repeat {
            start
        } else {
            return Some(cur);
        };
        let next = resample_groups(&self.frames[next_idx].leds, out_groups);
        Some(
            cur.into_iter()
                .zip(next)
                .map(|(a, b)| lerp(a, b, frac))
                .collect(),
        )
    }

    pub fn sample_volume_level(&self, level: f64, out_groups: usize) -> Vec<[f64; 3]> {
        let position = level.clamp(0.0, 10.0) / 10.0 * self.frames.len().saturating_sub(1) as f64;
        let lower = position.floor() as usize;
        let upper = position.ceil() as usize;
        let mut frame = resample_groups(&self.frames[lower].leds, out_groups);
        if lower != upper {
            let blend = position.fract();
            let next = resample_groups(&self.frames[upper].leds, out_groups);
            for (rgb, target) in frame.iter_mut().zip(next) {
                *rgb = lerp(*rgb, target, blend);
            }
        }
        frame
    }
}

fn load_first(dirs: &[&Path], names: &[&str]) -> Option<LedPattern> {
    for dir in dirs {
        for name in names {
            let path = dir.join(name);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(pat) = parse_led(&text) {
                return Some(pat);
            }
        }
    }
    None
}

impl LedCatalog {
    pub fn discover_default() -> Self {
        Self::discover_from_dirs(
            &[&Path::new(OVERRIDE_PATTERNS_DIR).join("ring"), Path::new(OVERRIDE_PATTERNS_DIR),
              &Path::new(VENDOR_PATTERNS_DIR).join("ring"), Path::new(VENDOR_PATTERNS_DIR)],
            Path::new(CLOCK_BINSCLED_DIR),
        )
    }

    pub fn discover_from_dirs(dirs: &[&Path], clock_dir: &Path) -> Self {
        let mut cat = LedCatalog::default();
        let slots: &[(&str, &[&str])] = &[
            ("listening", &["jarvis_listening.led", "alice_listening.led"]),
            ("thinking", &["jarvis_thinking.led", "alice_thinking.led", "connecting_to_network.led"]),
            ("speaking", &["jarvis_speaking.led", "alice_speaking.led"]),
            ("alarm", &["jarvis_alarm.led", "timer.led"]),
            ("error", &["jarvis_error.led", "error.led"]),
            ("bluetooth", &["jarvis_bluetooth.led", "bluetooth_pairing.led"]),
            ("volume", &["jarvis_volume.led", "volume.led"]),
        ];
        let mut loaded: HashMap<&str, LedPattern> = HashMap::new();
        for &(key, candidates) in slots {
            if let Some(pat) = load_first(dirs, candidates) {
                cat.available_names.push(key.to_string());
                loaded.insert(key, pat);
            }
        }
        cat.listening = loaded.remove("listening");
        cat.thinking = loaded.remove("thinking");
        cat.speaking = loaded.remove("speaking");
        cat.alarm = loaded.remove("alarm");
        cat.error = loaded.remove("error");
        cat.bluetooth = loaded.remove("bluetooth");
        cat.volume = loaded.remove("volume");
        cat.has_clock_binscled = std::fs::read_dir(clock_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .ends_with(".binscled.zst")
            });
        cat
    }

    pub fn get(&self, mode: Mode) -> Option<&LedPattern> {
        match mode {
            Mode::Listening => self.listening.as_ref(),
            Mode::Thinking => self.thinking.as_ref(),
            Mode::Speaking => self.speaking.as_ref(),
            Mode::Alarm => self.alarm.as_ref(),
            Mode::Error => self.error.as_ref(),
            Mode::Bluetooth => self.bluetooth.as_ref(),
            Mode::Off => None,
        }
    }

    pub fn has_any(&self) -> bool {
        !self.available_names.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgbw_keeps_white_and_loops_only_after_intro() {
        let p = parse_led("ff0000 20\nloop\n000000ff 20\n0000ff00 20\n").unwrap();
        assert_eq!(p.frame_at(0).unwrap().leds[0], [1., 0., 0., 0.]);
        assert_eq!(p.frame_at(20).unwrap().leds[0], [0., 0., 0., 1.]);
        assert_eq!(p.frame_at(60), p.frame_at(20));
        assert_eq!(p.frame_at(120), p.frame_at(40));
        assert_eq!(p.sample(50, 1).unwrap()[0], [0.5, 0.5, 1.]);
        assert!(parse_led("ffffff0 20").is_none());
    }

    #[test]
    fn parses_real_listening_and_thinking_led_patterns() {
        let listening = "\
loop
6b0fff 6b0fff 6b0fff 40
0b021a 0b021a 0b021a 40
";
        let pat = parse_led(listening).unwrap();
        assert!(pat.repeat.is_some());
        assert_eq!(pat.frames.len(), 2);
        assert_eq!(pat.total_ms, 80);
        assert!((pat.max_luma - 1.0).abs() < 1e-6);

        let f0 = pat.sample(0, 3).unwrap();
        assert_eq!(f0.len(), 3);
        assert!((f0[0][2] - 1.0).abs() < 1e-3);

        // Resampling from 3 firmware groups -> 6 LED groups interpolates smoothly.
        let thinking = "\
loop
ff0000 00ff00 0000ff 40
";
        let tpat = parse_led(thinking).unwrap();
        let resampled = tpat.sample(0, 6).unwrap();
        assert_eq!(resampled.len(), 6);
        assert!((resampled[0][0] - 1.0).abs() < 1e-6);
        assert!((resampled[1][0] - 0.5).abs() < 1e-6 && (resampled[1][1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn parses_smooth_gradient_and_oneshot_completion() {
        let timer = "\
loop
gammacorrection
gradient 0 000000 1 000000 160
smooth 120
gradient 0 00ff45 1 00ff45 130
";
        let tpat = parse_led(timer).unwrap();
        assert!(tpat.repeat.is_some());
        assert!(tpat.gamma);
        // Smooth 120ms adds intermediate frames (step 40ms -> 2 steps inserted between).
        assert_eq!(tpat.frames.len(), 4);

        let oneshot = "\
gammacorrection
000000 000000 000000 40
ff0000 ff0000 ff0000 60
";
        let ep = parse_led(oneshot).unwrap();
        assert!(ep.repeat.is_none());
        assert!(ep.sample(50, 3).is_some());
        assert!(ep.sample(100, 3).is_none());
    }

    #[test]
    fn discovers_volume_ramp_and_overrides_from_dirs() {
        let dir = std::env::temp_dir().join(format!("jarvis-ledpat-{}", crate::settings::rand_hex(6)));
        let ovr = dir.join("ovr");
        let sys = dir.join("sys");
        std::fs::create_dir_all(&ovr).unwrap();
        std::fs::create_dir_all(&sys).unwrap();
        std::fs::write(
            sys.join("volume.led"),
            "gammacorrection\nloop\n00ff00 00ff00 00ff00 1000\nffff00 ffff00 ffff00 1000\nff0000 ff0000 ff0000 1000\n",
        )
        .unwrap();
        std::fs::write(sys.join("alice_listening.led"), "loop\n101010 101010 101010 40\n").unwrap();
        std::fs::write(ovr.join("jarvis_listening.led"), "loop\nffffff ffffff ffffff 40\n").unwrap();

        let cat = LedCatalog::discover_from_dirs(&[&ovr, &sys], &dir.join("missing"));
        assert!(cat.has_any());
        // Override takes priority over vendor alice_listening.led
        let s = cat.get(Mode::Listening).unwrap().sample(0, 3).unwrap();
        assert!((s[0][0] - 1.0).abs() < 1e-6);

        let v0 = cat.volume.as_ref().unwrap().sample_volume_level(0.0, 3);
        let v10 = cat.volume.as_ref().unwrap().sample_volume_level(10.0, 3);
        assert!(v0[0][1] > 0.9 && v0[0][0] < 0.1);
        assert!(v10[0][0] > 0.9 && v10[0][1] < 0.1);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn handles_garbage_gracefully() {
        assert!(parse_led("").is_none());
        assert!(parse_led("# just comments\nunknown_directive foo\n").is_none());
    }
}
