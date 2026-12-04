// Поиск по каталогу голосов Gemini 4 русскими словами: описания у Google на английском,
// поэтому русские слова переводим в английские синонимы, а пол, возраст и высоту — в фильтры.

const concepts = [
  [["жизнерад", "весел", "весёл", "бодр", "позитив", "радост", "оптимист"], ["energetic", "enthusiastic", "upbeat", "bright", "positive", "eager", "cheerful", "breezy"]],
  [["энерг", "активн", "драйв", "живчик"], ["energetic", "enthusiastic", "eager", "fast"]],
  [["спокой", "уравновеш"], ["calm", "relaxed", "unhurried", "soothing", "chill", "laid"]],
  [["расслаб", "лениво", "чил"], ["relaxed", "laid", "chill", "unhurried", "casual"]],
  [["тёпл", "тепл", "душевн", "уютн"], ["warm", "comforting", "intimate"]],
  [["дружел", "приветл", "добр", "открыт"], ["friendly", "approachable", "welcoming", "warm"]],
  [["уверен"], ["confident"]],
  [["чётк", "четк", "ясн", "внятн", "разборчив"], ["clear", "crisp", "precise", "articulate"]],
  [["проф", "делов", "официал"], ["professional", "polished", "official"]],
  [["глубок", "бархат", "сочн", "басовит", "бас"], ["deep", "velvety", "resonant", "rich"]],
  [["мягк", "нежн", "ласков"], ["soft", "gentle", "soothing", "velvety", "smooth"]],
  [["успокаива", "умиротвор", "медитат", "убаюк"], ["soothing", "calm", "comforting", "reassuring", "meditation"]],
  [["быстр", "бойк", "темпов"], ["fast"]],
  [["медлен", "неторопл", "размерен"], ["unhurried", "slow", "steady"]],
  [["серьёзн", "серьезн", "строг", "твёрд", "тверд"], ["serious", "authoritative", "firm", "objective", "direct"]],
  [["власт", "автори", "солидн"], ["authoritative", "confident", "resonant"]],
  [["остроум", "юмор", "смешн", "шутл", "игрив", "ирони"], ["witty", "humor", "playful"]],
  [["интим", "шёпот", "шепот", "придыхан"], ["intimate", "breathy"]],
  [["хрипл", "хрипот", "грубоват", "прокурен", "сиплый"], ["raspy", "gravelly", "husky", "textured"]],
  [["эмпат", "сочувств", "забот", "участлив", "понимающ"], ["empathic", "comforting", "reassuring"]],
  [["вдохнов", "воодушев", "мотивир", "подбадр"], ["encouraging", "enthusiastic", "inspiring"]],
  [["любопыт", "любознат"], ["curious"]],
  [["задумч", "философ", "вдумчив"], ["reflective", "calm"]],
  [["естеств", "живой", "натурал", "обычн"], ["natural", "conversational"]],
  [["разговорн", "простой", "непринуж"], ["conversational", "casual"]],
  [["лёгк", "легк", "воздуш"], ["light", "airy", "breezy"]],
  [["ярк", "красочн", "выразит"], ["bright", "colorful", "engaging"]],
  [["гладк", "плавн", "ровн"], ["smooth", "steady"]],
  [["полезн", "услужл", "помощн", "ассистент"], ["helpful", "assistant", "concierge"]],
  [["вежлив", "учтив"], ["polite", "professional"]],
  [["увлекат", "харизм", "интересн"], ["engaging", "charismatic"]],
  [["прохлад", "крут", "классн", "стильн"], ["cool"]],
  [["прям", "напорист"], ["direct", "firm"]],
  [["диктор", "новост", "радио"], ["news", "radio", "announcer", "host"]],
  [["рассказ", "сказ", "чтец", "аудиокниг"], ["storyteller", "storytelling", "narrator", "reader"]],
  [["подкаст"], ["podcast", "podcaster"]],
  [["ведущ"], ["host", "presenter"]],
  [["консьерж", "дворецк"], ["concierge"]],
  [["учител", "репетит", "преподав"], ["tutor", "teacher", "instructional"]],
];

