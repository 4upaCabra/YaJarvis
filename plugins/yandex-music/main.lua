-- Яндекс Музыка: официальный лёгкий Lua-плагин для воспроизведения без Алисы.
-- Сетевые запросы и декодирование MP3 выполняются ядром через jarvis.fetch / jarvis.md5 / jarvis.audio.

local API_BASE = "https://api.music.yandex.net"
local CLIENT_HEADER = "YandexMusicAndroid/24023621"
local DOWNLOAD_SALT = "XGRlBW9FXlekgbPrRHuSiA"
local AUTH_URL = "https://oauth.yandex.ru/authorize?response_type=token&client_id=23cabbbdc6cd418abb4b39c32c41195d"

local function arr(t)
  if type(t) ~= "table" or #t == 0 then
    return jarvis.json.decode("[]")
  end
  return t
end

local function trim(s)
  return tostring(s or ""):match("^%s*(.-)%s*$")
end

local function norm(s)
  return jarvis.norm(tostring(s or ""))
end

local function extract_token(raw)
  local s = trim(raw)
  if s == "" then return "" end
  local after = s:match("access_token=([^&#%s]+)")
  if after and after ~= "" then
    return trim(after)
  end
  for _, prefix in ipairs({ "^OAuth%s+", "^oauth%s+", "^Bearer%s+", "^bearer%s+" }) do
    local stripped = s:match(prefix .. "(.+)$")
    if stripped then
      return trim(stripped)
    end
  end
  return s
end

local function cover_url(raw)
  local s = trim(raw)
  if s == "" then return "" end
  local sized = s:gsub("%%%%", "400x400")
  if sized:match("^https?://") then
    return sized
  end
  return "https://" .. sized:gsub("^/+", "")
end

local function value_id_str(v)
  if type(v) == "string" then
    local head = v:match("^([^:]+)") or v
    return trim(head)
  elseif type(v) == "number" then
    return tostring(math.floor(v))
  end
  return ""
end

