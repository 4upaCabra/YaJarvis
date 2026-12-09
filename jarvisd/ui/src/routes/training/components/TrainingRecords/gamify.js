const STORAGE_KEY = "jarvis:training:gamify:v1";

export const RANKS = [
  { level: 1, minXp: 0, title: "Слушатель" },
  { level: 2, minXp: 150, title: "Разметчик" },
  { level: 3, minXp: 450, title: "Акустик" },
  { level: 4, minXp: 1000, title: "Охотник за окликом" },
  { level: 5, minXp: 2200, title: "Тюнер Джарвиса" },
  { level: 6, minXp: 4500, title: "Мастер слуха" },
  { level: 7, minXp: 9000, title: "Архитектор голоса" },
  { level: 8, minXp: 18000, title: "Легенда Джарвиса" },
];

export const DAILY_GOALS = [25, 50, 100, 200, 350, 500, 750, 1000];

export const BADGES = [
  { id: "first_10", title: "Разминка", hint: "Разобрать 10 записей" },
  { id: "combo_15", title: "В потоке", hint: "Серия из 15 ответов подряд" },
  { id: "combo_50", title: "Машина разметки", hint: "Серия из 50 ответов подряд" },
  { id: "speed_20", title: "Спидраннер", hint: "Темп от 20 записей в минуту" },
  { id: "daily_goal", title: "Цель дня", hint: "Выполнить дневную мини-цель" },
  { id: "centurion", title: "Сотня", hint: "100 проверенных записей всего" },
  { id: "five_hundred", title: "Пятисотник", hint: "500 проверенных записей всего" },
  { id: "inbox_zero", title: "Чистая очередь", hint: "Разобрать очередь до нуля" },
];

export function localTodayKey(now = Date.now()) {
  const d = new Date(now);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export function streakMultiplier(streak) {
  if (streak >= 50) return 3;
  if (streak >= 25) return 2.5;
  if (streak >= 10) return 2;
  if (streak >= 5) return 1.5;
  return 1;
}

export function nextDailyGoalFor(count) {
  for (const goal of DAILY_GOALS) {
    if (count < goal) return goal;
  }
  return DAILY_GOALS[DAILY_GOALS.length - 1] + 250 * (Math.floor((count - 1000) / 250) + 1);
}

export function rankForXp(xp) {
  let idx = 0;
  for (let i = 0; i < RANKS.length; i++) {
    if (xp >= RANKS[i].minXp) idx = i;
  }
  const current = RANKS[idx];
  const next = RANKS[idx + 1] || null;
  const span = next ? next.minXp - current.minXp : 1;
  const progressPct = next
    ? Math.max(0, Math.min(100, Math.round(((xp - current.minXp) / span) * 100)))
    : 100;
  return {
    ...current,
    nextTitle: next?.title || "",
    nextXp: next?.minXp ?? current.minXp,
    progressPct,
  };
}

function defaultState(now = Date.now()) {
  return {
    totalReviewed: 0,
    xp: 0,
    bestStreak: 0,
    todayDate: localTodayKey(now),
    todayCount: 0,
    dailyGoal: DAILY_GOALS[0],
    soundEnabled: true,
    unlockedBadges: [],
  };
}

export function loadGamifyState(now = Date.now()) {
  const today = localTodayKey(now);
  const fallback = defaultState(now);
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw);
    const sameDay = parsed?.todayDate === today;
    const todayCount = sameDay ? Math.max(0, Number(parsed.todayCount) || 0) : 0;
    const dailyGoal = sameDay
      ? Math.max(nextDailyGoalFor(todayCount), Number(parsed.dailyGoal) || DAILY_GOALS[0])
      : DAILY_GOALS[0];
    return {
      totalReviewed: Math.max(0, Number(parsed?.totalReviewed) || 0),
      xp: Math.max(0, Number(parsed?.xp) || 0),
      bestStreak: Math.max(0, Number(parsed?.bestStreak) || 0),
      todayDate: today,
      todayCount,
      dailyGoal,
      soundEnabled: parsed?.soundEnabled !== false,
      unlockedBadges: Array.isArray(parsed?.unlockedBadges)
        ? parsed.unlockedBadges.filter((id) => BADGES.some((b) => b.id === id))
        : [],
    };
  } catch {
    return fallback;
  }
}

export function saveGamifyState(state) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {
    // ignore storage quota or privacy mode errors
  }
}

export function createSessionTracker() {
  return {
    streak: 0,
    sessionCount: 0,
    sessionXp: 0,
    timestamps: [],
    creditedKeys: new Set(),
  };
}

