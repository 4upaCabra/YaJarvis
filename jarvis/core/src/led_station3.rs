//! Экран часов Станции 3 (Orion): матрица 21×12, по три байта на точку (#199).
//! Рисуем, только когда часы принадлежат Джарвису, то есть в режиме без Алисы.

use std::{
    fs::{self, File, OpenOptions},
    io::{Seek, Write},
    path::Path,
};

const W: usize = 21;
const H: usize = 12;
const DIGIT_H: usize = 9;
const TOP: usize = 1;
/// Левый край каждой цифры: четыре точки, пробел, четыре точки, двоеточие с пробелами по бокам.
const DIGITS: [usize; 4] = [0, 5, 12, 17];
const COLON: usize = 10;
type Mask = [[bool; W]; H];
type Pixels = [u8; W * H * 3];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Separator {
    Colon,
    Slash,
    None,
}

/// Точки экрана для времени или номера главы. `alarm` — точка справа вверху, если включён будильник.
fn picture(digits: &[[bool; 7]; 4], sep: Separator, alarm: bool) -> Mask {
    let mut out = [[false; W]; H];
    let mid = DIGIT_H / 2;
    for (left, seg) in DIGITS.into_iter().zip(digits) {
        // порядок отрезков: a сверху, дальше по часовой стрелке b c d e f, g посередине
        for (on, row) in [(seg[0], 0), (seg[6], mid), (seg[3], DIGIT_H - 1)] {
            if on {
                out[TOP + row][left..left + 4].fill(true);
            }
        }
        for (on, x, rows) in [
            (seg[1], left + 3, 0..=mid),
            (seg[2], left + 3, mid..=DIGIT_H - 1),
            (seg[4], left, mid..=DIGIT_H - 1),
            (seg[5], left, 0..=mid),
        ] {
            if on {
                rows.for_each(|y| out[TOP + y][x] = true);
            }
        }
    }
    match sep {
        Separator::Colon => {
            out[TOP + 2][COLON] = true;
            out[TOP + 6][COLON] = true;
        }
        Separator::Slash => {
            for (row, col) in [(1, 11), (2, 11), (3, 10), (4, 10), (5, 10), (6, 9), (7, 9)] {
                out[TOP + row][col] = true;
            }
        }
        Separator::None => {}
    }
    out[0][W - 1] = alarm;
    out
}

pub(super) struct Screen {
    file: File,
    shown: Option<Pixels>,
    writes: u32,
    pub(super) errors: u64,
}

impl Screen {
    pub(super) fn discover() -> Option<Self> {
        Self::open(crate::hardware::station_model().id, Path::new("/sys/class/graphics/fb1"), Path::new("/dev/fb1"))
    }

    pub(super) fn open(model: &str, sys: &Path, dev: &Path) -> Option<Self> {
        if model != "station3" {
            return None;
        }
        for (attr, expected) in [("name", "YNDX LED screen"), ("virtual_size", "21,12"), ("stride", "63")] {
            if fs::read_to_string(sys.join(attr)).ok()?.trim() != expected {
                return None;
            }
        }
        let file = OpenOptions::new().write(true).open(dev).ok()?;
        Some(Self { file, shown: None, writes: 0, errors: 0 })
    }

    fn write(&mut self, pixels: Pixels) {
        // Раз в минуту повторяем и тот же кадр: экран мог очистить кто-то ещё.
        self.writes = self.writes.wrapping_add(1);
        if self.shown == Some(pixels) && self.writes % 60 != 0 {
            return;
        }
        match self.file.rewind().and_then(|_| self.file.write_all(&pixels)) {
            Ok(()) => self.shown = Some(pixels),
            Err(_) => {
                self.shown = None;
                self.errors += 1;
            }
        }
    }

    pub(super) fn clock(&mut self, digits: &[[bool; 7]; 4], alarm: bool, level: u8) {
        self.render_mask(picture(digits, Separator::Colon, alarm), level);
    }

