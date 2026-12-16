local API_BASE = jarvis.telegram_api_base or "https://api.telegram.org"
local MAX_VOICE_BYTES = 3500000
local MAX_MSG_BYTES = 3900

local poll_timer = nil
local poll_gen = 0
local fail_streak = 0
local last_logged_err = nil
local last_chat_id_cache = nil

local function trim(s)
  return (tostring(s or ""):gsub("^%s+", ""):gsub("%s+$", ""))
end

local function clean_err(e)
  local s = tostring(e or "")
  s = s:gsub("[\r\n]+stack traceback:.*$", "")
  s = s:gsub("/bot[^/%s]+", "/bot***")
  s = s:gsub("%s+", " ")
  return trim(s)
end

local function parse_allowed()
  local map = {}
  local order = {}
  local raw = tostring(jarvis.settings.allowed_users or "")
  for id in string.gmatch(raw, "%-?%d+") do
    if not map[id] then
      map[id] = true
      table.insert(order, id)
    end
  end
  return map, order
end

local function api_url(token, method)
  return API_BASE .. "/bot" .. token .. "/" .. method
end

local function tg_call(token, method, body, timeout_ms)
  if trim(token) == "" then
    return nil, "Не задан Bot Token"
  end
  local opts = { timeout_ms = timeout_ms or 12000 }
  if body ~= nil then
    opts.method = "POST"
    opts.headers = { ["Content-Type"] = "application/json" }
    opts.body = jarvis.json.encode(body)
  end
  local ok_req, res = pcall(jarvis.fetch, api_url(token, method), opts)
  if not ok_req then
    return nil, clean_err(res)
  end
  local ok_dec, data = pcall(jarvis.json.decode, res.body)
  if not ok_dec or type(data) ~= "table" then
    return nil, "HTTP " .. tostring(res.status) .. ": неверный JSON"
  end
  if not res.ok or not data.ok then
    return nil, tostring(data.description or ("Telegram HTTP " .. tostring(res.status)))
  end
  return data.result, nil
end

local function utf8_cut_point(s, max_bytes)
  if #s <= max_bytes then
    return #s
  end
  local cut = max_bytes
  while cut > 1 do
    local b = string.byte(s, cut + 1)
    if not b or b < 128 or b >= 192 then
      break
    end
    cut = cut - 1
  end
  local sub = string.sub(s, 1, cut)
  local nl = string.match(sub, ".*\n()")
  if nl and nl > math.floor(max_bytes / 2) then
    return nl - 1
  end
  return cut
end

local function send_text(token, chat_id, text)
  local msg = tostring(text or "")
  if msg == "" then
    msg = "Готово."
  end
  local last_err = nil
  local pos = 1
  while pos <= #msg do
    local rest = string.sub(msg, pos)
    local cut = utf8_cut_point(rest, MAX_MSG_BYTES)
    if cut < 1 then
      cut = #rest
    end
    local chunk = string.sub(rest, 1, cut)
    local _, err = tg_call(token, "sendMessage", {
      chat_id = chat_id,
      text = chunk,
    }, 10000)
    if err then
      jarvis.log("ошибка sendMessage: " .. tostring(err))
      last_err = err
    end
    pos = pos + cut
  end
  return last_err
end

local function guess_audio_format(file_path)
  local path = tostring(file_path or "")
  local ext = string.match(path, "%.([A-Za-z0-9]+)$")
  if not ext then
    return "ogg"
  end
  local low = string.lower(ext)
  if low == "oga" or low == "ogg" or low == "opus" then
    return "ogg"
  elseif low == "wav" then
    return "wav"
  elseif low == "mp3" then
    return "mp3"
  elseif low == "m4a" then
    return "m4a"
  elseif low == "webm" then
    return "webm"
  end
  return "ogg"
end

