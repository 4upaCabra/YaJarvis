# Jarvis Vosk

Сервер распознавания для плагина «Быстрые фразы» YaJarvis. Колонка после «Джарвис» 10 секунд
отправляет сюда звук вместе со списком фраз из сценариев Home Assistant. Vosk со списком фраз
узнаёт «включи пылесос» ещё до конца фразы, и сценарий запускается без ожидания облака.

Модель: `vosk-model-small-ru-0.22` (~45 МБ). Память: ~200 МБ. Порт: 2700 (WebSocket, протокол vosk-server).

## Home Assistant OS / Supervised

1. Нажмите кнопку или добавьте репозиторий вручную:
   [![Добавить репозиторий](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2Fnewfpv%2FYaJarvis)
   («Настройки → Дополнения → Магазин дополнений → ⋮ → Репозитории» → `https://github.com/newfpv/YaJarvis`).
2. Установите «Jarvis Vosk» и нажмите «Запустить». Первая сборка занимает несколько минут.

## Docker (HA в контейнере, NAS, мини-ПК)

```sh
docker build -t jarvis-vosk https://github.com/newfpv/YaJarvis.git#main:jarvis-vosk
docker run -d --name jarvis-vosk --restart unless-stopped -p 2700:2700 jarvis-vosk
```

Джарвис найдёт сервер в домашней сети сам. Если не нашёл — укажите адрес в настройках плагина:
`ws://адрес-сервера:2700`.
