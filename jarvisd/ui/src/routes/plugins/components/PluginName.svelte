<script>
  import { plSourceUrl } from "#state/plugins.js";

  let { plugin } = $props();
  let url = $derived(plSourceUrl(plugin));
</script>

{#if url}
  <a href={url} target="_blank" rel="noopener noreferrer" title="Открыть репозиторий на GitHub">{plugin.name}</a>
{:else}
  {plugin.name}
{/if}

<style>
  a {overflow-wrap:anywhere;text-underline-offset:.2em}
  a:is(:hover,:focus-visible) {color:var(--acc-ink);text-decoration:underline}
</style>
