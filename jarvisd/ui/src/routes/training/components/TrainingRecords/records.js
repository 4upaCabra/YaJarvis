export const recordsUrl = "/api/train/records";
export const clipKey = ({ storage, kind, name }) => [storage, kind, name].join("/");
export const clipUrl = ({ kind, name }) => recordsUrl + "/clip?" + new URLSearchParams({ kind, name });
export const clipDownloadUrl = ({ kind, name }) => recordsUrl + "/clip?" + new URLSearchParams({ kind, name, download: "1" });
export const clipDownloadName = (clip) => {
  const base = String(clip?.name || "").split(/[\\/]/).pop() || "clip.wav";
  return base.toLowerCase().endsWith(".wav") ? base : `${base}.wav`;
};
export const reviewedName = (name) => {
  const base = String(name || "").replace(/\.wav$/i, "").replace(/_r$/, "");
  return `${base}_r.wav`;
};
export const clipWhen = ({ time }) => new Date(time).toLocaleString("ru-RU", {
  day: "numeric", month: "short", hour: "2-digit", minute: "2-digit",
});
export const clipProb = ({ name }) => name.match(/_p(\d+)/)?.[1];
export const clipTriggerMs = (clip) => {
  if (typeof clip?.trigger_ms === "number" && Number.isFinite(clip.trigger_ms) && clip.trigger_ms >= 0) {
    return clip.trigger_ms;
  }
  const match = clip?.name?.match(/_t(\d+)(?:_r)?\.wav$/);
  return match ? Number(match[1]) : null;
};
export const clipTriggerSec = (clip, duration = 0) => {
  const ms = clipTriggerMs(clip);
  if (ms !== null) {
    const sec = ms / 1000;
    return duration > 0 ? Math.max(0, Math.min(duration, sec)) : sec;
  }
  return duration > 0 ? Math.max(0, duration - 0.12) : 0;
};
/** На сколько раньше срабатывания начинать прослушивание: срабатывание приходится на конец слова. */
export const CLIP_LEAD_SEC = 1.5;
export const clipStartSec = (clip, duration = 0) => {
  if (!(duration >= 0.6)) return 0;
  const trigger = clipTriggerSec(clip, duration);
  return Math.max(0, Math.min(Math.max(0, duration - 0.35), trigger - CLIP_LEAD_SEC));
};
export const clipSec = ({ size }) => Math.max(0, (size - 44) / 32000);
export const needsReview = ({ reviewed, kind }) => !reviewed && kind !== "bg";

const priority = { near: 0, pos: 1, false: 2 };

export function reviewQueue(clips, skipped) {
  return clips.filter((clip) => needsReview(clip) && !skipped.has(clipKey(clip)))
    .sort((a, b) => priority[a.kind] - priority[b.kind] || Date.parse(b.time) - Date.parse(a.time));
}

export const barCount = 72;
export const emptyWave = Array(barCount).fill(12);

const MAX_CACHE = 12;
const PREFETCH_CONCURRENCY = 2;
const clipCache = new Map();
const prefetchWaiting = [];
const prefetchQueuedKeys = new Set();
let activePrefetches = 0;

function normalizePeaks(peaks) {
  const top = Math.max(0.05, ...peaks);
  return peaks.map((peak) => Math.max(6, Math.round(peak * 100 / top)));
}

function samplesToBars(samples) {
  const peaks = Array(barCount);
  for (let i = 0; i < barCount; i++) {
    const from = Math.floor(i * samples.length / barCount);
    const to = Math.floor((i + 1) * samples.length / barCount);
    let peak = 0;
    for (let sample = from; sample < to; sample++) {
      const mag = Math.abs(samples[sample]);
      if (mag > peak) peak = mag;
    }
    peaks[i] = peak;
  }
  return normalizePeaks(peaks);
}

function ascii(view, offset, len) {
  let out = "";
  for (let i = 0; i < len; i++) out += String.fromCharCode(view.getUint8(offset + i));
  return out;
}