local function handle_voice(token, msg)
  local media = msg.voice or msg.audio
  if type(media) ~= "table" or not media.file_id then
    return nil, "Голосовое сообщение не найдено"
  end
  local size = tonumber(media.file_size or 0) or 0
  if size > MAX_VOICE_BYTES then
    return nil, "Голосовое слишком большое (максимум 3.5 МБ)."
  end
  local file_info, err = tg_call(token, "getFile?file_id=" .. jarvis.urlencode(tostring(media.file_id)), nil, 10000)
  if not file_info or type(file_info.file_path) ~= "string" or file_info.file_path == "" then
    return nil, "Не удалось получить файл ГС: " .. tostring(err or "пустой путь")
  end
  local dl_url = API_BASE .. "/file/bot" .. token .. "/" .. file_info.file_path
  local ok_dl, res = pcall(jarvis.fetch, dl_url, {
    response_encoding = "base64",
    timeout_ms = 20000,
  })
  if not ok_dl or not res.ok or type(res.body_base64) ~= "string" or res.body_base64 == "" then
    return nil, "Не удалось скачать ГС: " .. (not ok_dl and clean_err(res) or ("HTTP " .. tostring(res.status)))
  end
  local fmt = guess_audio_format(file_info.file_path)
  local tr = jarvis.transcribe(res.body_base64, { format = fmt })
  if type(tr) ~= "table" or not tr.ok then
    return nil, "Не удалось распознать ГС: " .. tostring(type(tr) == "table" and tr.error or "ошибка STT")
  end
  local text = trim(tr.text)
  local caption = trim(msg.caption)
  if caption ~= "" and text ~= "" then
    text = caption .. ": " .. text
  elseif text == "" then
    text = caption
  end
  if text == "" then
    return nil, "Не удалось разобрать слова в голосовом сообщении."
  end
  return text, nil
end

local function speak_enabled()
  return jarvis.settings.speak_on_speaker == true
end

local function process_message(token, msg)
  if type(msg) ~= "table" or type(msg.chat) ~= "table" or msg.chat.id == nil then
    return
  end
  local chat_id = tostring(msg.chat.id)
  local from_id = (type(msg.from) == "table" and msg.from.id ~= nil) and tostring(msg.from.id) or chat_id
  local allow, _ = parse_allowed()
  local text = trim(msg.text)

  if next(allow) == nil then
    if text:match("^/start") then
      send_text(
        token,
        chat_id,
        "Ваш Telegram ID: " .. from_id .. "\nДобавьте его в панели колонки: Подключения → Плагины → Telegram-бот → Разрешённые Telegram ID."
      )
    elseif text ~= "" or msg.voice ~= nil or msg.audio ~= nil then
      send_text(
        token,
        chat_id,
        "Доступ не настроен. Ваш Telegram ID: " .. from_id .. ". Добавьте его в настройках плагина на колонке."
      )
    end
    return
  end

  if not (allow[from_id] or allow[chat_id]) then
    jarvis.log("игнор сообщения от неразрешённого ID " .. from_id)
    return
  end

  if last_chat_id_cache == nil then
    last_chat_id_cache = trim(jarvis.store.get("last_chat_id"))
  end
  if chat_id ~= last_chat_id_cache then
    jarvis.store.set("last_chat_id", chat_id)
    last_chat_id_cache = chat_id
  end

  if text:match("^/start") or text:match("^/help") then
    local name = tostring(jarvis.info and jarvis.info.assistant or "Джарвис")
    send_text(
      token,
      chat_id,
      name .. " на связи.\nПишите команды или присылайте голосовые сообщения (ГС) — выполню на колонке или отвечу здесь.\nКоманды: /status, /stop"
    )
    return
  end

  if text:match("^/status") then
    local info = jarvis.info or {}
    send_text(
      token,
      chat_id,
      "Ассистент: " .. tostring(info.assistant or "Джарвис")
        .. "\nМодель колонки: " .. tostring(info.model or "?")
        .. "\nГород: " .. tostring(info.city ~= "" and info.city or "не задан")
        .. "\nОзвучка вслух: " .. (speak_enabled() and "вкл" or "выкл")
    )
    return
  end

  if text:match("^/stop") then
    local res = jarvis.ask("стоп", { speak = false })
    send_text(token, chat_id, type(res) == "table" and res.ok and res.answer or "Остановил.")
    return
  end

  if msg.voice ~= nil or msg.audio ~= nil then
    jarvis.log("получено ГС от " .. from_id)
    tg_call(token, "sendChatAction", { chat_id = chat_id, action = "typing" }, 5000)
    local heard, err = handle_voice(token, msg)
    if not heard then
      jarvis.log("ошибка ГС: " .. tostring(err))
      send_text(token, chat_id, err or "Ошибка распознавания голосового.")
      return
    end
    tg_call(token, "sendChatAction", { chat_id = chat_id, action = "typing" }, 5000)
    local reply = jarvis.ask(heard, { speak = speak_enabled() })
    if type(reply) == "table" and reply.ok then
      send_text(token, chat_id, "🎙 «" .. heard .. "»\n\n" .. tostring(reply.answer or "Готово."))
    else
      jarvis.log("ошибка ask (ГС): " .. tostring(type(reply) == "table" and reply.error or "сбой"))
      send_text(token, chat_id, "🎙 «" .. heard .. "»\n\nОшибка: " .. tostring(type(reply) == "table" and reply.error or "сбой"))
    end
    return
  end

  if text == "" then
    return
  end

  -- Убираем @username_bot из /команды@bot в групповом/личном чате.
  text = trim(text:gsub("^(/%w+)@[%w_]+", "%1"))
  jarvis.log("получено сообщение от " .. from_id)
  tg_call(token, "sendChatAction", { chat_id = chat_id, action = "typing" }, 5000)
  local reply = jarvis.ask(text, { speak = speak_enabled() })
  if type(reply) == "table" and reply.ok then
    send_text(token, chat_id, tostring(reply.answer or "Готово."))
  else
    jarvis.log("ошибка ask: " .. tostring(type(reply) == "table" and reply.error or "сбой"))
    send_text(token, chat_id, "Ошибка: " .. tostring(type(reply) == "table" and reply.error or "ассистент не ответил"))
  end
