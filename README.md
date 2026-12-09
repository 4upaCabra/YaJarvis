<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/">
    <img src="docs/cover.svg" alt="YaJarvis — живой ИИ, музыка без Алисы и умный дом прямо в Яндекс Станции" width="100%">
  </a>
</p>

<h1 align="center">Превратите Яндекс Станцию в умного голосового ИИ-ассистента</h1>

<p align="center">
  Живой разговор с Gemini, ChatGPT, Grok и ElevenLabs, музыка напрямую без Алисы и локальный умный дом за доли секунды.<br>
  Написан на чистом <strong>Rust</strong> и работает прямо внутри колонки — без ПК, подписок и домашнего сервера 24/7.
</p>

<p align="center">
  <a href="https://github.com/newfpv/YaJarvis/releases/latest"><img src="https://img.shields.io/github/v/release/newfpv/YaJarvis?style=flat-square&amp;label=release&amp;color=f77b2c&amp;labelColor=18181f" alt="Последний релиз"></a>
  <a href="https://github.com/newfpv/YaJarvis/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/newfpv/YaJarvis/release.yml?style=flat-square&amp;label=build&amp;labelColor=18181f" alt="Сборка релиза"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-f77b2c?style=flat-square&amp;labelColor=18181f" alt="Лицензия MIT"></a>
  <a href="#сколько-колонок-уже-с-джарвисом"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnewfpv%2FYaJarvis%2Fstats-data%2Fbadge.json&amp;style=flat-square" alt="Колонок с Джарвисом"></a>
</p>

<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/"><img src="https://img.shields.io/badge/%D0%9E%D1%82%D0%BA%D1%80%D1%8B%D1%82%D1%8C%20%D0%92%D0%B8%D0%BA%D0%B8%20%D0%B8%20%D0%B3%D0%B0%D0%B9%D0%B4%D1%8B-f77b2c?style=for-the-badge&amp;logo=gitbook&amp;logoColor=white" alt="Открыть Вики и гайды"></a>
  <a href="https://github.com/newfpv/YaJarvis/releases/latest/download/JarvisSetup-windows-amd64.exe"><img src="https://img.shields.io/badge/%D0%A1%D0%BA%D0%B0%D1%87%D0%B0%D1%82%D1%8C%20JarvisSetup%20(.exe)-1e1e26?style=for-the-badge&amp;logo=windows&amp;logoColor=white" alt="Скачать JarvisSetup (.exe)"></a>
  <a href="https://t.me/+xAN2r1SymYY5NTli"><img src="https://img.shields.io/badge/Telegram-%D0%BA%D0%B0%D0%BD%D0%B0%D0%BB-26A5E4?style=for-the-badge&amp;logo=telegram&amp;logoColor=white" alt="Telegram-канал"></a>
  <a href="https://t.me/+G8Ob8LbysApmZDdi"><img src="https://img.shields.io/badge/%D0%A7%D0%B0%D1%82%20%D0%BF%D0%BE%D0%B4%D0%B4%D0%B5%D1%80%D0%B6%D0%BA%D0%B8%2024%2F7-1c88c7?style=for-the-badge&amp;logo=telegram&amp;logoColor=white" alt="Чат поддержки 24/7"></a>
</p>

<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/"><strong>Вики (docs.neewfpv.com)</strong></a> ·
  <a href="#установка-за-5-минут-по-wi-fi"><strong>Установка по Wi-Fi</strong></a> ·
  <a href="#веб-панель-прямо-внутри-колонки"><strong>Скриншоты панели</strong></a> ·
  <a href="https://docs.neewfpv.com/yajarvis/setup/ai-providers/"><strong>Бесплатные ИИ (0 ₽)</strong></a> ·
  <a href="https://t.me/+G8Ob8LbysApmZDdi"><strong>Помощь 24/7</strong></a>
</p>

![Главная панель YaJarvis: диалоги, состояние колонки и музыкальный плеер](docs/screenshots/dashboard.png)

---

## Почему ставят YaJarvis

