<script>
  // Клип в панели: звук играет колонка, браузер сам грузит картинку с YouTube без звука
  // и подстраивает её под позицию колонки. Колонку видео не нагружает.
  import { onMount } from "svelte";
  import { icon } from "#helpers/core.js";
  import { playbackClock } from "#state/player.js";
  import styles from "./VideoView.module.css";

  let { id, link } = $props();

  const HOST = "https://www.youtube-nocookie.com";
  const OFFSET_KEY = "jarvis.video.offset";
  // Расхождение, после которого перематываем, и пауза после перемотки, пока видео догружается.
  const DRIFT = 0.35;
  const SEEK_HOLD = 2000;
  const ERRORS = {
    2: "YouTube не понял ссылку на это видео.",
    5: "Браузер не смог показать это видео.",
    100: "Видео удалено или скрыто.",
    101: "Автор запретил показывать это видео вне YouTube.",
    150: "Автор запретил показывать это видео вне YouTube.",
    152: "Автор запретил показывать это видео вне YouTube.",
    153: "YouTube не принял встраивание с этого адреса.",
  };

  let frame = $state();
  let shell = $state();
  let ready = $state(false);
  let error = $state("");
  let offset = $state(readOffset());
  const start = Math.max(0, Math.floor(playbackClock()?.pos || 0));
  const params = new URLSearchParams({
    enablejsapi: "1",
    // Стартует всегда: если колонка на паузе, видео встанет на её кадре (не начатое не перематывается).
    autoplay: "1",
    mute: "1",
    controls: "0",
    disablekb: "1",
    playsinline: "1",
    rel: "0",
    iv_load_policy: "3",
    cc_load_policy: "0",
    start: String(start),
    origin: location.origin,
  });
  const src = $derived(`${HOST}/embed/${encodeURIComponent(id)}?${params}`);

  // Последнее, что сообщил плеер YouTube, и сглаженные часы колонки.
  let video = { time: start, at: performance.now(), state: -1 };
  let anchor = null;
  let holdUntil = 0;
  let handshake = 0;

  function readOffset() {
    try {
      const value = Number(localStorage.getItem(OFFSET_KEY));
      return Number.isFinite(value) ? Math.max(-3, Math.min(3, value)) : 0;
    } catch {
      return 0;
    }
  }

  function shift(delta) {
    offset = Math.max(-3, Math.min(3, Math.round((offset + delta) * 10) / 10));
    holdUntil = 0;
    try { localStorage.setItem(OFFSET_KEY, String(offset)); } catch { /* только на эту вкладку */ }
  }

  function post(message) {
    frame?.contentWindow?.postMessage(JSON.stringify({ ...message, id: 1, channel: "widget" }), HOST);
  }

  const send = (func, args = []) => post({ event: "command", func, args });

  // Субтитры YouTube включает сам по языку браузера; модуль грузится заново при каждом старте.
  function hideCaptions() {
    send("unloadModule", ["captions"]);
    send("unloadModule", ["cc"]);
  }

  function setState(next) {
    if (next === 1 && video.state !== 1) hideCaptions();
    video.state = next;
  }

  function listen() {
    clearInterval(handshake);
    let tries = 0;
    post({ event: "listening" });
    handshake = setInterval(() => {
      if (ready || ++tries > 40) { clearInterval(handshake); return; }
      post({ event: "listening" });
    }, 250);
  }

  function onMessage(event) {
    if (event.origin !== HOST || event.source !== frame?.contentWindow) return;
    let data;
    try { data = typeof event.data === "string" ? JSON.parse(event.data) : event.data; } catch { return; }
    if (!data || typeof data !== "object") return;
    if (data.event === "onReady") {
      ready = true;
      send("mute");
      hideCaptions();
      return;
    }
    if (data.event === "onError") {
      error = ERRORS[data.info] || `YouTube не показал видео (код ${data.info}).`;
      return;
    }
    if (data.event === "onStateChange" && typeof data.info === "number") setState(data.info);
    const info = data.info;
    if ((data.event === "infoDelivery" || data.event === "initialDelivery") && info && typeof info === "object") {
      if (!ready && data.event === "initialDelivery") ready = true;
      if (typeof info.currentTime === "number") { video.time = info.currentTime; video.at = performance.now(); }
      if (typeof info.playerState === "number") setState(info.playerState);
    }
  }

  // Часы колонки приходят опросом раз в пару секунд, с сетевым дрожанием: держим свой отсчёт
  // и переставляем его, только если колонка ушла заметно (перемотка, буферизация).
  function speaker() {
    const clock = playbackClock();
    if (!clock) return null;
    const now = performance.now();
    if (!clock.playing) { anchor = null; return clock; }
    if (anchor) {
      const estimate = anchor.pos + (now - anchor.at) / 1000;
      if (Math.abs(estimate - clock.pos) < 0.25) return { ...clock, pos: estimate };
    }
    anchor = { pos: clock.pos, at: now };
    return clock;
  }

  function tick() {
    if (!ready || error) return;
    const clock = speaker();
    const now = performance.now();
    if (!clock || clock.id !== id || !clock.playing) {
      // Гасим, пока плеер не подтвердит паузу: команда в момент автозапуска может потеряться.
      // Не начатое видео не трогаем, перематываем только стоящее: seekTo запускает остальные.
      if (video.state === 1 || video.state === 3) send("pauseVideo");
      else if (video.state === 2 && clock?.id === id && Math.abs(video.time - clock.pos - offset) > 1) {
        send("seekTo", [Math.max(0, clock.pos + offset), true]);
      }
      return;
    }
    if (video.state !== 1 && video.state !== 3) send("playVideo");
    if (now < holdUntil) return;
    const shown = video.state === 1 ? video.time + (now - video.at) / 1000 : video.time;
    const target = clock.pos + offset;
    if (Math.abs(shown - target) > DRIFT) {
      send("seekTo", [Math.max(0, target + 0.15), true]);
      holdUntil = now + SEEK_HOLD;
    }
  }

  function fullscreen() {
    if (document.fullscreenElement) void document.exitFullscreen?.();
    else void shell?.requestFullscreen?.();
  }

  onMount(() => {
    window.addEventListener("message", onMessage);
    const timer = setInterval(tick, 250);
    return () => {
      window.removeEventListener("message", onMessage);
      clearInterval(timer);
      clearInterval(handshake);
      if (document.fullscreenElement === shell) void document.exitFullscreen?.();
    };
  });

  const label = (value) => `${value > 0 ? "+" : value < 0 ? "−" : ""}${Math.abs(value).toFixed(1).replace(".", ",")} с`;
