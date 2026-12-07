//! VPN-подписки по URL: загрузка, декодирование Base64/plaintext и разбор списка узлов VLESS.
//! Секреты (полный URL подписки с токеном и ссылки `vless://`) никогда не отдаются на UI и не пишутся в логи.

use crate::settings::{VpnSubNode, rand_hex};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::time::Duration;

pub const MAX_SUBSCRIPTIONS: usize = 10;
pub const MAX_NODES_PER_SUB: usize = 200;
pub const MAX_SUB_BODY: usize = 512 * 1024;
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSubscription {
    pub links: Vec<String>,
    pub skipped_other: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubHeaders {
    pub hwid: String,
    pub device_os: String,
    pub ver_os: String,
    pub device_model: String,
    pub app_version: String,
}

/// Детерминированный хеш идентификатора колонки, чтобы не отдавать наружу сырой serial/MAC.
pub fn compute_hwid(seed: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"yajarvis-vpn-hwid-v1:");
    h.update(seed.trim().as_bytes());
    hex::encode(h.finalize())[..32].to_string()
}

pub fn ascii_device_model(model_id: &str) -> &'static str {
    match model_id {
        "mini3pro" => "Yandex Station Mini 3 Pro",
        "mini3" => "Yandex Station Mini 3",
        "midi" => "Yandex Station Midi",
        "station3" => "Yandex Station 3",
        "lite2" => "Yandex Station Lite 2",
        "street" => "Yandex Station Street",
        "fiero" => "Fiero Hi",
        "mini2" => "Yandex Station Mini 2",
        "station2" => "Yandex Station 2",
        "max" => "Yandex Station Max",
        "station1" => "Yandex Station",
        "hub" => "Yandex Smart Hub",
        "lite" => "Yandex Station Lite",
        "mini1" => "Yandex Station Mini",
        "jbl" => "JBL Link",
        _ => "Yandex Station",
    }
}

fn read_device_seed() -> Option<String> {
    for path in [
        "/etc/machine-id",
        "/var/lib/dbus/machine-id",
        "/proc/device-tree/serial-number",
        "/sys/class/net/wlan0/address",
        "/sys/class/net/eth0/address",
    ] {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let cleaned = raw.replace('\0', "").trim().to_string();
        if !cleaned.is_empty() && cleaned != "00:00:00:00:00:00" {
            return Some(cleaned);
        }
    }
    None
}

fn read_os_version() -> String {
    if let Ok(raw) = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        && let Some(tok) = raw.split_whitespace().next()
    {
        let clean: String = tok.chars().filter(|c| c.is_ascii_graphic()).take(64).collect();
        if !clean.is_empty() {
            return clean;
        }
    }
    std::env::consts::ARCH.to_string()
}

pub fn device_headers(session_key: &str) -> SubHeaders {
    let seed = read_device_seed().unwrap_or_else(|| session_key.to_string());
    SubHeaders {
        hwid: compute_hwid(&seed),
        device_os: "Linux".into(),
        ver_os: read_os_version(),
        device_model: ascii_device_model(crate::hardware::station_model().id).into(),
        app_version: crate::version().into(),
    }
}

pub fn validate_sub_url(raw: &str) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return Err("Укажите корректную ссылку подписки (http:// или https://)".into());
    }
    let url = reqwest::Url::parse(trimmed)
        .map_err(|_| "Неверная ссылка подписки (нужен http:// или https://)".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return Err("Подписка должна начинаться с http:// или https://".into());
    }
    Ok(url)
}

/// Безопасная маска URL для показа в панели — никогда не раскрывает путь с токеном целиком.
pub fn mask_sub_url(raw: &str) -> String {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        return "скрыта".into();
    };
    let host = url.host_str().unwrap_or("vpn");
    let seg = url
        .path_segments()
        .and_then(|mut s| s.rfind(|part| !part.is_empty()))
        .unwrap_or("");
    let tail: String = seg
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.len() >= 4 && seg.chars().count() > 6 {
        format!("{host}/…{tail}")
    } else if !seg.is_empty() {
        format!("{host}/…")
    } else {
        host.to_string()
    }
}

