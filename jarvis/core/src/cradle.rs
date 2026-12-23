//! Mini 3 Pro, Yandex Riesling battery base. Only request charge data.
//! The USB CDC port is shared with Quasar. Never open it in Alice mode.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{fs::OpenOptionsExt, io::AsRawFd},
    path::Path,
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant},
};

use crate::led::Leds;

const PORT: &str = "/dev/ttyACM0";
const RESPONSE_TIMEOUT: Duration = Duration::from_millis(900);
const TTL: Duration = Duration::from_secs(35);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Charge {
    pub level: u8,
    pub plugged: bool,
}

#[derive(Default)]
struct State {
    connected: bool,
    requested: bool,
    sample: Option<(Instant, Charge)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    connected: false,
    requested: false,
    sample: None,
});
static CHANGED: Condvar = Condvar::new();

// Ordinary panel refreshes must never cause USB traffic.
pub fn current() -> Option<Charge> {
    STATE
        .lock()
        .ok()?
        .sample
        .filter(|(at, _)| at.elapsed() < TTL)
        .map(|(_, c)| c)
}

// The serial worker is the sole reader and writer. Simultaneous callers can
// share a response, but never use a sample older than their request.
pub fn request() -> Option<Charge> {
    let mut state = STATE.lock().ok()?;
    if !state.connected {
        return None;
    }
    let started = Instant::now();
    state.requested = true;
    let (state, _) = CHANGED
        .wait_timeout_while(state, RESPONSE_TIMEOUT, |s| {
            s.connected && s.sample.is_none_or(|(at, _)| at < started)
        })
        .ok()?;
    state
        .sample
        .filter(|(at, _)| *at >= started)
        .map(|(_, charge)| charge)
}

fn crc(data: &[u8]) -> u16 {
    let mut value = 0xffffu16;
    for &byte in data {
        value ^= u16::from(byte);
        for _ in 0..8 {
            value = (value >> 1) ^ if value & 1 == 1 { 0x8408 } else { 0 };
        }
    }
    !value
}

fn charge_request(seq: u8) -> Vec<u8> {
    // RequestMessage.capability.message (Any), BatteryCapabilityRequest.charge_data_request.
    let mut data = vec![1, (seq & 7) << 1];
    data.extend_from_slice(b"\x12\x3b\x0a\x39\x0a\x33type.googleapis.com/cradle.BatteryCapabilityRequest\x12\x02\x0a\x00");
    data.extend_from_slice(&crc(&data).to_le_bytes());
    let mut out = vec![0x7e];
    for b in data {
        match b {
            0x7d | 0x7e => out.extend_from_slice(&[0x7d, b ^ 0x20]),
            _ => out.push(b),
        }
    }
    out.push(0x7e);
    out
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.split_off_first()?;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(value);
        }
    }
    None
}

// Only the first two fields of each nested message are needed. Skip stats,
// temperature and newer fields without assuming protobuf field order.
#[derive(Default)]
struct Fields<'a> {
    blobs: [Option<&'a [u8]>; 2],
    ints: [u64; 2],
}

fn fields(mut bytes: &[u8]) -> Option<Fields<'_>> {
    let mut f = Fields::default();
    while !bytes.is_empty() {
        let tag = varint(&mut bytes)?;
        let index = usize::try_from((tag >> 3).checked_sub(1)?).ok()?;
        match tag & 7 {
            0 => {
                let v = varint(&mut bytes)?;
                if index < 2 {
                    f.ints[index] = v;
                }
            }
            2 => {
                let len = usize::try_from(varint(&mut bytes)?).ok()?;
                let data = bytes.split_off(..len)?;
                if index < 2 {
                    f.blobs[index] = Some(data);
                }
            }
            1 => {
                bytes.split_off(..8)?;
            }
            5 => {
                bytes.split_off(..4)?;
            }
            _ => return None,
        }
    }
    Some(f)
}

#[derive(Debug, PartialEq)]
enum Event {
    Battery(Charge),
    ShortPress,
}