</script>

<div class={styles.view}>
  <div class={styles.screen} bind:this={shell}>
    <iframe bind:this={frame} {src} title="Видео трека" onload={listen}
      allow="autoplay; encrypted-media; picture-in-picture; fullscreen" allowfullscreen
      referrerpolicy="strict-origin-when-cross-origin"></iframe>
    {#if error}
      <div class={styles.error}>
        <p>{error}</p>
        {#if link}<a class="btn" href={link} target="_blank" rel="noopener">{@html icon("ext")}Открыть на YouTube</a>{/if}
      </div>
    {/if}
  </div>
  <div class={styles.bar}>
    <p class={styles.hint}>Звук идёт с колонки, картинка подстраивается под неё. Отстают губы — жмите «+».</p>
    <div class={styles.sync} title="Сдвиг картинки относительно звука колонки">
      <button class="cbtn" type="button" aria-label="Картинка раньше" onclick={() => shift(-0.1)}>{@html icon("minus")}</button>
      <b>{label(offset)}</b>
      <button class="cbtn" type="button" aria-label="Картинка позже" onclick={() => shift(0.1)}>{@html icon("plus")}</button>
    </div>
    <button class="cbtn" type="button" data-tip="Во весь экран" aria-label="Во весь экран" onclick={fullscreen}>{@html icon("full")}</button>
  </div>
</div>
