//! Local first-utterance recognition on a Midi with the downloaded Russian models.
use std::{path::{Path, PathBuf}, process::Stdio, time::{Duration, Instant}};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    sync::{Mutex, MutexGuard},
    time::timeout,
};

#[path = "../../../station/rnnt_models.rs"]
mod rnnt_models;

const TFLITE_DIRS: &[&str] = &[
    "/system/vendor/quasar/libs",
    "/system/vendor/quasar/lib",
    "/system/vendor/lib",
    "/usr/lib",
];

fn find_tflite_dir_with(exists: impl Fn(&Path) -> bool) -> Option<&'static str> {
    TFLITE_DIRS
        .iter()
        .copied()
        .find(|dir| exists(&Path::new(dir).join("libtflite.so")))
}

pub fn find_tflite_dir() -> Option<&'static str> {
    find_tflite_dir_with(|p| p.is_file())
}

pub fn available() -> bool {
    cfg!(bundled_rnnt)
        && Path::new("/lib/ld-linux-armhf.so.3").is_file()
        && find_tflite_dir().is_some()
        && rnnt_models::installed().is_some()
}

const MAX_SAMPLES: usize = 160_000;
const IDLE: Duration = Duration::from_secs(180);
static IDLE_WORKER: Mutex<Option<Worker>> = Mutex::const_new(None);

struct Worker {
    child: Child,
    output: BufReader<ChildStdout>,
    model: PathBuf,
    used: Instant,
}

// A lease is exclusive. Only a complete, acknowledged turn returns the
// worker to the pool. Cancellation, timeout or broken framing drops the
// process so that another command can never inherit a partial transcript.
pub struct Stream {
    slot: MutexGuard<'static, Option<Worker>>,
    worker: Worker,
    sent: usize,
}

fn spawn(data: &Path, model: PathBuf) -> Option<Worker> {
    let path=data.join("rnnt-midi");
    #[cfg(bundled_rnnt)] {
        let bytes = include_bytes!(env!("JARVIS_RNNT_PATH"));
        if !std::fs::read(&path).is_ok_and(|b|b==bytes) {
            crate::settings::write_atomic(&path,bytes,0o755).ok()?;
        }
    }
    let ld_path = match find_tflite_dir() {
        Some(dir) if dir != "/system/vendor/quasar/libs" => format!("{dir}:/system/vendor/quasar/libs"),
        _ => "/system/vendor/quasar/libs".to_string(),
    };
    let mut child = Command::new(path)
        .arg("--stream")
        .env("LD_LIBRARY_PATH", ld_path)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .kill_on_drop(true).spawn().ok()?;
    let output = BufReader::new(child.stdout.take()?);
    Some(Worker { child, output, model, used: Instant::now() })
}

impl Stream {
    pub async fn start(data: &Path) -> Option<Self> {
        if !cfg!(bundled_rnnt) { return None; }
        let mut slot = IDLE_WORKER.try_lock().ok()?;
        let model = rnnt_models::installed()?;
        let worker = match slot.take() {
            Some(mut w) if w.model == model && w.used.elapsed() < IDLE => {
                if w.child.try_wait().ok()?.is_none() { w } else { spawn(data, model)? }
            }
            _ => spawn(data, model)?,
        };
        Some(Self { slot, worker, sent: 0 })
    }

    /// The caller retains the original recording for the normal conversation.
    /// Only write the newly captured suffix, in little endian sample frames.
    pub async fn push(&mut self, pcm: &[i16]) -> Option<()> {
        if pcm.len() > MAX_SAMPLES { return None; }
        let next = pcm.get(self.sent..)?;
        if next.is_empty() { return Some(()); }
        let mut packet = Vec::with_capacity(4 + next.len() * 2);
        packet.extend_from_slice(&(next.len() as u32).to_le_bytes());
        packet.extend(next.iter().flat_map(|v| v.to_le_bytes()));
        timeout(Duration::from_secs(3), self.worker.child.stdin.as_mut()?.write_all(&packet))
            .await.ok()?.ok()?;
        self.sent = pcm.len();
        Some(())
    }

    pub async fn finish(mut self) -> Option<String> {
        if self.sent == 0 { return None; }
        let mut line = String::new();
        timeout(Duration::from_secs(2), async {
            self.worker.child.stdin.as_mut()?.write_all(&0u32.to_le_bytes()).await.ok()?;
            (&mut self.worker.output).take(8192).read_line(&mut line).await.ok()?;
            line.ends_with('\n').then_some(())
        }).await.ok()??;
        self.worker.used = Instant::now();
        *self.slot = Some(self.worker);
        tokio::spawn(async {
            tokio::time::sleep(IDLE).await;
            if let Ok(mut slot) = IDLE_WORKER.try_lock()
                && slot.as_ref().is_some_and(|w| w.used.elapsed() >= IDLE) {
                slot.take();
            }
        });
        let result = line.trim();
        (!result.is_empty()).then(|| result.to_owned())
    }
}

pub async fn recognize(data: &Path, pcm: &[i16]) -> Option<String> {
    if pcm.is_empty() || pcm.len() > MAX_SAMPLES || !available() { return None; }
    let mut stream = Stream::start(data).await?;
    stream.push(pcm).await?;
    stream.finish().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_tflite_from_alternate_quasar_dirs() {
        assert_eq!(find_tflite_dir_with(|_| false), None);
        assert_eq!(
            find_tflite_dir_with(|p| p == Path::new("/system/vendor/quasar/lib/libtflite.so")),
            Some("/system/vendor/quasar/lib")
        );
        assert_eq!(
            find_tflite_dir_with(|p| {
                p == Path::new("/system/vendor/quasar/libs/libtflite.so")
                    || p == Path::new("/system/vendor/quasar/lib/libtflite.so")
            }),
            Some("/system/vendor/quasar/libs")
        );
    }
}