Обычная колонка слышит только команды из жёсткого списка Яндекса. **YaJarvis** добавляет рядом со штатной Алисой — или полностью вместо неё — полноценный голосовой интеллект, музыку и автоматизации внутри самой Станции.

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Живой разговор с перебиванием</h3>
      Полнодуплексный голос на <strong>Google Gemini Live</strong>, <strong>ChatGPT Plus/Pro</strong>, <strong>OpenAI</strong>, <strong>Grok</strong>, <strong>ElevenLabs</strong>, <strong>OpenRouter</strong> и локальной <strong>Ollama</strong>. Помнит историю, понимает с полуслова и перебивается как в живом разговоре.
    </td>
    <td width="50%" valign="top">
      <h3>Старт за 0 ₽ без привязки карты</h3>
      Код открыт под лицензией <strong>MIT</strong> — никаких подписок автору, посредников и скрытых платежей. Достаточно бесплатного API-ключа Gemini (или пула ключей с разных аккаунтов).
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Рядом с Алисой — или полностью без неё</h3>
      Оставьте Алису на её слове пробуждения или включите автономный режим <strong>«Без Алисы»</strong>: собственные таймеры, будильники, Яндекс Музыка «Моя волна», YouTube и локальный микрофонный тракт.
    </td>
    <td width="50%" valign="top">
      <h3>Умный дом за доли секунды</h3>
      Прямая работа с <strong>Home Assistant</strong> (REST + WebSocket + мост озвучки уведомлений), мгновенные офлайн-фразы <strong>Vosk</strong>, <strong>Smart Life (Tuya)</strong>, <strong>Xiaomi Mi Home</strong> и <strong>Яндекс Умный дом</strong>.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Любое имя колонки 100% локально</h3>
      Локальный детектор без облака: <em>«Джарвис»</em>, <em>«Алиса»</em>, <em>«Яндекс»</em> или обучение собственного слова пробуждения под ваш голос. Можно создать несколько ассистентов со своими голосами и характерами.
    </td>
    <td width="50%" valign="top">
      <h3>Встроенный точечный VPN и 13+ плагинов</h3>
      Маршрутизатор <strong>VLESS / REALITY / Vision</strong> пропускает через VPN только выбранные ИИ-сервисы — Алиса и умный дом работают без задержек. Официальные плагины ставятся в один клик, свои пишутся на <strong>Lua 5.4</strong> или <strong>Rust</strong>.
    </td>
  </tr>
</table>

---

## Установка за 5 минут по Wi-Fi

