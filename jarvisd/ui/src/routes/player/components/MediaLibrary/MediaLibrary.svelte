<script>
  import YouTubeLibrary from "../YouTubeLibrary/YouTubeLibrary.svelte";
  import PluginLibrary from "../PluginLibrary/PluginLibrary.svelte";
  import { speaker } from "#state/panelState.js";
  let { current } = $props();
  let signedIn = $derived($speaker?.youtube?.account?.signed_in || $speaker?.youtube?.set);
  let notReady = $derived(($speaker?.music_providers || []).some(p => p.id === current?.id && !p.ready));
</script>

{#if current?.id === "youtube" && !signedIn}
  <section class="card"><h2>Мои треки</h2><p class="muted">Войдите в YouTube, чтобы увидеть лайки и плейлисты.</p><a class="btn" href="/connections">Подключить YouTube</a></section>
{:else if current?.id === "youtube"}
  <YouTubeLibrary />
{:else if current && notReady}
  <section class="card"><h2>Мои треки</h2><p class="muted">Войдите в {current.name || "музыкальный сервис"}, чтобы увидеть свою коллекцию.</p><a class="btn" href="/connections">Подключить</a></section>
{:else if current}
  <PluginLibrary source={current.id} name={current.name} />
{:else}
  <section class="card"><h2>Мои треки</h2><p class="muted">Подключите музыкальный сервис, чтобы открыть свою коллекцию.</p><a class="btn" href="/connections">Подключить музыку</a></section>
{/if}
