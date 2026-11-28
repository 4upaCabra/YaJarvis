//! Minimal Ogg/Opus and PCM WAV decoders for voice-message transcription via ChatGPT Realtime.
const MAX_PACKETS: usize = 3000;
const MAX_SAMPLES: usize = 60 * 16_000;

/// Extract raw Opus frames from an Ogg container, skipping `OpusHead` and `OpusTags` headers.
pub fn extract_opus_packets(ogg: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut packets = Vec::new();
    let mut current = Vec::new();
    let mut pos = 0usize;

    while pos + 27 <= ogg.len() {
        if &ogg[pos..pos + 4] != b"OggS" {
            return Err("Неверный заголовок Ogg".into());
        }
        if ogg[pos + 4] != 0 {
            return Err("Неподдерживаемая версия Ogg".into());
        }
        let header_type = ogg[pos + 5];
        let page_segments = ogg[pos + 26] as usize;
        let seg_start = pos + 27;
        let seg_end = seg_start + page_segments;
        if seg_end > ogg.len() {
            return Err("Повреждённая таблица сегментов Ogg".into());
        }
        let seg_table = &ogg[seg_start..seg_end];
        let payload_len: usize = seg_table.iter().map(|&b| b as usize).sum();
        let payload_end = seg_end + payload_len;
        if payload_end > ogg.len() {
            return Err("Обрезанная страница Ogg".into());
        }
        if header_type & 0x01 == 0 && !current.is_empty() {
            current.clear();
        }
        let payload = &ogg[seg_end..payload_end];
        let mut offset = 0usize;
        for &seg_len in seg_table {
            let len = seg_len as usize;
            current.extend_from_slice(&payload[offset..offset + len]);
            offset += len;
            if seg_len < 255 {
                let pkt = std::mem::take(&mut current);
                if !pkt.is_empty() && !pkt.starts_with(b"OpusHead") && !pkt.starts_with(b"OpusTags") {
                    packets.push(pkt);
                    if packets.len() >= MAX_PACKETS {
                        return Ok(packets);
                    }
                }
            }
        }
        pos = payload_end;
    }

    if packets.is_empty() {
        return Err("Пустое или повреждённое Ogg/Opus аудио".into());
    }
    Ok(packets)
}

/// Decode an Ogg/Opus stream (such as a Telegram voice note) into mono 16 kHz PCM samples.
pub fn decode_ogg_opus_to_pcm16k(ogg: &[u8]) -> Result<Vec<i16>, String> {
    let packets = extract_opus_packets(ogg)?;
    let mut dec = super::opus::Decoder::new_16k()?;
    let mut pcm = Vec::with_capacity(packets.len() * 320);
    for pkt in packets {
        let mut samples = dec.decode(Some(&pkt), false, 1920)?;
        let remaining = MAX_SAMPLES.saturating_sub(pcm.len());
        if remaining == 0 {
            break;
        }
        if samples.len() > remaining {
            samples.truncate(remaining);
        }
        pcm.extend_from_slice(&samples);
    }
    if pcm.is_empty() {
        return Err("Не удалось декодировать голосовое сообщение".into());
    }
    Ok(pcm)
}

