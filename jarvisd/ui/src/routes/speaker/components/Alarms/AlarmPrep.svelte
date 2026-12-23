<script>
  // Свет и шторы перед будильником и сводка после него; по умолчанию всё выключено.
  import SettingSelect from "#components/SettingSelect.svelte";
  import { api } from "#helpers/core.js";

  let { settings, pending, saveToggle } = $props();

  let prep = $derived({ minutes: 15, devices: [], summary: false, ...settings.alarm_prep });
  let found = $state.raw(null);
  let configured = $state(true);
  let status = $derived([
    prep.devices.length ? `свет и шторы за ${prep.minutes} мин` : "",
    prep.summary ? "сводка" : "",
  ].filter(Boolean).join(", ") || "выключено");

  // Ворота, гараж и замок в списке не появляются; ядро проверяет это же перед выполнением.
  const gate = /gate|garage|ворот|гараж|калитк|замок/i;
  const nameOf = (e) => e.attributes?.friendly_name || e.entity_id;
  function fits(e) {
    const domain = e.entity_id.split(".")[0];
    if (!["cover", "light", "switch", "input_boolean"].includes(domain)) return false;
    if (domain === "cover" && ["garage", "gate", "door"].includes(e.attributes?.device_class)) return false;
    return domain === "light" || !gate.test(`${e.entity_id} ${nameOf(e)}`);
  }

  async function load(event) {
    if (!event.currentTarget.open || found) return;
    try {
      const data = await api("GET", "/api/home-assistant");
      configured = data.configured;
      found = (data.entities || []).filter(fits).sort((a, b) =>
        a.entity_id.split(".")[0].localeCompare(b.entity_id.split(".")[0]) || nameOf(a).localeCompare(nameOf(b), "ru"));
    } catch {
      found = [];
    }
  }

  function save(patch) {
    saveToggle("alarm_prep", { ...prep, ...patch }, "Настройки сохранены", "");
  }

  function toggleDevice(id, on) {
    save({ devices: on ? [...prep.devices, id] : prep.devices.filter((d) => d !== id) });
  }
</script>

<details class="sec" ontoggle={load}>
  <summary class="sec-h">
    <h2>Перед будильником и после</h2>
    <p>{status[0].toUpperCase() + status.slice(1)}</p>
  </summary>
  <div class="sec-b">
    {#if found?.length}
      <div class="f">
        <label for="prep-minutes">Свет и шторы заранее</label>
        <select id="prep-minutes" value={prep.minutes} disabled={pending.has("alarm_prep")}
          onchange={(e) => save({ minutes: Number(e.currentTarget.value) })}>
          {#each [5, 10, 15, 20, 30, 45, 60] as minutes (minutes)}<option value={minutes}>за {minutes} мин</option>{/each}
        </select>
      </div>
      <details>
        <summary>Что включить и открыть{prep.devices.length ? ` · ${prep.devices.length}` : ""}</summary>
        <div class="checks">
          {#each found as e (e.entity_id)}
            <label class="check">
              <input type="checkbox" checked={prep.devices.includes(e.entity_id)} disabled={pending.has("alarm_prep")}
                onchange={(event) => toggleDevice(e.entity_id, event.currentTarget.checked)}>
              <span class="body">{nameOf(e)}</span>
            </label>
          {/each}
        </div>
      </details>
    {:else if found && !configured}
      <p class="muted">Свет и шторы — после подключения Home Assistant.</p>
    {/if}
    <div class="f">
      <label for="prep-summary">Сводка после выключения</label>
      <SettingSelect id="prep-summary" label="Сводка после выключения" value={prep.summary}
        disabled={pending.has("alarm_prep")} onchange={(summary) => save({ summary })} />
      <small>Время, погода и напоминания на сегодня.</small>
    </div>
  </div>
</details>

<style>
  summary h2 {display:inline}
</style>
