<script>
  /** Свёрнутый блок. key — запоминать в браузере, открыт ли; force — раскрыть на время (например, при поиске). */
  let { title, count = "", note = "", icon = "", key = "", open = false, force = false, kind = "card", id = undefined, onchange, children } = $props();

  const storageKey = key && "yajarvis.fold." + key;
  function stored() {
    try {
      const value = storageKey && localStorage.getItem(storageKey);
      return value ? value === "1" : open;
    } catch {
      return open;
    }
  }
  let opened = $state(stored());

  function toggled(event) {
    const next = event.currentTarget.open;
    if (force || next === opened) return;
    opened = next;
    onchange?.(next);
    try {
      if (storageKey) localStorage.setItem(storageKey, next ? "1" : "0");
    } catch { /* не запомнится */ }
  }
</script>

<details {id} class={["fold", "fold-" + kind, kind === "sec" && "sec"]} open={force || opened} ontoggle={toggled}>
  <summary class:sec-h={kind === "sec"}>
    {#if icon}<span class="fold-ic">{@html icon}</span>{/if}
    <h2>{title}</h2>
    {#if count !== ""}<span class="fold-count">{count}</span>{/if}
    {#if note}<span class="fold-note">{note}</span>{/if}
    <svg class="fold-chevron" viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
  </summary>
  <div class={["fold-body", kind === "sec" && "sec-b"]}>{@render children?.()}</div>
</details>

<style>
  /* .fold > summary перебивает общие правила для details summary. */
  .fold > summary { display: flex; align-items: center; gap: 8px; width: auto; margin: 0; color: var(--fg); cursor: pointer; list-style: none; user-select: none; min-width: 0; }
  summary::-webkit-details-marker { display: none; }
  summary h2 { margin: 0; min-width: 0; }
  .fold-ic { display: grid; place-items: center; color: var(--fg3); flex: none; }
  .fold-ic :global(svg) { width: 16px; height: 16px; }
  .fold-count, .fold-note { font-size: 12px; color: var(--fg3); font-variant-numeric: tabular-nums; }
  .fold-note { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fold-chevron { flex: none; width: 16px; height: 16px; margin-left: auto; fill: none; stroke: currentColor; stroke-width: 1.5;
    color: var(--fg3); transition: transform .15s var(--ease); }
  .fold[open] > summary > .fold-chevron { transform: rotate(180deg); }

  .fold-card { border: 1px solid var(--line2); border-radius: 14px; background: var(--card); }
  .fold-card > summary { padding: 12px 16px; min-height: 48px; }
  .fold-card > summary h2 { font-size: 15px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fold-card > .fold-body { display: grid; gap: 14px; padding: 4px 16px 16px; }

  .fold-group > summary { min-height: 32px; border-radius: 8px; }
  .fold-group > summary h2 { font-size: 15px; line-height: 20px; font-weight: 600; }
  .fold-group[open] > .fold-body { padding-top: 8px; }

  .fold-sec > summary { min-height: 34px; }
  .fold-sec > summary .fold-chevron { margin-right: 4px; }
</style>
