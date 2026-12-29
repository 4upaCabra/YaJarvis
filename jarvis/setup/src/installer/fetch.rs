//! Скачивание с медленного или рваного интернета: пока данные идут, срока нет, после обрыва продолжаем с того же места.
use reqwest::{Client, Response, StatusCode, header, redirect::Policy};
use std::time::Duration;

/// Столько попыток подряд без единого нового байта, и сдаёмся.
const TRIES: usize = 5;
const CONNECT: Duration = Duration::from_secs(15);
/// Тишина такой длины — обрыв.
const QUIET: Duration = Duration::from_secs(30);

pub(super) enum Failure {
    /// Сервер ответил отказом.
    Refused(StatusCode),
    TooBig,
    Broken(String),
}

/// GitHub отдаёт файлы через переадресацию, а от Google её не ждём: не идём неизвестно куда.
pub(super) fn client(redirects: Policy) -> Result<Client, String> {
    client_with(redirects, QUIET)
}

fn client_with(redirects: Policy, quiet: Duration) -> Result<Client, String> {
    Client::builder()
        .redirect(redirects)
        .connect_timeout(CONNECT)
        .read_timeout(quiet)
        .build()
        .map_err(|error| error.to_string())
}

/// Ответ продолжает файл ровно с того места, где остановились.
fn continues(response: &Response, have: usize) -> bool {
    response.status() == StatusCode::PARTIAL_CONTENT
        && response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("bytes "))
            .and_then(|value| value.split('-').next())
            .and_then(|start| start.parse::<usize>().ok())
            == Some(have)
}

/// `broke` узнаёт об обрыве: сколько байт уже есть и сколько всего, если известно.
pub(super) async fn download(
    client: &Client,
    url: &str,
    max: usize,
    pause: Duration,
    broke: impl Fn(usize, Option<usize>),
) -> Result<Vec<u8>, Failure> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut whole = None;
    let (mut idle, mut best) = (0, 0);
    loop {
        let error = match attempt(client, url, max, &mut bytes, &mut whole).await {
            Ok(()) => return Ok(bytes),
            Err(Failure::Broken(error)) => error,
            Err(failure) => return Err(failure),
        };
        if bytes.len() > best {
            (idle, best) = (0, bytes.len());
        } else {
            idle += 1;
        }
        if idle == TRIES {
            return Err(Failure::Broken(error));
        }
        broke(bytes.len(), whole);
        tokio::time::sleep(pause).await;
    }
}