end

local schedule_poll

local function poll_once(my_gen)
  if my_gen ~= poll_gen then
    return
  end
  local token = trim(jarvis.settings.bot_token)
  if token == "" then
    jarvis.status("Укажите Bot Token от @BotFather")
    return
  end

  local saved_offset = tonumber(jarvis.store.get("offset"))
  local poll_timeout = tonumber(jarvis.telegram_poll_timeout) or 0
  local q = "limit=1&timeout=" .. tostring(poll_timeout)
  if saved_offset ~= nil then
    q = q .. "&offset=" .. tostring(saved_offset)
  end

  local updates, err = tg_call(token, "getUpdates?" .. q, nil, (poll_timeout + 12) * 1000)
  if my_gen ~= poll_gen then
    return
  end

  if not updates then
    fail_streak = fail_streak + 1
    local err_s = clean_err(err)
    local err_low = string.lower(err_s)
    local backoff = math.min(30, fail_streak * 3) * 1000
    local retry_after = tonumber(string.match(err_low, "retry after (%d+)"))
    if retry_after ~= nil then
      backoff = math.max(backoff, math.min(60, retry_after + 1) * 1000)
    end
    local scheduled = schedule_poll(backoff, my_gen)
    if not scheduled and (string.find(err_low, "остановлен", 1, true) or string.find(err_low, "прерван", 1, true)) then
      return
    end
    if string.find(err_low, "unauthorized", 1, true) or string.find(err_low, "401", 1, true) then
      jarvis.status("Неверный Bot Token (401 Unauthorized)")
    elseif string.find(err_low, "conflict", 1, true) or string.find(err_low, "409", 1, true) then
      jarvis.status("Конфликт 409: токен уже запущен в другом месте")
    else
      jarvis.status("Нет связи с Telegram: " .. string.sub(err_s, 1, 110) .. " (проверьте VPN → Плагины)")
    end
    if fail_streak == 1 or fail_streak == 3 or (fail_streak % 5 == 0) or err_s ~= last_logged_err then
      jarvis.log("ошибка getUpdates: " .. err_s)
      last_logged_err = err_s
    end
    return
  end

  if fail_streak >= 2 then
    jarvis.log("связь с Telegram восстановлена")
  end
  fail_streak = 0
  last_logged_err = nil
  local allow, _ = parse_allowed()
  jarvis.status(next(allow) == nil and "На связи (укажите Разрешённые ID через /start)" or "На связи")

  local count = type(updates) == "table" and #updates or 0
  local now_s = math.floor(jarvis.now() / 1000)

  for i = 1, count do
    local upd = updates[i]
    if type(upd) == "table" and type(upd.update_id) == "number" then
      jarvis.store.set("offset", upd.update_id + 1)
      local msg = upd.message or upd.edited_message
      -- На самом первом запуске пропускаем старые накопившиеся сообщения, кроме свежих за последние 5 минут.
      local too_old = saved_offset == nil and count > 3 and i < count and type(msg) == "table" and type(msg.date) == "number" and (now_s - msg.date > 300)
      if not too_old then
        local ok_p, perr = pcall(process_message, token, msg)
        if not ok_p then
          jarvis.log("ошибка обработки сообщения: " .. clean_err(perr))
        end
      end
    end
  end

  local sec = tonumber(jarvis.settings.poll_interval_s) or 2
  sec = math.max(1, math.min(60, sec))
  local next_ms = count > 0 and 150 or (sec * 1000)
  schedule_poll(next_ms, my_gen)
