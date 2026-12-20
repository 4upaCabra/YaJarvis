<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/">
    <img src="docs/readme/hero.png" alt="YaJarvis на Яндекс Станции. Главная панель с ассистентами, чатом, плеером и расписанием" width="100%">
  </a>
</p>

<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/"><img src="docs/readme/btn-wiki.png" height="44" alt="Открыть Вики"></a>&nbsp;&nbsp;
  <a href="https://github.com/newfpv/YaJarvis/releases/latest/download/JarvisSetup-windows-amd64.exe"><img src="docs/readme/btn-download.png" height="44" alt="Скачать JarvisSetup.exe"></a>&nbsp;&nbsp;
  <a href="https://t.me/+xAN2r1SymYY5NTli"><img src="docs/readme/btn-tg-channel.png" height="44" alt="Telegram-канал"></a>&nbsp;&nbsp;
  <a href="https://t.me/+G8Ob8LbysApmZDdi"><img src="docs/readme/btn-tg-chat.png" height="44" alt="Поддержка 24/7"></a>
</p>

<p align="center">
  <a href="https://github.com/newfpv/YaJarvis/releases/latest"><img src="https://img.shields.io/github/v/release/newfpv/YaJarvis?style=flat-square&amp;label=release&amp;color=23232e&amp;labelColor=14141b" alt="Последний релиз"></a>
  <a href="https://github.com/newfpv/YaJarvis/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/newfpv/YaJarvis/release.yml?style=flat-square&amp;label=build&amp;color=23232e&amp;labelColor=14141b" alt="Сборка релиза"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-23232e?style=flat-square&amp;labelColor=14141b" alt="Лицензия MIT"></a>
  <a href="#stats"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnewfpv%2FYaJarvis%2Fstats-data%2Fbadge.json&amp;style=flat-square&amp;color=23232e&amp;labelColor=14141b" alt="Установки YaJarvis"></a>
</p>

## [YaJarvis 0.11.0](https://docs.neewfpv.com/yajarvis/changelog/v0.11.0/)  `NEW`

