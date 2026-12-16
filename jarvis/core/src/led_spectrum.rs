//! Режим кольца «Как у Алисы»: пресеты `spectrogramAnimation` из quasar.cfg штатной прошивки
//! (ball, disco, polar, blink), повторённые по их параметрам: палитра оттенков по 15 с,
//! скорость и размер от энергии музыки, зеркальные полосы.

use crate::led_midi::{LOGO, RING, Rgb, ring_gap, vivid};
use crate::music_meter::{BANDS, Sound};
use crate::settings::AliceSpectrum;

/// Палитра пресетов Алисы (`colorPoints`): оттенок держится 15 с и плавно переходит в следующий.
const PALETTE: [f64; 16] = [290.0, 340.0, 20.0, 355.0, 290.0, 250.0, 180.0, 250.0, 290.0, 340.0, 20.0, 48.0, 115.0, 180.0, 250.0, 290.0];
const COLOR_HOLD: f64 = 15.0;

fn scale(c: Rgb, k: f64) -> Rgb {
    c.map(|v| v * k.clamp(0.0, 1.0))
}

fn add(a: Rgb, b: Rgb) -> Rgb {
    std::array::from_fn(|i| (a[i] + b[i]).min(1.0))
}

/// Ближайший путь между оттенками по кругу.
fn hue_mix(a: f64, b: f64, t: f64) -> f64 {
    let d = (b - a + 540.0).rem_euclid(360.0) - 180.0;
    a + d * t
}

/// Медленный «контроллер» Алисы: быстро растёт, медленно спадает.
fn follow(cur: &mut f64, target: f64, dt: f64, up: f64, down: f64) {
    let tau = if target > *cur { up } else { down };
    *cur += (target - *cur) * (1.0 - (-dt / tau).exp());
}

pub struct Spectrum {
    clock: f64,
    palette_from: f64,
    /// Положение главного пятна/сегментов на кольце (в пикселях) и направление.
    pos: f64,
    dir: f64,
    passed: f64,
    speed: f64,
    size: f64,
    /// Сегменты диско: (сдвиг от главного, длина).
    segments: [(f64, f64); 3],
    /// Яркость полос (сияние и вспышки) со сглаживанием.
    bands: [f64; BANDS],
    center: f64,
    seed: u32,
}

impl Default for Spectrum {
    fn default() -> Self {
        Self {
            clock: 0.0,
            palette_from: 0.0,
            pos: 0.0,
            dir: 1.0,
            passed: 0.0,
            speed: 0.0,
            size: 0.0,
            segments: [(0.0, 4.0), (8.0, 4.5), (16.0, 5.0)],
            bands: [0.0; BANDS],
            center: 0.0,
            seed: 0x1234_5678,
        }
    }
}