fn decode(frame: &[u8]) -> Option<Event> {
    if frame.len() < 5 || frame[0] != 1 {
        return None;
    }
    let (body, check) = frame.split_at(frame.len() - 2);
    if crc(body).to_le_bytes() != check {
        return None;
    }
    let capability = fields(fields(&body[2..])?.blobs[1]?)?;
    let any = fields(capability.blobs[0]?)?;
    let data = fields(fields(any.blobs[1]?)?.blobs[0]?)?;
    let [first, second] = data.ints;
    match (any.blobs[0]?, capability.ints[1]) {
        (b"type.googleapis.com/cradle.BatteryCapabilityResponse", 0)
            if first <= 100 && second <= 1 =>
        {
            Some(Event::Battery(Charge {
                level: first as u8,
                plugged: second == 1,
            }))
        }
        // Proto3 omits both zero-valued fields for key 0, BUTTON_SHORT_PRESS.
        (b"type.googleapis.com/cradle.ButtonCapabilityResponse", 2)
            if first == 0 && second == 0 =>
        {
            Some(Event::ShortPress)
        }
        _ => None,
    }
}

#[derive(Default)]
struct Decoder {
    frame: Vec<u8>,
    escaped: bool,
    active: bool,
}

impl Decoder {
    fn push(&mut self, byte: u8) -> Option<Event> {
        if byte == 0x7e {
            let event = if self.escaped {
                None
            } else {
                decode(&self.frame)
            };
            self.frame.clear();
            self.escaped = false;
            self.active = true;
            return event;
        }
        if !self.active {
            return None;
        }
        if self.frame.len() >= 1024 {
            self.frame.clear();
            self.active = false;
        } else if self.escaped {
            self.frame.push(byte ^ 0x20);
            self.escaped = false;
        } else if byte == 0x7d {
            self.escaped = true;
        } else {
            self.frame.push(byte);
        }
        None
    }
}

pub(crate) fn riesling() -> bool {
    let usb = Path::new("/sys/class/tty/ttyACM0/device/..");
    [
        ("idVendor", "3271"),
        ("idProduct", "00ac"),
        ("product", "Riesling"),
    ]
    .iter()
    .all(|(key, expected)| fs::read_to_string(usb.join(key)).is_ok_and(|s| s.trim() == *expected))
}

fn busy() -> bool {
    let Ok(procs) = fs::read_dir("/proc") else {
        return true;
    };
    procs.flatten().any(|entry| {
        entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
            && fs::read_dir(entry.path().join("fd"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|p| p == Path::new(PORT)))
    })
}

struct Port(File, libc::termios);

impl Port {
    fn open() -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
            .open(PORT)?;
        let fd = file.as_raw_fd();
        // SAFETY: fd is borrowed from file and both structures live through the calls.
        unsafe {
            let mut original = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut original) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut raw = original;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(fd, libc::TCSANOW, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(file, original))
        }
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        // SAFETY: the saved configuration belongs to this still-open descriptor.
        unsafe {
            libc::tcsetattr(self.0.as_raw_fd(), libc::TCSANOW, &self.1);
        }
        *STATE.lock().unwrap() = State::default();
        CHANGED.notify_all();
    }
}

