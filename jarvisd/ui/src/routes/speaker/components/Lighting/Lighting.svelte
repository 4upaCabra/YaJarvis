<script module>
  const styleOptions = [
    ["builtin", "Джарвис"],
    ["native", "Алиса"],
  ];
  // На кольце остались «Капли»; цвет капель — по обложке, свой или радуга RGB по кругу.
  const musicModes = [
    ["cover_one", "Один цвет"],
    ["gradient", "Градиент"],
    ["cover_two", "2 цвета"],
    ["cover_three", "3 цвета"],
    ["custom", "Свой"],
    ["rgb", "RGB"],
    ["alice", "Как у Алисы"],
  ];
  // Пресеты анимации спектра из прошивки Алисы.
  const alicePresets = [
    ["ball", "Шар"],
    ["disco", "Диско"],
    ["polar", "Сияние"],
    ["blink", "Вспышки"],
  ];
  const displayStyles = [
    ["bars", "Столбики"],
    ["title", "Название трека"],
    ["off", "Часы"],
  ];
  const lamps = [["night", "Ночник"], ["lava", "Лава-лампа"], ["candle", "Свеча"]];
  const percent = (value) => value + "%";
</script>

<script>
  import SettingSelect from "#components/SettingSelect.svelte";
  import SettingRange from "#components/SettingRange.svelte";
  import { onMount } from "svelte";
  import { api, toast } from "#helpers/core.js";
  import { S, reload, speaker } from "#state/panelState.js";
  import DisplayAnimation from "./DisplayAnimation.svelte";
  import styles from "./Lighting.module.css";

  let { clockFields, clockOn, brightness } = $props();
  const available = S.speaker.leds;
  const controller = new AbortController();
  const { signal } = controller;
  const led = S.settings.led || {};
  let enabled = $state(!!led.enabled);
  let style = $state(led.style === "native" ? "native" : "builtin");
  let musicLighting = $state(led.music !== false);
  let musicMode = $state(led.music_mode || "cover_two");
  let musicColor = $state(led.music_color || "#8d5cff");
  let musicBrightness = $state(led.music_brightness || 100);
  let ringBrightness = $state(led.brightness || 45);
  let musicDisplay = $state(displayStyles.some(([id]) => id === led.music_display) ? led.music_display : "bars");
  let alicePreset = $state(led.alice_preset || "ball");
  let eyes = $state(led.eyes !== false);
  let eyeStyle = $state(led.eye_style === "big" ? "big" : "small");
  let moodsOn = $state(led.moods !== false);
  let autoBrightness = $state(led.auto_brightness !== false);
  let lamp = $state(null);
  let lightSensor = $state(available ? null : false);
  let ambient = $state(null);
  let lampVersion = 0;
  let saving = $state("");
  let supportsMusic = $derived(($speaker?.speaker || S.speaker)?.music_lighting);
  let supportsDisplay = $derived(($speaker?.speaker || S.speaker)?.display_animation);
  let ledPatterns = $derived($speaker?.speaker?.led_patterns || S.speaker?.led_patterns || { available: false, names: [] });

  onMount(() => {
    let timer;
    async function refresh() {
      if (!document.hidden) {
        const version = lampVersion;
        try {
          const state = await api("GET", "/api/leds/lamp", undefined, { signal });
          if (version === lampVersion && saving !== "lamp") lamp = state?.lamp || null;
          lightSensor = !!state?.light_sensor;
          ambient = state?.ambient;
        } catch {
          lightSensor ??= false;
          ambient = null;
        }
      }
      if (!signal.aborted && (lightSensor || supportsMusic)) timer = setTimeout(refresh, autoBrightness ? 1000 : 3000);
    }
    if (available) void refresh();
    return () => { clearTimeout(timer); controller.abort(); };
  });

  /** Сохранить часть настроек подсветки; apply — обновить локальное состояние после успеха. */
  async function change(key, patch, apply, message = "") {
    if (saving) return;
    saving = key;
    try {
      await api("PUT", "/api/settings", { led: patch }, { signal });
      if (signal.aborted) return;
      apply();
      await reload();
      if (message && !signal.aborted) toast(message);
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      saving = "";
    }
  }

  function toggle(next, key, apply, onMessage = "", offMessage = "") {
    void change(key, { [key]: next }, () => apply(next), next ? onMessage : offMessage);
  }

  async function setLamp(next) {
    if (saving) return;
    saving = "lamp";
    try {
      const state = await api("POST", "/api/leds/lamp", { lamp: next || "off" }, { signal });
      lampVersion++;
      lamp = state?.lamp || null;
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      saving = "";
    }
  }
