//! Offline replay of single-anchor keyword spotting using the shipped encoder.

use jarvis_dsp::oww::Oww;
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};

const RATE: usize = 16000;
const WINDOW: usize = 10; // 800 ms at the openWakeWord encoder's 80 ms output cadence.
const REFERENCES: usize = 5;

type Frame = [f32; 96];

fn wav_pcm(path: &Path) -> Vec<i16> {
    let bytes = fs::read(path).expect("read WAV");
    assert_eq!(&bytes[..4], b"RIFF", "expected RIFF");
    assert_eq!(&bytes[8..12], b"WAVE", "expected WAVE");
    let mut format_ok = false;
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let start = offset + 8;
        let end = start + size;
        let payload = &bytes[start..end];
        match &bytes[offset..offset + 4] {
            b"fmt " => {
                format_ok = payload.len() >= 16
                    && payload[..8] == [1, 0, 1, 0, 0x80, 0x3e, 0, 0]
                    && payload[14..16] == [16, 0]
            }
            b"data" => {
                assert!(format_ok, "expected 16 kHz mono signed PCM16");
                return payload
                    .chunks_exact(2)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
            }
            _ => {}
        }
        offset = end + (size & 1);
    }
    panic!("missing PCM data");
}

// Approximate endpoint for verified wake clips. Background streams are scored without trimming.
fn speech_end(samples: &[i16]) -> Option<usize> {
    const BLOCK: usize = RATE / 50;
    let power: Vec<_> = samples
        .chunks_exact(BLOCK)
        .map(|frame| {
            (frame.iter().map(|&x| f32::from(x).powi(2)).sum::<f32>() / BLOCK as f32).sqrt()
        })
        .collect();
    if power.len() < 5 {
        return None;
    }
    let mut sorted = power.clone();
    sorted.sort_by(f32::total_cmp);
    let cutoff = (sorted[sorted.len() / 5] * 2.4)
        .max(sorted[sorted.len() * 95 / 100] * 0.07)
        .max(80.0);
    power
        .windows(3)
        .rposition(|window| window.iter().filter(|&&x| x >= cutoff).count() >= 2)
        .map(|index| (index + 2) * BLOCK)
}

struct Clip {
    frames: Vec<(usize, Frame)>,
    duration: usize,
    speech_end: Option<usize>,
}

fn clip(detector: &mut Oww, path: &Path) -> Clip {
    let pcm = wav_pcm(path);
    let mut input = vec![0; RATE];
    input.extend_from_slice(&pcm);
    input.resize(input.len() + RATE / 4, 0);
    let frames = detector
        .embeddings(&input)
        .into_iter()
        .filter_map(|(end, row)| {
            let at = end.checked_sub(RATE)?;
            Some((at, row.try_into().expect("96 features")))
        })
        .collect();
    Clip {
        frames,
        duration: pcm.len(),
        speech_end: speech_end(&pcm),
    }
}

// A sum followed by L2 normalization gives the same direction as a normalized mean.
fn normalized_mean(frames: impl IntoIterator<Item = Frame>) -> Frame {
    let mut mean = [0.0; 96];
    for frame in frames {
        for (sum, value) in mean.iter_mut().zip(frame) {
            *sum += value;
        }
    }
    let norm = jarvis_dsp::dot(&mean, &mean).sqrt().max(1e-8);
    for value in &mut mean {
        *value /= norm;
    }
    mean
}

fn scores(clip: &Clip, anchor: &Frame) -> Vec<(usize, f32)> {
    clip.frames
        .windows(WINDOW)
        .map(|window| {
            let frame = normalized_mean(window.iter().map(|(_, frame)| *frame));
            let distance = (1.0 - jarvis_dsp::dot(&frame, anchor)).max(0.0);
            (window[WINDOW - 1].0, distance)
        })
        .collect()
}

fn lowest(clip: &[(usize, f32)]) -> f32 {
    clip.iter()
        .map(|&(_, score)| score)
        .min_by(f32::total_cmp)
        .unwrap_or(f32::INFINITY)
}

