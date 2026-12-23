<script module>
  const WEEKDAYS = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
  const DISMISS_MODES = [
    ["both", "Кнопка и голос", "Выключается как кнопкой паузы на колонке, так и голосом («стоп», «хватит»)."],
    ["button", "Только кнопка", "Голосовые команды не сработают: придётся физически нажать кнопку паузы на колонке."],
    ["voice", "Только голос", "Кнопка паузы на колонке не отключит сигнал: остановить можно голосом (или из панели)."],
  ];
  // Третий элемент у SettingSelect — «недоступно», поэтому подсказки в список не передаём.
  const DISMISS_OPTIONS = DISMISS_MODES.map(([id, title]) => [id, title]);
  const FADE_OPTIONS = [
    [61, "Как у Алисы"],
    [0, "Выкл"],
    [15, "15 с"],
    [30, "30 с"],
    [60, "60 с"],
    [120, "2 мин"],
  ];
  const SHIFT_STEPS = [5, 10, 15, 30];
  const DEFAULT_ALARM_VOLUME = 7;

  function normalizeVolume(volume) {
    const n = Number(volume);
    if (!Number.isFinite(n)) return DEFAULT_ALARM_VOLUME;
    return Math.min(10, Math.max(1, Math.round(n)));
  }

  function fadeDurationText(sec) {
    const s = Number(sec) || 0;
    if (s >= 60 && s % 60 === 0) return `${s / 60} мин`;
    return `${s} с`;
  }

  function formatBytes(n) {
    if (!Number.isFinite(n) || n <= 0) return "";
    return n < 1024 * 1024 ? `${Math.round(n / 1024)} КБ` : `${(n / (1024 * 1024)).toFixed(1)} МБ`;
  }

  function formatDays(days) {
    if (!Array.isArray(days) || days.length === 0) return "Один раз";
    const sorted = [...new Set(days)].filter((d) => d >= 0 && d <= 6).sort((a, b) => a - b);
    if (sorted.length === 7) return "Каждый день";
    if (sorted.join(",") === "0,1,2,3,4") return "Будни";
    if (sorted.join(",") === "5,6") return "Выходные";
    return sorted.map((d) => WEEKDAYS[d]).join(", ");
  }

  function formatFade(sec, volume = DEFAULT_ALARM_VOLUME) {
    const s = Number(sec) || 0;
    const v = normalizeVolume(volume);
    if (s === 61) return v === 1 ? "Громкость 10%" : "Плавно с 1 до " + v;
    if (s <= 0) return `Громкость ${v * 10}%`;
    return `0 → ${v} за ${fadeDurationText(s)}`;
  }

  function dismissLabel(mode) {
    return DISMISS_MODES.find(([id]) => id === mode)?.[1] || "Кнопка и голос";
  }

  function dismissHint(mode) {
    return DISMISS_MODES.find(([id]) => id === mode)?.[2] || "";
  }

  function providerLabel(id) {
    if (id === "youtube") return "YouTube";
    if (id === "yandex-music") return "Яндекс Музыка";
    return id || "";
  }

  function initialSoundMode(alarm) {
    if (alarm?.stream_url) return "link";
    if (alarm?.sound?.custom) return "file";
    return "default";
  }

  function streamPlaceholder(providers) {
    const ids = new Set((providers || []).map((p) => p.id));
    if (ids.has("youtube") && ids.has("yandex-music")) {
      return "https://www.youtube.com/watch?v=... или https://music.yandex.ru/track/...";
    }
    if (ids.has("youtube")) {
      return "https://www.youtube.com/watch?v=... или playlist?list=...";
    }
    return "https://music.yandex.ru/track/... или /album/... или /playlists/...";
  }

  function streamProvidersSummary(providers) {
    return (providers || []).map((p) => providerLabel(p.id)).filter(Boolean).join(", ");
  }

  function defaultSoundSummary(sound) {
    if (sound?.stream_url) {
      return `Стрим: ${providerLabel(sound.stream_provider)}${sound.stream_available === false ? " (плагин выкл.)" : ""}`;
    }
    if (sound?.custom) return sound.name;
    return "Штатный звук таймера";
  }
</script>

