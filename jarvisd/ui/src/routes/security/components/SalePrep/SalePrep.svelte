<script>
  import SettingSelect from "#components/SettingSelect.svelte";
  import { api, toast } from "#helpers/core.js";

  let mode = $state("rebind");
  let resetAlice = $state(true);
  let resetWifi = $state(true);
  let removePlugins = $state(false);
  let expanded = $state(false);
  let password = $state("");
  let confirm = $state(false);
  let busy = $state(false);
  let error = $state("");
  let result = $state(null);

  let effectiveWifi = $derived(resetAlice || resetWifi);
  let canSubmit = $derived(!busy && confirm && password.length > 0);

  function switchMode(next) {
    if (busy || mode === next) return;
    mode = next;
    expanded = false;
    password = "";
    confirm = false;
    error = "";
  }

  function openConfirm() {
    error = "";
    password = "";
    confirm = false;
    expanded = true;
  }

  function closeConfirm() {
    if (busy) return;
    expanded = false;
    password = "";
    confirm = false;
    error = "";
  }

  async function submit(event) {
    event.preventDefault();
    if (!canSubmit) return;

    busy = true;
    error = "";
    try {
      const isRebind = mode === "rebind";
      const res = await api(
        "POST",
        isRebind ? "/api/security/rebind-alice" : "/api/security/prepare-for-sale",
        isRebind
          ? { password, confirm: true }
          : {
              password,
              confirm: true,
              reset_alice: resetAlice,
              reset_wifi: effectiveWifi,
              remove_plugins: removePlugins,
            },
      );
      password = "";
      confirm = false;
      result = { ...res, mode };
      toast(isRebind ? "Перепривязка Алисы запущена" : "Подготовка к продаже запущена");
    } catch (failure) {
      error = failure.message;
    } finally {
      busy = false;
    }
  }
</script>

<!-- Строки внутри группы «Сброс»: слева что происходит, справа управление. -->
{#if result}
  <div class="f" role="status">
    <label for="sale-wait">{result.mode === "rebind" ? "Сбрасываю привязку Алисы…" : "Стираю данные…"}</label>
    <span id="sale-wait" class="ctl"><span class="spin" aria-hidden="true"></span></span>
    <small>
      {#if result.mode === "rebind"}
        Колонка перезагрузится со штатной Алисой в режиме привязки. Удалите её из прежнего «Дома с Алисой» и привяжите в новом — настройки Джарвиса и плагины останутся.
      {:else}
        Через несколько секунд колонка перезагрузится чистой. Root, ADB и Джарвис сохранены.
        {#if result.reset_alice}Новый владелец привяжет свой аккаунт через «Дом с Алисой».{:else if result.reset_wifi}Wi‑Fi задаётся через 5× Mute → сеть YaJarvis-Setup.{/if}
        При первом входе в панель мастер попросит новый пароль.
      {/if}
    </small>
  </div>
{:else}
  <div class="f">
    <label for="sale-mode">Что сделать</label>
    <SettingSelect id="sale-mode" label="Что сделать" value={mode} disabled={busy}
      options={[["rebind", "Перепривязать Алису"], ["sale", "Подготовить к продаже"]]} onchange={switchMode} />
    <small>
      {#if mode === "rebind"}
        Сбросится привязка к аккаунту Яндекса, Bluetooth и Wi‑Fi. Пароль панели, ключи, ассистенты, память, плагины, root и ADB сохранятся.
      {:else}
        Удалятся пароль панели, ключи, история, память, таймеры, записи обучения, бэкапы и данные плагинов. Root, ADB и Джарвис сохранятся.
      {/if}
      Сначала удалите колонку в приложении «Дом с Алисой».
    </small>
  </div>
  {#if mode === "sale"}
    <div class="f">
      <label for="sale-alice">Сбросить Алису и Bluetooth</label>
      <SettingSelect id="sale-alice" label="Сбросить Алису и Bluetooth" value={resetAlice} disabled={busy} onchange={(v) => resetAlice = v} />
      <small>Аккаунт Яндекса и сопряжения удалятся, Алиса запустится в режиме первичной настройки.</small>
    </div>
    <div class="f">
      <label for="sale-wifi">Стереть домашний Wi‑Fi</label>
      <SettingSelect id="sale-wifi" label="Стереть домашний Wi‑Fi" value={effectiveWifi} disabled={resetAlice || busy} onchange={(v) => resetWifi = v} />
      <small>{resetAlice ? "Вместе со сбросом Алисы стирается всегда." : "Удалит пароль от роутера с колонки."}</small>
    </div>
    <div class="f">
      <label for="sale-plugins">Удалить плагины</label>
      <SettingSelect id="sale-plugins" label="Удалить плагины" value={removePlugins} disabled={busy} onchange={(v) => removePlugins = v} />
      <small>Если не удалять, плагины останутся, но их токены и данные сотрутся.</small>
    </div>
  {/if}
  {#if !expanded}
    <div class="f">
      <label for="sale-start">{mode === "rebind" ? "Перепривязка" : "Стереть данные"}</label>
      <button id="sale-start" class="btn ghost danger" type="button" onclick={openConfirm}>{mode === "rebind" ? "Перепривязать…" : "Подготовить…"}</button>
    </div>
  {:else}
    <form class="f" onsubmit={submit}>
      <label for="sale-prep-pw">Пароль панели</label>
      <span class="ctl">
        <input id="sale-prep-pw" type="password" autocomplete="current-password" placeholder="Текущий пароль" bind:value={password} disabled={busy} required>
      </span>
      <small>Колонка сразу перезагрузится. {mode === "rebind" ? "Джарвис останется настроенным." : "Без резервной копии вернуть ключи и чаты не получится."}</small>
    </form>
    <div class="f">
      <label for="sale-confirm">Понимаю последствия</label>
      <SettingSelect id="sale-confirm" label="Понимаю последствия" value={confirm} disabled={busy} onchange={(v) => confirm = v} />
      {#if error}<small class="err" role="alert">{error}</small>{/if}
    </div>
    <div class="f">
      <label for="sale-go">{mode === "rebind" ? "Сбросить привязку" : "Стереть и перезагрузить"}</label>
      <span class="ctl">
        <button class="btn ghost" type="button" onclick={closeConfirm} disabled={busy}>Отмена</button>
        <button id="sale-go" class="btn danger" type="button" disabled={!canSubmit} onclick={submit}>{busy ? "Подождите…" : "Подтвердить"}</button>
      </span>
    </div>
  {/if}
{/if}