pub fn decode_profile_title(header: &str) -> Option<String> {
    let trimmed = header.trim();
    if trimmed.is_empty() {
        return None;
    }
    let text = if let Some(b64) = trimmed
        .strip_prefix("base64:")
        .or_else(|| trimmed.strip_prefix("BASE64:"))
    {
        let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = STANDARD
            .decode(&clean)
            .or_else(|_| STANDARD_NO_PAD.decode(&clean))
            .or_else(|_| URL_SAFE.decode(&clean))
            .or_else(|_| URL_SAFE_NO_PAD.decode(&clean))
            .ok()?;
        String::from_utf8(bytes).ok()?
    } else {
        crate::web::state::pct(trimmed)
    };
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect::<String>()
        .trim()
        .to_string();
    (!clean.is_empty()).then_some(clean)
}

fn contains_proxy_scheme(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["vless://", "vmess://", "trojan://", "ss://", "hy2://", "hysteria2://", "tuic://"]
        .iter()
        .any(|p| lower.contains(p))
}

fn decode_sub_base64(text: &str) -> Option<String> {
    let compact: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.len() < 8 {
        return None;
    }
    let bytes = STANDARD
        .decode(&compact)
        .or_else(|_| STANDARD_NO_PAD.decode(&compact))
        .or_else(|_| URL_SAFE.decode(&compact))
        .or_else(|_| URL_SAFE_NO_PAD.decode(&compact))
        .ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    contains_proxy_scheme(&decoded).then_some(decoded)
}

fn is_other_scheme(line_lower: &str) -> bool {
    ["vmess://", "trojan://", "ss://", "ssr://", "hy2://", "hysteria2://", "hysteria://", "tuic://", "wireguard://", "wg://"]
        .iter()
        .any(|p| line_lower.starts_with(p))
}

pub fn parse_body(raw: &[u8]) -> Result<ParsedSubscription, String> {
    if raw.len() > MAX_SUB_BODY {
        return Err("Ответ подписки слишком большой".into());
    }
    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("Подписка пустая".into());
    }
    let expanded = if contains_proxy_scheme(trimmed) {
        trimmed.to_string()
    } else if let Some(decoded) = decode_sub_base64(trimmed) {
        decoded
    } else {
        trimmed.to_string()
    };

    let mut links = Vec::new();
    let mut seen = BTreeSet::new();
    let mut skipped_other = 0usize;
    for raw_line in expanded.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("vless://") {
            let normalized = if line.starts_with("vless://") {
                line.to_string()
            } else {
                format!("vless://{}", &line["vless://".len()..])
            };
            if seen.insert(normalized.clone()) {
                links.push(normalized);
                if links.len() >= MAX_NODES_PER_SUB {
                    break;
                }
            }
        } else if is_other_scheme(&lower) {
            skipped_other += 1;
        }
    }
    if links.is_empty() {
        return Err(if skipped_other > 0 {
            format!("В подписке нет ссылок vless:// (найдены только другие протоколы: {skipped_other})")
        } else {
            "В подписке не найдено ни одной ссылки vless://".into()
        });
    }
    Ok(ParsedSubscription { links, skipped_other })
}

pub fn node_id(link: &str) -> String {
    let mut h = Sha256::new();
    h.update(link.as_bytes());
    hex::encode(h.finalize())[..12].to_string()
}

pub fn new_sub_id() -> String {
    format!("s{}", rand_hex(4))
}

