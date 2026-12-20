<script>
  import { onMount } from "svelte";
  import { icon, toast } from "#helpers/core.js";
  import { speaker } from "#state/panelState.js";
  import {
    clockStr,
    music,
    musicSearch,
    musicSuggest,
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
  let hd = $state(false);
  let subtitles = $state(false);
  let chips = $state.raw([]);
  let correction = $state.raw(null);
  let nextContinuation = $state("");
  let activeChipContinuation = $state("");
  let activeChipParams = $state("");
  let loadingMore = $state(false);
  let suggestions = $state.raw([]);
  let showSuggest = $state(false);
  let suggestIdx = $state(-1);
  let suggestTimer = 0;
  let suggestCtrl = null;
  let filtersDialog = $state();
  let draft = $state({ date: "", duration: "", live: false, hd: false, subtitles: false });
  let filterCount = $derived([date, duration, live, hd, subtitles].filter(Boolean).length);

  function openFilters() {
    draft = { date, duration, live, hd, subtitles };
    filtersDialog.showModal();
  }

  function applyFilters(event) {
    event.preventDefault();
    filtersDialog.close();
    if (
      date === draft.date
      && duration === draft.duration
      && live === draft.live
      && hd === draft.hd
      && subtitles === draft.subtitles
    ) return;
    ({ date, duration, live, hd, subtitles } = draft);
    activeChipContinuation = "";
    activeChipParams = "";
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
  let musicOnly = $derived(isYoutubeSource && sort === "music");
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
      suggestCtrl?.abort();
      clearTimeout(suggestTimer);
      unsubMusic();
      unsubLikes();
    };
  });

  function closeSuggest() {
    clearTimeout(suggestTimer);
    suggestCtrl?.abort();
    suggestTimer = 0;
    showSuggest = false;
    suggestIdx = -1;
  }

  function onQueryInput() {
    suggestIdx = -1;
    clearTimeout(suggestTimer);
    suggestCtrl?.abort();
    const q = String(query || "").trim();
    if (!isYoutubeSource || !q || /^(https?:\/\/)?(www\.|m\.|music\.)?(youtube\.com|youtu\.be)\b/i.test(q)) {
      suggestions = [];
      showSuggest = false;
      return;
    }
    suggestTimer = setTimeout(async () => {
      const ctrl = new AbortController();
      suggestCtrl = ctrl;
      const list = await musicSuggest({ source: "youtube", q }, { signal: ctrl.signal });
      if (ctrl.signal.aborted || String(query || "").trim() !== q) return;
      suggestions = list;
      showSuggest = list.length > 0;
    }, 180);
  }

  function pickSuggestion(text) {
    query = text;
    closeSuggest();
    activeChipContinuation = "";
    activeChipParams = "";
    void runSearch(text);
  }

  function onInputKeydown(event) {
    if (!showSuggest || !suggestions.length) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      suggestIdx = (suggestIdx + 1) % suggestions.length;
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      suggestIdx = suggestIdx <= 0 ? suggestions.length - 1 : suggestIdx - 1;
    } else if (event.key === "Escape") {
      event.preventDefault();
      closeSuggest();
    } else if (event.key === "Enter" && suggestIdx >= 0 && suggestions[suggestIdx]) {
      event.preventDefault();
      pickSuggestion(suggestions[suggestIdx]);
    }
  }

  // YouTube repeats the local result types as localized filter chips.
  function extraChips(list) {
    const seen = new Set(["все", "видео", "shorts", "шортс", "плейлисты", "музыка",
      "только музыка", "all", "video", "videos", "playlists", "music"]);
    return list.filter((chip) => {
      const key = chip?.label?.trim().toLowerCase().replaceAll("ё", "е").replace(/\s+/g, " ");
      if (!key || seen.has(key) || (!chip.params && !chip.continuation)) return false;
      seen.add(key);
      return true;
    });
  }

  function uniqueResults(rows, existing = []) {
    const key = (it) => `${itemSource(it)}:${itemKind(it)}:${it.ID}`;
    const seen = new Set(existing.map(key));
    return rows.filter((it) => {
      const id = key(it);
      if (seen.has(id)) return false;
      seen.add(id);
      return true;
    });
  }

  function changeSort(value) {
    const switchingMusic = musicOnly !== (value === "music");
    sort = value;
    activeChipContinuation = "";
    activeChipParams = "";
    if (switchingMusic) {
      ytKind = "all";
      chips = [];
      correction = null;
      items = [];
      nextContinuation = "";
    }
    onFilterChange();
  }

  async function runSearch(raw = query, { chipContinuation = "", chipParams = "" } = {}) {
    const q = String(raw || "").trim();
    const sourceId = activeSourceId;
    if (!q || !sourceId) return;
    closeSuggest();
    lastQuery = q;
    searchCtrl?.abort();
    const ctrl = new AbortController();
    searchCtrl = ctrl;
    const seq = ++searchSeq;
    loading = true;
    loadingMore = false;
    error = "";
    try {
      if (sourceId === "all") {
        chips = [];
        correction = null;
        nextContinuation = "";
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
        items = uniqueResults(Array.from({ length: Math.max(0, ...groups.map(g => g.length)) },
          (_, i) => groups.map(g => g[i]).filter(Boolean)).flat());
        if (failed.length) error = "Не удалось выполнить поиск в " + failed.join(", ");
        return;
      }
      const data = await musicSearch(
        {
          source: sourceId,
          q,
          type: musicOnly ? "music" : isYoutubeSource ? ytKind : isYandexMusicSource ? ymKind : "",
          ...(musicOnly ? { sort: "music" } : isYoutubeSource ? {
            sort,
            date,
            duration,
            live,
            hd,
            subtitles,
            params: chipParams,
            continuation: chipContinuation,
          } : {}),
        },
        { signal: ctrl.signal },
      );
      if (seq !== searchSeq) return;
      items = uniqueResults(data.items);
      nextContinuation = isYoutubeSource ? (data.continuation || "") : "";
      if (isYoutubeSource) {
        if (Array.isArray(data.chips) && (data.chips.length > 0 || !chipContinuation)) {
          chips = extraChips(data.chips);
        }
        correction = data.correction || null;
      } else {
        chips = [];
        correction = null;
      }
    } catch (failure) {
      if (ctrl.signal.aborted || seq !== searchSeq) return;
      error = failure?.message || "Не удалось выполнить поиск";
    } finally {
      if (seq === searchSeq) loading = false;
    }
  }

  async function loadMore() {
    if (!isYoutubeSource || !nextContinuation || loading || loadingMore || !lastQuery) return;
    loadingMore = true;
    const seq = searchSeq;
    const ctrl = new AbortController();
    searchCtrl = ctrl;
    try {
      const data = await musicSearch(
        {
          source: "youtube",
          q: lastQuery,
          type: musicOnly ? "music" : ytKind,
          sort,
          continuation: nextContinuation,
        },
        { signal: ctrl.signal },
      );
      if (seq !== searchSeq || ctrl.signal.aborted) return;
      items = [...items, ...uniqueResults(data.items, items)];
      nextContinuation = data.continuation === nextContinuation ? "" : data.continuation || "";
    } catch (failure) {
      if (!ctrl.signal.aborted && seq === searchSeq) {
        error = failure?.message || "Не удалось загрузить ещё результаты";
      }
    } finally {
      if (seq === searchSeq) loadingMore = false;
    }
  }

  function clickChip(chip) {
    const activeQuery = query.trim() || lastQuery;
    if (!activeQuery) return;
    if (chip.continuation && activeChipContinuation !== chip.continuation) {
      activeChipContinuation = chip.continuation;
      activeChipParams = "";
      void runSearch(activeQuery, { chipContinuation: chip.continuation });
    } else if (chip.params) {
      const next = activeChipParams === chip.params ? "" : chip.params;
      activeChipContinuation = "";
      activeChipParams = next;
      void runSearch(activeQuery, { chipParams: next });
    } else {
      activeChipContinuation = "";
      activeChipParams = "";
      ytKind = "all";
      sort = "relevance";
      date = "";
      duration = "";
      live = false;
      hd = false;
      subtitles = false;
      void runSearch(activeQuery);
    }
  }

  function submit(event) {
    event.preventDefault();
    activeChipContinuation = "";
    activeChipParams = "";
    void runSearch(query);
  }

  function onFilterChange() {
    const activeQuery = query.trim() || lastQuery;
    if (activeQuery) {
      void runSearch(activeQuery, {
        chipContinuation: activeChipContinuation,
        chipParams: activeChipParams,
      });
    }
  }

  function resetFilters() {
    ymKind = "all";
    onFilterChange();
  }

  function clearSearch() {
    searchCtrl?.abort();
    closeSuggest();
    searchSeq++;
    query = "";
    lastQuery = "";
    items = [];
    chips = [];
    correction = null;
    nextContinuation = "";
    activeChipContinuation = "";
    activeChipParams = "";
    suggestions = [];
    error = "";
    loading = false;
    loadingMore = false;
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
    <div class={styles.searchWrap}>
      <form class={styles.form} onsubmit={submit}>
        <label class={styles.field}>
          {@html icon("search")}
          <input
            type="text"
            role={isYoutubeSource ? "combobox" : undefined}
            aria-controls={isYoutubeSource && showSuggest && suggestions.length ? "yt-suggest-list" : undefined}
            aria-expanded={isYoutubeSource ? (showSuggest && suggestions.length > 0) : undefined}
            aria-autocomplete={isYoutubeSource ? "list" : undefined}
            placeholder={activeSourceId === "all" ? "Поиск по всем сервисам…" : isYoutubeSource
              ? "Запрос на YouTube или ссылка на видео/плейлист…"
              : `Исполнитель, трек, альбом в «${activeSourceName}»…`}
            autocomplete="off"
            aria-label={`Поиск в «${activeSourceName}»`}
            bind:value={query}
            oninput={onQueryInput}
            onfocus={() => {
              if (isYoutubeSource && suggestions.length && query.trim()) showSuggest = true;
            }}
            onblur={() => {
              setTimeout(() => { showSuggest = false; suggestIdx = -1; }, 120);
            }}
            onkeydown={onInputKeydown}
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

      {#if isYoutubeSource && showSuggest && suggestions.length}
        <ul id="yt-suggest-list" class={styles.suggestList} role="listbox" aria-label="Подсказки YouTube">
          {#each suggestions as suggestion, idx (suggestion)}
            <li role="option" aria-selected={idx === suggestIdx}>
              <button
                type="button"
                class={[styles.suggestItem, { [styles.suggestActive]: idx === suggestIdx }]}
                onmousedown={(e) => { e.preventDefault(); pickSuggestion(suggestion); }}
              >
                {@html icon("search")}
                <span>{suggestion}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>

    {#if isYoutubeSource}
      <div class={styles.filters}>
        <div class="section-pills result-types" role="group" aria-label="Тип результатов">
          {#each [["all", "Всё"], ["video", "Видео"], ["shorts", "Shorts"], ["playlist", "Плейлисты"]] as [value, label] (value)}
            <button
              type="button"
              class={{ on: !musicOnly && ytKind === value && !activeChipContinuation && !activeChipParams }}
              aria-pressed={!musicOnly && ytKind === value && !activeChipContinuation && !activeChipParams}
              onclick={() => {
                if (!musicOnly && ytKind === value && !activeChipContinuation && !activeChipParams) return;
                if (musicOnly) sort = "relevance";
                ytKind = value;
                activeChipContinuation = "";
                activeChipParams = "";
                if (ytKind === "playlist") {
                  duration = "";
                  live = false;
                  hd = false;
                  subtitles = false;
                }
                onFilterChange();
              }}
            >
              {label}
            </button>
          {/each}
        </div>

        <div class={styles.tools}>
          {#if !musicOnly}
            <button type="button" class={[styles.toggleChip, { [styles.on]: filterCount > 0 }]}
              aria-haspopup="dialog" onclick={openFilters}>
              {@html icon("tune")} Фильтры
              {#if filterCount}<span>{filterCount}</span>{/if}
            </button>
          {/if}
          <label class={[styles.toggleChip, styles.sort, { [styles.on]: sort !== "relevance", [styles.musicSort]: musicOnly }]} data-tip="Сортировка">
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor"
              stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M7 20V4m-4 4 4-4 4 4m6-4v16m-4-4 4 4 4-4"/>
            </svg>
            {#if musicOnly}Только музыка{/if}
            <select aria-label="Сортировка" value={sort} onchange={(e) => changeSort(e.currentTarget.value)}>
              <option value="relevance">По релевантности</option>
              <option value="music">Только музыка</option>
              <option value="date">По дате</option>
              <option value="views">По просмотрам</option>
              <option value="rating">По рейтингу</option>
            </select>
          </label>
        </div>
      </div>

      {#if !musicOnly && chips.length}
        <div class={styles.chipsRow} role="group" aria-label="Фильтры YouTube">
          {#each chips as chip (chip.label)}
            {@const selected = !!(chip.selected || (chip.params && activeChipParams === chip.params)
              || (chip.continuation && activeChipContinuation === chip.continuation))}
            <button
              type="button"
              class={[styles.ytChip, { [styles.on]: selected }]}
              aria-pressed={selected}
              onclick={() => clickChip(chip)}
            >
              {chip.label}
            </button>
          {/each}
        </div>
      {/if}

      {#if correction?.query}
        <div class={styles.correctionBar}>
          <span>{correction.kind === "did_you_mean" ? "Возможно, вы имели в виду:" : "Показаны результаты по запросу:"}</span>
          <button
            type="button"
            class={styles.correctionBtn}
            onclick={() => {
              query = correction.query;
              activeChipContinuation = "";
              activeChipParams = "";
              void runSearch(correction.query);
            }}
          >
            {correction.query}
          </button>
        </div>
      {/if}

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
            <div class={styles.popupFeatures}>
              <button type="button" class={[styles.toggleChip, { [styles.on]: draft.live }]}
                aria-pressed={draft.live} onclick={() => draft.live = !draft.live}>
                {@html icon("radio")} Только эфиры
              </button>
              <button type="button" class={[styles.toggleChip, { [styles.on]: draft.hd }]}
                aria-pressed={draft.hd} onclick={() => draft.hd = !draft.hd}>
                HD
              </button>
              <button type="button" class={[styles.toggleChip, { [styles.on]: draft.subtitles }]}
                aria-pressed={draft.subtitles} onclick={() => draft.subtitles = !draft.subtitles}>
                Субтитры
              </button>
            </div>
          {/if}
          <footer>
            <button type="button" class="btn ghost" onclick={() => draft = { date: "", duration: "", live: false, hd: false, subtitles: false }}>Сбросить</button>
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
              aria-label={`Включить «${item.Title}»`}
              onclick={() => playItem(item)}
            >
              <span class={styles.thumbWrap}>
                {#if thumb && !failedArt[thumb]}
                  <img class={styles.thumbImg} src={thumb} onerror={() => failedArt[thumb] = true} alt="" loading="lazy" />
                {:else}
                  <span class={styles.thumbFallback}>{@html icon("music")}</span>
                {/if}
                {#if badge && !container}
                  <span class={[styles.durBadge, { [styles.shortBadge]: item.is_short }]}>{badge}</span>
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
      {#if isYoutubeSource && nextContinuation}
        <div class={styles.moreWrap}>
          <button
            type="button"
            class="btn ghost"
            disabled={loading || loadingMore}
            onclick={loadMore}
          >
            {loadingMore ? "Загружаю…" : "Показать ещё"}
          </button>
        </div>
      {/if}
    {:else if lastQuery && !loading && !error}
      <p class="empty">По запросу «{lastQuery}» ничего не найдено</p>
    {/if}
  </section>
{:else}
  <section class={["card", { [styles.embed]: embed }]}><h2>Поиск музыки</h2><p class="muted">Для поиска треков добавьте музыкальный сервис.</p><a href="/connections" class="btn">Подключить</a></section>
{/if}
