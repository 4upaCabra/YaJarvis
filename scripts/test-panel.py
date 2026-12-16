"""Offline panel smoke tests with synthetic data, no speaker or server required.

Build the panel first with npm run build:panel. Requires Python Playwright and
Chromium (python -m playwright install chromium) or pass --channel chrome.
"""

import os
import argparse
import base64
from pathlib import Path
from urllib.parse import urlparse

from playwright.sync_api import expect, sync_playwright


PANEL = Path(__file__).resolve().parents[1] / "build/ui/panel"
ORIGIN = "http://panel.test"
MIME = {".js": "text/javascript", ".css": "text/css", ".html": "text/html",
        ".woff2": "font/woff2", ".svg": "image/svg+xml"}


class Fixture:
    def __init__(self):
        profile = dict(id="demo", name="Джарвис", engine="gemini", volume=60,
                       color=2, led={}, voice="Puck", wake_words=[])
        self.settings = dict(onboarded=True, wake_enabled=True, led={"enabled": True},
                             modes={"clock": True, "brightness": 50}, city="Минск",
                             timezone="Europe/Minsk", native_timers=True, wake_training=True, night={})
        state = dict(
            version="demo", profiles=[profile, dict(profile,id="second",name="Атлас")], active="demo", settings=self.settings,
            speaker=dict(model="Станция Миди", volume=5, volume_pct=55, mic=True,
                         leds=True, display_animation=True, wake_model=True, music_lighting=True, led_patterns={}),
            standalone=dict(rnnt_available=True),
            plugins=dict(enabled=["yandex-music", "youtube", "gemini"]),
            youtube=dict(plugin=True, set=True), keys=dict(gemini=True), vless={},
            chatgpt={}, rooms=[], backend_models=[], live_models=[], tts_plugins=[],
            stt_plugins=[], llm_plugins=[], gemini_model_info=[], memory={}, prompts=[],
            sys={}, usage={}, training={}, services={}, security=[dict(id="adb", title="ADB", hint="Отладка по сети: прошивка и восстановление колонки.", open=True, managed=True), dict(id="ssh", title="SSH", hint="Терминал колонки для диагностики.", open=False, managed=True)],
        )
        self.group = dict(mode="off")
        self.posts = []
        self.timer_changes = []
        self.volume_changes = []
        track = dict(Title="Слишком длинное название для телефона " * 4,
                     Author="Очень длинное имя исполнителя " * 4, ID="123456", Duration=235)
        source = "yandex-music"
        self.music = dict(
            source=source, source_name="Яндекс Музыка", track=track,
            sources=[dict(id=source, name="Яндекс Музыка"), dict(id="youtube", name="YouTube")],
            playing=True, paused=False, dur=235, pos=32, radio=False, repeat=False, queue=2,
            can_like=True, liked_ids=[], history=[dict(track, ID="456", source=source)],
            next=[dict(track, ID=str(i)) for i in range(1, 5)],
        )
        self.routes = {
            "/api/state": state, "/api/music": self.music,
            "/api/journal": dict(mic=True, items=[], sys={}, active="demo", volume=5, volume_pct=55),
            "/api/plugins": dict(free_mb=812, installed=[dict(id=k, name=n, enabled=True, official=True, running=True,
                version="1", kind="lua", size=48000, icon=i, description=d,
                settings=[dict(key="city", label="Город", type="text", hint="Для прогноза по умолчанию")] if k == "weather" else [],
                values=dict(city="Москва") if k == "weather" else {})
                for k,n,i,d in [("weather","Погода","sun","Прогноз и погода сейчас"),("yandex-music","Яндекс Музыка","music","Треки, Моя волна и плейлисты"),
                    ("training","Обучение слова","mic","Своя фраза активации и дообучение")]]),
            "/api/plugins/catalog": dict(items=[
                dict(id=k, repo="newfpv/YaJarvis", name=n, description=d, category=c, official=o, stars=s, updated=u, author="newfpv" if o else "someone", version="1")
                for k,n,d,c,o,s,u in [
                    ("weather","Погода","Прогноз и погода сейчас","info",True,40,"2026-12-01"),
                    ("yandex-music","Яндекс Музыка","Треки, Моя волна и плейлисты","media",True,90,"2026-12-10"),
                    ("youtube","YouTube","Музыка и видео голосом","media",True,70,"2026-11-20"),
                    ("vpn","VPN","Свой VPN только для Джарвиса","system",True,55,"2026-12-12"),
                    ("todo","Список дел","Дела и напоминания голосом","productivity",False,12,"2026-10-02"),
                ]]),
            "/api/leds/lamp": dict(light_sensor=True, ambient=dict(lux=0, percent=0)),
            "/api/train/wake/profiles":dict(profiles=[dict(id="",phrase="Джарвис")],selected=""),
            "/api/train/wake/diagnostics":dict(music=2,reply=3,peaks=[],base=4),
            "/api/bluetooth": dict(powered=False, supported=True, name="Midi"),
            "/api/speaker/house":dict(name="Миди", linked=True, audio=dict(mode="off"), peers=[dict(id="mini", name="Маша", online=True)]),
            "/api/speaker/room": dict(eq=[0, -3, 0, 0, 0]),
            "/api/speaker/group": self.group, "/api/speaker/volume": dict(percent=65, volume=7),
            "/api/music/search": dict(items=[dict(track, ID="999", kind="playlist")]),
            "/api/music/library": dict(playlists=[dict(track, ID="1:23", Count="25")]),
            "/api/music/playlist/liked": dict(tracks=[track]),
            "/api/youtube/library": dict(liked=[], playlists=[]),
            "/api/gemini/agents": dict(agents=[dict(id="deep-research-pro-preview-12-2025", name="Deep Research", description="Глубокое исследование с поиском и отчётом")]),
            "/api/timers": dict(items=[], now=100, today="2026-12-14", next_hour="2026-12-14T11:00"),
            "/api/console/session": dict(id="demo-term", shell="/bin/sh", cwd="/data/opt/jarvisd", host="Yandex-Station-Midi"),
            "/api/console/input": dict(ok=True),
            "/api/console/resize": dict(ok=True),
            "/api/console/close": dict(ok=True),
        }

    def intercept(self, route):
        req = route.request
        url = urlparse(req.url)
        if url.hostname != "panel.test":
            return route.abort()
        path = url.path
        if not path.startswith("/api/"):
            file = (PANEL / path.lstrip("/")).resolve()
            if not file.is_relative_to(PANEL) or not file.is_file():
                file = PANEL / "index.html"
            return route.fulfill(path=file, content_type=MIME.get(file.suffix, "application/octet-stream"))
        if path == "/api/console/stream":
            banner = base64.b64encode(b"root@Yandex-Station-Midi:/data/opt/jarvisd# \r\n").decode("ascii")
            return route.fulfill(
                status=200,
                content_type="text/event-stream; charset=utf-8",
                body=f": open\n\nevent: data\ndata: {banner}\n\n",
            )
        if path == "/api/active" and req.method == "POST":
            self.routes["/api/state"]["active"] = self.routes["/api/journal"]["active"] = req.post_data_json["id"]
        if path.startswith("/api/timers") and req.method in {"POST", "PUT", "DELETE"}:
            body = req.post_data_json if req.post_data else {}
            self.timer_changes.append((req.method, path, body))
            items = self.routes["/api/timers"]["items"]
            if path == "/api/timers" and req.method == "POST":
                items.append(dict(body, enabled=True, id=body["kind"], remaining_s=body.get("seconds", 3600)))
            if path == "/api/timers/reminder":
                if req.method == "DELETE":
                    items[:] = [i for i in items if i["kind"] != "reminder"]
                elif req.method == "PUT":
                    next(i for i in items if i["kind"] == "reminder").update(body)
            if path == "/api/timers/timer":
                if req.method == "DELETE":
                    items[:] = [i for i in items if i["kind"] != "timer"]
                elif req.method == "PUT":
                    next(i for i in items if i["kind"] == "timer")["paused"] = body["action"] == "pause"
            if path == "/api/timers/alarm":
                if req.method == "DELETE":
                    items[:] = [i for i in items if i["kind"] != "alarm"]
                elif req.method == "PUT":
                    next(i for i in items if i["kind"] == "alarm").update(body)
        if req.method == "PUT" and path == "/api/settings":
            self.settings.update(req.post_data_json)
        if req.method == "POST":
            self.posts.append(path)
            if path == "/api/speaker/house" and req.post_data_json["op"] == "note_voice":
                self.routes[path]["note_voice"] = req.post_data_json["text"]
                return route.fulfill(json=self.routes[path])
            if path == "/api/speaker/volume":
                pct = req.post_data_json["percent"]
                self.volume_changes.append(pct)
                self.routes["/api/journal"]["volume_pct"] = pct
                return route.fulfill(json=dict(percent=pct,volume=round(pct/10)))
            if path == "/api/speaker/group":
                msg = req.post_data_json
                mode = msg["mode"]
                if mode == "lead":
                    self.group.update(mode=mode, side=msg["side"], peers=0, delay=0)
                elif mode == "off":
                    self.group.clear()
                    self.group.update(mode=mode)
                elif mode == "delay":
                    self.group.update(delay=msg["delay"])
                elif mode == "invite":
                    return route.fulfill(json=dict(self.group, code="0" * 32))
                elif mode == "follow":
                    if msg["invite"] != "192.168.10.2/" + "0" * 32:
                        return route.fulfill(status=400, json={"error": "Код не совпадает"})
                    self.group.update(mode=mode, host="192.168.10.2", peers=1, receiving=True)
        return route.fulfill(json=self.routes.get(path, {}))


