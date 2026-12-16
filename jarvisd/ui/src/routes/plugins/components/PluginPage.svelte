<script>
  import { goto } from "$app/navigation";
  import SettingSelect from "#components/SettingSelect.svelte";
  import ServiceEditor from "#components/ServiceEditor/ServiceEditor.svelte";
  import { reload } from "#state/panelState.js";
  import { removeConnectionPlugin, setConnectionPluginEnabled, updateConnectionPlugin } from "#state/connections.js";
  import { PL_KIND, plCatItem, plHasUpdate, plInstalled, plSize } from "#state/plugins.js";
  import PluginSettings from "../../connections/[...openKey]/components/ConnectionDialog/PluginSettings.svelte";

  let { plugin, services, panel } = $props();
  let item = $derived(plugin.item);
  let installed = $derived(item.x.inst);
  let update = $derived(plCatItem(installed));
  let toggling = $state(false);
  let meta = $derived([
    installed.version && "версия " + installed.version,
    installed.official ? "официальный" : "неофициальный",
    PL_KIND[installed.kind] || installed.kind,
    installed.size && plSize(installed.size),
    installed.author,
  ].filter(Boolean).join(" · "));

  async function toggle(next) {
    toggling = true;
    try { await setConnectionPluginEnabled(installed.id, next); }
    finally { toggling = false; }
  }

  async function remove(event) {
    const pluginId = installed.id;
    await removeConnectionPlugin(pluginId, event.currentTarget);
    if (!plInstalled(pluginId)) void goto("/plugins");
  }
</script>

<header class="ph ph-row">
  <div>
    <h1>{installed.name}</h1>
    {#if item.about}<p class="sub">{item.about}</p>{/if}
  </div>
  <div class="actions"><a class="btn sm ghost" href="/plugins">Каталог плагинов</a></div>
</header>

<section class="sec">
  <div class="sec-h"><h2>Плагин</h2></div>
  <div class="sec-b">
    <div class="f">
      <label for="plugin-enabled">Включён</label>
      <SettingSelect id="plugin-enabled" label="Плагин включён" value={!!installed.enabled} disabled={toggling} onchange={toggle} />
      <small>
        {#if installed.error}<span class="err">{installed.error}</span>
        {:else if installed.status && installed.enabled}{installed.status}
        {:else}{item.about || "Без описания"}{/if}
      </small>
    </div>
    <div class="f">
      <label for="plugin-update">Версия</label>
      {#if plHasUpdate(installed, update)}
        <button id="plugin-update" class="btn" type="button" onclick={(event) => updateConnectionPlugin(installed.id, event.currentTarget)}>Обновить до {update.version || update.release_tag}</button>
      {:else}
        <span class="ctl">Последняя</span>
      {/if}
      <small>{meta}{#if installed.homepage}{" · "}<a href={installed.homepage} target="_blank" rel="noopener">исходный код</a>{/if}</small>
    </div>
  </div>
</section>

<PluginSettings plugin={item.x} services={plugin.services} inline />

{#if item.id === "training" && installed.enabled && panel.settings.wake_training}
  <!-- Обучение живёт прямо на странице своего плагина, без отдельного раздела. -->
  {#await import("../../training/components/Training.svelte") then { default: Training }}
    <Training showRecords={Boolean(panel.settings.training_records)} />
  {:catch error}
    <p class="err">{error.message}</p>
  {/await}
{/if}

{#each services as service (service.item.id)}
  <section class="sec">
    <div class="sec-h"><h2>{service.item.name}</h2><p class:err={service.status.cls === "bad"}>{service.status.text}</p></div>
    <div class="sec-b svc-inline">
      <ServiceEditor service={service.item} state={panel} refresh={reload} />
    </div>
  </section>
{/each}

<section class="sec">
  <div class="sec-h"><h2>Удаление</h2></div>
  <div class="sec-b">
    <div class="f">
      <label for="plugin-remove">Удалить плагин</label>
      <button id="plugin-remove" class="btn ghost danger" type="button" onclick={remove}>Удалить</button>
      <small>Плагин и его настройки сотрутся с колонки. Поставить снова можно из каталога.</small>
    </div>
  </div>
</section>