async function parseWavFast(buffer) {
  if (buffer.byteLength >= 44) {
    const view = new DataView(buffer);
    if (ascii(view, 0, 4) === "RIFF" && ascii(view, 8, 4) === "WAVE") {
      let audioFormat = 0;
      let channels = 0;
      let sampleRate = 0;
      let bitsPerSample = 0;
      let dataOffset = 0;
      let dataSize = 0;
      let offset = 12;
      while (offset + 8 <= buffer.byteLength) {
        const id = ascii(view, offset, 4);
        const size = view.getUint32(offset + 4, true);
        const body = offset + 8;
        if (id === "fmt " && body + 16 <= buffer.byteLength) {
          audioFormat = view.getUint16(body, true);
          channels = view.getUint16(body + 2, true);
          sampleRate = view.getUint32(body + 4, true);
          bitsPerSample = view.getUint16(body + 14, true);
        } else if (id === "data") {
          dataOffset = body;
          dataSize = Math.min(size, Math.max(0, buffer.byteLength - body));
          break;
        }
        offset = body + size + (size & 1);
      }
      if (audioFormat === 1 && bitsPerSample === 16 && channels >= 1 && sampleRate > 0 && dataSize >= 2) {
        const frameBytes = channels * 2;
        const totalSamples = Math.floor(dataSize / frameBytes);
        const duration = totalSamples / sampleRate;
        const peaks = Array(barCount);
        for (let i = 0; i < barCount; i++) {
          const from = Math.floor(i * totalSamples / barCount);
          const to = Math.floor((i + 1) * totalSamples / barCount);
          let peak = 0;
          for (let frame = from; frame < to; frame++) {
            const sample = Math.abs(view.getInt16(dataOffset + frame * frameBytes, true)) / 32768;
            if (sample > peak) peak = sample;
          }
          peaks[i] = peak;
        }
        return { duration, bars: normalizePeaks(peaks) };
      }
    }
  }
  const context = new OfflineAudioContext(1, 1, 16000);
  const decoded = await context.decodeAudioData(buffer.slice(0));
  return { duration: decoded.duration, bars: samplesToBars(decoded.getChannelData(0)) };
}

function touchCache(key, entry) {
  if (clipCache.has(key)) clipCache.delete(key);
  clipCache.set(key, entry);
  while (clipCache.size > MAX_CACHE) {
    const oldestKey = clipCache.keys().next().value;
    const oldest = clipCache.get(oldestKey);
    clipCache.delete(oldestKey);
    if (oldest?.data?.blobUrl) URL.revokeObjectURL(oldest.data.blobUrl);
  }
}

export function getCachedClip(clip) {
  if (!clip) return null;
  const entry = clipCache.get(clipKey(clip));
  return entry?.data || null;
}

export function preloadClip(clip) {
  const key = clipKey(clip);
  const existing = clipCache.get(key);
  if (existing?.data) return Promise.resolve(existing.data);
  if (existing?.promise) return existing.promise;

  const entry = { key, promise: null, data: null };
  const promise = (async () => {
    const response = await fetch(clipUrl(clip));
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const bytes = await response.arrayBuffer();
    const { duration, bars } = await parseWavFast(bytes);
    const blobUrl = URL.createObjectURL(new Blob([bytes], { type: "audio/wav" }));
    if (clipCache.get(entry.key) !== entry) {
      URL.revokeObjectURL(blobUrl);
      return { blobUrl: "", duration, bars };
    }
    const data = { blobUrl, duration, bars };
    entry.data = data;
    touchCache(entry.key, entry);
    return data;
  })().catch((err) => {
    if (clipCache.get(entry.key) === entry) clipCache.delete(entry.key);
    throw err;
  });

  entry.promise = promise;
  touchCache(entry.key, entry);
  return promise;
}

function pumpPrefetch() {
  while (activePrefetches < PREFETCH_CONCURRENCY && prefetchWaiting.length) {
    const clip = prefetchWaiting.shift();
    const key = clipKey(clip);
    prefetchQueuedKeys.delete(key);
    if (clipCache.has(key)) continue;
    activePrefetches++;
    void preloadClip(clip).catch(() => {}).finally(() => {
      activePrefetches--;
      pumpPrefetch();
    });
  }
}

export function prefetchQueue(clips, count = 6) {
  if (!Array.isArray(clips)) return;
  for (const clip of clips.slice(0, count)) {
    const key = clipKey(clip);
    if (clipCache.has(key) || prefetchQueuedKeys.has(key)) continue;
    prefetchQueuedKeys.add(key);
    prefetchWaiting.push(clip);
  }
  pumpPrefetch();
}

export function rekeyClip(oldClip, newClip) {
  if (!oldClip || !newClip) return;
  const oldKey = clipKey(oldClip);
  const newKey = clipKey(newClip);
  if (oldKey === newKey) return;
  prefetchQueuedKeys.delete(oldKey);
  const entry = clipCache.get(oldKey);
  if (!entry) return;
  clipCache.delete(oldKey);
  entry.key = newKey;
  const prev = clipCache.get(newKey);
  if (prev && prev !== entry) {
    clipCache.delete(newKey);
    if (prev.data?.blobUrl) URL.revokeObjectURL(prev.data.blobUrl);
  }
  touchCache(newKey, entry);
}

export function evictClip(clip) {
  if (!clip) return;
  const key = clipKey(clip);
  prefetchQueuedKeys.delete(key);
  const entry = clipCache.get(key);
  if (!entry) return;
  clipCache.delete(key);
  if (entry.data?.blobUrl) URL.revokeObjectURL(entry.data.blobUrl);
}

export function clearClipCache() {
  prefetchWaiting.length = 0;
  prefetchQueuedKeys.clear();
  for (const entry of clipCache.values()) {
    if (entry.data?.blobUrl) URL.revokeObjectURL(entry.data.blobUrl);
  }
  clipCache.clear();
}