def check(browser, width):
    fixture = Fixture()
    errors = []
    mobile = width <= 860
    page = browser.new_page(viewport=dict(width=width, height=800), has_touch=mobile,
                            is_mobile=mobile, service_workers="block")
    page.set_default_timeout(5000)
    page.set_default_navigation_timeout(20000)
    page.route("**/*", fixture.intercept)
    page.on("pageerror", lambda e: errors.append(str(e)))

    def layout():
        page.locator("#view h1").first.wait_for(state="attached")
        page.evaluate("document.fonts.ready")
        page.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
        assert not page.locator("main.enter").count(), "Route applied an entrance animation"
        assert "Internal Error" not in page.locator("main").inner_text(), page.url
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), (width, page.url)
        assert not errors, (page.url, errors)

    def visit(path):
        page.goto(ORIGIN + path)
        layout()

    def click(selector):
        page.locator(selector).first.click()
        layout()

    def check_volume():
        meter = page.locator("#np-vol .jelly").first
        meter.wait_for()
        assert meter.locator(".j-track").bounding_box()["height"] == 3, page.url
        assert meter.bounding_box()["height"] >= (44 if mobile else 32), page.url
        assert meter.locator(".j-thumb").evaluate("el => el.offsetWidth") <= 12, page.url

    visit("/")
    page.locator("#home-chat").wait_for()
    check_volume()
    if mobile:
        assert page.locator("#home-chat").bounding_box()["height"] >= 430
        assert page.locator("#kpis").bounding_box()["y"] > page.locator("#hlogs").bounding_box()["y"]
    for selector in ("#kpis", "#np", "#np-vol", "#hlogs", "#k-disk", ".add-timer", ".add-alarm", ".add-reminder"):
        page.locator(selector).first.wait_for()
    assert not page.locator("main .station").count()
    assert not page.locator(".shortcuts,#np-vol button,.agenda-head,.agenda .event").count()
    player = page.locator(".music-panel").bounding_box()
    agenda = page.locator(".agenda").bounding_box()
    assert player["y"] + player["height"] <= agenda["y"] and abs(player["x"]-agenda["x"]) <= 1
    assert page.locator(".agenda .create button").count() == 3
    page.locator(".agenda .none", has_text="Сейчас ничего нет").wait_for()
    assert page.locator(".agenda .agenda-h").is_visible()
    if os.environ.get("PANEL_SHOTS"):
        page.locator(".agenda").screenshot(path=os.path.join(os.environ["PANEL_SHOTS"], f"agenda-empty-{width}.png"))
    if mobile:
        slider = page.locator("#vol")
        slider.scroll_into_view_if_needed()
        box = slider.bounding_box()
        for level, dy in [(20, 4), (85, 40)]:
            page.touchscreen.tap(box["x"]+9+(box["width"]-18)*level/100, box["y"]+dy)
            page.locator(f'#vol-big:text-is("{level}%")').wait_for()
        assert fixture.volume_changes[-2:] == [20, 85]
    if not mobile:
        for w,h in [(1280,720), (1920,1080), (2560,1440), (width,800)]:
            page.set_viewport_size(dict(width=w, height=h))
            layout()
            assert page.evaluate("document.documentElement.scrollHeight <= innerHeight"), (w, h)
            for sel in ("#vol", "#np-toggle", ".add-timer", "#hlogs", "#k-disk", ".agenda"):
                assert page.locator(sel).evaluate("el => el.getBoundingClientRect().bottom <= innerHeight"), sel
    def open_editor(selector):
        click(selector)
        dialog = page.locator("dialog.schedule-dialog")
        dialog.wait_for()
        assert page.url == ORIGIN + "/"
        assert dialog.evaluate("d => d.matches(':modal') && getComputedStyle(d, '::backdrop').backdropFilter.includes('blur')")
        assert dialog.evaluate("d => d.scrollWidth <= d.clientWidth + 1")

    def submit_editor():
        click('dialog.schedule-dialog button[type=submit]')
        page.locator("dialog.schedule-dialog").wait_for(state="detached")

    open_editor(".add-reminder")
    assert page.locator("dialog.schedule-dialog button[type=submit]").is_disabled()
    page.locator("#note-subject").fill("Забрать заказ")
    submit_editor()
    assert fixture.timer_changes[-1] == ("POST", "/api/timers",
        dict(kind="reminder", in_minutes=15, label="Забрать заказ"))
    page.locator('.agenda:has-text("Забрать заказ")').wait_for()
    open_editor('.event[data-kind=reminder] .summary')
    page.locator("dialog input[type=date]").fill("2026-12-15")
    page.locator("dialog input[type=time]").fill("12:30")
    submit_editor()
    assert fixture.timer_changes[-1] == ("PUT", "/api/timers/reminder",
        dict(kind="reminder", date="2026-12-15", time="12:30", label="Забрать заказ"))
    open_editor(".add-timer")
    page.locator("#quick-timer").fill("0")
    assert page.locator("dialog.schedule-dialog button[type=submit]").is_disabled()
    page.locator("#quick-timer").fill("3")
    submit_editor()
    assert fixture.timer_changes[-1] == ("POST", "/api/timers", {"kind": "timer", "seconds": 180, "label": ""})
    click('[aria-label="Пауза таймера"]')
    click('[aria-label="Продолжить таймер"]')
    open_editor(".add-alarm")
    page.keyboard.press("Escape")
    page.locator("dialog.schedule-dialog").wait_for(state="detached")
    assert fixture.timer_changes[-1] == ("PUT", "/api/timers/timer", {"action": "resume"})
    open_editor(".add-alarm")
    page.locator("#quick-alarm").fill("07:42")
    click('dialog .days button:text-is("Пн")')
    submit_editor()
    assert fixture.timer_changes[-1] == ("POST", "/api/timers",
        dict(kind="alarm", time="07:42", repeat_days=[0], volume=7, label="", fade_in_s=61, dismiss_mode="both"))
    page.locator(".event b:text-is('07:42')").wait_for()
    assert page.locator(".agenda .event").count() == 3
    assert page.locator(".agenda .create button").count() == 3
    assert page.locator(".agenda").evaluate("a => a.scrollWidth <= a.clientWidth + 1")
    click('.event .sw .tr')
    assert fixture.timer_changes[-1] == ("PUT", "/api/timers/alarm", {"enabled": False})
    click('[aria-label="Отменить таймер"]')
    assert fixture.timer_changes[-1][:2] == ("DELETE", "/api/timers/timer")
    click('[aria-label="Удалить напоминание"]')
    assert fixture.timer_changes[-1][:2] == ("DELETE", "/api/timers/reminder")
    open_editor('.event[data-kind=alarm] .summary')
    click('dialog [aria-label="Удалить"]')
    submit_editor()
    assert fixture.timer_changes[-1][:2] == ("DELETE", "/api/timers/alarm")
    assert not page.locator(".agenda .event").count()
    assert page.locator("#hlogs").is_visible()
    if width >= 1280:
        for ident, label in [("second", "Атлас"), ("demo", "Джарвис")]:
            fixture.routes["/api/journal"].update(last_profile=ident)
            page.wait_for_function("label=>document.querySelector('.tg-who b')?.textContent===label", arg=label)
        fixture.routes["/api/journal"].pop("last_profile")
    if mobile:
        click(".chat-profile")
        click(".assistant-sheet .sheet-head button")
        click("#assistant-picker")
        page.wait_for_url("**/profiles/demo")
        click(".profile-picker")
        click('.choose:has-text("Атлас")')
        page.locator("dialog.assistant-sheet").wait_for(state="hidden")
        assert fixture.routes["/api/state"]["active"] == "second"
        click("#menu")
    assert not page.locator(".finder").count()
    page.keyboard.press("Control+k")
    field = page.locator("dialog[open] input[type=search]")
    field.fill("стерео")
    field.press("Enter")
    page.wait_for_url("**/speaker#house")
    page.locator('[data-section="house"]').wait_for()
    for query, section in [("отключить алису","alice"), ("акустика","audio")]:
        page.keyboard.press("Control+k")
        field.fill(query)
        field.press("Enter")
        page.wait_for_url("**/speaker#"+section)
        page.locator('[data-section="'+section+'"]').wait_for()
    page.locator("#room-band-0").wait_for()
    assert page.locator('[data-section="audio"] [id^=room-band-]').count() == 5
    assert not page.locator("main details").count()
    page.locator("#room-band-0").press("ArrowLeft")
    click('button:text-is("Отмена")')
    page.wait_for_function("() => document.querySelector('#room-band-0')?.getAttribute('aria-valuenow') === '0'")
    assert not page.locator("dialog[open]").count()
    assert "/api/speaker/room" not in fixture.posts
    assert "/api/speaker/group" not in fixture.posts
    click('#room-measure')
    assert "room_eq" not in fixture.settings
    click('button:text-is("Применить")')
    page.locator('button:text-is("Отключить")').wait_for()
    assert fixture.settings["room_eq"] == [0, -3, 0, 0, 0]
    click('button:text-is("Отключить")')
    assert fixture.settings["room_eq"] == [0] * 5
    assert not page.locator("#room-delay, #invite-text, #room-lead").count()

    visit("/player")
    check_volume()
    player = page.locator(".player-current").bounding_box()
    tabs = page.locator(".dj-split" if not mobile else ".dj-mtabs").bounding_box()
    assert player["y"] + player["height"] <= tabs["y"] + 1, ("player above tabs", width)
    changes_before_drag = len(fixture.volume_changes)
    slider = page.locator("#np-vol .jelly").first.bounding_box()
    page.mouse.move(slider["x"] + 8, slider["y"] + 12)
    page.mouse.down()
    page.mouse.move(slider["x"] + slider["width"] * .65, slider["y"] + 12, steps=6)
    page.wait_for_timeout(120)
    assert len(fixture.volume_changes) > changes_before_drag, "Движение ползунка не отправило громкость"
    page.mouse.up()
    page.get_by_role("button", name="Очередь", exact=True).click()
    queue_titles = page.locator("#player-queue section > div:first-child")
    if queue_titles.count() > 1:
        a, b = [queue_titles.nth(i).bounding_box() for i in range(2)]
        assert b["x"] >= a["x"] + a["width"] - 1 or b["y"] - a["y"] - a["height"] >= 10, "Queue sections overlap"
    click("#player-queue li button[aria-label^=Включить]")
    if mobile:
        click(".dj-mtabs button:nth-child(3)")
    click('.dj-tree [data-tree-item="playlists"]')
    if mobile:
        click(".dj-mtabs button:nth-child(2)")
    else:
        click('.dj-tree button:has-text("Поиск музыки")')
    result_types = page.locator(".result-types").first
    picker_height = result_types.bounding_box()["height"]
    click('.sources button:has-text("YouTube")')
    assert abs(picker_height - result_types.bounding_box()["height"]) < 1
    if mobile:
        click(".dj-mtabs button:nth-child(2)")
    else:
        click('.dj-tree button:has-text("Поиск музыки")')
    fixture.routes["/api/speaker/house"]["audio"] = dict(mode="lead", side="both", peers=1, local_only=True)
    visit("/speaker")
    assert not page.locator("#view #np-vol").count()
    for section in ("audio", "wake", "system", "light", "modes", "bluetooth", "house", "alice"):
        panel = f'[data-section="{section}"]'
        click('.preferences a[href="/speaker#'+section+'"]')
        assert page.locator(".settings-frame.overlay").count() == int(not mobile)
        page.locator(panel).wait_for()
        assert not page.locator("main details, main summary").count()
        assert page.locator(".device-body").count() == 1
        assert page.locator("#view").evaluate("v=>v.scrollWidth<=v.clientWidth+1"), (section,width)
        if section == "system":
            language = page.locator("select#speaker-language")
            assert language.locator("option").all_text_contents() == [
                "Русский", "English", "Українська", "Определять самому"]
            for code in ("en", "uk", "", "ru"):
                with page.expect_request(lambda r: r.url.endswith("/api/settings") and r.method == "PUT") as change:
                    language.select_option(value=code)
                assert change.value.post_data_json["language"] == code
                page.wait_for_function("v => document.querySelector('#speaker-language')?.value === v", arg=code)
        if section == "bluetooth":
            assert page.locator("#bt-title").bounding_box()["height"] < 100
            page.locator("#bt-name").wait_for()
        if section == "audio":
            assert page.locator("[id^=eq-]").count() == 3
        assert page.locator(panel).evaluate("""e => [e,...e.querySelectorAll('.sec,.card,.fold')].every(node=>{
            const s=getComputedStyle(node);
            return !node.getClientRects().length || (parseFloat(s.borderRadius)===0 && s.boxShadow==='none'
                && s.backgroundImage==='none' && s.backgroundColor==='rgba(0, 0, 0, 0)');
        })"""), ("settings should be flat", section, width)
        if section=="light":
            page.get_by_text("0 лк · минимальная яркость").wait_for()
            slider = page.locator("#clock-bright")
            assert not slider.count()
            toggle = page.locator("#led-auto-brightness")
            assert toggle.is_checked()
            toggle.click(force=True)
            slider.wait_for()
            toggle.click(force=True)
            slider.wait_for(state="detached")
            # Voice or the other client changes the lamp while the lighting page is open.
            fixture.routes["/api/leds/lamp"].update(lamp="night", ambient=dict(lux=151, percent=100))
            page.locator('[data-section=light] select option:checked:text-is("Ночник")').wait_for(state="attached")
            page.get_by_text("151 лк · яркость 100%").wait_for()
        if section=="house":
            page.locator("#house-peer").wait_for()
            voice = page.get_by_label("Озвучка сообщений",exact=True)
            assert voice.input_value() == "auto"
            for mode in ("sender", "auto"):
                with page.expect_request(lambda r: r.url.endswith("/api/speaker/house") and r.method=="POST") as change:
                    voice.select_option(mode)
                assert change.value.post_data_json["op"] == "note_voice"
                assert change.value.post_data_json["text"] == mode
                page.wait_for_function("(v) => document.querySelector('#house-note-voice')?.value === v", arg=mode)
            with page.expect_request(lambda r: r.url.endswith("/api/speaker/house") and r.method=="POST") as check_request:
                click('#house-check-audio')
            assert check_request.value.post_data_json["op"] == "check_audio"
            action = page.get_by_label("Действие",exact=True)
            assert action.locator("option").all_text_contents() == ["Сообщение", "Таймер", "Напоминание"]
            assert action.evaluate("e => e.offsetWidth <= e.parentElement.clientWidth + 1")
            action.select_option("timer")
            action.select_option("note")
            action.select_option("message")
            page.get_by_label("Текст",exact=True).fill("Иди кушать")
            click('button:text-is("Передать")')
            assert "/api/speaker/house" in fixture.posts
        if mobile:
            click(".pref-back")
            page.locator(".preferences").wait_for()
        layout()
    visit("/speaker#alarms")
    page.wait_for_url("**/#alarms")
    page.locator("dialog.schedule-sheet[open] [data-section=alarms] .schedule-tabs").wait_for()
    click('button:has-text("Добавить будильник")')
    page.locator("dialog[open] #alarm-new-time").wait_for()
    assert page.locator("#alarm-new-volume").input_value() == "7"
    assert page.get_by_label("Нарастание громкости",exact=True).input_value() == "61"
    page.keyboard.press("Escape")
    page.locator(".alarm-dialog").wait_for(state="detached")
    click('button:has-text("Таймеры")')
    click('.schedule-tabs button:has-text("Напоминания")')
    page.locator("#reminder-text").fill("Проверить почту")
    click("#reminder-submit")
    click('.reminder-item button:has-text("Изменить")')
    page.locator("#reminder-date").fill("2026-12-15")
    page.locator("#reminder-time").fill("08:45")
    click("#reminder-submit")
    page.locator('.reminder-item time:has-text("08:45")').wait_for()
    assert fixture.timer_changes[-1] == ("PUT", "/api/timers/reminder",
        dict(kind="reminder", date="2026-12-15", time="08:45", label="Проверить почту"))
    click('.reminder-item button:has-text("Удалить")')
    page.locator(".reminder-item").wait_for(state="detached")
    visit("/profiles/demo")
    assert not page.locator("#p-active").count()
    if mobile:
        click(".profile-picker")
        click('.choose:has-text("Джарвис")')
        page.locator("dialog.assistant-sheet").wait_for(state="hidden")
        assert fixture.routes["/api/state"]["active"] == "demo"
    for i in range(2, 4):
        click(f".profile-tabs button:nth-child({i})")
    for tab in ("characters", "connections", "plugins", "plugins/weather", "plugins/training", "security", "security#updates", "security#backup", "logs", "console", "memory", "charts", "home-assistant"):
        visit("/" + tab)
        page.locator("main h1").first.wait_for()
        assert not page.locator("main details, main summary").count(), (tab, width)
        if tab == "console":
            page.locator("main canvas").wait_for()
        if tab == "plugins/training":
            page.locator("#wake-pick").wait_for()
            page.locator("#wake-music").wait_for()
        if tab == "security#updates":
            page.get_by_role("heading", name="Версия Джарвиса").wait_for()
        if tab == "security#backup":
            page.get_by_role("heading", name="Резервная копия").wait_for()
        layout()
    fixture.music.update(track=None, playing=False, paused=False)
    visit("/")
    page.locator('main a[href="/player"]').first.wait_for()
    # Switch on the real client router. The persistent shell must stay mounted
    # and page content may never start at zero opacity.
    page.evaluate("""() => {
        window.panelRoot = document.querySelector('#app')
        window.blanks = 0
        const frame = () => {
            const view = document.querySelector('main')
            const title = view?.querySelector('h1')
            if (!view || !title || getComputedStyle(view).opacity === '0' ||
                getComputedStyle(title.closest('header') || title).opacity === '0') window.blanks++
            requestAnimationFrame(frame)
        }
        requestAnimationFrame(frame)
    }""")
    for route in (["speaker", "player", "home"] if mobile else ["player","home"]) * 2:
        if mobile:
            path = "/" if route == "home" else "/" + route
            click(f'.phone-dock a[href="{path}"]')
        else:
            click(f'#nav a[data-page="{route}"]')
        page.locator(f'main[data-route="{route}"] h1').first.wait_for()
        assert page.evaluate("window.panelRoot === document.querySelector('#app')")
    assert page.evaluate("window.blanks") == 0, "Blank frame during navigation"

    if not mobile:
        click("#nav .open-preferences")
        page.locator(".settings-frame.overlay").wait_for()
        assert page.locator(".overlay #view").evaluate("n => getComputedStyle(n).scrollbarWidth === 'none'")
        prefs = page.locator(".overlay .preferences")
        assert prefs.evaluate("n => getComputedStyle(n).scrollbarWidth === 'none'")
        # Both columns scroll without a thumb. Only a separate pinned page shows one.
        for column in (prefs, page.locator(".overlay #view")):
            if column.evaluate("n => n.scrollHeight > n.clientHeight"):
                column.evaluate("n => n.scrollTop = 0")
                column.hover()
                page.mouse.wheel(0, 90)
                page.wait_for_function("n => n.scrollTop > 0", arg=column.element_handle())
                page.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
                assert page.locator(".scroll-thumb.shown").count() == 0
        for dst in ("characters","memory","connections","plugins","speaker#light"):
            page.locator('.preferences a[href="/'+dst+'"]').click()
            page.wait_for_url("**/"+dst)
            assert page.locator("#view").evaluate("v=>v.scrollWidth<=v.clientWidth+1"), (dst,width)
            if dst == "plugins":
                row = page.locator(".cat-row + .cat-row").first
                row.wait_for()
                assert row.evaluate("r=>getComputedStyle(r).boxShadow==='none' && getComputedStyle(r).borderRadius==='0px'")
        page.keyboard.press("Escape")
        page.wait_for_url(ORIGIN+"/")
        visit("/plugins?pin")
        page.locator("#view.pinned-page .cat-list").wait_for()
        rows = page.locator("#view.pinned-page .cat-list .cat-row")
        assert rows.count() >= 2
        icons = page.locator(".cat-ic.installed")
        expect(icons).to_have_count(3)
        assert rows.evaluate_all("rows=>rows.every(r=>!!r.querySelector('a.btn') === !!r.querySelector('.cat-ic.installed'))")
        assert icons.first.evaluate("n => getComputedStyle(n).color === 'rgb(255, 144, 68)'")
        assert page.locator(".cat-ic:not(.installed)").count() > 0
        row_xs = [rows.nth(i).bounding_box()["x"] for i in range(rows.count())]
        assert max(row_xs) - min(row_xs) <= 2, f"Pinned plugins must stay single-column: {row_xs}"
        assert page.locator("#view").evaluate("v=>v.scrollWidth<=v.clientWidth+1"), ("plugins?pin", width)
        visit("/speaker?pin#audio")
        page.locator('#view.pinned-page [data-section="audio"]').wait_for()
        expect(page.locator("#view.pinned-page > .ph")).to_be_hidden()
        assert page.locator("#view").evaluate("v=>v.scrollWidth<=v.clientWidth+1"), ("speaker?pin#audio", width)
        assert page.locator("#view").evaluate("""view => {
            const a = view.getBoundingClientRect(), b = view.querySelector('[data-section="audio"]').getBoundingClientRect();
            return Math.abs(a.x+a.width/2-b.x-b.width/2) < 12;
        }"""), ("pinned audio centering", width)
        pinned = page.locator("#view")
        assert pinned.evaluate("n => getComputedStyle(n).scrollbarWidth === 'none'")
        if pinned.evaluate("n=>n.scrollHeight>n.clientHeight"):
            pinned.hover()
            page.mouse.wheel(0, 90)
            thumb = page.locator(".scroll-thumb.shown")
            expect(thumb).to_have_count(1)
            assert abs(thumb.bounding_box()["x"] - pinned.bounding_box()["x"]) < 2
            expect(thumb).to_have_count(0, timeout=2200)
        visit("/logs?pin")
        page.locator('#view.pinned-page[data-route="logs"] h1').wait_for()
        assert page.locator("#view").evaluate("v=>v.scrollWidth<=v.clientWidth+1"), ("logs?pin", width)
        visit("/console?pin")
        page.locator('#view.pinned-page[data-route="console"] h1').wait_for()
        page.locator('#view.pinned-page[data-route="console"] canvas').wait_for()
        assert page.locator("#view").evaluate("v=>v.scrollWidth<=v.clientWidth+1"), ("console?pin", width)
        page.keyboard.press("Control+k")
        field = page.locator("dialog[open] input[type=search]")
        field.fill("консоль")
        field.press("Enter")
        page.wait_for_url("**/console")
        visit("/")
    # Other stations can lack the clock display, lighting and offline recognizer.
    fixture.routes["/api/state"]["speaker"].update(
        model="Станция без экрана", muted=True, display_animation=False,
        music_lighting=False, leds=False, led_patterns={})
    fixture.routes["/api/state"]["standalone"]["rnnt_available"] = False
    fixture.routes["/api/journal"].update(muted=True)
    fixture.music.update(playing=False, paused=False, track=None)
    visit("/")
    page.locator('.device-status:has-text("Микрофон выкл.")').wait_for()
    page.locator("#np-form").wait_for()
    check_volume()
    assert page.locator("#hlogs").is_visible()
    if width >= 1280:
        for ident, label in [("second", "Атлас"), ("demo", "Джарвис")]:
            fixture.routes["/api/journal"].update(last_profile=ident)
            page.wait_for_function("label=>document.querySelector('.tg-who b')?.textContent===label", arg=label)
        fixture.routes["/api/journal"].pop("last_profile")
    visit("/speaker#reminders")
    page.wait_for_url("**/#reminders")
    page.locator("dialog.schedule-sheet[open] #reminder-text").wait_for()
    page.keyboard.press("Escape")
    page.locator("dialog.schedule-sheet").wait_for(state="detached")
    visit("/speaker")
    click('.preferences a[href="/speaker#light"]')
    page.locator("[data-section=light]").wait_for()
    assert not page.locator('[data-section=light] h3:text-is("Экран"),[data-section=light] h3:text-is("Ночник")').count()
    if mobile: click(".pref-back")
    click('.preferences a[href="/speaker#system"]')
    assert not page.get_by_text("Распознавать команды на колонке", exact=True).count()
    page.close()
    print(f"Panel {width}px OK", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--channel", help="Playwright Chromium channel")
    parser.add_argument("widths", type=int, nargs="*", default=[320, 390, 1280])
    args = parser.parse_args()
    if not (PANEL / "index.html").is_file():
        parser.error("Build the panel first with npm run build:panel")
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel=args.channel)
        for width in args.widths:
            check(browser, width)
        browser.close()
