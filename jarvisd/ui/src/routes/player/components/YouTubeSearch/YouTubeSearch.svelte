<script>
  import { onMount } from "svelte";
  import { icon, toast } from "#helpers/core.js";
  import { speaker } from "#state/panelState.js";
  import {
    clockStr,
    music,
    musicSearch,
    playMusicAction,
    setMusicLike,
    subscribeLikes,
    subscribeMusic, providerLikes,
  } from "#state/player.js";
  import qStyles from "../PlayerQueue/PlayerQueue.module.css";
  import styles from "./YouTubeSearch.module.css";

  let musicState = $state.raw(null);
  let {source, sources = [], query = $bindable(""), embed = false} = $props();
  let lastQuery = $state("");
  let ytKind = $state("all");
  let ymKind = $state("all");
  let failedArt = $state({});
  let sort = $state("relevance");
  let date = $state("");
  let duration = $state("");
  let live = $state(false);
  let filtersDialog = $state();
  let draft = $state({ date: "", duration: "", live: false });
  let filterCount = $derived([date, duration, live].filter(Boolean).length);

  function openFilters() {
    draft = { date, duration, live };
    filtersDialog.showModal();
  }

  function applyFilters(event) {
    event.preventDefault();
    filtersDialog.close();
    if (date === draft.date && duration === draft.duration && live === draft.live) return;
    ({ date, duration, live } = draft);
    onFilterChange();
  }

  // Service identity stays stable even when a provider fails or returns no hits.
  function serviceTone(id) {
    if (id === "youtube") return 0.026;
    if (id === "yandex-music") return 0.066;
    const i = sources.filter(s => !["youtube", "yandex-music"].includes(s.id)).findIndex(s => s.id === id);
    return [0.046, 0.085, 0.015, 0.056][Math.max(0, i) % 4];
  }
  let items = $state.raw([]);
  let loading = $state(false);
  let error = $state("");
  let busy = $state(false);
  let likedSet = $state.raw(new Set());
  let ymLikedOverrides = $state.raw({});
  let searchSeq = 0;
  let searchCtrl = null;

  let activeSourceId = $derived(source?.id || "");
  let activeSourceName = $derived(source?.name || activeSourceId);
  let isYoutubeSource = $derived(activeSourceId === "youtube");
  let isYandexMusicSource = $derived(activeSourceId === "yandex-music");

  let youtubeSigned = $derived(
    Boolean($speaker?.youtube?.plugin && ($speaker?.youtube?.account?.signed_in || $speaker?.youtube?.set)),
  );
  let hasFilters = $derived(isYandexMusicSource && ymKind !== "all");

  onMount(() => {
    if (query.trim()) void runSearch(query);
    const unsubMusic = subscribeMusic((snapshot) => {
      musicState = snapshot;
    });
    const unsubLikes = subscribeLikes((ids) => {
      likedSet = new Set(ids);
    });
    return () => {
      searchCtrl?.abort();
      unsubMusic();
      unsubLikes();
    };
  });

  async function runSearch(raw = query) {
    const q = String(raw || "").trim();
    const sourceId = activeSourceId;
    if (!q || !sourceId) return;
    lastQuery = q;
    searchCtrl?.abort();
    const ctrl = new AbortController();
    searchCtrl = ctrl;
    const seq = ++searchSeq;
    loading = true;
    error = "";
    try {
      if (sourceId === "all") {
        const results = await Promise.allSettled(sources.map(({ id }) =>
          musicSearch({ source: id, q, type: "all" }, { signal: ctrl.signal })));
        if (seq !== searchSeq || ctrl.signal.aborted) return;
        const failed = [];
        const groups = results.map((result, i) => {
          if (result.status === "fulfilled") return result.value.items;
          failed.push(sources[i].name || sources[i].id);
          return [];
        });
        // Interleave by rank so one catalogue never hides the others.
        items = Array.from({ length: Math.max(0, ...groups.map(g => g.length)) },
          (_, i) => groups.map(g => g[i]).filter(Boolean)).flat();
        if (failed.length) error = "Не удалось выполнить поиск в " + failed.join(", ");
        return;
      }
      const data = await musicSearch(
        {
          source: sourceId,
          q,
          type: isYoutubeSource ? ytKind : isYandexMusicSource ? ymKind : "",
          ...(isYoutubeSource ? { sort, date, duration, live } : {}),
        },
        { signal: ctrl.signal },
      );
      if (seq !== searchSeq) return;
      items = data.items;
    } catch (failure) {
      if (ctrl.signal.aborted || seq !== searchSeq) return;
      error = failure?.message || "Не удалось выполнить поиск";
    } finally {
      if (seq === searchSeq) loading = false;
    }
  }

  function submit(event) {
    event.preventDefault();
    void runSearch(query);
  }

  function onFilterChange() {
    const activeQuery = query.trim() || lastQuery;
    if (activeQuery) {
      void runSearch(activeQuery);
    }
  }

  function resetFilters() {
    ymKind = "all";
    onFilterChange();
  }

  function clearSearch() {
    searchCtrl?.abort();
    searchSeq++;
    query = "";
    lastQuery = "";
    items = [];
    error = "";
    loading = false;
  }

  function itemKind(item) {
    if (item?.kind) return item.kind;
    return "track";
  }

  function isContainerItem(item) {
    const k = itemKind(item);
    return k === "playlist" || k === "album";
  }

  function itemSource(item) { return item.source || activeSourceId; }

  async function playItem(item) {
    if (!item?.ID || busy || !itemSource(item)) return;
    const k = itemKind(item);
    busy = true;
    try {
      if (k === "album") {
        await playMusicAction({ action: "album", source: itemSource(item), id: item.ID, shuffle: false });
      } else if (k === "playlist") {
        await playMusicAction({ action: "playlist", source: itemSource(item), id: item.ID, shuffle: false });
      } else {
        await playMusicAction({
          action: "id",
          source: itemSource(item),
          query: item.ID,
          title: item.Title || "",
          author: item.Author || "",
        });
      }
    } finally {
      busy = false;
    }
  }

  async function playContainer(item, shuffle = false) {
    if (!item?.ID || busy || !itemSource(item)) return;
    const action = itemKind(item) === "album" ? "album" : "playlist";
    busy = true;
    try {
      await playMusicAction({ action, source: itemSource(item), id: item.ID, shuffle });
    } finally {
      busy = false;
    }
  }

  function queueItem(item) {
    if (!item?.ID || busy || !itemSource(item)) return;
    const k = itemKind(item);
    busy = true;
    void (async () => {
      try {
        const ok =
          k === "album" || k === "playlist"
            ? await music({ action: k, source: itemSource(item), id: item.ID, queue: true })
            : await music({
                action: "queue",
                source: itemSource(item),
                id: item.ID,
                query: item.ID,
                title: item.Title || "",
                author: item.Author || "",
              });
        if (ok) toast("Добавлено в очередь");
      } finally {
        busy = false;
      }
    })();
  }

  function isItemLiked(item) {
    if (!item?.ID || isContainerItem(item)) return false;
    if (!(itemSource(item) === "youtube") && Object.hasOwn(ymLikedOverrides, JSON.stringify([itemSource(item), item.ID]))) {
      return ymLikedOverrides[JSON.stringify([itemSource(item), item.ID])];
    }
    return (itemSource(item) === "youtube") ? likedSet.has(item.ID) :
      !!providerLikes(musicState, itemSource(item))?.includes(String(item.ID));
  }

  function canLikeItem(item) {
    if (isContainerItem(item)) return false;
    if ((itemSource(item) === "youtube")) return youtubeSigned;
    return (itemSource(item) === "yandex-music") || providerLikes(musicState, itemSource(item)) !== null;
  }

  function toggleLike(item, event) {
    if (!item?.ID || busy || !canLikeItem(item)) return;
    const nextLiked = !isItemLiked(item);
    const sourceId = itemSource(item);
    busy = true;
    void (async () => {
      try {
        const res = await setMusicLike(sourceId, item.ID, nextLiked, item, event?.currentTarget);
        if (res && sourceId !== "youtube") {
          ymLikedOverrides = { ...ymLikedOverrides, [JSON.stringify([sourceId, item.ID])]: nextLiked };
        }
      } finally {
        busy = false;
      }
    })();
  }

  function formatBadge(item) {
    if (item?.Count) return item.Count;
    if (typeof item?.Duration === "number" && item.Duration > 0) {
      return clockStr(item.Duration);
    }
    if (typeof item?.Duration === "string") return item.Duration;
    return "";
  }

  function itemMeta(item) {
    const k = itemKind(item);
    if (k === "album") {
      return [item.Author, item.Year, item.Count || "Альбом"].filter(Boolean).join(" · ");
    }
    if (k === "playlist") {
      return [item.Author, item.Count || ((itemSource(item) === "youtube") ? "Плейлист YouTube" : "Плейлист")].filter(Boolean).join(" · ");
    }
    return [item.Author, item.Album, item.Views, item.Published].filter(Boolean).join(" · ");
  }
