//! Управление Bluetooth на колонке поверх BlueZ (D-Bus) и `bluealsa-aplay`.

use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::process::Command;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BtStatus {
    pub supported: bool,
    pub powered: bool,
    pub discoverable: bool,
    pub pairable: bool,
    pub alias: String,
    pub connected: Vec<String>,
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Быстрое распознавание голосовой команды для Bluetooth без LLM.
/// `Some(true)` -> включить видимость/сопряжение, `Some(false)` -> выключить Bluetooth/видимость.
pub fn parse_bt_command(text: &str) -> Option<bool> {
    let norm_s = norm(text);
    let mut words: Vec<&str> = norm_s.split_whitespace().collect();
    while words
        .first()
        .is_some_and(|w| matches!(*w, "эй" | "слушай" | "так" | "ну" | "джарвис" | "jarvis" | "пожалуйста"))
    {
        words.remove(0);
    }
    while words.last().is_some_and(|w| *w == "пожалуйста") {
        words.pop();
    }
    let clean = words.join(" ");
    if clean.is_empty()
        || clean.starts_with("как ")
        || clean.starts_with("почему ")
        || clean.starts_with("расскажи ")
    {
        return None;
    }
    let has_bt = clean.contains("блютуз") || clean.contains("блютус") || clean.contains("bluetooth");
    if has_bt {
        if ["выключи", "выруби", "отключи", "останови"]
            .iter()
            .any(|v| clean.starts_with(v))
        {
            return Some(false);
        }
        if ["включи", "запусти", "активируй", "подключи", "найди", "сопряг", "поиск"]
            .iter()
            .any(|v| clean.starts_with(v) || clean.contains("режим сопряж") || clean.contains("режим поиск"))
        {
            return Some(true);
        }
        return None;
    }
    if clean.contains("режим сопряжен") || clean.contains("стань видимой") {
        return Some(true);
    }
    None
}

#[cfg(unix)]
fn dbus_prop_set(prop: &str, typ: &str, val: &str) -> bool {
    let arg = format!("variant:{typ}:{val}");
    Command::new("dbus-send")
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez",
            "/org/bluez/hci0",
            "org.freedesktop.DBus.Properties.Set",
            "string:org.bluez.Adapter1",
            &format!("string:{prop}"),
            &arg,
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
fn dbus_prop_get_all() -> Option<String> {
    let out = Command::new("dbus-send")
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez",
            "/org/bluez/hci0",
            "org.freedesktop.DBus.Properties.GetAll",
            "string:org.bluez.Adapter1",
        ])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn parse_dbus_adapter_props(raw: &str) -> BtStatus {
    let mut st = BtStatus {
        supported: true,
        ..Default::default()
    };
    let bool_of = |key: &str| -> bool {
        if let Some(i) = raw.find(&format!("\"{key}\"")) {
            let slice = &raw[i..raw.len().min(i + 120)];
            if let Some(b) = slice.find("boolean ") {
                return slice[b + 8..].trim_start().starts_with("true");
            }
        }
        false
    };
    st.powered = bool_of("Powered");
    st.discoverable = bool_of("Discoverable");
    st.pairable = bool_of("Pairable");
    if let Some(i) = raw.find("\"Alias\"").or_else(|| raw.find("\"Name\"")) {
        let slice = &raw[i..raw.len().min(i + 160)];
        if let Some(q1) = slice.find("string \"") {
            let rest = &slice[q1 + 8..];
            if let Some(q2) = rest.find('"') {
                st.alias = rest[..q2].to_string();
            }
        }
    }
    st
}

pub fn status() -> BtStatus {
    #[cfg(unix)]
    {
        if let Some(raw) = dbus_prop_get_all() {
            let mut st = parse_dbus_adapter_props(&raw);
            if let Ok(out) = Command::new("bluetoothctl").args(["devices", "Connected"]).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    for line in s.lines() {
                        if let Some(rest) = line.strip_prefix("Device ") {
                            let name = rest.splitn(2, ' ').nth(1).unwrap_or("").trim();
                            if !name.is_empty() {
                                st.connected.push(name.to_string());
                            }
                        }
                    }
                }
            }
            return st;
        }
    }
    BtStatus::default()
}

pub fn enable_pairing(alias: Option<&str>) -> Result<String, String> {
    #[cfg(unix)]
    {
        let p_ok = dbus_prop_set("Powered", "boolean", "true");
        let _ = dbus_prop_set("PairableTimeout", "uint32", "120");
        let _ = dbus_prop_set("DiscoverableTimeout", "uint32", "120");
        let pr_ok = dbus_prop_set("Pairable", "boolean", "true");
        let d_ok = dbus_prop_set("Discoverable", "boolean", "true");
        if let Some(name) = alias.map(str::trim).filter(|s| !s.is_empty() && !s.chars().any(char::is_control)) {
            let _ = dbus_prop_set("Alias", "string", name);
        }
        if p_ok && (pr_ok || d_ok) {
            return Ok("Bluetooth включён и открыт для подключения на 2 минуты.".into());
        }
        let bt = Command::new("bluetoothctl")
            .args(["--timeout", "3", "discoverable", "on"])
            .output();
        if bt.is_ok_and(|o| o.status.success()) {
            let _ = Command::new("bluetoothctl").args(["--timeout", "3", "pairable", "on"]).output();
            return Ok("Bluetooth включён для сопряжения.".into());
        }
        Err("Не удалось включить Bluetooth на этой колонке.".into())
    }
    #[cfg(not(unix))]
    {
        let _ = alias;
        Err("Bluetooth управляется только на колонке.".into())
    }
}

pub fn disable() -> Result<String, String> {
    #[cfg(unix)]
    {
        let d_ok = dbus_prop_set("Discoverable", "boolean", "false");
        let _ = dbus_prop_set("Pairable", "boolean", "false");
        let p_ok = dbus_prop_set("Powered", "boolean", "false");
        if d_ok || p_ok {
            return Ok("Bluetooth выключен.".into());
        }
        let bt = Command::new("bluetoothctl").args(["--timeout", "3", "power", "off"]).output();
        if bt.is_ok_and(|o| o.status.success()) {
            return Ok("Bluetooth выключен.".into());
        }
        Err("Не удалось выключить Bluetooth.".into())
    }
    #[cfg(not(unix))]
    {
        Err("Bluetooth управляется только на колонке.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bt_voice_commands() {
        assert_eq!(parse_bt_command("Джарвис, включи блютуз"), Some(true));
        assert_eq!(parse_bt_command("подключи bluetooth пожалуйста"), Some(true));
        assert_eq!(parse_bt_command("выключи блютуз"), Some(false));
        assert_eq!(parse_bt_command("отключи bluetooth"), Some(false));
        assert_eq!(parse_bt_command("как подключить блютуз к телефону"), None);
        assert_eq!(parse_bt_command("включи свет"), None);
    }

    #[test]
    fn parses_dbus_adapter_properties() {
        let sample = r#"
   array [
      dict entry(
         string "Alias"
         variant             string "Jarvis Speaker"
      )
      dict entry(
         string "Powered"
         variant             boolean true
      )
      dict entry(
         string "Discoverable"
         variant             boolean true
      )
      dict entry(
         string "Pairable"
         variant             boolean false
      )
   ]
"#;
        let st = parse_dbus_adapter_props(sample);
        assert!(st.supported);
        assert!(st.powered);
        assert!(st.discoverable);
        assert!(!st.pairable);
        assert_eq!(st.alias, "Jarvis Speaker");
    }
}
