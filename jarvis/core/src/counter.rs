//! Анонимный счётчик установок без своего сервера (служебный релиз «stats» на GitHub).
//! Колонка скачивает:
//!   - `new-<модель>`       один раз за всю жизнь (сколько колонок поставили Джарвиса);
//!   - `v<версия>-<модель>` один раз на версию (сколько колонок дошло до этой версии).
//! С 0.11.0 дополнительно один файл общей группы на устройство (оценка, без передачи HWID).
//! Файл отметки `/data/.yajavis-counter` общий с Go-версией, чтобы уже учтённые колонки не дублировались.

use crate::settings::Store;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const MODELS: &[&str] = &[
    "lite",
    "lite2",
    "mini1",
    "mini2",
    "mini3",
    "mini3pro",
    "midi",
    "station2",
    "station3",
    "street",
    "fiero",
];

#[derive(Default, Deserialize, Serialize, PartialEq, Eq, Debug)]
struct State {
    #[serde(default, rename = "new")]
    new_sent: bool,
    #[serde(default)]
    ver: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    hwid: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bucket: Option<u16>,
}

fn clean_hw_seed(raw: &str) -> Option<String> {
    let trimmed = raw.replace('\0', "").trim().to_owned();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "0" | "unknown" | "none" | "null" | "00:00:00:00:00:00" | "0123456789abcdef" | "123456789abcdef"
    ) || lower.bytes().all(|b| b == b'0')
    {
        return None;
    }
    Some(trimmed)
}

fn serial_from_cmdline(cmdline: &str) -> Option<String> {
    for prefix in ["androidboot.serialno=", "androidboot.deviceid="] {
        if let Some(val) = cmdline
            .split_whitespace()
            .find_map(|tok| tok.strip_prefix(prefix))
            .and_then(clean_hw_seed)
        {
            return Some(val);
        }
    }
    None
}

fn hash_hwid_seed(seed: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"yajarvis-install-hwid-v1:");
    h.update(seed.as_bytes());
    hex::encode(&h.finalize()[..16])
}

/// Стабильный анонимный SHA-256 идентификатор колонки для защиты счётчика установок от дублей/сбросов.
pub fn device_hwid() -> Option<String> {
    board_hwid().or_else(|| {
        ["/etc/machine-id", "/var/lib/dbus/machine-id", "/sys/class/net/wlan0/address", "/sys/class/net/eth0/address"]
            .iter().find_map(|path| clean_hw_seed(&std::fs::read_to_string(path).ok()?).map(|s| hash_hwid_seed(&s)))
    })
}

// Exclude software IDs and randomized MACs from the reset-resistant estimate.
// Do NOT read /sys/class/efuse/usid: on Amlogic Linux 4.9.68 (Lite / Mini 1) it can hang the SoC.
fn board_hwid() -> Option<String> {
    if let Ok(cmdline) = std::fs::read_to_string("/proc/cmdline")
        && let Some(seed) = serial_from_cmdline(&cmdline)
    {
        return Some(hash_hwid_seed(&seed));
    }
    clean_hw_seed(&std::fs::read_to_string("/proc/device-tree/serial-number").ok()?)
        .map(|s| hash_hwid_seed(&s))
}

fn hardware_sample_id() -> Option<String> {
    board_hwid().or_else(|| {
        ["/sys/class/net/wlan0/address", "/sys/class/net/eth0/address"].iter().find_map(|p| {
            let addr = clean_hw_seed(&std::fs::read_to_string(p).ok()?)?.to_ascii_lowercase();
            let first = u8::from_str_radix(addr.split(':').next()?, 16).ok()?;
            (first & 3 == 0 && addr.len() == 17).then(|| hash_hwid_seed(&addr))
        })
    })
}

pub fn counter_model(id: &str) -> &'static str {
    MODELS.iter().copied().find(|&m| m == id).unwrap_or("other")
}

pub fn counter_path(data_dir: &Path) -> PathBuf {
    if data_dir == Path::new("/data/opt/jarvisd") {
        // Лежит вне /data/opt/jarvisd и совпадает с путём Go-версии:
        // переустановка и переход 0.9.x -> 0.10.x не считают одну колонку дважды.
        PathBuf::from("/data/.yajavis-counter")
    } else {
        data_dir.join("counter.json")
    }
}

fn should_count_version(ver: &str) -> bool {
    !ver.is_empty() && ver != "dev" && !ver.contains('-')
}

fn load_state(primary: &Path, fallback: Option<&Path>) -> State {
    for path in std::iter::once(primary).chain(fallback) {
        if let Ok(raw) = std::fs::read_to_string(path)
            && let Ok(st) = serde_json::from_str::<State>(&raw)
        {
            return st;
        }
    }
    State::default()
}