async fn attempt(
    client: &Client,
    url: &str,
    max: usize,
    bytes: &mut Vec<u8>,
    whole: &mut Option<usize>,
) -> Result<(), Failure> {
    let broken = |error: reqwest::Error| {
        Failure::Broken(if error.is_timeout() { "нет ответа".into() } else { error.without_url().to_string() })
    };
    let mut request = client.get(url);
    if !bytes.is_empty() {
        request = request.header(header::RANGE, format!("bytes={}-", bytes.len()));
    }
    let mut response = request.send().await.map_err(broken)?;
    let status = response.status();
    if status == StatusCode::RANGE_NOT_SATISFIABLE || (status == StatusCode::PARTIAL_CONTENT && !continues(&response, bytes.len())) {
        bytes.clear();
        return Err(Failure::Broken("сервер отдал не ту часть файла".into()));
    }
    // Перегрузка сервера проходит сама, остальные отказы повтором не лечатся.
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        return Err(Failure::Broken(format!("сервер ответил {status}")));
    }
    if !status.is_success() {
        return Err(Failure::Refused(status));
    }
    if status != StatusCode::PARTIAL_CONTENT {
        bytes.clear();
    }
    let left = response.content_length().and_then(|left| usize::try_from(left).ok());
    *whole = left.map(|left| bytes.len().saturating_add(left));
    if whole.is_some_and(|whole| whole > max) {
        return Err(Failure::TooBig);
    }
    while let Some(chunk) = response.chunk().await.map_err(broken)? {
        if bytes.len() + chunk.len() > max {
            return Err(Failure::TooBig);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Одно соединение на ответ: что отправить сразу и что ещё через паузу. Потом соединение рвётся.
    type Reply = (String, Vec<Vec<u8>>, Duration);

    async fn serve(replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/station.zip", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            for (head, parts, gap) in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    if socket.read(&mut byte).await.unwrap() == 0 {
                        break;
                    }
                    request.push(byte[0]);
                }
                let request = String::from_utf8(request).unwrap().to_lowercase();
                let range = request.lines().find_map(|line| line.strip_prefix("range: ")).unwrap_or("").to_string();
                seen.lock().unwrap().push(range);
                socket.write_all(format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                // Замолчавшее соединение не должно держать следующее.
                tokio::spawn(async move {
                    for part in parts {
                        if socket.write_all(&part).await.is_err() {
                            break;
                        }
                        tokio::time::sleep(gap).await;
                    }
                });
            }
        });
        (url, asked)
    }

    fn reply(head: &str, body: &[u8]) -> Reply {
        (head.into(), vec![body.to_vec()], Duration::ZERO)
    }

    async fn get(url: &str, max: usize) -> Result<Vec<u8>, Failure> {
        let client = client_with(Policy::none(), Duration::from_millis(300)).unwrap();
        download(&client, url, max, Duration::ZERO, |_, _| {}).await
    }

    #[tokio::test]
    async fn download_continues_after_a_break() {
        let (url, asked) = serve(vec![
            reply("200 OK\r\nContent-Length: 10", b"0123"),
            reply("503 Service Unavailable\r\nContent-Length: 0", b""),
            reply("206 Partial Content\r\nContent-Range: bytes 4-9/10\r\nContent-Length: 6", b"45"),
            reply("206 Partial Content\r\nContent-Range: bytes 6-9/10\r\nContent-Length: 4", b"6789"),
        ])
        .await;
        let breaks = Mutex::new(Vec::new());
        let client = client_with(Policy::none(), Duration::from_millis(300)).unwrap();
        let got = download(&client, &url, 100, Duration::ZERO, |have, whole| breaks.lock().unwrap().push((have, whole))).await;
        assert_eq!(got.ok().unwrap(), b"0123456789");
        assert_eq!(*asked.lock().unwrap(), ["", "bytes=4-", "bytes=4-", "bytes=6-"]);
        assert_eq!(*breaks.lock().unwrap(), [(4, Some(10)), (4, Some(10)), (6, Some(10))]);
    }

    #[tokio::test]
    async fn slow_download_is_not_a_failure() {
        // Весь файл идёт втрое дольше срока тишины, но данные не замирают.
        let parts = (0..9).map(|n| vec![b'0' + n]).collect();
        let (url, asked) = serve(vec![("200 OK\r\nContent-Length: 9".into(), parts, Duration::from_millis(100))]).await;
        assert_eq!(get(&url, 100).await.ok().unwrap(), b"012345678");
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn silence_is_a_break() {
        let (url, asked) = serve(vec![
            ("200 OK\r\nContent-Length: 4".into(), vec![b"01".to_vec()], Duration::from_millis(700)),
            reply("206 Partial Content\r\nContent-Range: bytes 2-3/4\r\nContent-Length: 2", b"23"),
        ])
        .await;
        assert_eq!(get(&url, 100).await.ok().unwrap(), b"0123");
        assert_eq!(*asked.lock().unwrap(), ["", "bytes=2-"]);
    }

    #[tokio::test]
    async fn server_without_ranges_starts_over() {
        let (url, _) = serve(vec![
            reply("200 OK\r\nContent-Length: 4", b"01"),
            reply("200 OK\r\nContent-Length: 4", b"0123"),
        ])
        .await;
        assert_eq!(get(&url, 100).await.ok().unwrap(), b"0123");
        // Отдал не ту часть: склеивать нельзя.
        let (url, asked) = serve(vec![
            reply("200 OK\r\nContent-Length: 4", b"01"),
            reply("206 Partial Content\r\nContent-Range: bytes 0-3/4\r\nContent-Length: 4", b"0123"),
            reply("200 OK\r\nContent-Length: 4", b"0123"),
        ])
        .await;
        assert_eq!(get(&url, 100).await.ok().unwrap(), b"0123");
        assert_eq!(*asked.lock().unwrap(), ["", "bytes=2-", ""]);
    }

    #[tokio::test]
    async fn download_gives_up_without_progress() {
        let (url, asked) = serve((0..20).map(|_| reply("200 OK\r\nContent-Length: 4", b"01")).collect()).await;
        assert!(matches!(get(&url, 100).await, Err(Failure::Broken(_))));
        assert_eq!(asked.lock().unwrap().len(), 1 + TRIES);
    }

    #[tokio::test]
    async fn refusals_are_not_retried() {
        for (head, code) in [("404 Not Found", 404), ("403 Forbidden", 403)] {
            let (url, asked) = serve(vec![reply(&format!("{head}\r\nContent-Length: 0"), b"")]).await;
            assert!(matches!(get(&url, 100).await, Err(Failure::Refused(status)) if status.as_u16() == code));
            assert_eq!(asked.lock().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn download_is_limited() {
        let (url, _) = serve(vec![reply("200 OK\r\nContent-Length: 9", b"012345678")]).await;
        assert!(matches!(get(&url, 5).await, Err(Failure::TooBig)));
        // Размер не назван: всё равно не больше допустимого.
        let (url, _) = serve(vec![reply("200 OK", b"012345678")]).await;
        assert!(matches!(get(&url, 5).await, Err(Failure::TooBig)));
    }
}
