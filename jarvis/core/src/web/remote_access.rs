use super::{App, bad, local_ip, reply};
use axum::{
    Json,
    extract::{ConnectInfo, Path, State},
    http::StatusCode,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io, net::SocketAddr, path::Path as FsPath, time::Duration};

#[derive(Clone, Copy)]
enum Service {
    Adb,
    Ssh,
}

impl Service {
    fn id(self) -> &'static str {
        match self {
            Self::Adb => "adb",
            Self::Ssh => "ssh",
        }
    }
    fn port(self) -> u16 {
        match self {
            Self::Adb => 5555,
            Self::Ssh => 2222,
        }
    }
    fn marker(self, data: &FsPath) -> std::path::PathBuf {
        data.join(format!("{}.lan-closed", self.id()))
    }
}

const ADBD: &str = "/usr/bin/adbd";
const START_STOP: &str = "/sbin/start-stop-daemon";
static ACCESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn port_listening(table: &str, port: u16) -> bool {
    table.lines().skip(1).any(|line| {
        let mut columns = line.split_whitespace();
        let Some((addr, port_hex)) = columns.nth(1).and_then(|local| local.rsplit_once(':')) else {
            return false;
        };
        let loopback = addr.len() == 8 && addr.ends_with("7F")
            || addr == "00000000000000000000000001000000"
            || addr.starts_with("0000000000000000FFFF0000") && addr.ends_with("7F");
        !loopback && u16::from_str_radix(port_hex, 16) == Ok(port) && columns.nth(1) == Some("0A")
    })
}

fn listening(service: Service) -> bool {
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|file| {
        std::fs::read_to_string(file).is_ok_and(|table| port_listening(&table, service.port()))
    })
}

fn can_start_adb() -> bool {
    [ADBD, START_STOP, "/system/vendor/quasar/activate_adb.sh"]
        .iter()
        .all(|p| FsPath::new(p).is_file())
}

fn firewall() -> Option<Vec<&'static str>> {
    if !cfg!(target_os = "linux") || crate::hardware::station_model().id == "unknown" {
        return None;
    }
    let programs = if FsPath::new("/proc/net/tcp6").is_file() {
        &["/usr/sbin/iptables", "/usr/sbin/ip6tables"][..]
    } else {
        &["/usr/sbin/iptables"][..]
    };
    programs
        .iter()
        .all(|p| FsPath::new(p).is_file())
        .then(|| programs.to_vec())
}

async fn command(program: &str, args: &[&str]) -> io::Result<std::process::ExitStatus> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .kill_on_drop(true)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    tokio::time::timeout(Duration::from_secs(4), cmd.status()).await?
}

async fn rule(program: &str, service: Service, op: &str) -> io::Result<bool> {
    let port = service.port().to_string();
    let mut args = vec!["-w", "2", op, "INPUT"];
    if op == "-I" {
        args.push("1");
    }
    args.extend([
        "!",
        "-i",
        "lo",
        "-p",
        "tcp",
        "--dport",
        &port,
        "-m",
        "comment",
        "--comment",
        "yajarvis-lan-access",
        "-j",
        "REJECT",
    ]);
    let status = command(program, &args).await?;
    if status.success() {
        Ok(true)
    } else if op == "-C" && status.code() == Some(1) {
        Ok(false)
    } else {
        Err(io::Error::other(format!("{program}: {status}")))
    }
}

async fn undo_firewall(programs: &[&str], service: Service, closed: bool) {
    for program in programs {
        if let Err(err) = rule(program, service, if closed { "-D" } else { "-I" }).await {
            log::warn!("Возврат сетевого правила: {err}");
        }
    }
}

async fn set_firewall<'a>(
    programs: &[&'a str],
    service: Service,
    closed: bool,
) -> io::Result<Vec<&'a str>> {
    let mut changed = Vec::new();
    for &program in programs {
        let result = async {
            if rule(program, service, "-C").await? == closed {
                return Ok(false);
            }
            rule(program, service, if closed { "-I" } else { "-D" }).await
        }
        .await;
        match result {
            Ok(true) => changed.push(program),
            Ok(false) => {}
            Err(err) => {
                undo_firewall(&changed, service, closed).await;
                return Err(err);
            }
        }
    }
    Ok(changed)
}

pub async fn restore(data: &FsPath) {
    let Some(programs) = firewall() else {
        return;
    };
    let _guard = ACCESS.lock().await;
    for service in [Service::Adb, Service::Ssh] {
        if service.marker(data).is_file()
            && let Err(err) = set_firewall(&programs, service, true).await
        {
            log::warn!("Служебный доступ {}: {err}", service.id());
        }
    }
}