Понадобится Яндекс Станция с **предварительно разблокированным root-доступом и ADB по сети** ([Yandex Station Extended](https://hackalice.me/)) и компьютер в той же сети Wi-Fi. После установки ПК можно выключить — колонка работает полностью сама.

1. **Скачайте установщик [`JarvisSetup-windows-amd64.exe`](https://github.com/newfpv/YaJarvis/releases/latest/download/JarvisSetup-windows-amd64.exe)** для Windows *(готовые бинарники для macOS Intel/Apple Silicon и Linux x64/ARM64 лежат на странице [последнего релиза](https://github.com/newfpv/YaJarvis/releases/latest))*.
2. **Запустите и выберите Станцию:** в браузере откроется графический установщик — он сам найдёт колонку по Wi-Fi, определит модель и архитектуру, при необходимости подтянет `adb` и поставит YaJarvis в один клик *(так же в один клик он умеет обновлять или полностью удалять Джарвиса)*.
3. **Откройте веб-панель колонки (`http://IP-КОЛОНКИ:8080`):** вставьте бесплатный ключ ИИ или войдите в ChatGPT, при необходимости включите VPN — и скажите **«Джарвис»**.

<details>
<summary><strong>Альтернатива: запуск одной командой в терминале (Windows / macOS / Linux)</strong></summary>

**Windows (PowerShell):**

```powershell
irm https://github.com/newfpv/YaJarvis/releases/latest/download/install.ps1 | iex
```

**macOS и Linux:**

```sh
curl -fsSL https://github.com/newfpv/YaJarvis/releases/latest/download/install.sh | sh
```

</details>

> **[Открыть пошаговый быстрый старт и список поддерживаемых моделей на Вики →](https://docs.neewfpv.com/yajarvis/start/quickstart/)**

---

## Веб-панель прямо внутри колонки

Чистая установка не требует отдельного сервера: вся настройка, чаты, графики нагрузки, обновление в один клик и редактор плагинов работают прямо по локальному адресу колонки.

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/connections.png" alt="Подключения голосовых сервисов, умного дома, музыки и плагинов" width="100%"><br>
      <sub><strong>Подключения</strong> — ключи ИИ, умный дом, музыка, VPN и каталог плагинов</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/assistant.png" alt="Выбор голосового движка, модели и характера ассистента" width="100%"><br>
      <sub><strong>Ассистенты</strong> — голосовой движок, модель, голос и характер</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/charts.png" alt="Графики нагрузки процессора, памяти, температуры и Wi-Fi" width="100%"><br>
      <sub><strong>Графики</strong> — нагрузка CPU, память, температура и сигнал Wi-Fi</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/installer.png" alt="Графический установщик JarvisSetup по Wi-Fi" width="100%"><br>
      <sub><strong>Установщик</strong> — автопоиск колонки в Wi-Fi, журнал и удаление</sub>
    </td>
  </tr>
</table>

---

## Сколько колонок уже с Джарвисом

<p align="center">
  <img src="https://raw.githubusercontent.com/newfpv/YaJarvis/stats-data/stats.svg" alt="Счётчик установок YaJarvis: колонки по моделям и версиям" width="100%">
</p>

Счётчик полностью анонимен: при первом запуске и смене версии колонка один раз запрашивает пустой файл из релиза [`stats`](https://github.com/newfpv/YaJarvis/releases/tag/stats), передавая только модель Станции и версию YaJarvis — без IP-адресов, ключей и идентификаторов. Отключается в панели в один клик (**Безопасность → Счётчик установок**).

---

## Вся документация — на новой Вики

Все руководства, пошаговые схемы, подборки промптов и справочники разработчика перенесены на **[docs.neewfpv.com/yajarvis](https://docs.neewfpv.com/yajarvis/)**, чтобы в репозитории оставался только чистый код и актуальные релизы.

| Раздел на Вики | Что внутри |
| :--- | :--- |
| **[Быстрый старт и установка](https://docs.neewfpv.com/yajarvis/start/quickstart/)** · **[Модели колонок](https://docs.neewfpv.com/yajarvis/start/speakers/)** | Требования, установка по Wi-Fi, совместимость всех Станций, автообновления и удаление |
| **[AI-провайдеры и старт за 0 ₽](https://docs.neewfpv.com/yajarvis/setup/ai-providers/)** · **[Встроенный VPN](https://docs.neewfpv.com/yajarvis/setup/vpn-proxy/)** | Получение бесплатных ключей, пулы аккаунтов Gemini/ElevenLabs, ChatGPT Plus/Pro, настройка VLESS |
| **[Режим без Алисы](https://docs.neewfpv.com/yajarvis/features/standalone-wifi/)** · **[Музыка без Алисы](https://docs.neewfpv.com/yajarvis/features/music/)** | Автономная работа, Яндекс Музыка «Моя волна», YouTube, локальные таймеры и `jarvis-vqe` |
| **[Умный дом](https://docs.neewfpv.com/yajarvis/features/smart-home/)** · **[Мост HA и Vosk](https://docs.neewfpv.com/yajarvis/features/ha-bridge-vosk/)** | Home Assistant, быстрые офлайн-фразы Vosk, готовый YAML, Smart Life, Xiaomi и Яндекс Умный дом |
| **[Слово активации](https://docs.neewfpv.com/yajarvis/features/wakeword/)** · **[Плагины и память](https://docs.neewfpv.com/yajarvis/features/plugins-extras/)** | Локальный детектор, дообучение под свой голос, профили ассистентов, 13+ официальных пакетов |
| **[Решение проблем](https://docs.neewfpv.com/yajarvis/troubleshooting/install-mic/)** · **[Приватность](https://docs.neewfpv.com/yajarvis/troubleshooting/privacy/)** | Сброс пароля колонки, диагностика микрофона и Wi-Fi, квоты, шифрование и хранение ключей |
| **[Разработчикам (SDK)](https://docs.neewfpv.com/yajarvis/dev/)** · **[Для ИИ-агентов](https://docs.neewfpv.com/llms.txt)** | Создание плагинов на **Lua 5.4** и **Rust**, спецификация `PLUGIN-AGENT.md` и [`llms-full.txt`](https://docs.neewfpv.com/llms-full.txt) |

---

## Сообщество и поддержка 24/7

Если **YaJarvis** оказался полезным — поставьте **Star** вверху страницы, это лучшая мотивация развивать проект дальше.

- **[Telegram-канал YaJarvis](https://t.me/+xAN2r1SymYY5NTli)** — анонсы новых версий, обзоры фич и новости разработки.
- **[Telegram-чат поддержки 24/7](https://t.me/+G8Ob8LbysApmZDdi)** — дружелюбное сообщество и круглосуточный бот-помощник по базе знаний: помогут даже с самыми базовыми вопросами без снобизма.
- **[GitHub Issues](https://github.com/newfpv/YaJarvis/issues)** — баг-репорты и предложения по улучшению *(не забудьте приложить «Отчёт для баг-репорта» из вкладки **Логи** — ваши ключи и ссылки VPN там уже скрыты; если пользуетесь ИИ-агентом, дайте ему [`AGENTS.md`](AGENTS.md))*.

---

## Авторы, благодарности и лицензия

Участники и авторы открытых проектов, на которых держится и опирается YaJarvis:

<table>
<tr>
<td align="center" width="110"><a href="https://github.com/i7d3v3l0p3r"><img src="https://github.com/i7d3v3l0p3r.png?size=96" width="48" alt="i7d3v3l0p3r"><br><sub><b>i7d3v3l0p3r</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/dimap"><img src="https://github.com/dimap.png?size=96" width="48" alt="dimap"><br><sub><b>dimap</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/Marker284"><img src="https://github.com/Marker284.png?size=96" width="48" alt="Marker284"><br><sub><b>Marker284</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/rison1337"><img src="https://github.com/rison1337.png?size=96" width="48" alt="rison1337"><br><sub><b>rison1337</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/amirilivice"><img src="https://github.com/amirilivice.png?size=96" width="48" alt="amirilivice"><br><sub><b>amirilivice</b></sub></a></td>
</tr>
<tr>
<td align="center" width="110"><a href="https://github.com/tangenx"><img src="https://github.com/tangenx.png?size=96" width="48" alt="tangenx"><br><sub><b>tangenx</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/Morvex885"><img src="https://github.com/Morvex885.png?size=96" width="48" alt="Morvex885"><br><sub><b>Morvex885</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/nyakokitsu"><img src="https://github.com/nyakokitsu.png?size=96" width="48" alt="nyakokitsu"><br><sub><b>nyakokitsu</b></sub></a></td>
<td align="center" width="110"><a href="https://github.com/dscripka"><img src="https://github.com/dscripka.png?size=96" width="48" alt="dscripka"><br><sub><b>dscripka</b></sub></a></td>
<td align="center" width="110"></td>
</tr>
</table>

Спасибо **[i7d3v3l0p3r](https://github.com/i7d3v3l0p3r)** за перенос панели и установщика на SvelteKit, доработки плагина обучения и профиля Firefox для VLESS REALITY; **[dimap](https://github.com/dimap)** — за вдохновивший дизайн [yapanel](https://github.com/dimap/yapanel-web); **[Marker284 и сообществу Yandex Station Extended](https://github.com/Marker284/yandex-station-extended)** — за исследования Станций; **[rison1337](https://github.com/rison1337/Alisa-ChatGPT-voice-assistant)** и **[amirilivice](https://github.com/amirilivice/quasard)** — за проекты, ставшие отправной точкой.

Полный список библиотек и благодарностей — в **[CREDITS.md](CREDITS.md)**, лицензии сторонних компонентов — в **[THIRD_PARTY.md](THIRD_PARTY.md)** и **[LICENSES](LICENSES)**.

**[MIT License](LICENSE)** · YaJarvis — независимый open-source проект сообщества, не является официальным продуктом производителей колонок и используемых AI-сервисов.
