#!/usr/bin/env python3
"""Vosk для быстрых фраз Джарвиса. Протокол vosk-server: первый кадр
{"config": {"sample_rate": 16000, "phrase_list": [...]}}, дальше PCM16 mono,
в конце {"eof": 1}. К пользовательским фразам добавляем слова-дистракторы и
включаем SetWords(True), чтобы шум/другие команды не затягивались в фразу."""
import asyncio, json, os, re, concurrent.futures
import websockets
from vosk import Model, KaldiRecognizer, SetLogLevel

SetLogLevel(-1)
MODEL = Model(os.environ.get("VOSK_MODEL", "/model"))
POOL = concurrent.futures.ThreadPoolExecutor(int(os.environ.get("VOSK_THREADS", "4")))
MAX_SECONDS = 15

DISTRACTORS = [
    "включи", "выключи", "запусти", "останови", "открой", "закрой", "сделай", "поставь",
    "убери", "покажи", "расскажи", "скажи", "напомни", "разбуди", "найди", "добавь",
    "удали", "переключи", "проверь", "повтори", "увеличь", "уменьши", "прибавь", "убавь",
    "включи свет", "выключи свет", "весь свет", "свет", "лампа", "лампу", "лампочку",
    "люстра", "люстру", "подсветка", "подсветку", "торшер", "ленту", "розетка", "розетку",
    "выключатель", "кондиционер", "обогреватель", "вентилятор", "увлажнитель", "очиститель",
    "телевизор", "чайник", "шторы", "жалюзи", "замок", "дверь", "принтер", "компьютер",
    "ноутбук", "вайфай", "роутер", "датчик", "температура", "влажность", "пылесос",
    "в коридоре", "коридор", "в зале", "зал", "в гостиной", "гостиная", "на кухне", "кухня",
    "в спальне", "спальня", "в ванной", "ванная", "в туалете", "туалет", "на балконе",
    "в комнате", "дома", "везде", "в квартире",
    "музыку", "музыка", "песню", "трек", "радио", "ютуб", "клип", "плейлист",
    "тише", "громче", "громкость", "пауза", "стоп", "хватит", "дальше", "следующий",
    "предыдущий", "сначала", "таймер", "будильник", "напоминание", "погода", "время",
    "сколько", "какая", "какой", "какие", "что", "где", "когда", "как", "почему", "зачем",
    "привет", "спасибо", "пожалуйста", "да", "нет", "не надо", "отмена", "джарвис",
    "холоднее", "теплее", "ярче", "темнее", "красный", "синий", "зеленый", "белый",
    "сегодня", "завтра", "утром", "вечером", "ночью", "минут", "часов", "секунд",
]

_WORD_RE = re.compile(r"[^\w\s]+", re.UNICODE)
_LOGGED_OOV = set()


def _clean_phrase(s: str) -> str:
    cleaned = _WORD_RE.sub(" ", str(s).lower()).replace("_", " ")
    return " ".join(cleaned.split())


def _norm_phrase(s: str) -> str:
    return _clean_phrase(s).replace("ё", "е")


def _in_vocab(phrase: str) -> bool:
    words = phrase.split()
    return bool(words) and all(MODEL.vosk_model_find_word(w) >= 0 for w in words)


def _is_subphrase(cand_words, valid_words_list) -> bool:
    n = len(cand_words)
    if n == 0:
        return True
    for pw in valid_words_list:
        if n <= len(pw):
            for i in range(len(pw) - n + 1):
                if pw[i:i + n] == cand_words:
                    return True
    return False


_VALID_DISTRACTORS = [d for d in (_clean_phrase(x) for x in DISTRACTORS) if _in_vocab(d)]


def recognizer(cfg):
    rate = float(cfg.get("sample_rate", 16000))
    raw_phrases = cfg.get("phrase_list")
    if raw_phrases:
        valid = []
        valid_norms = set()
        seen = set()
        for raw in raw_phrases[:500]:
            phrase = _clean_phrase(raw)
            if not phrase or phrase in seen:
                continue
            if not _in_vocab(phrase):
                if phrase not in _LOGGED_OOV:
                    if len(_LOGGED_OOV) < 500:
                        _LOGGED_OOV.add(phrase)
                    print(f"skip oov phrase: {phrase}", flush=True)
                continue
            seen.add(phrase)
            valid.append(phrase)
            valid_norms.add(_norm_phrase(phrase))
        if not valid:
            return None, rate, True
        valid_words = [_norm_phrase(p).split() for p in valid]
        gram = list(valid)
        for d in _VALID_DISTRACTORS:
            d_norm = _norm_phrase(d)
            if d in seen or d_norm in valid_norms or _is_subphrase(d_norm.split(), valid_words):
                continue
            seen.add(d)
            gram.append(d)
        gram.append("[unk]")
        rec = KaldiRecognizer(MODEL, rate, json.dumps(gram, ensure_ascii=False))
        rec.SetWords(True)
        return rec, rate, False
    rec = KaldiRecognizer(MODEL, rate)
    rec.SetWords(True)
    return rec, rate, False


async def handle(ws):
    loop = asyncio.get_running_loop()
    rec, rate, noop, got = None, 16000.0, False, 0
    try:
        async for msg in ws:
            if isinstance(msg, str):
                data = json.loads(msg)
                if "config" in data:
                    rec, rate, noop = await loop.run_in_executor(POOL, recognizer, data["config"])
                    continue
                if data.get("eof"):
                    if noop:
                        await ws.send('{"text": ""}')
                        break
                    if rec is None:
                        break
                    res = await loop.run_in_executor(POOL, rec.FinalResult)
                    await ws.send(res)
                    break
                continue
            if noop:
                got += len(msg)
                if got > rate * 2 * MAX_SECONDS:
                    await ws.send('{"text": ""}')
                    break
                await ws.send('{"partial": ""}')
                continue
            if rec is None:
                rec, rate, noop = await loop.run_in_executor(POOL, recognizer, {})
            got += len(msg)
            if got > rate * 2 * MAX_SECONDS:
                await ws.send(await loop.run_in_executor(POOL, rec.FinalResult))
                break
            final = await loop.run_in_executor(POOL, rec.AcceptWaveform, msg)
            await ws.send(rec.Result() if final else rec.PartialResult())
    except websockets.exceptions.ConnectionClosed:
        pass


async def main():
    async with websockets.serve(handle, "0.0.0.0", int(os.environ.get("VOSK_PORT", "2700")), max_size=2**20):
        print("vosk ready", flush=True)
        await asyncio.Future()


asyncio.run(main())
