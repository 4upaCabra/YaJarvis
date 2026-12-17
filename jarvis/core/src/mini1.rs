//! YNDX-0004, axg_s420_v03. This board has no LED class devices and ships
//! a 32-bit ALSA userland even with a 64-bit kernel.
use std::{io, path::Path};

fn verified_board(id: &str, dt: &str) -> bool {
    id == "mini1" && dt.trim_end_matches(['\0', '\n', '\r']) == "axg_s420_v03"
}

pub fn supported() -> bool {
    static BOARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BOARD.get_or_init(|| verified_board(
        crate::hardware::station_model().id,
        &std::fs::read_to_string("/proc/device-tree/amlogic-dt-id").unwrap_or_default(),
    ))
}

/// Update the existing PCM helper before the first player (including system
/// sounds) is created. A kernel-only update must not depend on the installer.
#[cfg(all(target_os = "linux", bundled_mini1_pcm))]
pub fn setup(data: &Path) {
    if !supported() || !data.join("jarvisd.sh").is_file() {
        return;
    }
    if !Path::new("/lib/ld-linux-armhf.so.3").is_file() {
        log::warn!("Мини 1: нет /lib/ld-linux-armhf.so.3, управление Master через mini1-pcm недоступно");
        return;
    }
    let alsa_ok = crate::vqe_ctl::detect_userland_in(&[
        Path::new("/system/vendor/quasar/libs/libasound.so.2"),
        Path::new("/system/vendor/quasar/lib/libasound.so.2"),
    ]) == Some("armhf");
    if !alsa_ok {
        log::warn!("Мини 1: не найдена 32-битная libasound.so.2, управление Master через mini1-pcm недоступно");
        return;
    }
    let bytes = include_bytes!(env!("JARVIS_MINI1_PCM_PATH"));
    crate::vqe_ctl::ensure_helper(data, "mini1-pcm", "armhf", bytes);
    let path = data.join("mini1-pcm");
    if std::fs::read(&path).is_ok_and(|bin| bin == bytes.as_slice()) {
        let _ = MASTER.set(path);
    } else {
        log::warn!("Мини 1: не удалось подготовить {}", path.display());
    }
}

#[cfg(not(all(target_os = "linux", bundled_mini1_pcm)))]
pub fn setup(_: &Path) {}

static MASTER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

pub fn has_master() -> bool {
    MASTER.get().is_some()
}

fn parse_master_step(stdout: &str) -> Option<i64> {
    stdout
        .lines()
        .rev()
        .filter_map(|line| line.trim().parse::<i64>().ok())
        .find(|s| (0..=32).contains(s))
}

