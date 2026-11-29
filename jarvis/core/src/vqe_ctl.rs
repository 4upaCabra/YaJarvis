//! Управление автономным аудиодемоном `jarvis-vqe` по Unix DGRAM сокету `/tmp/jarvisd/vqe.ctl`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(unix)]
use std::path::Path;

pub const DEFAULT_CTL_SOCKET: &str = "/tmp/jarvisd/vqe.ctl";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct VqeStatus {
    pub available: bool,
    pub preset: String,
    pub doa_deg: Option<f64>,
    pub active_zone: Option<i64>,
    pub omni_mic: Option<i64>,
    pub degraded: bool,
    pub mic_health: Vec<f64>,
    pub speak_shift_ms: Option<f64>,
    pub frames: u64,
    pub xruns: u64,
    pub muted: bool,
}

pub fn ctl_path() -> std::path::PathBuf {
    std::env::var_os("JARVIS_VQE_CTL")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(DEFAULT_CTL_SOCKET))
}

pub fn is_standalone_vqe() -> bool {
    cfg!(unix) && ctl_path().exists()
}

pub fn parse_status(raw: &str) -> Option<VqeStatus> {
    let mut s: VqeStatus = serde_json::from_str(raw).ok()?;
    s.available = true;
    Some(s)
}

#[cfg(unix)]
fn send_only(payload: &Value) -> bool {
    use std::os::unix::net::UnixDatagram;
    let p = ctl_path();
    if !p.exists() {
        return false;
    }
    let Ok(sock) = UnixDatagram::unbound() else {
        return false;
    };
    let _ = sock.set_nonblocking(true);
    sock.send_to(payload.to_string().as_bytes(), &p).is_ok()
}

#[cfg(not(unix))]
fn send_only(_payload: &Value) -> bool {
    false
}

#[cfg(unix)]
fn request(payload: &Value, timeout_ms: u64) -> Result<String, String> {
    use std::os::unix::net::UnixDatagram;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let dst = ctl_path();
    if !Path::new(&dst).exists() {
        return Err("автономный VQE не запущен".into());
    }
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let reply_path = format!("/tmp/jarvisd/.ctl-reply-{}-{ns}.sock", std::process::id());
    struct Guard(String);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _guard = Guard(reply_path.clone());
    let sock = UnixDatagram::bind(&reply_path).map_err(|e| format!("vqe ctl bind: {e}"))?;
    let _ = sock.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    sock.send_to(payload.to_string().as_bytes(), &dst)
        .map_err(|e| format!("vqe ctl send: {e}"))?;
    let mut buf = [0u8; 4096];
    let n = sock.recv(&mut buf).map_err(|e| format!("vqe ctl recv: {e}"))?;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
}

#[cfg(not(unix))]
fn request(_payload: &Value, _timeout_ms: u64) -> Result<String, String> {
    Err("vqe.ctl доступен только на колонке".into())
}

pub fn set_volume(level_0_10: i64) -> bool {
    send_only(&json!({"op": "volume", "level": level_0_10.clamp(0, 10)}))
}

pub fn set_asr_mode(active: bool) -> bool {
    send_only(&json!({"op": "asr", "active": active}))
}

pub fn set_mute(muted: bool) -> bool {
    send_only(&json!({"op": "mute", "muted": muted}))
}

pub fn status() -> Option<VqeStatus> {
    let raw = request(&json!({"op": "status"}), 400).ok()?;
    parse_status(&raw)
}

pub fn loopback_test() -> Result<Value, String> {
    let raw = request(&json!({"op": "loopback_test"}), 6000)?;
    serde_json::from_str(&raw).map_err(|_| "неверный ответ loopback_test".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vqe_status_json() {
        let raw = r#"{"preset":"yandexmicro","doa_deg":127.5,"active_zone":2,"omni_mic":0,"degraded":false,"mic_health":[0.98,0.97,0.96,0.99],"speak_shift_ms":14.2,"frames":4200,"xruns":0,"muted":false}"#;
        let st = parse_status(raw).unwrap();
        assert!(st.available);
        assert_eq!(st.preset, "yandexmicro");
        assert_eq!(st.doa_deg, Some(127.5));
        assert_eq!(st.active_zone, Some(2));
        assert_eq!(st.mic_health.len(), 4);
        assert!(!st.degraded);
    }
}
