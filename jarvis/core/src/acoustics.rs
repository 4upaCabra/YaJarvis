//! Near-field room compensation for Jarvis music. Never boost a null.
use crate::{
    mp3_stream::{mini1_helper, output_command},
    web::{App, bad, reply},
};
use axum::{extract::State, http::StatusCode, response::Response};
use std::{process::Stdio, time::Duration};
use tokio::io::AsyncWriteExt;
pub const BANDS: [f32; 5] = [100., 200., 400., 800., 1600.];
static MEASURING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn probe(rate: usize) -> Vec<i16> {
    let n = rate * 3 / 2;
    (0..n)
        .map(|i| {
            let envelope = (i.min(n - i) as f32 / (rate as f32 * 0.08)).min(1.0);
            let x = std::f32::consts::TAU * i as f32 / rate as f32;
            // Three nearby tones in each band reduce the influence of narrow nulls.
            let mut sample = 0.;
            for (k, f) in BANDS.into_iter().enumerate() {
                for (j, delta) in [-10., 0., 10.].into_iter().enumerate() {
                    let idx = (k * 3 + j) as f32;
                    sample += (x * (f + delta) + 0.37 * idx * idx).sin();
                }
            }
            (sample * envelope * 340.) as i16
        })
        .collect()
}
fn levels(pcm: &[i16]) -> [f64; 5] {
    BANDS.map(|f| {
        let mut amps = [-10., 0., 10.].map(|d| {
            let c = 2. * (std::f64::consts::TAU * (f as f64 + d) / 16000.).cos();
            let (mut a, mut b) = (0., 0.);
            for &v in pcm {
                (a, b) = (v as f64 + c * a - b, a);
            }
            (a * a + b * b - c * a * b).max(0.).sqrt() / pcm.len().max(1) as f64
        });
        amps.sort_by(f64::total_cmp);
        amps[1]
    })
}
fn estimate(noise: &[i16], pcm: &[i16]) -> Result<[i64; 5], &'static str> {
    if pcm.len() < 16000 || pcm.iter().filter(|v| v.unsigned_abs() > 32000).count() > 8 {
        return Err("Не удалось измерить звук. Попробуйте уменьшить громкость.");
    }
    let floor = levels(noise);
    let mut windows: Vec<_> = pcm.chunks_exact(3200).map(levels).collect();
    windows.sort_by(|a, b| b.iter().sum::<f64>().total_cmp(&a.iter().sum()));
    let mut result = [0.; 5];
    for i in 0..5 {
        let mut a = [windows[0][i], windows[1][i], windows[2][i], windows[3][i]];
        a.sort_by(f64::total_cmp);
        if a[1] < floor[i].max(1.) * 3.0 || a[3] > a[1] * 2.2 {
            return Err("Слишком тихо или шумно. Закройте окна и повторите при средней громкости.");
        }
        result[i] = 20. * a[1].log10();
    }
    let mut sorted = result;
    sorted.sort_by(f64::total_cmp);
    let median = sorted[2];
    Ok(result.map(|v| (-(v - median - 2.) * 0.65).round().clamp(-6., 0.) as i64))
}

pub async fn measure(State(app): State<App>) -> Response {
    let Ok(_lock) = MEASURING.try_lock() else {
        return bad("Измерение уже идёт");
    };
    let e = &app.engine;
    let busy = || {
        e.talking()
            || e.player.playing()
            || e.music_playing()
            || e.timers.is_ringing()
            || e.is_alarm_streaming()
            || e.is_alarm_previewing()
            || crate::multiroom::receiving()
    };
    if busy() {
        return bad("Остановите музыку и дождитесь тишины");
    }
    if e.mic.is_muted() {
        return bad("Включите микрофон для измерения");
    }
    let start = e.raw_mic.count();
    tokio::time::sleep(Duration::from_millis(480)).await;
    if e.raw_mic.count().saturating_sub(start) < 6400 {
        let msg = if app.store.with(|s| s.standalone_no_alice) {
            "Нет прямого сигнала микрофона. На этой колонке доступна ручная настройка."
        } else {
            "Нет прямого сигнала микрофона. Если вы только что обновились, перезагрузите колонку — или настройте эквалайзер вручную."
        };
        return bad(msg);
    }
    let noise = e.raw_mic.recent(6400);
    if busy() || e.mic.is_muted() {
        return bad("Измерение прервано");
    }
    let helper = mini1_helper(&app.data_dir);
    let channels = if helper.is_some() { 1 } else { 2 };
    let bytes: Vec<u8> = probe(48000)
        .into_iter()
        .flat_map(|x| std::iter::repeat_n(x.to_le_bytes(), channels).flatten())
        .collect();
    let Ok(mut child) = output_command(helper.as_deref())
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    else {
        return bad("Не удалось запустить тестовый звук");
    };
    let cursor = e.raw_mic.count();
    let play = async {
        let mut pipe = child.stdin.take()?;
        pipe.write_all(&bytes).await.ok()?;
        drop(pipe);
        child.wait().await.ok()?.success().then_some(())
    };
    let guard = async {
        while !busy() && !e.mic.is_muted() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::select! {
        _=guard=>return bad("Измерение прервано"),
        result=tokio::time::timeout(Duration::from_secs(4),play)=>if !matches!(result,Ok(Some(()))){return bad("Не удалось воспроизвести сигнал")},
    }
    let n = e.raw_mic.count().saturating_sub(cursor).min(48000);
    match estimate(&noise, &e.raw_mic.recent(n as usize)) {
        Ok(eq) => reply(StatusCode::OK, serde_json::json!({"eq":eq})),
        Err(msg) => bad(msg),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_loud_and_unusable_rooms() {
        let noise = vec![0; 6400];
        let mut x = probe(16000);
        assert_eq!(estimate(&noise, &x), Ok([0; 5]));
        for (i, s) in x.iter_mut().enumerate() {
            for f in [190., 200., 210.] {
                *s += (1800. * (std::f32::consts::TAU * i as f32 * f / 16000.).sin()) as i16;
            }
        }
        let eq = estimate(&noise, &x).unwrap();
        assert!(eq[1] <= -4 && eq.iter().all(|v| (-6..=0).contains(v)));
        assert!(estimate(&noise, &vec![0; 32000]).is_err());
        assert!(estimate(&noise, &vec![32767; 32000]).is_err());
    }
}
