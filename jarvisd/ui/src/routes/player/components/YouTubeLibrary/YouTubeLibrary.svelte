<script>
  import { onMount, untrack } from "svelte";
  import { icon, toast } from "#helpers/core.js";
  import { speaker } from "#state/panelState.js";
  import {
    music,
    playMusicAction,
    setYoutubeLike,
    subscribeLikes,
    syncLikedIds,
    youtubeLibrary,
    youtubePlaylistItems,
  } from "#state/player.js";
  import qStyles from "../PlayerQueue/PlayerQueue.module.css";
  import styles from "./YouTubeLibrary.module.css";

  let {
    footer = null,
    embed = false,
    externalTab = undefined,
    externalPlaylist = undefined,
    onlibrary = undefined,
    onselectplaylist = undefined,
  } = $props();
  let pickedTab = $state("liked");
  let tab = $derived(externalTab || pickedTab);
  let lastExtPlaylistKey = "";
  let library = $state.raw(null);
  let loading = $state(false);
  let loadError = $state("");
  let filterText = $state("");
  let selectedPlaylist = $state.raw(null);
  let playlistTracks = $state.raw([]);
  let playlistLoading = $state(false);
  let playlistError = $state("");
  let likedPageLoading = $state(false);
  let playlistPageLoading = $state(false);
  let likedHasMore = $state(true);
  let playlistHasMore = $state(true);
  let pageSentinel = $state(null);
  let busy = $state(false);
  let likedSet = $state.raw(new Set());
  let lastSignedKey = "";
  let librarySeq = 0;
  let playlistSeq = 0;

  let youtube = $derived($speaker?.youtube);
  let signedIn = $derived(
    Boolean(youtube?.plugin && (youtube?.account?.signed_in || youtube?.set)),
  );
  let accountLabel = $derived(
    [
      youtube?.account?.name && youtube.account.name !== "Аккаунт Google" ? youtube.account.name : "",
      youtube?.account?.handle || youtube?.account?.email || "",
    ]
      .filter((v, i, arr) => v && arr.indexOf(v) === i)
      .join(" · "),
  );
  let signedKey = $derived(
    signedIn
      ? `${Boolean(youtube?.account?.signed_in)}:${Boolean(youtube?.set)}:${youtube?.account?.name || ""}:${youtube?.account?.handle || ""}:${youtube?.account?.email || ""}`
      : "",
  );
  let liked = $derived(library?.liked || []);
  let likedCount = $derived(library?.liked_total ?? liked.length);
  let playlists = $derived(library?.playlists || []);
  let needle = $derived(filterText.trim().toLowerCase());
  let canLoadMore = $derived(signedIn && (tab === "liked"
    ? library && likedHasMore && !loading && !likedPageLoading && !loadError
    : selectedPlaylist && playlistHasMore && !playlistLoading && !playlistPageLoading && !playlistError));
  let filteredLiked = $derived(
    liked
      .map((track, index) => ({ track, index }))
      .filter(({ track }) =>
        !needle
        || (track.Title || "").toLowerCase().includes(needle)
        || (track.Author || "").toLowerCase().includes(needle),
      ),
  );
  let filteredPlaylists = $derived(
    playlists.filter((pl) =>
      !needle || (pl.Title || "").toLowerCase().includes(needle),
    ),
  );
  let filteredPlaylistTracks = $derived(
    playlistTracks
      .map((track, index) => ({ track, index }))
      .filter(({ track }) =>
        !needle
        || (track.Title || "").toLowerCase().includes(needle)
        || (track.Author || "").toLowerCase().includes(needle),
      ),
  );

  $effect(() => {
    if (!canLoadMore) return;
    if (needle) {
      untrack(() => void loadMore());
      return;
    }
    if (!pageSentinel) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) void loadMore();
    }, { rootMargin: "320px" });
    observer.observe(pageSentinel);
    return () => observer.disconnect();
  });

  $effect(() => {
    const extKey = externalPlaylist?.key || "";
    if (extKey !== lastExtPlaylistKey) {
      lastExtPlaylistKey = extKey;
      filterText = "";
      if (externalPlaylist?.playlist) {
        void openPlaylist(externalPlaylist.playlist);
      } else {
        selectedPlaylist = null;
        playlistTracks = [];
        playlistError = "";
      }
    }
  });
  onMount(() => {
    return subscribeLikes((ids, change) => {
      likedSet = new Set(ids);
      if (change?.id && library) {
        if (change.liked) {
          void fetchLibrary();
        } else {
          const rest = (library.liked || []).filter((item) => item.ID !== change.id);
          const gone = (library.liked || []).length - rest.length;
          library = {
            ...library,
            liked: rest,
            ...(typeof library.liked_total === "number" && { liked_total: Math.max(0, library.liked_total - gone) }),
          };
        }
      }
    });
  });

  $effect(() => {
    const key = signedKey;
    if (!key) {
      lastSignedKey = "";
      library = null;
      loadError = "";
      selectedPlaylist = null;
      playlistTracks = [];
      playlistError = "";
      likedHasMore = true;
      playlistHasMore = true;
      return;
    }
    if (key !== lastSignedKey) {
      lastSignedKey = key;
      void fetchLibrary(false);
    }
  });

  // Лайки могли сдвинуться между страницами, а ключ строки там — сам трек.
  function withoutRepeats(have, more) {
    const known = new Set(have.map((track) => track.ID));
    return [...have, ...(more || []).filter((track) => !known.has(track.ID))];
  }

  async function fetchLibrary(refresh = false, append = false) {
    if (!signedIn) return;
    if (append && (loading || likedPageLoading || !likedHasMore || loadError)) return;
    const seq = ++librarySeq;
    if (append) likedPageLoading = true;
    else loading = true;
    loadError = "";
    try {
      const offset = append ? liked.length : 0;
      const data = await youtubeLibrary(refresh, offset, 50);
      if (seq !== librarySeq) return;
      library = append
        ? { ...library, ...data, liked: withoutRepeats(liked, data?.liked) }
        : data;
      likedHasMore = liked.length > offset && liked.length < likedCount;
      loadError = data?.error || "";
      onlibrary?.({ source: "youtube", playlists: data?.playlists || [], likedCount: data?.liked_total ?? (data?.liked || []).length });
      if (Array.isArray(data?.liked)) {
        syncLikedIds(data.liked.map((t) => t.ID), append || (data.liked_total ?? 0) > data.liked.length);
      }
      if (refresh && selectedPlaylist) {
        void openPlaylist(selectedPlaylist, true);
      }
    } catch (error) {
      if (seq === librarySeq) {
        loadError = error?.message || "Не удалось загрузить медиатеку";
      }
    } finally {
      if (append) likedPageLoading = false;
      else if (seq === librarySeq) loading = false;
    }
  }

  async function openPlaylist(pl, refresh = false, append = false) {
    if (!pl?.ID) return;
    if (append && (playlistLoading || playlistPageLoading || !playlistHasMore || playlistError)) return;
    const seq = ++playlistSeq;
    if (!append) {
      selectedPlaylist = pl;
      playlistTracks = [];
      playlistError = "";
      playlistHasMore = true;
      playlistLoading = true;
    } else playlistPageLoading = true;
    try {
      const data = await youtubePlaylistItems(pl.ID, refresh, append ? playlistTracks.length : 0, 50);
      if (seq !== playlistSeq) return;
      playlistTracks = append ? [...playlistTracks, ...(data?.tracks || [])] : (data?.tracks || []);
      playlistHasMore = Boolean(data?.tracks?.length) && playlistTracks.length < (data?.total ?? playlistTracks.length);
    } catch (error) {
      if (seq === playlistSeq) {
        playlistError = error?.message || "Не удалось загрузить плейлист";
      }
    } finally {
      if (append) playlistPageLoading = false;
      else if (seq === playlistSeq) playlistLoading = false;
    }
  }

  async function loadMore() {
    if (tab === "liked") await fetchLibrary(false, true);
    else if (selectedPlaylist) await openPlaylist(selectedPlaylist, false, true);
  }

  async function playAction(body) {
    if (busy) return;
    busy = true;
    try {
      await playMusicAction({ source: "youtube", ...body });
    } finally {
      busy = false;
    }
  }

  function queueTrack(track) {
    if (!track?.ID || busy) return;
    busy = true;
    void (async () => {
      try {
        const ok = await music({
          action: "queue",
          source: "youtube",
          query: track.ID,
          title: track.Title || "",
          author: track.Author || "",
        });
        if (ok) toast("Добавлено в очередь");
      } finally {
        busy = false;
      }
    })();
  }

  function toggleLike(track, nextLiked, event) {
    if (!track?.ID || busy) return;
    busy = true;
    void (async () => {
      try {
        await setYoutubeLike(track.ID, nextLiked, track, event?.currentTarget);
      } finally {
        busy = false;
      }
    })();
  }

  function thumbnail(track) {
    return track?.ID && !/^\d+$/.test(track.ID)
      ? `https://i.ytimg.com/vi/${encodeURIComponent(track.ID)}/mqdefault.jpg`
      : "";
  }
