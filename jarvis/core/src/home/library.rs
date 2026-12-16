//! Библиотека профилей Zigbee-устройств по аналогии с HOMEd Device Library (wiki.homed.dev):
//! распознавание моделей Aqara/Lumi, Tuya (включая DP 0xEF00), Sonoff и IKEA,
//! описание возможностей (`exposes`), а также пользовательские JSON-определения в `<data_dir>/zigbee-devices/*.json`.

use super::{Device, zcl::cluster};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TuyaDpRule {
    pub dp: u8,
    pub property: String,
    pub data_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    pub invert: bool,
    pub writable: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub enum_map: BTreeMap<i64, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceProfile {
    pub model_names: Vec<String>,
    pub manufacturer_names: Vec<String>,
    pub kind: String,
    pub description: String,
    pub exposes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tuya_dps: Vec<TuyaDpRule>,
}

pub struct Library {
    profiles: Vec<DeviceProfile>,
}

fn dp_rule(dp: u8, property: &str, data_type: &str, scale: Option<f64>, writable: bool) -> TuyaDpRule {
    TuyaDpRule {
        dp,
        property: property.into(),
        data_type: data_type.into(),
        scale,
        invert: false,
        writable,
        enum_map: BTreeMap::new(),
    }
}

fn profile(
    models: &[&str],
    manufacturers: &[&str],
    kind: &str,
    description: &str,
    exposes: &[&str],
    tuya_dps: Vec<TuyaDpRule>,
) -> DeviceProfile {
    DeviceProfile {
        model_names: models.iter().map(|s| (*s).to_string()).collect(),
        manufacturer_names: manufacturers.iter().map(|s| (*s).to_string()).collect(),
        kind: kind.into(),
        description: description.into(),
        exposes: exposes.iter().map(|s| (*s).to_string()).collect(),
        tuya_dps,
    }
}

fn glob_match(pattern: &str, value: &str) -> bool {
    let p: Vec<char> = pattern.trim().to_ascii_lowercase().chars().collect();
    let v: Vec<char> = value.trim().to_ascii_lowercase().chars().collect();
    if p.is_empty() {
        return false;
    }
    let mut dp = vec![vec![false; v.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
        for j in 1..=v.len() {
            dp[i][j] = if p[i - 1] == '*' {
                dp[i - 1][j] || dp[i][j - 1]
            } else {
                dp[i - 1][j - 1] && p[i - 1] == v[j - 1]
            };
        }
    }
    dp[p.len()][v.len()]
}

fn matches_any(patterns: &[String], actual: &str) -> bool {
    !patterns.is_empty() && patterns.iter().any(|p| glob_match(p, actual))
}

fn parse_external_profiles(raw: &[u8]) -> Result<Vec<DeviceProfile>, String> {
    let val: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    if let Some(arr) = val.as_array() {
        serde_json::from_value(Value::Array(arr.clone())).map_err(|e| e.to_string())
    } else if let Some(arr) = val.get("devices").and_then(Value::as_array) {
        serde_json::from_value(Value::Array(arr.clone())).map_err(|e| e.to_string())
    } else if val.is_object() {
        Ok(vec![serde_json::from_value(val).map_err(|e| e.to_string())?])
    } else {
        Err("ожидается JSON-объект, массив или {\"devices\": [...]}".into())
    }
}

impl Library {
    pub fn builtin() -> Self {
        let mut trv_modes = BTreeMap::new();
        trv_modes.insert(0, "auto".into());
        trv_modes.insert(1, "heat".into());
        trv_modes.insert(2, "off".into());

        Self {
            profiles: vec![
                // Aqara / Lumi
                profile(
                    &["lumi.weather"],
                    &[],
                    "sensor",
                    "Aqara датчик климата и давления",
                    &["temperature", "humidity", "pressure", "battery"],
                    vec![],
                ),
                profile(
                    &["lumi.sensor_ht"],
                    &[],
                    "sensor",
                    "Xiaomi/Aqara датчик температуры и влажности",
                    &["temperature", "humidity", "battery"],
                    vec![],
                ),
                profile(
                    &["lumi.sensor_motion", "lumi.sensor_motion.aq2", "lumi.motion.ac02"],
                    &[],
                    "sensor",
                    "Aqara датчик движения",
                    &["occupancy", "illuminance", "battery"],
                    vec![],
                ),
                profile(
                    &["lumi.sensor_magnet", "lumi.sensor_magnet.aq2"],
                    &[],
                    "sensor",
                    "Aqara датчик открытия",
                    &["contact", "battery"],
                    vec![],
                ),
                profile(
                    &["lumi.sensor_wleak.aq1"],
                    &[],
                    "sensor",
                    "Aqara датчик протечки",
                    &["water_leak", "battery"],
                    vec![],
                ),
                profile(
                    &["lumi.sensor_switch", "lumi.sensor_switch.aq2", "lumi.sensor_switch.aq3", "lumi.remote.b1acn01"],
                    &[],
                    "button",
                    "Aqara беспроводная кнопка",
                    &["action", "battery"],
                    vec![],
                ),
                profile(
                    &["lumi.ctrl_neutral1", "lumi.ctrl_ln1*", "lumi.switch.b1*"],
                    &[],
                    "switch",
                    "Aqara одноклавишный выключатель",
                    &["switch"],
                    vec![],
                ),
                profile(
                    &["lumi.ctrl_neutral2", "lumi.ctrl_ln2*", "lumi.switch.b2*"],
                    &[],
                    "switch",
                    "Aqara двухклавишный выключатель",
                    &["switch", "switch_2"],
                    vec![],
                ),
                profile(
                    &["lumi.plug.maeu01", "lumi.plug*"],
                    &[],
                    "socket",
                    "Aqara умная розетка с энергомониторингом",
                    &["switch", "power", "energy", "voltage", "current"],
                    vec![],
                ),
                // Tuya стандартные кластеры
                profile(
                    &["TS011F"],
                    &[],
                    "socket",
                    "Tuya умная розетка",
                    &["switch", "power", "energy", "voltage", "current"],
                    vec![],
                ),
                profile(
                    &["TS0001", "TS0011"],
                    &[],
                    "switch",
                    "Tuya 1-канальное реле / выключатель",
                    &["switch"],
                    vec![],
                ),
                profile(
                    &["TS0002", "TS0012"],
                    &[],
                    "switch",
                    "Tuya 2-канальное реле / выключатель",
                    &["switch", "switch_2"],
                    vec![],
                ),
                profile(
                    &["TS0201"],
                    &[],
                    "sensor",
                    "Tuya датчик температуры и влажности",
                    &["temperature", "humidity", "battery"],
                    vec![],
                ),
                profile(
                    &["TS0202"],
                    &[],
                    "sensor",
                    "Tuya датчик движения",
                    &["occupancy", "battery"],
                    vec![],
                ),
                profile(
                    &["TS0203"],
                    &[],
                    "sensor",
                    "Tuya датчик открытия двери/окна",
                    &["contact", "battery"],
                    vec![],
                ),
                profile(
                    &["TS0207"],
                    &[],
                    "sensor",
                    "Tuya датчик протечки",
                    &["water_leak", "battery"],
                    vec![],
                ),
                profile(
                    &["TS0041", "TS0042", "TS0043", "TS0044", "TS004F"],
                    &[],
                    "button",
                    "Tuya беспроводная кнопка / сценарист",
                    &["action", "battery"],
                    vec![],
                ),
                profile(
                    &["TS0505B", "TS0505A"],
                    &[],
                    "light",
                    "Tuya лампа/лента RGB+CCT",
                    &["light", "brightness", "color_temp", "color_rgb"],
                    vec![],
                ),
                profile(
                    &["TS0502B", "TS0502A"],
                    &[],
                    "light",
                    "Tuya лампа с регулировкой температуры света",
                    &["light", "brightness", "color_temp"],
                    vec![],
                ),
                profile(
                    &["TS0501B"],
                    &[],
                    "light",
                    "Tuya диммируемая лампа",
                    &["light", "brightness"],
                    vec![],
                ),
                // Tuya 0xEF00 / TS0601 (специфичные производители идут перед общим fallback)
                profile(
                    &["TS0601"],
                    &["_TZE200_bjawzodf", "_TZE200_locansqn", "_TZE200_zl1kmjqx", "_TZE200_a8sdabtg"],
                    "sensor",
                    "Tuya датчик климата (0xEF00)",
                    &["temperature", "humidity", "battery"],
                    vec![
                        dp_rule(1, "temperature", "value", Some(0.1), false),
                        dp_rule(2, "humidity", "value", None, false),
                        dp_rule(4, "battery", "value", None, false),
                    ],
                ),
                profile(
                    &["TS0601"],
                    &["_TZE200_myd45weu", "_TZE204_myd45weu"],
                    "sensor",
                    "Tuya датчик влажности и температуры почвы",
                    &["temperature", "humidity", "battery"],
                    vec![
                        dp_rule(3, "humidity", "value", None, false),
                        dp_rule(5, "temperature", "value", None, false),
                        dp_rule(15, "battery", "value", None, false),
                    ],
                ),
                profile(
                    &["TS0601"],
                    &["_TZE204_ztc6ggyl", "_TZE204_ijxvkhd0", "_TZE200_ar0slwnd", "_TZE204_qasjif9e", "_TZE204_sxm7l9xa"],
                    "sensor",
                    "Tuya радар присутствия (mmWave)",
                    &["occupancy", "illuminance", "distance"],
                    vec![
                        dp_rule(1, "occupancy", "bool", None, false),
                        dp_rule(9, "distance", "value", Some(0.01), false),
                        dp_rule(102, "illuminance", "value", None, false),
                        dp_rule(104, "illuminance", "value", None, false),
                    ],
                ),
                profile(
                    &["TS0601"],
                    &["_TZE200_dfxkcots", "_TZE200_3p5ydos3", "_TZE200_1agwnems", "_TZE200_la2c2uo9"],
                    "light",
                    "Tuya диммер (0xEF00)",
                    &["light", "brightness"],
                    vec![
                        dp_rule(1, "on", "bool", None, true),
                        dp_rule(2, "brightness", "value", Some(0.1), true),
                    ],
                ),
                profile(
                    &["TS0601"],
                    &["_TZE200_ckud7u2l", "_TZE200_cwnjrr72", "_TZE200_a4bpgplm", "_TZE200_hue3yfsn", "_TZE204_ltwbm23f", "_TZE200_b6wax7g0"],
                    "climate",
                    "Tuya термоголовка / термостат (0xEF00)",
                    &["thermostat", "temperature", "target_temperature", "system_mode", "battery"],
                    vec![
                        dp_rule(2, "target_temperature", "value", Some(0.5), true),
                        dp_rule(3, "temperature", "value", Some(0.5), false),
                        TuyaDpRule {
                            dp: 4,
                            property: "system_mode".into(),
                            data_type: "enum".into(),
                            scale: None,
                            invert: false,
                            writable: true,
                            enum_map: trv_modes,
                        },
                        dp_rule(7, "child_lock", "bool", None, true),
                        dp_rule(13, "battery", "value", None, false),
                    ],
                ),
                // Sonoff
                profile(
                    &["SNZB-01", "SNZB-01P"],
                    &[],
                    "button",
                    "Sonoff беспроводная кнопка",
                    &["action", "battery"],
                    vec![],
                ),
                profile(
                    &["SNZB-02", "SNZB-02D", "SNZB-02P"],
                    &[],
                    "sensor",
                    "Sonoff датчик температуры и влажности",
                    &["temperature", "humidity", "battery"],
                    vec![],
                ),
                profile(
                    &["SNZB-03", "SNZB-03P"],
                    &[],
                    "sensor",
                    "Sonoff датчик движения",
                    &["occupancy", "battery"],
                    vec![],
                ),
                profile(
                    &["SNZB-04", "SNZB-04P"],
                    &[],
                    "sensor",
                    "Sonoff датчик открытия",
                    &["contact", "battery"],
                    vec![],
                ),
                profile(
                    &["S26R2ZB*"],
                    &[],
                    "socket",
                    "Sonoff умная розетка",
                    &["switch"],
                    vec![],
                ),
                profile(
                    &["ZBMINI", "ZBMINIL2", "ZBMINIR2"],
                    &[],
                    "switch",
                    "Sonoff мини-реле",
                    &["switch"],
                    vec![],
                ),
                // IKEA
                profile(
                    &["TRADFRI bulb*"],
                    &[],
                    "light",
                    "IKEA лампа TRADFRI",
                    &["light", "brightness", "color_temp"],
                    vec![],
                ),
                profile(
                    &["TRADFRI control outlet*"],
                    &[],
                    "socket",
                    "IKEA розетка TRADFRI",
                    &["switch"],
                    vec![],
                ),
                profile(
                    &["TRADFRI on/off switch*", "STYRBAR*", "RODRET*", "SOMRIG*"],
                    &[],
                    "button",
                    "IKEA пульт / кнопка",
                    &["action", "battery"],
                    vec![],
                ),
                // Общий fallback для неизвестных TS0601 (в самом конце)
                profile(
                    &["TS0601"],
                    &[],
                    "other",
                    "Tuya устройство (0xEF00)",
                    &["switch"],
                    vec![dp_rule(1, "on", "bool", None, true)],
                ),
            ],
        }
    }

    /// Загрузить встроенную библиотеку и пользовательские переопределения из `<data_dir>/zigbee-devices/*.json`.
    pub fn load(data_dir: &Path) -> Self {
        let mut custom = Vec::new();
        let dir = data_dir.join("zigbee-devices");
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut paths: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")))
                .collect();
            paths.sort();
            for path in paths {
                let Ok(bytes) = std::fs::read(&path) else { continue };
                match parse_external_profiles(&bytes) {
                    Ok(mut list) => custom.append(&mut list),
                    Err(err) => log::warn!("zigbee-library: ошибка чтения {}: {err}", path.display()),
                }
            }
        }
        let mut base = Self::builtin();
        if !custom.is_empty() {
            custom.extend(base.profiles);
            base.profiles = custom;
        }
        base
    }

    /// Найти подходящий профиль устройства по модели и производителю (внешние правила приоритетнее встроенных).
    pub fn match_device(&self, model: &str, manufacturer: &str) -> Option<&DeviceProfile> {
        let model = model.trim();
        let manufacturer = manufacturer.trim();
        if model.is_empty() && manufacturer.is_empty() {
            return None;
        }
        self.profiles.iter().find(|p| {
            let model_ok = p.model_names.is_empty() || (!model.is_empty() && matches_any(&p.model_names, model));
            let mfr_ok = p.manufacturer_names.is_empty()
                || (!manufacturer.is_empty() && matches_any(&p.manufacturer_names, manufacturer));
            model_ok && mfr_ok && (!p.model_names.is_empty() || !p.manufacturer_names.is_empty())
        })
    }

    /// Декодировать входящий Tuya 0xEF00 DP по профилю устройства.
    pub fn decode_tuya_dp(&self, model: &str, manufacturer: &str, dp: u8, raw: &Value) -> Option<(String, Value)> {
        let prof = self.match_device(model, manufacturer)?;
        let rule = prof.tuya_dps.iter().find(|r| r.dp == dp)?;
        if rule.property.trim().is_empty() {
            return None;
        }
        let val = match rule.data_type.as_str() {
            "bool" => {
                let b = raw
                    .as_bool()
                    .or_else(|| raw.as_i64().map(|n| n != 0))?;
                json!(if rule.invert { !b } else { b })
            }
            "enum" => {
                if let Some(n) = raw.as_i64() {
                    if let Some(label) = rule.enum_map.get(&n) {
                        json!(label)
                    } else {
                        json!(n)
                    }
                } else {
                    raw.clone()
                }
            }
            _ => {
                if let (Some(scale), Some(n)) = (rule.scale, raw.as_f64()) {
                    let scaled = n * scale;
                    let rounded = (scaled * 100.0).round() / 100.0;
                    if rounded.fract().abs() < 1e-6 {
                        json!(rounded as i64)
                    } else {
                        json!(rounded)
                    }
                } else {
                    raw.clone()
                }
            }
        };
        Some((rule.property.clone(), val))
    }

    /// Преобразовать команду панели/голоса в список `(dp, Value)` для отправки через Tuya 0xEF00.
    pub fn encode_tuya_cmd(&self, model: &str, manufacturer: &str, cmd: &Value) -> Vec<(u8, Value)> {
        let Some(prof) = self.match_device(model, manufacturer) else {
            return vec![];
        };
        let Some(obj) = cmd.as_object() else {
            return vec![];
        };
        let mut out = Vec::new();
        for rule in prof.tuya_dps.iter().filter(|r| r.writable && !r.property.trim().is_empty()) {
            let candidate = obj.get(&rule.property).or_else(|| {
                if rule.property == "on" {
                    obj.get("switch")
                } else if rule.property == "switch" {
                    obj.get("on")
                } else {
                    None
                }
            });
            let Some(input) = candidate else { continue };
            let encoded = match rule.data_type.as_str() {
                "bool" => {
                    let Some(b) = input.as_bool().or_else(|| input.as_i64().map(|n| n != 0)) else {
                        continue;
                    };
                    json!(if rule.invert { !b } else { b })
                }
                "enum" => {
                    if let Some(s) = input.as_str() {
                        if let Some((&k, _)) = rule.enum_map.iter().find(|(_, v)| v.eq_ignore_ascii_case(s)) {
                            json!(k)
                        } else {
                            continue;
                        }
                    } else if let Some(n) = input.as_i64() {
                        json!(n)
                    } else {
                        continue;
                    }
                }
                _ => {
                    if let Some(n) = input.as_f64() {
                        let raw = match rule.scale {
                            Some(s) if s > 0.0 => (n / s).round() as i64,
                            _ => n.round() as i64,
                        };
                        json!(raw)
                    } else {
                        input.clone()
                    }
                }
            };
            out.push((rule.dp, encoded));
        }
        out
    }
}

/// Получить список способностей (`exposes`) из профиля или эндпоинтов устройства.
pub fn derive_exposes(d: &Device, profile: Option<&DeviceProfile>) -> Vec<String> {
    if let Some(p) = profile
        && !p.exposes.is_empty()
    {
        return p.exposes.clone();
    }
    let mut out = Vec::new();
    let mut push = |name: &str| {
        if !out.iter().any(|x| x == name) {
            out.push(name.to_string());
        }
    };
    if d.has_in(cluster::ON_OFF) {
        push(if d.kind == "light" { "light" } else { "switch" });
    }
    if d.has_in(cluster::LEVEL) {
        push("brightness");
    }
    if d.has_in(cluster::COLOR) {
        push("color_temp");
        push("color_rgb");
    }
    if d.has_in(cluster::ELECTRICAL) || d.has_in(cluster::METERING) {
        push("power");
        push("energy");
    }
    if d.has_in(cluster::TEMPERATURE) {
        push("temperature");
    }
    if d.has_in(cluster::HUMIDITY) {
        push("humidity");
    }
    if d.has_in(cluster::PRESSURE) {
        push("pressure");
    }
    if d.has_in(cluster::ILLUMINANCE) {
        push("illuminance");
    }
    if d.has_in(cluster::OCCUPANCY) {
        push("occupancy");
    }
    if d.has_in(cluster::POWER) {
        push("battery");
    }
    if d.has_in(cluster::IAS_ZONE) {
        push(match d.zone_type {
            Some(0x0015) => "contact",
            Some(0x000D) => "occupancy",
            Some(0x002A) => "water_leak",
            Some(0x0028) => "smoke",
            Some(0x002B) => "gas",
            _ => "ias_zone",
        });
    }
    if d.has_in(cluster::MULTISTATE_INPUT) || d.has_out(cluster::ON_OFF) || d.has_out(cluster::SCENES) {
        push("action");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::zigbee::Endpoint;

    #[test]
    fn matches_builtin_and_wildcards() {
        let lib = Library::builtin();
        let plug = lib.match_device("lumi.plug.maeu01", "LUMI").unwrap();
        assert_eq!(plug.kind, "socket");
        assert!(plug.exposes.contains(&"power".to_string()));

        let bulb = lib.match_device("TRADFRI bulb E27 WS 806lm", "IKEA of Sweden").unwrap();
        assert_eq!(bulb.kind, "light");

        let unknown_tuya = lib.match_device("TS0601", "_TZE200_unknown123").unwrap();
        assert_eq!(unknown_tuya.kind, "other");
        let radar = lib.match_device("TS0601", "_TZE204_ztc6ggyl").unwrap();
        assert_eq!(radar.kind, "sensor");
        assert!(radar.exposes.contains(&"distance".to_string()));
    }

    #[test]
    fn external_json_overrides_builtin_without_crashing_on_bad_files() {
        let dir = std::env::temp_dir().join(format!("jarvis-zb-lib-{}", crate::settings::rand_hex(4)));
        let dev_dir = dir.join("zigbee-devices");
        std::fs::create_dir_all(&dev_dir).unwrap();
        std::fs::write(dev_dir.join("01-bad.json"), b"{not valid json").unwrap();
        std::fs::write(
            dev_dir.join("02-custom.json"),
            br#"{
              "modelNames": ["TS0601"],
              "manufacturerNames": ["_TZE200_custom99"],
              "kind": "light",
              "description": "Custom dimmer",
              "exposes": ["light", "brightness"],
              "tuyaDps": [
                {"dp": 1, "property": "on", "dataType": "bool", "writable": true},
                {"dp": 2, "property": "brightness", "dataType": "value", "scale": 0.1, "writable": true}
              ]
            }"#,
        )
        .unwrap();

        let lib = Library::load(&dir);
        let prof = lib.match_device("TS0601", "_TZE200_custom99").unwrap();
        assert_eq!(prof.kind, "light");
        assert_eq!(
            lib.decode_tuya_dp("TS0601", "_TZE200_custom99", 2, &json!(450)),
            Some(("brightness".into(), json!(45)))
        );
        assert_eq!(
            lib.encode_tuya_cmd("TS0601", "_TZE200_custom99", &json!({"on": true, "brightness": 45})),
            vec![(1, json!(true)), (2, json!(450))]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn decodes_trv_enum_and_scaled_temperature() {
        let lib = Library::builtin();
        assert_eq!(
            lib.decode_tuya_dp("TS0601", "_TZE200_ckud7u2l", 3, &json!(43)),
            Some(("temperature".into(), json!(21.5)))
        );
        assert_eq!(
            lib.decode_tuya_dp("TS0601", "_TZE200_ckud7u2l", 4, &json!(1)),
            Some(("system_mode".into(), json!("heat")))
        );
        assert_eq!(
            lib.encode_tuya_cmd("TS0601", "_TZE200_ckud7u2l", &json!({"target_temperature": 22.5, "system_mode": "auto"})),
            vec![(2, json!(45)), (4, json!(0))]
        );
    }

    #[test]
    fn derives_exposes_when_no_profile_matches() {
        let d = Device {
            kind: "sensor".into(),
            zone_type: Some(0x0015),
            endpoints: vec![Endpoint {
                id: 1,
                profile: 0x0104,
                device: 0x0402,
                inputs: vec![cluster::IAS_ZONE, cluster::POWER, cluster::TEMPERATURE],
                outputs: vec![],
            }],
            ..Default::default()
        };
        assert_eq!(derive_exposes(&d, None), vec!["temperature", "battery", "contact"]);
    }
}