fn listen(marker: &Path, leds: &Weak<Leds>) -> io::Result<()> {
    if !marker.exists() || !riesling() || crate::alice::voice_daemon_running() || busy() {
        return Ok(());
    }
    let mut port = Port::open()?;
    let mut decoder = Decoder::default();
    *STATE.lock().unwrap() = State {
        connected: true,
        requested: true,
        sample: None,
    };
    let mut seq = 0u8;
    let mut bytes = [0; 512];
    let mut pending_button: Option<Instant> = None;
    while marker.exists() && leds.strong_count() > 0 {
        if std::mem::take(&mut STATE.lock().unwrap().requested) {
            if !riesling() || crate::alice::voice_daemon_running() || !marker.exists() {
                break;
            }
            seq = seq.wrapping_add(1);
            port.0.write_all(&charge_request(seq))?;
        }
        let mut poll = libc::pollfd {
            fd: port.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll points to exactly one valid descriptor for the whole call.
        let rc = unsafe { libc::poll(&mut poll, 1, 100) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        if rc == 0 {
            continue;
        }
        if poll.revents != libc::POLLIN || !marker.exists() {
            break;
        }
        let n = port.0.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        for event in bytes[..n].iter().filter_map(|&b| decoder.push(b)) {
            let charge = match event {
                Event::Battery(c) => {
                    let previous = {
                        let mut state = STATE.lock().unwrap();
                        state.requested = false;
                        state.sample.replace((Instant::now(), c))
                    };
                    CHANGED.notify_all();
                    let changed = previous.is_some_and(|(_, prev)| prev.plugged != c.plugged);
                    let pressed = pending_button
                        .take()
                        .is_some_and(|at| at.elapsed() < RESPONSE_TIMEOUT);
                    if !changed && !pressed {
                        continue;
                    }
                    c
                }
                // Riesling normally sends charge data just before the click.
                Event::ShortPress => {
                    let mut state = STATE.lock().unwrap();
                    if let Some((_, c)) = state
                        .sample
                        .filter(|(at, _)| at.elapsed() < Duration::from_secs(2))
                    {
                        c
                    } else {
                        pending_button = Some(Instant::now());
                        state.requested = true;
                        continue;
                    }
                }
            };
            if let Some(leds) = leds.upgrade() {
                let frame = crate::led_midi::number_frame(u32::from(charge.level), true, 65);
                let clip = crate::led_midi::Clip::from_frames(vec![frame.to_vec()]);
                leds.show_display(clip, Duration::from_secs(3));
            }
        }
    }
    Ok(())
}

pub fn start(data: &Path, leds: &Arc<Leds>) {
    if crate::hardware::station_model().id != "mini3pro" {
        return;
    }
    let marker = data.join("no-alice");
    let leds = Arc::downgrade(leds);
    let _ = std::thread::Builder::new()
        .name("riesling".into())
        .spawn(move || {
            while leds.strong_count() > 0 {
                if let Err(e) = listen(&marker, &leds) {
                    log::debug!("Riesling: {e}");
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    // Actual Riesling responses, split across USB reads on the station.
    const STATUS: &[u8] = b"\x7e\x01\x44\x12\x57\x0a\x55\x0a\x34type.googleapis.com/cradle.BatteryCapabilityResponse\x12\x1d\x0a\x1b\x08\x60\x2a\x07\x10\x02\x1a\x03\x01\x00\x00\x30\x20\x40\xe4\x1f\x48\xaa\xff\xff\xff\xff\xff\xff\xff\xff\x01\xe6\x6d\x7e";
    const BUTTON: &[u8] = b"\x7e\x01\x4b\x12\x3d\x0a\x39\x0a\x33type.googleapis.com/cradle.ButtonCapabilityResponse\x12\x02\x0a\x00\x10\x02\x1a\x96\x7e";

    #[test]
    fn reads_riesling_events_and_recovers_after_bad_crc() {
        let mut parser = Decoder::default();
        let mut bad = STATUS.to_vec();
        bad[66] ^= 1;
        let events: Vec<_> = bad
            .iter()
            .chain(STATUS)
            .chain(BUTTON)
            .filter_map(|&b| parser.push(b))
            .collect();
        assert_eq!(
            events,
            [
                Event::Battery(Charge {
                    level: 96,
                    plugged: false
                }),
                Event::ShortPress
            ]
        );
    }

    #[test]
    fn only_requests_charge_data() {
        let req = charge_request(1);
        assert_eq!(req, b"\x7e\x01\x02\x12\x3b\x0a\x39\x0a\x33type.googleapis.com/cradle.BatteryCapabilityRequest\x12\x02\x0a\x00\xc0\x2e\x7e");
        assert_eq!(charge_request(9), req);
    }

    #[test]
    fn rejects_invalid_levels_and_accepts_charger_flag() {
        let mut body = STATUS[1..STATUS.len() - 3].to_vec();
        body[65] = 101;
        let mut packet = body.clone();
        packet.extend(crc(&body).to_le_bytes());
        assert_eq!(decode(&packet), None);
        body[65] = 100;
        body[66..68].copy_from_slice(&[16, 1]);
        body.drain(68..75);
        for i in [3, 5, 61, 63] {
            body[i] -= 7;
        }
        body.extend(crc(&body).to_le_bytes());
        assert_eq!(
            decode(&body),
            Some(Event::Battery(Charge {
                level: 100,
                plugged: true
            }))
        );
    }
}
