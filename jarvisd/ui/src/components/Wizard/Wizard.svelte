<script>
  import { onDestroy, onMount, tick } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { api, icon, toast } from "#helpers/core.js";
  import { connDefs, NET_NAMES } from "#state/connections.js";
  import { S, reload, speaker } from "#state/panelState.js";
  import { plCatalog, plInstalled, plInstall, plLoad, plOfficial, plRepo } from "#state/plugins.js";
  import { closeWizard } from "#state/wizard.js";
  import styles from "./Wizard.module.css";

  const TOTAL_STEPS = 6;
  const OPTIONAL_EXTENSIONS = [
    { id: "yandex-music", label: "Яндекс Музыка" },
    { id: "youtube", label: "YouTube" },
    { id: "homeassistant", label: "Home Assistant" },
    { id: "smartlife", label: "Smart Life" },
    { id: "xiaomi", label: "Xiaomi Home" },
    { id: "weather", label: "Погода" },
    { id: "training", label: "Своё слово активации" },
  ];

  let { request = null } = $props();

  let step = $state(0);
  let collapsed = $state(false);
  let lastRequest = null;
  let hw = $state.raw(null);
  let hwLoading = $state(false);
  let hwError = $state("");
  let netBusy = $state(false);
  let netResults = $state.raw(null);
  let vpnBusy = $state(false);
  let finishing = $state(false);
  let spotlight = $state.raw(null);
  let rev = $state(0);
  let pollTimer = null;

  let snap = $derived($speaker || S);
  let isReopen = $derived(Boolean(snap?.settings?.onboarded));
  let vpnPlugin = $derived.by(() => {
    void rev;
    return plInstalled("vpn");
  });
  let vpnState = $derived(snap?.vless || {});
  let subs = $derived(snap?.vpn_subscriptions || []);

  let voiceServices = $derived.by(() => {
    void snap;
    return connDefs().filter((svc) => svc.group === "voice");
  });
  let connectedVoices = $derived(voiceServices.filter((svc) => svc.on));
  let enabledPluginCount = $derived((snap?.plugins?.enabled || []).length);

  const stepMeta = [
    {
      short: "Колонка",
      title: "Проверка колонки и микрофонов",
      targets: ['[data-route="home"] .device-status', "#kpis", "#view"],
      route: () => "/",
    },
    {
      short: "Сеть и VPN",
      title: "Сеть и VPN (по желанию)",
      targets: ["[data-pl-card='vpn']", ".cat-row:has(a[href='/plugins/vpn'])", ".cat-list", "#view"],
      route: () => (vpnPlugin?.enabled ? "/plugins/vpn" : "/plugins"),
    },
    {
      short: "Голос и ИИ",
      title: "Голосовой движок и ИИ",
      targets: ["#conns", ".overlay #view", "#view"],
      route: () => "/connections",
    },
    {
      short: "Активация",
      title: "Слово активации и система",
      targets: ['[data-section="wake"]', ".device-body", "#view"],
      route: () => "/speaker#wake",
    },
    {
      short: "Плагины",
      title: "Музыка, умный дом и плагины",
      targets: [".cat-list", ".cat-search", "#view"],
      route: () => "/plugins",
    },
    {
      short: "Готово",
      title: "Всё готово к работе",
      targets: ["#home-chat", ".dashboard .tg", "#view"],
      route: () => "/",
    },
  ];

  $effect(() => {
    if (!request || request === lastRequest) return;
    lastRequest = request;
    const initial = Number.isInteger(request.step) ? request.step : 0;
    const clamped = Math.max(0, Math.min(TOTAL_STEPS - 1, initial));
    collapsed = false;
    void openStep(clamped);
  });

  $effect(() => {
    void step;
    void collapsed;
    void page.url.pathname;
    void page.url.hash;
    scheduleSpotlightRefresh();
  });

  onMount(() => {
    void plLoad().finally(() => { rev += 1; });
    void plCatalog(false).finally(() => { rev += 1; });
    void checkHardware();
    const update = () => measureSpotlight();
    addEventListener("resize", update);
    document.addEventListener("scroll", update, { passive: true, capture: true });
    return () => {
      clearTimeout(pollTimer);
      removeEventListener("resize", update);
      document.removeEventListener("scroll", update, { capture: true });
    };
  });

  onDestroy(() => {
    clearTimeout(pollTimer);
  });

  function currentUrl() {
    return page.url.pathname + page.url.hash;
  }

  async function navigateIfNeeded(targetUrl) {
    if (!targetUrl || currentUrl() === targetUrl) return;
    await goto(targetUrl, { keepFocus: false }).catch(() => {});
  }

  async function openStep(index) {
    const next = Math.max(0, Math.min(TOTAL_STEPS - 1, index));
    step = next;
    await navigateIfNeeded(stepMeta[next].route());
    await tick();
    scheduleSpotlightRefresh();
  }

  function scheduleSpotlightRefresh() {
    clearTimeout(pollTimer);
    if (collapsed) {
      spotlight = null;
      return;
    }
    measureSpotlight();
    pollTimer = setTimeout(() => {
      measureSpotlight();
      setTimeout(measureSpotlight, 240);
    }, 80);
  }

  function measureSpotlight() {
    if (collapsed || typeof document === "undefined") {
      spotlight = null;
      return;
    }
    const candidates = stepMeta[step]?.targets || [];
    let el = null;
    for (const selector of candidates) {
      try {
        const node = document.querySelector(selector);
        if (node instanceof HTMLElement) {
          const rect = node.getBoundingClientRect();
          if (rect.width > 16 && rect.height > 16) {
            el = { rect };
            break;
          }
        }
      } catch {}
    }
    if (!el) {
      spotlight = null;
      return;
    }
    const pad = 6;
    const top = Math.max(4, el.rect.top - pad);
    const left = Math.max(4, el.rect.left - pad);
    const right = Math.min(window.innerWidth - 4, el.rect.right + pad);
    const bottom = Math.min(window.innerHeight - 4, el.rect.bottom + pad);
    if (right - left < 20 || bottom - top < 20) {
      spotlight = null;
      return;
    }
    spotlight = { top, left, width: right - left, height: bottom - top };
  }

  async function checkHardware() {
    if (hwLoading) return;
    hwLoading = true;
    hwError = "";
    try {
      hw = await api("GET", "/api/logs/hardware");
    } catch (error) {
      hwError = error?.message || "Не удалось получить диагностику";
    } finally {
      hwLoading = false;
    }
  }

  async function runNetCheck() {
    if (netBusy) return;
    netBusy = true;
    try {
      netResults = await api("POST", "/api/test/net", {});
      const keys = Object.keys(netResults || {});
      if (!keys.length) {
        toast("Нет настроенных ключей для проверки", true);
      } else {
        const failed = keys.filter((k) => !netResults[k]?.ok);
        toast(failed.length ? `Нет связи: ${failed.map((k) => NET_NAMES[k] || k).join(", ")}` : "Связь со всеми сервисами есть", failed.length > 0);
      }
    } catch (error) {
      toast(error?.message || "Ошибка проверки связи", true);
    } finally {
      netBusy = false;
    }
  }

  async function installVpnPlugin() {
    if (vpnBusy) return;
    vpnBusy = true;
    try {
      const cat = plOfficial("vpn");
      await plInstall(cat?.repo || plRepo(), "vpn", async () => {
        await reload();
        await plLoad();
        rev += 1;
      });
      rev += 1;
      if (plInstalled("vpn")?.enabled) {
        await navigateIfNeeded("/plugins/vpn");
      }
    } finally {
      vpnBusy = false;
    }
  }

  async function finishTour(skipped = false) {
    if (finishing) return;
    finishing = true;
    try {
      if (!isReopen || !skipped) {
        await api("POST", "/api/onboarded");
        await reload();
      }
      toast(skipped ? "Знакомство отложено — можно открыть его позже в «Обслуживании»" : "Мастер завершён! Можно общаться с Джарвисом.");
      closeWizard();
    } catch (error) {
      toast(error?.message || "Не удалось сохранить статус", true);
    } finally {
      finishing = false;
    }
  }

  function dismiss() {
    if (isReopen) {
      closeWizard();
    } else {
      void finishTour(true);
    }
  }

  let vqeStatus = $derived.by(() => {
    if (!hw) return hwError ? { cls: "kvWarn", text: hwError } : { cls: "", text: hwLoading ? "Проверяю…" : "Не проверено" };
    if (hw.vqe?.fallback_raw) return { cls: "kvWarn", text: "Резервный RAW (без шумоподавления)" };
    if (hw.mic?.muted) return { cls: "kvWarn", text: "Микрофон отключён кнопкой" };
    if (hw.mic?.online === false) return { cls: "kvBad", text: "Поток микрофона неактивен" };
    return { cls: "kvOk", text: "VQE активен, микрофоны в норме" };
  });

  let bridgeStatus = $derived.by(() => {
    if (!hw) return snap?.settings?.standalone_no_alice ? "Без Алисы (автономно)" : "AliceBridge";
    if (hw.no_alice) return "Без Алисы (автономный режим)";
    return hw.alice_running === false ? "AliceBridge · Алиса остановлена" : "AliceBridge · штатная Алиса активна";
  });

  let vpnSummary = $derived.by(() => {
    if (vpnState?.error) return { cls: "kvBad", text: `Ошибка: ${vpnState.error}` };
    if (vpnState?.set) {
      const ok = vpnState.tcp_tunnel_health?.status === "traffic_ok";
      return {
        cls: ok ? "kvOk" : "",
        text: ok ? `Подключён (${vpnState.name || vpnState.host || "VPN"})` : `Задан (${vpnState.name || vpnState.host || "проверка"})`,
      };
    }
    if (subs.length) return { cls: "", text: `Подписок: ${subs.length}` };
    return { cls: "", text: "Не используется (прямое соединение)" };
  });