const genderWords = [[["мужск", "мужчин", "парн", "парен", "дядь", "дед"], "male"], [["женск", "женщин", "девуш", "девоч", "тёт", "тет", "бабуш"], "female"]];
const pitchWords = [[["низк"], "low"], [["высок", "тонк", "звонк"], "high"]];
const ageWords = [[["молод", "юн", "молодёж", "молодеж"], "young"], [["пожил", "стар", "зрел", "дед", "бабуш"], "old"]];

export const ageRanges = [
  { id: "young", label: "до 30", min: 0, max: 29 },
  { id: "adult", label: "30–45", min: 30, max: 45 },
  { id: "middle", label: "46–60", min: 46, max: 60 },
  { id: "old", label: "старше 60", min: 61, max: 200 },
];

export const paces = [
  { id: "fast", label: "Быстрый", test: /fast/ },
  { id: "calm", label: "Неторопливый", test: /(unhurried|slow|laid-back|relaxed|chill|calm)/ },
];

export function voiceAge(item) {
  const match = /(\d{2})-year-old/.exec(item.description || "");
  return match ? Number(match[1]) : null;
}

const has = (word, stems) => stems.some((stem) => word.startsWith(stem));

// Разбирает запрос: что сделать фильтрами, что искать в описании, что из этого понятно.
export function parseQuery(query) {
  const words = String(query || "").toLowerCase().replace(/ё/g, "е").match(/[a-zа-я0-9]+/g) || [];
  const result = { gender: "", pitch: "", age: "", ageNumber: null, groups: [], understood: [] };
  for (const word of words) {
    const gender = genderWords.find(([stems]) => has(word, stems.map((s) => s.replace(/ё/g, "е"))));
    if (gender) { result.gender = gender[1]; result.understood.push(gender[1] === "male" ? "мужской" : "женский"); }
    const age = ageWords.find(([stems]) => has(word, stems.map((s) => s.replace(/ё/g, "е"))));
    if (age) { result.age = age[1]; result.understood.push(age[1] === "young" ? "молодой" : "постарше"); }
    if (gender || age) continue;
    if (/^\d{2}$/.test(word)) { result.ageNumber = Number(word); result.understood.push(`около ${word} лет`); continue; }
    if (/^(лет|года|год|голос\w*|с|и|а|в|на|не|очень|чтобы|как|типа|что|бы|для|по|немного|чуть|tone|voice)$/.test(word)) continue;
    const pitch = pitchWords.find(([stems]) => has(word, stems));
    if (pitch) { result.pitch = pitch[1]; result.understood.push(word); continue; }
    const concept = concepts.find(([stems]) => has(word, stems.map((s) => s.replace(/ё/g, "е"))));
    if (concept) { result.groups.push(concept[1]); result.understood.push(word); continue; }
    if (/^[a-z]+$/.test(word) && word.length > 1) { result.groups.push([word]); result.understood.push(word); }
  }
  return result;
}

function haystack(item) {
  return [item.id, item.name, item.persona, item.accent, item.description].join(" ").toLowerCase();
}

// Фильтрует и сортирует: сначала голоса, где совпало больше всего слов описания.
export function searchVoices(voices, query, filters) {
  const parsed = parseQuery(query);
  const gender = parsed.gender || filters.gender;
  const pitch = parsed.pitch || filters.pitch;
  const range = ageRanges.find((r) => r.id === (filters.age || ""));
  const scored = [];
  for (const item of voices) {
    if (filters.lang && item.lang !== filters.lang) continue;
    if (gender && item.gender !== gender) continue;
    if (pitch && item.pitch !== pitch) continue;
    const pace = paces.find((p) => p.id === filters.pace);
    if (pace && !pace.test.test((item.description || "").toLowerCase())) continue;
    const age = voiceAge(item);
    if (range && (age === null || age < range.min || age > range.max)) continue;
    if (parsed.age === "young" && (age === null || age >= 32)) continue;
    if (parsed.age === "old" && (age === null || age < 50)) continue;
    if (parsed.ageNumber && (age === null || Math.abs(age - parsed.ageNumber) > 5)) continue;
    let score = 0;
    if (parsed.groups.length) {
      const text = haystack(item);
      for (const terms of parsed.groups) {
        if (terms.some((term) => new RegExp("\\b" + term).test(text))) score++;
      }
      if (!score) continue;
    }
    scored.push([score, item]);
  }
  scored.sort((a, b) => b[0] - a[0]);
  return { items: scored.map(([, item]) => item), understood: parsed.understood };
}
