//! Системные звуки Алисы из прошивки колонки (Ogg Opus) с резервным синтезом.
//! Сами `.opus`-файлы в репозиторий не входят: читаются на колонке динамически при запуске.

use std::collections::HashMap;
use std::ffi::c_int;
use std::path::Path;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

pub const NATIVE_RATE: usize = 48_000;

const SOUND_DIRS: &[&str] = &[
    "/data/quasar/data/sounds/common",
    "/system/vendor/quasar/sounds/common",
    "/system/vendor/quasar/sounds/ru-RU",
    "/system/vendor/quasar/sounds/ru",
    "/data/opt/jarvisd/sounds",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    TurnOn,
    TurnOff,
    Error,
    Volume,
    Timer,
    /// Звук уведомления Алисы: им начинается напоминание.
    Notification,
    #[allow(dead_code)]
    BtOn,
    #[allow(dead_code)]
    BtOff,
}

impl Sound {
    fn filenames(self) -> &'static [&'static str] {
        match self {
            Sound::TurnOn => &["alice-iot-sounds-turn-on.opus", "alice_iot_sounds_turn_on.opus"],
            Sound::TurnOff => &["alice-iot-sounds-turn-off.opus", "alice_iot_sounds_turn_off.opus"],
            Sound::Error => &[],
            Sound::Volume => &["volume_sound.opus"],
            Sound::Timer => &["timer.opus"],
            Sound::Notification => &["notification_sound.opus"],
            Sound::BtOn => &["bluetooth_turning_on_jingle.opus"],
            Sound::BtOff => &["bluetooth_turning_off_jingle.opus"],
        }
    }
}

const SCENARIO_SOUNDS: &[(&str, &str, Sound)] = &[
    ("on", "Включение", Sound::TurnOn),
    ("off", "Выключение", Sound::TurnOff),
    ("notification", "Уведомление", Sound::Notification),
    ("timer", "Таймер", Sound::Timer),
    ("volume", "Громкость", Sound::Volume),
    ("bluetooth_on", "Подключение Bluetooth", Sound::BtOn),
    ("bluetooth_off", "Отключение Bluetooth", Sound::BtOff),
    ("error", "Ошибка", Sound::Error),
];
pub const UPLOAD_MAX: usize = 128 * 1024;

pub fn scenario_volume(input: &Value) -> u8 {
    if input["use_current_volume"] == true { 100 }
    else { input["volume"].as_u64().unwrap_or(100).min(100) as u8 }
}
const MAX_CUSTOM_SOUNDS: usize = 12;
static SOUND_UPLOAD: Mutex<()> = Mutex::new(());

fn custom_id(id: &str) -> bool {
    id.len() == 19 && id.starts_with("custom_") && id[7..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn scenario_sounds(data: &Path) -> Vec<Value> {
    let mut list: Vec<_> = SCENARIO_SOUNDS.iter().map(|(id, name, _)| {
        json!({"id": id, "name": name, "custom": false})
    }).collect();
    if let Ok(files) = std::fs::read_dir(data.join("scenario-sounds")) {
        let mut custom: Vec<_> = files.flatten().filter_map(|file| {
            let fname = file.file_name();
            let id = fname.to_str()?.strip_suffix(".opus")?;
            if !custom_id(id) { return None; }
            let name = std::fs::read_to_string(file.path().with_extension("name")).ok()?;
            Some((name, id.to_string()))
        }).collect();
        custom.sort();
        list.extend(custom.into_iter().map(|(name, id)| json!({"id": id,"name": name,"custom": true})));
    }
    list
}

fn decode_custom(bytes: &[u8]) -> Result<DecodedSound, String> {
    let decoded = decode_opus(bytes, NATIVE_RATE, Some(5))
        .map_err(|why| format!("Нужен файл Ogg Opus до 5 секунд: {why}"))?;
    if decoded.pcm.len() > NATIVE_RATE * 5 {
        return Err("Сигнал должен длиться не более 5 секунд.".into());
    }
    Ok(decoded)
}

pub fn save_scenario_sound(data: &Path, name: &str, bytes: &[u8]) -> Result<Value, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("Введите название звука до 80 символов.".into());
    }
    if bytes.is_empty() || bytes.len() > UPLOAD_MAX { return Err("Размер звука до 128 КиБ.".into()); }
    decode_custom(bytes)?;
    let _guard = SOUND_UPLOAD.lock().unwrap();
    let dir = data.join("scenario-sounds");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "opus")).count() >= MAX_CUSTOM_SOUNDS
    { return Err("Можно хранить до 12 своих сигналов.".into()); }
    let id = format!("custom_{}", crate::settings::rand_hex(6));
    let path = dir.join(format!("{id}.opus"));
    crate::settings::write_atomic(&path, bytes, 0o600).map_err(|e| e.to_string())?;
    if let Err(e) = crate::settings::write_atomic(&path.with_extension("name"), name.as_bytes(), 0o600) {
        let _ = std::fs::remove_file(&path);
        return Err(e.to_string());
    }
    Ok(json!({"id": id, "name": name, "custom": true}))
}

