# Мост Home Assistant → Джарвис (`/api/ha/*`)

Встроенный в ядро YaJarvis локальный HTTP-мост `/api/ha/*` позволяет Home Assistant управлять самой колонкой: озвучивать уведомления, задавать вопросы AI-ассистенту, менять громкость, управлять подсветкой, плеером, ночным режимом, таймерами и проигрывать заранее заготовленные фразы.

## Безопасность и доступ

- Все запросы к `/api/ha/*` защищены Bearer-токеном: `Authorization: Bearer <токен>`.
- Создайте токен в веб-панели колонки: **«Умный дом» → «Настройки» → «Мост»** (токен показывается один раз при создании/перевыпуске).
- Мост работает **только из локальной сети (`lan_only`)** и не требует заголовка браузерной сессии `X-Jarvis` при передаче валидного Bearer-токена.

---

## Доступные эндпоинты

| Метод и путь | Назначение | Основные параметры |
|---|---|---|
| `GET /api/ha/status` | Состояние колонки, модель, комната, фаза LED, громкость колонки/голоса, ночной режим, музыка | — |
| `POST /api/ha/announce` | Озвучить уведомление на колонке (с временной сменой громкости, звуком, LED, уважением ночного режима) | `text`, `volume` (`1–10`), `chime` / `sound`, `led_color`, `led_seconds`, `respect_night`, `rewrite_as_jarvis`, `force`, `wait` |
| `POST /api/ha/ask` | Отправить текстовый запрос AI-ассистенту Джарвиса (с опцией озвучки ответа) | Профиль, текст запроса, флаг озвучки |
| `POST /api/ha/action` | Управление колонкой: громкость, громкость голоса, mute, пауза/плеер, LED, таймеры, ночной режим, профиль | `action` (`volume`, `voice_volume`, `mute`, и др.), `level` / `delta` / `muted` |
| `GET/POST /api/ha/phrases`<br>`DELETE /api/ha/phrases/{id}`<br>`POST /api/ha/phrases/{id}/generate`<br>`POST /api/ha/phrases/{id}/play` | Заранее озвученные и кэшированные фразы для мгновенного воспроизведения | Настраиваются также в панели **«Умный дом» → «Настройки» → «Фразы»** |

---

## Управление двумя громкостями (`volume` и `voice_volume`)

Мост позволяет Home Assistant менять две разные громкости:

| Что | Действие моста | Диапазон | Где это в панели |
|---|---|---|---|
| **Громкость колонки** — общая, её слышно у Алисы, музыки и Джарвиса | `volume` | `0–10` | ползунок на главной |
| **Громкость голоса** — насколько голос Джарвиса громче или тише остального звука | `voice_volume` | `10–100 %` | «Ассистенты» → профиль → «Громкость голоса» |

`voice_volume` меняет ту же настройку, что и ползунок в панели. Если у активного ассистента задана своя громкость, меняется она, иначе общая. Ночной режим по-прежнему ограничивает громкость сверху. В ответе `/api/ha/status` поле `voice_volume_set` содержит заданное значение, а `voice_volume` — то, что слышно сейчас с учётом ночного режима.

Оба действия принимают либо `level` (точное значение), либо `delta` (шаг «громче/тише»):

```json
{"action": "volume", "level": 6}
{"action": "volume", "delta": -1}
{"action": "voice_volume", "level": 80}
{"action": "voice_volume", "delta": 10}
```

Фразы из `/api/ha/announce` с полем `volume` (`1–10`) на время произнесения ставят колонку на эту громкость, а затем автоматически возвращают прежнюю.

---

## Готовый пакет для Home Assistant (сенсор статуса и громкость)

Сохраните токен из **«Умный дом» → «Настройки» → «Мост»** в `secrets.yaml`:

```yaml
yajarvis_bridge_auth: "Bearer <токен>"
```

Пакет `packages/yajarvis_volume.yaml` (замените `192.168.x.x` на IP-адрес вашей колонки):

```yaml
rest:
  - resource: "http://192.168.x.x:8080/api/ha/status"
    scan_interval: 15
    headers:
      Authorization: !secret yajarvis_bridge_auth
    sensor:
      - name: "YaJarvis Status"
        unique_id: yajarvis_status_sensor
        value_template: "{{ value_json.phase | default('offline') }}"
        json_attributes:
          - volume
          - voice_volume
          - voice_volume_set
          - night_mode

rest_command:
  yajarvis_action:
    url: "http://192.168.x.x:8080/api/ha/action"
    method: POST
    content_type: "application/json"
    timeout: 15
    headers:
      Authorization: !secret yajarvis_bridge_auth
    payload: "{{ body | tojson }}"

template:
  - number:
      - name: "Джарвис: громкость колонки"
        unique_id: yajarvis_speaker_volume
        icon: mdi:speaker
        min: 0
        max: 10
        step: 1
        state: "{{ state_attr('sensor.yajarvis_status', 'volume') | int(0) }}"
        availability: "{{ (state_attr('sensor.yajarvis_status', 'volume') | int(-1)) >= 0 }}"
        set_value:
          - action: rest_command.yajarvis_action
            data:
              body:
                action: volume
                level: "{{ value | int }}"
          - action: homeassistant.update_entity
            target:
              entity_id: sensor.yajarvis_status
      - name: "Джарвис: громкость голоса"
        unique_id: yajarvis_voice_volume
        icon: mdi:account-voice
        unit_of_measurement: "%"
        min: 10
        max: 100
        step: 5
        state: "{{ state_attr('sensor.yajarvis_status', 'voice_volume_set') | int(0) }}"
        availability: "{{ state_attr('sensor.yajarvis_status', 'voice_volume_set') is not none }}"
        set_value:
          - action: rest_command.yajarvis_action
            data:
              body:
                action: voice_volume
                level: "{{ value | int }}"
          - action: homeassistant.update_entity
            target:
              entity_id: sensor.yajarvis_status

script:
  yajarvis_louder:
    alias: "Джарвис: громче"
    icon: mdi:volume-plus
    sequence:
      - action: rest_command.yajarvis_action
        data:
          body: { action: volume, delta: 1 }
  yajarvis_quieter:
    alias: "Джарвис: тише"
    icon: mdi:volume-minus
    sequence:
      - action: rest_command.yajarvis_action
        data:
          body: { action: volume, delta: -1 }
```

В Home Assistant появятся сущности вроде `number.dzharvis_gromkost_kolonki` и `number.dzharvis_gromkost_golosa` (точные ID зависят от языка HA, их видно в **Настройки → Сущности**). Их можно вывести на дашборд и использовать в автоматизациях через `number.set_value`.

Оригинал документа в репозитории: [`docs/HOME-ASSISTANT.md`](https://github.com/newfpv/YaJarvis/blob/main/docs/HOME-ASSISTANT.md).