fn save_state(primary: &Path, fallback: Option<&Path>, st: &State) {
    let Ok(bytes) = serde_json::to_vec(st) else {
        return;
    };
    let primary_err = jarvis_station::atomic(primary, &bytes).err();
    if let Some(err) = &primary_err {
        log::warn!("счётчик установок: не удалось записать {}: {err}", primary.display());
    }
    if let Some(alt) = fallback
        && alt != primary
        && let Err(alt_err) = jarvis_station::atomic(alt, &bytes)
        && primary_err.is_some()
    {
        log::warn!("счётчик установок: не удалось записать {}: {alt_err}", alt.display());
    }
}

async fn ping_url(url: &str) -> Result<bool, String> {
    // The GitHub asset counter has no per-device API. Never attach a
    // persistent identifier to GitHub or to a user-selected update repo.
    let req = crate::net::direct()
        .get(url)
        .timeout(Duration::from_secs(30));
    let mut resp = req.send().await.map_err(|e| crate::net::short(&e))?;
    let code = resp.status().as_u16();
    let mut drained = 0usize;
    while drained < 4096 {
        match resp.chunk().await {
            Ok(Some(chunk)) => drained += chunk.len(),
            Ok(None) | Err(_) => break,
        }
    }
    match code {
        200 => Ok(true),
        404 => Ok(false),
        _ => Err(format!("GitHub ответил {code}")),
    }
}

async fn tick(
    base_url: &str,
    path: &Path,
    fallback: Option<&Path>,
    model: &str,
    version: &str,
) -> bool {
    let hwid = device_hwid();
    tick_with_hwid(base_url, path, fallback, model, version, hwid.as_deref()).await
}

async fn tick_with_hwid(
    base_url: &str,
    path: &Path,
    fallback: Option<&Path>,
    model: &str,
    version: &str,
    hwid: Option<&str>,
) -> bool {
    let mut st = load_state(path, fallback);
    let mut changed = false;
    let mut failed = false;

    if let Some(cur) = hwid.filter(|s| !s.is_empty()) {
        if st.hwid.is_empty() {
            st.hwid = cur.to_owned();
            changed = true;
        } else if st.hwid != cur {
            // Перенесённый бэкап /data на другой физической колонке: учитываем новую колонку заново.
            st.new_sent = false;
            st.ver.clear();
            st.versions.clear();
            st.bucket = None;
            st.hwid = cur.to_owned();
            changed = true;
        }
    }

    if !st.ver.is_empty() && !st.versions.contains(&st.ver) {
        st.versions.push(st.ver.clone());
        changed = true;
    }
    if !st.new_sent {
        match ping_url(&format!("{base_url}/new-{model}")).await {
            Ok(true) => {
                st.new_sent = true;
                changed = true;
            }
            Ok(false) => {}
            Err(e) => {
                log::info!("счётчик установок: {e}");
                failed = true;
            }
        }
    }

    if st.ver != version && st.versions.iter().any(|v| v == version) {
        st.ver = version.to_owned();
        changed = true;
    }
    if st.ver != version && !failed {
        match ping_url(&format!("{base_url}/v{version}-{model}")).await {
            Ok(true) => {
                st.versions.push(version.to_owned());
                st.ver = version.to_owned();
                changed = true;
            }
            Ok(false) => {}
            Err(e) => {
                log::info!("счётчик установок: {e}");
                failed = true;
            }
        }
    }

    if changed {
        save_state(path, fallback, &st);
    }

    !failed && st.new_sent && st.ver == version
}

// Shared with scripts/hardware-stats.mjs. A device contributes ONE bit
// of occupancy irrespective of resets or version, not its download total.
// The rarer group extends the useful range after most common files are hit.
fn hardware_bucket(id: &str) -> u16 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("yajarvis-bucket-v1:{id}").as_bytes());
    let slot = (u64::from_be_bytes(digest[..8].try_into().unwrap()) % 3200) as u16;
    if slot < 3072 { slot / 4 } else { 768 + (slot - 3072) }
}

async fn count_hardware(base: &str, path: &Path, fallback: Option<&Path>, id: Option<&str>) -> bool {
    let Some(id) = id.filter(|s| !s.is_empty()) else { return true };
    let bucket = hardware_bucket(id);
    let mut st = load_state(path, fallback);
    if st.bucket == Some(bucket) { return true; }
    if !matches!(ping_url(&format!("{base}/b{bucket:03}")).await, Ok(true)) {
        return false;
    }
    st.bucket = Some(bucket);
    save_state(path, fallback, &st);
    true
}

