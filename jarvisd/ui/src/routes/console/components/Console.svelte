<script>
  import { onMount, tick } from "svelte";
  import { api, copyText, icon, toast } from "#helpers/core.js";
  import { createTerminal, encodeKeyEvent } from "#helpers/terminal.js";
  import styles from "./Console.module.css";

  const QUICK_KEYS = [
    ["Esc", "\x1b"],
    ["Tab", "\t"],
    ["Ctrl+C", "\x03"],
    ["Ctrl+D", "\x04"],
    ["Ctrl+L", "\x0c"],
    ["↑", null, "up"],
    ["↓", null, "down"],
    ["←", null, "left"],
    ["→", null, "right"],
  ];

  const encoder = new TextEncoder();
  const arrowMap = { up: "A", down: "B", right: "C", left: "D" };

  let canvas = $state();
  let capture = $state();
  let term = null;
  let sessionId = $state("");
  let status = $state("connecting"); // connecting | ready | exited | error
  let statusLabel = $state("Подключение…");
  let errorText = $state("");
  let metaHost = $state("");
  let metaShell = $state("");
  let sshAvailable = $state(false);
  let ssh = $state(false);
  let termCols = $state(100);
  let termRows = $state(28);
  let source = null;
  let unmounted = false;
  let connectSeq = 0;

  // Сериализуем отправку ввода, чтобы быстрый набор и вставка не меняли порядок символов.
  let pendingBytes = [];
  let flushing = false;

  function toBase64(bytes) {
    let bin = "";
    const step = 0x4000;
    for (let i = 0; i < bytes.length; i += step) {
      bin += String.fromCharCode(...bytes.subarray(i, i + step));
    }
    return btoa(bin);
  }

  function fromBase64(b64) {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  async function flushInput() {
    if (flushing || !sessionId || !pendingBytes.length) return;
    flushing = true;
    try {
      while (pendingBytes.length && sessionId) {
        const chunks = pendingBytes.splice(0, pendingBytes.length);
        const total = chunks.reduce((n, a) => n + a.length, 0);
        const joined = new Uint8Array(total);
        let pos = 0;
        for (const c of chunks) {
          joined.set(c, pos);
          pos += c.length;
        }
        await api("POST", "/api/console/input", {
          id: sessionId,
          data: toBase64(joined),
        });
      }
    } catch (error) {
      if (!unmounted && status === "ready") {
        status = "error";
        statusLabel = "Ошибка ввода";
        errorText = error.message;
      }
    } finally {
      flushing = false;
    }
  }

  function sendText(str) {
    if (!str || !sessionId || status === "exited") return;
    term?.clearSelection();
    pendingBytes.push(encoder.encode(str));
    void flushInput();
  }

  function closeStreamOnly() {
    if (source) {
      source.close();
      source = null;
    }
  }

  function sendCloseBeacon(id) {
    if (!id) return;
    try {
      void fetch("/api/console/close", {
        method: "POST",
        headers: { "Content-Type": "application/json", "X-Jarvis": "1" },
        body: JSON.stringify({ id }),
        credentials: "same-origin",
        keepalive: true,
      }).catch(() => {});
    } catch {}
  }

  async function connect(resetScreen = false) {
    const seq = ++connectSeq;
    const prevId = sessionId;
    sessionId = "";
    pendingBytes = [];
    closeStreamOnly();
    if (prevId) sendCloseBeacon(prevId);

    status = "connecting";
    statusLabel = "Подключение…";
    errorText = "";
    if (resetScreen) term?.reset();

    await tick();
    const size = term?.getSize() || { cols: 100, rows: 28 };
    termCols = size.cols;
    termRows = size.rows;

    try {
      const info = await api("POST", "/api/console/session", { ...size, ssh });
      if (unmounted || seq !== connectSeq) {
        if (info?.id) sendCloseBeacon(info.id);
        return;
      }
      sessionId = info.id;
      sshAvailable = !!info.ssh_available;
      metaHost = info.host || "";
      metaShell = info.shell || "/bin/sh";

      const es = new EventSource(`/api/console/stream?id=${encodeURIComponent(info.id)}`);
      source = es;

      es.addEventListener("open", () => {
        if (unmounted || seq !== connectSeq) return;
        status = "ready";
        statusLabel = "Подключено";
        errorText = "";
      });

      es.addEventListener("data", (event) => {
        if (unmounted || seq !== connectSeq) return;
        try {
          term?.write(fromBase64(event.data));
          if (status !== "ready") {
            status = "ready";
            statusLabel = "Подключено";
          }
        } catch {}
      });

      es.addEventListener("exit", (event) => {
        if (unmounted || seq !== connectSeq) return;
        status = "exited";
        statusLabel = `Завершено (${event.data})`;
        term?.write(`\r\n\x1b[90m[процесс завершился с кодом ${event.data}]\x1b[0m\r\n`);
        closeStreamOnly();
      });

      es.addEventListener("error", () => {
        if (unmounted || seq !== connectSeq || status === "exited") return;
        status = "error";
        statusLabel = "Потеряна связь";
      });

      focusTerminal();
    } catch (error) {
      if (unmounted || seq !== connectSeq) return;
      status = "error";
      statusLabel = "Не удалось открыть консоль";
      errorText = error.message;
    }
  }

  function focusTerminal() {
    capture?.focus({ preventScroll: true });
  }

  function handleKeyDown(event) {
    // У canvas нет системного выделения. Без выделения Ctrl+C прерывает команду.
    if (!event.isComposing && !event.altKey && (event.ctrlKey || event.metaKey) &&
        (event.code === "KeyC" || event.key.toLowerCase() === "c") &&
        (term?.hasSelection() || event.shiftKey || event.metaKey)) {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) void copyScreen();
      return;
    }
    if (!sessionId) return;
    const seq = encodeKeyEvent(event, term?.isAppCursor() || false);
    if (seq !== null) {
      event.preventDefault();
      event.stopPropagation();
      sendText(seq);
    }
  }

  function handleInput(event) {
    const val = event.currentTarget.value;
    if (!val) return;
    event.currentTarget.value = "";
    sendText(val);
  }

  function handlePaste(event) {
    const text = event.clipboardData?.getData("text/plain");
    if (text) {
      event.preventDefault();
      sendText(text);
    }
  }

  function pressQuickKey(item) {
    focusTerminal();
    if (item[1] === "\x03" && term?.hasSelection()) {
      void copyScreen();
      return;
    }
    if (item[2]) {
      const code = arrowMap[item[2]];
      sendText((term?.isAppCursor() ? "\x1bO" : "\x1b[") + code);
    } else if (item[1]) {
      sendText(item[1]);
    }
  }

  async function copyScreen() {
    const selected = term?.hasSelection();
    try {
      await copyText(term?.getText() || "");
      toast(selected ? "Выделенный текст скопирован" : "Содержимое консоли скопировано");
    } catch {
      toast("Не получилось скопировать", true);
    }
    if (!unmounted && (!document.activeElement || document.activeElement === document.body)) focusTerminal();
  }

  function clearScreen() {
    term?.clear();
    focusTerminal();
  }

  onMount(() => {
    term = createTerminal(canvas, {
      onReply: (reply) => sendText(reply),
      onResize: (cols, rows) => {
        termCols = cols;
        termRows = rows;
        if (sessionId && status === "ready") {
          void api("POST", "/api/console/resize", { id: sessionId, cols, rows }).catch(() => {});
        }
      },
    });
    const onPageHide = () => {
      if (sessionId) sendCloseBeacon(sessionId);
    };
    const onWindowKeyDown = (event) => {
      if (event.defaultPrevented || event.isComposing || event.altKey) return;
      if (!(event.ctrlKey || event.metaKey) || (event.code !== "KeyC" && event.key.toLowerCase() !== "c")) return;
      if (document.activeElement === capture || !term?.hasSelection()) return;
      const ae = document.activeElement;
      if (ae instanceof HTMLElement && (ae.tagName === "INPUT" || ae.tagName === "TEXTAREA" || ae.isContentEditable)) return;
      if (window.getSelection?.()?.toString()) return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) void copyScreen();
    };
    addEventListener("pagehide", onPageHide);
    addEventListener("keydown", onWindowKeyDown);
    void connect(false);

    return () => {
      unmounted = true;
      removeEventListener("pagehide", onPageHide);
      removeEventListener("keydown", onWindowKeyDown);
      closeStreamOnly();
      if (sessionId) sendCloseBeacon(sessionId);
      sessionId = "";
      term?.destroy();
      term = null;
    };
  });
