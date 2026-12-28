<script>
  import { SCENARIO, svg } from "./model.js";

  let { plan, entities, busy = false, error = "", onclose, onapply, onrefresh } = $props();
  let dialog;
  let results;
  let tab = $state("changes");
  let group = $state("show");
  let query = $state("");

  function resetScroll() {
    if (results) results.scrollTop = 0;
  }

  $effect(() => {
    if (!dialog) return;
    if (plan && !dialog.open) dialog.showModal();
    if (!plan && dialog.open) dialog.close();
  });

  $effect(() => {
    if (!plan) return;
    group = plan.show.length ? "show" : "hide";
    query = "";
    resetScroll();
  });

  let catalog = $derived.by(() => new Map((entities || []).map((e) => [e.entity_id, e])));
  let resultIds = $derived.by(() => {
    if (!plan || !entities) return null;
    const visible = new Set(entities.filter((e) => !e.excluded && !e.hidden_in_ha).map((e) => e.entity_id));
    for (const id of plan.hide) visible.delete(id);
    for (const id of plan.show) visible.add(id);
    return [...visible];
  });

  function nameOf(id) {
    const e = catalog.get(id);
    return e?.name || e?.ha_name || e?.attributes?.friendly_name || id;
  }

  function roomOf(id) {
    const e = catalog.get(id);
    return e?.area || e?.ha_area || "";
  }

  let duplicateNames = $derived.by(() => {
    const ids = new Set([...(catalog.keys()), ...(plan?.show || []), ...(plan?.hide || [])]);
    const seen = new Set();
    const duplicates = new Set();
    for (const id of ids) {
      const name = nameOf(id).toLocaleLowerCase("ru");
      if (seen.has(name)) duplicates.add(name);
      seen.add(name);
    }
    return duplicates;
  });

  function matches(id) {
    const q = query.trim().toLocaleLowerCase("ru");
    return !q || [nameOf(id), roomOf(id), id].some((s) => s.toLocaleLowerCase("ru").includes(q));
  }

  function sorted(ids) {
    return [...ids].sort((a, b) => nameOf(a).localeCompare(nameOf(b), "ru") || a.localeCompare(b));
  }

  let showIds = $derived(sorted(plan?.show || []));
  let hideIds = $derived(sorted(plan?.hide || []));
  let afterIds = $derived(resultIds && sorted(resultIds));
  let groupIds = $derived(group === "show" ? showIds : hideIds);
  let needsSearch = $derived(tab === "changes" ? groupIds.length > 8 : (afterIds?.length || 0) > 8);

  function selectTab(next) {
    if (next === tab) return;
    tab = next;
    query = "";
    resetScroll();
  }

  function selectGroup(next) {
    if (next === group) return;
    group = next;
    query = "";
    resetScroll();
  }

  function tabKey(ev) {
    const next = { ArrowLeft: tab === "changes" ? "after" : "changes", ArrowRight: tab === "changes" ? "after" : "changes", Home: "changes", End: "after" }[ev.key];
    if (!next) return;
    ev.preventDefault();
    selectTab(next);
    dialog.querySelector("#assist-tab-" + next)?.focus();
  }

  function close() {
    if (!busy) dialog.close();
  }
</script>