end

schedule_poll = function(delay_ms, my_gen)
  if poll_timer ~= nil then
    jarvis.timers.cancel(poll_timer)
    poll_timer = nil
  end
  if my_gen ~= poll_gen then
    return false
  end
  local ok_t, tid = pcall(jarvis.timers.after, delay_ms, function()
    poll_timer = nil
    poll_once(my_gen)
  end)
  if not ok_t then
    return false
  end
  poll_timer = tid
  return true
end

local function restart()
  poll_gen = poll_gen + 1
  fail_streak = 0
  last_logged_err = nil
  if poll_timer ~= nil then
    jarvis.timers.cancel(poll_timer)
    poll_timer = nil
  end
  local token = trim(jarvis.settings.bot_token)
  if token == "" then
    jarvis.status("Укажите Bot Token от @BotFather")
    return
  end
  jarvis.status("Подключаюсь к Telegram…")
  schedule_poll(150, poll_gen)
end

return {
  init = function()
    restart()
  end,

  configure = function(_settings)
    restart()
  end,

  tools = {
    {
      name = "telegram_send",
      description = "Отправить текстовое сообщение владельцу в Telegram через подключённого бота.",
      parameters = {
        type = "object",
        properties = {
          text = { type = "string", description = "Текст сообщения для отправки в Telegram" },
          chat_id = { type = "string", description = "Необязательный числовой ID чата (по умолчанию последний активный чат владельца)" },
        },
        required = { "text" },
      },
      handler = function(args)
        local token = trim(jarvis.settings.bot_token)
        if token == "" then
          return "Telegram-бот не настроен: укажите Bot Token в разделе «Подключения → Плагины»."
        end
        local body = type(args) == "table" and trim(args.text) or ""
        if body == "" then
          return "Укажите текст сообщения для отправки в Telegram."
        end
        local allow, order = parse_allowed()
        local req_id = type(args) == "table" and trim(args.chat_id) or ""
        local target = ""
        if req_id ~= "" then
          if next(allow) ~= nil and not allow[req_id] then
            return "Этот chat_id не входит в список разрешённых Telegram ID."
          end
          target = req_id
        else
          local last_id = trim(jarvis.store.get("last_chat_id"))
          if last_id ~= "" and (next(allow) == nil or allow[last_id]) then
            target = last_id
          elseif order[1] then
            target = order[1]
          end
        end
        if target == "" then
          return "Сначала напишите боту в Telegram (/start) или укажите разрешённый ID в настройках."
        end
        local err = send_text(token, target, body)
        if err then
          return "Не удалось отправить в Telegram: " .. tostring(err)
        end
        return "Сообщение отправлено в Telegram."
      end,
    },
  },
}
