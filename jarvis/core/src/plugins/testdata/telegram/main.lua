local API_BASE = jarvis.telegram_api_base or "https://api.telegram.org"
local PLUGIN_VERSION = "1.1.0"
local MAX_VOICE_BYTES = 3500000
local MAX_MSG_BYTES = 3900
local BACKOFF_BASE_MS = 2000
local BACKOFF_MAX_MS = 60000
local MAX_RETRY_AFTER_S = 86400
local MAX_HTML_BYTES = 4000
local SEND_CHUNK_GAP_MS = 1100
local SEND_MAX_RETRIES = 5
local SEND_RETRY_BASE_MS = 2000
local SEND_RETRY_MAX_MS = 60000
local SEND_MAX_RETRY_AFTER_S = 86400
local QUIET_MAX_S = 7 * 24 * 60 * 60
local REMINDER_MAX_DELAY_S = 365 * 24 * 60 * 60
local REMINDER_MAX_TIMER_MS = 7 * 24 * 60 * 60 * 1000

local poll_timer = nil
local poll_gen = 0
local fail_streak = 0
local last_logged_err = nil
local last_chat_id_cache = nil
local fail_since_ms = nil
local last_error_text = nil
local last_error_at_ms = nil
local last_outage_ms = nil
local quiet_until = nil
local quiet_timer = nil
local reminders = {}
local reminder_timers = {}
local next_reminder_id = 1
local send_queues = {}
local setup_timer = nil
local bot_username = nil
local setup_token = nil
local setup_error = nil

local function trim(s)
  return (tostring(s or ""):gsub("^%s+", ""):gsub("%s+$", ""))
end

local function clean_err(e)
  local s = tostring(e or "")
  s = s:gsub("[\r\n]+stack traceback:.*$", "")
  s = s:gsub("/bot[^/%s]+", "/bot***")
  s = s:gsub(": https://docs%.rs/rustls/[^%s]+", "")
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
    return nil, clean_err(res), { transport = true }
  end
  local status = tonumber(res.status)
  local ok_dec, data = pcall(jarvis.json.decode, res.body)
  if not ok_dec or type(data) ~= "table" then
    return nil, "HTTP " .. tostring(res.status) .. ": неверный JSON", { status = status }
  end
  if not res.ok or not data.ok then
    local retry_after = nil
    if type(data.parameters) == "table" then
      retry_after = tonumber(data.parameters.retry_after)
    end
    return nil, tostring(data.description or ("Telegram HTTP " .. tostring(res.status))), {
      status = status,
      error_code = tonumber(data.error_code),
      retry_after = retry_after,
    }
  end
  return data.result, nil
end

local function read_retry_after(meta, err_s)
  local value = type(meta) == "table" and tonumber(meta.retry_after) or nil
  if value == nil then
    local err_low = string.lower(tostring(err_s or ""))
    value = tonumber(string.match(err_low, "retry after (%d+)"))
  end
  if value == nil or value ~= value or value <= 0 then
    return nil
  end
  return math.min(math.ceil(value), MAX_RETRY_AFTER_S)
end

local function failure_backoff_ms(streak, retry_after)
  if retry_after ~= nil then
    -- Wait exactly as long as Telegram asks, without the old 60-second cap.
    return (retry_after + 1) * 1000
  end
  -- Exponential backoff with jitter for network errors and 5xx responses.
  local exponent = math.max(0, math.min(5, streak - 1))
  local base = math.min(BACKOFF_MAX_MS, BACKOFF_BASE_MS * (2 ^ exponent))
  local jittered = base * (0.8 + math.random() * 0.4)
  return math.floor(math.min(BACKOFF_MAX_MS, jittered))
end

-- Отдельный вызов с метаданными ошибки для очереди исходящих сообщений.
-- tg_call выше сохраняет прежний контракт для getUpdates и остальных методов.
local function tg_api_meta(token, method, body, timeout_ms)
  if trim(token) == "" then
    return nil, "Не задан Bot Token", { local_error = true }
  end
  local opts = { timeout_ms = timeout_ms or 12000 }
  if body ~= nil then
    opts.method = "POST"
    opts.headers = { ["Content-Type"] = "application/json" }
    opts.body = jarvis.json.encode(body)
  end
  local ok_req, res = pcall(jarvis.fetch, api_url(token, method), opts)
  if not ok_req then
    return nil, clean_err(res), { transport = true }
  end
  local status = tonumber(res.status)
  local ok_dec, data = pcall(jarvis.json.decode, res.body)
  if not ok_dec or type(data) ~= "table" then
    return nil, "HTTP " .. tostring(res.status) .. ": неверный JSON", { status = status }
  end
  if not res.ok or not data.ok then
    local retry_after = nil
    if type(data.parameters) == "table" then
      retry_after = tonumber(data.parameters.retry_after)
    end
    return nil, tostring(data.description or ("Telegram HTTP " .. tostring(res.status))), {
      status = status,
      error_code = tonumber(data.error_code),
      retry_after = retry_after,
    }
  end
  return data.result, nil
end

local CYR_UPPER = {
  "А", "Б", "В", "Г", "Д", "Е", "Ё", "Ж", "З", "И", "Й", "К", "Л", "М", "Н", "О", "П",
  "Р", "С", "Т", "У", "Ф", "Х", "Ц", "Ч", "Ш", "Щ", "Ъ", "Ы", "Ь", "Э", "Ю", "Я",
}
local CYR_LOWER = {
  "а", "б", "в", "г", "д", "е", "ё", "ж", "з", "и", "й", "к", "л", "м", "н", "о", "п",
  "р", "с", "т", "у", "ф", "х", "ц", "ч", "ш", "щ", "ъ", "ы", "ь", "э", "ю", "я",
}

local function lower_text(s)
  s = tostring(s or "")
  s = s:gsub("[A-Z]", function(ch)
    return string.lower(ch)
  end)
  for i = 1, #CYR_UPPER do
    s = s:gsub(CYR_UPPER[i], CYR_LOWER[i])
  end
  return s
end

