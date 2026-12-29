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

/// Тот же путь у организации автора, если адрес ведёт в репозиторий YaJarvis или официального плагина.
fn spare_url(url: &str, primary: &str, spare: &str) -> Option<String> {
    let owner = primary.split('/').next().filter(|owner| !owner.is_empty())?;
    if owner.eq_ignore_ascii_case(spare) {
        return None;
    }
    let base = ["https://github.com/", "https://api.github.com/repos/", "https://raw.githubusercontent.com/"]
        .into_iter()
        .find(|base| url.starts_with(base))?;
    let (at, path) = url[base.len()..].split_once('/')?;
    let repo = path.split('/').next()?;
    let ours = repo.eq_ignore_ascii_case("YaJarvis") || repo.to_ascii_lowercase().starts_with("yajarvis-plugin-");
    (at.eq_ignore_ascii_case(owner) && ours).then(|| format!("{base}{spare}/{path}"))
}

/// Репозиторий удалён, перенесён или закрыт. Лимит запросов и сбой сети сюда не относятся: адрес тот же GitHub.
fn gone(code: u16) -> bool {
    matches!(code, 404 | 410 | 451)
}

/// GET напрямую. Если официальный репозиторий пропал, тот же файл берём у организации автора.
pub async fn fetch(url: &str, timeout: Duration, accept: Option<&str>) -> Result<reqwest::Response, reqwest::Error> {
    // У сборки из форка свой владелец: чужая организация ей не запасная.
    let spare = option_env!("JARVIS_PLUGINS_REPO").is_none().then(|| spare_url(url, crate::PLUGINS_REPO, crate::SPARE_OWNER)).flatten();
    fetch_or(url, spare.as_deref(), timeout, accept).await
}

async fn fetch_or(url: &str, spare: Option<&str>, timeout: Duration, accept: Option<&str>) -> Result<reqwest::Response, reqwest::Error> {
    let send = |url: &str| {
        let request = direct().get(url).timeout(timeout);
        match accept {
            Some(kind) => request.header("Accept", kind),
            None => request,
        }
        .send()
    };
    let first = send(url).await?;
    let Some(spare) = spare.filter(|_| gone(first.status().as_u16())) else {
        return Ok(first);
    };
    match send(spare).await {
        Ok(second) if second.status().is_success() => {
            log::info!("GitHub: основной адрес ответил {}, взял у организации: {spare}", first.status().as_u16());
            Ok(second)
        }
        // Запасного тоже нет: ошибка остаётся про основной адрес.
        _ => Ok(first),
    }
}

pub async fn get_json(url: &str) -> Result<Value, String> {
    let resp = fetch(url, Duration::from_secs(25), Some("application/vnd.github+json"))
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
    let mut resp = fetch(url, Duration::from_secs(300), None).await.map_err(|e| short(&e))?;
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
    fn spare_address_is_only_for_our_repositories() {
        let spare = |url: &str| spare_url(url, "newfpv/YaJarvis", "YaJarvis");
        for (url, expected) in [
            ("https://github.com/newfpv/YaJarvis/releases/latest/download/rust-builds.json", "https://github.com/YaJarvis/YaJarvis/releases/latest/download/rust-builds.json"),
            ("https://api.github.com/repos/newfpv/YaJarvis/releases/latest", "https://api.github.com/repos/YaJarvis/YaJarvis/releases/latest"),
            ("https://raw.githubusercontent.com/newfpv/YaJarvis/main/plugins/index.json", "https://raw.githubusercontent.com/YaJarvis/YaJarvis/main/plugins/index.json"),
            ("https://github.com/NewFPV/yajarvis-plugin-vpn/releases/download/v0.5.0/SHA256SUMS", "https://github.com/YaJarvis/yajarvis-plugin-vpn/releases/download/v0.5.0/SHA256SUMS"),
        ] {
            assert_eq!(spare(url).as_deref(), Some(expected));
        }
        // Плагины сообщества, форки, другие проекты автора и чужие сайты остаются по своим адресам.
        for url in [
            "https://github.com/author/yajarvis-plugin-radio/releases/latest/download/SHA256SUMS",
            "https://github.com/author/YaJarvis/releases/latest",
            "https://github.com/newfpv/NexusTG/releases/latest",
            "https://github.com/newfpv",
            "https://api.github.com/search/repositories?q=user%3Anewfpv",
            "https://github.com.example.org/newfpv/YaJarvis/x",
            "http://github.com/newfpv/YaJarvis/x",
            "https://example.org/newfpv/YaJarvis/x",
        ] {
            assert_eq!(spare(url), None, "{url}");
        }
        assert_eq!(spare_url("https://github.com/YaJarvis/YaJarvis/x", "YaJarvis/YaJarvis", "YaJarvis"), None);
    }

    /// Отвечает по кругу заданным кодом и телом, считает запросы.
    async fn server(code: u16, body: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut request = [0; 2048];
                let _ = socket.read(&mut request).await;
                let answer = format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        (url, hits)
    }

    #[tokio::test]
    async fn organisation_answers_only_when_the_main_repository_is_gone() {
        use std::sync::atomic::Ordering::SeqCst;
        let get = |main: String, spare: Option<String>| async move {
            let answer = fetch_or(&main, spare.as_deref(), Duration::from_secs(5), None).await.unwrap();
            (answer.status().as_u16(), answer.text().await.unwrap())
        };
        for code in [404, 410, 451] {
            let ((main, _), (spare, hits)) = (server(code, "нет").await, server(200, "есть").await);
            assert_eq!(get(main, Some(spare)).await, (200, "есть".into()));
            assert_eq!(hits.load(SeqCst), 1);
        }
        // Основной работает, просит подождать или сломался: к организации не ходим.
        for code in [200, 403, 429, 500, 503] {
            let ((main, _), (spare, hits)) = (server(code, "основной").await, server(200, "есть").await);
            assert_eq!(get(main, Some(spare)).await, (code, "основной".into()));
            assert_eq!(hits.load(SeqCst), 0, "{code}");
        }
        // Нет нигде или запасного адреса нет совсем: говорим про основной.
        let ((main, _), (spare, _)) = (server(404, "основной").await, server(404, "запасной").await);
        assert_eq!(get(main.clone(), Some(spare)).await, (404, "основной".into()));
        assert_eq!(get(main.clone(), Some("http://127.0.0.1:9/x".into())).await, (404, "основной".into()));
        assert_eq!(get(main, None).await, (404, "основной".into()));
    }

    #[test]
    fn default_route_means_the_network_is_up() {
        let head = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n";
        assert!(!has_default_route(head));
        assert!(!has_default_route(&format!("{head}wlan0\t0064A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n")));
        assert!(!has_default_route(&format!("{head}wlan0\t00000000\t0164A8C0\t0002\t0\t0\t0\t00000000\t0\t0\t0\n")));
        assert!(has_default_route(&format!("{head}wlan0\t00000000\t0164A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n")));
    }
}