impl Spectrum {
    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        f64::from(self.seed) / f64::from(u32::MAX)
    }

    /// Текущий оттенок палитры; `offset` — сдвиг на сколько точек палитры вперёд.
    fn hue(&self, offset: f64) -> f64 {
        let t = (self.clock + self.palette_from) / COLOR_HOLD + offset;
        let i = t.floor().rem_euclid(PALETTE.len() as f64) as usize;
        let frac = t - t.floor();
        // держим цвет, переход — последние 2,5 с (repickColorPeriod)
        let blend = ((frac * COLOR_HOLD - (COLOR_HOLD - 2.5)) / 2.5).clamp(0.0, 1.0);
        hue_mix(PALETTE[i], PALETTE[(i + 1) % PALETTE.len()], blend)
    }

    /// Кадр кольца и кнопки. Линейная яркость 0..1.
    pub fn frame(&mut self, preset: AliceSpectrum, sound: &Sound) -> ([Rgb; RING], [Rgb; LOGO]) {
        let dt = sound.dt.clamp(0.0, 0.1);
        if self.clock == 0.0 {
            // randomStart: каждый раз с нового места палитры
            self.palette_from = self.random() * PALETTE.len() as f64 * COLOR_HOLD;
        }
        self.clock += dt;
        let bass = sound.bands[..3].iter().sum::<f64>() / 3.0;
        for (b, &v) in self.bands.iter_mut().zip(&sound.bands) {
            follow(b, v, dt, 0.04, 0.22);
        }
        let ring = match preset {
            AliceSpectrum::Ball => self.ball(sound, bass, dt),
            AliceSpectrum::Disco => self.disco(sound, bass, dt),
            AliceSpectrum::Polar => self.polar(sound, dt),
            AliceSpectrum::Blink => self.blink(dt),
        };
        let logo_color = vivid(self.hue(0.0));
        let logo = std::array::from_fn(|_| scale(logo_color, 0.15 + 0.85 * sound.kick.max(bass * 0.6)));
        (ring, logo)
    }

    /// «ball»: одно пятно (треть кольца) бежит по кругу, быстрее и шире на громкой музыке.
    fn ball(&mut self, sound: &Sound, bass: f64, dt: f64) -> [Rgb; RING] {
        follow(&mut self.speed, 0.25 + 0.9 * (0.5 * sound.loud + 0.5 * bass) + 0.8 * sound.kick, dt, 0.08, 0.6);
        follow(&mut self.size, 0.4 + 0.6 * sound.loud.max(bass), dt, 0.05, 0.4);
        let step = self.speed * RING as f64 * 0.35 * dt;
        self.pos = (self.pos + self.dir * step).rem_euclid(RING as f64);
        self.passed += step;
        // разворот на сильной доле, пробежав хотя бы полкруга (minPassedDistance)
        if sound.beat && self.passed > RING as f64 * 0.5 && self.random() < 0.35 {
            self.dir = -self.dir;
            self.passed = 0.0;
        }
        let half = RING as f64 * (0.1 + 0.08 * self.size); // circlePart 0.3 → до ~7 точек
        let core = half * 0.3; // brightCirclePart
        let color = vivid(self.hue(0.0));
        let light = 0.35 + 0.65 * self.size;
        std::array::from_fn(|i| {
            let d = ring_gap(i as f64, self.pos);
            let k = if d <= core { 1.0 } else if d >= half { 0.0 } else { 1.0 - (d - core) / (half - core) };
            scale(color, light * k * k)
        })
    }

    /// «disco»: три отрезка по 4–5 точек крутятся по кругу, на ударах — рывок вперёд.
    fn disco(&mut self, sound: &Sound, bass: f64, dt: f64) -> [Rgb; RING] {
        follow(&mut self.speed, 0.05 + 1.2 * bass + 0.6 * sound.loud, dt, 0.15, 0.5);
        let mut step = self.speed * RING as f64 * 0.3 * dt;
        if sound.beat && self.random() < 0.5 {
            // резкая смена угла (min/maxAngleChange)
            step += RING as f64 * (0.25 + 0.2 * self.random());
        }
        self.pos = (self.pos + step).rem_euclid(RING as f64);
        for s in &mut self.segments {
            let want = 4.0 + sound.loud;
            follow(&mut s.1, want, dt, 0.3, 0.6);
        }
        let light = 0.25 + 0.75 * sound.loud.max(sound.kick);
        let mut px = [[0.0; 3]; RING];
        for (n, &(shift, len)) in self.segments.iter().enumerate() {
            let color = vivid(self.hue(n as f64 * 0.33));
            let start = self.pos + shift;
            for (i, p) in px.iter_mut().enumerate() {
                let d = (i as f64 - start).rem_euclid(RING as f64);
                if d < len {
                    // градиент вдоль отрезка (gradientDegree 1.5)
                    let k = (1.0 - d / len).powf(1.5);
                    *p = add(*p, scale(color, light * (0.3 + 0.7 * k)));
                }
            }
        }
        px
    }

    /// «polar»: мягкий фон по всему кругу и яркие полосы частот в трёх местах, центр медленно плывёт.
    fn polar(&mut self, sound: &Sound, dt: f64) -> [Rgb; RING] {
        self.center = (self.center + dt * RING as f64 / 30.0).rem_euclid(RING as f64);
        let bg = vivid(self.hue(0.0));
        let fg = vivid(self.hue(0.5));
        // пять полос, каждая в трёх точках круга (points из пресета)
        const POINTS: [[f64; 3]; 5] = [[0.0, 8.0, 16.0], [0.0, 8.0, 16.0], [2.0, 9.0, 18.0], [2.0, 9.0, 18.0], [6.0, 15.0, 22.0]];
        let groups: [f64; 5] = std::array::from_fn(|g| {
            let from = g * BANDS / 5;
            let to = ((g + 1) * BANDS / 5).max(from + 1);
            self.bands[from..to].iter().sum::<f64>() / (to - from) as f64
        });
        let wave = |i: usize, t: f64| 0.5 + 0.5 * ((i as f64 / RING as f64) * std::f64::consts::TAU * 2.0 + t).sin();
        std::array::from_fn(|i| {
            let mut p = scale(bg, 0.12 + 0.18 * wave(i, self.clock * 0.7) * sound.loud.max(0.3));
            for (g, points) in POINTS.iter().enumerate() {
                for &pt in points {
                    let d = ring_gap(i as f64, pt + self.center);
                    if d < 2.5 {
                        let k = (1.0 - d / 2.5).powf(1.5);
                        p = add(p, scale(fg, groups[g] * k));
                    }
                }
            }
            p
        })
    }

    /// «blink»: полосы частот зеркально по двум половинам кольца, бас сверху, вспыхивают и гаснут.
    fn blink(&mut self, dt: f64) -> [Rgb; RING] {
        self.center = (self.center + dt * 3.0 / 4.0).rem_euclid(RING as f64); // movingSpeed 3
        let half = RING / 2;
        std::array::from_fn(|i| {
            let k = ((i as f64 - self.center).rem_euclid(RING as f64)) as usize % RING;
            let along = if k < half { k } else { RING - 1 - k };
            let band = (along * BANDS / half).min(BANDS - 1);
            let v = self.bands[band];
            let color = vivid(self.hue(along as f64 / half as f64 * 0.4));
            scale(color, if v < 0.12 { 0.0 } else { v.powf(1.3) })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(loud: f64, beat: bool) -> Sound {
        Sound {
            bands: [loud; BANDS],
            peaks: [loud; BANDS],
            kick: if beat { 1.0 } else { 0.0 },
            hats: 0.0,
            loud,
            tone: 0.5,
            beat,
            dt: 1.0 / 30.0,
        }
    }

    fn lit(px: &[Rgb; RING]) -> usize {
        px.iter().filter(|p| p.iter().any(|&v| v > 0.05)).count()
    }

    #[test]
    fn ball_is_one_moving_spot_with_dark_ring_around() {
        let mut s = Spectrum::default();
        let mut first = None;
        let mut px = [[0.0; 3]; RING];
        for n in 0..90 {
            px = s.frame(AliceSpectrum::Ball, &sound(0.7, n % 15 == 0)).0;
            first.get_or_insert(s.pos);
        }
        let on = lit(&px);
        assert!((3..=12).contains(&on), "пятно, а не всё кольцо: {on}");
        assert!(ring_gap(s.pos, first.unwrap()) > 0.5, "пятно двигается");
    }

    #[test]
    fn disco_has_segments_and_blink_follows_bands() {
        let mut s = Spectrum::default();
        let mut px = [[0.0; 3]; RING];
        for _ in 0..30 {
            px = s.frame(AliceSpectrum::Disco, &sound(0.6, false)).0;
        }
        assert!((8..RING).contains(&lit(&px)), "три отрезка с промежутками: {}", lit(&px));
        let mut s = Spectrum::default();
        for _ in 0..30 {
            px = s.frame(AliceSpectrum::Blink, &sound(0.0, false)).0;
        }
        assert_eq!(lit(&px), 0, "тишина — тёмное кольцо");
        for _ in 0..30 {
            px = s.frame(AliceSpectrum::Blink, &sound(0.8, false)).0;
        }
        assert!(lit(&px) > RING / 2);
        let mut s = Spectrum::default();
        for _ in 0..30 {
            px = s.frame(AliceSpectrum::Polar, &sound(0.8, false)).0;
        }
        assert!(lit(&px) > 0);
    }

    #[test]
    fn palette_changes_slowly() {
        let s = Spectrum { clock: 1.0, ..Spectrum::default() };
        let a = s.hue(0.0);
        let s2 = Spectrum { clock: 2.0, ..Spectrum::default() };
        assert!((a - s2.hue(0.0)).abs() < 1e-9, "в пределах 15 с цвет держится");
    }
}
