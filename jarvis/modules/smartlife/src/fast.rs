use super::{Device, Function};
use jarvis_home_common::{
    normal,
    parser::{
        CoverAction, HomeIntent, hex_to_hsv, is_cover_word, is_generic_light, parse_intent,
        room_matches, stems, subset_stems,
    },
};
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn switches(device: &Device) -> impl Iterator<Item = &Function> {
    device.funcs.iter().filter(|f| {
        f.kind == "Boolean"
            && (matches!(f.code.as_str(), "switch_led" | "switch" | "led_switch")
                || f.code.strip_prefix("switch_").is_some_and(|n| {
                    !n.starts_with('0') && n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit())
                }))
    })
}

fn light(device: &Device) -> bool {
    matches!(
        device.category.as_str(),
        "dj" | "dd" | "xdd" | "fwd" | "dc" | "tgq" | "tgkg" | "fsd" | "gyd" | "tyndj" | "kg"
    ) || switches(device).any(|f| f.code == "switch_led")
}

fn is_cover(device: &Device) -> bool {
    matches!(device.category.as_str(), "cl" | "clkg" | "mc")
        || device
            .funcs
            .iter()
            .any(|f| matches!(f.code.as_str(), "control" | "mach_operate"))
}

fn is_climate(device: &Device) -> bool {
    matches!(device.category.as_str(), "kt" | "wk" | "rs")
        || device.funcs.iter().any(|f| f.code == "temp_set")
}

fn func<'a>(device: &'a Device, names: &[&str]) -> Option<&'a Function> {
    names.iter().find_map(|c| device.funcs.iter().find(|f| f.code == *c))
}

fn range_bounds(f: &Function, default_min: i64, default_max: i64) -> (i64, i64) {
    let Ok(v) = serde_json::from_str::<Value>(&f.values) else {
        return (default_min, default_max);
    };
    let min = v["min"].as_i64().unwrap_or(default_min);
    let max = v["max"].as_i64().unwrap_or(default_max);
    if max > min { (min, max) } else { (default_min, default_max) }
}

fn enum_allows(f: &Function, opt: &str) -> bool {
    serde_json::from_str::<Value>(&f.values)
        .ok()
        .and_then(|v| v["range"].as_array().cloned())
        .is_none_or(|arr| arr.is_empty() || arr.iter().any(|x| x.as_str() == Some(opt)))
}

fn select_devices(
    devices: Vec<Device>,
    target: &str,
    room: Option<&str>,
    everywhere: bool,
    speaker_room: &str,
    pred: impl Fn(&Device) -> bool,
) -> Vec<Device> {
    let named_room = room.map(|r| {
        devices
            .iter()
            .map(|d| &d.room)
            .find(|dr| room_matches(dr, r))
            .cloned()
    });
    if room.is_some() && named_room.as_ref().is_none_or(|x| x.is_none()) {
        return vec![];
    }
    let resolved_room = named_room.flatten();
    let active_room = resolved_room.as_deref().unwrap_or(speaker_room);
    let in_room = |d: &Device| {
        everywhere
            || active_room.is_empty()
            || room_matches(&d.room, active_room)
            || normal(&d.room) == normal(active_room)
    };
    let generic_light = is_generic_light(target) || everywhere;
    let generic_cover = is_cover_word(target) && stems(target).len() <= 1;
    let query = stems(target);
    let query_mentions_socket = query.iter().any(|s| s.starts_with("розет"));

    let mut picked: Vec<Device> = devices
        .into_iter()
        .filter(|d| {
            if !pred(d) {
                return false;
            }
            if resolved_room.is_some() && !everywhere && !in_room(d) {
                return false;
            }
            if generic_light {
                return light(d) && in_room(d);
            }
            if generic_cover {
                return is_cover(d) && in_room(d);
            }
            if query.is_empty() {
                return in_room(d);
            }
            let dev_stems = stems(&d.name);
            let is_socket = d.category == "cz" || dev_stems.iter().any(|s| s.starts_with("розет"));
            if is_socket && dev_stems.len() > 1 && !query_mentions_socket && query.len() < dev_stems.len() {
                return false;
            }
            subset_stems(&query, &dev_stems)
        })
        .collect();
    if !generic_light && !generic_cover && picked.len() > 1 && picked.iter().any(&in_room) {
        picked.retain(&in_room);
    }
    picked
}

#[cfg(test)]
pub fn pick(text: &str, devices: Vec<Device>, speaker_room: &str) -> Option<(bool, Vec<Device>)> {
    let Some(HomeIntent::Power { on, target, room, everywhere }) = parse_intent(text) else {
        return None;
    };
    let picked = select_devices(devices, &target, room.as_deref(), everywhere, speaker_room, |d| {
        switches(d).next().is_some()
    });
    (!picked.is_empty()).then_some((on, picked))
}