local function parse_track(v)
  if type(v) ~= "table" then return nil end
  local inner = type(v.track) == "table" and v.track or v
  local id = value_id_str(inner.id or inner.ID)
  if id == "" then return nil end
  if inner.available == false then return nil end
  local base_title = trim(inner.title or inner.Title)
  if base_title == "" then return nil end
  local version = trim(inner.version)
  local title = version ~= "" and (base_title .. " (" .. version .. ")") or base_title
  local authors = {}
  if type(inner.artists) == "table" then
    for _, a in ipairs(inner.artists) do
      if type(a) == "table" then
        local an = trim(a.name)
        if an ~= "" then authors[#authors + 1] = an end
      end
    end
  end
  local author = #authors > 0 and table.concat(authors, ", ") or trim(inner.Author or inner.author)
  local first_album = type(inner.albums) == "table" and inner.albums[1] or nil
  local album = type(first_album) == "table" and trim(first_album.title) or trim(inner.Album or inner.album)
  local album_id = type(first_album) == "table" and value_id_str(first_album.id) or ""
  local art_raw = trim(inner.coverUri)
  if art_raw == "" then art_raw = trim(inner.ogImage) end
  if art_raw == "" and type(first_album) == "table" then art_raw = trim(first_album.coverUri) end
  if art_raw == "" then art_raw = trim(inner.Art or inner.art) end
  local art = cover_url(art_raw)
  local dur_ms = tonumber(inner.durationMs)
  local duration = dur_ms and math.floor(dur_ms / 1000) or math.floor(tonumber(inner.Duration or inner.duration) or 0)
  local url = album_id ~= "" and ("https://music.yandex.ru/album/" .. album_id .. "/track/" .. id)
    or ("https://music.yandex.ru/track/" .. id)
  return {
    ID = id,
    Title = title,
    Author = author,
    Album = album,
    Art = art,
    Url = url,
    Duration = duration,
  }
end

local function empty_track()
  return {
    ID = "",
    Title = "",
    Author = "",
    Album = "",
    Art = "",
    Url = "",
    Duration = 0,
  }
end

local function shuffle_list(list)
  local n = #list
  for i = n, 2, -1 do
    local j = jarvis.random(1, i)
    list[i], list[j] = list[j], list[i]
  end
end

local cfg = {
  token = "",
  high_quality = true,
  account = nil,
}

local state = {
  phase = "idle", -- idle | loading | buffering | playing | paused
  track = empty_track(),
  pos = 0,
  dur = 0,
  queue = {},
  related = {},
  prev_stack = {},
  history = {},
  liked_ids = {},
  radio = true,
  is_repeat = false,
  wave_mode = false,
  wave_batch_id = "",
  audio_gen = 0,
  consecutive_errors = 0,
  error = "",
}

local function load_history()
  if not jarvis.store then return end
  local ok, saved = pcall(jarvis.store.get, "history")
  if ok and type(saved) == "table" then
    local out = {}
    for _, t in ipairs(saved) do
      if type(t) == "table" and trim(t.ID) ~= "" and trim(t.Title) ~= "" then
        out[#out + 1] = {
          ID = trim(t.ID),
          Title = trim(t.Title),
          Author = trim(t.Author),
          Album = trim(t.Album),
          Art = trim(t.Art),
          Url = trim(t.Url),
          Duration = tonumber(t.Duration) or 0,
          Updated = tonumber(t.Updated) or 0,
        }
        if #out >= 40 then break end
      end
    end
    state.history = out
  end
end

local function save_history()
  if not jarvis.store then return end
  pcall(jarvis.store.set, "history", state.history)
end

local function record_history(track)
  if not track or trim(track.ID) == "" then return end
  local entry = {
    ID = trim(track.ID),
    Title = trim(track.Title),
    Author = trim(track.Author),
    Album = trim(track.Album),
    Art = trim(track.Art),
    Url = trim(track.Url),
    Duration = tonumber(track.Duration) or 0,
    Updated = jarvis.now(),
  }
  local next_hist = { entry }
  for _, old in ipairs(state.history) do
    if old.ID ~= entry.ID then
      next_hist[#next_hist + 1] = old
      if #next_hist >= 40 then break end
    end
  end
  state.history = next_hist
  save_history()
end

local function apply_settings(s)
  s = type(s) == "table" and s or {}
  local tok = extract_token(s.token)
  if cfg.token ~= tok then
    cfg.account = nil
    if tok == "" then
      jarvis.status("Нужен OAuth-токен")
    else
      jarvis.status("")
    end
  end
  cfg.token = tok
  cfg.high_quality = trim(s.quality) ~= "normal"
end

local function is_playing()
  return state.phase == "playing" or state.phase == "buffering"
end

local function is_active()
  return state.phase ~= "idle"
end

local function remote_state()
  local active = is_active()
  local status_text
  if state.phase == "idle" then
    status_text = state.error ~= "" and state.error or "Сейчас ничего не играет"
  elseif state.phase == "loading" then
    status_text = "Загружаю Яндекс Музыку"
  elseif state.phase == "paused" then
    status_text = "На паузе «" .. state.track.Title .. "»"
  else
    status_text = "Играет «" .. state.track.Title .. "»"
  end
  return {
    playing = is_playing(),
    active = active,
    paused = state.phase == "paused",
    proposal = false,
    personal_search = false,
    ["repeat"] = state.is_repeat,
    cur = active and state.track or empty_track(),
    pos = active and (math.floor((state.pos or 0) * 10 + 0.5) / 10) or 0,
    status = status_text,
  }
end

local function build_snapshot()
  local active = is_active()
  local next_list = {}
  for _, t in ipairs(state.queue) do
    next_list[#next_list + 1] = t
    if #next_list >= 20 then break end
  end
  if #next_list < 20 and (state.radio or state.wave_mode) then
    for _, t in ipairs(state.related) do
      next_list[#next_list + 1] = t
      if #next_list >= 20 then break end
    end
  end
  local liked_list = {}
  for id, yes in pairs(state.liked_ids) do
    if yes then liked_list[#liked_list + 1] = id end
  end
  local hist = {}
  for i = 1, math.min(30, #state.history) do
    hist[i] = state.history[i]
  end
  local tr = active and state.track or empty_track()
  local dur = 0
  if active then
    dur = (state.dur and state.dur > 0) and state.dur or (tr.Duration or 0)
  end
  return {
    source = "yandex-music",
    source_name = "Яндекс Музыка",
    playing = is_playing(),
    paused = state.phase == "paused",
    loading = state.phase == "loading" or state.phase == "buffering",
    track = tr,
    album = active and tr.Album or "",
    cover = active and tr.Art or "",
    link = active and tr.Url or "",
    pos = active and (state.pos or 0) or 0,
    dur = dur,
    next = arr(next_list),
    queue = #state.queue,
    radio = state.radio,
    ["repeat"] = state.is_repeat,
    liked = active and tr.ID ~= "" and (state.liked_ids[tr.ID] == true) or false,
    can_like = true,
    liked_ids = arr(liked_list),
    history = arr(hist),
    error = state.error,
  }
end

local function ok_reply(value)
  return { state = remote_state(), value = value }
end

local function auth_headers(tok)
  return {
    ["Authorization"] = "OAuth " .. tok,
    ["X-Yandex-Music-Client"] = CLIENT_HEADER,
    ["Accept-Language"] = "ru",
  }
end

local function api_request(method, path, body, extra_headers, custom_timeout_ms)
  if cfg.token == "" then
    error("Укажите OAuth-токен Яндекс Музыки в разделе «Подключения»")
  end
  local headers = auth_headers(cfg.token)
  if type(extra_headers) == "table" then
    for k, v in pairs(extra_headers) do headers[k] = v end
  end
  local resp = jarvis.fetch(API_BASE .. path, {
    method = method,
    headers = headers,
    body = body,
    timeout_ms = custom_timeout_ms or 8000,
  })
  if resp.status == 401 or resp.status == 403 then
    error("Токен Яндекс Музыки отклонён (HTTP " .. tostring(resp.status) .. "). Обновите OAuth-токен.")
  elseif not resp.ok then
    error("Яндекс Музыка: HTTP " .. tostring(resp.status))
  end
  local ok_dec, data = pcall(jarvis.json.decode, resp.body or "")
  if not ok_dec or type(data) ~= "table" then
    error("Яндекс Музыка: неверный формат ответа JSON")
  end
  if data.error and data.error ~= false then
    local msg = type(data.error) == "table" and trim(data.error.message or data.error.name) or tostring(data.error)
    if msg ~= "" then error("Яндекс Музыка: " .. msg) end
  end
  return data.result ~= nil and data.result or data
end

local function account_status()
  if cfg.token == "" then
    error("Укажите OAuth-токен Яндекс Музыки в разделе «Подключения»")
  end
  if cfg.account and cfg.account.token == cfg.token then
    return cfg.account.info
  end
  local r = api_request("GET", "/account/status", nil, nil, 7000)
  local acc = type(r.account) == "table" and r.account or {}
  local uid = tonumber(acc.uid) or 0
  if uid <= 0 then
    error("Яндекс Музыка не вернула uid аккаунта")
  end
  local has_plus = false
  if type(r.plus) == "table" and r.plus.hasPlus == true then
    has_plus = true
  elseif type(r.subscription) == "table" and type(r.subscription.autoRenewable) == "table" and #r.subscription.autoRenewable > 0 then
    has_plus = true
  end
  local info = {
    uid = uid,
    login = trim(acc.login),
    display_name = trim(acc.displayName or acc.fullName),
    has_plus = has_plus,
  }
  cfg.account = { token = cfg.token, info = info }
  local who = (info.display_name ~= "" and info.display_name ~= info.login)
    and (info.display_name .. " (" .. info.login .. ")")
    or (info.login ~= "" and info.login or ("UID " .. tostring(uid)))
  jarvis.status(who .. (has_plus and " · Плюс" or " · без Плюса"))
  return info
end

local function parse_tracks_array(arr_in)
  local out = {}
  if type(arr_in) ~= "table" then return out end
  for _, v in ipairs(arr_in) do
    local tr = parse_track(v)
    if tr then out[#out + 1] = tr end
  end
  return out
end

local function track_count_label(n)
  local count = math.floor(tonumber(n) or 0)
  if count <= 0 then return "" end
  local mod100 = count % 100
  local mod10 = count % 10
  local word = "треков"
  if mod100 < 11 or mod100 > 19 then
    if mod10 == 1 then word = "трек"
    elseif mod10 >= 2 and mod10 <= 4 then word = "трека" end
  end
  return tostring(count) .. " " .. word
end

local function parse_artists(artists)
  local authors = {}
  if type(artists) == "table" then
    for _, a in ipairs(artists) do
      if type(a) == "table" then
        local an = trim(a.name)
        if an ~= "" then authors[#authors + 1] = an end
      end
    end
  end
  return table.concat(authors, ", ")
end

local function parse_album_item(v)
  if type(v) ~= "table" then return nil end
  local id = value_id_str(v.id or v.ID)
  if id == "" then return nil end
  if v.available == false then return nil end
  local base_title = trim(v.title or v.Title)
  if base_title == "" then return nil end
  local version = trim(v.version)
  local title = version ~= "" and (base_title .. " (" .. version .. ")") or base_title
  local author = parse_artists(v.artists)
  if author == "" then author = trim(v.Author or v.author) end
  local art_raw = trim(v.coverUri)
  if art_raw == "" then art_raw = trim(v.ogImage) end
  local art = cover_url(art_raw)
  local year = tonumber(v.year)
  return {
    kind = "album",
    ID = id,
    Title = title,
    Author = author,
    Count = track_count_label(v.trackCount),
    Year = (year and year > 0) and tostring(math.floor(year)) or "",
    Art = art,
    Thumb = art,
    Url = "https://music.yandex.ru/album/" .. id,
  }
end

local function parse_playlist_item(v)
  if type(v) ~= "table" then return nil end
  local owner = type(v.owner) == "table" and value_id_str(v.owner.uid) or value_id_str(v.uid)
  local kind_str = value_id_str(v.kind)
  if owner == "" or kind_str == "" then return nil end
  local title = trim(v.title or v.Title)
  if title == "" then return nil end
  local author = type(v.owner) == "table" and trim(v.owner.name ~= "" and v.owner.name or v.owner.login) or ""
  local art_raw = ""
  if type(v.cover) == "table" then
    art_raw = trim(v.cover.uri or (type(v.cover.itemsUri) == "table" and v.cover.itemsUri[1] or ""))
  end
  if art_raw == "" then art_raw = trim(v.coverUri) end
  if art_raw == "" then art_raw = trim(v.ogImage) end
  local art = cover_url(art_raw)
  local id = owner .. ":" .. kind_str
  return {
    kind = "playlist",
    ID = id,
    Title = title,
    Author = author,
    Count = track_count_label(v.trackCount),
    Art = art,
    Thumb = art,
    Url = "https://music.yandex.ru/users/" .. owner .. "/playlists/" .. kind_str,
  }
end

local function api_search(query, limit, kind)
  local q = trim(query)
  if q == "" then return {} end
  local search_type = trim(kind):lower()
  if search_type == "video" or search_type == "tracks" or search_type == "" then
    search_type = "track"
  elseif search_type ~= "album" and search_type ~= "playlist" and search_type ~= "all" then
    search_type = "track"
  end
  local path = "/search?type=" .. jarvis.urlencode(search_type) .. "&text=" .. jarvis.urlencode(q) .. "&page=0&nocorrect=false"
  local r = api_request("GET", path)
  local cap = limit or 20
  local out = {}
  local is_all = search_type == "all"
  local track_cap = is_all and 8 or cap
  local album_cap = is_all and 6 or cap
  local pl_cap = is_all and 6 or cap
  if search_type == "track" or is_all then
    local tracks = r.tracks and r.tracks.results or {}
    local added = 0
    for _, tr in ipairs(parse_tracks_array(tracks)) do
      tr.kind = "track"
      tr.Thumb = tr.Art
      out[#out + 1] = tr
      added = added + 1
      if added >= track_cap or #out >= cap then break end
    end
  end
  if search_type == "album" or is_all then
    local albums = r.albums and r.albums.results or {}
    if type(albums) == "table" then
      local added = 0
      for _, raw in ipairs(albums) do
        local item = parse_album_item(raw)
        if item then
          out[#out + 1] = item
          added = added + 1
          if added >= album_cap or #out >= cap then break end
        end
      end
    end
  end
  if search_type == "playlist" or is_all then
    local pls = r.playlists and r.playlists.results or {}
    if type(pls) == "table" then
      local added = 0
      for _, raw in ipairs(pls) do
        local item = parse_playlist_item(raw)
        if item then
          out[#out + 1] = item
          added = added + 1
          if added >= pl_cap or #out >= cap then break end
        end
      end
    end
  end
  return out
end

local function api_wave_tracks(last_track_id)
  local path = "/rotor/station/user:onyourwave/tracks"
  if last_track_id and trim(last_track_id) ~= "" then
    path = path .. "?queue=" .. jarvis.urlencode(trim(last_track_id))
  end
  local r = api_request("GET", path)
  local batch_id = trim(r.batchId)
  local tracks = parse_tracks_array(r.sequence)
  if #tracks == 0 then
    error("Яндекс Музыка: «Моя волна» не вернула треки")
  end
  return batch_id, tracks
end

local function api_wave_feedback(batch_id, ev_type, track_id, total_played_s)
  if not batch_id or batch_id == "" or cfg.token == "" then return end
  local payload = {
    type = ev_type,
    timestamp = tostring(math.floor(jarvis.now() / 1000)),
  }
  if track_id and track_id ~= "" then
    payload.trackId = track_id
  end
  if total_played_s then
    payload.totalPlayedSeconds = total_played_s
  end
  pcall(
    api_request,
    "POST",
    "/rotor/station/user:onyourwave/feedback?batch-id=" .. jarvis.urlencode(batch_id),
    jarvis.json.encode(payload),
    { ["Content-Type"] = "application/json" },
    4000
  )
end

local function api_similar(track_id)
  local id = trim(track_id)
  if id == "" then return {} end
  local ok, r = pcall(api_request, "GET", "/tracks/" .. jarvis.urlencode(id) .. "/similar")
  if not ok or type(r) ~= "table" then return {} end
  return parse_tracks_array(r.similarTracks)
end

local function api_liked_tracks(limit)
  local acc = account_status()
  local r = api_request("GET", "/users/" .. tostring(acc.uid) .. "/likes/tracks")
  local raw_likes = r.library and r.library.tracks or {}
  local ids = {}
  local id_set = {}
  for _, v in ipairs(raw_likes) do
    local id = value_id_str(type(v) == "table" and (v.id or v.ID) or v)
    if id ~= "" and not id_set[id] then
      id_set[id] = true
      ids[#ids + 1] = id
    end
  end
  state.liked_ids = id_set
  if #ids == 0 then return {} end
  local slice = {}
  local cap = limit or 60
  for i = 1, math.min(cap, #ids) do
    slice[i] = ids[i]
  end
  local form = "track-ids=" .. jarvis.urlencode(table.concat(slice, ","))
  local tracks_res = api_request("POST", "/tracks", form, {
    ["Content-Type"] = "application/x-www-form-urlencoded",
  })
  return parse_tracks_array(tracks_res)
end

local function api_like_track(track_id, liked)
  local acc = account_status()
  local op = liked and "add-multiple" or "remove"
  local form = "track-ids=" .. jarvis.urlencode(track_id)
  api_request(
    "POST",
    "/users/" .. tostring(acc.uid) .. "/likes/tracks/" .. op,
    form,
    { ["Content-Type"] = "application/x-www-form-urlencoded" }
  )
  state.liked_ids[track_id] = liked or nil
  if liked and state.wave_mode then
    api_wave_feedback(state.wave_batch_id, "like", track_id, nil)
  end
end

local function api_dislike_track(track_id, played_s)
  local acc = account_status()
  local form = "track-ids=" .. jarvis.urlencode(track_id)
  api_request(
    "POST",
    "/users/" .. tostring(acc.uid) .. "/dislikes/tracks/add-multiple",
    form,
    { ["Content-Type"] = "application/x-www-form-urlencoded" }
  )
  state.liked_ids[track_id] = nil
  if state.wave_mode then
    api_wave_feedback(state.wave_batch_id, "dislike", track_id, math.floor(played_s or 0))
  end
end

local function api_playlists()
  local acc = account_status()
  local out = {}
  local seen = {}
  local ok_list, list_res = pcall(api_request, "GET", "/users/" .. tostring(acc.uid) .. "/playlists/list")
  if ok_list and type(list_res) == "table" then
    for _, pl in ipairs(list_res) do
      if type(pl) == "table" then
        local owner = pl.owner and tonumber(pl.owner.uid) or acc.uid
        local kind = tonumber(pl.kind)
        local title = trim(pl.title)
        local count = tonumber(pl.trackCount) or 0
        if kind and title ~= "" and count > 0 then
          local key = tostring(owner) .. ":" .. tostring(kind)
          if not seen[key] then
            seen[key] = true
            out[#out + 1] = {
              ID = key,
              Title = title,
              Count = tostring(count),
              owner_uid = owner,
              kind = kind,
              track_count = count,
            }
          end
        end
      end
    end
  end
  local ok_feed, feed_res = pcall(api_request, "GET", "/feed")
  if ok_feed and type(feed_res) == "table" and type(feed_res.generatedPlaylists) == "table" then
    for _, item in ipairs(feed_res.generatedPlaylists) do
      local pl = type(item) == "table" and type(item.data) == "table" and item.data or nil
      if pl then
        local owner = pl.owner and tonumber(pl.owner.uid) or acc.uid
        local kind = tonumber(pl.kind)
        local title = trim(pl.title)
        local count = tonumber(pl.trackCount) or 0
        if kind and title ~= "" then
          local key = tostring(owner) .. ":" .. tostring(kind)
          if not seen[key] then
            seen[key] = true
            out[#out + 1] = {
              ID = key,
              Title = title,
              Count = tostring(count),
              owner_uid = owner,
              kind = kind,
              track_count = count,
            }
          end
        end
      end
    end
  end
  return out
end

local function api_playlist_tracks(owner_uid, kind)
  local path = "/users/" .. jarvis.urlencode(tostring(owner_uid)) .. "/playlists/" .. jarvis.urlencode(tostring(kind))
  local r = api_request("GET", path)
  return parse_tracks_array(r.tracks), trim(r.title)
end

local function api_playlist_tracks_by_uuid(uuid)
  local path = "/playlist/" .. jarvis.urlencode(tostring(uuid))
  local r = api_request("GET", path)
  return parse_tracks_array(r.tracks), trim(r.title)
end

local function api_album_tracks(album_id)
  local path = "/albums/" .. jarvis.urlencode(tostring(album_id)) .. "/with-tracks"
  local r = api_request("GET", path)
  local out = {}
  if type(r.volumes) == "table" then
    for _, vol in ipairs(r.volumes) do
      if type(vol) == "table" then
        for _, v in ipairs(vol) do
          local tr = parse_track(v)
          if tr then out[#out + 1] = tr end
        end
      end
    end
  end
  return out, trim(r.title)
end

local function play_track_batch(tracks, title_key, title_val, empty_err, shuffle, queue_only)
  if #tracks == 0 then
    error(empty_err)
  end
  if shuffle then shuffle_list(tracks) end
  if queue_only and is_active() then
    for _, t in ipairs(tracks) do state.queue[#state.queue + 1] = t end
    local res = { track = tracks[1], queued = true }
    if title_val ~= "" then res[title_key] = title_val end
    return res
  end
  local first = begin_batch(tracks, false, "", true)
  local res = { track = first }
  if title_val ~= "" then res[title_key] = title_val end
  return res
end

local function api_track_by_id(track_id)
  local form = "track-ids=" .. jarvis.urlencode(track_id)
  local r = api_request("POST", "/tracks", form, {
    ["Content-Type"] = "application/x-www-form-urlencoded",
  })
  local list = parse_tracks_array(r)
  if #list == 0 then
    error("Трек #" .. tostring(track_id) .. " не найден")
  end
  return list[1]
end

local function xml_tag(body, tag)
  return body:match("<" .. tag .. ">%s*(.-)%s*</" .. tag .. ">")
end

local function resolve_stream_url(track_id)
  local list = api_request("GET", "/tracks/" .. jarvis.urlencode(track_id) .. "/download-info")
  if type(list) ~= "table" then
    error("Нет ссылок на скачивание трека")
  end
  local max_br = cfg.high_quality and 320 or 192
  local best = nil
  local best_score = -1
  for _, item in ipairs(list) do
    if type(item) == "table" and trim(item.codec) == "mp3" and trim(item.downloadInfoUrl) ~= "" then
      local br = tonumber(item.bitrateInKbps) or 0
      local score = (br <= max_br) and (1000 + br) or br
      if score > best_score then
        best_score = score
        best = item
      end
    end
  end
  if not best then
    error("Яндекс Музыка не отдала MP3-поток для этого трека (нужна подписка Плюс или регион РФ)")
  end
  local dl_url = trim(best.downloadInfoUrl)
  if not dl_url:match("^https://") then
    error("Некорректный downloadInfoUrl")
  end
  local sep = dl_url:find("?", 1, true) and "&" or "?"
  local resp = jarvis.fetch(dl_url .. sep .. "format=json", {
    method = "GET",
    timeout_ms = 7000,
  })
  if not resp.ok then
    error("Ошибка download-info: HTTP " .. tostring(resp.status))
  end
  local body = trim(resp.body)
  local host, path, ts, s
  if body:sub(1, 1) == "{" then
    local ok, obj = pcall(jarvis.json.decode, body)
    if ok and type(obj) == "table" then
      host = trim(obj.host)
      path = trim(obj.path)
      ts = trim(obj.ts)
      s = trim(obj.s)
    end
  end
  if not host or host == "" then
    host = trim(xml_tag(body, "host"))
    path = trim(xml_tag(body, "path"))
    ts = trim(xml_tag(body, "ts"))
    s = trim(xml_tag(body, "s"))
  end
  if host == "" or path == "" or ts == "" or s == "" then
    error("Не удалось разобрать ссылку аудиопотока Яндекс Музыки")
  end
  local clean_path = path:gsub("^/+", "")
  local sign = jarvis.md5(DOWNLOAD_SALT .. clean_path .. s)
  return "https://" .. host .. "/get-mp3/" .. sign .. "/" .. ts .. "/" .. clean_path
end

local function push_prev(track)
  if not track or trim(track.ID) == "" then return end
  local last = state.prev_stack[#state.prev_stack]
  if not last or last.ID ~= track.ID then
    state.prev_stack[#state.prev_stack + 1] = track
    if #state.prev_stack > 30 then
      table.remove(state.prev_stack, 1)
    end
  end
end

local function stop_audio_only()
  if jarvis.audio then
    jarvis.audio.stop()
  end
  state.audio_gen = state.audio_gen + 1
end

local function start_track(track, start_sec)
  start_sec = tonumber(start_sec) or 0
  if start_sec < 0 then start_sec = 0 end
  if is_active() and state.track.ID ~= "" and state.track.ID ~= track.ID then
    push_prev(state.track)
  end
  state.track = track
  state.pos = start_sec
  state.dur = track.Duration or 0
  state.phase = "buffering"
  state.error = ""
  record_history(track)

  if state.radio and not state.wave_mode and #state.related == 0 then
    local sim = api_similar(track.ID)
    for _, t in ipairs(sim) do
      if t.ID ~= track.ID then
        state.related[#state.related + 1] = t
      end
    end
  end

  local stream_url = resolve_stream_url(track.ID)
  local res = jarvis.audio.play(stream_url, {
    start_sec = start_sec,
    duration = track.Duration or 0,
  })
  state.audio_gen = tonumber(res and res.generation) or (state.audio_gen + 1)
  if state.wave_mode and start_sec < 0.5 then
    api_wave_feedback(state.wave_batch_id, "trackStarted", track.ID, nil)
  end
  return track
end

local function begin_batch(tracks, wave_mode, batch_id, replace_queue)
  local first = table.remove(tracks, 1)
  if not first then error("Список треков пуст") end
  if replace_queue then
    state.queue = {}
    for _, t in ipairs(tracks) do
      state.queue[#state.queue + 1] = t
    end
  else
    state.related = {}
    for _, t in ipairs(tracks) do
      state.related[#state.related + 1] = t
    end
  end
  state.wave_mode = wave_mode
  if batch_id then state.wave_batch_id = batch_id end
  state.consecutive_errors = 0
  return start_track(first, 0)
end

local function halt(pause)
  stop_audio_only()
  if pause and is_active() and state.track.ID ~= "" then
    state.phase = "paused"
  else
    state.phase = "idle"
    state.track = empty_track()
    state.pos = 0
    state.dur = 0
    state.wave_mode = false
  end
  if not pause then
    state.error = ""
  end
end

local function advance_next(skip_feedback)
  if state.wave_mode and skip_feedback and state.track.ID ~= "" then
    api_wave_feedback(state.wave_batch_id, "skip", state.track.ID, state.pos or 0)
  end
  if state.is_repeat and state.track.ID ~= "" then
    return start_track(state.track, 0)
  end
  if #state.queue > 0 then
    local nxt = table.remove(state.queue, 1)
    return start_track(nxt, 0)
  end
  if (state.radio or state.wave_mode) and #state.related > 0 then
    local nxt = table.remove(state.related, 1)
    return start_track(nxt, 0)
  end
  if (state.radio or state.wave_mode) and state.track.ID ~= "" then
    local prev_id = state.track.ID
    local bid, list = api_wave_tracks(prev_id)
    if bid ~= "" then state.wave_batch_id = bid end
    local filtered = {}
    for _, t in ipairs(list) do
      if t.ID ~= prev_id then filtered[#filtered + 1] = t end
    end
    if #filtered > 0 then
      local head = table.remove(filtered, 1)
      for _, t in ipairs(filtered) do
        state.related[#state.related + 1] = t
      end
      return start_track(head, 0)
    end
  end
  halt(false)
  return nil
end

local function is_wave_query(q)
  local n = norm(q)
  if n == "" then return true end
  if n:find("моя волна", 1, true) or n:find("мою волну", 1, true) then
    return true
  end
  for _, p in ipairs({
    "моя волна", "мою волну", "яндекс музыка", "яндекс музыку", "яндекс",
    "музыка", "музыку", "что нибудь", "посоветуй", "рекомендации",
    "что нибудь интересное из моих рекомендаций",
  }) do
    if n == p or n == ("включи " .. p) or n == ("поставь " .. p) or n == ("запусти " .. p) or n == ("подбери " .. p) then
      return true
    end
  end
  return false
end

local LIKED_QUERY_SET = {
  ["мне нравится"] = true,
  ["мое любимое"] = true,
  ["любимое"] = true,
  ["твое любимое"] = true,
  ["мои любимые"] = true,
  ["любимые"] = true,
  ["любимые треки"] = true,
  ["любимые песни"] = true,
  ["любимую музыку"] = true,
  ["мои любимые треки"] = true,
  ["мои любимые песни"] = true,
  ["мою любимую музыку"] = true,
  ["мои лайки"] = true,
  ["лайки"] = true,
  ["лайкнутые"] = true,
  ["лайкнутые треки"] = true,
  ["лайкнутые песни"] = true,
  ["понравившиеся"] = true,
  ["понравившиеся треки"] = true,
  ["понравившиеся песни"] = true,
  ["понравившуюся музыку"] = true,
  ["мои понравившиеся"] = true,
  ["избранное"] = true,
  ["мое избранное"] = true,
  ["избранные треки"] = true,
  ["избранные песни"] = true,
}

local function is_liked_query(q)
  local n = norm(q)
  if n == "" then return false end
  local changed = true
  while changed do
    changed = false
    for _, pref in ipairs({ "мой плейлист ", "плейлист ", "включи ", "поставь ", "запусти " }) do
      if n:sub(1, #pref) == pref then
        n = trim(n:sub(#pref + 1))
        changed = true
      end
    end
    for _, suf in ipairs({ " вперемешку", " перемешай", " на яндекс музыке", " в яндекс музыке", " яндекс музыка", " яндекс" }) do
      if #n > #suf and n:sub(-#suf) == suf then
        n = trim(n:sub(1, #n - #suf))
        changed = true
      end
    end
  end
  return LIKED_QUERY_SET[n] == true
end

local function start_wave()
  local bid, tracks = api_wave_tracks(nil)
  local list_copy = {}
  for _, t in ipairs(tracks) do list_copy[#list_copy + 1] = t end
  return begin_batch(list_copy, true, bid, false)
end

local function play_liked(shuffle, queue_only)
  local tracks = api_liked_tracks(60)
  if #tracks == 0 then
    error("В разделе «Мне нравится» пока нет треков")
  end
  if shuffle then shuffle_list(tracks) end
  if queue_only and is_active() then
    for _, t in ipairs(tracks) do state.queue[#state.queue + 1] = t end
    return { track = tracks[1], queued = true }
  end
  local first = begin_batch(tracks, false, "", true)
  return { track = first, playlist = "Мне нравится" }
end

local function match_playlist(playlists, query)
  local nq = norm(query)
  if nq == "" then return playlists[1] end
  for _, pl in ipairs(playlists) do
    if norm(pl.Title) == nq then return pl end
  end
  for _, pl in ipairs(playlists) do
    local nt = norm(pl.Title)
    if nt:find(nq, 1, true) or nq:find(nt, 1, true) then return pl end
  end
  local best, best_hits = nil, 0
  for _, pl in ipairs(playlists) do
    local nt = norm(pl.Title)
    local hits = 0
    for w in nq:gmatch("%S+") do
      if nt:find(w, 1, true) then hits = hits + 1 end
    end
    if hits > best_hits then
      best_hits = hits
      best = pl
    end
  end
  return best
end

local function play_playlist(query, shuffle, queue_only)
  if is_liked_query(query) then
    return play_liked(shuffle, queue_only)
  end
  local pls = api_playlists()
  if #pls == 0 then
    error("Не найдено ни одного плейлиста Яндекс Музыки")
  end
  local pl = match_playlist(pls, query)
  if not pl then
    error("Плейлист «" .. tostring(query) .. "» не найден")
  end
  local tracks = api_playlist_tracks(pl.owner_uid, pl.kind)
  if #tracks == 0 then
    error("В плейлисте «" .. pl.Title .. "» нет доступных треков")
  end
  if shuffle then shuffle_list(tracks) end
  if queue_only and is_active() then
    for _, t in ipairs(tracks) do state.queue[#state.queue + 1] = t end
    return { track = tracks[1], playlist = pl.Title, queued = true }
  end
  local first = begin_batch(tracks, false, "", true)
  return { track = first, playlist = pl.Title }
end

local function parse_playlist_id(raw_id)
  local owner, kind = tostring(raw_id or ""):match("^(%d+):(%d+)$")
  if owner and kind then
    return tonumber(owner), tonumber(kind)
  end
  return nil, nil
end

local function on_tick()
  if not (state.phase == "playing" or state.phase == "buffering") then
    return
  end
  if not jarvis.audio then return end
  local ast = jarvis.audio.state()
  if type(ast) ~= "table" or tonumber(ast.generation) ~= state.audio_gen then
    return
  end
  if ast.playing then
    state.phase = "playing"
    state.pos = tonumber(ast.pos) or state.pos
    if (tonumber(ast.dur) or 0) > 0 then
      state.dur = tonumber(ast.dur)
    end
    state.consecutive_errors = 0
  elseif ast.ended then
    local err = trim(ast.error)
    if err ~= "" then
      jarvis.log("Яндекс Музыка: " .. err)
      state.error = err
      state.consecutive_errors = (state.consecutive_errors or 0) + 1
      if state.consecutive_errors >= 3 then
        halt(false)
        state.error = err
        return
      end
      pcall(advance_next, false)
    else
      if state.wave_mode and state.track.ID ~= "" then
        api_wave_feedback(state.wave_batch_id, "trackFinished", state.track.ID, state.dur or 0)
      end
      state.consecutive_errors = 0
      pcall(advance_next, false)
    end
  end
end

local function parse_fast_command(raw)
  local n = norm(raw)
  local changed = true
  while changed do
    changed = false
    for _, lead in ipairs({ "эй ", "слушай ", "джарвис ", "jarvis ", "алиса ", "пожалуйста " }) do
      if n:sub(1, #lead) == lead then
        n = trim(n:sub(#lead + 1))
        changed = true
      end
    end
  end
  if n == "" then return nil end
  if n:find("ютуб", 1, true) or n:find("youtube", 1, true) then return nil end

  local mentions_ym = n:find("яндекс", 1, true) ~= nil
    or n:find("ямузык", 1, true) ~= nil
    or n:find("моя волн", 1, true) ~= nil
    or n:find("мою волн", 1, true) ~= nil
  if not mentions_ym then return nil end

  local has_play = false
  for _, v in ipairs({ "включи", "поставь", "запусти", "сыграй", "играй", "продолжи" }) do
    if n:find(v, 1, true) then has_play = true break end
  end
  if not has_play then return nil end

  if n:find("моя волна", 1, true) or n:find("мою волну", 1, true) or n:find("волну", 1, true) then
    return { kind = "wave" }
  end

  local shuffle = n:find("вперемешк", 1, true) ~= nil or n:find("перемеш", 1, true) ~= nil
  if n:find("лайк", 1, true) or n:find("понравивш", 1, true) or n:find("любим", 1, true) or n:find("избран", 1, true) or n:find("мне нравится", 1, true) then
    return { kind = "liked", shuffle = shuffle }
  end

  if n:find("плейлист", 1, true) then
    local q = n
    for _, w in ipairs({
      "включи", "поставь", "запусти", "пожалуйста", "на яндекс музыке", "в яндекс музыке",
      "через яндекс музыку", "яндекс музыки", "яндекс музыка", "яндекс музыку", "мой плейлист",
      "плейлист", "вперемешку", "перемешай",
    }) do
      q = q:gsub(w, " ")
    end
    q = trim(q:gsub("%s+", " "))
    if q ~= "" then
      return { kind = "playlist", query = q, shuffle = shuffle }
    end
  end

  if n == "включи яндекс музыку" or n == "поставь яндекс музыку" or n == "запусти яндекс музыку" then
    return { kind = "wave" }
  end
  return nil
end

function init()
  apply_settings(jarvis.settings)
  load_history()
  jarvis.timers.every(500, on_tick)
end

function configure(s)
  apply_settings(s)
end

function stop()
  halt(false)
end

function volume(req)
  if jarvis.audio and type(req) == "table" and tonumber(req.v) then
    jarvis.audio.set_gain(tonumber(req.v))
  end
  return true
end

function music(req)
  req = type(req) == "table" and req or {}
  local op = trim(req.op)
  local args = type(req.args) == "table" and req.args or {}

  if op == "state" then
    return ok_reply(remote_state())
  elseif op == "snapshot" then
    return ok_reply(build_snapshot())
  elseif op == "play" then
    local q = trim(args.query)
    if is_wave_query(q) then
      local tr = start_wave()
      return ok_reply(tr)
    end
    if is_liked_query(q) then
      local shuffle = norm(q):find("перемеш", 1, true) ~= nil
      local res = play_liked(shuffle, false)
      return ok_reply(res.track or res)
    end
    local tracks = api_search(q, 10)
    if #tracks == 0 then
      error("Ничего не нашёл в Яндекс Музыке по запросу «" .. q .. "»")
    end
    local tr = begin_batch(tracks, false, "", true)
    return ok_reply(tr)
  elseif op == "propose" then
    error("Не поддерживается")
  elseif op == "enqueue" then
    local id = trim(args.id)
    local q = trim(args.query)
    if id == "" and (q:match("^%d+$") or q:match("^%d+:%d+$")) then
      id = value_id_str(q)
    end
    local tr = nil
    if id ~= "" then
      tr = api_track_by_id(id)
    else
      local tracks = api_search(q, 1, "track")
      if #tracks == 0 then
        error("Не нашёл «" .. q .. "» в Яндекс Музыке")
      end
      tr = tracks[1]
    end
    if is_active() then
      state.queue[#state.queue + 1] = tr
    else
      start_track(tr, 0)
    end
    return ok_reply(tr)
  elseif op == "play_id" then
    local id = trim(args.id)
    if id == "" then error("Не указан id трека") end
    local tr = api_track_by_id(id)
    start_track(tr, 0)
    return ok_reply(tr)
  elseif op == "play_liked" then
    return ok_reply(play_liked(args.shuffle == true, args.queue == true))
  elseif op == "play_playlist" then
    local shuffle = args.shuffle == true
    local queue_only = args.queue == true
    local owner_str = trim(args.owner)
    local kind_str = trim(args.kind)
    if (owner_str == "" or kind_str == "") and trim(args.id) ~= "" then
      local p_owner, p_kind = parse_playlist_id(args.id)
      if p_owner and p_kind then
        owner_str = tostring(p_owner)
        kind_str = tostring(p_kind)
      end
    end
    local uuid_str = trim(args.uuid)
    if owner_str ~= "" and kind_str ~= "" then
      local tracks, pl_title = api_playlist_tracks(owner_str, kind_str)
      return ok_reply(play_track_batch(tracks, "playlist", pl_title, "В плейлисте нет доступных треков", shuffle, queue_only))
    elseif uuid_str ~= "" then
      local tracks, pl_title = api_playlist_tracks_by_uuid(uuid_str)
      return ok_reply(play_track_batch(tracks, "playlist", pl_title, "В плейлисте нет доступных треков", shuffle, queue_only))
    end
    return ok_reply(play_playlist(trim(args.query), shuffle, queue_only))
  elseif op == "play_album" then
    local id = trim(args.id)
    if id == "" then error("Не указан id альбома") end
    local tracks, al_title = api_album_tracks(id)
    return ok_reply(play_track_batch(
      tracks,
      "album",
      al_title,
      "В альбоме #" .. tostring(id) .. " нет доступных треков",
      args.shuffle == true,
      args.queue == true
    ))
  elseif op == "pause" then
    if state.phase == "playing" or state.phase == "buffering" then
      halt(true)
    end
    return ok_reply(remote_state())
  elseif op == "resume" then
    if state.phase == "paused" and state.track.ID ~= "" then
      local tr = start_track(state.track, state.pos or 0)
      return ok_reply(tr)
    end
    return ok_reply(remote_state())
  elseif op == "resume_saved" then
    if state.track.ID ~= "" then
      local tr = start_track(state.track, state.pos or 0)
      return ok_reply(tr)
    end
    if #state.history > 0 then
      local tr = start_track(state.history[1], 0)
      return ok_reply(tr)
    end
    local tr = start_wave()
    return ok_reply(tr)
  elseif op == "stop" then
    halt(false)
    return ok_reply(remote_state())
  elseif op == "next" or op == "related" then
    local tr = advance_next(true)
    if tr then
      return ok_reply("Включил «" .. tr.Title .. "».")
    end
    return ok_reply("Остановлено.")
  elseif op == "prev" then
    if #state.prev_stack > 0 then
      local prev_tr = table.remove(state.prev_stack)
      start_track(prev_tr, 0)
      return ok_reply(prev_tr)
    end
    if is_active() and state.track.ID ~= "" then
      start_track(state.track, 0)
      return ok_reply(state.track)
    end
    error("Нет предыдущего трека")
  elseif op == "seek" then
    local delta = tonumber(args.delta) or 0
    local abs = args.abs == true
    if not is_active() or state.track.ID == "" then
      error("Сейчас ничего не играет")
    end
    local dur = state.dur > 0 and state.dur or (state.track.Duration or 0)
    local target = abs and delta or ((state.pos or 0) + delta)
    if target < 0 then target = 0 end
    if dur > 1 and target > dur - 1 then target = dur - 1 end
    local tr = start_track(state.track, target)
    return ok_reply(tr)
  elseif op == "like" then
    local id = trim(args.id)
    if id == "" then id = state.track.ID end
    if id == "" then error("Нет активного трека") end
    local liked = args.liked
    if liked == nil then
      liked = not (state.liked_ids[id] == true)
    end
    api_like_track(id, liked == true)
    return ok_reply({ id = id, liked = liked == true })
  elseif op == "dislike" then
    local id = trim(args.id)
    if id == "" then id = state.track.ID end
    if id == "" then error("Нет активного трека") end
    local was_playing = is_playing()
    local is_current = (id == state.track.ID)
    local played_s = state.pos or 0
    api_dislike_track(id, played_s)
    local next_tr = nil
    if is_current and was_playing then
      local ok_next, tr = pcall(advance_next, false)
      if ok_next then next_tr = tr end
    end
    return ok_reply({ id = id, disliked = true, next = next_tr })
  elseif op == "radio" then
    local on = args.on
    if on == nil then on = not state.radio end
    state.radio = (on == true)
    return ok_reply(state.radio)
  elseif op == "repeat" then
    local on = args.on
    if on == nil then on = not state.is_repeat end
    state.is_repeat = (on == true)
    return ok_reply(state.is_repeat)
  elseif op == "search" then
    local items = api_search(trim(args.query), 20, args.type)
    return ok_reply({ items = arr(items) })
  elseif op == "library" then
    local pls = api_playlists()
    return ok_reply({ playlists = arr(pls), items = arr(pls) })
  elseif op == "playlist_tracks" or op == "playlist_items" then
    local owner, kind = parse_playlist_id(args.id)
    if not owner then error("Неверный id плейлиста") end
    local tracks = api_playlist_tracks(owner, kind)
    return ok_reply({ items = arr(tracks), tracks = arr(tracks) })
  elseif op == "queue_remove" or op == "unqueue" then
    local idx = tonumber(args.index)
    if idx and idx >= 0 and idx < #state.queue then
      table.remove(state.queue, math.floor(idx) + 1)
    end
    return ok_reply(build_snapshot())
  elseif op == "queue_clear" then
    state.queue = {}
    state.related = {}
    return ok_reply(build_snapshot())
  elseif op == "queue_play" then
    local idx = tonumber(args.index) or 0
    if idx >= 0 and idx < #state.queue then
      local tr = table.remove(state.queue, math.floor(idx) + 1)
      start_track(tr, 0)
      return ok_reply(tr)
    elseif #state.related > 0 then
      local r_idx = math.max(0, math.floor(idx) - #state.queue) + 1
      local tr = table.remove(state.related, r_idx)
      if tr then
        start_track(tr, 0)
        return ok_reply(tr)
      end
    end
    error("Трек в очереди не найден")
  elseif op == "account" then
    local info = account_status()
    return ok_reply({ signed_in = true, login = info.login, display_name = info.display_name, has_plus = info.has_plus })
  elseif op == "status" then
    return ok_reply(remote_state())
  else
    error("Операция не поддерживается: " .. op)
  end
end

function command(text)
  local act = parse_fast_command(text)
  if not act then return nil end
  if cfg.token == "" then
    return "Укажите OAuth-токен Яндекс Музыки в разделе «Подключения»."
  end
  if act.kind == "wave" then
    state.phase = "buffering"
    state.error = ""
    jarvis.timers.after(10, function()
      local ok, err = pcall(start_wave)
      if not ok then
        jarvis.log("Яндекс Музыка (быстрая команда): " .. tostring(err))
        halt(false)
        state.error = tostring(err)
      end
    end)
    return "Включаю Мою волну."
  elseif act.kind == "liked" then
    state.phase = "buffering"
    state.error = ""
    jarvis.timers.after(10, function()
      local ok, err = pcall(play_liked, act.shuffle, false)
      if not ok then
        jarvis.log("Яндекс Музыка (быстрая команда): " .. tostring(err))
        halt(false)
        state.error = tostring(err)
      end
    end)
    return "Включаю твои любимые треки."
  elseif act.kind == "playlist" then
    state.phase = "buffering"
    state.error = ""
    local q = act.query
    jarvis.timers.after(10, function()
      local ok, err = pcall(play_playlist, q, act.shuffle, false)
      if not ok then
        jarvis.log("Яндекс Музыка (быстрая команда): " .. tostring(err))
        halt(false)
        state.error = tostring(err)
      end
    end)
    return "Включаю плейлист «" .. q .. "»."
  end
  return nil
end

function panel_action(req)
  req = type(req) == "table" and req or {}
  local action = trim(req.action)
  if action == "token-help" then
    return {
      message = "Откройте в браузере " .. AUTH_URL .. " , войдите в Яндекс и вставьте токен y0_... или всю итоговую ссылку в поле «OAuth-токен Яндекс Музыки».",
    }
  elseif action == "check" then
    local info = account_status()
    local who = (info.display_name ~= "" and info.display_name ~= info.login)
      and (info.display_name .. " (" .. info.login .. ")")
      or (info.login ~= "" and info.login or ("UID " .. tostring(info.uid)))
    if info.has_plus then
      return { message = "Яндекс Музыка подключена: " .. who .. ", подписка Плюс активна." }
    else
      return { message = "Вход выполнен: " .. who .. ", но подписка Яндекс Плюс не найдена (полные треки могут быть недоступны)." }
    end
  elseif action == "wave" then
    local tr = start_wave()
    local artist = tr.Author ~= "" and (tr.Author .. " — ") or ""
    return { message = "Включил Мою волну: " .. artist .. tr.Title }
  end
  error("Неизвестное действие карточки: " .. action)
end

return {
  init = init,
  configure = configure,
  stop = stop,
  music = music,
  volume = volume,
  command = command,
  panel_action = panel_action,
}
