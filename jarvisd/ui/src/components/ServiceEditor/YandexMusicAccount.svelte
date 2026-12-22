<script>
  let { item, index, active = false, voiceprints = [], action } = $props();
  let title = $derived(item.label || item.display_name || item.login || `Аккаунт ${index + 1}`);
  let subtitle = $derived(
    [
      item.display_name && item.display_name !== title ? item.display_name : "",
      item.login && item.login !== title ? item.login : "",
      item.has_plus ? "Плюс" : "",
      item.playing ? "Играет" : "",
      active ? "Основной" : "",
      item.token_tail ? `токен ${item.token_tail}` : "",
    ]
      .filter(Boolean)
      .join(" · "),
  );
  let voiceName = $derived(
    item.voiceprint_id
      ? voiceprints.find((vp) => vp.id === item.voiceprint_id)?.name || "привязанный голос"
      : "",
  );
  let aliasesText = $derived(Array.isArray(item.aliases) ? item.aliases.join(", ") : "");
  let editLabel = $state("");
  let editAliases = $state("");
  let editVoiceprint = $state("");

  $effect(() => {
    editLabel = item.label || "";
    editAliases = aliasesText;
    editVoiceprint = item.voiceprint_id || "";
  });
</script>

<section class="ym-account" data-ym-card={item.id}>
  <div class="ym-head">
    <span class="ym-heading">
      <b class="ym-title">{title}</b>
      {#if subtitle}<small>{subtitle}</small>{/if}
      {#if voiceName}<small class="ym-voice">Голос: {voiceName}</small>{/if}
      {#if item.error}<span class="err">{item.error}</span>
      {:else if item.status}<small>{item.status}</small>{/if}
    </span>
  </div>
  <div class="row ym-actions">
    {#if !active}
      <button type="button" class="btn sm" data-ym-select={item.id} onclick={action}>Сделать основным</button>
    {/if}
    <button type="button" class="btn sm primary" data-ym-wave={item.id} onclick={action}>Моя волна</button>
    <button type="button" class="btn sm" data-ym-check={item.id} onclick={action}>Проверить</button>
    <button type="button" class="btn sm ghost danger" data-ym-remove={item.id} onclick={action}>Удалить</button>
  </div>
  <details class="ym-edit">
    <summary>Имя, псевдонимы и голос</summary>
    <div class="ym-edit-fields">
      <div class="f">
        <label for={`ym-label-${item.id}`}>Имя (как называть голосом)</label>
        <input id={`ym-label-${item.id}`} data-ym-field="label" type="text" maxlength="40" autocomplete="off" placeholder="Например, Аня" bind:value={editLabel}>
      </div>
      <div class="f">
        <label for={`ym-aliases-${item.id}`}>Псевдонимы через запятую</label>
        <input id={`ym-aliases-${item.id}`} data-ym-field="aliases" type="text" maxlength="120" autocomplete="off" placeholder="Анечка, Анна" bind:value={editAliases}>
      </div>
      <div class="f">
        <label for={`ym-voice-${item.id}`}>Голосовой слепок</label>
        <select id={`ym-voice-${item.id}`} data-ym-field="voiceprint_id" bind:value={editVoiceprint}>
          <option value="">Не привязан</option>
          {#each voiceprints as vp (vp.id)}
            <option value={vp.id}>{vp.name}</option>
          {/each}
        </select>
      </div>
      <div class="row">
        <button type="button" class="btn sm" data-ym-update={item.id} onclick={action}>Сохранить</button>
      </div>
    </div>
  </details>
</section>

<style>
  .ym-account { border-top: 1px solid var(--soft-line); padding: 12px 0 10px; }
  .ym-head { display: flex; align-items: center; gap: 12px; }
  .ym-heading { display: grid; gap: 3px; min-width: 0; flex: 1; }
  .ym-title { overflow-wrap: anywhere; }
  small { font-size: 12px; line-height: 1.45; color: var(--muted, #a5a5b2); }
  .ym-voice { color: var(--accent, currentColor); }
  .ym-heading .err { margin: 0; font-size: 12px; }
  .ym-actions { margin-top: 8px; flex-wrap: wrap; gap: 6px; }
  .ym-edit { margin-top: 8px; }
  .ym-edit summary { cursor: pointer; font-size: 12px; color: var(--muted, #a5a5b2); }
  .ym-edit-fields { display: grid; gap: 8px; margin-top: 8px; }
</style>
