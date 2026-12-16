// Готовые анимации дисплея Миди. Каждая — обычные кадры редактора (30 кадров/с, 45 сегментов 0..100),
// их можно сразу проиграть, поправить руками или сохранить под событие.

export const FPS = 30;
const LETTERS = "abcdefg";
const DIGIT_X = [12.5, 30, 65, 82.5];
const DOT_X = [12.5, 30, 47.5, 65, 82.5];
const OFFSETS = { a: [0, 19], b: [6.1, 34.5], c: [6.1, 65.5], d: [0, 81], e: [-6.1, 65.5], f: [-6.1, 34.5], g: [0, 50] };

// Порядок сегментов совпадает с кадром ядра: a1..g1, …, a4..g4, h1 h2 l1 l2 m1 m2, p1..p5, q1..q5, deg.
export const POS = [
  ...DIGIT_X.flatMap((x) => [...LETTERS].map((l) => [x + OFFSETS[l][0], OFFSETS[l][1]])),
  [41.3, 19], [53.7, 19], [41.3, 81], [53.7, 81], [41.3, 50], [53.7, 50],
  ...DOT_X.map((x) => [x, 34.5]),
  ...DOT_X.map((x) => [x, 65.5]),
  [94.2, 14],
];
const COUNT = POS.length;
const seg = (name) => {
  const extra = { h1: 28, h2: 29, l1: 30, l2: 31, m1: 32, m2: 33, deg: 44 };
  if (name in extra) return extra[name];
  if (name[0] === "p") return 33 + Number(name[1]);
  if (name[0] === "q") return 38 + Number(name[1]);
  return (Number(name[1]) - 1) * 7 + LETTERS.indexOf(name[0]);
};
const DIGITS = ["abcdef", "bc", "abdeg", "abcdg", "bcfg", "acdfg", "acdefg", "abc", "abcdefg", "abcdfg"];
const clamp = (v) => Math.max(0, Math.min(100, Math.round(v)));
const frames = (count, fn) => Array.from({ length: count }, (_, i) => Array.from({ length: COUNT }, (_, s) => clamp(fn(i, s))));
const rng = (seed) => () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
const digitSegs = (pos, digit) => [...DIGITS[digit]].map((l) => seg(l + (pos + 1)));
const isDigit = (s) => s < 28;

// Обход внешнего контура всех четырёх цифр — для «загрузки».
const LOOP = ["a1", "a2", "h1", "h2", "a3", "a4", "b4", "c4", "d4", "d3", "l2", "l1", "d2", "d1", "e1", "f1"].map(seg);

function spinner() {
  const steps = LOOP.length * 2;
  return frames(steps, (i, s) => {
    const k = LOOP.indexOf(s);
    if (k < 0) return 0;
    const head = i / 2;
    const behind = (head - k + LOOP.length) % LOOP.length;
    return behind < 6 ? 100 * (1 - behind / 6) ** 1.6 : 0;
  });
}

function wave() {
  return frames(45, (i, s) => 50 + 50 * Math.sin(2 * Math.PI * (POS[s][0] / 100 - i / 45)));
}

function scanner() {
  return frames(60, (i, s) => {
    const t = i / 60;
    const x = (1 - Math.abs(t * 2 - 1)) * 100;
    return 100 * Math.exp(-(((POS[s][0] - x) / 9) ** 2));
  });
}

function breathe() {
  return frames(90, (i, s) => (isDigit(s) || s === seg("p3") || s === seg("q3") ? 8 + 92 * (0.5 - 0.5 * Math.cos(2 * Math.PI * i / 90)) ** 1.5 : 0));
}

function heart() {
  return frames(36, (i) => {
    const beat = (t, at) => Math.exp(-(((t - at) / 1.6) ** 2));
    return 8 + 92 * Math.max(beat(i, 3), 0.7 * beat(i, 10));
  });
}