pub async fn run(store: Store, data_dir: PathBuf) {
    let ver = crate::version();
    if !should_count_version(ver) || std::env::var_os("JARVIS_NO_COUNTER").is_some() {
        return;
    }
    tokio::time::sleep(Duration::from_secs(180)).await;
    let primary = counter_path(&data_dir);
    let fallback_path = data_dir.join("counter.json");
    let fallback = (fallback_path != primary).then_some(fallback_path.as_path());
    loop {
        if store.with(|s| s.no_stats) {
            return;
        }
        let repo = store.with(|s| {
            if !s.update_repo.is_empty() && crate::plugins::catalog::valid_repo(&s.update_repo) {
                s.update_repo.clone()
            } else {
                crate::DEFAULT_REPO.to_owned()
            }
        });
        let base_url = format!("https://github.com/{repo}/releases/download/stats");
        let model = counter_model(crate::hardware::station_model().id);
        let legacy = tick(&base_url, &primary, fallback, model, ver).await;
        if store.with(|s| s.no_stats) { return; }
        let hardware = count_hardware(
            &format!("{base_url}-hardware"), &primary, fallback, hardware_sample_id().as_deref(),
        ).await;
        if legacy && hardware { return; }
        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::Mutex,
    };

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let p = std::env::temp_dir()
                .join(format!("jarvis-counter-{}", crate::settings::rand_hex(6)));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn mock_server(status: u16) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let hits_clone = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let hits = hits_clone.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if let Some(path) = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                    {
                        hits.lock().await.push(path.to_owned());
                    }
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        _ => "Internal Server Error",
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Length: 3\r\nConnection: close\r\n\r\nok\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), hits)
    }

    #[test]
    fn maps_known_models_and_unknown_to_other() {
        assert_eq!(counter_model("lite"), "lite");
        assert_eq!(counter_model("mini3pro"), "mini3pro");
        assert_eq!(counter_model("fiero"), "fiero");
        assert_eq!(counter_model("unknown"), "other");
        assert_eq!(counter_model("station1"), "other");
    }

    #[test]
    fn uses_persistent_station_path_and_dev_local_path() {
        assert_eq!(
            counter_path(Path::new("/data/opt/jarvisd")),
            PathBuf::from("/data/.yajavis-counter")
        );
        assert_eq!(
            counter_path(Path::new("/tmp/dev-data")),
            PathBuf::from("/tmp/dev-data/counter.json")
        );
    }

    #[tokio::test]
    async fn preserves_go_state_and_pings_only_new_version_once() {
        let dir = TempDir::new();
        let state_file = dir.0.join("counter.json");
        std::fs::write(&state_file, r#"{"new":true,"ver":"0.9.70"}"#).unwrap();

        let (base, hits) = mock_server(200).await;
        assert!(tick_with_hwid(&base, &state_file, None, "lite", "0.10.12", None).await);
        assert_eq!(*hits.lock().await, vec!["/v0.10.12-lite"]);

        let saved: State = serde_json::from_str(&std::fs::read_to_string(&state_file).unwrap()).unwrap();
        assert_eq!(
            saved,
            State {
                new_sent: true,
                ver: "0.10.12".into(),
                hwid: String::new(),
                versions: vec!["0.9.70".into(), "0.10.12".into()],
                bucket: None,
            }
        );

        assert!(tick_with_hwid(&base, &state_file, None, "lite", "0.10.12", None).await);
        assert_eq!(hits.lock().await.len(), 1);
    }

    #[tokio::test]
    async fn reset_uses_the_same_public_bucket_and_no_hardware_id() {
        let dir = TempDir::new();
        let path = dir.0.join("state");
        let (base, hits) = mock_server(200).await;
        let id = hash_hwid_seed("fake-test-device");
        let bucket = hardware_bucket(&id);
        assert!(bucket < 896);
        assert!(count_hardware(&base, &path, None, None).await);
        assert!(count_hardware(&base, &path, None, Some(&id)).await);
        assert!(count_hardware(&base, &path, None, Some(&id)).await);
        std::fs::remove_file(&path).unwrap();
        assert!(count_hardware(&base, &path, None, Some(&id)).await);
        assert_eq!(*hits.lock().await, vec![format!("/b{bucket:03}"); 2]);
        let (fail, _) = mock_server(404).await;
        assert!(!count_hardware(&fail, &dir.0.join("missing"), None, Some(&id)).await);
        assert!(!dir.0.join("missing").exists());
    }

    #[tokio::test]
    async fn hardware_counter_survives_rollback_reinstall_and_damaged_primary() {
        let dir = TempDir::new();
        let primary = dir.0.join("primary");
        let fallback = dir.0.join("fallback");
        let (base, hits) = mock_server(200).await;
        for version in ["0.10.39", "0.11.0", "0.10.39", "0.11.0"] {
            assert!(tick_with_hwid(&base, &primary, Some(&fallback), "midi", version, Some("A")).await);
        }
        std::fs::write(&primary, b"{").unwrap();
        assert!(tick_with_hwid(&base, &primary, Some(&fallback), "midi", "0.11.0", Some("A")).await);
        assert_eq!(*hits.lock().await, vec!["/new-midi", "/v0.10.39-midi", "/v0.11.0-midi"]);
    }

    #[tokio::test]
    async fn retries_on_server_error_without_marking_sent() {
        let dir = TempDir::new();
        let state_file = dir.0.join("counter.json");

        let (base, hits) = mock_server(500).await;
        assert!(!tick_with_hwid(&base, &state_file, None, "mini2", "0.10.12", None).await);
        assert_eq!(*hits.lock().await, vec!["/new-mini2"]);
        assert!(!state_file.exists());
    }

    #[tokio::test]
    async fn handles_404_without_error_or_marking_sent() {
        let dir = TempDir::new();
        let state_file = dir.0.join("counter.json");

        let (base, hits) = mock_server(404).await;
        assert!(!tick_with_hwid(&base, &state_file, None, "midi", "0.10.12", None).await);
        assert_eq!(*hits.lock().await, vec!["/new-midi", "/v0.10.12-midi"]);
        assert!(!state_file.exists());
    }

    #[test]
    fn filters_dev_and_custom_versions_and_falls_back_on_unwritable_primary() {
        assert!(should_count_version("0.10.27"));
        assert!(!should_count_version("dev"));
        assert!(!should_count_version("0.10.27-test"));
        assert!(!should_count_version(""));

        let dir = TempDir::new();
        let missing_primary = dir.0.join("no-such-dir/counter.json");
        let fallback = dir.0.join("counter.json");
        let st = State {
            new_sent: true,
            ver: "0.10.27".into(),
            hwid: "abc123".into(),
            versions: vec![],
            bucket: None,
        };
        save_state(&missing_primary, Some(&fallback), &st);
        assert_eq!(load_state(&missing_primary, Some(&fallback)), st);
    }

    #[test]
    fn never_reads_amlogic_efuse_sysfs() {
        let src = include_str!("counter.rs");
        let code_lines: Vec<&str> = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//") && !l.contains("efuse_sysfs"))
            .collect();
        let needle = concat!("/sys/class/", "efuse");
        assert!(
            code_lines.iter().all(|l| !l.contains(needle)),
            "counter.rs must not access Amlogic efuse sysfs"
        );
    }

    #[tokio::test]
    async fn hwid_hash_is_deterministic_and_cloned_state_recounts_on_mismatch() {
        assert_eq!(hash_hwid_seed("SER123456"), hash_hwid_seed("SER123456"));
        assert_ne!(hash_hwid_seed("SER123456"), hash_hwid_seed("SER123457"));
        assert_eq!(hash_hwid_seed("SER123456").len(), 32);
        assert_eq!(
            serial_from_cmdline("root=/dev/mmc androidboot.serialno=YNDX999123 androidboot.mode=normal"),
            Some("YNDX999123".into())
        );
        assert_eq!(clean_hw_seed("00:00:00:00:00:00\n"), None);

        let dir = TempDir::new();
        let primary = dir.0.join("primary.json");
        let fallback = dir.0.join("fallback.json");
        let (base, hits) = mock_server(200).await;

        // Legacy upgrade (empty hwid -> hwid_a) must NOT re-send /new-midi.
        let hwid_a = hash_hwid_seed("BOARD-A");
        std::fs::write(&primary, r#"{"new":true,"ver":"0.10.38"}"#).unwrap();
        assert!(tick_with_hwid(&base, &primary, Some(&fallback), "midi", "0.10.39", Some(&hwid_a)).await);
        assert_eq!(*hits.lock().await, vec!["/v0.10.39-midi"]);
        assert!(fallback.exists());

        // Same HWID on same version does not ping again.
        assert!(tick_with_hwid(&base, &primary, Some(&fallback), "midi", "0.10.39", Some(&hwid_a)).await);
        assert_eq!(hits.lock().await.len(), 1);

        // Cloned /data onto another speaker (hwid_b != hwid_a) recounts both new and ver.
        let hwid_b = hash_hwid_seed("BOARD-B");
        assert!(tick_with_hwid(&base, &primary, Some(&fallback), "midi", "0.10.39", Some(&hwid_b)).await);
        assert_eq!(*hits.lock().await, vec!["/v0.10.39-midi", "/new-midi", "/v0.10.39-midi"]);
    }
}
