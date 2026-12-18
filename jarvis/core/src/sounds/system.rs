//! Короткие сигналы YaJarvis. Файлы пользователя хранятся отдельно от прошивки и сценариев.
use super::{
    DecodedSound, NATIVE_RATE, SCENARIO_SOUNDS, Sound, detect_alarm_format, fallback,
    load_from_disk, normalize_opus_rate, resample_linear, stream_audio_reader,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const MAX_BYTES: usize = 512 * 1024;
const MAX_MS: usize = 5_000;
static BANK: OnceLock<Bank> = OnceLock::new();

pub fn init(data: &Path) {
    BANK.get_or_init(|| Bank::new(data));
}

pub fn bank() -> &'static Bank {
    BANK.get_or_init(|| Bank::new(Path::new("/data/opt/jarvisd")))
}

fn entries() -> impl Iterator<Item = (&'static str, &'static str, Sound)> {
    [
        ("spotter_start", "Активация", Sound::SpotterStart),
        ("spotter_cancel", "Отмена разговора", Sound::SpotterCancel),
    ]
    .into_iter()
    .chain(SCENARIO_SOUNDS.iter().copied().filter(|e| e.2 != Sound::Volume))
    .chain([
        ("volume_up", "Громче", Sound::Volume),
        ("volume_down", "Тише", Sound::VolumeDown),
    ])
}

pub fn lookup(id: &str) -> Option<Sound> {
    if id == "volume" { return Some(Sound::Volume); }
    entries().find(|e| e.0 == id).map(|e| e.2)
}

fn limit_ms(kind: Sound) -> usize {
    match kind {
        Sound::SpotterStart => 1_400,
        Sound::Volume | Sound::VolumeDown => 1_000,
        _ => MAX_MS,
    }
}

/// Firmware timer melodies can be longer than the short-sound player timeout.
/// Only bound previews and scenario cues. The ringing timer uses the full clip.
pub fn short_pcm(sound: &DecodedSound) -> std::borrow::Cow<'_, [i16]> {
    let limit = sound.rate * MAX_MS / 1000;
    if sound.pcm.len() <= limit {
        return std::borrow::Cow::Borrowed(&sound.pcm);
    }
    let mut pcm = sound.pcm[..limit].to_vec();
    let fade = (sound.rate / 20).max(1);
    for (i, sample) in pcm.iter_mut().rev().take(fade).enumerate() {
        *sample = (i64::from(*sample) * i as i64 / fade as i64) as i16;
    }
    std::borrow::Cow::Owned(pcm)
}

// Не декодируем произвольный файл целиком до проверки длительности.
fn decode(kind: Sound, bytes: &[u8], rate: usize) -> Result<DecodedSound, String> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("Нужен непустой файл до 512 КиБ.".into());
    }
    let limit = NATIVE_RATE * limit_ms(kind) / 1000;
    let mut pcm = Vec::new();
    let complete = if bytes.starts_with(b"OggS") {
        // У короткого Opus последний пакет может быть дополнен тишиной. Учитываем
        // конечную позицию granule и pre-skip до проверки точной длительности.
        pcm = super::decode_opus(bytes, NATIVE_RATE, Some(MAX_MS / 1000))?.pcm;
        pcm.len() <= limit
    } else {
        let (_, complete) = stream_audio_reader(Cursor::new(bytes), |part| {
            if pcm.len() + part.len() > limit {
                return Ok(false);
            }
            pcm.extend_from_slice(part);
            Ok(true)
        })
        .map_err(|_| "Не удалось прочитать сигнал. Выберите MP3, WAV или Ogg Opus.".to_string())?;
        complete
    };
    if !complete {
        return Err(format!(
            "Для этого сигнала допустимо до {} мс.",
            limit_ms(kind)
        ));
    }
    if pcm.is_empty() {
        return Err("В файле нет звука.".into());
    }
    if rate != NATIVE_RATE {
        pcm = resample_linear(&pcm, NATIVE_RATE, rate);
    }
    Ok(DecodedSound {
        pcm,
        rate,
        native: true,
    })
}

#[derive(Default)]
struct Cache {
    clips: HashMap<(Sound, usize), Arc<DecodedSound>>,
    revision: u64,
}

pub struct Bank {
    data: PathBuf,
    writes: Mutex<()>,
    cache: Mutex<Cache>,
}

impl Bank {
    fn new(data: &Path) -> Self {
        Self {
            data: data.to_owned(),
            writes: Mutex::new(()),
            cache: Mutex::default(),
        }
    }

