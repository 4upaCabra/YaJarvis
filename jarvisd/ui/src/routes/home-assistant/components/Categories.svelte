<script>
  import { tick } from "svelte";
  import { svg } from "./model.js";

  let { categories, busy, onsave } = $props();
  let dialog;
  let input;
  let card = $state("");
  let editing = $state("");
  let name = $state("");
  let error = $state("");
  let custom = $derived(categories.filter((c) => c.custom));

  function edit(category) {
    editing = category?.id || "";
    name = category?.label || "";
    error = "";
    tick().then(() => input.select());
  }

  export function open(key = "") {
    card = key;
    edit();
    dialog.showModal();
  }

  async function submit(event) {
    event.preventDefault();
    const label = name.trim().replace(/\s+/g, " ");
    if (!label || busy) return;
    if (categories.some((c) => c.id !== editing && c.label.toLowerCase() === label.toLowerCase())) {
      error = "Такая категория уже есть";
      return;
    }
    const change = editing
      ? { op: "rename", id: editing, name: label }
      : { op: "create", name: label, key: card || undefined };
    error = await onsave(change);
    if (error) return;
    if (card) dialog.close();
    else edit();
  }

  async function remove(category) {
    if (!confirm(`Удалить категорию «${category.label}»? Её карточки вернутся в автоматические разделы.`)) return;
    error = await onsave({ op: "delete", id: category.id });
    if (!error && editing === category.id) edit();
  }
</script>

<dialog bind:this={dialog} aria-labelledby="categories-title">
  <header>
    <h2 id="categories-title">{card ? "Новая категория" : "Свои категории"}</h2>
    <button type="button" class="btn ghost sm" aria-label="Закрыть" onclick={() => dialog.close()}>{@html svg("x")}</button>
  </header>
  <p>{card ? "Карточка сразу появится в новом разделе." : "Выберите категорию в настройках карточки. Пустые разделы в списке устройств скрыты."}</p>
  <form onsubmit={submit}>
    <label for="cat-name">{editing ? "Новое название" : "Название категории"}</label>
    <div class="line">
      <input id="cat-name" bind:this={input} bind:value={name} oninput={() => error = ""} type="text"
        maxlength="40" placeholder="Например, Бытовая техника" disabled={busy} required>
      <button class="btn primary" type="submit" disabled={busy || !name.trim()}>{editing ? "Сохранить" : "Создать"}</button>
    </div>
    {#if editing}<button type="button" class="btn ghost sm" disabled={busy} onclick={() => edit()}>Отмена</button>{/if}
  </form>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
  {#if !card}
    {#each custom as category (category.id)}
      <div class="line item">
        {@html svg("folder")}
        <span>{category.label}</span>
        <button type="button" class="btn ghost sm" disabled={busy} aria-label={"Переименовать " + category.label}
          onclick={() => edit(category)}>{@html svg("edit")}</button>
        <button type="button" class="btn ghost sm" disabled={busy} aria-label={"Удалить " + category.label}
          onclick={() => remove(category)}>{@html svg("trash")}</button>
      </div>
    {/each}
  {/if}
</dialog>

<style>
  dialog { width: min(440px, 94vw); max-height: 90dvh; box-sizing: border-box; padding: 18px; border-radius: 18px;
    background: var(--card); color: var(--fg); border: 1px solid var(--line2); }
  dialog::backdrop { background: rgb(5 5 8 / .6); backdrop-filter: blur(2px); }
  header, .line { display: flex; align-items: center; gap: 8px; }
  h2 { font-size: 18px; margin: 0 auto 0 0; }
  p, label { font-size: 13px; color: var(--fg2); line-height: 1.5; }
  p { margin: 8px 0 16px; }
  .err { color: var(--bad); }
  form { display: grid; gap: 6px; }
  input, span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .item { font-size: 14px; padding-top: 10px; margin-top: 10px; border-top: 1px solid var(--line); }
  .item > :global(svg) { color: var(--fg3); }
  dialog :global(.i) { width: 16px; height: 16px; }
</style>