export function calcSpeedPerMin(timestamps, now = Date.now()) {
  if (!Array.isArray(timestamps) || timestamps.length < 2) return 0;
  const recent = timestamps.filter((t) => now - t <= 90_000);
  const list = recent.length >= 2 ? recent : timestamps.slice(-4);
  if (list.length < 2) return 0;
  let activeMs = 0;
  let intervals = 0;
  for (let i = 1; i < list.length; i++) {
    const dt = list[i] - list[i - 1];
    if (dt > 0 && dt <= 45_000) {
      activeMs += dt;
      intervals++;
    }
  }
  if (!intervals || activeMs < 600) return 0;
  const perMin = Math.round((intervals * 60_000) / activeMs);
  return Math.max(1, Math.min(240, perMin));
}

export function formatEtaRu(remaining, speedPerMin) {
  if (!remaining) return "";
  if (!speedPerMin || speedPerMin < 2) return "";
  const mins = remaining / speedPerMin;
  if (mins < 1) return `~${Math.max(5, Math.round(mins * 60))} с`;
  if (mins < 60) return `~${Math.round(mins)} мин`;
  const h = Math.floor(mins / 60);
  const m = Math.round(mins % 60);
  return m ? `~${h} ч ${m} мин` : `~${h} ч`;
}

export function buildHudSnapshot(state, session, remaining = 0, now = Date.now()) {
  const rank = rankForXp(state.xp);
  const speedPerMin = calcSpeedPerMin(session.timestamps, now);
  return {
    ...state,
    streak: session.streak,
    multiplier: streakMultiplier(session.streak),
    sessionCount: session.sessionCount,
    sessionXp: session.sessionXp,
    speedPerMin,
    etaLabel: formatEtaRu(remaining, speedPerMin),
    rank,
  };
}

export function applyReviewAnswer(state, session, { clipKey, action, remainingAfter = 0, now = Date.now() }) {
  const today = localTodayKey(now);
  let nextState = state.todayDate === today
    ? { ...state, unlockedBadges: [...state.unlockedBadges] }
    : { ...state, todayDate: today, todayCount: 0, dailyGoal: DAILY_GOALS[0], unlockedBadges: [...state.unlockedBadges] };

  if (action === "skip") {
    session.streak = 0;
    return {
      state: nextState,
      xpGained: 0,
      streak: 0,
      multiplier: 1,
      rankedUp: false,
      newRank: null,
      goalHit: false,
      milestone: false,
      newBadges: [],
      done: remainingAfter === 0,
      speedPerMin: calcSpeedPerMin(session.timestamps, now),
    };
  }

  const alreadyCredited = Boolean(clipKey) && session.creditedKeys.has(clipKey);
  if (alreadyCredited) {
    return {
      state: nextState,
      xpGained: 0,
      streak: session.streak,
      multiplier: streakMultiplier(session.streak),
      rankedUp: false,
      newRank: null,
      goalHit: false,
      milestone: false,
      newBadges: [],
      done: remainingAfter === 0,
      speedPerMin: calcSpeedPerMin(session.timestamps, now),
    };
  }

  if (clipKey) session.creditedKeys.add(clipKey);
  session.streak += 1;
  session.sessionCount += 1;
  session.timestamps.push(now);
  if (session.timestamps.length > 15) {
    session.timestamps.splice(0, session.timestamps.length - 15);
  }

  const mult = streakMultiplier(session.streak);
  const baseXp = action === "delete" ? 5 : 10;
  const xpGained = Math.round(baseXp * mult);
  const prevRank = rankForXp(nextState.xp);

  nextState.xp += xpGained;
  nextState.totalReviewed += 1;
  nextState.todayCount += 1;
  if (session.streak > nextState.bestStreak) {
    nextState.bestStreak = session.streak;
  }
  session.sessionXp += xpGained;

  let goalHit = false;
  if (nextState.todayCount >= nextState.dailyGoal) {
    goalHit = true;
    nextState.xp += 25;
    session.sessionXp += 25;
    nextState.dailyGoal = nextDailyGoalFor(nextState.todayCount);
  }

  const nextRank = rankForXp(nextState.xp);
  const rankedUp = nextRank.level > prevRank.level;
  const speedPerMin = calcSpeedPerMin(session.timestamps, now);
  const unlocked = new Set(nextState.unlockedBadges);
  const newBadges = [];

  const grant = (id) => {
    if (!unlocked.has(id)) {
      unlocked.add(id);
      const badge = BADGES.find((b) => b.id === id);
      if (badge) newBadges.push(badge);
    }
  };

  if (nextState.totalReviewed >= 10) grant("first_10");
  if (session.streak >= 15) grant("combo_15");
  if (session.streak >= 50) grant("combo_50");
  if (speedPerMin >= 20 && session.sessionCount >= 8) grant("speed_20");
  if (goalHit) grant("daily_goal");
  if (nextState.totalReviewed >= 100) grant("centurion");
  if (nextState.totalReviewed >= 500) grant("five_hundred");
  if (remainingAfter === 0) grant("inbox_zero");

  nextState.unlockedBadges = [...unlocked];
  saveGamifyState(nextState);

  const milestone = session.streak > 0 && session.streak % 25 === 0;
  return {
    state: nextState,
    xpGained,
    streak: session.streak,
    multiplier: mult,
    rankedUp,
    newRank: rankedUp ? nextRank : null,
    goalHit,
    milestone,
    newBadges,
    done: remainingAfter === 0,
    speedPerMin,
  };
}