    fn path(&self, kind: Sound) -> PathBuf {
        // Keep the pre-split upload and the old API route for existing users.
        let id = if kind == Sound::Volume { "volume" }
            else { entries().find(|e| e.2 == kind).expect("system sound id").0 };
        self.data.join("sounds-custom").join(format!("{id}.bin"))
    }

    pub fn list(&self) -> Value {
        let sounds: Vec<_> = entries()
            .map(|(id, name, kind)| {
                let mut item =
                    json!({"id": id, "name": name, "max_ms": limit_ms(kind), "custom": false});
                if let Ok(mut file) = std::fs::File::open(self.path(kind)) {
                    let mut header = [0; 12];
                    if let Ok(n) = file.read(&mut header) {
                        item["custom"] = json!(true);
                        item["format"] = json!(detect_alarm_format(&header[..n]).as_str());
                        item["size_bytes"] = json!(file.metadata().map_or(0, |m| m.len()));
                    }
                }
                item
            })
            .collect();
        json!({"sounds": sounds, "max_bytes": MAX_BYTES})
    }

    /// Проверка до замены. Одновременная загрузка и сброс не делят временный файл.
    pub fn change(&self, kind: Sound, bytes: Option<&[u8]>) -> Result<(), String> {
        let _write = self.writes.lock().unwrap();
        let path = self.path(kind);
        if let Some(bytes) = bytes {
            let _ = decode(kind, bytes, NATIVE_RATE)?;
            std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            crate::settings::write_atomic(&path, bytes, 0o600).map_err(|e| e.to_string())?;
        } else if let Err(e) = std::fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.to_string());
        }
        let mut cache = self.cache.lock().unwrap();
        cache.revision = cache.revision.wrapping_add(1);
        cache.clips.retain(|(sound, _), _| *sound != kind);
        Ok(())
    }

    pub(super) fn load(&self, kind: Sound, target: usize) -> Arc<DecodedSound> {
        let rate = normalize_opus_rate(target);
        let key = (kind, rate);
        let revision = {
            let cache = self.cache.lock().unwrap();
            if let Some(hit) = cache.clips.get(&key) {
                return hit.clone();
            }
            cache.revision
        };
        let custom = std::fs::File::open(self.path(kind)).ok().and_then(|file| {
            let mut bytes = Vec::new();
            file.take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            decode(kind, &bytes, rate).ok()
        });
        let result = Arc::new(
            custom
                .or_else(|| load_from_disk(&self.data, kind, rate))
                .unwrap_or_else(|| fallback(kind)),
        );
        // Чтение старого файла могло завершиться уже после PUT или DELETE.
        let mut cache = self.cache.lock().unwrap();
        if cache.revision == revision {
            cache.clips.insert(key, result.clone());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{build_test_ogg_opus, build_test_wav};
    use super::*;

    #[test]
    fn long_firmware_timer_preview_fades_without_truncating_the_alarm() {
        for rate in [16_000, NATIVE_RATE] {
            let mut sound = DecodedSound { pcm: vec![2400; rate * 12], rate, native: true };
            let preview = short_pcm(&sound);
            assert_eq!(preview.len(), rate * 5);
            assert_eq!(preview[rate * 5 - rate / 20 - 1], 2400);
            assert_eq!(preview.last(), Some(&0));
            assert!(preview.windows(2).all(|p| p[0] >= p[1]));
            assert_eq!(sound.pcm.len(), rate * 12);
            assert_eq!(sound.pcm[rate * 5 - 1], 2400);
            sound.pcm.truncate(rate * 5);
            assert!(matches!(short_pcm(&sound), std::borrow::Cow::Borrowed(_)));
            assert_eq!(short_pcm(&sound).last(), Some(&2400));
        }
    }

    #[test]
    fn overrides_are_isolated_validated_and_reset_at_all_rates() {
        let data =
            std::env::temp_dir().join(format!("jarvis-signals-{}", crate::settings::rand_hex(8)));
        let bank = Bank::new(&data);
        assert_eq!(bank.list()["sounds"].as_array().unwrap().len(), 11);
        for (id, _, kind) in entries() {
            assert_eq!(lookup(id), Some(kind));
        }
        for id in ["../volume", "volume.mp3", "", "custom_aaaaaaaaaaaa"] {
            assert_eq!(lookup(id), None);
        }
        let kind = Sound::SpotterCancel;
        std::fs::create_dir_all(data.join("sounds")).unwrap();
        std::fs::write(
            data.join("sounds/spotter_cancel.mp3"),
            build_test_wav(1, 48_000, 4800),
        )
        .unwrap();
        assert_eq!(bank.load(kind, 48_000).pcm.len(), 4800);
        let wav = build_test_wav(1, 48_000, 12000);
        bank.change(kind, Some(&wav)).unwrap();
        assert_eq!(bank.load(kind, 48_000).pcm.len(), 12000);
        assert_eq!(bank.load(kind, 24_000).pcm.len(), 6000);
        assert_eq!(bank.list()["sounds"][1]["format"], "wav");
        assert!(bank.change(kind, Some(b"junk")).is_err());
        assert!(bank.change(kind, Some(&[0; 8])).is_err());
        assert!(bank.change(kind, Some(&vec![0; MAX_BYTES + 1])).is_err());
        assert!(
            bank.change(Sound::Volume, Some(&build_test_wav(1, 48_000, 48001)))
                .is_err()
        );
        assert_eq!(bank.load(kind, 48_000).pcm.len(), 12000);
        assert_eq!(Bank::new(&data).load(kind, 48_000).pcm.len(), 12000);
        bank.change(kind, Some(&build_test_ogg_opus(312, 24000)))
            .unwrap();
        assert_eq!(bank.load(kind, 24_000).pcm.len(), 12000);
        bank.change(kind, None).unwrap();
        bank.change(kind, None).unwrap();
        assert_eq!(bank.load(kind, 48_000).pcm.len(), 4800);
        assert_eq!(bank.list()["sounds"][1]["custom"], false);
        assert!(!bank.load(Sound::Error, 48_000).native);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn step_sounds_are_independent_and_keep_the_old_volume_upload() {
        let dir = std::env::temp_dir().join(format!("jarvis-steps-{}", crate::settings::rand_hex(8)));
        let bank = Bank::new(&dir);
        let up = lookup("volume_up").unwrap();
        let down = lookup("volume_down").unwrap();
        assert_eq!(lookup("volume"), Some(up));
        assert_eq!(Sound::volume_step(-1), down);
        assert_eq!(Sound::volume_step(1), up);
        assert!(up.filenames().contains(&"volume_sound.mp3"));
        assert!(down.filenames().contains(&"volume_sound.mp3"));
        assert!(!down.filenames().contains(&"volume_up.mp3"));
        let original_down = bank.load(down, NATIVE_RATE);
        bank.change(up, Some(&build_test_wav(1, NATIVE_RATE as u32, 8400))).unwrap();
        assert_eq!(bank.load(down, NATIVE_RATE).pcm, original_down.pcm);
        let after_restart = Bank::new(&dir);
        assert_eq!(after_restart.load(down, NATIVE_RATE).pcm, original_down.pcm);
        assert_eq!(after_restart.list()["sounds"].as_array().unwrap().iter().find(|item| item["id"] == "volume_down").unwrap()["custom"], false);
        bank.change(down, Some(&build_test_wav(1, NATIVE_RATE as u32, 4200))).unwrap();
        assert!(bank.change(down, Some(&build_test_wav(1, 48_000, 48001))).is_err());
        assert_eq!(bank.load(down, NATIVE_RATE).pcm.len(), 4200);
        bank.change(down, None).unwrap();
        assert_eq!(bank.load(down, NATIVE_RATE).pcm, original_down.pcm);
        assert_eq!(bank.load(up, NATIVE_RATE).pcm.len(), 8400);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_default_has_a_firmware_source_and_no_override() {
        let dir = std::env::temp_dir().join(format!("jarvis-stock-{}", crate::settings::rand_hex(8)));
        let bank = Bank::new(&dir);
        for (id, _, kind) in entries() {
            assert!(!kind.filenames().is_empty(), "{id}");
            assert!(!bank.path(kind).exists());
        }
        assert!(bank.list()["sounds"].as_array().unwrap().iter().all(|item| item["custom"] == false));
    }

    #[test]
    fn real_system_mp3_roundtrip_if_provided() {
        let Some(folder) = std::env::var_os("JARVIS_TEST_SOUND_DIR") else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("jarvis-mp3-{}", crate::settings::rand_hex(8)));
        let bank = Bank::new(&dir);
        for (file, kind) in [
            ("spotter_start", Sound::SpotterStart),
            ("spotter_cancel", Sound::SpotterCancel),
            ("volume_sound", Sound::Volume),
        ] {
            let bytes = std::fs::read(Path::new(&folder).join(format!("{file}.mp3"))).unwrap();
            bank.change(kind, Some(&bytes)).unwrap();
            let sound = bank.load(kind, 48_000);
            assert!(sound.native && !sound.pcm.is_empty());
            assert!(sound.pcm.iter().any(|s| s.unsigned_abs() > 100));
            assert_eq!(std::fs::read(bank.path(kind)).unwrap(), bytes);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