</script>

<header class="ph ph-row">
  <div>
    <h1>Консоль</h1>
    <p class="sub">{ssh ? "SSH на этой колонке" : `Терминал колонки · ${metaShell || "/bin/sh"} · права службы YaJarvis`}</p>
  </div>
</header>

<section class={["card", styles.card]} data-surface="1">
  <div class={styles.toolbar}>
    <div class={styles.meta}>
      <span class={[styles.dot, {
        [styles.ok]: status === "ready",
        [styles.wait]: status === "connecting",
        [styles.bad]: status === "error" || status === "exited",
      }]} aria-hidden="true"></span>
      <span class={styles.statusText}>{statusLabel}</span>
      {#if metaHost}<span class={styles.hostChip}>{metaHost}</span>{/if}
    </div>
    <div class={styles.actions}>
      {#if sshAvailable}
        <button class="btn sm" type="button" disabled={status === "connecting"}
          onclick={() => { ssh = !ssh; void connect(true); }}>{ssh ? "Локально" : "SSH"}</button>
      {/if}
      <button class="btn sm" type="button" onclick={() => void connect(true)}>{@html icon("refresh")}Переподключить</button>
      <button class="btn sm" type="button" onclick={clearScreen}>Очистить</button>
      <button class="btn sm" type="button" onclick={copyScreen}>{@html icon("link")}Копировать</button>
    </div>
  </div>

  <div class={styles.viewport} role="presentation" onpointerdown={focusTerminal} onpointerup={focusTerminal} onclick={focusTerminal}>
    <canvas class={styles.screen} bind:this={canvas}></canvas>
    <textarea
      class={styles.capture}
      bind:this={capture}
      aria-label="Ввод в консоль"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      onkeydown={handleKeyDown}
      oninput={handleInput}
      onpaste={handlePaste}
      onfocus={() => term?.setFocused(true)}
      onblur={() => term?.setFocused(false)}
    ></textarea>
    {#if errorText}
      <div class={styles.banner} role="alert">{errorText}</div>
    {/if}
  </div>

  <div class={styles.quickKeys}>
    {#each QUICK_KEYS as item (item[0])}
      <button
        type="button"
        class={styles.qkey}
        disabled={!sessionId || status === "exited"}
        onpointerdown={(e) => e.preventDefault()}
        onclick={() => pressQuickKey(item)}
      >{item[0]}</button>
    {/each}
    <span class={styles.sizeTag}>{termCols}×{termRows}</span>
  </div>
</section>
