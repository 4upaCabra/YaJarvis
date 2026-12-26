<script>
  import { untrack } from "svelte";
  import { api, toast } from "#helpers/core.js";
  import { musicData } from "#state/player.js";

  const endpoint = "/api/youtube/replacements";
  let open = $state(false);
  let busy = $state(false);
  let result = $state.raw(null);
  let error = $state("");
  let editing = $state("");
  let original = $state("");
  let replacement = $state("");
  let names = $state.raw({});

  $effect(() => {
    if (!open || busy) return;
    const request = new AbortController();
    error = "";
    void api("GET", endpoint, undefined, { signal: request.signal })
      .then(data => { result = data; })
      .catch(cause => { if (!request.signal.aborted) error = cause.message; });
    return () => request.abort();
  });

  $effect(() => {
    if (!open || !result) return;
    const ids = [...new Set(result.items.flatMap(item => [
      item.title ? null : item.id, item.replacement,
    ]).filter(id => id && !untrack(() => Object.hasOwn(names, id))))];
    const request = new AbortController();
    void loadNames(ids, request.signal);
    return () => request.abort();
  });

  async function loadNames(ids, signal) {
    for (let i = 0; i < ids.length && !signal.aborted; i += 3) {
      await Promise.all(ids.slice(i, i + 3).map(async id => {
        let title = null;
        try {
          const data = await api("GET", `/api/youtube/search?q=${encodeURIComponent(id)}`, undefined, { signal });
          const item = data.items?.find(item => item.ID === id);
          if (item?.Title && item.Title !== id) title = item.Title;
        } catch { /* Ссылка доступна и без метаданных. */ }
        if (!signal.aborted) names = { ...names, [id]: title };
      }));
    }
  }

  function edit(item) {
    editing = item?.id || "";
    original = editing;
    replacement = item?.replacement || "";
  }

  async function save(id, marked) {
    if (busy) return;
    busy = true;
    try {
      result = await api("POST", endpoint, { id, marked, replacement: marked ? replacement : "" });
      if (marked || id === editing) edit();
      toast(marked ? "Отметка сохранена" : "Отметка снята");
      void musicData();
    } catch (cause) {
      toast(cause.message, true);
    } finally {
      busy = false;
    }
  }
</script>

{#snippet video(id, title, author)}
  {@const url = `https://www.youtube.com/watch?v=${id}`}
  <strong>{title || names[id] || (names[id] === null ? "Название недоступно" : "Загружаю название…")}</strong>
  {#if author}<small>{author}</small>{/if}
  <a href={url} target="_blank" rel="noopener">{url}</a>
{/snippet}

<details class="plg-spoiler" bind:open>
  <summary>Замены YouTube</summary>
  <div class="plg-spoiler-body">
    {#if error}
      <p role="alert">{error}</p>
    {:else if !result}
      <p role="status">Загружаю замены…</p>
    {:else}
      <form onsubmit={(event) => { event.preventDefault(); void save(original, true); }}>
        <label>
          Исходное видео
          <input required maxlength="2048" placeholder="Ссылка или ID YouTube"
            bind:value={original} readonly={Boolean(editing)} disabled={busy}>
        </label>
        <label>
          Версия без цензуры
          <input maxlength="2048" placeholder="Пусто для автопоиска" bind:value={replacement} disabled={busy}>
        </label>
        <div class="actions">
          <button type="submit" class="btn sm" disabled={busy}>{editing ? "Сохранить изменения" : "Добавить отметку"}</button>
          {#if editing}
            <button type="button" class="btn sm" disabled={busy} onclick={() => edit()}>Отмена</button>
          {/if}
        </div>
      </form>
      {#if result.items.length}
        <ul aria-label="Сохранённые замены">
          {#each result.items as item (item.id)}
            <li>
              <dl>
                <div>
                  <dt>Исходный трек</dt>
                  <dd>{@render video(item.id, item.title, item.author)}</dd>
                </div>
                <div>
                  <dt>Замена</dt>
                  <dd>
                    {#if item.replacement}
                      {@render video(item.replacement, null, null)}
                    {:else}
                      <strong>Автопоиск</strong>
                    {/if}
                  </dd>
                </div>
              </dl>
              <div class="actions">
                <button type="button" class="btn sm" disabled={busy} onclick={() => edit(item)}>Изменить</button>
                <button type="button" class="btn sm" disabled={busy} onclick={() => save(item.id, false)}>Снять отметку</button>
              </div>
            </li>
          {/each}
        </ul>
      {:else}
        <p>Сохранённых замен пока нет.</p>
      {/if}
    {/if}
  </div>
</details>

<style>
  form, label, li, dd { display: grid; gap: 5px; min-width: 0; }
  ul { margin-block: 12px 0; }
  form { gap: 8px; }
  label input { width: 100%; }
  .actions { display: flex; flex-wrap: wrap; gap: 6px; }
  ul { padding: 0; list-style: none; }
  li { border-top: 1px solid var(--line); padding-block: 10px; gap: 10px; }
  dl { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 220px), 1fr)); gap: 12px; margin: 0; }
  dt, small { color: var(--fg3); }
  dd { margin: 0; overflow-wrap: anywhere; }
  dd a { font-size: .85em; }
</style>
