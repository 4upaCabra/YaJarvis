//! Локальное управление Wi-Fi через `wpa_cli -i wlan0` для автономной работы без maind/wifid.
//! Никогда не логирует пароли Wi-Fi (PSK) и отклоняет управляющие символы.

use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WifiStatus {
    pub supported: bool,
    pub connected: bool,
    pub ssid: String,
    pub ip: String,
    pub state: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScanEntry {
    pub ssid: String,
    pub signal: i32,
    pub secured: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SavedNetwork {
    pub id: u32,
    pub ssid: String,
    pub current: bool,
    pub disabled: bool,
}

pub fn decode_wpa_ssid(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1] == b'x' {
            if let Ok(hex) = std::str::from_utf8(&b[i + 2..i + 4])
                && let Ok(val) = u8::from_str_radix(hex, 16)
            {
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_status(raw: &str) -> WifiStatus {
    let mut st = WifiStatus {
        supported: true,
        ..Default::default()
    };
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "ssid" => st.ssid = decode_wpa_ssid(v.trim()),
                "ip_address" => st.ip = v.trim().to_string(),
                "wpa_state" => {
                    st.state = v.trim().to_string();
                    st.connected = st.state == "COMPLETED";
                }
                _ => {}
            }
        }
    }
    st
}

pub fn parse_scan_results(raw: &str) -> Vec<ScanEntry> {
    let mut by_ssid: std::collections::BTreeMap<String, ScanEntry> = std::collections::BTreeMap::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let ssid = decode_wpa_ssid(cols[4].trim());
        if ssid.is_empty() {
            continue;
        }
        let signal = cols[2].trim().parse::<i32>().unwrap_or(-100);
        let flags = cols[3];
        let secured = flags.contains("WPA") || flags.contains("WEP") || flags.contains("RSN");
        by_ssid
            .entry(ssid.clone())
            .and_modify(|e| {
                if signal > e.signal {
                    e.signal = signal;
                    e.secured = secured;
                }
            })
            .or_insert(ScanEntry { ssid, signal, secured });
    }
    let mut out: Vec<ScanEntry> = by_ssid.into_values().collect();
    out.sort_by(|a, b| b.signal.cmp(&a.signal));
    out
}

pub fn parse_list_networks(raw: &str) -> Vec<SavedNetwork> {
    let mut out = vec![];
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 {
            continue;
        }
        let Ok(id) = cols[0].trim().parse::<u32>() else {
            continue;
        };
        let flags = cols.get(3).copied().unwrap_or("");
        out.push(SavedNetwork {
            id,
            ssid: decode_wpa_ssid(cols[1].trim()),
            current: flags.contains("[CURRENT]"),
            disabled: flags.contains("[DISABLED]"),
        });
    }
    out
}

fn validate_ssid(ssid: &str) -> Result<String, String> {
    let s = ssid.trim();
    if s.is_empty() || s.len() > 32 || s.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err("Некорректное имя сети (SSID)".into());
    }
    Ok(s.to_string())
}

fn validate_psk(psk: &str) -> Result<(), String> {
    if psk.is_empty() {
        return Ok(());
    }
    if !(8..=63).contains(&psk.len()) || psk.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err("Пароль Wi-Fi должен быть от 8 до 63 символов без спецсимволов кавычек".into());
    }
    Ok(())
}

