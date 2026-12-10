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
    subscribeMusic,
  } from "#state/player.js";
  import qStyles from "../PlayerQueue/PlayerQueue.module.css";
  import styles from "./YouTubeSearch.module.css";

  let musicState = $state.raw(null);
  let selectedSource = $state("");
  let query = $state("");
  let lastQuery = $state("");
  let ytKind = $state("video");
  let ymKind = $state("track");
  let sort = $state("relevance");
  let date = $state("");
  let duration = $state("");
  let live = $state(false);
  let items = $state.raw([]);
  let loading = $state(false);
  let error = $state("");
  let busy = $state(false);
  let likedSet = $state.raw(new Set());
  let ymLikedOverrides = $state.raw({});
  let searchSeq = 0;
  let searchCtrl = null;

  let availableSources = $derived.by(() => {
    const raw = musicState?.sources || [];
    if (raw.length > 0) {
      return raw.map((s) => ({
        id: s.id,
        name: s.name || (s.id === "youtube" ? "YouTube" : s.id === "yandex-music" ? "Яндекс Музыка" : s.id),
      }));
    }
    if ($speaker?.youtube?.plugin) {
      return [{ id: "youtube", name: "YouTube" }];
    }
    return [];
  });

  let activeSourceId = $derived.by(() => {
    if (selectedSource && availableSources.some((s) => s.id === selectedSource)) {
      return selectedSource;
    }
    if (musicState?.source && availableSources.some((s) => s.id === musicState.source)) {
      return musicState.source;
    }
    if (availableSources.some((s) => s.id === "yandex-music")) {
      return "yandex-music";
    }
    return availableSources[0]?.id || "";
  });

  let activeSource = $derived(availableSources.find((s) => s.id === activeSourceId) || null);
  let activeSourceName = $derived(activeSource?.name || "YouTube");
  let isYoutubeSource = $derived(activeSourceId === "youtube");
  let isYandexMusicSource = $derived(activeSourceId === "yandex-music");

  let youtubeSigned = $derived(
    Boolean($speaker?.youtube?.plugin && ($speaker?.youtube?.account?.signed_in || $speaker?.youtube?.set)),
  );
  let hasFilters = $derived(
    isYoutubeSource
      ? ytKind !== "video" || sort !== "relevance" || date !== "" || (ytKind !== "playlist" && (duration !== "" || live))
      : isYandexMusicSource
        ? ymKind !== "track"
        : false,
  );

  onMount(() => {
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

  function selectSource(id) {
    if (!id || id === activeSourceId) return;
    selectedSource = id;
    searchCtrl?.abort();
    searchSeq++;
    loading = false;
    error = "";
    items = [];
    const activeQuery = query.trim() || lastQuery;
    if (activeQuery) {
      void runSearch(activeQuery);
    }
  }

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
      items = data?.items || [];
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
    if (isYoutubeSource) {
      ytKind = "video";
      sort = "relevance";
      date = "";
      duration = "";
      live = false;
    } else if (isYandexMusicSource) {
      ymKind = "track";
    }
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

  async function playItem(item) {
    if (!item?.ID || busy || !activeSourceId) return;
    const k = itemKind(item);
    busy = true;
    try {
      if (k === "album") {
        await playMusicAction({ action: "album", source: activeSourceId, id: item.ID, shuffle: false });
      } else if (k === "playlist") {
        await playMusicAction({ action: "playlist", source: activeSourceId, id: item.ID, shuffle: false });
      } else {
        await playMusicAction({
          action: "id",
          source: activeSourceId,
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
    if (!item?.ID || busy || !activeSourceId) return;
    const action = itemKind(item) === "album" ? "album" : "playlist";
    busy = true;
    try {
      await playMusicAction({ action, source: activeSourceId, id: item.ID, shuffle });
    } finally {
      busy = false;
    }
  }

  function queueItem(item) {
    if (!item?.ID || busy || !activeSourceId) return;
    const k = itemKind(item);
    busy = true;
    void (async () => {
      try {
        const ok =
          k === "album" || k === "playlist"
            ? await music({ action: k, source: activeSourceId, id: item.ID, queue: true })
            : await music({
                action: "queue",
                source: activeSourceId,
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
    if (isYandexMusicSource && Object.hasOwn(ymLikedOverrides, item.ID)) {
      return ymLikedOverrides[item.ID];
    }
    if (musicState?.source && musicState.source !== activeSourceId) {
      return false;
    }
    return likedSet.has(item.ID);
  }

  function canLikeItem(item) {
    if (isContainerItem(item)) return false;
    if (isYoutubeSource) return youtubeSigned;
    return isYandexMusicSource;
  }

  function toggleLike(item, event) {
    if (!item?.ID || busy || !canLikeItem(item)) return;
    const nextLiked = !isItemLiked(item);
    const sourceId = activeSourceId;
    busy = true;
    void (async () => {
      try {
        const res = await setMusicLike(sourceId, item.ID, nextLiked, item, event?.currentTarget);
        if (res && sourceId === "yandex-music") {
          ymLikedOverrides = { ...ymLikedOverrides, [item.ID]: nextLiked };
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
      return [item.Author, item.Count || (isYoutubeSource ? "Плейлист YouTube" : "Плейлист")].filter(Boolean).join(" · ");
    }
    return [item.Author, item.Album, item.Views, item.Published].filter(Boolean).join(" · ");
  }
</script>

{#if availableSources.length}
  <section class={["card", styles.section]} aria-labelledby="music-search-title">
    <div class={["card-head", styles.headRow]}>
      <div>
        <h2 id="music-search-title">
          {availableSources.length > 1 ? `Поиск: ${activeSourceName}` : `Поиск на ${activeSourceName}`}
        </h2>
        <span class="meta">
          {isYoutubeSource
            ? "фильтры по типу, дате, длительности и эфирам"
            : isYandexMusicSource
              ? "треки, альбомы и плейлисты Яндекс Музыки"
              : `поиск треков через плагин «${activeSourceName}»`}
        </span>
      </div>
      {#if availableSources.length > 1}
        <div class={["seg", styles.sourceTabs]} role="group" aria-label="Источник поиска">
          {#each availableSources as src (src.id)}
            <button
              type="button"
              class={{ on: activeSourceId === src.id }}
              aria-pressed={activeSourceId === src.id}
              onclick={() => selectSource(src.id)}
            >
              {src.name}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <form class={styles.form} onsubmit={submit}>
      <label class={styles.field}>
        {@html icon("search")}
        <input
          type="text"
          placeholder={isYoutubeSource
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
        <div class="seg sm" role="group" aria-label="Тип результатов">
          {#each [["video", "Видео"], ["playlist", "Плейлисты"], ["all", "Всё"]] as [value, label] (value)}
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

        <select
          class={styles.select}
          aria-label="Сортировка"
          bind:value={sort}
          onchange={onFilterChange}
        >
          <option value="relevance">По релевантности</option>
          <option value="date">По дате</option>
          <option value="views">По просмотрам</option>
          <option value="rating">По рейтингу</option>
        </select>

        <select
          class={styles.select}
          aria-label="Дата загрузки"
          bind:value={date}
          onchange={onFilterChange}
        >
          <option value="">За всё время</option>
          <option value="hour">За час</option>
          <option value="today">Сегодня</option>
          <option value="week">За неделю</option>
          <option value="month">За месяц</option>
          <option value="year">За год</option>
        </select>

        {#if ytKind !== "playlist"}
          <select
            class={styles.select}
            aria-label="Длительность"
            bind:value={duration}
            onchange={onFilterChange}
          >
            <option value="">Любая длина</option>
            <option value="short">До 4 мин</option>
            <option value="medium">4–20 мин</option>
            <option value="long">Более 20 мин</option>
          </select>

          <button
            type="button"
            class={[styles.toggleChip, { [styles.on]: live }]}
            aria-pressed={live}
            onclick={() => {
              live = !live;
              onFilterChange();
            }}
          >
            {@html icon("radio")}<span>Эфиры</span>
          </button>
        {/if}

        {#if hasFilters}
          <button
            type="button"
            class={["btn sm ghost", styles.resetBtn]}
            onclick={resetFilters}
          >
            Сбросить
          </button>
        {/if}
      </div>
    {:else if isYandexMusicSource}
      <div class={styles.filters}>
        <div class="seg sm" role="group" aria-label="Тип результатов Яндекс Музыки">
          {#each [["track", "Треки"], ["album", "Альбомы"], ["playlist", "Плейлисты"], ["all", "Всё"]] as [value, label] (value)}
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
        {#if hasFilters}
          <button
            type="button"
            class={["btn sm ghost", styles.resetBtn]}
            onclick={resetFilters}
          >
            Сбросить
          </button>
        {/if}
      </div>
    {/if}

    {#if error}
      <p class={styles.errorNote}>{error}</p>
    {/if}

    {#if loading && !items.length}
      <p class="empty">Ищу в «{activeSourceName}»…</p>
    {:else if items.length}
      <ul class={[qStyles.list, styles.scrollList]}>
        {#each items as item (`${activeSourceId}:${itemKind(item)}:${item.ID}`)}
          {@const container = isContainerItem(item)}
          {@const liked = isItemLiked(item)}
          {@const thumb = item.Thumb || item.Art}
          {@const badge = formatBadge(item)}
          <li class={qStyles.row}>
            <button
              class={qStyles.track}
              type="button"
              disabled={busy || !item.ID}
              aria-label={container ? `Включить «${item.Title}»` : `Включить «${item.Title}»`}
              onclick={() => playItem(item)}
            >
              <span class={styles.thumbWrap}>
                {#if thumb}
                  <img class={styles.thumbImg} src={thumb} alt="" loading="lazy" />
                {:else}
                  <span class={styles.thumbFallback}>{@html icon("music")}</span>
                {/if}
                {#if badge}
                  <span class={styles.durBadge}>{badge}</span>
                {/if}
              </span>
              <span class={qStyles.description}>
                <b>{item.Title || item.ID}</b>
                <span>{itemMeta(item)}</span>
              </span>
            </button>

            <div class={styles.rowActions}>
              {#if container}
                <button
                  class={["ib", styles.actionIcon]}
                  type="button"
                  disabled={busy}
                  data-tip="Включить"
                  aria-label={`Включить «${item.Title}»`}
                  onclick={() => playContainer(item, false)}
                >
                  {@html icon("play", "solid")}
                </button>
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
                {#if isYandexMusicSource}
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
{/if}
