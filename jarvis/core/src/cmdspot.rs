//! Мгновенные команды во время разговора: «стоп», «хватит», «пауза», «громче», «тише». Их слышит
//! штатный распознаватель команд Станции (программа spotcmd рядом с ядром) прямо на колонке,
//! без интернета и без расшифровки. Запущен он только пока Джарвис занят: в остальное время
//! процессор не тратится.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, Instant},
};

pub type OnHit = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Default)]
struct St {
    child: Option<u32>,
    feed: Option<SyncSender<Vec<i16>>>,
    last_on: Option<Instant>,
    broken: Option<Instant>, // последний неудачный запуск: не перезапускать чаще раза в минуту
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_elf_abi_instead_of_kernel_architecture() {
        let path = std::env::temp_dir().join(format!("jarvis-spot-elf-{}", crate::settings::rand_hex(6)));
        let mut header = [0; 20];
        header[..6].copy_from_slice(b"\x7fELF\x01\x01");
        header[18] = 40;
        std::fs::write(&path, header).unwrap();
        assert_eq!(elf_arch(&path), Some((1, 40)));
        header[4] = 2;
        header[18] = 183;
        std::fs::write(&path, header).unwrap();
        assert_eq!(elf_arch(&path), Some((2, 183)));
        std::fs::write(&path, b"not ELF").unwrap();
        assert_eq!(elf_arch(&path), None);
        std::fs::remove_file(path).unwrap();
    }
}

const IDLE_STOP: Duration = Duration::from_secs(120);

pub struct CmdSpotter {
    path: PathBuf,
    words: Option<std::collections::BTreeSet<String>>,
    on_hit: OnHit,
    st: Arc<Mutex<St>>,
    active: Arc<AtomicBool>,
}

#[cfg(any(target_os = "linux", test))]
fn elf_arch(path: &Path) -> Option<(u8, u16)> {
    use std::io::Read;
    let mut header = [0; 20];
    std::fs::File::open(path).ok()?.read_exact(&mut header).ok()?;
    (header.starts_with(b"\x7fELF") && header[5] == 1)
        .then(|| (header[4], u16::from_le_bytes([header[18], header[19]])))
}

#[cfg(target_os = "linux")]
fn prepare_spotcmd(path: &Path) -> Result<(), &'static str> {
    let library = Path::new("/system/vendor/quasar/libs/libyandex_evil.so");
    let arch = elf_arch(library).ok_or("штатная библиотека команд недоступна")?;
    let loader = match arch {
        (1, 40) => "/lib/ld-linux-armhf.so.3",
        (2, 183) => "/lib/ld-linux-aarch64.so.1",
        _ => return Err("архитектура штатной библиотеки команд не поддерживается"),
    };
    if !Path::new(loader).is_file() {
        return Err("на прошивке нет загрузчика для распознавателя");
    }
    // ARM64 ships with the core so that updating from an older release can fix
    // the existing ARMHF helper without a full reinstall.
    #[cfg(bundled_spotcmd_arm64)]
    if arch == (2, 183) {
        let bundled = include_bytes!(env!("JARVIS_SPOTCMD_ARM64_PATH"));
        if std::fs::read(path).as_deref().is_ok_and(|bytes| bytes == bundled) {
            return Ok(());
        }
        crate::settings::write_atomic(path, bundled, 0o755)
            .map_err(|_| "не удалось обновить распознаватель")?;
    }
    if elf_arch(path) != Some(arch) {
        return Err("архитектура распознавателя не совпадает с библиотекой прошивки");
    }
    Ok(())
}

impl Drop for CmdSpotter {
    fn drop(&mut self) {
        if let Ok(mut st) = self.st.lock() {
            st.child = None;
            st.feed = None;
            self.active.store(false, Ordering::Release);
        }
    }
}