    pub(super) fn chapter(&mut self, current: u32, total: u32, alarm: bool, level: u8) {
        let (digits, has_sep) = crate::led_midi::chapter_digits_mask(current, total, true);
        let sep = if has_sep { Separator::Slash } else { Separator::None };
        self.render_mask(picture(&digits, sep, alarm), level);
    }

    fn render_mask(&mut self, mask: Mask, level: u8) {
        let mut pixels = [0; W * H * 3];
        for (rgb, on) in pixels.chunks_exact_mut(3).zip(mask.as_flattened()) {
            if *on {
                rgb.fill(level);
            }
        }
        self.write(pixels);
    }

    /// Часы снова рисует Алиса: её кадр не трогаем.
    pub(super) fn forget(&mut self) {
        self.shown = None;
    }

    pub(super) fn clear(&mut self) {
        if self.shown.is_some() {
            self.writes = 0;
            self.write([0; W * H * 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_time_across_the_whole_screen() {
        let rows: Vec<String> = picture(&super::super::clock_digits_mask(12, 34), Separator::Colon, true)
            .iter()
            .map(|r| r.iter().map(|on| if *on { '#' } else { '.' }).collect())
            .collect();
        assert_eq!(
            rows,
            [
                "....................#",
                "...#.####...####.#..#",
                "...#....#......#.#..#",
                "...#....#.#....#.#..#",
                "...#....#......#.#..#",
                "...#.####...####.####",
                "...#.#.........#....#",
                "...#.#....#....#....#",
                "...#.#.........#....#",
                "...#.####...####....#",
                ".....................",
                ".....................",
            ]
        );
    }

    #[test]
    fn draws_chapter_with_diagonal_slash() {
        let (digits, has_sep) = crate::led_midi::chapter_digits_mask(2, 16, true);
        assert!(has_sep);
        let mask = picture(&digits, Separator::Slash, false);
        assert!(mask[TOP + 1][11]);
        assert!(mask[TOP + 4][10]);
        assert!(mask[TOP + 7][9]);
        // Первый разряд пустой, двоеточие не нарисовано.
        assert!(!mask[TOP][0]);
        assert!(!mask[TOP + 2][COLON]);
    }

    #[test]
    fn validates_the_screen_and_writes_whole_frames() {
        let dir = std::env::temp_dir().join(format!("station3-{}", crate::settings::rand_hex(6)));
        fs::create_dir_all(&dir).unwrap();
        let fb = dir.join("fb1");
        fs::write(&fb, [9; W * H * 3]).unwrap();
        for (attr, value) in [("name", "YNDX LED screen\n"), ("virtual_size", "21,12\n"), ("stride", "84\n")] {
            fs::write(dir.join(attr), value).unwrap();
        }
        assert!(Screen::open("station3", &dir, &fb).is_none());
        fs::write(dir.join("stride"), "63\n").unwrap();
        assert!(Screen::open("station2", &dir, &fb).is_none());
        let mut screen = Screen::open("station3", &dir, &fb).unwrap();
        screen.clock(&super::super::clock_digits_mask(0, 0), false, 40);
        let shown = fs::read(&fb).unwrap();
        assert_eq!(shown.len(), W * H * 3);
        assert_eq!(shown[..W * 3], [0; W * 3]);
        assert_eq!(shown[W * 3..W * 3 + 15], [40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 0, 0, 0]);
        // после Алисы её кадр остаётся на месте
        fs::write(&fb, [7; W * H * 3]).unwrap();
        screen.forget();
        screen.clear();
        assert_eq!(fs::read(&fb).unwrap(), [7; W * H * 3]);
        screen.clock(&super::super::clock_digits_mask(0, 0), false, 40);
        screen.clear();
        assert_eq!(fs::read(&fb).unwrap(), [0; W * H * 3]);
        assert_eq!(screen.errors, 0);
        drop(screen);
        fs::remove_dir_all(dir).unwrap();
    }
}
