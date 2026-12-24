<script>
  // Keep the original value type (including false, zero and an empty id).
  // Only reflect an asynchronous edit once its owner has accepted it.
  // Вкл/выкл рисуется переключателем, как в настройках T3 Code; остальное — списком.
  let { label, options = [[true, "Включено"], [false, "Выключено"]], value, onchange, disabled = false, id = undefined, description = undefined } = $props();
  let binary = $derived(options.length === 2 && options.every(([key]) => typeof key === "boolean"));

  // Some browsers fire change for every arrow press in a closed select.
  // Expand the same field for keyboard navigation and defer the write.
  let draft = $state(null);

  function commit(field) {
    const choice = options.find(([key]) => String(key) === field.value);
    draft = null;
    field.value = String(value);
    if (choice && !choice[2] && choice[0] !== value) onchange(choice[0], choice[1]);
  }

  function keydown(event) {
    // Enter и пробел уже открыли общий список панели (SelectMenu): второй, встроенный, не нужен.
    if (event.defaultPrevented) return;
    const field = event.currentTarget;
    if (event.key === "Escape" && draft !== null) {
      event.preventDefault();
      event.stopPropagation();
      draft = null;
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (event.repeat) return;
      if (draft === null) draft = field.value;
      else commit(field);
    } else if (!event.altKey && ["ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"].includes(event.key)) {
      draft ??= field.value;
    }
  }

  function select(event) {
    if (draft === null) commit(event.currentTarget);
    else draft = event.currentTarget.value;
  }

  function flip(event) {
    const next = event.currentTarget.checked;
    event.currentTarget.checked = value === true;
    const choice = options.find(([key]) => key === next);
    if (choice && !choice[2] && next !== value) onchange(next, choice[1]);
  }
</script>

{#if binary}
  <label class="sw">
    <input type="checkbox" role="switch" {id} aria-label={label} aria-describedby={description}
      checked={value === true} {disabled} onchange={flip}>
    <span class="tr"></span>
  </label>
{:else}
  <select {id} aria-label={label} aria-describedby={description} value={draft ?? String(value)}
    size={draft === null ? undefined : Math.max(2, Math.min(options.length, 6))}
    style:height={draft === null ? undefined : "auto"}
    {disabled} onchange={select} onkeydown={keydown} onblur={() => draft = null}
    onclick={event => { if (draft !== null && event.target instanceof HTMLOptionElement) commit(event.currentTarget); }}>
    {#each options as [key, title, unavailable] (key)}
      <option value={String(key)} disabled={!!unavailable}>{title}</option>
    {/each}
  </select>
{/if}