</script>

<div class={styles.wizRoot} data-wizard-tour={collapsed ? "collapsed" : "open"}>
  {#if !collapsed && spotlight}
    <div
      class={styles.spotlight}
      aria-hidden="true"
      style:top={`${spotlight.top}px`}
      style:left={`${spotlight.left}px`}
      style:width={`${spotlight.width}px`}
      style:height={`${spotlight.height}px`}
    ></div>
  {/if}

  {#if collapsed}
    <button
      type="button"
      class={styles.pill}
      onclick={() => {
        collapsed = false;
        scheduleSpotlightRefresh();
      }}
    >
      <span class={styles.pillDot} aria-hidden="true"></span>
      <span>Мастер настройки · {step + 1}/{TOTAL_STEPS}</span>
    </button>
  {:else}
    <aside class={styles.wizCard} role="region" aria-label="Интерактивный мастер настройки YaJarvis">
      <div>
        <div class={styles.top}>
          <span class={styles.stepLabel}>Шаг {step + 1} из {TOTAL_STEPS} · {stepMeta[step].short}</span>
          <div class={styles.topActions}>
            <button
              type="button"
              class={styles.iconBtn}
              title="Свернуть"
              aria-label="Свернуть мастер"
              onclick={() => { collapsed = true; }}
            >{@html icon("down")}</button>
            <button
              type="button"
              class={styles.iconBtn}
              title={isReopen ? "Закрыть" : "Настроить позже"}
              aria-label={isReopen ? "Закрыть мастер" : "Настроить позже"}
              disabled={finishing}
              onclick={dismiss}
            >{@html icon("x")}</button>
          </div>
        </div>
        <div class={styles.dots} role="tablist" aria-label="Шаги знакомства">
          {#each stepMeta as item, i (item.short)}
            <button
              type="button"
              role="tab"
              aria-selected={step === i}
              aria-label={`Шаг ${i + 1}: ${item.short}`}
              class={[styles.dotBtn, { [styles.dotDone]: i < step, [styles.dotActive]: i === step }]}
              onclick={() => void openStep(i)}
            ></button>
          {/each}
        </div>
      </div>

      <div class={styles.body}>
        <h2 class={styles.title}>{stepMeta[step].title}</h2>

        {#if step === 0}
          <p class={styles.desc}>
            Проверим состояние колонки, микрофонов и режима работы с Алисой перед настройкой ИИ и плагинов.
          </p>
          <div class={styles.panel}>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Колонка</span>
              <span class={styles.kvVal}>{snap?.speaker?.model || hw?.model || "Станция"} · v{snap?.version || hw?.version || "…"}</span>
            </div>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Микрофоны</span>
              <span class={[styles.kvVal, vqeStatus.cls]}>{vqeStatus.text}</span>
            </div>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Режим</span>
              <span class={styles.kvVal}>{bridgeStatus}</span>
            </div>
          </div>
          <div class={styles.inlineActions}>
            <button type="button" class="btn sm" disabled={hwLoading} onclick={() => void checkHardware()}>
              {@html icon("refresh")}{hwLoading ? "Проверяю…" : "Повторить проверку"}
            </button>
          </div>
        {:else if step === 1}
          <p class={styles.desc}>
            VPN нужен только для сервисов с ограничениями по региону (например, Gemini, OpenAI или YouTube). Алиса всегда работает напрямую.
          </p>
          <div class={styles.warnBox}>
            {@html icon("shield")}
            <span>Если VPN уже настроен на роутере (или вы не в РФ/РБ), включать VPN в Джарвисе не нужно — можно пропустить этот шаг.</span>
          </div>
          <div class={styles.panel}>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Протоколы</span>
              <span class={styles.kvVal}>VLESS / REALITY, SOCKS5, HTTP/HTTPS, подписки</span>
            </div>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Статус</span>
              <span class={[styles.kvVal, vpnSummary.cls]}>{vpnSummary.text}</span>
            </div>
          </div>
          <div class={styles.inlineActions}>
            {#if vpnPlugin?.enabled}
              <button type="button" class="btn sm" onclick={() => void navigateIfNeeded("/plugins/vpn")}>Настроить VPN</button>
            {:else}
              <button type="button" class="btn sm" disabled={vpnBusy} onclick={() => void installVpnPlugin()}>
                {vpnBusy ? "Ставлю плагин…" : "Установить плагин VPN"}
              </button>
              <button type="button" class="btn sm ghost" onclick={() => void navigateIfNeeded("/plugins")}>Каталог плагинов</button>
            {/if}
          </div>
        {:else if step === 2}
          <p class={styles.desc}>
            Подключите хотя бы одного голосового или текстового ассистента слева в списке — достаточно Gemini, ChatGPT или OpenAI.
          </p>
          <div class={styles.chips}>
            {#each voiceServices as svc (svc.id)}
              <button
                type="button"
                class={[styles.chip, styles.chipBtn, { [styles.chipOn]: svc.on }]}
                onclick={() => void navigateIfNeeded("/connections/" + encodeURIComponent(svc.id))}
              >
                {svc.name}{svc.on ? " ✓" : ""}
              </button>
            {/each}
          </div>
          {#if netResults}
            <div class={styles.panel}>
              <div class={styles.netList}>
                {#each Object.entries(netResults) as [name, res] (name)}
                  <div class={styles.netItem}>
                    <span>{NET_NAMES[name] || name}</span>
                    <span class={res?.ok ? styles.kvOk : styles.kvBad}>{res?.ok ? `OK · ${res.ms} мс` : res?.error || "Ошибка"}</span>
                  </div>
                {/each}
              </div>
            </div>
          {/if}
          <div class={styles.inlineActions}>
            <button type="button" class="btn sm" disabled={netBusy} onclick={() => void runNetCheck()}>
              {netBusy ? "Проверяю…" : "Проверить связь"}
            </button>
            <button type="button" class="btn sm ghost" onclick={() => void navigateIfNeeded("/connections")}>Открыть «Голос и ИИ»</button>
          </div>
        {:else if step === 3}
          <p class={styles.desc}>
            Здесь настраиваются чувствительность микрофона, отклик на имя и совместная работа со штатной Алисой.
          </p>
          <div class={styles.panel}>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Слово активации</span>
              <span class={styles.kvVal}>{snap?.settings?.wake_word || "Джарвис"}</span>
            </div>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Город / пояс</span>
              <span class={styles.kvVal}>{snap?.settings?.city || "Не задан"} · {snap?.settings?.timezone || "UTC"}</span>
            </div>
          </div>
          <div class={styles.inlineActions}>
            <button type="button" class="btn sm" onclick={() => void navigateIfNeeded("/speaker#wake")}>Микрофоны</button>
            <button type="button" class="btn sm" onclick={() => void navigateIfNeeded("/speaker#system")}>Город и язык</button>
            <button type="button" class="btn sm" onclick={() => void navigateIfNeeded("/speaker#alice")}>Режим Алисы</button>
          </div>
        {:else if step === 4}
          <p class={styles.desc}>
            Музыка и умный дом подключаются отдельными плагинами из каталога. Можно поставить только те, которыми пользуетесь.
          </p>
          <div class={styles.chips}>
            {#each OPTIONAL_EXTENSIONS as ext (ext.id)}
              {@const inst = (void rev, plInstalled(ext.id))}
              {#if inst}
                <button
                  type="button"
                  class={[styles.chip, styles.chipBtn, styles.chipOn]}
                  onclick={() => void navigateIfNeeded("/plugins/" + encodeURIComponent(ext.id))}
                >{ext.label} ✓</button>
              {:else}
                <span class={styles.chip}>{ext.label}</span>
              {/if}
            {/each}
          </div>
          <div class={styles.inlineActions}>
            <button type="button" class="btn sm" onclick={() => void navigateIfNeeded("/plugins")}>Открыть каталог</button>
            <button type="button" class="btn sm ghost" onclick={() => void navigateIfNeeded("/player")}>Открыть плеер</button>
          </div>
        {:else}
          <p class={styles.desc}>
            Базовый обзор завершён. Позже вы всегда можете вернуться к любому разделу через меню слева или открыть мастера в «Обслуживании».
          </p>
          <div class={styles.panel}>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Голос и ИИ</span>
              <span class={[styles.kvVal, connectedVoices.length ? styles.kvOk : styles.kvWarn]}>
                {connectedVoices.length ? connectedVoices.map((v) => v.name).join(", ") : "Пока не подключено"}
              </span>
            </div>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>VPN</span>
              <span class={[styles.kvVal, vpnSummary.cls]}>{vpnSummary.text}</span>
            </div>
            <div class={styles.kvRow}>
              <span class={styles.kvKey}>Плагины</span>
              <span class={styles.kvVal}>Включено: {enabledPluginCount}</span>
            </div>
          </div>
        {/if}
      </div>

      <div class={styles.foot}>
        <button type="button" class="btn sm ghost" disabled={finishing} onclick={dismiss}>
          {isReopen ? "Закрыть" : "Позже"}
        </button>
        <div class={styles.footNav}>
          {#if step > 0}
            <button type="button" class="btn sm" onclick={() => void openStep(step - 1)}>Назад</button>
          {/if}
          {#if step < TOTAL_STEPS - 1}
            <button type="button" class="btn sm primary" onclick={() => void openStep(step + 1)}>Дальше</button>
          {:else}
            <button type="button" class="btn sm primary" disabled={finishing} onclick={() => void finishTour(false)}>
              {finishing ? "Сохраняю…" : "Завершить"}
            </button>
          {/if}
        </div>
      </div>
    </aside>
  {/if}
</div>