</script>

<div class={styles.lighting}>
  <section class="sec">
    <div class="sec-h"><h2>Часы</h2></div>
    <div class="sec-b">
      {@render clockFields(!autoBrightness || lightSensor === false)}
      {#if lightSensor}
        <div class="f">
          <label for="led-auto-brightness">Автояркость</label>
          <SettingSelect id="led-auto-brightness" label="Автояркость" value={autoBrightness} disabled={!!saving}
            onchange={(next) => toggle(next, "auto_brightness", (v) => autoBrightness = v)} />
          <small>{#if autoBrightness}{ambient ? `${ambient.lux.toLocaleString("ru-RU", {maximumFractionDigits: 1})} лк · ${ambient.percent < 1 ? "минимальная яркость" : "яркость " + ambient.percent + "%"}` : "Нет показаний датчика"}{". "}{/if}Часы и подсветка подстраиваются под освещение.</small>
        </div>
      {/if}
    </div>
  </section>
  {#if available}
    <section class="sec">
      <div class="sec-h"><h2>Кольцо</h2></div>
      <div class="sec-b">
        <div class="f">
          <label for="led-enabled">Подсветка во время разговора</label>
          <SettingSelect id="led-enabled" label="Подсветка во время разговора" value={enabled} disabled={!!saving}
            onchange={(next) => toggle(next, "enabled", (v) => enabled = v, "Подсветка включена", "Подсветка выключена")} />
        </div>
        {#if enabled}
          <div class="f">
            <label for="led-style">Стиль анимаций</label>
            <SettingSelect id="led-style" label="Стиль анимаций" options={styleOptions.map(([key, title]) => [key, title, (key === "system" || key === "native") && !ledPatterns.available])} value={style} disabled={!!saving}
              onchange={(id) => change("style", { style: id }, () => style = id)} />
            <small>
              {#if style === "native"}Оригинальные анимации и цвета Алисы из прошивки.
              {:else}Собственная анимация Джарвиса в цвете выбранного ассистента.{/if}
            </small>
          </div>
          <div class="f">
            <label for="led-ring-brightness">Яркость кольца</label>
            <SettingRange id="led-ring-brightness" label="Яркость кольца" min={5} max={100} step={5} value={ringBrightness} format={percent}
              onchange={(value) => change("brightness", { brightness: value }, () => ringBrightness = value)} />
          </div>
          <div class="f">
            <label for="led-moods">Цвет по настроению ответа</label>
            <SettingSelect id="led-moods" label="Цвет по настроению ответа" value={moodsOn} disabled={!!saving}
              onchange={(next) => toggle(next, "moods", (v) => moodsOn = v)} />
          </div>
        {/if}
      </div>
    </section>

    {#if supportsMusic}
      <section class="sec">
        <div class="sec-h"><h2>Музыка</h2></div>
        <div class="sec-b">
          <div class="f">
            <label for="led-music">Кольцо в такт музыке</label>
            <SettingSelect id="led-music" label="Кольцо в такт музыке" value={musicLighting} disabled={!!saving}
              onchange={(next) => toggle(next, "music", (v) => musicLighting = v)} />
          </div>
          {#if musicLighting}
            <div class="f">
              <label for="led-music-mode">Цвет и режим</label>
              <SettingSelect id="led-music-mode" label="Цвет и режим" options={musicModes} value={musicMode} disabled={!!saving}
                onchange={(id) => change("music_mode", { music_mode: id }, () => musicMode = id)} />
              <small>
                {#if musicMode === "alice"}Анимации спектра из прошивки Алисы: её палитра и движения.
                {:else if musicMode === "rgb"}Бас загорается красным и оранжевым, середина — зелёным, высокие частоты — синим и фиолетовым. На ударах волна ускоряется.
                {:else if musicMode === "custom"}Все капли одного выбранного цвета.
                {:else if musicMode === "gradient"}Главный цвет обложки переливается близкими оттенками. На сильных ударах баса вспыхивают белые огоньки. Без обложки кольцо гаснет.
                {:else}
                  {#if musicMode === "cover_one"}Всё кольцо светится главным цветом обложки.
                {:else if musicMode === "cover_two"}Первый цвет отвечает за бас, второй за середину и верха.
                {:else}Три цвета обложки для баса, середины и высоких частот.{/if}
                Если оттенков меньше, используются только те, что есть. Без обложки кольцо гаснет.{/if}
              </small>
            </div>
            {#if musicMode === "alice"}
              <div class="f">
                <label for="led-alice-preset">Анимация Алисы</label>
                <SettingSelect id="led-alice-preset" label="Анимация Алисы" options={alicePresets} value={alicePreset} disabled={!!saving}
                  onchange={(id) => change("alice_preset", { alice_preset: id }, () => alicePreset = id)} />
              </div>
            {/if}
            {#if musicMode === "custom"}
              <div class="f">
                <label for="led-music-color">Цвет капель</label>
                <label class={styles.colorPick}>
                  <input id="led-music-color" type="color" value={musicColor} disabled={!!saving} aria-label="Цвет капель"
                    onchange={(event) => {
                      const next = event.currentTarget.value;
                      if (next !== musicColor) void change("music_color", { music_color: next }, () => musicColor = next);
                    }}>
                  <span>{musicColor.toUpperCase()}</span>
                </label>
              </div>
            {/if}
            <div class="f">
              <label for="led-music-brightness">Яркость</label>
              <SettingRange id="led-music-brightness" label="Яркость капель" min={5} max={100} step={5} value={musicBrightness} format={percent}
                onchange={(value) => change("music_brightness", { music_brightness: value }, () => musicBrightness = value)} />
            </div>
          {/if}
          {#if supportsDisplay}
            <div class="f">
              <label for="led-music-display">Дисплей во время музыки</label>
              <SettingSelect id="led-music-display" label="Дисплей во время музыки" options={displayStyles} value={musicDisplay} disabled={!!saving}
                onchange={(id) => change("music_display", { music_display: id }, () => musicDisplay = id)} />
            </div>
          {/if}
          <div class="f">
            <label for="led-lamp">Ночник</label>
            <SettingSelect id="led-lamp" label="Ночник и лампы" value={lamp || ""} options={[["", "Выключен"], ...lamps]}
              disabled={!!saving} onchange={(id) => setLamp(id || null)} />
          </div>
        </div>
      </section>
    {/if}

    {#if supportsDisplay}
      <section class="sec">
        <div class="sec-h"><h2>Экран</h2></div>
        <div class="sec-b">
          <div class="f">
            <label for="led-eyes">Анимация во время разговора</label>
            <SettingSelect id="led-eyes" label="Анимация во время разговора" value={eyes} disabled={!!saving}
              onchange={(next) => toggle(next, "eyes", (v) => eyes = v)} />
          </div>
          {#if eyes}
            <div class="f">
              <label for="led-eye-style">Вид глазок</label>
              <SettingSelect id="led-eye-style" label="Вид глазок" options={[["small", "Человечек с ручками"], ["big", "Большие глаза"]]} value={eyeStyle} disabled={!!saving}
                onchange={(id) => change("eye_style", { eye_style: id }, () => eyeStyle = id)} />
            </div>
          {/if}
        </div>
      </section>
      <DisplayAnimation />
    {/if}
    {/if}
</div>
