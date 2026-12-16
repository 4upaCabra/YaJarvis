//! «Что услышала нейросеть»: звук разговора ровно в том виде, в каком он ушёл в облако
//! (после усиления, с тишиной вместо заглушённого эха). Хранится только в памяти, недолго.

use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

const RATE: usize = 16_000;
/// Одна запись (разговор) — не длиннее 90 с: старое начало отрезается.
const TAPE_MAX: usize = 90 * RATE;
/// Всего в памяти — не больше 3 минут звука (≈6 МБ).
const TOTAL_MAX: usize = 180 * RATE;
/// После последнего кусочка расшифровки слушаем ещё полсекунды: расшифровка отстаёт от звука.
const TAIL: u64 = RATE as u64 / 2;

/// Отрезок записи, относящийся к одной реплике журнала (позиции в отсчётах от начала записи).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    pub tape: u64,
    pub from: u64,
    pub to: u64,
}

struct Tape {
    id: u64,
    /// Сколько отсчётов уже отрезано с начала.
    base: u64,
    pcm: VecDeque<i16>,
}

impl Tape {
    fn end(&self) -> u64 {
        self.base + self.pcm.len() as u64
    }
}

#[derive(Default)]
pub struct Store {
    st: Mutex<St>,
}

#[derive(Default)]
struct St {
    tapes: VecDeque<Tape>,
    next: u64,
}

pub fn store() -> &'static Store {
    static STORE: OnceLock<Store> = OnceLock::new();
    STORE.get_or_init(Store::default)
}

impl Store {
    pub fn open(&self) -> u64 {
        let mut st = self.st.lock().unwrap();
        st.next += 1;
        let id = st.next;
        st.tapes.push_back(Tape { id, base: 0, pcm: VecDeque::new() });
        while st.tapes.len() > 8 {
            st.tapes.pop_front();
        }
        id
    }

    /// Дописать отправленный звук; возвращает позицию конца записи.
    pub fn push(&self, id: u64, pcm: &[i16]) -> u64 {
        let mut st = self.st.lock().unwrap();
        let Some(tape) = st.tapes.iter_mut().find(|t| t.id == id) else {
            return 0;
        };
        tape.pcm.extend(pcm.iter().copied());
        if tape.pcm.len() > TAPE_MAX {
            let extra = tape.pcm.len() - TAPE_MAX;
            tape.pcm.drain(..extra);
            tape.base += extra as u64;
        }
        let end = tape.end();
        // лишнее — из самых старых разговоров, текущий не трогаем
        let mut total: usize = st.tapes.iter().map(|t| t.pcm.len()).sum();
        while total > TOTAL_MAX && st.tapes.front().is_some_and(|t| t.id != id) {
            total -= st.tapes.pop_front().map_or(0, |t| t.pcm.len());
        }
        end
    }

    pub fn pos(&self, id: u64) -> u64 {
        self.st.lock().unwrap().tapes.iter().find(|t| t.id == id).map_or(0, Tape::end)
    }

    /// Звук отрезка (WAV, 16 кГц моно). None — запись уже вытеснена.
    pub fn wav(&self, clip: Clip) -> Option<Vec<u8>> {
        let st = self.st.lock().unwrap();
        let tape = st.tapes.iter().find(|t| t.id == clip.tape)?;
        if clip.to <= tape.base {
            return None; // реплика целиком отрезана из начала длинного разговора
        }
        let from = clip.from.max(tape.base);
        let to = (clip.to + TAIL).min(tape.end());
        if to <= from {
            return None;
        }
        let (a, b) = ((from - tape.base) as usize, (to - tape.base) as usize);
        let pcm: Vec<i16> = tape.pcm.range(a..b).copied().collect();
        Some(crate::classic_voice::wav(&pcm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_is_cut_from_what_was_sent_and_old_audio_is_evicted() {
        let s = Store::default();
        let a = s.open();
        assert_eq!(s.push(a, &[1; 1600]), 1600);
        s.push(a, &[2; 1600]);
        let wav = s.wav(Clip { tape: a, from: 1600, to: 2000 }).unwrap();
        // 400 отсчётов реплики + хвост, но не дальше конца записи
        assert_eq!(wav.len(), 44 + 1600 * 2);
        assert!(wav[44..].chunks(2).all(|c| i16::from_le_bytes([c[0], c[1]]) == 2));
        // длинный разговор: начало отрезано, позиции продолжают расти
        s.push(a, &vec![3; TAPE_MAX]);
        assert_eq!(s.pos(a), 3200 + TAPE_MAX as u64);
        assert!(s.wav(Clip { tape: a, from: 0, to: 100 }).is_none());
        // новые разговоры вытесняют старые, когда звука слишком много
        let b = s.open();
        s.push(b, &vec![4; TAPE_MAX]);
        let c = s.open();
        s.push(c, &vec![5; TAPE_MAX]);
        assert!(s.wav(Clip { tape: a, from: 3200, to: 4000 }).is_none());
        assert!(s.wav(Clip { tape: c, from: 0, to: 10 }).is_some());
        assert!(s.wav(Clip { tape: 999, from: 0, to: 10 }).is_none());
    }
}
