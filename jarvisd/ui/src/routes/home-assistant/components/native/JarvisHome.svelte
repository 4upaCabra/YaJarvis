<script>
  import { onMount } from "svelte";
  import { api, plural } from "#helpers/core.js";
  import SmartHome from "../SmartHome.svelte";
  import Devices from "./Devices.svelte";
  import Scenarios from "./Scenarios.svelte";

  const TABS = [
    ["devices", "Устройства"],
    ["scenarios", "Сценарии"],
    ["ha", "Home Assistant"],
  ];

  let tab = $state("devices");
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
      if (document.hidden || tab === "ha") return;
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

<header class="ph">
  <h1>Умный дом</h1>
  <p class="sub">
    {#if zigbee.running}
      <span class="st ok">Zigbee работает</span>
    {:else if zigbee.available}
      <span class="st warn">Zigbee не запущен</span>
    {:else}
      <span>Свои устройства, сценарии и Home Assistant</span>
    {/if}
    {#if devices.length}
      <span class="sep">·</span>
      <span>{devices.length} {plural(devices.length, "устройство", "устройства", "устройств")}{#if onCount}, включено {onCount}{/if}</span>
    {/if}
  </p>
  <div class="seg ph-tabs" role="tablist" aria-label="Разделы умного дома">
    {#each TABS as [id, label] (id)}
      <button type="button" class:on={tab === id} role="tab" aria-selected={tab === id} onclick={() => tab = id}>
        {label}{#if id === "scenarios" && scenarios.length}<small>{scenarios.length}</small>{/if}
      </button>
    {/each}
  </div>
</header>

{#if error && !data}
  <p class="banner-err" role="alert">Не удалось загрузить умный дом: {error}</p>
{/if}

{#if tab === "devices"}
  {#if data}<Devices {data} reload={load} />{/if}
{:else if tab === "scenarios"}
  {#if data}<Scenarios {data} reload={load} />{/if}
{:else}
  <SmartHome embedded={true} />
{/if}

<style>
  .sub { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .sep { color: var(--fg3); }
  .banner-err { margin: 0 0 16px; padding: 10px 14px; border-radius: 10px; background: var(--bad-soft); color: var(--bad);
    border: 1px solid color-mix(in srgb, var(--bad) 40%, transparent); font-size: 13px; }
</style>