{#snippet rows(ids)}
  <ul class="entries">
    {#each ids as id (id)}
      <li>
        <div class="entry-name">{nameOf(id)}</div>
        <div class="entry-meta">
          <span>{SCENARIO.includes(id.split(".")[0]) ? "Сценарий" : "Сущность"}</span>
          {#if roomOf(id)}<span>{roomOf(id)}</span>{/if}
        </div>
        {#if nameOf(id) !== id && duplicateNames.has(nameOf(id).toLocaleLowerCase("ru"))}
          <code>{id}</code>
        {/if}
      </li>
    {/each}
  </ul>
{/snippet}

<dialog bind:this={dialog} aria-labelledby="assist-title" aria-describedby="assist-scope"
  oncancel={(ev) => { if (busy) ev.preventDefault(); }}
  onclose={() => { tab = "changes"; query = ""; onclose(); }}
  onclick={(ev) => { if (ev.target === dialog) close(); }}>
  {#if plan}
    <div class="sheet">
      <header>
        <div>
          <h2 id="assist-title">Импорт из Assist</h2>
          <p id="assist-scope">Изменится только видимость в Джарвисе. Настройки Home Assistant останутся прежними.</p>
        </div>
        <button type="button" class="btn ghost close" aria-label="Закрыть" disabled={busy} onclick={close}>{@html svg("x")}</button>
      </header>

      {#if plan.exposed === 0}
        <p class="warning" role="status">Список Assist пуст. {hideIds.length ? "Все сущности, доступные для импорта, будут скрыты в Джарвисе." : "Доступные для импорта сущности уже скрыты."}</p>
      {/if}

      <div class="tabs" role="tablist" aria-label="Предпросмотр импорта">
        <button type="button" id="assist-tab-changes" role="tab" aria-selected={tab === "changes"}
          aria-controls="assist-panel" tabindex={tab === "changes" ? 0 : -1}
          onclick={() => selectTab("changes")} onkeydown={tabKey}>Изменения</button>
        <button type="button" id="assist-tab-after" role="tab" aria-selected={tab === "after"}
          aria-controls="assist-panel" tabindex={tab === "after" ? 0 : -1}
          onclick={() => selectTab("after")} onkeydown={tabKey}>После импорта</button>
      </div>

      {#if tab === "changes" && (showIds.length || hideIds.length)}
        <div class="directions" role="group" aria-label="Направление изменений">
          <button type="button" class="direction" aria-pressed={group === "show"} onclick={() => selectGroup("show")}>
            <span class="mark" aria-hidden="true">{@html svg("plus")}</span>
            <span>Станут видны</span><strong>{showIds.length}</strong>
          </button>
          <button type="button" class="direction hiding" aria-pressed={group === "hide"} onclick={() => selectGroup("hide")}>
            <span class="mark" aria-hidden="true">{@html svg("eyeOff")}</span>
            <span>Будут скрыты</span><strong>{hideIds.length}</strong>
          </button>
        </div>
      {/if}

      {#if needsSearch}
        <label class="search">
          {@html svg("search")}
          <input type="search" bind:value={query} oninput={resetScroll}
            placeholder="Имя, комната или ID" aria-label="Поиск в текущем списке">
        </label>
      {/if}

      <div class="results" bind:this={results} id="assist-panel" role="tabpanel" tabindex="0" aria-labelledby={"assist-tab-" + tab}>
        {#if tab === "changes"}
          {#if showIds.length || hideIds.length}
            {@const filtered = groupIds.filter(matches)}
            {#if !groupIds.length}
              <p class="empty">Нет изменений в этой группе.</p>
            {:else if filtered.length}
              <section class="group" aria-label={group === "show" ? "Станут видны" : "Будут скрыты"}>
                {@render rows(filtered)}
              </section>
            {:else}
              <p class="empty">Поиск ничего не нашёл.</p>
            {/if}
          {:else}
            <p class="empty">Изменений нет. Видимость уже соответствует доступу Assist.</p>
          {/if}
        {:else if afterIds}
          <section class="group">
            <h3><span class="mark" aria-hidden="true">{@html svg("check")}</span>Ожидаемая видимость<span class="count">{afterIds.length}</span></h3>
            {#if afterIds.length === 0}
              <p class="empty">После импорта видимых сущностей не будет.</p>
            {:else if afterIds.some(matches)}
              {@render rows(afterIds.filter(matches))}
            {:else}
              <p class="empty">Поиск ничего не нашёл.</p>
            {/if}
          </section>
        {:else}
          <p class="empty">Каталог недоступен или пуст. Изменения можно проверить по ID во вкладке «Изменения».</p>
          <button type="button" class="btn ghost" disabled={busy} onclick={onrefresh}>Обновить предпросмотр</button>
        {/if}
      </div>

      {#if query && (showIds.length || hideIds.length)}
        <p class="search-note">Поиск скрывает строки. Применятся все изменения.</p>
      {/if}
      {#if error}<p class="warning" role="alert">{error}</p>{/if}
      <footer>
        <button type="button" class="btn ghost" disabled={busy} onclick={close}>{plan.show.length || plan.hide.length ? "Отмена" : "Закрыть"}</button>
        {#if error}
          <button type="button" class="btn ghost" disabled={busy} onclick={onrefresh}>Обновить</button>
        {/if}
        {#if plan.show.length || plan.hide.length}
          <button type="button" class="btn primary" disabled={busy} onclick={onapply}>{busy ? "Подождите…" : "Применить все изменения"}</button>
        {/if}
      </footer>
    </div>
  {/if}
</dialog>

<style>
  dialog { box-sizing: border-box; width: min(520px, calc(100vw - 24px)); max-width: none; max-height: min(760px, calc(100dvh - 24px));
    margin: auto; padding: 0; border: 1px solid var(--line3); border-radius: 18px; background: var(--card); color: var(--fg);
    box-shadow: 0 16px 60px rgb(0 0 0 / .35); overflow: hidden; }
  dialog::backdrop { background: rgb(5 5 8 / .65); }
  .sheet { display: flex; flex-direction: column; gap: 14px; padding: 20px; max-height: min(760px, calc(100dvh - 26px)); }
  .sheet > :not(.results) { flex-shrink: 0; }
  header { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; }
  header > div { min-width: 0; }
  h2 { font-size: 21px; line-height: 1.25; margin: 0 0 6px; }
  header p { margin: 0; color: var(--fg2); font-size: 13px; line-height: 1.45; }
  .close { flex: none; width: 36px; height: 36px; padding: 0; }
  .close :global(.i), .mark :global(.i), .search :global(.i) { width: 18px; height: 18px; }
  .warning { margin: 0; padding: 10px 12px; border: 1px solid color-mix(in srgb, var(--warn) 45%, transparent);
    border-radius: 10px; background: color-mix(in srgb, var(--warn) 10%, var(--card)); color: var(--fg); font-size: 13px; }
  .tabs { display: flex; gap: 4px; background: var(--bg); border: 1px solid var(--line2); border-radius: 12px; padding: 4px; }
  .tabs button { flex: 1; min-height: 38px; padding: 5px 8px; border: 1px solid transparent; border-radius: 8px; background: none;
    color: var(--fg2); cursor: pointer; font-weight: 600; }
  .tabs button[aria-selected="true"] { background: var(--raise2); border-color: var(--line3); color: var(--fg); }
  .directions { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .direction { display: grid; grid-template-columns: 24px minmax(0, 1fr); align-items: center; gap: 2px 6px; padding: 8px;
    border: 1px solid var(--line2); border-radius: 10px; background: var(--bg); color: var(--fg2); text-align: left; cursor: pointer; }
  .direction[aria-pressed="true"] { border-color: var(--acc); background: var(--acc-soft); color: var(--fg); }
  .direction > span:not(.mark) { font-size: 13px; font-weight: 600; line-height: 1.25; }
  .direction strong { grid-column: 2; color: var(--fg); font-size: 19px; line-height: 1.2; font-variant-numeric: tabular-nums; }
  .search { display: flex; gap: 8px; align-items: center; padding: 0 10px; border: 1px solid var(--line2); border-radius: 10px;
    background: var(--bg); color: var(--fg2); }
  .search input { width: 100%; min-width: 0; height: 38px; border: 0; background: transparent; padding: 0; color: var(--fg); }
  .results { min-height: 0; overflow-y: auto; overscroll-behavior: contain; }
  .results > button { margin-top: 8px; }
  .group { border: 1px solid var(--line2); border-radius: 12px; overflow: hidden; background: var(--bg); }
  h3 { display: flex; align-items: center; gap: 8px; margin: 0; padding: 9px 10px; font-size: 14px; color: var(--fg); }
  .mark { display: grid; place-items: center; flex: none; color: var(--ok); background: var(--ok-soft); border-radius: 8px; width: 28px; height: 28px; }
  .hiding .mark { color: var(--warn); background: color-mix(in srgb, var(--warn) 14%, var(--bg)); }
  .count { margin-left: auto; color: var(--fg2); font-size: 13px; font-variant-numeric: tabular-nums; }
  .entries { list-style: none; padding: 0; margin: 0; }
  .entries li { padding: 8px 12px; border-top: 1px solid var(--line); overflow-wrap: anywhere; }
  .entry-name { color: var(--fg); font-weight: 600; font-size: 14px; line-height: 1.35; }
  .entry-meta { display: flex; flex-wrap: wrap; gap: 2px 8px; color: var(--fg2); font-size: 12px; line-height: 1.4; }
  .entry-meta span + span::before { content: "·"; margin-right: 6px; }
  code { color: var(--fg2); font: 11px/1.4 var(--mono); }
  .empty { margin: 0; padding: 10px 12px; color: var(--fg2); font-size: 13px; }
  .search-note { margin: 0; color: var(--fg2); font-size: 12px; line-height: 1.4; }
  footer { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; }
  footer button { min-height: 40px; }
  @media (max-width: 400px) {
    dialog { width: calc(100vw - 16px); max-height: calc(100dvh - 16px); border-radius: 14px; }
    .sheet { padding: 14px; gap: 12px; max-height: calc(100dvh - 18px); }
    .direction { grid-template-columns: 20px minmax(0, 1fr); gap: 2px 4px; padding: 7px; }
    .direction .mark { width: 20px; height: 24px; }
    .direction > span:not(.mark) { font-size: 12px; }
    footer button { flex: 1 1 auto; min-width: 0; padding: 6px 10px; }
  }
</style>