</script>

{#if signedIn}
  <section class={["card", styles.section, { [styles.embed]: embed }]} aria-labelledby="yt-library-title">
    {#if !embed}
    <div class="card-head library-head">
      <div>
        <h2 id="yt-library-title">YouTube</h2>
        <span class="meta">{accountLabel ? `${accountLabel} · ` : ""}лайки и сохранённые плейлисты</span>
      </div>
      <div class={styles.headRight}>
        <div class="section-pills" role="tablist" aria-label="Разделы медиатеки YouTube">
          <button
            type="button"
            role="tab"
            class={{ on: tab === "liked" }}
            aria-selected={tab === "liked"}
            onclick={() => {
              pickedTab = "liked";
            }}
          >
            Мне нравится{#if likedCount}<small>{likedCount}</small>{/if}
          </button>
          <button
            type="button"
            role="tab"
            class={{ on: tab === "playlists" }}
            aria-selected={tab === "playlists"}
            onclick={() => {
              pickedTab = "playlists";
            }}
          >
            Плейлисты{#if playlists.length}<small>{playlists.length}</small>{/if}
          </button>
        </div>
        <button
          class={["cbtn", styles.refreshBtn]}
          type="button"
          disabled={loading || playlistLoading}
          data-tip="Обновить медиатеку"
          aria-label="Обновить медиатеку"
          onclick={() => fetchLibrary(true)}
        >
          {@html icon("refresh")}
        </button>
      </div>
    </div>
    {:else}
      <div class={styles.embedHead}>
        <div>
          <h2 id="yt-library-title">{selectedPlaylist ? selectedPlaylist.Title : tab === "playlists" ? "Плейлисты YouTube" : "Мне нравится · YouTube Music"}</h2>
          {#if accountLabel}<span class="meta">{accountLabel}</span>{/if}
        </div>
        <button
          class={["cbtn", styles.refreshBtn]}
          type="button"
          disabled={loading || playlistLoading}
          data-tip="Обновить медиатеку"
          aria-label="Обновить медиатеку"
          onclick={() => fetchLibrary(true)}
        >
          {@html icon("refresh")}
        </button>
      </div>
    {/if}

    {#if loadError}
      <p class={styles.errorNote}>{loadError}</p>
    {/if}

    {#if liked.length || playlists.length || playlistTracks.length}
      <div class={styles.filterRow}>
        <label class={styles.filterField}>
          {@html icon("search")}
          <input
            type="text"
            placeholder={tab === "liked" ? "Фильтр по лайкам…" : selectedPlaylist ? "Фильтр по трекам плейлиста…" : "Фильтр по плейлистам…"}
            autocomplete="off"
            aria-label="Фильтр в медиатеке"
            bind:value={filterText}
          />
          {#if filterText}
            <button
              class={["ib", styles.filterClear]}
              type="button"
              aria-label="Сбросить фильтр"
              onclick={() => {
                filterText = "";
              }}
            >
              {@html icon("x")}
            </button>
          {/if}
        </label>
      </div>
    {/if}

    {#if tab === "liked"}
      {#if loading && !library}
        <p class="empty">Загружаю лайки…</p>
      {:else if liked.length}
        <div class={styles.toolbar}>
          <button
            class={[styles.actionBtn, styles.actionPrimary]}
            type="button"
            disabled={busy}
            onclick={() => playAction({ action: "liked" })}
          >
            {@html icon("play", "solid")}<span>Слушать всё</span>
          </button>
          <button
            class={styles.actionBtn}
            type="button"
            disabled={busy}
            onclick={() => playAction({ action: "liked", shuffle: true })}
          >
            {@html icon("shuffle")}<span>Вперемешку</span>
          </button>
        </div>
        {#if filteredLiked.length}
          <ul class={[qStyles.list, styles.scrollList]}>
            {#each filteredLiked as { track, index } (track.ID)}
              <li class={qStyles.row}>
                <button
                  class={qStyles.track}
                  type="button"
                  aria-label={`Включить «${track.Title || "…"}»`}
                  disabled={busy || !track.ID}
                  onclick={() => playAction({ action: "liked", index })}
                >
                  <img class={qStyles.image} src={thumbnail(track)} alt="" loading="lazy" />
                  <span class={qStyles.description}>
                    <b>{track.Title || track.ID}</b>
                    <span>{track.Author || ""}</span>
                  </span>
                </button>
                <button
                  class={["ib", qStyles.remove, qStyles.keepVisible, "liked"]}
                  type="button"
                  disabled={busy || !track.ID}
                  aria-pressed="true"
                  aria-label={`Убрать лайк «${track.Title || "…"}»`}
                  data-tip="Убрать лайк"
                  onclick={(event) => toggleLike(track, false, event)}
                >
                  {@html icon("heart")}
                </button>
                <button
                  class={["ib", qStyles.remove]}
                  type="button"
                  disabled={busy || !track.ID}
                  aria-label={`Добавить в очередь «${track.Title || "…"}»`}
                  data-tip="В очередь"
                  onclick={() => queueTrack(track)}
                >
                  {@html icon("plus")}
                </button>
              </li>
            {/each}
          </ul>
        {:else if !likedHasMore && !loadError}
          <p class="empty">По фильтру «{filterText}» в лайках ничего не найдено</p>
        {/if}
        {#if likedHasMore && !loadError}
          <div bind:this={pageSentinel} class="empty">{needle ? "Ищу по всему списку…" : likedPageLoading ? "Загружаю ещё…" : ""}</div>
        {/if}
      {:else}
        <p class="empty">В «Мне нравится» на YouTube Music пока нет треков</p>
      {/if}
    {:else if selectedPlaylist}
      <div class={styles.toolbar}>
        <button
          class={styles.actionBtn}
          type="button"
          onclick={() => {
            selectedPlaylist = null;
            playlistTracks = [];
            playlistError = "";
          }}
        >
          {@html icon("left")}<span>Все плейлисты</span>
        </button>
        <span class={styles.playlistTitle} title={selectedPlaylist.Title}>
          {selectedPlaylist.Title}
        </span>
        <button
          class={[styles.actionBtn, styles.actionPrimary]}
          type="button"
          disabled={busy}
          onclick={() => playAction({ action: "playlist", id: selectedPlaylist.ID })}
        >
          {@html icon("play", "solid")}<span>Слушать всё</span>
        </button>
        <button
          class={styles.actionBtn}
          type="button"
          disabled={busy}
          onclick={() =>
            playAction({
              action: "playlist",
              id: selectedPlaylist.ID,
              shuffle: true,
            })}
        >
          {@html icon("shuffle")}<span>Вперемешку</span>
        </button>
      </div>
      {#if playlistLoading}
        <p class="empty">Загружаю треки плейлиста…</p>
      {:else if playlistError}
        <p class={styles.errorNote}>{playlistError}</p>
      {:else if filteredPlaylistTracks.length}
        <ul class={[qStyles.list, styles.scrollList]}>
          {#each filteredPlaylistTracks as { track, index } (track.ID + ":" + index)}
            {@const trackLiked = likedSet.has(track.ID)}
            <li class={qStyles.row}>
              <button
                class={qStyles.track}
                type="button"
                aria-label={`Включить «${track.Title || "…"}»`}
                disabled={busy || !track.ID}
                onclick={() =>
                  playAction({
                    action: "playlist",
                    id: selectedPlaylist.ID,
                    index,
                  })}
              >
                <img class={qStyles.image} src={thumbnail(track)} alt="" loading="lazy" />
                <span class={qStyles.description}>
                  <b>{track.Title || track.ID}</b>
                  <span>{track.Author || ""}</span>
                </span>
              </button>
              <button
                class={["ib", qStyles.remove, { [qStyles.keepVisible]: trackLiked, liked: trackLiked }]}
                type="button"
                disabled={busy || !track.ID}
                aria-pressed={trackLiked}
                aria-label={trackLiked ? `Убрать лайк «${track.Title || "…"}»` : `Поставить лайк «${track.Title || "…"}»`}
                data-tip={trackLiked ? "Убрать лайк" : "Поставить лайк"}
                onclick={(event) => toggleLike(track, !trackLiked, event)}
              >
                {@html icon("heart")}
              </button>
              <button
                class={["ib", qStyles.remove]}
                type="button"
                disabled={busy || !track.ID}
                aria-label={`Добавить в очередь «${track.Title || "…"}»`}
                data-tip="В очередь"
                onclick={() => queueTrack(track)}
              >
                {@html icon("plus")}
              </button>
            </li>
          {/each}
        </ul>
      {:else if playlistTracks.length && !playlistHasMore}
        <p class="empty">По фильтру «{filterText}» в плейлисте ничего не найдено</p>
      {:else if !playlistHasMore && !playlistTracks.length}
        <p class="empty">В этом плейлисте нет доступных видео</p>
      {/if}
      {#if playlistHasMore && !playlistLoading && !playlistError}
        <div bind:this={pageSentinel} class="empty">{needle ? "Ищу по всему списку…" : playlistPageLoading ? "Загружаю ещё…" : ""}</div>
      {/if}
    {:else if loading && !library}
      <p class="empty">Загружаю плейлисты…</p>
    {:else if filteredPlaylists.length}
      <ul class={[qStyles.list, styles.scrollList]}>
        {#each filteredPlaylists as pl (pl.ID)}
          <li class={qStyles.row}>
            <button
              class={qStyles.track}
              type="button"
              aria-label={`Открыть плейлист «${pl.Title}»`}
              onclick={() => { void openPlaylist(pl); onselectplaylist?.(pl); }}
            >
              {#if pl.Thumb}
                <img class={qStyles.image} src={pl.Thumb} alt="" loading="lazy" />
              {:else}
                <span class={[qStyles.image, styles.thumbFallback]}>
                  {@html icon("music")}
                </span>
              {/if}
              <span class={qStyles.description}>
                <b>{pl.Title}</b>
                <span>{pl.Count || "Плейлист YouTube"}</span>
              </span>
            </button>
            <button
              class={["cbtn", styles.playlistPlay]}
              type="button"
              disabled={busy}
              aria-label={`Включить плейлист «${pl.Title}»`}
              data-tip="Включить плейлист"
              onclick={() => playAction({ action: "playlist", id: pl.ID })}
            >
              {@html icon("play", "solid")}
            </button>
          </li>
        {/each}
      </ul>
    {:else if playlists.length}
      <p class="empty">По фильтру «{filterText}» плейлисты не найдены</p>
    {:else}
      <p class="empty">Сохранённых плейлистов в аккаунте YouTube пока нет</p>
    {/if}
    {@render footer?.()}
  </section>
{/if}
