<script>
  import { onMount } from "svelte";
  import { icon, TELEGRAM_URL } from "#helpers/core.js";
  import { getPanel } from "#state/panelContext.js";
  import { S } from "#state/panelState.js";
  import HomeChat from "./HomeChat/HomeChat.svelte";
  import HomeLogs from "./HomeLogs/HomeLogs.svelte";
  import HomeMetrics from "./HomeMetrics/HomeMetrics.svelte";
  import HomeOverview from "./HomeOverview/HomeOverview.svelte";
  import { readOverview } from "./HomeOverview/overview.js";
  import HomePlayer from "./HomePlayer/HomePlayer.svelte";
  import HomeVolume from "./HomeVolume/HomeVolume.svelte";

  const { poll, onPoll } = getPanel();
  const supportPreference = "yajarvis.star.dismissed";
  const supportDismissedAtKey = "yajarvis.star.dismissed_at";
  const telegramPreference = "yajarvis.telegram.dismissed";
  const telegramDelayMs = 24 * 60 * 60 * 1000;
  let overview = $state.raw(readOverview(S));
  let chat = $state();
  let metrics = $state();
  let logs = $state();
  let supportDismissed = $state(readFlag(supportPreference));
  let supportDismissedAt = $state(readTimestamp(supportDismissedAtKey));
  let telegramDismissed = $state(readFlag(telegramPreference));
  let now = $state(Date.now());
  let showTelegram = $derived(supportDismissed && !telegramDismissed && now - supportDismissedAt >= telegramDelayMs);

  onMount(() => onPoll(refresh));

  function refresh() {
    now = Date.now();
    overview = readOverview(S);
    chat?.refresh();
    metrics?.refresh();
    logs?.refresh();
  }

  function readFlag(key) {
    try { return localStorage.getItem(key) === "1"; }
    catch { return false; }
  }

  function readTimestamp(key) {
    try {
      const value = Number.parseInt(localStorage.getItem(key) ?? "", 10);
      return Number.isFinite(value) && value > 0 ? value : 0;
    } catch {
      return 0;
    }
  }

  function dismissSupport() {
    supportDismissed = true;
    const ts = Date.now();
    supportDismissedAt = ts;
    now = ts;
    try {
      localStorage.setItem(supportPreference, "1");
      localStorage.setItem(supportDismissedAtKey, String(ts));
    } catch { /* Карточка в любом случае скрыта до ухода со страницы. */ }
  }

  function dismissTelegram() {
    telegramDismissed = true;
    try { localStorage.setItem(telegramPreference, "1"); }
    catch { /* Карточка в любом случае скрыта до ухода со страницы. */ }
  }
</script>

<header class="ph ph-row">
  <div>
    <h1>Главная</h1>
    <p class="sub"><span class="dot" class:on={overview.micOnline} class:off={!overview.micOnline} id="home-dot"></span><span id="home-sub">{overview.summary}</span></p>
  </div>
</header>

<HomeMetrics bind:this={metrics} />
<div class="home">
  <section class="tg" id="home-chat" aria-label="Переписка с ассистентом">
    <HomeChat {poll} bind:this={chat} />
  </section>
  <aside class="rail">
    <HomeOverview {overview} />
    {#if !supportDismissed}
      <section class="card github-support" id="github-support" aria-label="Поддержать проект">
        <button class="github-close" id="github-dismiss" type="button"
          aria-label="Больше не показывать просьбу поддержать проект" title="Больше не показывать"
          onclick={dismissSupport}>{@html icon("x")}</button>
        <span class="github-mark" aria-hidden="true">
          <svg viewBox="0 0 24 24"><path d="M9 19c-4.3 1.3-4.3-2.2-6-2.6M15 22v-3.9a3.4 3.4 0 0 0-.9-2.6c3-.3 6.2-1.5 6.2-6.9a5.4 5.4 0 0 0-1.5-3.7 5.3 5.3 0 0 0-.1-3.7S17.5.8 15 2.6a12.8 12.8 0 0 0-6 0C6.5.8 5.3 1.2 5.3 1.2a5 5 0 0 0-.1 3.7 5.4 5.4 0 0 0-1.5 3.7c0 5.4 3.2 6.2 6.2 6.9a3.4 3.4 0 0 0-.9 2.6V22"/></svg>
        </span>
        <div class="github-copy">
          <h2>Поддержать YaJarvis</h2><p>Нравится проект? Оставьте звезду на GitHub.</p>
          <a class="github-link" href="https://github.com/newfpv/YaJarvis" target="_blank" rel="noopener noreferrer">Поставить звезду {@html icon("ext")}</a>
        </div>
      </section>
    {:else if showTelegram}
      <section class="card github-support" id="telegram-support" aria-label="Telegram-канал проекта">
        <button class="github-close" id="telegram-dismiss" type="button"
          aria-label="Больше не показывать приглашение в Telegram-канал" title="Больше не показывать"
          onclick={dismissTelegram}>{@html icon("x")}</button>
        <span class="github-mark" aria-hidden="true">
          <svg viewBox="0 0 24 24"><path d="M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z"/><path d="m21.854 2.147-10.94 10.939"/></svg>
        </span>
        <div class="github-copy">
          <h2>Telegram-канал YaJarvis</h2><p>Новости релизов, обсуждения и помощь по колонке в Telegram.</p>
          <a class="github-link" href={TELEGRAM_URL} target="_blank" rel="noopener noreferrer">Подписаться {@html icon("ext")}</a>
        </div>
      </section>
    {/if}
    <HomePlayer />
    <HomeVolume />
    <HomeLogs bind:this={logs} />
  </aside>
</div>
