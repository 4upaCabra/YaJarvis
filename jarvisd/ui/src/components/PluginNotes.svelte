<script>
  import { api } from "#helpers/core.js";
  import { renderMarkdown } from "#helpers/markdown.js";

  // Свёрнуто, пока человек сам не раскроет: до этого GitHub не спрашиваем.
  let { id, source = "" } = $props();
  let loading = $state(false);
  let error = $state("");
  let items = $state.raw(null);

  async function toggled(event) {
    if (!event.currentTarget.open || items || loading) return;
    loading = true;
    error = "";
    try {
      items = (await api("GET", `/api/plugins/${encodeURIComponent(id)}/release-notes`)).items;
    } catch (reason) {
      error = reason.message;
    } finally {
      loading = false;
    }
  }
</script>

<details class="plugin-notes" ontoggle={toggled}>
  <summary>Что изменилось</summary>
  <div class="body">
    {#if loading}
      <p>Загружаю…</p>
    {:else if error}
      <p class="err">{error}</p>
    {:else if items}
      {#each items as item (item.version)}
        <b class="version">{item.version}</b>
        <div class="text">{@html renderMarkdown(item.notes)}</div>
      {:else}
        <p>Автор не описал изменения.</p>
      {/each}
    {/if}
    {#if source && (items || error)}<a href={source + "/releases"} target="_blank" rel="noopener noreferrer">Все версии на GitHub</a>{/if}
  </div>
</details>

<style>
  .plugin-notes {width:100%;min-width:0;font-size:13px}
  summary {width:max-content;max-width:100%;padding:4px 0;color:var(--ink2);cursor:pointer}
  summary:hover {color:var(--fg)}
  .body {max-height:260px;overflow:auto;scrollbar-width:thin;padding:6px 0;color:var(--ink2);line-height:1.55;overflow-wrap:anywhere}
  .body p {margin:4px 0}
  .version {display:block;margin-top:10px;color:var(--fg)}
  .version:first-child {margin-top:0}
  .text :global(:is(h3,h4,h5)) {margin:10px 0 4px;color:var(--fg);font-size:13px}
  .text :global(:is(ul,ol)) {margin:4px 0;padding-left:18px}
  .text :global(pre) {overflow-x:auto}
  a, .text :global(a) {color:var(--acc-ink);text-decoration:underline;text-underline-offset:2px}
</style>