pub fn delete_scenario_sound(data: &Path, id: &str) -> Result<(), String> {
    if !custom_id(id) { return Err("Можно удалить только загруженный сигнал.".into()); }
    let _guard = SOUND_UPLOAD.lock().unwrap();
    let path = data.join("scenario-sounds").join(format!("{id}.opus"));
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(path.with_extension("name"));
    Ok(())
}

pub fn scenario_sound(data: &Path, id: &str) -> Result<Arc<DecodedSound>, String> {
    if let Some((_, _, kind)) = SCENARIO_SOUNDS.iter().find(|(key, _, _)| *key == id) {
        return Ok(load(*kind, NATIVE_RATE));
    }
    if !custom_id(id) { return Err("Звук не найден.".into()); }
    let bytes = std::fs::read(data.join("scenario-sounds").join(format!("{id}.opus")))
        .map_err(|_| "Загруженный звук не найден.")?;
    Ok(Arc::new(decode_custom(&bytes)?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WifiPrompt {
    NoConn,
    ApReady,
    Connecting,
    Ok,
    Fail,
}

impl WifiPrompt {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            WifiPrompt::NoConn => include_bytes!("../assets/wifi/wifi_no_conn.opus"),
            WifiPrompt::ApReady => include_bytes!("../assets/wifi/wifi_ap_ready.opus"),
            WifiPrompt::Connecting => include_bytes!("../assets/wifi/wifi_connecting.opus"),
            WifiPrompt::Ok => include_bytes!("../assets/wifi/wifi_ok.opus"),
            WifiPrompt::Fail => include_bytes!("../assets/wifi/wifi_fail.opus"),
        }
    }
}

pub fn load_wifi_prompt(kind: WifiPrompt, target_rate: usize) -> Result<DecodedSound, String> {
    decode_ogg_opus(kind.bytes(), target_rate)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IpPrompt {
    Intro,
    Repeat,
    Dot,
    D0,
    D1,
    D2,
    D3,
    D4,
    D5,
    D6,
    D7,
    D8,
    D9,
}

impl IpPrompt {
    #[cfg(test)]
    pub const fn all() -> [IpPrompt; 13] {
        [
            IpPrompt::Intro,
            IpPrompt::Repeat,
            IpPrompt::Dot,
            IpPrompt::D0,
            IpPrompt::D1,
            IpPrompt::D2,
            IpPrompt::D3,
            IpPrompt::D4,
            IpPrompt::D5,
            IpPrompt::D6,
            IpPrompt::D7,
            IpPrompt::D8,
            IpPrompt::D9,
        ]
    }

    pub const fn from_digit(b: u8) -> Option<Self> {
        match b {
            b'0' => Some(IpPrompt::D0),
            b'1' => Some(IpPrompt::D1),
            b'2' => Some(IpPrompt::D2),
            b'3' => Some(IpPrompt::D3),
            b'4' => Some(IpPrompt::D4),
            b'5' => Some(IpPrompt::D5),
            b'6' => Some(IpPrompt::D6),
            b'7' => Some(IpPrompt::D7),
            b'8' => Some(IpPrompt::D8),
            b'9' => Some(IpPrompt::D9),
            _ => None,
        }
    }

    pub fn bytes(self) -> &'static [u8] {
        match self {
            IpPrompt::Intro => include_bytes!("../assets/wifi/ip_intro.opus"),
            IpPrompt::Repeat => include_bytes!("../assets/wifi/ip_repeat.opus"),
            IpPrompt::Dot => include_bytes!("../assets/wifi/ip_dot.opus"),
            IpPrompt::D0 => include_bytes!("../assets/wifi/ip_0.opus"),
            IpPrompt::D1 => include_bytes!("../assets/wifi/ip_1.opus"),
            IpPrompt::D2 => include_bytes!("../assets/wifi/ip_2.opus"),
            IpPrompt::D3 => include_bytes!("../assets/wifi/ip_3.opus"),
            IpPrompt::D4 => include_bytes!("../assets/wifi/ip_4.opus"),
            IpPrompt::D5 => include_bytes!("../assets/wifi/ip_5.opus"),
            IpPrompt::D6 => include_bytes!("../assets/wifi/ip_6.opus"),
            IpPrompt::D7 => include_bytes!("../assets/wifi/ip_7.opus"),
            IpPrompt::D8 => include_bytes!("../assets/wifi/ip_8.opus"),
            IpPrompt::D9 => include_bytes!("../assets/wifi/ip_9.opus"),
        }
    }
}

pub fn load_ip_prompt(kind: IpPrompt, target_rate: usize) -> Result<DecodedSound, String> {
    decode_ogg_opus(kind.bytes(), target_rate)
}

/// Собирает единый PCM-буфер: подтверждение Wi-Fi + «Мой ай-пи адрес» + цифры с точками + «Повторяю» + повтор.
pub fn compose_wifi_connected_ip(ip: std::net::Ipv4Addr, target_rate: usize) -> Result<DecodedSound, String> {
    let rate = normalize_opus_rate(target_rate);
    let ok = load_wifi_prompt(WifiPrompt::Ok, rate)?;
    let intro = load_ip_prompt(IpPrompt::Intro, rate)?;
    let repeat = load_ip_prompt(IpPrompt::Repeat, rate)?;
    let dot = load_ip_prompt(IpPrompt::Dot, rate)?;

    let ip_str = ip.to_string();
    let mut digits: [Option<Vec<i16>>; 10] = std::array::from_fn(|_| None);
    for b in ip_str.bytes() {
        if let Some(d) = IpPrompt::from_digit(b) {
            let idx = (b - b'0') as usize;
            if digits[idx].is_none() {
                digits[idx] = Some(load_ip_prompt(d, rate)?.pcm);
            }
        }
    }

    let push_silence = |pcm: &mut Vec<i16>, ms: usize| {
        let count = (rate * ms) / 1000;
        if count > 0 {
            pcm.resize(pcm.len() + count, 0);
        }
    };
    let push_ip = |pcm: &mut Vec<i16>| {
        let mut prev_digit = false;
        for b in ip_str.bytes() {
            if b == b'.' {
                if prev_digit {
                    push_silence(pcm, 110);
                }
                pcm.extend_from_slice(&dot.pcm);
                push_silence(pcm, 150);
                prev_digit = false;
            } else if b.is_ascii_digit() {
                if prev_digit {
                    push_silence(pcm, 65);
                }
                if let Some(ref clip) = digits[(b - b'0') as usize] {
                    pcm.extend_from_slice(clip);
                }
                prev_digit = true;
            }
        }
    };

    let mut pcm = Vec::with_capacity(rate * 18);
    pcm.extend_from_slice(&ok.pcm);
    push_silence(&mut pcm, 350);
    pcm.extend_from_slice(&intro.pcm);
    push_silence(&mut pcm, 220);
    push_ip(&mut pcm);
    push_silence(&mut pcm, 550);
    pcm.extend_from_slice(&repeat.pcm);
    push_silence(&mut pcm, 220);
    push_ip(&mut pcm);
    push_silence(&mut pcm, 100);

    Ok(DecodedSound { pcm, rate, native: true })
}

#[derive(Clone, Debug)]
pub struct DecodedSound {
    pub pcm: Vec<i16>,
    pub rate: usize,
    /// `true`, если звук загружен из нативного Opus-файла колонки (мастер-уровень уже 0 dBFS).
    pub native: bool,
}

static CACHE: OnceLock<Mutex<HashMap<(Sound, usize), Arc<DecodedSound>>>> = OnceLock::new();

/// Определяет звук подтверждения умного дома по тексту команды (включение / выключение).
pub fn iot_sound_for(cmd: &str) -> Sound {
    let norm = crate::fastcmd::norm_text(cmd);
    let off_stems = [
        "выключ", "выруб", "отключ", "отруб", "погас", "потуш", "притуш", "гаси", "туши", "закрой", "закры",
    ];
    for w in norm.split_whitespace() {
        if w == "off" || off_stems.iter().any(|p| w.starts_with(p)) {
            return Sound::TurnOff;
        }
    }
    Sound::TurnOn
}

/// Загружает звук из кэша, пытаясь прочитать системный `.opus` с колонки на `target_rate`;
/// при его отсутствии или ошибке декодирования возвращает синтезированный звук 16 кГц.
pub fn load(kind: Sound, target_rate: usize) -> Arc<DecodedSound> {
    let rate = normalize_opus_rate(target_rate);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(&(kind, rate)).cloned() {
        return hit;
    }
    let decoded = load_from_disk(kind, rate)
        .map(Arc::new)
        .unwrap_or_else(|| Arc::new(fallback(kind)));
    let mut guard = cache.lock().unwrap();
    guard.entry((kind, rate)).or_insert_with(|| decoded.clone()).clone()
}

fn load_from_disk(kind: Sound, target_rate: usize) -> Option<DecodedSound> {
    let names = kind.filenames();
    if names.is_empty() {
        return None;
    }
    for dir in SOUND_DIRS {
        for name in names {
            let path = Path::new(dir).join(name);
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            match decode_audio(&bytes, target_rate) {
                Ok(sound) => return Some(sound),
                Err(err) => log::warn!("sounds: не удалось декодировать {}: {err}", path.display()),
            }
        }
    }
    None
}

fn fallback(kind: Sound) -> DecodedSound {
    let (pcm, rate) = match kind {
        Sound::Timer => (crate::timers::chime(), 16_000),
        Sound::Error => (crate::fastcmd::earcon(false), 16_000),
        _ => (crate::fastcmd::earcon(true), 16_000),
    };
    DecodedSound { pcm, rate, native: false }
}

fn normalize_opus_rate(rate: usize) -> usize {
    match rate {
        8_000 | 12_000 | 16_000 | 24_000 | 48_000 => rate,
        _ => NATIVE_RATE,
    }
}

struct OpusDec(*mut libopus_sys::OpusDecoder);

impl OpusDec {
    fn new(rate: usize, channels: usize) -> Result<Self, String> {
        let mut err: c_int = 0;
        let ptr = unsafe {
            libopus_sys::opus_decoder_create(
                rate as libopus_sys::opus_int32,
                channels as c_int,
                &mut err,
            )
        };
        if ptr.is_null() || err != libopus_sys::OPUS_OK as c_int {
            if !ptr.is_null() {
                unsafe { libopus_sys::opus_decoder_destroy(ptr) };
            }
            return Err(format!("opus_decoder_create вернул {err}"));
        }
        Ok(Self(ptr))
    }

    fn decode(&mut self, pkt: &[u8], out: &mut [i16], max_frame: usize) -> Result<usize, String> {
        let n = unsafe {
            libopus_sys::opus_decode(
                self.0,
                pkt.as_ptr(),
                pkt.len() as libopus_sys::opus_int32,
                out.as_mut_ptr(),
                max_frame as c_int,
                0,
            )
        };
        if n < 0 {
            return Err(format!("opus_decode вернул {n}"));
        }
        Ok(n as usize)
    }
}

impl Drop for OpusDec {
    fn drop(&mut self) {
        unsafe { libopus_sys::opus_decoder_destroy(self.0) };
    }
}

struct OpusHead {
    channels: usize,
    pre_skip: u16,
    gain_q78: i16,
}

fn parse_opus_head(pkt: &[u8]) -> Result<OpusHead, String> {
    if pkt.len() < 19 || &pkt[..8] != b"OpusHead" {
        return Err("отсутствует заголовок OpusHead".into());
    }
    if (pkt[8] & 0xF0) != 0 {
        return Err(format!("неподдерживаемая версия OpusHead: {}", pkt[8]));
    }
    let channels = pkt[9] as usize;
    if !(1..=2).contains(&channels) || pkt[18] != 0 {
        return Err(format!("неподдерживаемая конфигурация каналов: ch={}, family={}", channels, pkt[18]));
    }
    let pre_skip = u16::from_le_bytes([pkt[10], pkt[11]]);
    let gain_q78 = i16::from_le_bytes([pkt[16], pkt[17]]);
    Ok(OpusHead { channels, pre_skip, gain_q78 })
}

/// Декодирует контейнер Ogg Opus (RFC 7845) в моно `i16` на частоте `target_rate`
/// (поддерживаются стандартные частоты Opus: 8000/12000/16000/24000/48000, иначе 48000).
pub fn decode_ogg_opus(data: &[u8], target_rate: usize) -> Result<DecodedSound, String> {
    decode_opus(data, target_rate, None)
}

fn decode_opus(data: &[u8], target_rate: usize, max_seconds: Option<usize>) -> Result<DecodedSound, String> {
    let rate = normalize_opus_rate(target_rate);
    let mut pos = 0usize;
    let mut target_serial: Option<u32> = None;
    let mut pkt_buf: Vec<u8> = Vec::new();
    let mut head: Option<OpusHead> = None;
    let mut saw_tags = false;
    let mut dec: Option<OpusDec> = None;
    let mut frame_buf: Vec<i16> = Vec::new();
    let mut pcm: Vec<i16> = Vec::new();
    let mut last_granule: Option<i64> = None;
    const MAX_FRAME_PER_CH: usize = 5760;

    while pos < data.len() {
        let hdr = data.get(pos..pos + 27).ok_or("обрезанный заголовок Ogg")?;
        if &hdr[0..4] != b"OggS" {
            return Err("нет сигнатуры OggS".into());
        }
        if hdr[4] != 0 {
            return Err(format!("неподдерживаемая версия Ogg: {}", hdr[4]));
        }
        let flags = hdr[5];
        let granule = i64::from_le_bytes(hdr[6..14].try_into().unwrap());
        let serial = u32::from_le_bytes(hdr[14..18].try_into().unwrap());
        let n_segs = hdr[26] as usize;

        let seg_start = pos + 27;
        let seg_end = seg_start + n_segs;
        let lacing = data.get(seg_start..seg_end).ok_or("обрезана таблица сегментов Ogg")?;
        let body_len: usize = lacing.iter().map(|&b| b as usize).sum();
        let body_end = seg_end + body_len;
        let body = data.get(seg_end..body_end).ok_or("обрезано тело страницы Ogg")?;
        pos = body_end;

        if target_serial.is_none() {
            if (flags & 0x02) != 0 && body.starts_with(b"OpusHead") {
                target_serial = Some(serial);
            } else {
                continue;
            }
        }
        if target_serial != Some(serial) {
            continue;
        }

        let mut off = 0usize;
        for &seg in lacing {
            let len = seg as usize;
            pkt_buf.extend_from_slice(&body[off..off + len]);
            off += len;
            if seg < 255 {
                let pkt = std::mem::take(&mut pkt_buf);
                if head.is_none() {
                    let h = parse_opus_head(&pkt)?;
                    frame_buf.resize(MAX_FRAME_PER_CH * h.channels, 0);
                    dec = Some(OpusDec::new(rate, h.channels)?);
                    head = Some(h);
                } else if !saw_tags {
                    if pkt.len() < 8 || &pkt[..8] != b"OpusTags" {
                        return Err("отсутствует заголовок OpusTags".into());
                    }
                    saw_tags = true;
                } else if !pkt.is_empty() {
                    let ch = head.as_ref().unwrap().channels;
                    let n = dec.as_mut().unwrap().decode(&pkt, &mut frame_buf, MAX_FRAME_PER_CH)?;
                    if max_seconds.is_some_and(|seconds| pcm.len() + n > rate * seconds + MAX_FRAME_PER_CH) {
                        return Err("Сигнал должен длиться не более 5 секунд.".into());
                    }
                    if ch == 1 {
                        pcm.extend_from_slice(&frame_buf[..n]);
                    } else {
                        for i in 0..n {
                            let mix = (frame_buf[2 * i] as i32 + frame_buf[2 * i + 1] as i32) / 2;
                            pcm.push(mix as i16);
                        }
                    }
                }
            }
        }

        if saw_tags && granule >= 0 {
            last_granule = Some(granule);
        }
        if (flags & 0x04) != 0 {
            break;
        }
    }

    let head = head.ok_or("OpusHead не найден")?;
    if let Some(g) = last_granule
        && g > 0
    {
        let max_samples = ((g as u128 * rate as u128) / NATIVE_RATE as u128) as usize;
        if pcm.len() > max_samples {
            pcm.truncate(max_samples);
        }
    }
    let skip = ((head.pre_skip as u128 * rate as u128) / NATIVE_RATE as u128) as usize;
    pcm.drain(..skip.min(pcm.len()));

    if pcm.is_empty() {
        return Err("в Opus-потоке нет аудиосэмплов".into());
    }

    if head.gain_q78 != 0 {
        let gain = 10f64.powf(head.gain_q78 as f64 / (256.0 * 20.0));
        for s in &mut pcm {
            *s = ((*s as f64) * gain).round().clamp(-32768.0, 32767.0) as i16;
        }
    }

    Ok(DecodedSound { pcm, rate, native: true })
}

fn resample_linear(pcm: &[i16], from_rate: usize, to_rate: usize) -> Vec<i16> {
    if pcm.is_empty() || from_rate == 0 || to_rate == 0 || from_rate == to_rate {
        return pcm.to_vec();
    }
    let out_len = ((pcm.len() as u128 * to_rate as u128) / from_rate as u128).max(1) as usize;
    let last = pcm.len() - 1;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * from_rate as f64 / to_rate as f64;
            let idx = (pos as usize).min(last);
            let next = (idx + 1).min(last);
            let frac = pos - idx as f64;
            (pcm[idx] as f64 * (1.0 - frac) + pcm[next] as f64 * frac)
                .round()
                .clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

/// Декодирует MP3 в моно `i16` на частоте `target_rate` через чистый Rust (`nanomp3`).
pub fn decode_mp3(data: &[u8], target_rate: usize) -> Result<DecodedSound, String> {
    let rate = normalize_opus_rate(target_rate);
    let dec = nanomp3::decode_all::<i16>(data);
    let Some(ch) = dec.channels else {
        return Err("не удалось декодировать MP3".into());
    };
    if dec.sample_rate == 0 || dec.samples.is_empty() {
        return Err("не удалось декодировать MP3".into());
    }
    let mono: Vec<i16> = match ch {
        nanomp3::Channels::Mono => dec.samples,
        nanomp3::Channels::Stereo => dec
            .samples
            .chunks_exact(2)
            .map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16)
            .collect(),
    };
    let pcm = resample_linear(&mono, dec.sample_rate as usize, rate);
    if pcm.is_empty() {
        return Err("в MP3 нет аудиосэмплов".into());
    }
    Ok(DecodedSound { pcm, rate, native: true })
}

/// Декодирует Ogg Opus (по заголовку `OggS`) или MP3 (часть системных `.opus`-ассетов Яндекса).
pub fn decode_audio(data: &[u8], target_rate: usize) -> Result<DecodedSound, String> {
    if data.starts_with(b"OggS") {
        decode_ogg_opus(data, target_rate)
    } else {
        decode_mp3(data, target_rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ogg_crc(data: &[u8]) -> u32 {
        let mut crc = 0u32;
        for &b in data {
            crc ^= (b as u32) << 24;
            for _ in 0..8 {
                crc = if (crc & 0x8000_0000) != 0 {
                    (crc << 1) ^ 0x04C1_1DB7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    fn push_ogg_page(out: &mut Vec<u8>, flags: u8, granule: i64, serial: u32, seq: u32, packets: &[&[u8]]) {
        let mut lacing = Vec::new();
        let mut body = Vec::new();
        for p in packets {
            let mut rem = p.len();
            while rem >= 255 {
                lacing.push(255u8);
                rem -= 255;
            }
            lacing.push(rem as u8);
            body.extend_from_slice(p);
        }
        let start = out.len();
        out.extend_from_slice(b"OggS");
        out.push(0);
        out.push(flags);
        out.extend_from_slice(&granule.to_le_bytes());
        out.extend_from_slice(&serial.to_le_bytes());
        out.extend_from_slice(&seq.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.push(lacing.len() as u8);
        out.extend_from_slice(&lacing);
        out.extend_from_slice(&body);
        let crc = ogg_crc(&out[start..]);
        out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
    }

    fn build_test_ogg_opus(pre_skip: u16, target_samples_48k: usize) -> Vec<u8> {
        let mut err: c_int = 0;
        let enc = unsafe {
            libopus_sys::opus_encoder_create(
                48_000,
                1,
                libopus_sys::OPUS_APPLICATION_AUDIO as c_int,
                &mut err,
            )
        };
        assert_eq!(err, libopus_sys::OPUS_OK as c_int);
        assert!(!enc.is_null());

        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1);
        head.push(1);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0);

        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&6u32.to_le_bytes());
        tags.extend_from_slice(b"jarvis");
        tags.extend_from_slice(&0u32.to_le_bytes());

        let total_in = pre_skip as usize + target_samples_48k;
        let frame_len = 960usize;
        let mut pkt_data = Vec::new();
        let mut out_buf = [0u8; 4000];
        let mut idx = 0usize;
        while idx < total_in + frame_len {
            let mut pcm_frame = [0i16; 960];
            for (j, sample) in pcm_frame.iter_mut().enumerate() {
                let n = idx + j;
                *sample = (12_000.0 * (2.0 * std::f64::consts::PI * 440.0 * n as f64 / 48_000.0).sin()) as i16;
            }
            let nbytes = unsafe {
                libopus_sys::opus_encode(
                    enc,
                    pcm_frame.as_ptr(),
                    frame_len as c_int,
                    out_buf.as_mut_ptr(),
                    out_buf.len() as libopus_sys::opus_int32,
                )
            };
            assert!(nbytes > 0);
            pkt_data.push(out_buf[..nbytes as usize].to_vec());
            idx += frame_len;
        }
        unsafe { libopus_sys::opus_encoder_destroy(enc) };

        let mut ogg = Vec::new();
        let serial = 0x1234_5678u32;
        push_ogg_page(&mut ogg, 0x02, 0, serial, 0, &[&head]);
        push_ogg_page(&mut ogg, 0x00, 0, serial, 1, &[&tags]);
        let slices: Vec<&[u8]> = pkt_data.iter().map(|v| v.as_slice()).collect();
        push_ogg_page(
            &mut ogg,
            0x04,
            (pre_skip as usize + target_samples_48k) as i64,
            serial,
            2,
            &slices,
        );
        ogg
    }

    #[test]
    fn iot_sound_for_classifies_turn_on_and_turn_off() {
        assert_eq!(iot_sound_for("включи свет"), Sound::TurnOn);
        assert_eq!(iot_sound_for("включи свет в туалете"), Sound::TurnOn);
        assert_eq!(iot_sound_for("Включи свет в спальне!"), Sound::TurnOn);
        assert_eq!(iot_sound_for("зажги торшер"), Sound::TurnOn);
        assert_eq!(iot_sound_for("открой шторы"), Sound::TurnOn);
        assert_eq!(iot_sound_for("яркость 50"), Sound::TurnOn);

        assert_eq!(iot_sound_for("выключи свет"), Sound::TurnOff);
        assert_eq!(iot_sound_for("выключи свет в туалете"), Sound::TurnOff);
        assert_eq!(iot_sound_for("Выключи розетку в зале"), Sound::TurnOff);
        assert_eq!(iot_sound_for("погаси на кухне"), Sound::TurnOff);
        assert_eq!(iot_sound_for("отруби компьютер"), Sound::TurnOff);
        assert_eq!(iot_sound_for("закрой шторы"), Sound::TurnOff);
        assert_eq!(iot_sound_for("switch off"), Sound::TurnOff);
    }

    #[test]
    fn decodes_ogg_opus_at_48k_and_24k() {
        let ogg = build_test_ogg_opus(312, 24_000);
        let d48 = decode_ogg_opus(&ogg, 48_000).unwrap();
        assert!(d48.native);
        assert_eq!(d48.rate, 48_000);
        assert_eq!(d48.pcm.len(), 24_000);
        assert!(d48.pcm.iter().map(|v| v.abs()).max().unwrap_or(0) > 1_000);

        let d24 = decode_ogg_opus(&ogg, 24_000).unwrap();
        assert!(d24.native);
        assert_eq!(d24.rate, 24_000);
        assert_eq!(d24.pcm.len(), 12_000);
        assert!(d24.pcm.iter().map(|v| v.abs()).max().unwrap_or(0) > 1_000);
    }

    #[test]
    fn scenario_upload_keeps_compressed_opus_and_can_remove_it() {
        let dir = std::env::temp_dir().join(format!("jarvis-sounds-{}", crate::settings::rand_hex(6)));
        let ogg = build_test_ogg_opus(312, 24_000);
        assert!(save_scenario_sound(&dir, "Bad format", b"wav").is_err());
        let sound = save_scenario_sound(&dir, "Дверь", &ogg).unwrap();
        let id = sound["id"].as_str().unwrap();
        assert_eq!(scenario_sound(&dir, id).unwrap().pcm.len(), 24_000);
        assert_eq!(std::fs::read(dir.join("scenario-sounds").join(format!("{id}.opus"))).unwrap(), ogg);
        assert!(scenario_sounds(&dir).iter().any(|entry| entry == &sound));
        delete_scenario_sound(&dir, id).unwrap();
        assert!(scenario_sound(&dir, id).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fallback_sounds_work_without_device_files() {
        for kind in [Sound::TurnOn, Sound::TurnOff, Sound::Error, Sound::Volume, Sound::Timer] {
            let s = fallback(kind);
            assert!(!s.native);
            assert_eq!(s.rate, 16_000);
            assert!(!s.pcm.is_empty());
        }
    }

    #[test]
    fn decodes_real_device_opus_if_env_set() {
        let Ok(raw) = std::env::var("JARVIS_TEST_OPUS") else {
            return;
        };
        for path in raw.split([';', '|']).filter(|s| !s.trim().is_empty()) {
            let bytes = std::fs::read(path.trim()).unwrap_or_else(|e| panic!("read {path}: {e}"));
            let d48 = decode_audio(&bytes, 48_000).unwrap_or_else(|e| panic!("decode48 {path}: {e}"));
            let d24 = decode_audio(&bytes, 24_000).unwrap_or_else(|e| panic!("decode24 {path}: {e}"));
            let peak48 = d48.pcm.iter().map(|v| v.abs()).max().unwrap_or(0);
            let peak24 = d24.pcm.iter().map(|v| v.abs()).max().unwrap_or(0);
            assert!(!d48.pcm.is_empty());
            assert_eq!(d48.rate, 48_000);
            assert!(peak48 > 500, "{path} 48k peak too low: {peak48}");
            assert!(!d24.pcm.is_empty());
            assert_eq!(d24.rate, 24_000);
            assert!(peak24 > 500, "{path} 24k peak too low: {peak24}");
            println!(
                "OK {path}: 48k={} samples ({:.3}s, peak={peak48}), 24k={} samples ({:.3}s, peak={peak24})",
                d48.pcm.len(),
                d48.pcm.len() as f64 / 48_000.0,
                d24.pcm.len(),
                d24.pcm.len() as f64 / 24_000.0
            );
        }
    }

    #[test]
    fn embedded_wifi_prompts_decode_and_are_compact() {
        let all = [
            WifiPrompt::NoConn,
            WifiPrompt::ApReady,
            WifiPrompt::Connecting,
            WifiPrompt::Ok,
            WifiPrompt::Fail,
        ];
        let total_bytes: usize = all.iter().map(|p| p.bytes().len()).sum();
        assert!(total_bytes <= 96 * 1024, "Wi-Fi prompts total too big: {total_bytes} bytes");
        for kind in all {
            assert!(kind.bytes().starts_with(b"OggS"), "{kind:?} is not OggS");
            for rate in [48_000usize, 16_000usize] {
                let d = load_wifi_prompt(kind, rate).unwrap_or_else(|e| panic!("decode {kind:?}@{rate}: {e}"));
                assert!(d.native);
                assert_eq!(d.rate, rate);
                let dur = d.pcm.len() as f64 / rate as f64;
                assert!((0.8..=20.0).contains(&dur), "{kind:?}@{rate} unexpected duration: {dur:.2}s");
                let peak = d.pcm.iter().map(|v| v.abs()).max().unwrap_or(0);
                assert!(peak > 500, "{kind:?}@{rate} peak too low: {peak}");
            }
        }
    }

    #[test]
    fn embedded_ip_prompts_decode_and_are_compact() {
        let wifi_all = [
            WifiPrompt::NoConn,
            WifiPrompt::ApReady,
            WifiPrompt::Connecting,
            WifiPrompt::Ok,
            WifiPrompt::Fail,
        ];
        let total_bytes: usize = wifi_all.iter().map(|p| p.bytes().len()).sum::<usize>()
            + IpPrompt::all().iter().map(|p| p.bytes().len()).sum::<usize>();
        assert!(total_bytes <= 128 * 1024, "Wi-Fi + IP prompts total too big: {total_bytes} bytes");
        for kind in IpPrompt::all() {
            assert!(kind.bytes().starts_with(b"OggS"), "{kind:?} is not OggS");
            for rate in [48_000usize, 16_000usize] {
                let d = load_ip_prompt(kind, rate).unwrap_or_else(|e| panic!("decode {kind:?}@{rate}: {e}"));
                assert!(d.native);
                assert_eq!(d.rate, rate);
                let dur = d.pcm.len() as f64 / rate as f64;
                assert!((0.2..=4.0).contains(&dur), "{kind:?}@{rate} unexpected duration: {dur:.2}s");
                let peak = d.pcm.iter().map(|v| v.abs()).max().unwrap_or(0);
                assert!(peak > 500, "{kind:?}@{rate} peak too low: {peak}");
            }
        }
    }

    #[test]
    fn compose_wifi_connected_ip_repeats_address_cleanly() {
        let ok = load_wifi_prompt(WifiPrompt::Ok, NATIVE_RATE).unwrap();
        let intro = load_ip_prompt(IpPrompt::Intro, NATIVE_RATE).unwrap();
        let repeat = load_ip_prompt(IpPrompt::Repeat, NATIVE_RATE).unwrap();
        for addr in [
            std::net::Ipv4Addr::new(192, 168, 2, 72),
            std::net::Ipv4Addr::new(10, 0, 0, 1),
        ] {
            let full = compose_wifi_connected_ip(addr, NATIVE_RATE).unwrap();
            assert!(full.native);
            assert_eq!(full.rate, NATIVE_RATE);
            assert!(full.pcm.len() > ok.pcm.len() + intro.pcm.len() + repeat.pcm.len() + NATIVE_RATE * 5);
            let peak = full.pcm.iter().map(|v| v.abs()).max().unwrap_or(0);
            assert!(peak > 1_000, "{addr} peak too low: {peak}");
        }
    }
}
