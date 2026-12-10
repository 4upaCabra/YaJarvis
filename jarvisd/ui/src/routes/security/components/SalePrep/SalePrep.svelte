<script>
  import { api, icon, toast } from "#helpers/core.js";
  import styles from "./SalePrep.module.css";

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

<div class={styles.salePrep}>
  {#if result}
    <div class={styles.doneCard} role="status">
      <div class={styles.doneTitle}>
        <span class="spin" aria-hidden="true"></span>
        <span>
          {result.mode === "rebind"
            ? "Сбрасываю привязку Алисы и перезагружаю колонку…"
            : "Стираю данные и перезагружаю колонку…"}
        </span>
      </div>
      {#if result.mode === "rebind"}
        <p>
          Настройки Джарвиса, ключи ИИ, память, будильники, root и ADB сохранены. Колонка перезагрузится с включённой
          штатной Алисой в режим первичной привязки.
        </p>
        <ol>
          <li>Удалите Станцию из прежнего приложения <b>«Дом с Алисой»</b>, если ещё не сделали этого.</li>
          <li>Привяжите колонку заново в новом приложении <b>«Дом с Алисой»</b> — там зададутся Wi-Fi и новый аккаунт Яндекса.</li>
          <li>После привязки все ваши настройки Джарвиса и плагины останутся на месте.</li>
        </ol>
      {:else}
        <p>
          Очистка занимает несколько секунд, после чего Станция перезагрузится в чистый режим для нового владельца.
          Root, ADB, защита от обновлений Яндекса и сам Джарвис сохранены.
        </p>
        <ol>
          <li>Удалите колонку из своего приложения <b>«Дом с Алисой»</b>, если ещё не сделали этого.</li>
          {#if result.reset_alice}
            <li>Новый владелец настраивает Wi-Fi и привязывает свой аккаунт Яндекса через <b>«Дом с Алисой»</b> (или задаёт Wi-Fi через 5× Mute → сеть <code>YaJarvis-Setup</code>).</li>
          {:else if result.reset_wifi}
            <li>Подключите колонку к новой сети Wi-Fi через 5× Mute → точку доступа <code>YaJarvis-Setup</code>.</li>
          {/if}
          <li>После входа в панель Джарвиса мастер предложит задать новый пароль.</li>
        </ol>
      {/if}
    </div>
  {:else}
    <div class={styles.modeSwitch} role="tablist" aria-label="Режим сброса">
      <button
        type="button"
        role="tab"
        aria-selected={mode === "rebind"}
        class={[styles.modeBtn, mode === "rebind" && styles.modeBtnActive]}
        disabled={busy}
        onclick={() => switchMode("rebind")}
      >
        Перепривязка аккаунта Алисы
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={mode === "sale"}
        class={[styles.modeBtn, mode === "sale" && styles.modeBtnActive]}
        disabled={busy}
        onclick={() => switchMode("sale")}
      >
        Подготовка к продаже
      </button>
    </div>

    <div class={styles.notice} role="note">
      <strong>Не забудьте отвязать колонку в приложении «Дом с Алисой»</strong>
      <span>
        Перед передачей или перепривязкой удалите Станцию в прежнем «Доме с Алисой» — иначе облако Яндекса не даст
        привязать её к другому аккаунту.
      </span>
    </div>

    {#if mode === "rebind"}
      <div class={styles.summary}>
        <span>
          <b>Сбросится:</b> привязка Алисы к текущему аккаунту Яндекса, сопряжения Bluetooth, сохранённый Wi-Fi и флаг
          «без Алисы» (штатная Алиса включится для настройки).
        </span>
        <span>
          <b>Сохранится:</b> пароль панели, все API-ключи, ассистенты, память, будильники, плагины, root-доступ и ADB.
        </span>
      </div>

      {#if !expanded}
        <div class={styles.actions}>
          <button class={["btn", styles.dangerFill]} type="button" onclick={openConfirm}>
            {@html icon("refresh")}
            Перепривязать к «Дому с Алисой»…
          </button>
        </div>
      {:else}
        <form class={styles.confirmBox} onsubmit={submit}>
          <p class={styles.confirmLead}>
            Колонка сотрёт привязку Яндекса, Bluetooth и Wi-Fi (Джарвис останется настроенным) и сразу перезагрузится в
            режим настройки «Дома с Алисой».
          </p>

          <div class="f half">
            <label for="sale-prep-pw">Текущий пароль панели</label>
            <input
              id="sale-prep-pw"
              type="password"
              autocomplete="current-password"
              placeholder="Введите пароль"
              bind:value={password}
              disabled={busy}
              required
            >
          </div>

          <label class={styles.check}>
            <input type="checkbox" bind:checked={confirm} disabled={busy}>
            <span>Понимаю, что привязка аккаунта Яндекса, Bluetooth и Wi-Fi будут сброшены</span>
          </label>

          <p class="err" role="alert">{error}</p>

          <div class={styles.actions}>
            <button class="btn ghost" type="button" onclick={closeConfirm} disabled={busy}>Отмена</button>
            <button class={["btn", styles.dangerFill]} type="submit" disabled={!canSubmit}>
              {busy ? "Сбрасываю…" : "Сбросить привязку и перезагрузить"}
            </button>
          </div>
        </form>
      {/if}
    {:else}
      <div class={styles.summary}>
        <span>
          <b>Удалится:</b> пароль панели, API-ключи (OpenAI, Gemini, ElevenLabs и др.), история диалогов, память,
          отпечатки голоса, таймеры, мелодии будильников, обучающие записи, бэкапы, настройки и секреты плагинов.
        </span>
        <span>
          <b>Сохранится:</b> root-доступ, активный ADB, блокировка обновлений Яндекса, сам Джарвис и голосовые модели.
        </span>
      </div>

      <div class={styles.options}>
        <div class={styles.optionItem}>
          <label class="sw">
            <input type="checkbox" bind:checked={resetAlice} disabled={busy}>
            <span class="tr"></span>
            <span>Сбросить привязку Алисы и Bluetooth</span>
          </label>
          <p class={styles.optionHint}>
            Удалит аккаунт Яндекса и сопряжения с колонки, перезапустит Алису в режим первичной настройки.
          </p>
        </div>

        <div class={styles.optionItem}>
          <label class={["sw", resetAlice && styles.swDisabled]}>
            <input
              type="checkbox"
              checked={effectiveWifi}
              disabled={resetAlice || busy}
              onchange={(e) => {
                resetWifi = e.currentTarget.checked;
              }}
            >
            <span class="tr"></span>
            <span>Стереть домашний Wi-Fi</span>
          </label>
          <p class={styles.optionHint}>
            {#if resetAlice}
              При сбросе Алисы Wi-Fi стирается автоматически, чтобы новый владелец подключил колонку к своей сети.
            {:else}
              Удалит сохранённый пароль от Wi-Fi роутера с колонки.
            {/if}
          </p>
        </div>

        <div class={styles.optionItem}>
          <label class="sw">
            <input type="checkbox" bind:checked={removePlugins} disabled={busy}>
            <span class="tr"></span>
            <span>Удалить установленные плагины</span>
          </label>
          <p class={styles.optionHint}>
            Если выключено — плагины останутся, но все их токены, пароли и данные будут стёрты.
          </p>
        </div>
      </div>

      {#if !expanded}
        <div class={styles.actions}>
          <button class={["btn", styles.dangerFill]} type="button" onclick={openConfirm}>
            {@html icon("trash")}
            Подготовить колонку к продаже…
          </button>
        </div>
      {:else}
        <form class={styles.confirmBox} onsubmit={submit}>
          <p class={styles.confirmLead}>
            Колонка сотрёт выбранные данные и сразу перезагрузится. Вернуть ключи, чаты и Wi-Fi без резервной копии не получится.
          </p>

          <div class="f half">
            <label for="sale-prep-pw">Текущий пароль панели</label>
            <input
              id="sale-prep-pw"
              type="password"
              autocomplete="current-password"
              placeholder="Введите пароль"
              bind:value={password}
              disabled={busy}
              required
            >
          </div>

          <label class={styles.check}>
            <input type="checkbox" bind:checked={confirm} disabled={busy}>
            <span>Понимаю, что все мои данные, ключи, Wi-Fi и привязка аккаунта будут безвозвратно удалены</span>
          </label>

          <p class="err" role="alert">{error}</p>

          <div class={styles.actions}>
            <button class="btn ghost" type="button" onclick={closeConfirm} disabled={busy}>Отмена</button>
            <button class={["btn", styles.dangerFill]} type="submit" disabled={!canSubmit}>
              {busy ? "Стираю…" : "Стереть данные и перезагрузить"}
            </button>
          </div>
        </form>
      {/if}
    {/if}
  {/if}
</div>
