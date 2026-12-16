<script>
  let { overview } = $props();
  let missing = $derived(overview.steps.filter(step => !step.done));
</script>

{#if missing.length}
  <nav aria-label="Завершить настройку">
    {#each missing as step (step.title)}<a href={step.href} title={step.text}>{step.title}</a>{/each}
  </nav>
{/if}

<style>
  nav {display:flex;flex-wrap:wrap;justify-content:center;gap:6px}
  a {font-size:12px;padding:6px 9px;border-radius:10px;background:var(--raise);color:var(--acc-ink);text-decoration:none}
</style>
