//! Replay a synthetic fixture on a speaker without opening an audio device.
//! Input: interleaved mic, render (16 kHz, s16le). Output: mono (16 kHz, s16le).
//! cargo run --release -p jarvis-dsp --example voice_replay -- input.pcm output.pcm

use jarvis_dsp::echo::{FRAME_SAMPLES, VoiceProcessor};
use std::io::{BufReader, BufWriter, Read, Write};
use std::time::Instant;

fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: voice_replay input.pcm output.pcm");
    let file = std::fs::File::open(&args[1])?;
    let frames = file.metadata()?.len() as usize / (4 * FRAME_SAMPLES);
    assert!(
        frames > 0 && file.metadata()?.len() as usize == frames * 4 * FRAME_SAMPLES,
        "expected whole stereo frames of 10 ms"
    );
    let mut input = BufReader::new(file);
    let mut output = BufWriter::new(std::fs::File::create(&args[2])?);
    let mut proc = VoiceProcessor::new();
    let mut scratch = Vec::with_capacity(FRAME_SAMPLES);
    let mut times = Vec::with_capacity(frames);
    for _ in 0..frames {
        let mut bytes = [0; 4 * FRAME_SAMPLES];
        input.read_exact(&mut bytes)?;
        let mut mic = [0; FRAME_SAMPLES];
        let mut render = [0; FRAME_SAMPLES];
        for (i, pair) in bytes.chunks_exact(4).enumerate() {
            mic[i] = i16::from_le_bytes([pair[0], pair[1]]);
            render[i] = i16::from_le_bytes([pair[2], pair[3]]);
        }
        let playing = render.iter().any(|&v| v != 0);
        let start = Instant::now();
        if playing {
            proc.feed_render(&render);
        }
        proc.process_capture(&mic, &mut scratch, playing);
        times.push(start.elapsed().as_micros() as u64);
        assert_eq!(scratch.len(), FRAME_SAMPLES);
        for sample in &scratch {
            output.write_all(&sample.to_le_bytes())?;
        }
    }
    output.flush()?;
    times.sort_unstable();
    println!(
        "frames={frames} mean_us={} p95_us={} p99_us={} over_10ms={}",
        times.iter().sum::<u64>() / frames as u64,
        times[frames * 95 / 100],
        times[frames * 99 / 100],
        times.iter().filter(|&&t| t > 10_000).count()
    );
    Ok(())
}
