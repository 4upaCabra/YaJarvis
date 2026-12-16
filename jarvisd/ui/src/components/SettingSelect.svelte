<script>
  // Keep the original value type (including false, zero and an empty id).
  // Only reflect an asynchronous edit once its owner has accepted it.
  // Вкл/выкл рисуется переключателем, как в настройках T3 Code; остальное — списком.
  let { label, options = [[true, "Включено"], [false, "Выключено"]], value, onchange, disabled = false, id = undefined, description = undefined } = $props();
  let binary = $derived(options.length === 2 && options.every(([key]) => typeof key === "boolean"));

  function select(event) {
    const field = event.currentTarget;
    const choice = options.find(([key]) => String(key) === field.value);
    field.value = String(value);
    if (choice && !choice[2] && choice[0] !== value) onchange(choice[0], choice[1]);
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
  <select {id} aria-label={label} aria-describedby={description} value={String(value)} {disabled} onchange={select}>
    {#each options as [key, title, unavailable] (key)}
      <option value={String(key)} disabled={!!unavailable}>{title}</option>
    {/each}
  </select>
{/if}
