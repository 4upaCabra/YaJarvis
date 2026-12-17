<script>
  // Всё расписание (будильники, таймеры, напоминания, мелодия) — окном поверх главной.
  import { onMount } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, icon, toast } from "#helpers/core.js";
  import { S, reload } from "#state/panelState.js";
  import Alarms from "../speaker/components/Alarms/Alarms.svelte";

  let { tab = "alarm", onClose } = $props();

  const controller = new AbortController();
  const pending = new SvelteSet();
  let dialog;
  let writes = Promise.resolve();
  let panel = $state.raw(S);
  let settings = $derived(panel.settings);
  let alarmSound = $derived(panel.standalone?.alarm_sound || { custom: false });
  // svelte-ignore state_referenced_locally
  let schedulePage = $state(tab);

  onMount(() => {
    dialog.showModal();
    // Без close() при размонтировании: иначе onclose вернул бы на главную при уходе со страницы.
    return () => controller.abort();
  });

  async function refresh() {
    await reload();
    panel = S;
  }

  function saveToggle(key, value, onMessage, offMessage) {
    if (pending.has(key)) return;
    pending.add(key);
    writes = writes.then(async () => {
      await api("PUT", "/api/settings", { [key]: value });
      panel = { ...panel, settings: { ...settings, [key]: value } };
      await refresh();
      if (!controller.signal.aborted) toast(value ? onMessage : offMessage);
    }).catch((error) => {
      if (!controller.signal.aborted) toast(error.message, true);
    }).finally(() => pending.delete(key));
  }
</script>

<dialog class="schedule-sheet" aria-labelledby="schedule-sheet-title" bind:this={dialog} onclose={onClose}
  onclick={(e) => { if (e.target === dialog) dialog.close(); }}>
  <header>
    <h2 id="schedule-sheet-title">Расписание</h2>
    <button type="button" class="close" aria-label="Закрыть" onclick={() => dialog.close()}>{@html icon("x")}</button>
  </header>
  <div class="body settings-list" data-section="alarms">
    <Alarms bind:page={schedulePage} {settings} {pending} {saveToggle} defaultSound={alarmSound} onRefresh={refresh} />
  </div>
</dialog>

<style>
  :global(body:has(dialog.schedule-sheet[open])) {overflow:hidden}
  dialog.schedule-sheet {
    position:fixed;inset:0;margin:auto;padding:0;width:min(640px,calc(100vw - 24px));max-width:none;
    max-height:calc(100dvh - 24px);overflow:auto;overscroll-behavior:contain;scrollbar-width:none;
    color:var(--fg);background:var(--bg);border:1px solid #ffffff1a;border-radius:22px;box-shadow:0 20px 85px #0008;
  }
  dialog.schedule-sheet::backdrop {background:#08080d99;backdrop-filter:blur(8px)}
  header {
    position:sticky;top:0;z-index:2;display:flex;align-items:center;justify-content:space-between;gap:8px;
    padding:16px 16px 10px 22px;background:var(--bg);
  }
  header h2 {margin:0;font:650 19px/1.3 var(--sans)}
  .close {
    display:inline-flex;align-items:center;justify-content:center;width:40px;height:40px;border:0;border-radius:12px;
    color:var(--fg2);background:none;cursor:pointer;
  }
  .close:hover {color:var(--fg);background:#ffffff0d}
  .close :global(.ic) {width:18px;height:18px}
  .body {display:flex;flex-direction:column;gap:16px;padding:4px clamp(12px,3.5vw,22px) 22px;container-type:inline-size}
  .body > :global(.schedule-section) {display:flex;flex-direction:column;gap:16px}
</style>
