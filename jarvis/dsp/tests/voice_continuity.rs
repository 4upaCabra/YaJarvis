use jarvis_dsp::echo::{FRAME_SAMPLES as FRAME, VoiceProcessor};

#[test]
fn quiet_consonants_keep_their_level_and_timing_across_playback() {
    // Impulses softer than the former comfort gate, before and after each reply.
    // 2 x 64 samples in AEC and 96 in NS. The bypass must match both delays.
    let mut proc = VoiceProcessor::new();
    let mut out = vec![];
    let mut clean = vec![];
    let taps = [0, FRAME - 1, 21 * FRAME + 79, 105 * FRAME, 166 * FRAME + 45];
    let mut mic = vec![0; 180 * FRAME];
    for i in taps {
        mic[i] = 45;
    }
    for (i, chunk) in mic.chunks_exact(FRAME).enumerate() {
        let playing = (40..65).contains(&i) || (116..129).contains(&i);
        if playing {
            proc.feed_render(&[430; FRAME]);
        }
        proc.process_capture(chunk, &mut clean, playing);
        out.extend_from_slice(&clean);
    }
    assert_eq!(out.len(), mic.len());
    for i in taps {
        assert!((42..=46).contains(&out[i + 224]), "lost impulse at {i}");
    }
}

#[test]
fn reference_bursts_match_realtime_across_irregular_mic_packets() {
    let n = 120 * FRAME;
    let render: Vec<i16> = (0..n).map(|i| ((i * 733) % 4001) as i16 - 2000).collect();
    let mut mic = vec![0; n];
    for i in 800..n {
        mic[i] = render[i - 800] / 3;
    }
    let replay = |burst: usize| {
        let mut proc = VoiceProcessor::new();
        let mut out = vec![];
        let mut clean = vec![];
        let mut fed = 0;
        let mut pos = 0;
        for len in [160, 160, 160, 32].into_iter().cycle() {
            if pos == n {
                break;
            }
            let end = (pos + len).min(n);
            while fed < end {
                let next = (fed + burst).min(n);
                proc.feed_render(&render[fed..next]);
                fed = next;
            }
            proc.process_capture(&mic[pos..end], &mut clean, true);
            out.extend_from_slice(&clean);
            pos = end;
        }
        assert_eq!(out.len(), n);
        out
    };
    assert_eq!(replay(FRAME), replay(40 * FRAME));
}
