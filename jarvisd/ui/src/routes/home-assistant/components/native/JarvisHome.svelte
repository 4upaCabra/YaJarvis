<script>
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { api, plural } from "#helpers/core.js";
  import SmartHome from "../SmartHome.svelte";
  import { svg } from "../model.js";
  import Devices from "./Devices.svelte";
  import Scenarios from "./Scenarios.svelte";

  // Одна страница: всё в одном списке, настройки — под шестерёнкой (?view=settings).
  let view = $derived(page.url.searchParams.get("view") === "settings" ? "settings" : "list");
  let section = $derived(page.url.searchParams.get("section") || "");
  let data = $state.raw(null);
  let error = $state("");
  let timer = null;

  async function load() {
    try {
      data = await api("GET", "/api/home");
      error = "";
    } catch (e) {
      error = e.message;
    }
  }

  onMount(() => {
    void load();
    const tick = () => {
      if (document.hidden || view === "settings") return;
      void load();
    };
    timer = setInterval(tick, 3000);
    return () => clearInterval(timer);
  });

  let devices = $derived(data?.devices || []);
  let zigbee = $derived(data?.zigbee || {});
  let scenarios = $derived(data?.scenarios || []);
  let onCount = $derived(devices.filter((d) => d.state?.on === true).length);
</script>

{#snippet header(ha)}
  <header class="ph">
    <div class="head">
      {#if view === "settings"}
        <h1>Настройки дома</h1>
        <div class="head-acts">
          {#if ha.plugin}
            {#if ha.url}<a class="btn ghost sm" href={ha.url} target="_blank" rel="noopener">Открыть HA {@html svg("ext", "ti")}</a>{/if}
            <button type="button" class="btn ghost sm" disabled={ha.loading} onclick={ha.refresh}>{@html svg("refresh", "ti")} Обновить</button>
          {/if}
          <a class="btn sm" href="/home-assistant">Готово</a>
        </div>
      {:else}
        <h1>Умный дом</h1>
        <a class="ib lg" href="/home-assistant?view=settings" aria-label="Настройки умного дома" title="Настройки">{@html svg("gear", "ic")}</a>
      {/if}
    </div>
    {#if view === "list"}
      {@const total = (ha.plugin ? ha.total : 0) + devices.length}
      {@const on = (ha.plugin ? ha.onCount : 0) + onCount}
      {#if ha.plugin || zigbee.available || total}
        <p class="sub">
          {#if ha.plugin}
            <span class="st" class:ok={ha.live} class:warn={!ha.live && ha.loadedOnce}>
              {ha.live ? "Home Assistant на связи" : ha.loadedOnce ? "Нет связи с Home Assistant" : "Подключаюсь…"}
            </span>
          {:else if zigbee.available}
            <span class="st" class:ok={zigbee.running} class:warn={!zigbee.running}>{zigbee.running ? "Zigbee работает" : "Zigbee не запущен"}</span>
          {/if}
          {#if total && (!ha.plugin || ha.loadedOnce)}
            <span>{total} {plural(total, "устройство", "устройства", "устройств")}{#if on}, включено {on}{/if}</span>
          {/if}
        </p>
      {/if}
    {/if}
  </header>
  {#if error && !data}
    <p class="banner-err" role="alert">Не удалось загрузить умный дом: {error}</p>
  {/if}
{/snippet}

{#snippet nativeScenarios()}
  {#if data}<Scenarios {data} reload={load} />{/if}
{/snippet}

{#snippet nativeDevices()}
  {#if data && (zigbee.available || devices.length)}
    <div class="own"><Devices {data} reload={load} /></div>
  {/if}
{/snippet}

{#snippet settingsExtra()}
  {#if data && !zigbee.available}
    <p class="note own">Zigbee: {zigbee.note || "на этой колонке модуля нет."}</p>
  {/if}
{/snippet}

<SmartHome {view} {section} {header} {nativeScenarios} nativeScenarioCount={scenarios.length} {nativeDevices} {settingsExtra} />

<style>
  .head { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .head-acts { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .head :global(.ti) { width: 14px; height: 14px; }
  .sub { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 14px; }
  .own { margin: 20px 0; }
  .banner-err { margin: 0 0 16px; padding: 10px 14px; border-radius: 10px; background: var(--bad-soft); color: var(--bad);
    border: 1px solid color-mix(in srgb, var(--bad) 40%, transparent); font-size: 13px; }
</style>