function rain() {
  const order = [["a"], ["b", "f"], ["g"], ["c", "e"], ["d"]];
  const random = rng(7);
  const starts = [0, 1, 2, 3].map(() => [0, 1, 2].map(() => Math.floor(random() * 60)));
  return frames(60, (i, s) => {
    if (!isDigit(s)) return 0;
    const digit = Math.floor(s / 7), letter = LETTERS[s % 7];
    const row = order.findIndex((r) => r.includes(letter));
    let v = 0;
    for (const start of starts[digit]) {
      const t = (i - start + 60) % 60;
      const head = t / 3;
      const behind = head - row;
      if (behind >= 0 && behind < 2.5) v = Math.max(v, 100 * (1 - behind / 2.5));
    }
    return v;
  });
}

function fill() {
  return frames(75, (i, s) => {
    const t = i / 60;
    const edge = Math.min(1, t) * 108 - 4;
    if (i >= 60) return (1 - (i - 60) / 15) * 100;
    return POS[s][0] < edge ? 100 : POS[s][0] < edge + 4 ? 40 : 0;
  });
}

function sparks() {
  const random = rng(42);
  const level = Array(COUNT).fill(0);
  return Array.from({ length: 60 }, () => {
    for (let s = 0; s < COUNT; s += 1) {
      level[s] *= 0.72;
      if (random() < 0.05) level[s] = 70 + random() * 30;
    }
    return level.map(clamp);
  });
}

function countdown() {
  const out = [];
  for (const digit of [3, 2, 1]) {
    const on = new Set([1, 2].flatMap((pos) => digitSegs(pos, digit)));
    for (let i = 0; i < 24; i += 1) {
      const k = i < 4 ? i / 4 : i < 16 ? 1 : 1 - (i - 16) / 8;
      out.push(Array.from({ length: COUNT }, (_, s) => clamp(on.has(s) ? 100 * k : 0)));
    }
  }
  const all = new Set([0, 1, 2, 3].flatMap((pos) => digitSegs(pos, 8)).concat([seg("p3"), seg("q3")]));
  for (let i = 0; i < 24; i += 1) out.push(Array.from({ length: COUNT }, (_, s) => clamp(all.has(s) ? 100 * (1 - i / 24) ** 2 : 0)));
  return out;
}

function flash() {
  return frames(30, (i, s) => (isDigit(s) || s >= 28 ? 100 * (1 - i / 30) ** 2.2 : 0));
}

function orbit() {
  // огонёк обходит каждую цифру по кругу, соседние цифры — со сдвигом
  const ring = ["a", "b", "c", "d", "e", "f"];
  return frames(36, (i, s) => {
    if (!isDigit(s)) return 0;
    const digit = Math.floor(s / 7), letter = LETTERS[s % 7];
    const k = ring.indexOf(letter);
    if (k < 0) return 0;
    const head = (i / 6 + digit * 1.5) % 6;
    const behind = (head - k + 6) % 6;
    return behind < 2.5 ? 100 * (1 - behind / 2.5) : 0;
  });
}

export const PRESETS = [
  { id: "spinner", name: "Загрузка", repeat: true, make: spinner },
  { id: "orbit", name: "Орбиты", repeat: true, make: orbit },
  { id: "wave", name: "Волна", repeat: true, make: wave },
  { id: "scanner", name: "Сканер", repeat: true, make: scanner },
  { id: "breathe", name: "Дыхание", repeat: true, make: breathe },
  { id: "heart", name: "Сердце", repeat: true, make: heart },
  { id: "rain", name: "Дождь", repeat: true, make: rain },
  { id: "sparks", name: "Искры", repeat: true, make: sparks },
  { id: "fill", name: "Заполнение", repeat: false, make: fill },
  { id: "countdown", name: "Отсчёт 3-2-1", repeat: false, make: countdown },
  { id: "flash", name: "Вспышка", repeat: false, make: flash },
];