local function format_duration_s(seconds)
  seconds = math.max(0, math.floor(tonumber(seconds) or 0))
  if seconds == 0 then
    return "0 с"
  end
  local parts = {}
  local days = math.floor(seconds / 86400)
  local hours = math.floor((seconds % 86400) / 3600)
  local minutes = math.floor((seconds % 3600) / 60)
  local secs = seconds % 60
  if days > 0 then
    table.insert(parts, days .. " д")
  end
  if hours > 0 then
    table.insert(parts, hours .. " ч")
  end
  if minutes > 0 then
    table.insert(parts, minutes .. " мин")
  end
  if secs > 0 then
    table.insert(parts, secs .. " с")
  end
  return table.concat(parts, " ")
end

local NUMBER_WORDS = {
  ["один"] = 1, ["одна"] = 1, ["одно"] = 1, ["одну"] = 1,
  ["два"] = 2, ["две"] = 2, ["пару"] = 2,
  ["три"] = 3, ["четыре"] = 4, ["пять"] = 5, ["шесть"] = 6, ["семь"] = 7, ["восемь"] = 8, ["девять"] = 9, ["десять"] = 10,
  ["одиннадцать"] = 11, ["двенадцать"] = 12, ["тринадцать"] = 13, ["четырнадцать"] = 14, ["пятнадцать"] = 15,
  ["шестнадцать"] = 16, ["семнадцать"] = 17, ["восемнадцать"] = 18, ["девятнадцать"] = 19,
  ["двадцать"] = 20, ["тридцать"] = 30, ["сорок"] = 40, ["пятьдесят"] = 50, ["шестьдесят"] = 60,
  ["семьдесят"] = 70, ["восемьдесят"] = 80, ["девяносто"] = 90, ["сто"] = 100,
  ["полтора"] = 1.5, ["полторы"] = 1.5,
}

local function duration_unit_seconds(word)
  if word == "с" or word == "s" or word == "sec" or word == "secs" or word == "second" or word == "seconds"
    or word == "сек" or word == "секунда" or word == "секунды" or word == "секунд" or word == "секунду" then
    return 1
  end
  if word == "м" or word == "m" or word == "min" or word == "mins" or word == "minute" or word == "minutes"
    or word == "мин" or word == "минута" or word == "минуты" or word == "минут" or word == "минуту" then
    return 60
  end
  if word == "ч" or word == "h" or word == "hr" or word == "hrs" or word == "hour" or word == "hours"
    or word == "час" or word == "часа" or word == "часов" then
    return 3600
  end
  if word == "д" or word == "d" or word == "day" or word == "days"
    or word == "день" or word == "дня" or word == "дней" or word == "сутки" or word == "суток" then
    return 86400
  end
  return nil
end

local function is_ascii_punct_byte(b)
  return b ~= nil and b < 128 and (
    (b >= 33 and b <= 47) or (b >= 58 and b <= 64) or (b >= 91 and b <= 96) or (b >= 123 and b <= 126)
  )
end

local function is_ascii_space_byte(b)
  return b == 32 or b == 9 or b == 10 or b == 13 or b == 11 or b == 12
end

local function strip_ascii_edge_punct(s)
  local a = 1
  local b = #s
  while a <= b and is_ascii_punct_byte(s:byte(a)) do
    a = a + 1
  end
  while b >= a and is_ascii_punct_byte(s:byte(b)) do
    b = b - 1
  end
  return string.sub(s, a, b)
end

-- Читает длительность с начала строки. Возвращает секунды и позицию последнего
-- учтённого символа; остаток строки может быть текстом напоминания.
local function parse_duration_prefix(low_text, start_pos)
  local pos = start_pos or 1
  local total = 0
  local pending = nil
  local pending_end = nil
  local last_consumed = pos - 1
  local saw_unit = false
  while true do
    local ts, te = string.find(low_text, "%S+", pos)
    if not ts then
      break
    end
    local token = string.sub(low_text, ts, te)
    local cleaned = strip_ascii_edge_punct(token):gsub("ё", "е")
    if cleaned == "полчаса" then
      total = total + 1800
      pending = nil
      pending_end = nil
      saw_unit = true
      last_consumed = te
      pos = te + 1
    else
      local lead, unit = string.match(cleaned, "^(%d+%.?%d*)([^%d]+)$")
      local mult = unit and duration_unit_seconds(unit) or nil
      if lead and mult then
        total = total + tonumber(lead) * mult
        if pending ~= nil then
          total = total + pending * 60
          pending = nil
          pending_end = nil
        end
        saw_unit = true
        last_consumed = te
        pos = te + 1
      elseif NUMBER_WORDS[cleaned] ~= nil then
        pending = (pending or 0) + NUMBER_WORDS[cleaned]
        pending_end = te
        pos = te + 1
      elseif tonumber(cleaned) ~= nil then
        pending = (pending or 0) + tonumber(cleaned)
        pending_end = te
        pos = te + 1
      else
        local bare_mult = duration_unit_seconds(cleaned)
        if bare_mult then
          total = total + (pending or 1) * bare_mult
          pending = nil
          pending_end = nil
          saw_unit = true
          last_consumed = te
          pos = te + 1
        else
          break
        end
      end
    end
  end
  if pending ~= nil then
    -- Одиночное число без единицы считаем минутами. После уже разобранной
    -- единицы берём такое число, только если после него нет текста напоминания.
    if not saw_unit then
      total = total + pending * 60
      last_consumed = pending_end or last_consumed
    elseif pending_end ~= nil then
      local tail = string.sub(low_text, pending_end + 1)
      local only_separators = true
      for i = 1, #tail do
        local byte = tail:byte(i)
        if not is_ascii_space_byte(byte) and not is_ascii_punct_byte(byte) then
          only_separators = false
          break
        end
      end
      if only_separators then
        total = total + pending * 60
        last_consumed = pending_end
      end
    end
  end
  if not saw_unit and pending == nil then
    return nil, last_consumed
  end
  if total <= 0 then
    return nil, last_consumed
  end
  return math.floor(total), last_consumed
end

-- Строгий разбор длительности для /quiet и /remind: лишний текст запрещён.
local function parse_duration_s(raw)
  local low = lower_text(raw)
  local seconds, last_consumed = parse_duration_prefix(low, 1)
  if not seconds then
    return nil
  end
  local tail = string.sub(low, last_consumed + 1)
  for i = 1, #tail do
    local byte = tail:byte(i)
    if not is_ascii_space_byte(byte) and not is_ascii_punct_byte(byte) then
      return nil
    end
  end
  return seconds