pub fn plan(
    text: &str,
    devices: Vec<Device>,
    speaker_room: &str,
) -> Vec<(Device, HashMap<String, Value>)> {
    let Some(intent) = parse_intent(text) else {
        return vec![];
    };
    match intent {
        HomeIntent::Power { on, target, room, everywhere } => {
            let picked = select_devices(devices, &target, room.as_deref(), everywhere, speaker_room, |d| {
                switches(d).next().is_some()
            });
            picked
                .into_iter()
                .map(|d| {
                    let cmds: HashMap<String, Value> = switches(&d)
                        .map(|f| (f.code.clone(), Value::Bool(on)))
                        .collect();
                    (d, cmds)
                })
                .filter(|(_, cmds)| !cmds.is_empty())
                .collect()
        }
        HomeIntent::Brightness { pct, delta, target, room, everywhere } => {
            let picked = select_devices(devices, &target, room.as_deref(), everywhere, speaker_room, |d| {
                light(d) && func(d, &["bright_value_v2", "bright_value"]).is_some()
            });
            let p = pct.unwrap_or_else(|| if delta.unwrap_or(0) >= 0 { 75 } else { 25 }).clamp(1, 100);
            picked
                .into_iter()
                .filter_map(|d| {
                    let bf = func(&d, &["bright_value_v2", "bright_value"])?;
                    let (min, max) = range_bounds(
                        bf,
                        if bf.code == "bright_value_v2" { 10 } else { 0 },
                        if bf.code == "bright_value_v2" { 1000 } else { 255 },
                    );
                    let scaled = min + ((max - min) * i64::from(p)) / 100;
                    let mut cmds = HashMap::new();
                    if let Some(sw) = switches(&d).next() {
                        cmds.insert(sw.code.clone(), Value::Bool(true));
                    }
                    cmds.insert(bf.code.clone(), json!(scaled.clamp(min, max)));
                    Some((d, cmds))
                })
                .collect()
        }
        HomeIntent::Color { hex, temp_k, target, room, everywhere } => {
            let picked = select_devices(devices, &target, room.as_deref(), everywhere, speaker_room, |d| {
                light(d)
                    && (hex.is_some() && func(d, &["colour_data_v2", "colour_data"]).is_some()
                        || temp_k.is_some() && func(d, &["temp_value_v2", "temp_value"]).is_some())
            });
            picked
                .into_iter()
                .filter_map(|d| {
                    let mut cmds = HashMap::new();
                    if let Some((h, s, v)) = hex.and_then(hex_to_hsv) {
                        let cf = func(&d, &["colour_data_v2", "colour_data"])?;
                        if cf.code == "colour_data" {
                            cmds.insert(
                                cf.code.clone(),
                                json!({"h": h, "s": (u32::from(s) * 255 / 1000), "v": (u32::from(v) * 255 / 1000)}),
                            );
                        } else {
                            cmds.insert(cf.code.clone(), json!({"h": h, "s": s, "v": v}));
                        }
                        if let Some(wm) = func(&d, &["work_mode"]) {
                            if enum_allows(wm, "colour") {
                                cmds.insert(wm.code.clone(), json!("colour"));
                            }
                        }
                    } else if let Some(k) = temp_k {
                        let tf = func(&d, &["temp_value_v2", "temp_value"])?;
                        let (min, max) = range_bounds(
                            tf,
                            0,
                            if tf.code == "temp_value_v2" { 1000 } else { 255 },
                        );
                        let frac = ((f64::from(k) - 2700.0) / 3800.0).clamp(0.0, 1.0);
                        let val = (min as f64 + (max - min) as f64 * frac).round() as i64;
                        cmds.insert(tf.code.clone(), json!(val.clamp(min, max)));
                        if let Some(wm) = func(&d, &["work_mode"]) {
                            if enum_allows(wm, "white") {
                                cmds.insert(wm.code.clone(), json!("white"));
                            }
                        }
                    }
                    if cmds.is_empty() {
                        return None;
                    }
                    if let Some(sw) = switches(&d).next() {
                        cmds.insert(sw.code.clone(), Value::Bool(true));
                    }
                    Some((d, cmds))
                })
                .collect()
        }
        HomeIntent::Cover { action, target, room, everywhere } => {
            let picked = select_devices(devices, &target, room.as_deref(), everywhere, speaker_room, is_cover);
            let op = match action {
                CoverAction::Open => "open",
                CoverAction::Close => "close",
                CoverAction::Stop => "stop",
            };
            picked
                .into_iter()
                .filter_map(|d| {
                    let cf = func(&d, &["control", "mach_operate"])?;
                    if !enum_allows(cf, op) {
                        return None;
                    }
                    let code = cf.code.clone();
                    Some((d, HashMap::from([(code, json!(op))])))
                })
                .collect()
        }
        HomeIntent::ClimateTemp { temp_c, target, room } => {
            let picked = select_devices(devices, &target, room.as_deref(), false, speaker_room, is_climate);
            picked
                .into_iter()
                .filter_map(|d| {
                    let tf = func(&d, &["temp_set"])?;
                    let (min, max) = range_bounds(tf, 16, 32);
                    let mut cmds = HashMap::new();
                    if let Some(sw) = func(&d, &["switch"]) {
                        cmds.insert(sw.code.clone(), Value::Bool(true));
                    }
                    cmds.insert(tf.code.clone(), json!(i64::from(temp_c).clamp(min, max)));
                    Some((d, cmds))
                })
                .collect()
        }
        _ => vec![],
    }
}