fn files(dir: PathBuf) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .expect("read corpus folder")
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
        .collect();
    paths.sort_unstable();
    paths
}

fn main() {
    let corpus = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .expect("argument: corpus directory (pos, false, bg)");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let features = fs::read(root.join("models/oww.bin")).unwrap();
    let head = fs::read(root.join("models/wake_oww.bin")).unwrap();
    let mut detector = Oww::load(&features, &head, Box::new(|| 5)).unwrap();
    let start = Instant::now();
    let positive: Vec<_> = files(corpus.join("pos"))
        .iter()
        .map(|p| clip(&mut detector, p))
        .collect();
    let hard: Vec<_> = files(corpus.join("false"))
        .iter()
        .map(|p| clip(&mut detector, p))
        .collect();
    let background: Vec<_> = files(corpus.join("bg"))
        .iter()
        .map(|p| clip(&mut detector, p))
        .collect();
    assert!(positive.len() > REFERENCES && hard.len() >= 2 && background.len() >= 2);
    let audio_sec = positive
        .iter()
        .chain(&hard)
        .chain(&background)
        .map(|c| c.duration)
        .sum::<usize>() as f64
        / RATE as f64;
    let embed_sec = start.elapsed().as_secs_f64();

    let enrollment = Instant::now();
    let mut references = Vec::new();
    let mut positives = Vec::new();
    for clip in &positive {
        if references.len() < REFERENCES
            && let Some(end) = clip.speech_end
            && let Some(window) = clip
                .frames
                .windows(WINDOW)
                .min_by_key(|w| w[WINDOW - 1].0.abs_diff(end))
        {
            references.push(normalized_mean(window.iter().map(|(_, frame)| *frame)));
        } else {
            positives.push(clip);
        }
    }
    assert_eq!(references.len(), REFERENCES);
    let anchor = normalized_mean(references);
    println!(
        "Anchor: {} bytes, {:?} (features already extracted)",
        size_of::<Frame>(),
        enrollment.elapsed()
    );

    let match_start = Instant::now();
    let positive_scores: Vec<_> = positives.iter().map(|clip| scores(clip, &anchor)).collect();
    let hard: Vec<_> = hard.iter().map(|clip| scores(clip, &anchor)).collect();
    let background: Vec<_> = background
        .iter()
        .map(|clip| scores(clip, &anchor))
        .collect();
    let hard_cut = hard.len() / 3;
    let bg_cut = background.len() / 3;
    let threshold = hard[..hard_cut]
        .iter()
        .chain(&background[..bg_cut])
        .map(|scores| lowest(scores))
        .min_by(f32::total_cmp)
        .unwrap();
    let mut latencies = Vec::new();
    let mut hits = 0;
    for (clip, scores) in positives.iter().zip(&positive_scores) {
        if let Some(&(sample, _)) = scores.iter().find(|&&(_, score)| score < threshold) {
            hits += 1;
            if let Some(end) = clip.speech_end {
                latencies.push((sample as i64 - end as i64) * 1000 / RATE as i64);
            }
        }
    }
    latencies.sort_unstable();
    println!("Strict threshold from negative calibration clips: {threshold:.5}");
    println!(
        "Held out: positives {hits}/{}, hard false alarms {}/{}, background false alarms {}/{}",
        positives.len(),
        hard[hard_cut..]
            .iter()
            .filter(|s| lowest(s) < threshold)
            .count(),
        hard.len() - hard_cut,
        background[bg_cut..]
            .iter()
            .filter(|s| lowest(s) < threshold)
            .count(),
        background.len() - bg_cut
    );
    if !latencies.is_empty() {
        println!(
            "Detected clips vs approximate speech endpoint: median {} ms, p95 {} ms",
            latencies[latencies.len() / 2],
            latencies[(latencies.len() - 1) * 95 / 100]
        );
    }
    println!(
        "Desktop replay: {audio_sec:.1}s audio, {embed_sec:.2}s feature extraction, {:.2}s matching",
        match_start.elapsed().as_secs_f64()
    );
}