end

local function detect_natural_reminder(text)
  local low = lower_text(text)
  local verbs = { "напомни", "напомните", "напиши", "напишите" }
  local suffix_start = nil
  for _, verb in ipairs(verbs) do
    suffix_start = low:match("^%s*" .. verb .. "%s+мне%s+через%s+()")
      or low:match("^%s*" .. verb .. "%s+через%s+()")
    if suffix_start then
      break
    end
  end
  if not suffix_start then
    return nil
  end
  local seconds, last_consumed = parse_duration_prefix(low, suffix_start)
  if not seconds then
    return nil
  end
  local reminder_text = trim(string.sub(text, last_consumed + 1))
  reminder_text = reminder_text:gsub("^[:;,%-\n]+%s*", "")
  if reminder_text == "" then
    reminder_text = "Напоминание"
  end
  return reminder_text, seconds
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

local function escape_html(text)
  return (tostring(text or "")
    :gsub("&", "&amp;")
    :gsub("<", "&lt;")
    :gsub(">", "&gt;"))
end

-- Безопасно преобразует часто используемый Markdown в HTML, понятный Telegram.
-- Всё остальное экранируется, а при отказе Telegram от HTML есть откат в текст.
local function render_markdown_html(text)
  local s = escape_html(text)
  local protected = {}
  local function stash(html)
    protected[#protected + 1] = html
    return "\1" .. tostring(#protected) .. "\2"
  end
  s = s:gsub("```[^\n]*\n(.-)\n```", function(code)
    return stash("<pre>" .. code .. "</pre>")
  end)
  s = s:gsub("`([^`\n]+)`", function(code)
    return stash("<code>" .. code .. "</code>")
  end)
  s = s:gsub("%[([^%[%]]-)%]%((https?://[^%s%)]+)%)", function(label, url)
    url = url:gsub('"', "&quot;")
    return stash('<a href="' .. url .. '">' .. label .. "</a>")
  end)
  s = s:gsub("%*%*([^\n]-)%*%*", function(inner)
    return "<b>" .. inner .. "</b>"
  end)
  s = s:gsub("~~([^\n]-)~~", function(inner)
    return "<s>" .. inner .. "</s>"
  end)
  for _ = 1, 3 do
    local before = s
    s = s:gsub("\1(%d+)\2", function(index)
      return protected[tonumber(index)] or ""
    end)
    if s == before then
      break
    end
  end
  return s
end

local function send_retry_after_s(meta, err_s)
  local value = type(meta) == "table" and tonumber(meta.retry_after) or nil
  if value == nil then
    value = tonumber(string.match(lower_text(err_s), "retry after (%d+)"))
  end
  if value == nil or value ~= value or value <= 0 then
    return nil
  end
  return math.min(math.ceil(value), SEND_MAX_RETRY_AFTER_S)
end

local function send_error_retryable(meta)
  if type(meta) ~= "table" then
    return false
  end
  if meta.transport then
    return true
  end
  local code = tonumber(meta.error_code) or tonumber(meta.status)
  return code == 429 or (code ~= nil and code >= 500)
end

local function send_error_parse(meta, err_s)
  local code = type(meta) == "table" and (tonumber(meta.error_code) or tonumber(meta.status)) or nil
  if code ~= 400 then
    return false
  end
  local low = string.lower(tostring(err_s or ""))
  return low:find("can't parse entities", 1, true) ~= nil
    or low:find("can't find end", 1, true) ~= nil
    or low:find("unsupported start tag", 1, true) ~= nil
end

local function send_retry_delay_ms(attempt, retry_after)
  if retry_after ~= nil then
    return (retry_after + 1) * 1000
  end
  local exponent = math.max(0, math.min(5, attempt - 1))
  local base = math.min(SEND_RETRY_MAX_MS, SEND_RETRY_BASE_MS * (2 ^ exponent))
  local jittered = base * (0.8 + math.random() * 0.4)
  return math.floor(math.min(SEND_RETRY_MAX_MS, jittered))
end

local process_send_queue
local schedule_send_queue

process_send_queue = function(chat_id)
  local q = send_queues[chat_id]
  if not q then
    return "empty"
  end
  local job = q.items[1]
  if not job then
    send_queues[chat_id] = nil
    return "empty"
  end
  local chunk = job.chunks[job.index]
  if not chunk then
    job.state = "failed"
    job.last_error = "пустой список частей сообщения"
    table.remove(q.items, 1)
    if q.items[1] then
      schedule_send_queue(chat_id, SEND_CHUNK_GAP_MS)
    else
      send_queues[chat_id] = nil
    end
    return "failed"
  end
  local body = { chat_id = job.chat_id, text = chunk.mode == "HTML" and chunk.html or chunk.plain }
  if chunk.mode == "HTML" then
    body.parse_mode = "HTML"
  end
  local result, err, meta = tg_api_meta(job.token, "sendMessage", body, 10000)
  if err == nil then
    job.delivered = (job.delivered or 0) + 1
    job.index = job.index + 1
    job.retry_count = 0
    job.last_error = nil
    if job.index > #job.chunks then
      job.state = "done"
      job.finished_at = jarvis.now()
      table.remove(q.items, 1)
      if job.had_retry then
        jarvis.log("sendMessage: сообщение доставлено после повтора")
      end
      if q.items[1] then
        schedule_send_queue(chat_id, SEND_CHUNK_GAP_MS)
      else
        send_queues[chat_id] = nil
      end
      return "done"
    end
    schedule_send_queue(chat_id, SEND_CHUNK_GAP_MS)
    return "queued"
  end

  local err_s = clean_err(err)
  if chunk.mode == "HTML" and send_error_parse(meta, err_s) then
    jarvis.log("sendMessage: HTML не принят Telegram, повторяю простым текстом")
    chunk.mode = nil
    return process_send_queue(chat_id)
  end

  local retry_after = send_retry_after_s(meta, err_s)
  if send_error_retryable(meta) and (job.retry_count or 0) < SEND_MAX_RETRIES then
    job.retry_count = (job.retry_count or 0) + 1
    job.had_retry = true
    job.last_error = err_s
    local delay = send_retry_delay_ms(job.retry_count, retry_after)
    jarvis.log(
      "ошибка sendMessage: " .. err_s
        .. "; повтор " .. job.retry_count .. "/" .. SEND_MAX_RETRIES
        .. " через " .. format_duration_s(math.ceil(delay / 1000))
    )
    schedule_send_queue(chat_id, delay)
    return "queued"
  end

  job.state = "failed"
  job.last_error = err_s
  job.finished_at = jarvis.now()
  jarvis.log("ошибка sendMessage: " .. err_s)
  table.remove(q.items, 1)
  if q.items[1] then
    schedule_send_queue(chat_id, SEND_CHUNK_GAP_MS)
  else
    send_queues[chat_id] = nil
  end
  return "failed"
end

schedule_send_queue = function(chat_id, delay_ms)
  local q = send_queues[chat_id]
  if not q then
    return false
  end
  if q.timer ~= nil then
    jarvis.timers.cancel(q.timer)
    q.timer = nil
  end
  local ok, tid = pcall(jarvis.timers.after, math.max(1, math.floor(delay_ms)), function()
    local current = send_queues[chat_id]
    if not current then
      return
    end
    current.timer = nil
    local ok_run, run_err = pcall(process_send_queue, chat_id)
    if not ok_run then
      jarvis.log("ошибка очереди sendMessage: " .. clean_err(run_err))
      local failed_queue = send_queues[chat_id]
      if failed_queue and failed_queue.items[1] then
        failed_queue.items[1].state = "failed"
        failed_queue.items[1].last_error = clean_err(run_err)
        table.remove(failed_queue.items, 1)
        if failed_queue.items[1] then
          schedule_send_queue(chat_id, SEND_CHUNK_GAP_MS)
        else
          send_queues[chat_id] = nil
        end
      end
    end
  end)
  if not ok then
    q.timer = nil
    jarvis.log("не удалось запланировать отправку в Telegram: " .. clean_err(tid))
    local failed_job = table.remove(q.items, 1)
    if failed_job then
      failed_job.state = "failed"
      failed_job.last_error = clean_err(tid)
    end
    if q.items[1] then
      schedule_send_queue(chat_id, SEND_CHUNK_GAP_MS)
    elseif q.timer == nil then
      send_queues[chat_id] = nil
    end
    return false
  end
  q.timer = tid
  return true
end

local function enqueue_send(token, chat_id, text, opts)
  local msg = tostring(text or "")
  if msg == "" then
    msg = "Готово."
  end
  local chunks = {}
  local pos = 1
  while pos <= #msg do
    local rest = string.sub(msg, pos)
    local cut = utf8_cut_point(rest, MAX_MSG_BYTES)
    if cut < 1 then
      cut = #rest
    end
    local raw_chunk = string.sub(rest, 1, cut)
    local chunk = { plain = raw_chunk }
    if not (type(opts) == "table" and opts.plain) then
      local html = render_markdown_html(raw_chunk)
      if #html <= MAX_HTML_BYTES then
        chunk.html = html
        chunk.mode = "HTML"
      end
    end
    chunks[#chunks + 1] = chunk
    pos = pos + cut
  end
  local job = {
    token = token,
    chat_id = tostring(chat_id),
    chunks = chunks,
    index = 1,
    retry_count = 0,
    delivered = 0,
    state = "pending",
    created_at = jarvis.now(),
  }
  local q = send_queues[job.chat_id]
  if not q then
    q = { items = {}, timer = nil }
    send_queues[job.chat_id] = q
  end
  q.items[#q.items + 1] = job
  if q.timer == nil and q.items[1] == job then
    process_send_queue(job.chat_id)
  end
  return job
end

local function send_text(token, chat_id, text, opts)
  return enqueue_send(token, chat_id, text, opts)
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
  local override = jarvis.store.get("speak_override")
  if override == "on" then
    return true
  elseif override == "off" then
    return false
  end
  return jarvis.settings.speak_on_speaker == true
end

local function speak_source()
  local override = jarvis.store.get("speak_override")
  if override == "on" or override == "off" then
    return "задано командой"
  end
  return "настройка плагина"
end

local function quiet_remaining_s()
  if quiet_until == nil then
    return 0
  end
  local remaining_ms = quiet_until - jarvis.now()
  if remaining_ms <= 0 then
    return 0
  end
  return math.ceil(remaining_ms / 1000)
end

local function quiet_active()
  return quiet_remaining_s() > 0
end

local function schedule_quiet_timer(delay_ms)
  if quiet_timer ~= nil then
    jarvis.timers.cancel(quiet_timer)
    quiet_timer = nil
  end
  local ok, tid = pcall(jarvis.timers.after, math.max(1, math.floor(delay_ms)), function()
    quiet_timer = nil
    if quiet_until ~= nil and quiet_until > jarvis.now() then
      schedule_quiet_timer(quiet_until - jarvis.now())
      return
    end
    local chat_id = trim(jarvis.store.get("quiet_chat_id"))
    quiet_until = nil
    jarvis.store.set("quiet_until", nil)
    jarvis.store.set("quiet_chat_id", nil)
    jarvis.log("режим тишины завершён")
    local token = trim(jarvis.settings.bot_token)
    if token ~= "" and chat_id ~= "" then
      send_text(token, chat_id, "Режим тишины завершён. Бот снова отвечает.")
    end
  end)
  if ok then
    quiet_timer = tid
  else
    jarvis.log("не удалось запланировать окончание режима тишины: " .. clean_err(tid))
  end
end

local function start_quiet(chat_id, seconds)
  quiet_until = jarvis.now() + seconds * 1000
  jarvis.store.set("quiet_until", quiet_until)
  jarvis.store.set("quiet_chat_id", chat_id)
  schedule_quiet_timer(seconds * 1000)
end

local function restore_quiet()
  local saved = tonumber(jarvis.store.get("quiet_until"))
  if saved ~= nil and saved > jarvis.now() then
    quiet_until = saved
    schedule_quiet_timer(saved - jarvis.now())
  else
    quiet_until = nil
    jarvis.store.set("quiet_until", nil)
    jarvis.store.set("quiet_chat_id", nil)
  end
end

local function save_reminders()
  if #reminders > 0 then
    jarvis.store.set("reminders", reminders)
  else
    jarvis.store.set("reminders", nil)
  end
  jarvis.store.set("next_reminder_id", next_reminder_id)
end

local function find_reminder(id)
  for index, reminder in ipairs(reminders) do
    if tonumber(reminder.id) == id then
      return reminder, index
    end
  end
  return nil
end

local fire_reminder
local function schedule_reminder_timer(id)
  local reminder = find_reminder(id)
  if reminder_timers[id] ~= nil then
    jarvis.timers.cancel(reminder_timers[id])
    reminder_timers[id] = nil
  end
  if not reminder then
    return true
  end
  local remaining_ms = tonumber(reminder.due_ms) - jarvis.now()
  if remaining_ms < 1 then
    remaining_ms = 1
  elseif remaining_ms > REMINDER_MAX_TIMER_MS then
    remaining_ms = REMINDER_MAX_TIMER_MS
  end
  local ok, tid = pcall(jarvis.timers.after, math.floor(remaining_ms), function()
    reminder_timers[id] = nil
    local current = find_reminder(id)
    if not current then
      return
    end
    if tonumber(current.due_ms) > jarvis.now() then
      schedule_reminder_timer(id)
    else
      fire_reminder(id)
    end
  end)
  if ok then
    reminder_timers[id] = tid
    return true
  end
  jarvis.log("не удалось запланировать напоминание #" .. tostring(id) .. ": " .. clean_err(tid))
  return false
end

fire_reminder = function(id)
  local reminder, index = find_reminder(id)
  if not reminder then
    return
  end
  table.remove(reminders, index)
  reminder_timers[id] = nil
  save_reminders()
  local token = trim(jarvis.settings.bot_token)
  if token == "" then
    jarvis.log("напоминание #" .. tostring(id) .. " пропущено: не задан Bot Token")
    return
  end
  jarvis.log("отправляю напоминание #" .. tostring(id))
  send_text(token, tostring(reminder.chat_id), "⏰ Напоминание: " .. tostring(reminder.text))
end

local function add_reminder(chat_id, text, delay_s)
  if delay_s == nil or delay_s ~= delay_s or delay_s < 1 or delay_s > REMINDER_MAX_DELAY_S then
    return nil, "Недопустимая задержка напоминания (от 1 секунды до 365 дней)."
  end
  local id = next_reminder_id
  next_reminder_id = next_reminder_id + 1
  local now_ms = jarvis.now()
  local reminder = {
    id = id,
    chat_id = tostring(chat_id),
    text = tostring(text),
    due_ms = now_ms + math.floor(delay_s * 1000),
    created_ms = now_ms,
  }
  reminders[#reminders + 1] = reminder
  save_reminders()
  if not schedule_reminder_timer(id) then
    local removed = table.remove(reminders)
    if removed and removed.id == id then
      save_reminders()
    end
    return nil, "Не удалось запланировать напоминание: слишком много таймеров."
  end
  return reminder, nil
end

local function cancel_reminder(id, chat_id)
  local reminder, index = find_reminder(id)
  if not reminder then
    return false, "Напоминание не найдено."
  end
  if chat_id ~= nil and tostring(reminder.chat_id) ~= tostring(chat_id) then
    return false, "Это напоминание из другого чата."
  end
  if reminder_timers[id] ~= nil then
    jarvis.timers.cancel(reminder_timers[id])
    reminder_timers[id] = nil
  end
  table.remove(reminders, index)
  save_reminders()
  return true, nil
end

local function restore_reminders()
  reminders = {}
  reminder_timers = {}
  next_reminder_id = math.max(1, math.floor(tonumber(jarvis.store.get("next_reminder_id")) or 1))
  local raw = jarvis.store.get("reminders")
  local max_id = 0
  if type(raw) == "table" then
    for _, item in ipairs(raw) do
      if type(item) == "table" then
        local id = tonumber(item.id)
        local chat = item.chat_id ~= nil and tostring(item.chat_id) or nil
        local due = tonumber(item.due_ms)
        local text = type(item.text) == "string" and item.text or nil
        if id ~= nil and chat ~= nil and due ~= nil and text ~= nil and text ~= "" then
          id = math.floor(id)
          reminders[#reminders + 1] = {
            id = id,
            chat_id = chat,
            text = text,
            due_ms = math.floor(due),
            created_ms = math.floor(tonumber(item.created_ms) or 0),
          }
          if id > max_id then
            max_id = id
          end
        end
      end
    end
  end
  if next_reminder_id <= max_id then
    next_reminder_id = max_id + 1
  end
  for _, reminder in ipairs(reminders) do
    schedule_reminder_timer(reminder.id)
  end
end

local BOT_COMMANDS = {
  { command = "help", description = "Список команд" },
  { command = "status", description = "Состояние ассистента, озвучки и режима тишины" },
  { command = "stop", description = "Остановить выполнение на колонке" },
  { command = "mute", description = "Выключить озвучку ответов на колонке" },
  { command = "unmute", description = "Включить озвучку ответов на колонке" },
  { command = "quiet", description = "Временная пауза: 2h, 30m; off — снять с паузы принудительно" },
  { command = "remind", description = "Напоминание: 2h текст" },
  { command = "reminders", description = "Список активных напоминаний" },
  { command = "cancelreminder", description = "Отменить напоминание по номеру" },
  { command = "diag", description = "Диагностика подключения и версия плагина" },
  { command = "whoami", description = "Ваши Telegram ID и ID чата" },
  { command = "start", description = "Запустить бота и показать справку" },
}

local function build_help_text()
  local name = tostring(jarvis.info and jarvis.info.assistant or "Джарвис")
  local lines = {
    name .. " на связи.",
    "Пишите команды или присылайте голосовые сообщения (ГС) — выполню на колонке или отвечу здесь.",
    "",
    "Команды:",
  }
  for _, item in ipairs(BOT_COMMANDS) do
    lines[#lines + 1] = "/" .. item.command .. " — " .. item.description
  end
  lines[#lines + 1] = ""
  lines[#lines + 1] = "Напоминание можно попросить словами: «напиши мне через час ...»."
  return table.concat(lines, "\n")
end

local function ensure_bot_username(token)
  if bot_username == nil or bot_username == "" then
    local me = tg_call(token, "getMe", nil, 5000)
    if type(me) == "table" then
      bot_username = tostring(me.username or me.first_name or "")
    end
  end
  return bot_username
end

local function diag_text(token)
  local bot = ensure_bot_username(token)
  local sec = tonumber(jarvis.settings.poll_interval_s) or 2
  sec = math.max(1, math.min(60, sec))
  local lines = {
    "Диагностика Telegram-плагина",
    "Версия плагина: " .. PLUGIN_VERSION,
    "Бот: " .. ((bot ~= nil and bot ~= "") and ("@" .. bot) or "неизвестно"),
    "Интервал опроса: " .. tostring(sec) .. " с",
  }
  if fail_streak > 0 then
    local elapsed_ms = fail_since_ms and math.max(0, jarvis.now() - fail_since_ms) or 0
    lines[#lines + 1] = "Серия сбоев: " .. tostring(fail_streak) .. ", длится " .. format_duration_s(elapsed_ms / 1000)
  elseif last_outage_ms ~= nil then
    lines[#lines + 1] = "Серия сбоев: нет (последняя длилась " .. format_duration_s(last_outage_ms / 1000) .. ")"
  else
    lines[#lines + 1] = "Серия сбоев: нет (связь есть)"
  end
  if last_error_text ~= nil then
    local age_ms = last_error_at_ms and math.max(0, jarvis.now() - last_error_at_ms) or nil
    local age_text = age_ms and (" (" .. format_duration_s(age_ms / 1000) .. " назад)") or ""
    lines[#lines + 1] = "Последняя ошибка" .. age_text .. ": " .. string.sub(last_error_text, 1, 300)
  else
    lines[#lines + 1] = "Последняя ошибка: нет"
  end
  lines[#lines + 1] = "Режим тишины: "
    .. (quiet_active() and ("ещё " .. format_duration_s(quiet_remaining_s())) or "выключен")
  lines[#lines + 1] = "Озвучка ответов: " .. (speak_enabled() and "вкл" or "выкл") .. " (" .. speak_source() .. ")"
  lines[#lines + 1] = "Активных напоминаний: " .. tostring(#reminders)
  return table.concat(lines, "\n")
end

local function parse_command(text)
  local cmd_token, rest = string.match(text, "^%s*(/%S+)%s*(.*)$")
  if not cmd_token then
    return nil, ""
  end
  cmd_token = cmd_token:gsub("@[%w_]+$", "")
  return lower_text(cmd_token), trim(rest or "")
end

local function handle_command(token, chat_id, from_id, msg, cmd, arg)
  if cmd == "/start" or cmd == "/help" then
    send_text(token, chat_id, build_help_text())
    return true
  end
  if cmd == "/status" then
    local info = jarvis.info or {}
    local lines = {
      "Ассистент: " .. tostring(info.assistant or "Джарвис"),
      "Модель колонки: " .. tostring(info.model or "?"),
      "Город: " .. tostring(info.city ~= "" and info.city or "не задан"),
      "Озвучка вслух: " .. (speak_enabled() and "вкл" or "выкл"),
      "Режим тишины: " .. (quiet_active() and ("ещё " .. format_duration_s(quiet_remaining_s())) or "выкл"),
    }
    send_text(token, chat_id, table.concat(lines, "\n"))
    return true
  end
  if cmd == "/stop" then
    local res = jarvis.ask("стоп", { speak = false })
    send_text(token, chat_id, type(res) == "table" and res.ok and res.answer or "Остановил.")
    return true
  end
  if cmd == "/mute" then
    jarvis.store.set("speak_override", "off")
    send_text(token, chat_id, "Озвучка ответов на колонке выключена.")
    return true
  end
  if cmd == "/unmute" then
    jarvis.store.set("speak_override", "on")
    send_text(token, chat_id, "Озвучка ответов на колонке включена.")
    return true
  end
  if cmd == "/quiet" then
    local low_arg = lower_text(arg)
    if low_arg == "" or low_arg == "status" then
      if quiet_active() then
        send_text(token, chat_id, "Режим тишины включён, осталось " .. format_duration_s(quiet_remaining_s()) .. ".")
      else
        send_text(token, chat_id, "Режим тишины выключен. Пример: /quiet 2h")
      end
      return true
    end
    if low_arg == "off" or low_arg == "0" or low_arg == "cancel" or low_arg == "stop" or low_arg == "выкл" or low_arg == "отмена" then
      local was_active = quiet_active()
      if quiet_timer ~= nil then
        jarvis.timers.cancel(quiet_timer)
        quiet_timer = nil
      end
      quiet_until = nil
      jarvis.store.set("quiet_until", nil)
      jarvis.store.set("quiet_chat_id", nil)
      send_text(token, chat_id, was_active and "Режим тишины выключен." or "Режим тишины уже выключен.")
      return true
    end
    local seconds = parse_duration_s(arg)
    if not seconds then
      send_text(token, chat_id, "Не понял длительность. Примеры: /quiet 30m, /quiet 2h, /quiet off.")
      return true
    end
    if seconds > QUIET_MAX_S then
      send_text(token, chat_id, "Максимум режима тишины — 7 дней.")
      return true
    end
    start_quiet(chat_id, seconds)
    send_text(
      token,
      chat_id,
      "Режим тишины включён на " .. format_duration_s(seconds)
        .. ". Обычные сообщения и голосовые пока не выполняю; команды /quiet off, /status и /help работают. Напоминания продолжат приходить."
    )
    return true
  end
  if cmd == "/diag" then
    send_text(token, chat_id, diag_text(token))
    return true
  end
  if cmd == "/whoami" then
    local chat_type = msg.chat and tostring(msg.chat.type or "") or ""
    local type_names = { private = "личный", group = "группа", supergroup = "супергруппа", channel = "канал" }
    send_text(
      token,
      chat_id,
      "Ваш Telegram ID: " .. from_id
        .. "\nID чата: " .. chat_id
        .. "\nТип чата: " .. (type_names[chat_type] or (chat_type ~= "" and chat_type or "?"))
    )
    return true
  end
  if cmd == "/remind" then
    local low_arg = lower_text(arg)
    local seconds, last_consumed = parse_duration_prefix(low_arg, 1)
    if not seconds then
      send_text(token, chat_id, "Формат: /remind 2h купить хлеб (можно 30m, 90s, 1d).")
      return true
    end
    local reminder_text = trim(string.sub(arg, last_consumed + 1))
    reminder_text = reminder_text:gsub("^[:;,%-\n]+%s*", "")
    if reminder_text == "" then
      send_text(token, chat_id, "Что напомнить? Например: /remind 2h купить хлеб")
      return true
    end
    if seconds > REMINDER_MAX_DELAY_S then
      send_text(token, chat_id, "Максимальная задержка напоминания — 365 дней.")
      return true
    end
    local reminder, err = add_reminder(chat_id, reminder_text, seconds)
    if not reminder then
      send_text(token, chat_id, err or "Не удалось поставить напоминание.")
      return true
    end
    send_text(token, chat_id, "Напоминание #" .. tostring(reminder.id) .. " через " .. format_duration_s(seconds) .. ": " .. reminder_text)
    return true
  end
  if cmd == "/reminders" then
    local items = {}
    for _, reminder in ipairs(reminders) do
      if tostring(reminder.chat_id) == chat_id then
        items[#items + 1] = reminder
      end
    end
    if #items == 0 then
      send_text(token, chat_id, "Активных напоминаний нет.")
      return true
    end
    table.sort(items, function(a, b)
      return a.due_ms < b.due_ms
    end)
    local lines = { "Активные напоминания:" }
    for _, reminder in ipairs(items) do
      local remaining_s = math.max(1, math.ceil((reminder.due_ms - jarvis.now()) / 1000))
      lines[#lines + 1] = "#" .. tostring(reminder.id) .. " — через " .. format_duration_s(remaining_s) .. ": " .. reminder.text
    end
    send_text(token, chat_id, table.concat(lines, "\n"))
    return true
  end
  if cmd == "/cancelreminder" then
    local id = tonumber(string.match(arg, "^#?(%d+)"))
    if not id then
      send_text(token, chat_id, "Формат: /cancelreminder 1 (номер из /reminders).")
      return true
    end
    local ok, err = cancel_reminder(id, chat_id)
    send_text(token, chat_id, ok and ("Напоминание #" .. tostring(id) .. " отменено.") or (err or "Не удалось отменить напоминание."))
    return true
  end
  return false
end

local function process_message(token, msg)
  if type(msg) ~= "table" or type(msg.chat) ~= "table" or msg.chat.id == nil then
    return
  end
  local chat_id = tostring(msg.chat.id)
  local from_id = (type(msg.from) == "table" and msg.from.id ~= nil) and tostring(msg.from.id) or chat_id
  local text = trim(msg.text)
  local cmd, arg = parse_command(text)
  local allow, _ = parse_allowed()

  if next(allow) == nil then
    if cmd == "/start" or cmd == "/help" or cmd == "/whoami" then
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

  if cmd ~= nil and handle_command(token, chat_id, from_id, msg, cmd, arg) then
    return
  end

  if quiet_active() then
    jarvis.log("сообщение пропущено: режим тишины")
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
    local reminder_text, reminder_s = detect_natural_reminder(heard)
    if reminder_text then
      local reminder, reminder_err = add_reminder(chat_id, reminder_text, reminder_s)
      if reminder then
        send_text(
          token,
          chat_id,
          "Напоминание #" .. tostring(reminder.id) .. " через " .. format_duration_s(reminder_s) .. ": " .. reminder_text
        )
      else
        send_text(token, chat_id, "Не удалось поставить напоминание: " .. tostring(reminder_err))
      end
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
  local reminder_text, reminder_s = detect_natural_reminder(text)
  if reminder_text then
    local reminder, reminder_err = add_reminder(chat_id, reminder_text, reminder_s)
    if reminder then
      send_text(
        token,
        chat_id,
        "Напоминание #" .. tostring(reminder.id) .. " через " .. format_duration_s(reminder_s) .. ": " .. reminder_text
      )
    else
      send_text(token, chat_id, "Не удалось поставить напоминание: " .. tostring(reminder_err))
    end
    return
  end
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

  local updates, err, meta = tg_call(token, "getUpdates?" .. q, nil, (poll_timeout + 12) * 1000)
  if my_gen ~= poll_gen then
    return
  end

  if not updates then
    local now_ms = jarvis.now()
    if fail_streak == 0 then
      fail_since_ms = now_ms
    end
    fail_streak = fail_streak + 1
    local err_s = clean_err(err)
    last_error_text = err_s
    last_error_at_ms = now_ms
    local err_low = string.lower(err_s)
    local retry_after = read_retry_after(meta, err_s)
    local backoff = failure_backoff_ms(fail_streak, retry_after)
    local scheduled = schedule_poll(backoff, my_gen)
    if not scheduled and (string.find(err_low, "остановлен", 1, true) or string.find(err_low, "прерван", 1, true)) then
      return
    end
    local status_code = type(meta) == "table" and tonumber(meta.error_code or meta.status) or nil
    if retry_after ~= nil or status_code == 429 or string.find(err_low, "too many requests", 1, true) then
      local wait_hint = retry_after and (" — пауза " .. tostring(retry_after) .. " с") or ""
      jarvis.status("Telegram ограничил частоту запросов (429)" .. wait_hint)
    elseif status_code == 401 or string.find(err_low, "unauthorized", 1, true) or string.find(err_low, "401", 1, true) then
      jarvis.status("Неверный Bot Token (401 Unauthorized)")
    elseif status_code == 409 or string.find(err_low, "conflict", 1, true) or string.find(err_low, "409", 1, true) then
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
  if fail_streak > 0 and fail_since_ms ~= nil then
    last_outage_ms = math.max(0, jarvis.now() - fail_since_ms)
  end
  fail_streak = 0
  fail_since_ms = nil
  last_logged_err = nil
  local allow, _ = parse_allowed()
  jarvis.status(next(allow) == nil and "На связи (укажите Разрешённые ID через /start)" or "На связи")

  local count = type(updates) == "table" and #updates or 0
  local now_s = math.floor(jarvis.now() / 1000)

  for i = 1, count do
    local upd = updates[i]
    if type(upd) == "table" and type(upd.update_id) == "number" then
      jarvis.store.set("offset", upd.update_id + 1)
      -- Правки старых сообщений намеренно игнорируем, чтобы не выполнять команду дважды.
      local msg = upd.message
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

local schedule_commands_sync
schedule_commands_sync = function(token, my_gen, delay_ms)
  if setup_timer ~= nil then
    jarvis.timers.cancel(setup_timer)
    setup_timer = nil
  end
  local ok, tid = pcall(jarvis.timers.after, math.max(1, math.floor(delay_ms or 250)), function()
    setup_timer = nil
    if my_gen ~= poll_gen then
      return
    end
    local current_token = trim(jarvis.settings.bot_token)
    if current_token == "" or current_token ~= token then
      return
    end
    local me, me_err = tg_call(token, "getMe", nil, 5000)
    if type(me) ~= "table" then
      local err_s = clean_err(me_err or "неизвестная ошибка")
      if setup_error ~= err_s then
        jarvis.log("не удалось получить данные бота: " .. err_s)
      end
      setup_error = err_s
      schedule_commands_sync(token, my_gen, 60000)
      return
    end
    bot_username = tostring(me.username or me.first_name or "")
    local commands = {}
    for _, item in ipairs(BOT_COMMANDS) do
      commands[#commands + 1] = { command = item.command, description = item.description }
    end
    local _, set_err = tg_call(token, "setMyCommands", { commands = commands }, 5000)
    if set_err then
      local err_s = clean_err(set_err)
      if setup_error ~= err_s then
        jarvis.log("не удалось обновить меню команд: " .. err_s)
      end
      setup_error = err_s
      schedule_commands_sync(token, my_gen, 60000)
      return
    end
    if setup_error ~= nil then
      jarvis.log("меню команд Telegram обновлено")
    end
    setup_error = nil
  end)
  if ok then
    setup_timer = tid
  else
    jarvis.log("не удалось запланировать настройку бота: " .. clean_err(tid))
  end
end

local function restart()
  poll_gen = poll_gen + 1
  fail_streak = 0
  fail_since_ms = nil
  last_logged_err = nil
  if poll_timer ~= nil then
    jarvis.timers.cancel(poll_timer)
    poll_timer = nil
  end
  if setup_timer ~= nil then
    jarvis.timers.cancel(setup_timer)
    setup_timer = nil
  end
  setup_error = nil
  local token = trim(jarvis.settings.bot_token)
  if token == "" then
    jarvis.status("Укажите Bot Token от @BotFather")
    return
  end
  if token ~= setup_token then
    bot_username = nil
    setup_token = token
  end
  jarvis.status("Подключаюсь к Telegram…")
  schedule_poll(150, poll_gen)
  schedule_commands_sync(token, poll_gen, 250)
end

local function resolve_chat_id(chat_id_arg)
  local allow, order = parse_allowed()
  local req_id = trim(chat_id_arg or "")
  if req_id ~= "" then
    if next(allow) ~= nil and not allow[req_id] then
      return nil, "Этот chat_id не входит в список разрешённых Telegram ID."
    end
    return req_id, nil
  end
  local last_id = trim(jarvis.store.get("last_chat_id"))
  if last_id ~= "" and (next(allow) == nil or allow[last_id]) then
    return last_id, nil
  end
  if order[1] then
    return order[1], nil
  end
  return nil, "Сначала напишите боту в Telegram (/start) или укажите разрешённый ID в настройках."
end

return {
  init = function()
    restore_quiet()
    restore_reminders()
    restart()
  end,

  configure = function(_settings)
    restart()
  end,

  tools = {
    {
      name = "telegram_send",
      description = "Отправить текстовое сообщение владельцу в Telegram через подключённого бота. Поддерживает базовый Markdown: **жирный**, `код`, ```блок кода```, [ссылка](url); плагин сам экранирует текст и преобразует его в HTML Telegram.",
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
        local target, target_err = resolve_chat_id(type(args) == "table" and args.chat_id or nil)
        if not target then
          return target_err
        end
        local job = send_text(token, target, body)
        if job.state == "done" then
          return "Сообщение отправлено в Telegram."
        elseif job.state == "failed" then
          return "Не удалось отправить в Telegram: " .. tostring(job.last_error or "ошибка")
        elseif (job.retry_count or 0) > 0 then
          return "Telegram временно не принял сообщение (" .. tostring(job.last_error or "ошибка") .. "). Отправка повторится автоматически."
        elseif (job.delivered or 0) > 0 then
          return "Сообщение отправлено в Telegram (остальные части досылаются автоматически)."
        end
        return "Сообщение поставлено в очередь на отправку в Telegram."
      end,
    },
    {
      name = "telegram_remind",
      description = "Запланировать напоминание в Telegram через заданное число секунд. Используй, когда просят напомнить или написать в Telegram через некоторое время; для немедленной отправки есть telegram_send.",
      parameters = {
        type = "object",
        properties = {
          text = { type = "string", description = "Текст напоминания" },
          delay_seconds = { type = "integer", minimum = 1, description = "Через сколько секунд отправить напоминание (например, через час = 3600)" },
          chat_id = { type = "string", description = "Необязательный числовой ID чата (по умолчанию последний активный чат владельца)" },
        },
        required = { "text", "delay_seconds" },
      },
      handler = function(args)
        local token = trim(jarvis.settings.bot_token)
        if token == "" then
          return "Telegram-бот не настроен: укажите Bot Token в разделе «Подключения → Плагины»."
        end
        local body = type(args) == "table" and trim(args.text) or ""
        if body == "" then
          return "Укажите текст напоминания."
        end
        local delay_s = type(args) == "table" and tonumber(args.delay_seconds) or nil
        if delay_s == nil or delay_s ~= delay_s or delay_s < 1 then
          return "Укажите delay_seconds — положительное число секунд до напоминания."
        end
        if delay_s > REMINDER_MAX_DELAY_S then
          return "Максимальная задержка напоминания — 365 дней."
        end
        local target, target_err = resolve_chat_id(type(args) == "table" and args.chat_id or nil)
        if not target then
          return target_err
        end
        local reminder, reminder_err = add_reminder(target, body, delay_s)
        if not reminder then
          return reminder_err or "Не удалось запланировать напоминание."
        end
        return "Напоминание #" .. tostring(reminder.id) .. " запланировано через "
          .. format_duration_s(delay_s) .. ": " .. body
      end,
    },
  },
}