**YaJarvis переходит из альфы в бету.** На скриншотах показан новый интерфейс 0.11.0 с демонстрационными данными. Кнопка скачивания ведёт на [последний опубликованный релиз](https://github.com/newfpv/YaJarvis/releases/latest).

На главной странице можно написать ассистенту, переключить трек и поставить будильник. Откройте **Настройки** или нажмите **Ctrl+K**, чтобы найти нужный раздел.

- **[Ассистенты](https://docs.neewfpv.com/yajarvis/profile/).** Выберите голос и слово активации для каждого профиля. В [режиме без Алисы](https://docs.neewfpv.com/yajarvis/alice/) слова «Алиса» и «Яндекс» можно назначить своим помощникам, если их распознаёт прошивка.
- **[Музыка](https://docs.neewfpv.com/yajarvis/player/).** Ищите треки, управляйте очередью и возвращайтесь к недавно прослушанным записям. Для нескольких Станций доступны [мультирум и стереопара](https://docs.neewfpv.com/yajarvis/multiroom/).
- **[Колонки дома](https://docs.neewfpv.com/yajarvis/house/).** Свяжите Станции в разных комнатах и скажите «Джарвис, позвони на кухню». [Как принимать и завершать звонки](https://docs.neewfpv.com/yajarvis/calls/).
- **[Свет и часы Миди](https://docs.neewfpv.com/yajarvis/editor/).** Показывайте кадры на дисплее во время рисования, назначайте анимации на события и включайте [эквалайзер под музыку](https://docs.neewfpv.com/yajarvis/ledmusic/).
- **[Умный дом](https://docs.neewfpv.com/yajarvis/home/).** Подключите лампы, розетки и датчики через [Home Assistant](https://docs.neewfpv.com/yajarvis/ha/) или настройте [Zigbee на совместимой Миди](https://docs.neewfpv.com/yajarvis/zigbee/).

<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/changelog/v0.11.0/">
    <img src="docs/readme/showcase.png" alt="Новый плеер с очередью и историей, настройки колонок дома и редактор анимаций для часов Миди" width="100%">
  </a>
</p>

## Установка

Сначала проверьте [модель и ревизию Станции](https://docs.neewfpv.com/yajarvis/models/). Для установки нужен root. [Как получить доступ на поддерживаемой модели](https://hackalice.me/).

<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/install/">
    <img src="docs/readme/install.png" alt="Установщик JarvisSetup. Подключите Станцию и компьютер к одной сети, выберите колонку и откройте мастер настройки" width="100%">
  </a>
</p>

<p align="center">
  <a href="https://github.com/newfpv/YaJarvis/releases/latest/download/JarvisSetup-windows-amd64.exe"><img src="docs/readme/btn-install-win.png" height="40" alt="JarvisSetup.exe (Windows)"></a>&nbsp;
  <a href="https://github.com/newfpv/YaJarvis/releases/latest"><img src="docs/readme/btn-install-unix.png" height="40" alt="macOS / Linux"></a>&nbsp;
  <a href="https://hackalice.me/"><img src="docs/readme/btn-install-root.png" height="40" alt="Получить root (hackalice.me)"></a>&nbsp;
  <a href="https://docs.neewfpv.com/yajarvis/install/"><img src="docs/readme/btn-install-guide.png" height="40" alt="Быстрый старт"></a>
</p>

<details>
<summary><sub>Или установить одной командой в терминале (PowerShell / macOS / Linux)</sub></summary>

```powershell
# Windows (PowerShell)
irm https://github.com/newfpv/YaJarvis/releases/latest/download/install.ps1 | iex
```

```sh
# macOS и Linux
curl -fsSL https://github.com/newfpv/YaJarvis/releases/latest/download/install.sh | sh
```

</details>

**Первый запуск** · [Вход в панель](https://docs.neewfpv.com/yajarvis/panel/) → [Мастер настройки](https://docs.neewfpv.com/yajarvis/wizard/) → [Выбор сервиса](https://docs.neewfpv.com/yajarvis/ai/) → [Первый разговор](https://docs.neewfpv.com/yajarvis/first/)

Если YaJarvis уже установлен, [сохраните резервную копию](https://docs.neewfpv.com/yajarvis/backup/) и откройте [инструкцию по обновлению](https://docs.neewfpv.com/yajarvis/updates/).

<p align="center">
  <a id="stats"></a>
  <img src="https://raw.githubusercontent.com/newfpv/YaJarvis/stats-data/stats.svg" alt="Счётчик установок YaJarvis: колонки по моделям и версиям" width="100%">
</p>

<sub><a href="https://github.com/newfpv/YaJarvis/blob/stats-data/hardware.md">Оценка уникальных колонок с 0.11.0 ↗</a></sub>

<details>
<summary><sub>Как работает счётчик и как его отключить</sub></summary>

<sub>Основной счётчик использует скачивания служебных файлов GitHub по модели и версии. С 0.11.0 есть вторая, независимая оценка. Колонка локально выбирает общую группу по аппаратному идентификатору и скачивает один файл этой группы. Серийный номер и хеш в запросах не передаются. При полном сбросе с тем же идентификатором группа не меняется. Оба счётчика отключаются в <strong>Настройки → Обновления → Счётчик установок</strong>.</sub>

</details>

## Помощь и разработка

[Панель не открывается](https://docs.neewfpv.com/yajarvis/no-panel/) · [Колонка не слышит](https://docs.neewfpv.com/yajarvis/no-voice/) · [Отчёт для поддержки](https://docs.neewfpv.com/yajarvis/diagnostics/) · [Создание плагинов](https://docs.neewfpv.com/yajarvis/dev/) · [История обновлений](https://docs.neewfpv.com/yajarvis/changelog/)

<p align="center">
  <a href="https://docs.neewfpv.com/yajarvis/"><img src="docs/readme/btn-wiki.png" height="44" alt="Открыть Вики"></a>&nbsp;&nbsp;
  <a href="https://t.me/+xAN2r1SymYY5NTli"><img src="docs/readme/btn-tg-channel.png" height="44" alt="Telegram-канал"></a>&nbsp;&nbsp;
  <a href="https://t.me/+G8Ob8LbysApmZDdi"><img src="docs/readme/btn-tg-chat.png" height="44" alt="Поддержка 24/7"></a>&nbsp;&nbsp;
  <a href="https://github.com/newfpv/YaJarvis/issues"><img src="docs/readme/btn-issues.png" height="44" alt="GitHub Issues"></a>
</p>

<br>

---

<p align="center">
  <a href="https://github.com/i7d3v3l0p3r" title="i7d3v3l0p3r"><img src="https://github.com/i7d3v3l0p3r.png?size=64" width="28" alt="i7d3v3l0p3r"></a>&nbsp;
  <a href="https://github.com/dimap" title="dimap"><img src="https://github.com/dimap.png?size=64" width="28" alt="dimap"></a>&nbsp;
  <a href="https://github.com/Marker284" title="Marker284"><img src="https://github.com/Marker284.png?size=64" width="28" alt="Marker284"></a>&nbsp;
  <a href="https://github.com/rison1337" title="rison1337"><img src="https://github.com/rison1337.png?size=64" width="28" alt="rison1337"></a>&nbsp;
  <a href="https://github.com/amirilivice" title="amirilivice"><img src="https://github.com/amirilivice.png?size=64" width="28" alt="amirilivice"></a>&nbsp;
  <a href="https://github.com/tangenx" title="tangenx"><img src="https://github.com/tangenx.png?size=64" width="28" alt="tangenx"></a>&nbsp;
  <a href="https://github.com/Morvex885" title="Morvex885"><img src="https://github.com/Morvex885.png?size=64" width="28" alt="Morvex885"></a>&nbsp;
  <a href="https://github.com/nyakokitsu" title="nyakokitsu"><img src="https://github.com/nyakokitsu.png?size=64" width="28" alt="nyakokitsu"></a>&nbsp;
  <a href="https://github.com/dscripka" title="dscripka"><img src="https://github.com/dscripka.png?size=64" width="28" alt="dscripka"></a>
</p>

<p align="center">
  <sub>
    <a href="CREDITS.md">Авторы и благодарности</a> · <a href="THIRD_PARTY.md">THIRD_PARTY</a> · <a href="LICENSES">LICENSES</a> · <a href="LICENSE">MIT License</a> · <a href="AGENTS.md">AGENTS.md</a> · <a href="https://docs.neewfpv.com/llms.txt">llms.txt</a><br>
    Независимый open-source проект сообщества · не является официальным продуктом Яндекса и AI-провайдеров
  </sub>
</p>
