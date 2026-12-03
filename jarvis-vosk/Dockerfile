# Vosk для быстрых фраз YaJarvis: маленькая русская модель (~45 МБ, ~200 МБ памяти).
# Работает и как дополнение Home Assistant, и как обычный контейнер:
#   docker build -t jarvis-vosk https://github.com/newfpv/YaJarvis.git#main:jarvis-vosk
#   docker run -d --name jarvis-vosk --restart unless-stopped -p 2700:2700 jarvis-vosk
FROM python:3.11-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends curl unzip libatomic1 \
 && rm -rf /var/lib/apt/lists/* \
 && pip install --no-cache-dir vosk==0.3.45 websockets==12.0 \
 && curl -fsSL -o /tmp/m.zip https://alphacephei.com/vosk/models/vosk-model-small-ru-0.22.zip \
 && unzip -q /tmp/m.zip -d /tmp && mv /tmp/vosk-model-small-ru-0.22 /model && rm /tmp/m.zip
COPY server.py /server.py
EXPOSE 2700
CMD ["python", "-u", "/server.py"]