pub fn parse_node_fallback(link: &str) -> VpnSubNode {
    let view = crate::web::state::vless_view(link);
    let str_of = |k: &str| view[k].as_str().unwrap_or("").to_string();
    VpnSubNode {
        id: node_id(link),
        link: link.to_string(),
        name: str_of("name"),
        host: str_of("host"),
        port: view["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0),
        network: str_of("network"),
        security: str_of("security"),
        sni: str_of("sni"),
        supported: true,
        error: String::new(),
    }
}

fn build_client(tunnel: Option<&crate::vpn::Tunnel>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent(format!("YaJarvis/{}", crate::version()))
        .connect_timeout(Duration::from_secs(8))
        .timeout(FETCH_TIMEOUT);
    if let Some(t) = tunnel {
        let proxy = reqwest::Proxy::all(format!("socks5h://{}", t.socks))
            .map_err(|e| e.to_string())?
            .basic_auth(&t.user, &t.pass);
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|e| format!("HTTP-клиент: {e}"))
}

async fn send_fetch(
    client: &reqwest::Client,
    url: &reqwest::Url,
    headers: Option<&SubHeaders>,
) -> Result<(Option<String>, Vec<u8>), (bool, String)> {
    let mut req = client.get(url.clone());
    if let Some(h) = headers {
        for (name, val) in [
            ("x-hwid", h.hwid.as_str()),
            ("x-device-os", h.device_os.as_str()),
            ("x-ver-os", h.ver_os.as_str()),
            ("x-device-model", h.device_model.as_str()),
            ("x-app-version", h.app_version.as_str()),
        ] {
            if !val.is_empty()
                && let Ok(hv) = reqwest::header::HeaderValue::from_str(val)
            {
                req = req.header(name, hv);
            }
        }
    }
    let mut resp = req
        .send()
        .await
        .map_err(|e| (e.is_connect() || e.is_timeout(), crate::net::short(&e.without_url())))?;
    let code = resp.status().as_u16();
    if !(200..300).contains(&code) {
        return Err((false, format!("сервер подписки ответил {code}")));
    }
    let title = resp
        .headers()
        .get("profile-title")
        .and_then(|v| v.to_str().ok())
        .and_then(decode_profile_title);
    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| (e.is_timeout(), crate::net::short(&e.without_url())))?
    {
        if bytes.len() + chunk.len() > MAX_SUB_BODY {
            return Err((false, "Ответ подписки превышает 512 КБ".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((title, bytes))
}

pub async fn fetch_subscription(
    raw_url: &str,
    proxy: &crate::vpn::Proxy,
    headers: Option<&SubHeaders>,
) -> Result<(String, Option<String>, ParsedSubscription), String> {
    let url = validate_sub_url(raw_url)?;
    let default_name = url.host_str().unwrap_or("VPN подписка").to_string();
    let direct = build_client(None)?;
    let (title, body) = match send_fetch(&direct, &url, headers).await {
        Ok(res) => res,
        Err((retryable, err)) => {
            if retryable && let crate::vpn::Route::Tunnel(t) = proxy.route("") {
                let tunneled = build_client(Some(&t))?;
                send_fetch(&tunneled, &url, headers).await.map_err(|(_, e2)| e2)?
            } else {
                return Err(err);
            }
        }
    };
    let parsed = parse_body(&body)?;
    Ok((default_name, title, parsed))
}

pub async fn validate_nodes(
    host: &crate::plugins::Host,
    links: Vec<String>,
    fingerprint: crate::settings::SubscriptionFingerprint,
) -> Vec<VpnSubNode> {
    let provider = crate::vpn::vpn_provider(host).ok();
    let mut out = Vec::with_capacity(links.len());
    for link in links {
        let mut node = parse_node_fallback(&link);
        if let Some(p) = &provider {
            let effective = effective_link(&link, fingerprint);
            match p
                .request("vpn.validate", json!({"link": effective}), Duration::from_secs(3))
                .await
            {
                Ok(info) => {
                    if let Some(name) = info["name"].as_str().filter(|s| !s.is_empty()) {
                        node.name = name.to_string();
                    }
                    if let Some(h) = info["host"].as_str().filter(|s| !s.is_empty()) {
                        node.host = h.to_string();
                    }
                    if let Some(port) = info["port"].as_u64().and_then(|v| u16::try_from(v).ok()) {
                        node.port = port;
                    }
                    if let Some(net) = info["network"].as_str() {
                        node.network = net.to_string();
                    }
                    if let Some(sec) = info["security"].as_str() {
                        node.security = sec.to_string();
                    }
                    node.supported = true;
                    node.error.clear();
                }
                Err(e) => {
                    node.supported = false;
                    node.error = e;
                }
            }
        }
        out.push(node);
    }
    out
}

pub fn effective_link(link: &str, fingerprint: crate::settings::SubscriptionFingerprint) -> std::borrow::Cow<'_, str> {
    use crate::settings::SubscriptionFingerprint::*;
    let fp = match fingerprint {
        Original => return link.into(),
        Chrome => "chrome",
        Firefox => "firefox",
    };
    let Ok(mut url) = reqwest::Url::parse(link) else { return link.into() };
    if url.scheme() != "vless"
        || !url.query_pairs().any(|(key, value)| key == "security" && value.eq_ignore_ascii_case("reality"))
    {
        return link.into();
    }
    let pairs: Vec<_> = url.query_pairs().filter(|(key, _)| key != "fp")
        .map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    url.query_pairs_mut().clear().extend_pairs(pairs).append_pair("fp", fp);
    String::from(url).into()
}

pub fn subscription_view(sub: &crate::settings::VpnSubscription, active_link: &str) -> Value {
    let nodes: Vec<Value> = sub
        .nodes
        .iter()
        .map(|n| {
            json!({
                "id": n.id,
                "name": n.name,
                "host": n.host,
                "port": n.port,
                "network": n.network,
                "security": n.security,
                "sni": n.sni,
                "supported": n.supported,
                "error": n.error,
                "active": !active_link.is_empty() && effective_link(&n.link, sub.fingerprint) == active_link,
            })
        })
        .collect();
    let supported = sub.nodes.iter().filter(|n| n.supported).count();
    json!({
        "id": sub.id,
        "name": sub.name,
        "url_masked": mask_sub_url(&sub.url),
        "updated_at": sub.updated_at,
        "error": sub.error,
        "send_hwid": sub.send_hwid,
        "fingerprint": sub.fingerprint,
        "count": sub.nodes.len(),
        "supported": supported,
        "nodes": nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_override_changes_only_reality_nodes_and_keeps_source_link() {
        use crate::settings::SubscriptionFingerprint::{Chrome, Firefox, Original};
        let link = "vless://test@example.org:443?security=reality&type=tcp&fp=firefox#Test";
        assert_eq!(effective_link(link, Original), link);
        let changed = effective_link(link, Chrome);
        assert_eq!(changed, "vless://test@example.org:443?security=reality&type=tcp&fp=chrome#Test");
        assert_eq!(effective_link(&changed, Firefox), link);
        let tls = "vless://test@example.org:443?security=tls&fp=firefox";
        assert_eq!(effective_link(tls, Chrome), tls);
    }

    #[test]
    fn parses_plain_and_base64_subscriptions_with_dedup_and_other_schemes() {
        let plain = "\
# comment
vless://11111111-1111-1111-1111-111111111111@nl.example.org:443?type=tcp&security=reality&sni=google.com#NL%201
vmess://eyJhZGQiOiIxIn0=
VLESS://11111111-1111-1111-1111-111111111111@nl.example.org:443?type=tcp&security=reality&sni=google.com#NL%201
trojan://pass@de.example.org:443
vless://22222222-2222-2222-2222-222222222222@fi.example.org:8443?type=ws&security=tls#FI%20WS
";
        let parsed = parse_body(plain.as_bytes()).unwrap();
        assert_eq!(parsed.links.len(), 2);
        assert_eq!(parsed.skipped_other, 2);
        assert!(parsed.links[0].starts_with("vless://"));
        assert!(parsed.links[1].contains("fi.example.org"));

        let b64_std = STANDARD.encode(plain.as_bytes());
        assert_eq!(parse_body(b64_std.as_bytes()).unwrap(), parsed);

        let b64_url = URL_SAFE_NO_PAD.encode(plain.as_bytes());
        assert_eq!(parse_body(b64_url.as_bytes()).unwrap(), parsed);
    }

    #[test]
    fn rejects_empty_or_vless_less_subscriptions() {
        assert!(parse_body(b"   ").is_err());
        let only_other = STANDARD_NO_PAD.encode(b"trojan://abc@example.org:443\nss://xyz@example.org:443");
        let err = parse_body(only_other.as_bytes()).unwrap_err();
        assert!(err.contains("2"));
    }

    #[test]
    fn validates_and_masks_urls_without_leaking_tokens() {
        assert!(validate_sub_url("file:///etc/passwd").is_err());
        assert!(validate_sub_url("not-a-url").is_err());
        assert!(validate_sub_url("https://sub.example.org/sub/secret-token-123456").is_ok());
        let masked = mask_sub_url("https://sub.example.org/sub/secret-token-123456");
        assert!(masked.starts_with("sub.example.org/"));
        assert!(!masked.contains("secret-token"));
        assert!(masked.ends_with("3456"));
        assert_eq!(
            decode_profile_title(&format!("base64:{}", STANDARD.encode("Мой VPN".as_bytes()))),
            Some("Мой VPN".into())
        );
    }

    #[tokio::test]
    async fn fetches_and_parses_subscription_from_http_server() {
        use axum::{Router, http::HeaderMap, routing::get};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let body = STANDARD.encode(
            b"vless://00112233-4455-6677-8899-aabbccddeeff@vpn1.example.org:443?type=tcp&security=tls#Berlin\n\
              vless://00112233-4455-6677-8899-aabbccddeeff@vpn2.example.org:8443?type=ws&security=tls#Finland\n",
        );
        let saw_hwid = Arc::new(AtomicBool::new(false));
        let saw_hwid_srv = saw_hwid.clone();
        let app = Router::new().route(
            "/sub/tok",
            get(move |req_headers: HeaderMap| {
                let body = body.clone();
                let saw_hwid_srv = saw_hwid_srv.clone();
                async move {
                    if req_headers.contains_key("x-hwid") {
                        saw_hwid_srv.store(true, Ordering::SeqCst);
                    }
                    let mut h = HeaderMap::new();
                    h.insert(
                        "profile-title",
                        format!("base64:{}", STANDARD.encode("FastVPN".as_bytes()))
                            .parse()
                            .unwrap(),
                    );
                    (h, body)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let dir = std::env::temp_dir().join(format!("jarvis-sub-fetch-{}", rand_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::settings::Store::open(dir.join("settings.json")).unwrap();
        let proxy = crate::vpn::Proxy::new(store);

        let (def_name, title, parsed) =
            fetch_subscription(&format!("http://{addr}/sub/tok"), &proxy, None)
                .await
                .unwrap();
        assert_eq!(def_name, "127.0.0.1");
        assert_eq!(title.as_deref(), Some("FastVPN"));
        assert_eq!(parsed.links.len(), 2);
        assert!(!saw_hwid.load(Ordering::SeqCst));

        srv.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn fetches_subscription_with_hwid_headers_when_enabled() {
        use axum::{Router, http::HeaderMap, routing::get};
        use std::sync::{Arc, Mutex};
        let body = STANDARD.encode(
            b"vless://00112233-4455-6677-8899-aabbccddeeff@vpn1.example.org:443?type=tcp&security=tls#Node1\n",
        );
        let captured = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let captured_srv = captured.clone();
        let app = Router::new().route(
            "/sub/hwid",
            get(move |req_headers: HeaderMap| {
                let body = body.clone();
                let captured_srv = captured_srv.clone();
                async move {
                    let mut got = captured_srv.lock().unwrap();
                    for name in ["x-hwid", "x-device-os", "x-ver-os", "x-device-model", "x-app-version"] {
                        if let Some(val) = req_headers.get(name).and_then(|v| v.to_str().ok()) {
                            got.push((name.to_string(), val.to_string()));
                        }
                    }
                    body
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let dir = std::env::temp_dir().join(format!("jarvis-sub-hwid-{}", rand_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::settings::Store::open(dir.join("settings.json")).unwrap();
        let proxy = crate::vpn::Proxy::new(store);
        let headers = SubHeaders {
            hwid: compute_hwid("unit-test-seed"),
            device_os: "Linux".into(),
            ver_os: "5.15.0".into(),
            device_model: "Yandex Station Midi".into(),
            app_version: "0.10.27".into(),
        };

        let (_, _, parsed) =
            fetch_subscription(&format!("http://{addr}/sub/hwid"), &proxy, Some(&headers))
                .await
                .unwrap();
        assert_eq!(parsed.links.len(), 1);
        let got = captured.lock().unwrap().clone();
        assert_eq!(
            got,
            vec![
                ("x-hwid".into(), headers.hwid),
                ("x-device-os".into(), "Linux".into()),
                ("x-ver-os".into(), "5.15.0".into()),
                ("x-device-model".into(), "Yandex Station Midi".into()),
                ("x-app-version".into(), "0.10.27".into()),
            ]
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hwid_is_deterministic_hashed_and_device_models_are_ascii() {
        let a = compute_hwid("raw-serial-12345");
        let b = compute_hwid("  raw-serial-12345 \n");
        let c = compute_hwid("other-serial");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|ch| matches!(ch, '0'..='9' | 'a'..='f')));
        assert!(!a.contains("raw-serial-12345"));

        for id in [
            "mini3pro", "mini3", "midi", "station3", "lite2", "street", "fiero",
            "mini2", "station2", "max", "station1", "hub", "lite", "mini1", "jbl", "unknown",
        ] {
            let model = ascii_device_model(id);
            assert!(!model.is_empty());
            assert!(model.chars().all(|ch| ch.is_ascii() && !ch.is_control()));
        }
    }
}