pub async fn checks(data: &FsPath) -> Value {
    let programs = firewall();
    let programs = programs.as_deref();
    let check = |service: Service| async move {
        let running = listening(service);
        let managed =
            programs.is_some() && (running || matches!(service, Service::Adb) && can_start_adb());
        let mut open = running;
        if running
            && let Some(programs) = programs
            && service.marker(data).is_file()
        {
            open = false;
            for program in programs {
                if !rule(program, service, "-C")
                    .await
                    .is_ok_and(|blocked| blocked)
                {
                    open = true;
                    break;
                }
            }
        }
        let (title, hint) = match service {
            Service::Adb => (
                "ADB по сети (порт 5555)",
                "Нужен установщику. Открывайте на время работы из доверенной домашней сети.",
            ),
            Service::Ssh => (
                "SSH (порт 2222)",
                if running {
                    "Вход в консоль через установленный SSH-сервер."
                } else {
                    "SSH-сервер на порту 2222 не запущен. Для установщика нужен ADB."
                },
            ),
        };
        json!({"id": service.id(), "title": title, "hint": hint, "open": open, "managed": managed})
    };
    let (adb, ssh) = tokio::join!(check(Service::Adb), check(Service::Ssh));
    json!([adb, ssh])
}

#[derive(Deserialize)]
pub struct AccessChange {
    open: bool,
}

pub async fn change(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Json(input): Json<AccessChange>,
) -> Response {
    if !local_ip(peer.ip()) {
        return reply(
            StatusCode::FORBIDDEN,
            json!({"error":"Служебный доступ меняется только из домашней сети."}),
        );
    }
    let service = match id.as_str() {
        "adb" => Service::Adb,
        "ssh" => Service::Ssh,
        _ => return bad("Неизвестный вид доступа."),
    };
    // Finish both address families and the disk write even when the browser disconnects.
    match tokio::spawn(apply(app, service, input.open)).await {
        Ok(response) => response,
        Err(err) => {
            log::warn!("Служебный доступ {}: {err}", service.id());
            bad("Не удалось изменить служебный доступ.")
        }
    }
}

async fn apply(app: App, service: Service, open: bool) -> Response {
    let Some(programs) = firewall() else {
        return bad("Эта прошивка не поддерживает управление сетевым доступом.");
    };
    let guard = ACCESS.lock().await;
    if open && !listening(service) {
        if !matches!(service, Service::Adb) || !can_start_adb() {
            return bad("Служба не запущена на этой колонке.");
        }
        if !command(START_STOP, &["-S", "-b", "-x", ADBD])
            .await
            .is_ok_and(|status| status.success())
        {
            return bad("Не удалось запустить службу ADB.");
        }
        for _ in 0..15 {
            if listening(service) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !listening(service) {
            return bad("Служба ADB не открыла порт 5555.");
        }
    }
    let changed = match set_firewall(&programs, service, !open).await {
        Ok(changed) => changed,
        Err(err) => {
            log::warn!("Служебный доступ {}: {err}", service.id());
            return bad("Не удалось изменить доступ в сетевом фильтре колонки.");
        }
    };
    let marker = service.marker(&app.data_dir);
    let persisted = if open {
        std::fs::remove_file(marker).or_else(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        })
    } else {
        crate::settings::write_atomic(&marker, b"closed\n", 0o600)
    };
    if let Err(err) = persisted {
        log::warn!("Служебный доступ {}: {err}", service.id());
        undo_firewall(&changed, service, !open).await;
        return bad("Не удалось сохранить состояние доступа.");
    }
    drop(guard);
    reply(
        StatusCode::OK,
        json!({"security": checks(&app.data_dir).await}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_network_listener_counts() {
        let table = |address: &str, state: &str| {
            format!("header\n0: {address}:15B3 00000000:0000 {state}\n")
        };
        assert!(port_listening(&table("00000000", "0A"), 5555));
        assert!(port_listening(
            &table("00000000000000000000000000000000", "0A"),
            5555
        ));
        assert!(!port_listening(&table("0100007F", "0A"), 5555));
        assert!(!port_listening(
            &table("00000000000000000000000001000000", "0A"),
            5555
        ));
        assert!(!port_listening(&table("00000000", "01"), 5555));
        assert!(!port_listening(&table("00000000", "0A"), 2222));
    }
}