#[cfg(test)]
#[test]
fn fast_switches_brightness_color_covers_and_climate() {
    let device = |name: &str, room: &str, category: &str| Device {
        name: name.into(),
        room: room.into(),
        category: category.into(),
        funcs: vec![Function {
            kind: "Boolean".into(),
            code: "switch_1".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut smart_bulb = Device {
        name: "Лампа".into(),
        room: "Зал".into(),
        category: "dj".into(),
        funcs: vec![
            Function { kind: "Boolean".into(), code: "switch_led".into(), ..Default::default() },
            Function { kind: "Integer".into(), code: "bright_value_v2".into(), values: r#"{"min":10,"max":1000}"#.into(), ..Default::default() },
            Function { kind: "Json".into(), code: "colour_data_v2".into(), ..Default::default() },
            Function { kind: "Integer".into(), code: "temp_value_v2".into(), values: r#"{"min":0,"max":1000}"#.into(), ..Default::default() },
            Function { kind: "Enum".into(), code: "work_mode".into(), values: r#"{"range":["white","colour"]}"#.into(), ..Default::default() },
        ],
        ..Default::default()
    };
    let curtain = Device {
        name: "Шторы".into(),
        room: "Спальня".into(),
        category: "cl".into(),
        funcs: vec![Function { kind: "Enum".into(), code: "control".into(), values: r#"{"range":["open","stop","close"]}"#.into(), ..Default::default() }],
        ..Default::default()
    };
    let devices = vec![
        smart_bulb.clone(),
        device("Лампа", "Кухня", "dj"),
        device("Компьютер розетка ", "Зал", "cz"),
        device("Розетка", "Спальня", "cz"),
        curtain,
    ];
    let (on, here) = pick("Джарвис, включи свет", devices.clone(), "Зал").unwrap();
    assert!(on);
    assert_eq!(here.len(), 1);
    assert_eq!(here[0].room, "Зал");
    let (on, kitchen) = pick("выключи свет на кухне", devices.clone(), "Зал").unwrap();
    assert!(!on);
    assert_eq!(kitchen.len(), 1);
    assert_eq!(kitchen[0].room, "Кухня");
    assert_eq!(pick("выключи весь свет", devices.clone(), "Зал").unwrap().1.len(), 2);
    assert!(pick("включи музыку", devices.clone(), "Зал").is_none());

    // Многословная умная розетка «Компьютер розетка» не должна перехватывать «включи компьютер»
    assert!(pick("включи компьютер", devices.clone(), "Зал").is_none());
    assert!(pick("выключи компьютер", devices.clone(), "Зал").is_none());
    assert_eq!(
        pick("включи розетку компьютера", devices.clone(), "Зал").unwrap().1[0].name,
        "Компьютер розетка "
    );
    assert_eq!(
        pick("выключи розетку в спальне", devices.clone(), "Зал").unwrap().1[0].name,
        "Розетка"
    );

    let br = plan("поставь яркость лампы на 50%", devices.clone(), "Зал");
    assert_eq!(br.len(), 1);
    assert_eq!(br[0].1["bright_value_v2"], 505);

    let col = plan("сделай свет красным", devices.clone(), "Зал");
    assert_eq!(col.len(), 1);
    assert_eq!(col[0].1["work_mode"], "colour");
    assert_eq!(col[0].1["colour_data_v2"]["h"], 0);

    let cov = plan("закрой шторы в спальне", devices.clone(), "Зал");
    assert_eq!(cov.len(), 1);
    assert_eq!(cov[0].1["control"], "close");

    smart_bulb.funcs.clear();
    assert!(plan("включи свет в несуществующей", devices, "Зал").is_empty());
}
