<script>
  import { onMount } from "svelte";
  import SettingRange from "#components/SettingRange.svelte";
  import { api, toast } from "#helpers/core.js";

  let { pending = new Set() } = $props();
  let data = $state(null);
  let busy = $state("");
  let active = $derived(data?.active || "");
  let threshold = $derived(data?.thresholds?.[active] ?? 81.5);

  async function load() {
    data = await api("GET", "/api/people");
  }
  onMount(() => { load().catch((error) => toast(error.message, true)); });

  async function saveThreshold(value) {
    if (busy) return;
    busy = "threshold";
    try {
      await api("PUT", "/api/settings", { bio_thresholds: { [active]: value } });
      await load();
      toast("Порог сохранён");
    } catch (error) {
      toast(error.message, true);
    } finally {
      busy = "";
    }
  }
</script>

{#if !data}
  <p class="muted" role="status"><span class="spin"></span> Загружаю настройки голоса…</p>
{:else}
  <div class="f">
    <label for="voice-threshold">Порог узнавания</label>
    <SettingRange id="voice-threshold" label="Порог узнавания" min={66} max={100} step={0.5} value={threshold}
      format={(value) => `${Number(value).toLocaleString("ru-RU")}%`} disabled={!!busy || pending.has("bio_thresholds")}
      onchange={(value) => saveThreshold(value)} />
    <small>Ниже — узнаёт чаще, но может перепутать похожие голоса.</small>
  </div>
{/if}