/// Decode an uncompressed 16-bit PCM WAV file into mono 16 kHz PCM samples.
pub fn decode_wav_to_pcm16k(wav: &[u8]) -> Result<Vec<i16>, String> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("Неверный заголовок WAV".into());
    }
    let mut fmt_info: Option<(u16, u32)> = None;
    let mut data_slice: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(size).min(wav.len());
        if id == b"fmt " && data_end - data_start >= 16 {
            let fmt = &wav[data_start..data_end];
            let audio_format = u16::from_le_bytes([fmt[0], fmt[1]]);
            let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
            let sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
            let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
            if audio_format != 1 || bits != 16 || !(1..=2).contains(&channels) || !(8000..=96000).contains(&sample_rate) {
                return Err("Нужен PCM WAV 16 бит (1–2 канала, 8–96 кГц)".into());
            }
            fmt_info = Some((channels, sample_rate));
        } else if id == b"data" {
            data_slice = Some(&wav[data_start..data_end]);
        }
        pos = data_start.saturating_add(size).saturating_add(size & 1);
    }

    let (channels, sample_rate) = fmt_info.ok_or("В WAV отсутствует секция fmt")?;
    let data = data_slice.ok_or("В WAV отсутствует секция data")?;
    let frame_bytes = channels as usize * 2;
    let frame_count = data.len() / frame_bytes;
    if frame_count == 0 {
        return Err("Пустой WAV файл".into());
    }

    let mut mono = Vec::with_capacity(frame_count);
    for frame in data.chunks_exact(frame_bytes) {
        let left = i16::from_le_bytes([frame[0], frame[1]]) as i32;
        let sample = if channels == 2 {
            let right = i16::from_le_bytes([frame[2], frame[3]]) as i32;
            ((left + right) / 2) as i16
        } else {
            left as i16
        };
        mono.push(sample);
    }

    let out = if sample_rate == 16000 {
        mono.into_iter().take(MAX_SAMPLES).collect()
    } else {
        let out_len = (((mono.len() as u64) * 16000) / sample_rate as u64).min(MAX_SAMPLES as u64) as usize;
        let mut resampled = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let src_pos = (i as f64) * (sample_rate as f64) / 16000.0;
            let idx = (src_pos as usize).min(mono.len() - 1);
            let next = (idx + 1).min(mono.len() - 1);
            let frac = src_pos - idx as f64;
            let val = (mono[idx] as f64) * (1.0 - frac) + (mono[next] as f64) * frac;
            resampled.push(val.round().clamp(-32768.0, 32767.0) as i16);
        }
        resampled
    };
    if out.is_empty() {
        return Err("Пустое WAV аудио".into());
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn ogg_page(header_type: u8, seq: u32, packets: &[&[u8]]) -> Vec<u8> {
        let mut segs = Vec::new();
        let mut body = Vec::new();
        for pkt in packets {
            let mut rest = *pkt;
            while rest.len() >= 255 {
                segs.push(255u8);
                body.extend_from_slice(&rest[..255]);
                rest = &rest[255..];
            }
            segs.push(rest.len() as u8);
            body.extend_from_slice(rest);
        }
        let mut page = Vec::with_capacity(27 + segs.len() + body.len());
        page.extend_from_slice(b"OggS");
        page.push(0);
        page.push(header_type);
        page.extend_from_slice(&0u64.to_le_bytes());
        page.extend_from_slice(&1u32.to_le_bytes());
        page.extend_from_slice(&seq.to_le_bytes());
        page.extend_from_slice(&0u32.to_le_bytes());
        page.push(segs.len() as u8);
        page.extend_from_slice(&segs);
        page.extend_from_slice(&body);
        page
    }

    pub(crate) fn make_test_ogg(frames: usize) -> Vec<u8> {
        let mut head = Vec::new();
        head.extend_from_slice(b"OpusHead");
        head.push(1);
        head.push(1);
        head.extend_from_slice(&0u16.to_le_bytes());
        head.extend_from_slice(&16000u32.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0);

        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&4u32.to_le_bytes());
        tags.extend_from_slice(b"test");
        tags.extend_from_slice(&0u32.to_le_bytes());

        let mut encoder = super::super::opus::Encoder::new().unwrap();
        let mut audio_packets = Vec::with_capacity(frames);
        for index in 0..frames {
            let pcm: Vec<i16> = (0..320)
                .map(|s| (((index * 320 + s) as f64 * 0.15).sin() * 6000.0) as i16)
                .collect();
            audio_packets.push(encoder.encode(&pcm).unwrap());
        }
        let pkt_refs: Vec<&[u8]> = audio_packets.iter().map(Vec::as_slice).collect();

        let mut ogg = Vec::new();
        ogg.extend_from_slice(&ogg_page(0x02, 0, &[&head]));
        ogg.extend_from_slice(&ogg_page(0x00, 1, &[&tags]));
        ogg.extend_from_slice(&ogg_page(0x04, 2, &pkt_refs));
        ogg
    }

    #[test]
    fn decodes_ogg_opus_and_wav_to_16khz_mono_pcm() {
        let ogg = make_test_ogg(10);
        let pcm = decode_ogg_opus_to_pcm16k(&ogg).unwrap();
        assert_eq!(pcm.len(), 10 * 320);

        // 8 kHz mono 4-sample WAV resampled to 16 kHz -> 8 samples.
        let mut wav = Vec::new();
        let samples = [0i16, 1000, 2000, 1000];
        let data_bytes = (samples.len() * 2) as u32;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for s in samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        let wav_pcm = decode_wav_to_pcm16k(&wav).unwrap();
        assert_eq!(wav_pcm.len(), 8);
        assert_eq!(wav_pcm[0], 0);
        assert_eq!(wav_pcm[2], 1000);
    }
}