</script>

{#if activeSourceId}
  <section class={["card", styles.section, { [styles.embed]: embed }]} aria-label={"Поиск в " + activeSourceName}>
    <form class={styles.form} onsubmit={submit}>
      <label class={styles.field}>
        {@html icon("search")}
        <input
          type="text"
          placeholder={activeSourceId === "all" ? "Поиск по всем сервисам…" : isYoutubeSource
            ? "Запрос на YouTube или ссылка на видео/плейлист…"
            : `Исполнитель, трек, альбом в «${activeSourceName}»…`}
          autocomplete="off"
          aria-label={`Поиск в «${activeSourceName}»`}
          bind:value={query}
        />
        {#if query || lastQuery}
          <button
            class={["ib", styles.clearBtn]}
            type="button"
            aria-label="Очистить поиск"
            onclick={clearSearch}
          >
            {@html icon("x")}
          </button>
        {/if}
      </label>
      <button
        class={["btn primary", styles.searchBtn]}
        type="submit"
        disabled={loading || !query.trim()}
      >
        {loading ? "Ищу…" : "Найти"}
      </button>
    </form>

    {#if isYoutubeSource}
      <div class={styles.filters}>
        <div class="section-pills result-types" role="group" aria-label="Тип результатов">
          {#each [["all", "Всё"], ["video", "Видео"], ["playlist", "Плейлисты"]] as [value, label] (value)}
            <button
              type="button"
              class={{ on: ytKind === value }}
              aria-pressed={ytKind === value}
              onclick={() => {
                if (ytKind === value) return;
                ytKind = value;
                if (ytKind === "playlist") {
                  duration = "";
                  live = false;
                }
                onFilterChange();
              }}
            >
              {label}
            </button>
          {/each}
        </div>

        <div class={styles.tools}>
          <button type="button" class={[styles.toggleChip, { [styles.on]: filterCount > 0 }]}
            aria-haspopup="dialog" onclick={openFilters}>
            {@html icon("tune")} Фильтры
            {#if filterCount}<span>{filterCount}</span>{/if}
          </button>
          <label class={[styles.toggleChip, styles.sort, { [styles.on]: sort !== "relevance" }]} data-tip="Сортировка">
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor"
              stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M7 20V4m-4 4 4-4 4 4m6-4v16m-4-4 4 4 4-4"/>
            </svg>
            <select aria-label="Сортировка" bind:value={sort} onchange={onFilterChange}>
              <option value="relevance">По релевантности</option>
              <option value="date">По дате</option>
              <option value="views">По просмотрам</option>
              <option value="rating">По рейтингу</option>
            </select>
          </label>
        </div>
      </div>

      <dialog class={styles.popup} bind:this={filtersDialog} aria-label="Фильтры YouTube" closedby="any">
        <form onsubmit={applyFilters}>
          <header>
            <h2>Фильтры</h2>
            <button type="button" class="ib" aria-label="Закрыть" onclick={() => filtersDialog.close()}>{@html icon("x")}</button>
          </header>
          <label>Дата загрузки
            <select class={styles.select} aria-label="Дата загрузки" bind:value={draft.date}>
              <option value="">За всё время</option>
              <option value="hour">За час</option>
              <option value="today">Сегодня</option>
              <option value="week">За неделю</option>
              <option value="month">За месяц</option>
              <option value="year">За год</option>
            </select>
          </label>
          {#if ytKind !== "playlist"}
            <label>Длительность
              <select class={styles.select} aria-label="Длительность" bind:value={draft.duration}>
                <option value="">Любая длина</option>
                <option value="short">До 4 мин</option>
                <option value="medium">4–20 мин</option>
                <option value="long">Более 20 мин</option>
              </select>
            </label>
            <button type="button" class={[styles.toggleChip, { [styles.on]: draft.live }]}
              aria-pressed={draft.live} onclick={() => draft.live = !draft.live}>
              {@html icon("radio")} Только эфиры
            </button>
          {/if}
          <footer>
            <button type="button" class="btn ghost" onclick={() => draft = { date: "", duration: "", live: false }}>Сбросить</button>
            <button type="submit" class="btn primary">Применить</button>
          </footer>
        </form>
      </dialog>
    {:else if isYandexMusicSource}
      <div class={styles.filters}>
        <div class="section-pills result-types" role="group" aria-label="Тип результатов Яндекс Музыки">
          {#each [["all", "Всё"], ["track", "Треки"], ["album", "Альбомы"], ["playlist", "Плейлисты"]] as [value, label] (value)}
            <button
              type="button"
              class={{ on: ymKind === value }}
              aria-pressed={ymKind === value}
              onclick={() => {
                if (ymKind === value) return;
                ymKind = value;
                onFilterChange();
              }}
            >
              {label}
            </button>
          {/each}
        </div>
      </div>
    {/if}

    {#if error}
      <p class={styles.errorNote}>{error}</p>
    {/if}

    {#if loading && !items.length}
      <p class="empty">Ищу в «{activeSourceName}»…</p>
    {:else if items.length}
      <ul class={[qStyles.list, styles.scrollList]}>
        {#each items as item, i (`${activeSourceId}:${itemKind(item)}:${item.ID}:${i}`)}
          {@const service = sources.find(s => s.id === item.source)}
          {@const container = isContainerItem(item)}
          {@const liked = isItemLiked(item)}
          {@const thumb = item.Thumb || item.Art}
          {@const badge = formatBadge(item)}
          <li class={[qStyles.row, { [styles.mixed]: activeSourceId === "all" }]}
            style:--service-tone={activeSourceId === "all" ? serviceTone(itemSource(item)) : null}>
            <button
              class={qStyles.track}
              type="button"
              disabled={busy || !item.ID}
              aria-label={container ? `Включить «${item.Title}»` : `Включить «${item.Title}»`}
              onclick={() => playItem(item)}
            >
              <span class={styles.thumbWrap}>
                {#if thumb && !failedArt[thumb]}
                  <img class={styles.thumbImg} src={thumb} onerror={() => failedArt[thumb] = true} alt="" loading="lazy" />
                {:else}
                  <span class={styles.thumbFallback}>{@html icon("music")}</span>
                {/if}
                {#if badge && !container}
                  <span class={styles.durBadge}>{badge}</span>
                {/if}
              </span>
              <span class={qStyles.description}>
                <b>{item.Title || item.ID}</b>
                <span>{activeSourceId === "all" ? [service?.name || item.source, itemMeta(item)].filter(Boolean).join(" · ") : itemMeta(item)}</span>
              </span>
            </button>

            <div class={styles.rowActions}>
              {#if container}
                <button
                  class={["ib", styles.actionIcon]}
                  type="button"
                  disabled={busy}
                  data-tip="Вперемешку"
                  aria-label={`Включить «${item.Title}» вперемешку`}
                  onclick={() => playContainer(item, true)}
                >
                  {@html icon("shuffle")}
                </button>
                {#if ["yandex-music", "youtube"].includes(itemSource(item))}
                  <button
                    class={["ib", styles.actionIcon]}
                    type="button"
                    disabled={busy}
                    data-tip="В очередь"
                    aria-label={`Добавить в очередь «${item.Title}»`}
                    onclick={() => queueItem(item)}
                  >
                    {@html icon("plus")}
                  </button>
                {/if}
              {:else}
                {#if canLikeItem(item)}
                  <button
                    class={["ib", styles.actionIcon, { liked }]}
                    type="button"
                    disabled={busy}
                    aria-pressed={liked}
                    data-tip={liked ? "Убрать лайк" : "Поставить лайк"}
                    aria-label={liked ? `Убрать лайк «${item.Title}»` : `Поставить лайк «${item.Title}»`}
                    onclick={(event) => toggleLike(item, event)}
                  >
                    {@html icon("heart")}
                  </button>
                {/if}
                <button
                  class={["ib", styles.actionIcon]}
                  type="button"
                  disabled={busy}
                  data-tip="В очередь"
                  aria-label={`Добавить в очередь «${item.Title}»`}
                  onclick={() => queueItem(item)}
                >
                  {@html icon("plus")}
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else if lastQuery && !loading && !error}
      <p class="empty">По запросу «{lastQuery}» ничего не найдено</p>
    {/if}
  </section>
{:else}
  <section class={["card", { [styles.embed]: embed }]}><h2>Поиск музыки</h2><p class="muted">Для поиска треков добавьте музыкальный сервис.</p><a href="/connections" class="btn">Подключить</a></section>
{/if}
