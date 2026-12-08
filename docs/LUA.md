# Лёгкие плагины Lua

> Полное руководство по архитектуре, манифесту `plugin.json`, правам, категориям, отладке и публикации в каталог GitHub см. в **[Вики по плагинам](PLUGINS.md)**.

Плагин работает в отдельной Lua 5.4 VM внутри процесса Rust, без отдельной программы.
Установка, включение, отключение, удаление и настройки используют обычную страницу «Плагины».
Для zip-установки положите `plugin.json` и `main.lua` в корень архива (размер `main.lua` до 512 КБ).
Рабочий пример: `plugins/examples/lua-coin/`.

`plugin.json`: `kind: "lua"`, `main: "main.lua"`, `api: 1`. Поля `settings` поддерживают типы `text`, `password`, `bool`, `number`, `select` (с `options`) и `textarea`. Права (`permissions`):

- `tools` — регистрация инструментов модели;
- `commands` — обработка фраз без обращения к модели (`command` и `voice_command`);
- `events` — подписка на жизненный цикл диалога через `on_event(ev)`;
- `say` — функция `jarvis.say(text)` для озвучки;
- `ask` — `jarvis.ask(text, { speak? })` (запрос в ассистента/команды; также включает `transcribe`);
- `transcribe` — `jarvis.transcribe(audio_b64, { format?, language? })`;
- `network` — `jarvis.fetch(url, options)` и (совместно с `provides: ["music"]`) встроенный плеер `jarvis.audio.*`; разрешённые хосты задаются массивом `network_allow` в манифесте;
- `storage` — `jarvis.store.get(key)` и `set(key, value)`; значение `nil` удаляет ключ;
- `timers` — `jarvis.timers.after(ms, callback)`, `every(ms, callback)` и `cancel(id)`.

Скрипт возвращает таблицу с необязательными полями:

```lua
return {
  init = function() jarvis.status('Готов') end,
  configure = function(settings) end,
  command = function(text)
    if text == 'моя команда' then return 'Ответ' end
    return nil -- фразу обрабатывают другие плагины и модель
  end,
  tools = {{
    name = 'my_tool', description = 'Описание',
    parameters = {type = 'object', properties = {}},
    handler = function(args) return 'Ответ' end,
  }},
}
```

`command` получает канонизированный текст: нижний регистр,
без знаков препинания и обращения «Джарвис». Возврат строки означает обработанную
команду; также поддерживается `{handled = true, answer = 'Ответ'}`.

`jarvis.settings` содержит значения настроек с умолчаниями из манифеста (для `type: "password"` передача `null` удаляет сохранённый секрет, а `""` сохраняет прежний).
При изменении настроек таблица заменяется перед вызовом `configure(settings)`.
`jarvis.info` содержит город, часовой пояс, комнату, язык, модель колонки и имя ассистента.
`jarvis.log(text)` пишет в журнал, `jarvis.status(text)` показывает статус плагина.
`jarvis.json.encode(value)` и `jarvis.json.decode(text)` преобразуют JSON (пустую таблицу `{}` Lua сериализует как `{}`; для пустого JSON-массива `[]` используйте `jarvis.json.decode("[]")`).
Дополнительно доступны экспорты `on_event(ev)` (`events`), `panel_action(req)` (при объявленных `actions`), `voice_command(req)` (`wake_phrase` / `command_prefixes` + `commands`) и `music(req)` / `volume(req)` (`provides: ["music"]`).

Включены стандартные `table`, `string`, `math`, `utf8` и базовые функции Lua.
Прямого доступа к ОС, файлам, процессам, package/require, debug и загрузке байткода нет.
HTTP доступен только с правом `network` и непустым `network_allow`: точный хост,
origin (`https://example.org`) или поддомены (`*.example.org`). Каждый redirect
проверяется заново; HTTPS не понижается до HTTP, заголовки не пересылаются на другой
origin. Маршрут использует настройку VPN подключения «Плагины»; ошибка VPN не
приводит к прямому запросу. Ответ ограничен 1 МиБ, поддерживается текст UTF-8.
Сертификаты проверяются по списку Mozilla. Сервисам на сертификатах Минцифры (GigaChat,
Сбер, Госуслуги) нужен `"tls_roots": ["russian_trusted"]` в манифесте: этот корень
добавляется только к `jarvis.fetch` вашего плагина. Отключить проверку TLS нельзя.
`fetch` возвращает `{status, ok, body}`; JSON разбирается через `jarvis.json.decode`.
`options` допускает `method`, строковый `body`, таблицу строковых `headers`, `timeout_ms` (в миллисекундах, от 1000 до 25000), а также бинарные поля для STT/TTS:
- `body_base64` — тело запроса в Base64 (до 3 МиБ);
- `multipart` — массив частей `{name, value}` или `{name, filename, content_type, data_base64}` (до 4 МиБ, `Content-Type: multipart/form-data` выставляется автоматически);
- `response_encoding = "base64"` — вернуть ответ в поле `body_base64` вместо `body` (до 4 МиБ).
Нельзя одновременно указывать `body`, `body_base64` и `multipart`.
Хранилище ограничено 256 КиБ, сохраняется атомарно отдельно от файлов установленного
плагина и переживает его обновление. На плагин допускается 64 таймера; период
повторного таймера — от 100 мс. Отключение останавливает таймеры и HTTP.
`jarvis.now()` — Unix-время в миллисекундах; `jarvis.md5(text)` — строчный hex MD5 (с `0.10.35`); `urlencode(text)` кодирует параметр URL,
`normalize(text)` приводит текст к формату быстрых команд (удаляя ведущее обращение «Джарвис» / «jarvis» / «Алиса»),
`norm(text)` приводит строку к нижнему регистру (`ё → е`) без пунктуации, `random(min,max)`
возвращает целое из системного источника случайности.
Для прав `ask` и `transcribe` доступны `jarvis.ask(text, { speak = false })` и `jarvis.transcribe(audio_b64, { format = "ogg", language = "ru" })`.
На VM выделяется до 12 МиБ памяти, Lua-вызов ограничен двумя секундами вычисления и
20 секундами общего времени с HTTP (30 секунд для `transcribe` и `speak`),
очередь — 16 запросами. Ограничение времени проверяется Lua hook; длинные операции
стандартной C-библиотеки завершаются до следующей проверки hook.
Имена встроенных инструментов ядра и дубликаты инструментов запрещены.

