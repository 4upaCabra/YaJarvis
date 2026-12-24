//! Время без Алисы (#207). Обычно часы ведёт chronyd или maind. На Мини 3 после выключения Алисы не остаётся
//! ни того, ни другого, и после перезагрузки колонка живёт во вчерашнем дне. Тогда время берём сами по NTP.
use std::{net::{SocketAddr, ToSocketAddrs, UdpSocket}, time::{Duration, SystemTime, UNIX_EPOCH}};

const SERVERS: [&str; 2] = ["ntp.yantp.net:123", "pool.ntp.org:123"];
/// Секунд между 1900 (NTP) и 1970 (Unix).
const NTP_EPOCH: f64 = 2_208_988_800.0;
const ERA: f64 = 4_294_967_296.0;
/// 1 января 2026: раньше этой версии на колонке быть не могло.
const EARLIEST: f64 = 1_767_225_600.0;

fn stamp(bytes: &[u8]) -> f64 {
    let part = |at: usize| f64::from(u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]));
    let unix = part(0) - NTP_EPOCH + part(4) / ERA;
    // счётчик секунд NTP обнуляется в 2036 году
    if unix < 0.0 { unix + ERA } else { unix }
}

/// На сколько секунд отстают наши часы. `None` — ответ чужой, пустой или сервер сам не знает времени.
fn offset(reply: &[u8], cookie: &[u8; 8], sent: f64, received: f64) -> Option<f64> {
    if reply.len() < 48 || reply[0] & 7 != 4 || reply[0] >> 6 == 3 || !(1..=15).contains(&reply[1]) || reply[24..32] != cookie[..] {
        return None;
    }
    let (arrived, left) = (stamp(&reply[32..40]), stamp(&reply[40..48]));
    (left >= EARLIEST && arrived >= EARLIEST).then_some(((arrived - sent) + (left - received)) / 2.0)
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

/// Похоже ли время на настоящее: без сети колонка включается в 1970 году.
pub fn is_set() -> bool {
    now() >= EARLIEST
}

fn ask(server: SocketAddr) -> Option<f64> {
    let socket = UdpSocket::bind(if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    socket.connect(server).ok()?;
    let cookie: [u8; 8] = crate::settings::rand_hex(4).as_bytes().try_into().ok()?;
    let mut request = [0u8; 48];
    request[0] = 0x23; // версия 4, клиент
    request[40..48].copy_from_slice(&cookie);
    let sent = now();
    socket.send(&request).ok()?;
    let mut reply = [0u8; 128];
    let len = socket.recv(&mut reply).ok()?;
    offset(&reply[..len], &cookie, sent, now())
}

fn measure() -> Option<f64> {
    SERVERS.iter().find_map(|name| name.to_socket_addrs().ok()?.take(3).find_map(ask))
}

#[cfg(target_os = "linux")]
fn shift(by: f64) -> std::io::Result<()> {
    let target = now() + by;
    let time = libc::timespec { tv_sec: target as _, tv_nsec: (target.fract() * 1e9) as _ };
    if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &time) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(target_os = "linux")]
pub fn start() {
    let _ = std::thread::Builder::new().name("clock-sync".into()).stack_size(256 * 1024).spawn(|| loop {
        let wait = if crate::bluetooth::has_running_comm(&["chronyd", "ntpd", "maind"]) {
            60
        } else if let Some(by) = measure() {
            if by.abs() > 0.5 {
                match shift(by) {
                    Ok(()) => log::info!("время: часы поправлены на {by:.1} с по NTP"),
                    Err(e) => log::warn!("время: часы отличаются на {by:.1} с, поправить не вышло: {e}"),
                }
            }
            1800
        } else {
            10 // сеть ещё не поднялась
        };
        std::thread::sleep(Duration::from_secs(wait));
    });
}

#[cfg(not(target_os = "linux"))]
pub fn start() { let _ = measure; }

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(cookie: &[u8; 8], at: f64) -> [u8; 48] {
        let mut packet = [0u8; 48];
        packet[0] = 0x24;
        packet[1] = 2;
        packet[24..32].copy_from_slice(cookie);
        for from in [32, 40] {
            packet[from..from + 4].copy_from_slice(&(((at + NTP_EPOCH) % ERA) as u32).to_be_bytes());
        }
        packet
    }

    #[test]
    fn clock_offset_comes_only_from_a_valid_ntp_reply() {
        let cookie = *b"a1b2c3d4";
        let real = 1_798_100_000.0;
        // после перезагрузки часы стоят на 1970 году, ответ шёл 0,2 с
        let by = offset(&reply(&cookie, real), &cookie, 10.0, 10.2).unwrap();
        assert!((by - (real - 10.1)).abs() < 1e-3, "{by}");
        assert_eq!(offset(&reply(&cookie, real), b"00000000", 10.0, 10.2), None);
        assert_eq!(offset(&reply(&cookie, 0.0), &cookie, 10.0, 10.2), None);
        assert_eq!(offset(&reply(&cookie, real)[..40], &cookie, 10.0, 10.2), None);
        let mut unsynchronised = reply(&cookie, real);
        unsynchronised[0] |= 0xC0;
        assert_eq!(offset(&unsynchronised, &cookie, 10.0, 10.2), None);
        let mut refused = reply(&cookie, real);
        refused[1] = 0;
        assert_eq!(offset(&refused, &cookie, 10.0, 10.2), None);
        // после 2036 года счётчик NTP начинается заново
        let later = 2_100_000_000.0;
        assert!((offset(&reply(&cookie, later), &cookie, later, later).unwrap()).abs() < 1e-3);
    }
}
