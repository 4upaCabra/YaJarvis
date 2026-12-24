//! Интернет для ядра. Напрямую — для GitHub (обновления, каталог); через VPN — по галочке подключения (vpn.rs).

use serde_json::Value;
use std::{sync::OnceLock, time::Duration};

pub fn user_agent() -> String {
    format!("jarvisd/{}", crate::version())
}

/// Есть ли уже сеть: маршрут по умолчанию и настоящие часы (с 1970 годом не проходит ни один сертификат).
pub fn ready() -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    crate::clock_sync::is_set() && std::fs::read_to_string("/proc/net/route").map_or(true, |table| has_default_route(&table))
}

fn has_default_route(table: &str) -> bool {
    table.lines().skip(1).any(|line| {
        let mut cols = line.split_whitespace().skip(1);
        let (to, flags) = (cols.next(), cols.nth(1));
        to == Some("00000000") && flags.and_then(|f| u32::from_str_radix(f, 16).ok()).is_some_and(|f| f & 1 != 0)
    })
}

/// Прямой клиент (без VPN): GitHub, каталог плагинов, обновления.
pub fn direct() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(user_agent())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(2)
            .build()
            .expect("http")
    })
}

/// Прямой клиент без редиректов для быстрой проверки релизов в каталоге по заголовку Location.
pub fn direct_no_redirect() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(user_agent())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .pool_max_idle_per_host(8)
            .build()
            .expect("http")
    })
}

/// Клиент через SOCKS5 туннеля VPN (socks — «127.0.0.1:port»).
pub fn via_socks(socks: &str, user: &str, pass: &str, timeout: Duration) -> Result<reqwest::Client, String> {
    let proxy = reqwest::Proxy::all(format!("socks5h://{socks}")).map_err(|e| e.to_string())?.basic_auth(user, pass);
    reqwest::Client::builder()
        .user_agent(user_agent())
        .proxy(proxy)
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()
        .map_err(|e| e.to_string())
}

pub async fn get_json(url: &str) -> Result<Value, String> {
    let resp = direct()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|e| short(&e))?;
    let code = resp.status().as_u16();
    if code == 403
        && resp
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            == Some("0")
    {
        return Err("GitHub ограничил запросы с этого IP (403 rate limit). Подождите или смените IP/VPN".into());
    }
    if code != 200 {
        return Err(format!("GitHub ответил {code}"));
    }
    let b = resp.bytes().await.map_err(|e| short(&e))?;
    if b.len() > 4 << 20 {
        return Err("слишком большой ответ".into());
    }
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

pub async fn download(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut resp = direct().get(url).timeout(Duration::from_secs(300)).send().await.map_err(|e| short(&e))?;
    let code = resp.status().as_u16();
    if code != 200 {
        return Err(format!("скачивание: ответ {code}"));
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| short(&e))? {
        out.extend_from_slice(&chunk);
        if out.len() > max {
            return Err(format!("файл больше {} МБ", max >> 20));
        }
    }
    Ok(out)
}

/// Короткая причина ошибки сети — для панели и журнала.
pub fn short(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "нет ответа (таймаут)".into();
    }
    if e.is_connect() {
        return "нет соединения".into();
    }
    let mut s = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(x) = src {
        s = x.to_string();
        src = x.source();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_route_means_the_network_is_up() {
        let head = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n";
        assert!(!has_default_route(head));
        assert!(!has_default_route(&format!("{head}wlan0\t0064A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n")));
        assert!(!has_default_route(&format!("{head}wlan0\t00000000\t0164A8C0\t0002\t0\t0\t0\t00000000\t0\t0\t0\n")));
        assert!(has_default_route(&format!("{head}wlan0\t00000000\t0164A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n")));
    }
}