pub fn master(request: Option<&str>) -> Result<i64, String> {
    let Some(helper) = MASTER.get() else { return Err("Драйвер Мини 1 недоступен".into()) };
    let output = std::process::Command::new(helper)
        .env("LD_LIBRARY_PATH", "/system/vendor/quasar/libs:/system/vendor/quasar/lib:/system/vendor/lib:/usr/lib")
        .arg("master")
        .args(request)
        .output()
        .map_err(|e| format!("Мини 1, запуск ALSA: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success()
        && let Some(step) = parse_master_step(&stdout)
    {
        return Ok(step);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
    let detail: String = detail.chars().take(160).collect();
    if detail.is_empty() {
        Err(format!("Мини 1 не подтвердила громкость ALSA Master (0–32, {})", output.status))
    } else {
        Err(format!("Мини 1: ошибка ALSA Master ({}): {detail}", output.status))
    }
}

pub fn pct(step: i64) -> i64 {
    (step.clamp(0, 32) * 100 + 16) / 32
}

pub fn step(pct: i64) -> i64 {
    (pct.clamp(0, 100) * 32 + 50) / 100
}

pub const PIXELS: usize = 6;
type Pixels = [[u8; 3]; PIXELS];

/// The adapter needs a STOP after PWM. A single transaction with two
/// messages fails with ENXIO on this board (issue #93).
fn write_frame(pixels: &Pixels, mut transfer: impl FnMut(&mut [u8]) -> io::Result<()>) -> io::Result<()> {
    let mut pwm = [0; 1 + PIXELS * 3];
    pwm[0] = 0x01;
    for (out, &[r, g, b]) in pwm[1..].chunks_exact_mut(3).zip(pixels) {
        out.copy_from_slice(&[b, g, r]);
    }
    transfer(&mut pwm)?;
    transfer(&mut [0x25, 0xaa])
}

#[cfg(target_os = "linux")]
mod bus {
    use super::*;
    use std::{fs::File, os::fd::AsRawFd, os::unix::fs::FileTypeExt};
    const ADDRESS: u16 = 0x3c;
    const DEVICE: &str = "/dev/i2c-0";

    #[repr(C)]
    struct Msg {
        addr: u16,
        flags: u16,
        len: u16,
        buf: *mut u8,
    }

    #[repr(C)]
    struct Transfer {
        msgs: *mut Msg,
        count: u32,
    }

    pub fn open() -> io::Result<File> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(DEVICE)?;
        if !file.metadata()?.file_type().is_char_device() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let fd = file.as_raw_fd();
        let mut funcs: libc::c_ulong = 0;
        // I2C_SLAVE, never I2C_SLAVE_FORCE. Check for an existing kernel
        // owner even though I2C_RDWR uses the address in each message.
        // SAFETY: fd stays open, I2C_FUNCS writes one unsigned long.
        if unsafe { libc::ioctl(fd, 0x0705, &mut funcs) } < 0
            || unsafe { libc::ioctl(fd, 0x0703, libc::c_ulong::from(ADDRESS)) } < 0
        {
            return Err(io::Error::last_os_error());
        }
        if funcs & 1 == 0 { return Err(io::ErrorKind::Unsupported.into()); }
        Ok(file)
    }

    pub fn send(file: &File, pixels: &Pixels) -> io::Result<()> {
        write_frame(pixels, |bytes| {
            let mut msg = Msg { addr: ADDRESS, flags: 0, len: bytes.len() as u16, buf: bytes.as_mut_ptr() };
            let data = Transfer { msgs: &mut msg, count: 1 };
            // SAFETY: Msg and Transfer match the Linux I2C_RDWR UAPI.
            // Both the single descriptor and its buffer live through ioctl.
            match unsafe { libc::ioctl(file.as_raw_fd(), 0x0707, &data) } {
                1 => Ok(()),
                n if n < 0 => Err(io::Error::last_os_error()),
                _ => Err(io::ErrorKind::WriteZero.into()),
            }
        })
    }
}

/// No I2C writes at discovery or in idle. A latch failure stops this
/// animation, with one final blank at release instead of a 25 Hz error loop.
pub struct Ring {
    #[cfg(target_os = "linux")]
    file: std::fs::File,
    last: Option<Pixels>,
    failed: bool,
    pub errors: u64,
}

impl Ring {
    #[cfg(target_os = "linux")]
    pub fn discover() -> Option<Self> {
        if !supported() || std::fs::read_dir("/sys/class/leds").ok()?.next().is_some() {
            return None;
        }
        let file = bus::open().map_err(|e| log::warn!("Мини 1, кольцо SN3236 недоступно: {e}")).ok()?;
        Some(Self { file, last: None, failed: false, errors: 0 })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn discover() -> Option<Self> { None }

    pub fn paint(&mut self, pixels: Pixels) {
        if self.failed || self.last == Some(pixels) { return; }
        self.last = Some(pixels);
        #[cfg(target_os = "linux")]
        if let Err(e) = bus::send(&self.file, &pixels) {
            self.errors += 1;
            self.failed = true;
            log::warn!("Мини 1, ошибка кольца SN3236: {e}");
        }
    }

    pub fn release(&mut self) {
        self.failed = false;
        if self.last.is_some() {
            self.paint([[0; 3]; PIXELS]);
            self.last = None;
            self.failed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_master_step_ignoring_alsa_lua_noise() {
        assert_eq!(parse_master_step("ShareContextCreate\n16\nShareContextRelease\n"), Some(16));
        assert_eq!(parse_master_step("32\n"), Some(32));
        assert_eq!(parse_master_step("ShareContextCreate\n99\nShareContextRelease\n"), None);
    }

    #[test]
    fn mini1_gate_requires_model_and_board() {
        assert!(verified_board("mini1", "axg_s420_v03\0"));
        assert!(!verified_board("mini1", "axg_s420_v030"));
        assert!(!verified_board("mini2", "axg_s420_v03"));
        assert!(!verified_board("unknown", "axg_s420_v03"));
    }
    #[test]
    fn every_master_step_survives_percent_round_trip() {
        for n in 0..=32 { assert_eq!(step(pct(n)), n); }
        assert_eq!(step(20), 6);
        assert_eq!(pct(6), 19);
        assert_eq!(step(pct(6) + 10), 9);
        assert_eq!(pct(9), 28);
        assert_eq!(step(-5), 0);
        assert_eq!(step(105), 32);
    }
    #[test]
    fn six_bgr_pixels_and_latch_are_separate_messages() {
        let mut packets = vec![];
        let pixels = std::array::from_fn(|i| [1, 2, i as u8]);
        write_frame(&pixels, |bytes| { packets.push(bytes.to_vec()); Ok(()) }).unwrap();
        assert_eq!(packets, [vec![1,0,2,1,1,2,1,2,2,1,3,2,1,4,2,1,5,2,1], vec![0x25,0xaa]]);
        let mut count = 0;
        assert!(write_frame(&pixels, |_| { count += 1; Err(io::ErrorKind::Other.into()) }).is_err());
        assert_eq!(count, 1, "failed PWM must not be latched");
    }
}