fn run_wpa(args: &[&str]) -> Result<String, String> {
    if !cfg!(unix) {
        return Err("Wi-Fi настраивается только на колонке".into());
    }
    let out = Command::new("wpa_cli")
        .args(["-i", "wlan0"])
        .args(args)
        .output()
        .map_err(|e| format!("wpa_cli: {e}"))?;
    if !out.status.success() {
        return Err("wpa_cli завершился с ошибкой".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn status() -> WifiStatus {
    run_wpa(&["status"]).map(|s| parse_status(&s)).unwrap_or_default()
}

pub fn list_networks() -> Result<Vec<SavedNetwork>, String> {
    Ok(parse_list_networks(&run_wpa(&["list_networks"])?))
}

pub fn scan() -> Result<Vec<ScanEntry>, String> {
    let _ = run_wpa(&["scan"]);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    Ok(parse_scan_results(&run_wpa(&["scan_results"])?))
}

pub fn connect(ssid: &str, psk: &str) -> Result<String, String> {
    let ssid = validate_ssid(ssid)?;
    validate_psk(psk)?;
    let net_id_str = run_wpa(&["add_network"])?;
    let net_id = net_id_str
        .lines()
        .last()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .ok_or_else(|| "Не удалось создать профиль сети".to_string())?;
    let id_arg = net_id.to_string();
    let ssid_arg = format!("\"{ssid}\"");
    let res = (|| -> Result<(), String> {
        let r1 = run_wpa(&["set_network", &id_arg, "ssid", &ssid_arg])?;
        if !r1.contains("OK") {
            return Err("Сеть не принята".into());
        }
        if psk.is_empty() {
            let _ = run_wpa(&["set_network", &id_arg, "key_mgmt", "NONE"])?;
        } else {
            let psk_arg = format!("\"{psk}\"");
            let r2 = run_wpa(&["set_network", &id_arg, "psk", &psk_arg])?;
            if !r2.contains("OK") {
                return Err("Некорректный пароль сети".into());
            }
        }
        let _ = run_wpa(&["enable_network", &id_arg])?;
        let _ = run_wpa(&["select_network", &id_arg])?;
        let _ = run_wpa(&["save_config"])?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = run_wpa(&["remove_network", &id_arg]);
        return Err(e);
    }
    Ok(format!("Сеть «{ssid}» добавлена и выбрана."))
}

pub fn remove(id: u32) -> Result<(), String> {
    let s = run_wpa(&["remove_network", &id.to_string()])?;
    if !s.contains("OK") {
        return Err("Не удалось удалить сеть".into());
    }
    let _ = run_wpa(&["save_config"]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpa_outputs_and_utf8_ssids() {
        let st = parse_status("bssid=00:11:22:33:44:55\nssid=Dom_\\xd0\\x94\\xd0\\xbe\\xd0\\xbc\nip_address=192.168.2.72\nwpa_state=COMPLETED\n");
        assert!(st.connected);
        assert_eq!(st.ssid, "Dom_Дом");
        assert_eq!(st.ip, "192.168.2.72");

        let scan = parse_scan_results(
            "bssid / frequency / signal level / flags / ssid\n00:11:22:33:44:55\t5180\t-45\t[WPA2-PSK-CCMP][ESS]\tHomeNet\n00:11:22:33:44:66\t2412\t-70\t[WPA2-PSK-CCMP][ESS]\tHomeNet\n00:11:22:33:44:77\t2437\t-60\t[ESS]\tGuest\n",
        );
        assert_eq!(scan.len(), 2);
        assert_eq!(scan[0], ScanEntry { ssid: "HomeNet".into(), signal: -45, secured: true });
        assert_eq!(scan[1], ScanEntry { ssid: "Guest".into(), signal: -60, secured: false });

        let nets = parse_list_networks("network id / ssid / bssid / flags\n0\tHomeNet\tany\t[CURRENT]\n");
        assert_eq!(nets, vec![SavedNetwork { id: 0, ssid: "HomeNet".into(), current: true, disabled: false }]);
    }

    #[test]
    fn validates_ssid_and_psk_against_injection() {
        assert!(validate_ssid("Home\"Net").is_err());
        assert!(validate_ssid("").is_err());
        assert!(validate_ssid("HomeNet").is_ok());
        assert!(validate_psk("short").is_err());
        assert!(validate_psk("bad\"pass123").is_err());
        assert!(validate_psk("validpass123").is_ok());
        assert!(validate_psk("").is_ok());
    }
}
