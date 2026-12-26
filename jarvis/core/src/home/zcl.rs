//! Zigbee Cluster Library: кадры, значения атрибутов и перевод отчётов устройств в понятное состояние.

use serde_json::{Map, Value, json};

pub const HA_PROFILE: u16 = 0x0104;

pub mod cluster {
    pub const BASIC: u16 = 0x0000;
    pub const POWER: u16 = 0x0001;
    pub const IDENTIFY: u16 = 0x0003;
    pub const SCENES: u16 = 0x0005;
    pub const ON_OFF: u16 = 0x0006;
    pub const LEVEL: u16 = 0x0008;
    pub const ANALOG_INPUT: u16 = 0x000C;
    pub const MULTISTATE_INPUT: u16 = 0x0012;
    pub const COLOR: u16 = 0x0300;
    pub const ILLUMINANCE: u16 = 0x0400;
    pub const TEMPERATURE: u16 = 0x0402;
    pub const PRESSURE: u16 = 0x0403;
    pub const HUMIDITY: u16 = 0x0405;
    pub const OCCUPANCY: u16 = 0x0406;
    pub const IAS_ZONE: u16 = 0x0500;
    pub const METERING: u16 = 0x0702;
    pub const ELECTRICAL: u16 = 0x0B04;
    pub const TUYA: u16 = 0xEF00;
    pub const LUMI: u16 = 0xFCC0;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub specific: bool,
    pub from_server: bool,
    pub disable_default_rsp: bool,
    pub manufacturer: Option<u16>,
    pub seq: u8,
    pub cmd: u8,
}

pub fn parse(frame: &[u8]) -> Option<(Header, &[u8])> {
    let fc = *frame.first()?;
    let (manufacturer, rest) = if fc & 0x04 != 0 {
        (Some(u16::from_le_bytes([*frame.get(1)?, *frame.get(2)?])), frame.get(3..)?)
    } else {
        (None, frame.get(1..)?)
    };
    let (seq, cmd) = (*rest.first()?, *rest.get(1)?);
    Some((
        Header { specific: fc & 0x03 == 0x01, from_server: fc & 0x08 != 0, disable_default_rsp: fc & 0x10 != 0, manufacturer, seq, cmd },
        &rest[2..],
    ))
}

/// Кадр от координатора к устройству (клиент → сервер).
pub fn frame(specific: bool, manufacturer: Option<u16>, seq: u8, cmd: u8, payload: &[u8]) -> Vec<u8> {
    let mut fc = if specific { 0x01 } else { 0x00 };
    fc |= 0x10; // ответ «по умолчанию» не нужен, кроме ошибок
    let mut out = vec![];
    if let Some(m) = manufacturer {
        out.push(fc | 0x04);
        out.extend_from_slice(&m.to_le_bytes());
    } else {
        out.push(fc);
    }
    out.push(seq);
    out.push(cmd);
    out.extend_from_slice(payload);
    out
}

/// Ответ устройству (сервер → клиент): нужен Tuya на запрос времени и т. п.
pub fn reply_frame(specific: bool, seq: u8, cmd: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![if specific { 0x19 } else { 0x18 }, seq, cmd];
    out.extend_from_slice(payload);
    out
}

pub fn read_attrs(attrs: &[u16]) -> Vec<u8> {
    attrs.iter().flat_map(|a| a.to_le_bytes()).collect()
}

/// Настроить отчёт: атрибут, тип, мин/макс интервал (с) и порог изменения (для аналоговых).
pub fn configure_report(attr: u16, kind: u8, min: u16, max: u16, change: Option<u32>) -> Vec<u8> {
    let mut out = vec![0x00];
    out.extend_from_slice(&attr.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&min.to_le_bytes());
    out.extend_from_slice(&max.to_le_bytes());
    if let Some(c) = change {
        out.extend_from_slice(&c.to_le_bytes()[..type_size(kind).unwrap_or(2).min(4)]);
    }
    out
}