<script>
  import SettingSelect from "#components/SettingSelect.svelte";
  import AlarmPrep from "./AlarmPrep.svelte";
  import { onMount } from "svelte";
  import { api, toast, upload } from "#helpers/core.js";
  import styles from "./Alarms.module.css";

  let { page = $bindable("alarm"), settings, pending, saveToggle, defaultSound = { custom: false }, onRefresh } = $props();

  const controller = new AbortController();
  const { signal } = controller;

  let items = $state.raw([]);
  let streamProviders = $state.raw([]);
  let ringing = $state.raw(null);
  let loaded = $state(false);
  let busy = $state(false);
  let reminders = $derived(items.filter(i => i.kind === "reminder"));
  let today = $state("");
  let upcoming = $state("");
  let reminderLabel = $state("");
  let reminderDate = $state("");
  let reminderTime = $state("");
  let editingReminder = $state("");
  let reminderInput = $state();

  function editReminder(item) {
    editingReminder = item?.id || "";
    reminderLabel = item?.label || "";
    reminderDate = item?.date || upcoming.slice(0,10);
    reminderTime = item?.time || upcoming.slice(11);
    if (item) reminderInput?.focus();
  }
  async function saveReminder(event) {
    event.preventDefault();
    const id = editingReminder;
    const ok = await changeTimer(id ? "PUT" : "POST", id ? "/" + encodeURIComponent(id) : "",
      { kind:"reminder", date:reminderDate, time:reminderTime, label:reminderLabel.trim() });
    if (ok) { editReminder(); toast(id ? "Напоминание изменено" : "Напоминание добавлено"); }
  }

  let timers = $derived(items.filter(i => i.kind === "timer"));
  let label = $state("");
  let hours = $state(0), minutes = $state(5), seconds = $state(0);
  let total = $derived((hours || 0)*3600 + (minutes || 0)*60 + (seconds || 0));
  let synced = $state(Date.now()), tick = $state(Date.now());
  let elapsed = $derived(Math.max(0, Math.floor((tick - synced)/1000)));
  let pollSeq = 0;
  function clock(n) {
    return [Math.floor(n/3600), Math.floor(n/60)%60,n%60].map(v=>String(v).padStart(2,"0")).join(":");
  }
  async function changeTimer(method, suffix, data) {
    if (busy) return;
    busy = true;
    try {
      await api(method, "/api/timers" + suffix, data, { signal });
      if (!suffix && data?.kind === "timer") label = "";
      await fetchTimers(true);
      return true;
    } catch (e) { if (!signal.aborted) toast(e.message, true); }
    finally { busy = false; }
  }
  let testingId = $state("");
  let testTimer = null;
  let pollTimer = null;

  let creating = $state(false);
  let newForm = $state({
    time: "07:30",
    label: "",
    repeat_days: [],
    dismiss_mode: "both",
    fade_in_s: 61,
    volume: DEFAULT_ALARM_VOLUME,
    sound_mode: "default",
    stream_url: "",
  });
  let newFile = $state(null);
  let newFileInput = $state(null);

  let editingId = $state("");
  let editForm = $state({
    time: "07:30",
    label: "",
    repeat_days: [],
    dismiss_mode: "both",
    fade_in_s: 61,
    volume: DEFAULT_ALARM_VOLUME,
    sound_mode: "default",
    stream_url: "",
  });
  let itemFileInput = $state(null);
  let defaultFileInput = $state(null);
  let defaultSoundData = $state.raw(null);
  let effectiveDefaultSound = $derived(defaultSoundData || defaultSound || { custom: false });
  let defaultMode = $state("default");
  let defaultStreamUrl = $state("");
  let defaultDirty = $state(false);

  $effect(() => {
    const cur = effectiveDefaultSound;
    if (!defaultDirty) {
      defaultMode = initialSoundMode(cur);
      defaultStreamUrl = cur?.stream_url || "";
    }
  });

  let alarms = $derived(
    items
      .filter((item) => item.kind === "alarm")
      .slice()
      .sort((a, b) => {
        if (Boolean(a.enabled) !== Boolean(b.enabled)) return a.enabled ? -1 : 1;
        return (a.time || "").localeCompare(b.time || "") || (a.fire_at || 0) - (b.fire_at || 0);
      })
  );

  function clearTestTimer() {
    if (testTimer) {
      clearTimeout(testTimer);
      testTimer = null;
    }
  }

  function armTestTimer() {
    clearTestTimer();
    testTimer = setTimeout(() => {
      testingId = "";
      testTimer = null;
    }, 10500);
  }

  function schedulePoll() {
    if (pollTimer) clearTimeout(pollTimer);
    if (signal.aborted) return;
    pollTimer = setTimeout(() => {
      void fetchTimers(false).finally(schedulePoll);
    }, page === "timer" ? 2000 : 5000);
  }

  async function fetchTimers(notifyOnError = false) {
    try {
      const seq = ++pollSeq;
      const data = await api("GET", "/api/timers", undefined, { signal });
      if (signal.aborted || seq !== pollSeq) return;
      synced = tick = Date.now();
      items = Array.isArray(data?.items) ? data.items : [];
      today = data.today || "";
      upcoming = data.next_hour || "";
      if (!reminderDate && !reminderTime && !editingReminder) editReminder();
      streamProviders = Array.isArray(data?.stream_providers) ? data.stream_providers : [];
      if (data?.default_sound) defaultSoundData = data.default_sound;
      ringing = data?.ringing || null;
      loaded = true;
    } catch (error) {
      if (notifyOnError && !signal.aborted) toast(error.message, true);
    }
  }

  onMount(() => {
    const ticker = setInterval(() => tick = Date.now(), 500);
    void fetchTimers(true).finally(schedulePoll);
    return () => {
      clearInterval(ticker);
      if (pollTimer) clearTimeout(pollTimer);
      clearTestTimer();
      controller.abort();
    };
  });

  function toggleDay(form, day) {
    const has = form.repeat_days.includes(day);
    form.repeat_days = has
      ? form.repeat_days.filter((d) => d !== day)
      : [...form.repeat_days, day].sort((a, b) => a - b);
  }

  function openCreate() {
    creating = true;
    editingId = "";
    newFile = null;
    newForm = {
      time: "07:30",
      label: "",
      repeat_days: [],
      dismiss_mode: settings.alarm_button_only ? "button" : "both",
      fade_in_s: 61,
      volume: DEFAULT_ALARM_VOLUME,
      sound_mode: "default",
      stream_url: "",
    };
  }

  function alarmForm(alarm) {
    return {
      time: alarm.time || "07:30",
      label: alarm.label || "",
      repeat_days: Array.isArray(alarm.repeat_days) ? [...alarm.repeat_days] : [],
      dismiss_mode: alarm.dismiss_mode || "both",
      fade_in_s: Number.isFinite(alarm.fade_in_s) ? alarm.fade_in_s : 30,
      volume: normalizeVolume(alarm.volume),
      sound_mode: initialSoundMode(alarm),
      stream_url: alarm.stream_url || "",
    };
  }

  function showEditor(dialog) {
    dialog.showModal();
    return { destroy: () => dialog.close() };
  }

  function openEdit(alarm) {
    creating = false;
    editingId = alarm.id;
    editForm = alarmForm(alarm);
  }

  function alarmChanges(form) {
    return {
      time: form.time,
      label: form.label.trim(),
      repeat_days: form.repeat_days,
      dismiss_mode: form.dismiss_mode,
      fade_in_s: form.fade_in_s,
      volume: normalizeVolume(form.volume),
      stream_url: form.sound_mode === "link" ? form.stream_url.trim() : "",
    };
  }

  function canSaveEdit(alarm) {
    return !busy && Boolean(editForm.time) && (editForm.sound_mode !== "link" || Boolean(editForm.stream_url.trim()))
      && ((editForm.sound_mode === "default" && alarm.sound?.custom)
        || JSON.stringify(alarmChanges(editForm)) !== JSON.stringify(alarmChanges(alarmForm(alarm))));
  }

  async function submitCreate(event) {
    event?.preventDefault();
    if (busy) return;
    if (!newForm.time) {
      toast("Укажите время будильника", true);
      return;
    }
    if (newForm.sound_mode === "link" && !newForm.stream_url.trim()) {
      toast("Укажите ссылку на YouTube или Яндекс Музыку", true);
      return;
    }
    busy = true;
    try {
      const res = await api("POST", "/api/timers", {
        kind: "alarm",
        time: newForm.time,
        label: newForm.label.trim(),
        repeat_days: newForm.repeat_days,
        dismiss_mode: newForm.dismiss_mode,
        fade_in_s: newForm.fade_in_s,
        volume: normalizeVolume(newForm.volume),
        ...(newForm.sound_mode === "link" ? { stream_url: newForm.stream_url.trim() } : {}),
      }, { signal });
      const createdId = res?.item?.id;
      if (createdId && newForm.sound_mode === "file" && newFile) {
        await upload(
          "POST",
          "/api/timers/" + encodeURIComponent(createdId) + "/sound?name=" + encodeURIComponent(newFile.name),
          newFile,
          { signal }
        );
      }
      creating = false;
      newFile = null;
      await fetchTimers(true);
      if (!signal.aborted) toast("Будильник создан");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function saveEdit(alarm) {
    if (!canSaveEdit(alarm)) return;
    busy = true;
    try {
      const res = await api("PUT", "/api/timers/" + encodeURIComponent(alarm.id), alarmChanges(editForm), { signal });
      if (editForm.sound_mode === "default" && alarm.sound?.custom) {
        await api("DELETE", "/api/timers/" + encodeURIComponent(alarm.id) + "/sound", undefined, { signal });
        await fetchTimers(true);
      } else if (Array.isArray(res?.items)) {
        items = res.items;
      }
      editingId = "";
      if (!signal.aborted) toast("Настройки будильника сохранены");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function toggleEnabled(alarm, event) {
    const input = event.currentTarget;
    const enabled = input.checked;
    input.checked = !!alarm.enabled;
    if (busy) return;
    busy = true;
    try {
      const res = await api("PUT", "/api/timers/" + encodeURIComponent(alarm.id), { enabled }, { signal });
      if (Array.isArray(res?.items)) items = res.items;
      if (!signal.aborted) toast(enabled ? "Будильник включён" : "Будильник выключен");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function shiftAlarm(alarm, minutes) {
    if (busy) return;
    busy = true;
    try {
      const res = await api("PUT", "/api/timers/" + encodeURIComponent(alarm.id), { shift_minutes: minutes }, { signal });
      if (Array.isArray(res?.items)) items = res.items;
      if (editingId === alarm.id && res?.item?.time) {
        editForm.time = res.item.time;
      }
      if (!signal.aborted) {
        toast(`Будильник перенесён на ${res?.item?.time || ""}`.trim());
      }
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function deleteAlarm(alarm) {
    const title = alarm.label ? `«${alarm.label}» (${alarm.time})` : `на ${alarm.time}`;
    if (busy || !confirm(`Удалить будильник ${title}?`)) return;
    busy = true;
    try {
      await api("DELETE", "/api/timers/" + encodeURIComponent(alarm.id), undefined, { signal });
      if (editingId === alarm.id) editingId = "";
      if (testingId === alarm.id) {
        testingId = "";
        clearTestTimer();
      }
      await fetchTimers(true);
      if (!signal.aborted) toast("Будильник удалён");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function dismissRinging() {
    if (busy) return;
    busy = true;
    try {
      await api("POST", "/api/timers/dismiss", undefined, { signal });
      await fetchTimers(true);
      if (!signal.aborted) toast("Будильник остановлен");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  function validateAudioFile(file) {
    if (!file) return false;
    if (file.size > 8 * 1024 * 1024) {
      toast("Файл больше 8 МБ: выберите покороче или сожмите в MP3", true);
      return false;
    }
    return true;
  }

  function onPickNewFile(event) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = "";
    if (!validateAudioFile(file)) return;
    newFile = file;
  }

  async function onPickItemFile(event, alarmId) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = "";
    if (!validateAudioFile(file) || busy) return;
    busy = true;
    try {
      await upload(
        "POST",
        "/api/timers/" + encodeURIComponent(alarmId) + "/sound?name=" + encodeURIComponent(file.name),
        file,
        { signal }
      );
      if (editingId === alarmId) {
        editForm.sound_mode = "file";
        editForm.stream_url = "";
      }
      await fetchTimers(true);
      if (!signal.aborted) toast("Мелодия для будильника загружена");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function deleteItemSound(alarmId) {
    if (busy || !confirm("Убрать личную мелодию этого будильника и использовать общую по умолчанию?")) return;
    busy = true;
    try {
      await api("DELETE", "/api/timers/" + encodeURIComponent(alarmId) + "/sound", undefined, { signal });
      if (testingId === alarmId) {
        testingId = "";
        clearTestTimer();
      }
      if (editingId === alarmId) {
        editForm.sound_mode = "default";
      }
      await fetchTimers(true);
      if (!signal.aborted) toast("Возвращена общая мелодия по умолчанию");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function testStreamLink(endpoint, url, testKey) {
    if (busy) return;
    if (testingId !== testKey && !url.trim()) {
      toast("Укажите ссылку на YouTube или Яндекс Музыку", true);
      return;
    }
    busy = true;
    try {
      const res = await api(
        "POST",
        endpoint,
        { stream_url: testingId === testKey ? "" : url.trim() },
        { signal }
      );
      testingId = res?.playing ? testKey : "";
      if (testingId) armTestTimer();
      else clearTestTimer();
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function testItemSound(alarmId) {
    if (busy) return;
    if (testingId !== alarmId && editForm.sound_mode === "link") {
      await testStreamLink(
        "/api/timers/" + encodeURIComponent(alarmId) + "/sound/test",
        editForm.stream_url,
        alarmId
      );
      return;
    }
    busy = true;
    try {
      const payload =
        testingId !== alarmId && editForm.sound_mode === "default"
          ? { use_default: true }
          : { stream_url: "" };
      const res = await api(
        "POST",
        "/api/timers/" + encodeURIComponent(alarmId) + "/sound/test",
        payload,
        { signal }
      );
      testingId = res?.playing ? alarmId : "";
      if (testingId) armTestTimer();
      else clearTestTimer();
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function onPickDefaultFile(event) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = "";
    if (!validateAudioFile(file) || busy) return;
    busy = true;
    try {
      const res = await upload("POST", "/api/timers/alarm-sound?name=" + encodeURIComponent(file.name), file, { signal });
      defaultSoundData = res;
      defaultDirty = false;
      defaultMode = "file";
      await onRefresh?.();
      if (!signal.aborted) toast("Общая мелодия будильника обновлена");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function saveDefaultStream() {
    if (busy) return;
    const url = defaultStreamUrl.trim();
    if (!url) {
      toast("Укажите ссылку на YouTube или Яндекс Музыку", true);
      return;
    }
    busy = true;
    try {
      const res = await api("PUT", "/api/timers/alarm-sound", { stream_url: url }, { signal });
      defaultSoundData = res;
      defaultDirty = false;
      defaultMode = "link";
      await onRefresh?.();
      if (!signal.aborted) toast("Общая ссылка будильника сохранена");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function clearDefaultStream() {
    if (busy) return;
    busy = true;
    try {
      const res = await api("PUT", "/api/timers/alarm-sound", { stream_url: "" }, { signal });
      defaultSoundData = res;
      defaultMode = "default";
      defaultStreamUrl = "";
      defaultDirty = false;
      if (testingId === "default") {
        testingId = "";
        clearTestTimer();
      }
      await onRefresh?.();
      if (!signal.aborted) toast("Возвращена стандартная мелодия");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function testDefaultSound() {
    if (busy) return;
    busy = true;
    try {
      const res = await api("POST", "/api/timers/alarm-sound/test", undefined, { signal });
      testingId = res?.playing ? "default" : "";
      if (testingId) armTestTimer();
      else clearTestTimer();
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }

  async function deleteDefaultSound() {
    if (busy || !confirm("Вернуть стандартную мелодию будильника по умолчанию?")) return;
    busy = true;
    try {
      const res = await api("DELETE", "/api/timers/alarm-sound", undefined, { signal });
      defaultSoundData = res;
      defaultDirty = false;
      defaultMode = "default";
      defaultStreamUrl = "";
      if (testingId === "default") {
        testingId = "";
        clearTestTimer();
      }
      await onRefresh?.();
      if (!signal.aborted) toast("Возвращена стандартная мелодия");
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      busy = false;
    }
  }
</script>

<section class="sec schedule-section">
  <div class="sec-h">
    <div class="seg schedule-tabs" role="group" aria-label="Сигналы">
      <button type="button" class:on={page==="alarm"} aria-pressed={page==="alarm"} onclick={()=>page="alarm"}>Будильники{#if alarms.length}<small>{alarms.length}</small>{/if}</button>
      <button type="button" class:on={page==="timer"} aria-pressed={page==="timer"} onclick={()=>page="timer"}>Таймеры{#if timers.length}<small>{timers.length}</small>{/if}</button>
      <button type="button" class:on={page==="reminder"} aria-pressed={page==="reminder"} onclick={()=>page="reminder"}>Напоминания{#if reminders.length}<small>{reminders.length}</small>{/if}</button>
    </div>
  </div>
  <div class="sec-b">
    {#if ringing}
      <div class={styles.ringingBanner} role="alert">
        <b>{ringing.kind === "alarm" ? "Будильник " + ringing.time : ringing.kind === "reminder" ? "Напоминание" : "Время вышло"} {ringing.label}</b>
        {#if ringing.kind === "alarm"}
          <button type="button" class="btn sm" disabled={busy} onclick={()=>changeTimer("POST","/snooze",{})}>Ещё 10 минут</button>
        {/if}
        <button type="button" class="btn sm primary" disabled={busy} onclick={dismissRinging}>Остановить</button>
      </div>
    {/if}
    {#if page==="reminder"}
      <form class="reminder-editor" onsubmit={saveReminder}>
        <label class="reminder-text">О чём напомнить?
          <input id="reminder-text" type="text" required maxlength="80" placeholder="Например, забрать заказ" bind:this={reminderInput} bind:value={reminderLabel}/>
        </label>
        <label>Дата<input id="reminder-date" type="date" min={today} required bind:value={reminderDate}/></label>
        <label>Время<input id="reminder-time" type="time" required bind:value={reminderTime}/></label>
        <div class="actions">
          <button id="reminder-submit" class="btn primary" disabled={busy || !reminderLabel.trim() || !reminderDate || !reminderTime}>{editingReminder ? "Сохранить" : "Напомнить"}</button>
          {#if editingReminder}<button type="button" class="btn ghost" onclick={()=>editReminder()}>Отмена</button>{/if}
        </div>
      </form>
      <p class="muted">Время на колонке{settings.timezone ? " · " + settings.timezone : ""}. Режим «Не беспокоить» отключает звук напоминаний.</p>
      {#each reminders as item (item.id)}
        {@const path = "/" + encodeURIComponent(item.id)}
        <article class="reminder-item">
          <div><time>{item.date===today?"Сегодня":item.date?.split("-").reverse().join(".")} · {item.time}</time>
            <b>{item.label || "Напоминание"}</b></div>
          <div class="actions">
            <button type="button" class="btn sm" disabled={busy} onclick={()=>editReminder(item)}>Изменить</button>
            <button type="button" class="btn sm ghost danger" disabled={busy} onclick={async()=>{
              if (await changeTimer("DELETE",path) && editingReminder===item.id) editReminder();
            }}>Удалить</button>
          </div>
        </article>
      {:else}
        <p class="muted">{loaded ? "Можно сказать «Джарвис, напомни завтра в девять позвонить маме»." : "Обновляю список…"}</p>
      {/each}
    {:else if page==="timer"}
      <form class="timer-card" onsubmit={e=>{ e.preventDefault(); void changeTimer("POST","",{kind:"timer",seconds:total,label}); }}>
        <div class="digits">
          <label>Часы<input type="number" min="0" max="24" required bind:value={hours}></label>
          <label>Минуты<input type="number" min="0" max="59" required bind:value={minutes}></label>
          <label>Секунды<input type="number" min="0" max="59" required bind:value={seconds}></label>
        </div>
        <div class="actions">
          <input type="text" aria-label="Название таймера" placeholder="Например, чай" maxlength="80" bind:value={label}>
          <button class="btn primary" disabled={busy || total<1 || total>86400}>Запустить</button>
        </div>
      </form>
      {#each timers as t (t.id)}
        {@const remaining = Math.max(0,t.remaining_s-(t.paused ? 0 : elapsed))}
        {@const path = "/" + encodeURIComponent(t.id)}
        <article class="timer-card">
          <div class="actions"><strong>{clock(remaining)}</strong><span>{t.label || "Таймер"}{t.paused ? " · на паузе" : ""}</span></div>
          <progress aria-label="Осталось времени" max={t.duration_s} value={remaining}></progress>
          <div class="actions">
            <button class="btn sm" disabled={busy || !remaining} onclick={()=>changeTimer("PUT",path,{action:t.paused ? "resume" : "pause"})}>{t.paused ? "Продолжить" : "Пауза"}</button>
            <button class="btn sm ghost" disabled={busy} onclick={()=>changeTimer("PUT",path,{action:"restart"})}>Заново</button>
            <button class="btn sm ghost" disabled={busy} onclick={()=>changeTimer("DELETE",path)}>Отменить</button>
          </div>
        </article>
      {:else}
        <p class="muted">{loaded ? "Здесь появятся запущенные таймеры. Можно сказать «Поставь таймер на пять минут»." : "Обновляю список…"}</p>
      {/each}
    {:else}

    {#each alarms.filter(a=>a.snooze_at) as a (a.id)}
      <div class="actions">Повтор через {clock(Math.max(0,a.remaining_s-elapsed))}
        <button class="btn sm" disabled={busy} onclick={()=>changeTimer("PUT","/"+encodeURIComponent(a.id),{enabled:a.enabled})}>Отменить повтор</button>
      </div>
    {/each}
    <div class="f">
      <label for="alarm-add">Новый будильник</label>
      <button id="alarm-add" type="button" class="btn" disabled={busy || creating} onclick={openCreate}>Добавить будильник</button>
      <small>
        {#if !loaded}Загружаю список…
        {:else if alarms.length === 0}Пока ничего нет. Можно и голосом: «поставь будильник на 7:30».
        {:else}Или голосом: «поставь будильник на 7:30».{/if}
      </small>
    </div>

    {#if creating}
      <dialog class="alarm-dialog" aria-label="Новый будильник" use:showEditor oncancel={() => { creating = false; newFile = null; }}>
      <h2>Новый будильник</h2>
      <form class={styles.createCard} onsubmit={submitCreate}>
        <div class={styles.rowGrid}>
          <div class="f">
            <label for="alarm-new-time">Время</label>
            <input id="alarm-new-time" class={styles.timeInput} type="time" bind:value={newForm.time} required>
          </div>
          <div class="f">
            <label for="alarm-new-label">Название (необязательно)</label>
            <input id="alarm-new-label" type="text" maxlength="80" placeholder="Например, Работа или Зал" bind:value={newForm.label}>
          </div>
        </div>

        <div class="f">
          <span class="lbl">Дни повтора</span>
          <div class={styles.days}>
            {#each WEEKDAYS as dayName, idx (idx)}
              <button type="button" class={[styles.dayBtn, newForm.repeat_days.includes(idx) && styles.dayBtnOn]}
                aria-pressed={newForm.repeat_days.includes(idx)} onclick={() => toggleDay(newForm, idx)}>{dayName}</button>
            {/each}
          </div>
          <div class={styles.presetRow}>
            <button type="button" class={styles.presetBtn} onclick={() => { newForm.repeat_days = []; }}>Один раз</button>
            <button type="button" class={styles.presetBtn} onclick={() => { newForm.repeat_days = [0, 1, 2, 3, 4]; }}>Будни</button>
            <button type="button" class={styles.presetBtn} onclick={() => { newForm.repeat_days = [0, 1, 2, 3, 4, 5, 6]; }}>Каждый день</button>
          </div>
        </div>

        <div class="f">
          <span class="lbl">Как выключать («Стоп» и кнопка)</span>
          <SettingSelect label="Как выключать будильник" value={newForm.dismiss_mode} options={DISMISS_OPTIONS}
            onchange={(next) => newForm.dismiss_mode = next} />
          <p class="note">{dismissHint(newForm.dismiss_mode)}</p>
        </div>

        <div class="f">
          <span class="lbl">Нарастание громкости</span>
          <SettingSelect label="Нарастание громкости" value={newForm.fade_in_s} options={FADE_OPTIONS}
            onchange={(next) => newForm.fade_in_s = next} />
        </div>

        <div class="f">
          <label for="alarm-new-volume">
            <span>Громкость будильника</span>
            <b class="val">{normalizeVolume(newForm.volume) * 10}%</b>
          </label>
          <input id="alarm-new-volume" type="range" min="1" max="10" step="1"
            value={normalizeVolume(newForm.volume)}
            oninput={(event) => { newForm.volume = normalizeVolume(event.currentTarget.value); }}>
          <div class={styles.volScale}><span>1 (тихо)</span><span>10 (максимум)</span></div>
          <p class="note">
            {#if newForm.fade_in_s === 61}Начнёт с 10% и за минуту плавно дойдёт до выбранной громкости. После сигнала вернётся прежняя громкость.
              {:else if newForm.fade_in_s > 0}
              Колонка плавно поднимет громкость с 0 до {normalizeVolume(newForm.volume) * 10}% за {fadeDurationText(newForm.fade_in_s)}, а после отключения вернёт прежнюю.
            {:else}
              Будильник сразу включится на {normalizeVolume(newForm.volume) * 10}%, а после отключения вернёт прежнюю громкость.
            {/if}
          </p>
        </div>

        <div class={styles.soundSubbox}>
          <div class={styles.soundHead}>
            <span>Музыка этого будильника</span>
          </div>
          <select aria-label="Источник мелодии будильника" bind:value={newForm.sound_mode}>
            <option value="default">По умолчанию</option>
            <option value="file">Свой файл</option>
            {#if streamProviders.length > 0}<option value="link">Ссылка</option>{/if}
          </select>
          {#if newForm.sound_mode === "file"}
            <div class={styles.soundHead}>
              <span>Файл: <b>{newFile ? newFile.name : "не выбран"}</b></span>
            </div>
            <input type="file" bind:this={newFileInput}
              accept=".mp3,.wav,.ogg,.opus,audio/mpeg,audio/wav,audio/x-wav,audio/ogg,audio/opus"
              hidden onchange={onPickNewFile}>
            <div class="row">
              <button type="button" class="btn sm" disabled={busy} onclick={() => newFileInput?.click()}>
                {newFile ? "Выбрать другой файл" : "Выбрать файл (MP3 / WAV / Ogg)"}
              </button>
              {#if newFile}
                <button type="button" class="btn sm ghost" disabled={busy} onclick={() => { newFile = null; }}>Убрать файл</button>
              {/if}
            </div>
          {:else if newForm.sound_mode === "link"}
            <div class="f">
              <label for="alarm-new-stream-url">Ссылка на трек или плейлист</label>
              <input id="alarm-new-stream-url" class={styles.urlInput} type="url"
                placeholder={streamPlaceholder(streamProviders)} bind:value={newForm.stream_url}>
            </div>
            <div class="row">
              <button type="button" class="btn sm ghost" disabled={busy}
                onclick={() => void testStreamLink("/api/timers/alarm-sound/test", newForm.stream_url, "create")}>
                {testingId === "create" ? "Остановить" : "Проверить"}
              </button>
            </div>
            <p class="note">
              Доступно через плагины: {streamProvidersSummary(streamProviders)}. Если поток не запустится, будильник всё равно сработает со стандартным сигналом.
            </p>
          {:else}
            <p class="note">
              Будет играть общая мелодия по умолчанию ({defaultSoundSummary(effectiveDefaultSound)}).
            </p>
          {/if}
        </div>

        <div class="row">
          <button type="submit" class="btn primary" disabled={busy}>{busy ? "Создаю…" : "Создать"}</button>
          <button type="button" class="btn ghost" disabled={busy} onclick={() => { creating = false; newFile = null; }}>Отмена</button>
        </div>
      </form>
      </dialog>
    {/if}

    {#if alarms.length > 0}
      <div class={styles.list}>
        {#each alarms as alarm (alarm.id)}
          {@const isOpen = editingId === alarm.id}
          <article class={[styles.card, !alarm.enabled && styles.cardOff]}>
            <div class={styles.cardTop}>
              <div class={styles.cardMain}>
                <span class={styles.timeBig}>{alarm.time || "--:--"}</span>
                {#if alarm.label}
                  <span class={styles.cardTitle}>{alarm.label}</span>
                {/if}
              </div>
              <div class={styles.cardRight}>
                <label class="sw" title={alarm.enabled ? "Выключить будильник" : "Включить будильник"}>
                  <input type="checkbox" checked={!!alarm.enabled} disabled={busy}
                    aria-label={`Включить будильник ${alarm.time || ""}`}
                    onchange={(event) => void toggleEnabled(alarm, event)}>
                  <span class="tr"></span>
                </label>
              </div>
            </div>

            <div class={styles.metaRow}>
              <span class={styles.pill}>{formatDays(alarm.repeat_days)}</span>
              <span class={[styles.pill, alarm.dismiss_mode === "button" ? styles.pillAcc : alarm.dismiss_mode === "voice" ? styles.pillOk : ""]}>
                {dismissLabel(alarm.dismiss_mode)}
              </span>
              <span class={styles.pill}>{formatFade(alarm.fade_in_s, alarm.volume)}</span>
              {#if alarm.stream_url}
                <span class={[styles.pill, alarm.stream_available ? styles.pillOk : styles.pillWarn]} title={alarm.stream_url}>
                  Стрим: {providerLabel(alarm.stream_provider)}{alarm.stream_available ? "" : " (плагин выкл.)"}
                </span>
              {:else if alarm.sound?.custom}
                <span class={styles.pill} title={alarm.sound.name}>Трек: {alarm.sound.name}</span>
              {/if}
            </div>

            <div class={styles.cardActions}>
              <button type="button" class="btn sm ghost" disabled={busy} onclick={() => openEdit(alarm)}>
                Изменить
              </button>
              <button type="button" class="btn sm ghost danger" disabled={busy} onclick={() => void deleteAlarm(alarm)}>Удалить</button>
            </div>

            {#if isOpen}
              <dialog class="alarm-dialog" aria-label="Изменить будильник" use:showEditor oncancel={() => { editingId = ""; }}>
              <h2>Изменить будильник</h2>
              <div class={styles.editor}>
                <div class={styles.rowGrid}>
                  <div class="f">
                    <label for={"alarm-time-" + alarm.id}>Время</label>
                    <input id={"alarm-time-" + alarm.id} class={styles.timeInput} type="time" bind:value={editForm.time}>
                  </div>
                  <div class="f">
                    <label for={"alarm-label-" + alarm.id}>Название</label>
                    <input id={"alarm-label-" + alarm.id} type="text" maxlength="80" placeholder="Название будильника" bind:value={editForm.label}>
                  </div>
                </div>

                <div class="f">
                  <span class="lbl">Быстрый перенос</span>
                  <div class={styles.presetRow}>
                    {#each SHIFT_STEPS as mins (mins)}
                      <button type="button" class={styles.presetBtn} disabled={busy}
                        onclick={() => void shiftAlarm(alarm, mins)}>+{mins} мин</button>
                    {/each}
                  </div>
                </div>

                <div class="f">
                  <span class="lbl">Дни повтора</span>
                  <div class={styles.days}>
                    {#each WEEKDAYS as dayName, idx (idx)}
                      <button type="button" class={[styles.dayBtn, editForm.repeat_days.includes(idx) && styles.dayBtnOn]}
                        aria-pressed={editForm.repeat_days.includes(idx)} onclick={() => toggleDay(editForm, idx)}>{dayName}</button>
                    {/each}
                  </div>
                  <div class={styles.presetRow}>
                    <button type="button" class={styles.presetBtn} onclick={() => { editForm.repeat_days = []; }}>Один раз</button>
                    <button type="button" class={styles.presetBtn} onclick={() => { editForm.repeat_days = [0, 1, 2, 3, 4]; }}>Будни</button>
                    <button type="button" class={styles.presetBtn} onclick={() => { editForm.repeat_days = [0, 1, 2, 3, 4, 5, 6]; }}>Каждый день</button>
                  </div>
                </div>

                <div class="f">
                  <span class="lbl">Режим выключения («Стоп» и кнопка)</span>
                  <SettingSelect label="Как выключать будильник" value={editForm.dismiss_mode} options={DISMISS_OPTIONS}
                    onchange={(next) => editForm.dismiss_mode = next} />
                  <p class="note">{dismissHint(editForm.dismiss_mode)}</p>
                </div>

                <div class="f">
                  <span class="lbl">Нарастание громкости</span>
                  <SettingSelect label="Нарастание громкости" value={editForm.fade_in_s} options={FADE_OPTIONS}
                    onchange={(next) => editForm.fade_in_s = next} />
                </div>

                <div class="f">
                  <label for={"alarm-volume-" + alarm.id}>
                    <span>Громкость будильника</span>
                    <b class="val">{normalizeVolume(editForm.volume) * 10}%</b>
                  </label>
                  <input id={"alarm-volume-" + alarm.id} type="range" min="1" max="10" step="1"
                    value={normalizeVolume(editForm.volume)}
                    oninput={(event) => { editForm.volume = normalizeVolume(event.currentTarget.value); }}>
                  <div class={styles.volScale}><span>1 (тихо)</span><span>10 (максимум)</span></div>
                  <p class="note">
                    {#if editForm.fade_in_s === 61}Начнёт с 10% и за минуту плавно дойдёт до выбранной громкости. После сигнала вернётся прежняя громкость.
              {:else if editForm.fade_in_s > 0}
                      Колонка плавно поднимет громкость с 0 до {normalizeVolume(editForm.volume) * 10}% за {fadeDurationText(editForm.fade_in_s)}, а после отключения вернёт прежнюю.
                    {:else}
                      Будильник сразу включится на {normalizeVolume(editForm.volume) * 10}%, а после отключения вернёт прежнюю громкость.
                    {/if}
                  </p>
                </div>

                <div class={styles.soundSubbox}>
                  <div class={styles.soundHead}>
                    <span>Музыка этого будильника</span>
                  </div>
                  <select aria-label="Источник мелодии будильника" bind:value={editForm.sound_mode}>
                    <option value="default">По умолчанию</option>
                    <option value="file">Свой файл</option>
                    {#if streamProviders.length > 0 || alarm.stream_url || editForm.sound_mode === "link"}<option value="link">Ссылка</option>{/if}
                  </select>
                  {#if editForm.sound_mode === "file"}
                    <div class={styles.soundHead}>
                      <span>
                        Файл:
                        <b>{alarm.sound?.custom ? alarm.sound.name : "Не загружен"}</b>
                        {#if alarm.sound?.custom && alarm.sound?.size_bytes}
                          ({alarm.sound.format?.toUpperCase() || "AUDIO"} · {formatBytes(alarm.sound.size_bytes)})
                        {/if}
                      </span>
                    </div>
                    <input type="file" bind:this={itemFileInput}
                      accept=".mp3,.wav,.ogg,.opus,audio/mpeg,audio/wav,audio/x-wav,audio/ogg,audio/opus"
                      hidden onchange={(event) => void onPickItemFile(event, alarm.id)}>
                    <div class="row">
                      <button type="button" class="btn sm" disabled={busy} onclick={() => itemFileInput?.click()}>
                        {alarm.sound?.custom ? "Заменить музыку" : "Загрузить свою музыку"}
                      </button>
                      <button type="button" class="btn sm ghost" disabled={busy} onclick={() => void testItemSound(alarm.id)}>
                        {testingId === alarm.id ? "Остановить" : "Проверить"}
                      </button>
                      {#if alarm.sound?.custom}
                        <button type="button" class="btn sm ghost" disabled={busy} onclick={() => void deleteItemSound(alarm.id)}>
                          Сбросить на общую
                        </button>
                      {/if}
                    </div>
                    <p class="note">MP3, WAV или Ogg Opus до 8 МБ (хранится на колонке локально).</p>
                  {:else if editForm.sound_mode === "link"}
                    <div class="f">
                      <label for={"alarm-stream-url-" + alarm.id}>Ссылка на трек или плейлист</label>
                      <input id={"alarm-stream-url-" + alarm.id} class={styles.urlInput} type="url"
                        placeholder={streamPlaceholder(streamProviders)} bind:value={editForm.stream_url}>
                    </div>
                    {#if alarm.stream_url && alarm.stream_available === false}
                      <p class="note" style="color: var(--warn);">
                        Плагин «{providerLabel(alarm.stream_provider)}» сейчас выключен. При срабатывании включится стандартный сигнал будильника.
                      </p>
                    {/if}
                    <div class="row">
                      <button type="button" class="btn sm ghost" disabled={busy} onclick={() => void testItemSound(alarm.id)}>
                        {testingId === alarm.id ? "Остановить" : "Проверить"}
                      </button>
                      <button type="button" class="btn sm ghost" disabled={busy}
                        onclick={() => { editForm.sound_mode = "default"; editForm.stream_url = ""; }}>
                        Убрать ссылку
                      </button>
                    </div>
                    <p class="note">
                      {#if streamProviders.length > 0}
                        Доступно через плагины: {streamProvidersSummary(streamProviders)}. Если стримить не получится, будильник всё равно сработает со стандартным сигналом.
                      {:else}
                        Активные плагины YouTube и Яндекс Музыки сейчас не найдены. Если стримить не получится, будильник сработает со стандартным сигналом.
                      {/if}
                    </p>
                  {:else}
                    <div class={styles.soundHead}>
                      <span>Общая мелодия по умолчанию: <b>{defaultSoundSummary(effectiveDefaultSound)}</b></span>
                    </div>
                    <div class="row">
                      <button type="button" class="btn sm ghost" disabled={busy} onclick={() => void testItemSound(alarm.id)}>
                        {testingId === alarm.id ? "Остановить" : "Проверить"}
                      </button>
                    </div>
                  {/if}
                </div>

                <div class="row">
                  <button type="button" class="btn primary save" disabled={!canSaveEdit(alarm)} onclick={() => void saveEdit(alarm)}>
                    {busy ? "Сохраняю…" : "Сохранить"}
                  </button>
                  <button type="button" class="btn ghost" disabled={busy} onclick={() => { editingId = ""; }}>Закрыть</button>
                </div>
              </div>
              </dialog>
            {/if}
          </article>
        {/each}
      </div>
    {/if}

    {/if}
  </div>
</section>
{#if page==="alarm"}
    <section class="sec">
    <div class="sec-h"><h2>Мелодия и отключение</h2></div>
    <div class="sec-b">
      <div class="f">
        <label for="alarm-default-mode">Мелодия по умолчанию</label>
        <span class="ctl">
          {#if defaultMode === "default" && !effectiveDefaultSound.custom && !effectiveDefaultSound.stream_url}
            <button type="button" class="btn" disabled={busy} onclick={testDefaultSound}>
              {testingId === "default" ? "Остановить" : "Проверить"}
            </button>
          {:else if defaultMode === "default"}
            <button type="button" class="btn" disabled={busy} onclick={deleteDefaultSound}>Вернуть стандартную</button>
          {/if}
          <select id="alarm-default-mode" aria-label="Источник мелодии будильника" bind:value={defaultMode}>
            <option value="default">Стандартная</option>
            <option value="file">Свой файл</option>
            {#if streamProviders.length > 0 || effectiveDefaultSound.stream_url || defaultMode === "link"}<option value="link">Ссылка</option>{/if}
          </select>
        </span>
        <small>Сейчас: {defaultSoundSummary(effectiveDefaultSound)}{#if effectiveDefaultSound.custom && effectiveDefaultSound.size_bytes} ({effectiveDefaultSound.format?.toUpperCase() || "AUDIO"} · {formatBytes(effectiveDefaultSound.size_bytes)}){/if}. Звучит, если у будильника нет своей мелодии.</small>
      </div>

      {#if defaultMode === "file"}
        <input type="file" bind:this={defaultFileInput}
          accept=".mp3,.wav,.ogg,.opus,audio/mpeg,audio/wav,audio/x-wav,audio/ogg,audio/opus"
          hidden onchange={onPickDefaultFile}>
        <div class="f">
          <label for="alarm-default-file">Файл</label>
          <span class="ctl">
            {#if effectiveDefaultSound.custom}
              <button type="button" class="btn ghost" disabled={busy} onclick={testDefaultSound}>
                {testingId === "default" ? "Остановить" : "Проверить"}
              </button>
              <button type="button" class="btn ghost" disabled={busy} onclick={deleteDefaultSound}>Сбросить</button>
            {/if}
            <button id="alarm-default-file" type="button" class="btn" disabled={busy} onclick={() => defaultFileInput?.click()}>
              {effectiveDefaultSound.custom ? "Заменить" : "Загрузить"}
            </button>
          </span>
          <small>{effectiveDefaultSound.custom ? effectiveDefaultSound.name : "Не загружен"} · MP3, WAV, OGG или OPUS.</small>
        </div>
      {:else if defaultMode === "link"}
        <div class="f">
          <label for="alarm-default-stream-url">Ссылка</label>
          <input id="alarm-default-stream-url" type="url"
            placeholder={streamPlaceholder(streamProviders)} bind:value={defaultStreamUrl}
            oninput={() => { defaultDirty = true; }}>
          <small>
            {#if effectiveDefaultSound.stream_url && effectiveDefaultSound.stream_available === false}
              <span class="err">Плагин «{providerLabel(effectiveDefaultSound.stream_provider)}» выключен — прозвучит стандартный сигнал.</span>
            {:else if streamProviders.length > 0}
              Трек или плейлист: {streamProvidersSummary(streamProviders)}. Если поток не запустится, прозвучит стандартный сигнал.
            {:else}
              Плагины YouTube и Яндекс Музыки не найдены — прозвучит стандартный сигнал.
            {/if}
          </small>
        </div>
        <div class="f">
          <label for="alarm-default-stream-save">Проверка ссылки</label>
          <span class="ctl">
            {#if effectiveDefaultSound.stream_url}
              <button type="button" class="btn ghost" disabled={busy} onclick={() => void clearDefaultStream()}>Убрать</button>
            {/if}
            <button type="button" class="btn ghost" disabled={busy}
              onclick={() => void testStreamLink("/api/timers/alarm-sound/test", defaultStreamUrl, "default")}>
              {testingId === "default" ? "Остановить" : "Проверить"}
            </button>
            <button id="alarm-default-stream-save" type="button" class="btn primary"
              disabled={busy || !defaultStreamUrl.trim() || defaultStreamUrl.trim() === effectiveDefaultSound.stream_url}
              onclick={() => void saveDefaultStream()}>
              Сохранить
            </button>
          </span>
        </div>
      {/if}

      <div class="f">
        <label for="alarm-button-only">Выключать только кнопкой</label>
        <SettingSelect id="alarm-button-only" label="Новые будильники выключать только кнопкой" value={!!settings.alarm_button_only} disabled={pending.has("alarm_button_only")}
          onchange={(next) => saveToggle("alarm_button_only", next,
            "Новые будильники по голосу будут выключаться только кнопкой",
            "Новые будильники по голосу можно отключать и кнопкой, и голосом")} />
        <small>Для новых будильников, поставленных голосом.</small>
      </div>
      <div class="f">
        <label for="alarm-repeat">Повторять, если не выключили</label>
        <SettingSelect id="alarm-repeat" label="Повторять будильник, если его не выключили" value={!!settings.alarm_repeat} disabled={pending.has("alarm_repeat")}
          onchange={(next) => saveToggle("alarm_repeat", next,
            "Невыключенный будильник прозвучит ещё три раза",
            "Будильник больше не повторяется")} />
        <small>Ещё три раза, через 5 минут. Если колонка была выключена и опоздала больше чем на полчаса, она не зазвонит, а сообщит о пропуске.</small>
      </div>
    </div>
    </section>
    <AlarmPrep {settings} {pending} {saveToggle} />
{/if}
<style>
  .timer-card {display:grid;gap:14px;padding:18px;border:1px solid var(--line);border-radius:16px;background:var(--card);margin:0 0 14px}
  .digits {display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:10px;max-width:440px}
  .digits label {font-size:13px;color:var(--fg2)}
  .digits input {display:block;width:100%;margin-top:5px;font:600 24px var(--sans);text-align:center;padding:8px 2px}
  .actions {display:flex;align-items:center;gap:8px;flex-wrap:wrap;overflow-wrap:anywhere}
  .actions input {flex:1;min-width:140px}
  strong {font:600 28px var(--sans);font-variant-numeric:tabular-nums;margin-right:auto}
  progress {width:100%;height:6px;accent-color:var(--acc)}
  .schedule-section {display:flex;flex-direction:column;gap:14px}
  .schedule-section .sec-h {position:static;width:100%}
  .schedule-tabs {margin:0;width:fit-content;max-width:100%}
  .schedule-tabs button {min-width:0;font-size:clamp(11px,3vw,14px)}
  .schedule-tabs small {margin-left:6px;color:var(--fg3)}
  .reminder-editor {display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:14px;align-items:end}
  .reminder-text,.reminder-editor .actions {grid-column:1/-1}
  .reminder-editor label {display:grid;gap:8px;min-width:0;font-size:13px;font-weight:600;color:var(--ink2)}
  .reminder-editor input {width:100%;min-width:0;height:44px;padding-inline:10px}
  .reminder-item {display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:10px;padding-block:14px;border-top:1px solid var(--soft-line)}
  .reminder-item div:first-child {display:grid;gap:5px;overflow-wrap:anywhere}
  .reminder-item time {font-size:13px;color:var(--acc-ink)}
  @media(max-width:390px){.reminder-editor{gap:9px;grid-template-columns:minmax(0,1.3fr) minmax(0,1fr)}.reminder-editor input{padding-inline:5px}.schedule-section .schedule-tabs button{font-size:11px}}
</style>
