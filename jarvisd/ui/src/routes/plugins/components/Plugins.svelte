<script>
  // «Плагины»: каталог (без id) или страница установленного плагина (с id).
  // Окно остаётся только для предупреждения о неофициальных плагинах.
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { bindConnections, closeConnectionDialog, connShowInline, getService } from "#state/connections.js";
  import { speaker } from "#state/panelState.js";
  import PluginWarning from "../../connections/[...openKey]/components/ConnectionDialog/PluginWarning.svelte";
  import Catalog from "./Catalog.svelte";
  import PluginPage from "./PluginPage.svelte";

  let { id = "" } = $props();
  let modal = $state();
  let catalog = $state.raw(null);
  let inline = $state.raw(null);
  let warning = $state.raw(null);
  let phase = $state("hidden");

  onMount(() => bindConnections(modal,
    (next) => {
      catalog = next;
      if (id && inline?.item?.x?.inst?.id !== id) connShowInline(id);
    },
    (next) => {
      if (!next) warning = null;
      else if (next.warning) warning = next.warning;
      else if (next.item) {
        warning = null;
        inline = next;
      }
    },
    (next) => { phase = next; },
    "",
    {
      warningOnly: true,
      onUploaded: (uploaded) => goto("/plugins/" + encodeURIComponent(uploaded.id)),
    },
  ));

  let plugin = $derived(id && inline?.item?.x?.inst?.id === id ? inline : null);
  let services = $derived(($speaker && plugin?.services || []).map((service) => getService(service.id)).filter(Boolean));
</script>

{#if id}
  {#if plugin}
    <PluginPage {plugin} {services} panel={$speaker} />
  {:else if catalog}
    <header class="ph"><h1>{id}</h1></header>
    <p class="muted">Плагин не найден. Возможно, его удалили — загляните в <a class="lnk" href="/plugins">каталог</a>.</p>
  {:else}
    <header class="ph"><h1>{id}</h1></header>
    <p class="muted">Загружаю…</p>
  {/if}
{:else}
  <Catalog {catalog} />
{/if}

<div class="modal" class:hidden={phase === "hidden" || !warning} class:in={phase === "in"} class:out={phase === "out"}
  role="dialog" aria-modal="true" bind:this={modal}>
  <div class="modal-bg" role="presentation" data-close onclick={closeConnectionDialog}></div>
  <div class="modal-card cn-card" id="cn-card">
    {#if warning}<PluginWarning {warning} close={closeConnectionDialog} />{/if}
  </div>
</div>