fn type_size(t: u8) -> Option<usize> {
    Some(match t {
        0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 => 1,
        0x09 | 0x19 | 0x21 | 0x29 | 0x31 | 0x38 | 0xE8 | 0xE9 => 2,
        0x0A | 0x1A | 0x22 | 0x2A => 3,
        0x0B | 0x1B | 0x23 | 0x2B | 0x39 | 0xE2 | 0xE0 | 0xE1 => 4,
        0x0C | 0x1C | 0x24 | 0x2C => 5,
        0x0D | 0x1D | 0x25 | 0x2D => 6,
        0x0E | 0x1E | 0x26 | 0x2E => 7,
        0x0F | 0x1F | 0x27 | 0x2F | 0x3A | 0xF0 => 8,
        0xF1 => 16,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Attr {
    Bool(bool),
    Uint(u64),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Attr {
    pub fn num(&self) -> Option<f64> {
        match self {
            Attr::Bool(b) => Some(*b as u8 as f64),
            Attr::Uint(v) => Some(*v as f64),
            Attr::Int(v) => Some(*v as f64),
            Attr::Float(v) => Some(*v),
            _ => None,
        }
    }
}

fn half_float(h: u16) -> f64 {
    let (s, e, m) = ((h >> 15) & 1, ((h >> 10) & 0x1f) as i32, (h & 0x3ff) as f64);
    let v = if e == 0 { m * 2f64.powi(-24) } else { (1.0 + m / 1024.0) * 2f64.powi(e - 15) };
    if s == 1 { -v } else { v }
}

/// Значение атрибута типа `t` в начале `b`; возвращает значение и сколько байт занято.
pub fn value(t: u8, b: &[u8]) -> Option<(Attr, usize)> {
    let le = |n: usize| -> Option<u64> { Some(b.get(..n)?.iter().rev().fold(0u64, |a, &x| (a << 8) | x as u64)) };
    Some(match t {
        0x10 => (Attr::Bool(*b.first()? != 0), 1),
        0x08..=0x0F | 0x18..=0x1F | 0x20..=0x27 | 0x30 | 0x31 | 0xE8 | 0xE9 | 0xE2 | 0xF0 => {
            let n = type_size(t)?;
            (Attr::Uint(le(n)?), n)
        }
        0x28..=0x2F => {
            let n = type_size(t)?;
            let raw = le(n)?;
            let shift = 64 - 8 * n as u32;
            (Attr::Int(((raw << shift) as i64) >> shift), n)
        }
        0x38 => (Attr::Float(half_float(le(2)? as u16)), 2),
        0x39 => (Attr::Float(f32::from_bits(le(4)? as u32) as f64), 4),
        0x3A => (Attr::Float(f64::from_bits(le(8)?)), 8),
        0x41 | 0x42 => {
            let n = *b.first()? as usize;
            let s = b.get(1..1 + n)?;
            let printable = std::str::from_utf8(s).is_ok_and(|x| !x.chars().any(|c| c.is_control() && c != '\0'));
            let v = if t == 0x42 && printable { Attr::Text(String::from_utf8_lossy(s).trim_end_matches('\0').trim().to_string()) } else { Attr::Bytes(s.to_vec()) };
            (v, 1 + n)
        }
        0x43 | 0x44 => {
            let n = le(2)? as usize;
            let s = b.get(2..2 + n)?;
            let v = if t == 0x44 { Attr::Text(String::from_utf8_lossy(s).to_string()) } else { Attr::Bytes(s.to_vec()) };
            (v, 2 + n)
        }
        _ => return None,
    })
}

/// Отчёт об атрибутах (команда 0x0A): [атрибут][тип][значение]...
pub fn parse_report(p: &[u8]) -> Vec<(u16, u8, Attr)> {
    let mut out = vec![];
    let mut i = 0;
    while i + 3 <= p.len() {
        let attr = u16::from_le_bytes([p[i], p[i + 1]]);
        let t = p[i + 2];
        let Some((v, n)) = value(t, &p[i + 3..]) else { break };
        out.push((attr, t, v));
        i += 3 + n;
    }
    out
}

/// Ответ на чтение (команда 0x01): [атрибут][статус][тип][значение]...
pub fn parse_read_rsp(p: &[u8]) -> Vec<(u16, u8, Attr)> {
    let mut out = vec![];
    let mut i = 0;
    while i + 3 <= p.len() {
        let attr = u16::from_le_bytes([p[i], p[i + 1]]);
        if p[i + 2] != 0 {
            i += 3;
            continue;
        }
        if i + 4 > p.len() {
            break;
        }
        let t = p[i + 3];
        let Some((v, n)) = value(t, &p[i + 4..]) else { break };
        out.push((attr, t, v));
        i += 4 + n;
    }
    out
}

fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (v * k).round() / k
}

/// Атрибут → свойства состояния устройства. Неизвестное пропускаем.
pub fn attr_state(cluster: u16, attr: u16, v: &Attr, zone_type: Option<u16>, out: &mut Map<String, Value>) {
    use cluster::*;
    let n = v.num();
    match (cluster, attr) {
        (ON_OFF, 0x0000) => {
            out.insert("on".into(), json!(n.unwrap_or(0.0) != 0.0));
        }
        (LEVEL, 0x0000) => {
            if let Some(l) = n {
                out.insert("brightness".into(), json!(((l / 254.0) * 100.0).round().clamp(1.0, 100.0) as i64));
            }
        }
        (COLOR, 0x0007) => {
            if let Some(m) = n.filter(|m| *m > 0.0) {
                out.insert("temperature_k".into(), json!((1_000_000.0 / m).round() as i64));
            }
        }
        (COLOR, 0x0003) => {
            if let Some(x) = n {
                out.insert("color_x".into(), json!(round(x / 65535.0, 4)));
            }
        }
        (COLOR, 0x0004) => {
            if let Some(y) = n {
                out.insert("color_y".into(), json!(round(y / 65535.0, 4)));
            }
        }
        (COLOR, 0x0008) => {
            if let Some(m) = n {
                out.insert("color_mode".into(), json!(match m as u8 { 0 => "hs", 1 => "xy", _ => "temp" }));
            }
        }
        (TEMPERATURE, 0x0000) => {
            if let Some(t) = n.filter(|t| *t != -32768.0) {
                out.insert("temperature".into(), json!(round(t / 100.0, 1)));
            }
        }
        (HUMIDITY, 0x0000) => {
            if let Some(h) = n.filter(|h| *h != 65535.0) {
                out.insert("humidity".into(), json!(round(h / 100.0, 1)));
            }
        }
        (PRESSURE, 0x0000) => {
            if let Some(p) = n {
                out.insert("pressure".into(), json!(round(p * 0.750062, 0)));
            }
        }
        (ILLUMINANCE, 0x0000) => {
            if let Some(l) = n {
                let lux = if l <= 0.0 { 0.0 } else { 10f64.powf((l - 1.0) / 10000.0) };
                out.insert("illuminance".into(), json!(lux.round() as i64));
            }
        }
        (OCCUPANCY, 0x0000) => {
            out.insert("motion".into(), json!(n.unwrap_or(0.0) as u64 & 1 == 1));
        }
        (POWER, 0x0020) => {
            if let Some(dv) = n.filter(|v| *v > 0.0 && *v < 255.0) {
                out.insert("voltage".into(), json!(round(dv / 10.0, 1)));
                out.entry("battery").or_insert(json!(battery_from_volts(dv / 10.0)));
            }
        }
        (POWER, 0x0021) => {
            if let Some(p) = n.filter(|p| *p <= 200.0) {
                out.insert("battery".into(), json!((p / 2.0).round() as i64));
            }
        }
        (ELECTRICAL, 0x050B) => {
            if let Some(w) = n {
                out.insert("power".into(), json!(round(w, 1)));
            }
        }
        (ELECTRICAL, 0x0505) => {
            if let Some(v) = n.filter(|v| *v < 65535.0) {
                out.insert("voltage".into(), json!(round(v, 0)));
            }
        }
        (ELECTRICAL, 0x0508) => {
            if let Some(a) = n.filter(|a| *a < 65535.0) {
                out.insert("current".into(), json!(round(a / 1000.0, 2)));
            }
        }
        (METERING, 0x0000) => {
            if let Some(e) = n {
                out.insert("energy".into(), json!(round(e / 1000.0, 2)));
            }
        }
        (ANALOG_INPUT, 0x0055) => {
            if let Some(w) = n {
                out.insert("power".into(), json!(round(w, 1)));
            }
        }
        (MULTISTATE_INPUT, 0x0055) => {
            if let Some(a) = n {
                let action = match a as i64 {
                    0 => "long",
                    1 => "single",
                    2 => "double",
                    3 => "triple",
                    4 => "quadruple",
                    255 => "release",
                    _ => "many",
                };
                out.insert("action".into(), json!(action));
            }
        }
        (IAS_ZONE, 0x0002) => {
            if let Some(s) = n {
                zone_state(s as u16, zone_type, out);
            }
        }
        (BASIC, 0xFF01) | (LUMI, 0x00F7) => {
            if let Attr::Bytes(b) = v {
                lumi_tlv(b, out);
            }
        }
        _ => {}
    }
}

/// Свойство состояния для типа зоны IAS: 0x000D движение, 0x0015 дверь/окно,
/// 0x002A протечка, 0x0028 дым, 0x002B газ, 0x0016 вибрация; неизвестный тип — `alarm`.
pub fn zone_key(zone_type: Option<u16>) -> &'static str {
    match zone_type {
        Some(0x000D) => "motion",
        Some(0x0015) => "contact_open",
        Some(0x002A) => "leak",
        Some(0x0028) => "smoke",
        Some(0x002B) => "gas",
        Some(0x0016) => "vibration",
        _ => "alarm",
    }
}

pub fn zone_state(status: u16, zone_type: Option<u16>, out: &mut Map<String, Value>) {
    let alarm = status & 0x0003 != 0;
    let key = zone_key(zone_type);
    out.insert(key.into(), json!(alarm));
    out.insert("battery_low".into(), json!(status & 0x0008 != 0));
    if status & 0x0004 != 0 {
        out.insert("tamper".into(), json!(true));
    }
}

/// Xiaomi/Aqara шлют сводку в атрибуте 0xFF01 (Basic) или 0x00F7 (0xFCC0): TLV [тег][тип][значение].
pub fn lumi_tlv(b: &[u8], out: &mut Map<String, Value>) {
    let mut i = 0;
    while i + 2 <= b.len() {
        let (tag, t) = (b[i], b[i + 1]);
        let Some((v, n)) = value(t, &b[i + 2..]) else { break };
        let num = v.num();
        match tag {
            0x01 => {
                if let Some(mv) = num.filter(|m| *m > 1000.0 && *m < 4000.0) {
                    out.insert("voltage".into(), json!(round(mv / 1000.0, 2)));
                    out.insert("battery".into(), json!(battery_from_volts(mv / 1000.0)));
                }
            }
            0x03 => {
                if let Some(t) = num.filter(|t| *t > -40.0 && *t < 125.0) {
                    out.insert("device_temperature".into(), json!(t));
                }
            }
            0x64 => match (t, num) {
                (0x10, Some(v)) => {
                    out.insert("on".into(), json!(v != 0.0));
                }
                (0x29, Some(v)) if v != -32768.0 => {
                    out.insert("temperature".into(), json!(round(v / 100.0, 1)));
                }
                _ => {}
            },
            0x65 => {
                if let (0x21, Some(h)) = (t, num) {
                    out.insert("humidity".into(), json!(round(h / 100.0, 1)));
                }
            }
            0x66 => {
                if let (0x2B, Some(p)) = (t, num) {
                    out.insert("pressure".into(), json!(round(p / 100.0 * 0.750062, 0)));
                }
            }
            0x95 => {
                if let Some(e) = num {
                    out.insert("energy".into(), json!(round(e, 2)));
                }
            }
            0x98 => {
                if let Some(w) = num {
                    out.insert("power".into(), json!(round(w, 1)));
                }
            }
            _ => {}
        }
        i += 2 + n;
    }
}

/// Батарейка CR2032/2×AA по напряжению, грубо: 2.7 В — 0 %, 3.1 В — 100 %.
pub fn battery_from_volts(v: f64) -> i64 {
    (((v - 2.7) / 0.4) * 100.0).round().clamp(0.0, 100.0) as i64
}

/// Нажатие кнопки, пришедшее командой (кнопка привязана к координатору).
pub fn command_action(cluster: u16, cmd: u8, payload: &[u8]) -> Option<String> {
    use cluster::*;
    Some(
        match (cluster, cmd) {
            (ON_OFF, 0x00) => "off",
            (ON_OFF, 0x01) => "on",
            (ON_OFF, 0x02) => "single",
            (ON_OFF, 0x40) => "off",
            (ON_OFF, 0x42) => "on",
            (ON_OFF, 0xFD) => match payload.first() {
                Some(0) => "single",
                Some(1) => "double",
                Some(2) => "long",
                _ => "single",
            },
            (LEVEL, 0x01) | (LEVEL, 0x05) => {
                if payload.first() == Some(&1) {
                    "brightness_down_hold"
                } else {
                    "brightness_up_hold"
                }
            }
            (LEVEL, 0x02) | (LEVEL, 0x06) => {
                if payload.first() == Some(&1) {
                    "brightness_down"
                } else {
                    "brightness_up"
                }
            }
            (LEVEL, 0x03) | (LEVEL, 0x07) => "brightness_stop",
            (SCENES, 0x05) => return Some(format!("scene_{}", payload.get(2).copied().unwrap_or(0))),
            (COLOR, 0x0A) | (COLOR, 0x4B) | (COLOR, 0x4C) => "color_temperature",
            _ => return None,
        }
        .to_string(),
    )
}

/// Tuya EF00: [seq BE16] затем записи [dp][тип][длина BE16][значение].
pub fn tuya_dps(p: &[u8]) -> Vec<(u8, Value)> {
    let mut out = vec![];
    let mut i = 2;
    while i + 4 <= p.len() {
        let (dp, t, len) = (p[i], p[i + 1], u16::from_be_bytes([p[i + 2], p[i + 3]]) as usize);
        let Some(raw) = p.get(i + 4..i + 4 + len) else { break };
        let be = raw.iter().fold(0u64, |a, &x| (a << 8) | x as u64);
        let v = match t {
            0x01 => json!(be != 0),
            0x02 => json!(be as u32 as i32),
            0x04 => json!(be),
            0x03 => json!(String::from_utf8_lossy(raw)),
            _ => json!(hex(raw)),
        };
        out.push((dp, v));
        i += 4 + len;
    }
    out
}

pub fn tuya_set(seq: u16, dp: u8, value: &Value) -> Vec<u8> {
    let (t, data): (u8, Vec<u8>) = match value {
        Value::Bool(b) => (0x01, vec![*b as u8]),
        Value::Number(n) => (0x02, (n.as_i64().unwrap_or(0) as i32).to_be_bytes().to_vec()),
        Value::String(s) => (0x03, s.as_bytes().to_vec()),
        _ => (0x01, vec![0]),
    };
    let mut out = seq.to_be_bytes().to_vec();
    out.push(dp);
    out.push(t);
    out.extend_from_slice(&(data.len() as u16).to_be_bytes());
    out.extend_from_slice(&data);
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// sRGB → CIE xy для команды «цвет».
pub fn rgb_to_xy(r: u8, g: u8, b: u8) -> (f64, f64) {
    let lin = |c: u8| {
        let c = c as f64 / 255.0;
        if c > 0.04045 { ((c + 0.055) / 1.055).powf(2.4) } else { c / 12.92 }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let x = r * 0.4124 + g * 0.3576 + b * 0.1805;
    let y = r * 0.2126 + g * 0.7152 + b * 0.0722;
    let z = r * 0.0193 + g * 0.1192 + b * 0.9505;
    let s = x + y + z;
    if s <= 0.0 { (0.3127, 0.3290) } else { (x / s, y / s) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_temperature_report() {
        // fc=0x18 (сервер→клиент, без ответа), seq 5, cmd 0x0A, attr 0 int16 2150
        let f = [0x18, 0x05, 0x0A, 0x00, 0x00, 0x29, 0x66, 0x08];
        let (h, p) = parse(&f).unwrap();
        assert!(!h.specific && h.from_server && h.cmd == 0x0A);
        let r = parse_report(p);
        let mut st = Map::new();
        attr_state(cluster::TEMPERATURE, r[0].0, &r[0].2, None, &mut st);
        assert_eq!(st["temperature"], json!(21.5));
    }

    #[test]
    fn parses_read_rsp_with_failed_attr() {
        // manufacturer OK "LUMI", model unsupported
        let p = [0x04, 0x00, 0x00, 0x42, 0x04, b'L', b'U', b'M', b'I', 0x05, 0x00, 0x86];
        let r = parse_read_rsp(&p);
        assert_eq!(r, vec![(0x0004, 0x42, Attr::Text("LUMI".into()))]);
    }

    #[test]
    fn negative_int16() {
        assert_eq!(value(0x29, &[0x18, 0xFC]).unwrap().0, Attr::Int(-1000));
    }

    #[test]
    fn manufacturer_frame_and_lumi_tlv() {
        let f = frame(true, Some(0x115F), 7, 0x01, &[]);
        assert_eq!(f, vec![0x15, 0x5F, 0x11, 7, 1]);
        let mut st = Map::new();
        lumi_tlv(&[0x01, 0x21, 0xB8, 0x0B, 0x64, 0x29, 0x2A, 0x09], &mut st);
        assert_eq!(st["voltage"], json!(3.0));
        assert_eq!(st["temperature"], json!(23.5));
    }

    #[test]
    fn zone_and_buttons() {
        let mut st = Map::new();
        zone_state(0x0001, Some(0x0015), &mut st);
        assert_eq!(st["contact_open"], json!(true));
        assert_eq!(zone_key(Some(0x0015)), "contact_open");
        assert_eq!(zone_key(Some(0x000D)), "motion");
        assert_eq!(zone_key(None), "alarm");
        assert_eq!(command_action(cluster::ON_OFF, 0x02, &[]).as_deref(), Some("single"));
        assert_eq!(command_action(cluster::ON_OFF, 0xFD, &[1]).as_deref(), Some("double"));
    }

    #[test]
    fn tuya_roundtrip() {
        let set = tuya_set(1, 1, &json!(true));
        let mut msg = vec![0, 1];
        msg.extend_from_slice(&set[2..]);
        assert_eq!(tuya_dps(&msg), vec![(1, json!(true))]);
    }
}