let audioCtx = null;

function getAudioContext() {
  if (typeof window === "undefined") return null;
  const Ctx = window.AudioContext || window.webkitAudioContext;
  if (!Ctx) return null;
  if (!audioCtx) audioCtx = new Ctx();
  if (audioCtx.state === "suspended") {
    void audioCtx.resume().catch(() => {});
  }
  return audioCtx;
}

function playTone(ctx, startOffset, freqFrom, freqTo, duration, gainPeak = 0.048, type = "triangle") {
  const t0 = ctx.currentTime + startOffset;
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  osc.type = type;
  osc.frequency.setValueAtTime(freqFrom, t0);
  if (freqTo !== freqFrom) {
    osc.frequency.exponentialRampToValueAtTime(freqTo, t0 + duration);
  }
  gain.gain.setValueAtTime(0.0001, t0);
  gain.gain.linearRampToValueAtTime(gainPeak, t0 + 0.008);
  gain.gain.exponentialRampToValueAtTime(0.0001, t0 + duration);
  osc.connect(gain);
  gain.connect(ctx.destination);
  osc.start(t0);
  osc.stop(t0 + duration + 0.01);
}

export function playSfx(kind, enabled = true) {
  if (!enabled) return;
  try {
    const ctx = getAudioContext();
    if (!ctx) return;
    if (kind === "pos") {
      playTone(ctx, 0, 520, 690, 0.065, 0.045, "triangle");
    } else if (kind === "false") {
      playTone(ctx, 0, 350, 270, 0.055, 0.04, "sine");
    } else if (kind === "delete") {
      playTone(ctx, 0, 220, 145, 0.065, 0.042, "sine");
    } else if (kind === "milestone" || kind === "levelup" || kind === "done") {
      playTone(ctx, 0, 523.25, 523.25, 0.09, 0.042, "triangle");
      playTone(ctx, 0.065, 659.25, 659.25, 0.09, 0.042, "triangle");
      playTone(ctx, 0.13, 783.99, 1046.5, 0.14, 0.048, "triangle");
    }
  } catch {
    // ignore Web Audio autoplay restrictions
  }
}

export function launchConfetti(canvas) {
  if (!canvas || typeof window === "undefined") return;
  if (window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const w = window.innerWidth;
  const h = window.innerHeight;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

  const colors = ["#f47a2e", "#ffb98f", "#4ccf86", "#e2a336", "#fff1d6"];
  const pieces = Array.from({ length: 54 }, (_, i) => {
    const angle = -Math.PI / 2 + (Math.random() - 0.5) * 1.45;
    const speed = 6 + Math.random() * 9;
    return {
      x: w * (0.28 + Math.random() * 0.44),
      y: h * 0.62,
      vx: Math.cos(angle) * speed,
      vy: Math.sin(angle) * speed - 2,
      size: 4 + Math.random() * 5,
      rot: Math.random() * Math.PI * 2,
      vrot: (Math.random() - 0.5) * 0.25,
      color: colors[i % colors.length],
      life: 1,
    };
  });

  let raf = 0;
  const step = () => {
    ctx.clearRect(0, 0, w, h);
    let alive = false;
    for (const p of pieces) {
      p.x += p.vx;
      p.y += p.vy;
      p.vy += 0.28;
      p.vx *= 0.99;
      p.rot += p.vrot;
      p.life -= 0.015;
      if (p.life <= 0) continue;
      alive = true;
      ctx.save();
      ctx.globalAlpha = Math.max(0, p.life);
      ctx.translate(p.x, p.y);
      ctx.rotate(p.rot);
      ctx.fillStyle = p.color;
      ctx.fillRect(-p.size / 2, -p.size / 4, p.size, p.size * 0.55);
      ctx.restore();
    }
    if (alive) {
      raf = requestAnimationFrame(step);
    } else {
      ctx.clearRect(0, 0, w, h);
    }
  };
  cancelAnimationFrame(raf);
  requestAnimationFrame(step);
}