impl CmdSpotter {
    /// None — программы spotcmd рядом нет (не та колонка или старая установка).
    pub fn new(data: &Path, on_hit: OnHit) -> Option<CmdSpotter> {
        let path = data.join("spotcmd");
        #[cfg(target_os = "linux")]
        if let Err(reason) = prepare_spotcmd(&path) {
            log::info!("команды: распознаватель недоступен: {reason}");
            return None;
        }
        path.exists().then(|| CmdSpotter {
            path,
            words: station_words(),
            on_hit,
            st: Arc::default(),
            active: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn recognizes(&self, phrase: &str) -> Option<bool> {
        self.words.as_ref().map(|words| words.contains(phrase))
    }

    /// Кадр микрофона, пока Джарвис занят. Запускает распознаватель, если он ещё не работает.
    pub fn feed(&self, pcm: &[i16]) {
        let mut st = self.st.lock().unwrap();
        st.last_on = Some(Instant::now());
        if st.child.is_none() && st.broken.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.start(&mut st);
        }
        if let Some(f) = &st.feed
            && let Err(TrySendError::Disconnected(_)) = f.try_send(pcm.to_vec())
        {
            st.feed = None; // не успевает — кадр пропускаем, Джарвис не ждёт
        }
    }

    /// Джарвис свободен: через 120 с распознаватель выключается (закрытый вход — он завершится сам).
    pub fn idle(&self) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        let mut st = self.st.lock().unwrap();
        if st.child.is_some() && st.last_on.is_some_and(|t| t.elapsed() > IDLE_STOP) {
            st.child = None;
            st.feed = None;
            self.active.store(false, Ordering::Release);
        }
    }

    fn start(&self, st: &mut St) {
        let mut cmd = Command::new(&self.path);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(unix)]
        unsafe {
            use std::os::unix::process::CommandExt;
            let parent_pid = std::process::id() as libc::pid_t;
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent_pid {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
        let mut child: Child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                log::info!("команды: распознаватель не запустился: {e}");
                st.broken = Some(Instant::now());
                return;
            }
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            st.broken = Some(Instant::now());
            return;
        };
        let (tx, rx) = sync_channel::<Vec<i16>>(64);
        let pid = child.id();
        st.child = Some(pid);
        st.feed = Some(tx);
        self.active.store(true, Ordering::Release);
        let started = Instant::now();
        let _ = std::thread::Builder::new().name("spotcmd-in".into()).stack_size(128 * 1024).spawn(move || {
            let mut stdin: ChildStdin = stdin;
            for pcm in rx {
                let mut buf = Vec::with_capacity(pcm.len() * 2);
                for v in pcm {
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                if stdin.write_all(&buf).is_err() {
                    break;
                }
            }
        });
        let (on_hit, shared, active) = (self.on_hit.clone(), self.st.clone(), self.active.clone());
        let _ = std::thread::Builder::new().name("spotcmd-out".into()).stack_size(128 * 1024).spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(p) = line.strip_prefix("HIT ") {
                    on_hit(p.trim().to_string());
                }
            }
            let status = child.wait();
            let mut st = shared.lock().unwrap();
            if st.child == Some(pid) {
                st.child = None;
                st.feed = None;
                active.store(false, Ordering::Release);
                if started.elapsed() < Duration::from_secs(5) {
                    log::info!("команды: распознаватель сразу завершился ({status:?}) — попробую через минуту");
                    st.broken = Some(Instant::now());
                }
            }
        });
    }
}


// Use the same updated model or firmware fallback as station/spotcmd.c.
fn command_model(v: &serde_json::Value) -> Option<&Path> {
    match v {
        serde_json::Value::Object(o) => {
            if o.get("type").and_then(|v| v.as_str()) == Some("command") {
                return o.get("path")?.as_str().map(Path::new);
            }
            o.values().find_map(command_model)
        }
        serde_json::Value::Array(items) => items.iter().find_map(command_model),
        _ => None,
    }
}

fn station_words() -> Option<std::collections::BTreeSet<String>> {
    let config = std::fs::read("/data/quasar/data/spotter.json").ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let dir = config.as_ref().and_then(command_model)
        .filter(|p| p.join("flags.txt").is_file())
        .unwrap_or(Path::new("/system/vendor/quasar/spotter_models/command"));
    let text = std::fs::read_to_string(dir.join("words.txt")).ok()?;
    let words: std::collections::BTreeSet<_> = text.lines().filter_map(|line| {
        let (word, index) = line.trim().rsplit_once(char::is_whitespace)?;
        index.parse::<u32>().ok()?;
        (word != "SIL").then(|| crate::fastcmd::norm_text(word))
    }).collect();
    (!words.is_empty()).then_some(words)
}