## Своя текстовая модель

Добавьте в манифест `"provides": ["llm"]` и `"min_core": "0.9.84"`. Экспортируйте одну функцию:

```lua
return {
  chat = function(request)
    local last = request.messages[#request.messages]
    return "Получено: " .. last.content
  end,
}
```

Установите ZIP в «Подключениях». В настройках ассистента выберите плагин в поле «Текстовая модель из плагина» или соберите свой голосовой пайплайн (`STT → LLM → TTS`). На главной отправьте сообщение или пообщайтесь голосом. Плагин работает в переписке и классической голосовой цепочке.

- `request.messages` содержит сообщения с полями `role` и `content`. Ядро передаёт инструкции ассистента, историю текущей голосовой сессии и вопрос. При вызове инструмента добавляются сообщения `assistant` и `tool` этой реплики.
- `request.model` содержит модель, заданную в профиле ассистента (если указана).
- `request.tools` содержит доступные инструменты в формате Chat Completions. Для обычного ответа верните строку.
- Для вызова инструмента верните `{text = "", tool_calls = {{id = "call_1", name = "имя", arguments = "{}"}}}`. `arguments` принимает строку с объектом JSON. Ядро проверит имя по выданному списку, выполнит инструмент и снова вызовет `chat` с результатом. Доступно до пяти вызовов `chat` на реплику и до 16 инструментов за вызов.
- Для своего HTTP API добавьте право `network` и внесите точный origin сервера в `network_allow`. Ключ объявите настройкой с `"type": "password"` и читайте через `jarvis.settings`.

Готовый шаблон с поддержкой `tools` и выбором модели на профиль: `plugins/examples/lua-openrouter/`.

## Свои распознавание (STT) и озвучка (TTS)

Добавьте в `plugin.json` `"provides": ["stt"]` и/или `"provides": ["tts"]`:

- **STT** — экспортируйте `transcribe = function(request) return { text = "..." } end`. В `request` приходят `audio_b64` (WAV), `format` (`"wav"`), `rate` (`16000`), `model` и `language`.
- **TTS** — экспортируйте `speak = function(request) return { audio = "<base64 pcm16>", rate = 24000 } end` (поддерживаются 16000, 24000 и 48000 Гц, моно 16-bit signed LE PCM). В `request` приходят `text`, `voice`, `model` и `language`.
- **Список голосов (необязательно)** — для TTS-плагина можно добавить `voices = function() return {{ id = "v1", name = "Голос 1", note = "описание" }} end`, тогда панель покажет выбор голосов при настройке ассистента.

## Свой музыкальный провайдер (`provides: ["music"]`)

С **`min_core: "0.10.35"`** комбинация `"provides": ["music"]` и `"network"` в `permissions` открывает встроенный потоковый MP3-плеер **`jarvis.audio.*`** (эталон: [`plugins/yandex-music/`](../plugins/yandex-music)):

- `jarvis.audio.play(url, { start_sec?, duration? })` → `{ ok = true, generation }` (MP3 декодируется ядром в 48 кГц в фоне через `aplay`/`mini1-pcm`; `connect_timeout = 10 с`, `read_timeout = 20 с`, без общего таймаута, `1×` автопереподключение и перемотка по `Range`, маршрутизация через VPN «Плагины» и `network_allow`);
- `jarvis.audio.stop()` → `true`;
- `jarvis.audio.set_gain(v)` → `true` (`0.0..1.0`, по умолчанию `0.475`; ядро само приглушает громкость при диалоге через `volume({ v })`, даже без экспорта `volume`);
- `jarvis.audio.state()` → `{ active, playing, buffering, ended, pos, dur, error, generation }`.

Подробный контракт `music(req)` (`play`, `pause`, `resume`, `stop`, `state`, `snapshot`, `next`/`related`, `prev`, `seek`, `like`, `play_liked`, `play_playlist` и др.) см. в [PLUGINS.md](PLUGINS.md#56b-свой-музыкальный-провайдер-provides-music). Для `op == "next"` / `"related"` возвращайте `"Включил «<Title>»."` или объект `Track`.

Обычная сборка включает Lua. Для сборки без интерпретатора и его зависимостей:

```sh
cd jarvis
cargo build --release --target aarch64-unknown-linux-musl --no-default-features
```

Lua является исполняемым кодом внутри процесса. Ограничения VM не заменяют
проверку исходников распространяемого плагина.
