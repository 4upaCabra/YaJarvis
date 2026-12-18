//! Route a spoken room request before a provider can turn it into vacuum.start.
//! The plugin owns scripts, map IDs and device selection. Only send saved room names.
use crate::fastcmd;
use serde_json::{Value, json};

pub(super) fn starts_cleaning(a: &Value) -> bool {
    match a["action"].as_str().unwrap_or("").trim() {
        "clean_room" => true,
        "turn_on" | "start" => {
            a["entity_id"]
                .as_str()
                .is_some_and(|s| s.trim().starts_with("vacuum."))
                || a["domain"] == "vacuum"
        }
        "call_service" => a["service"]
            .as_str()
            .is_some_and(|s| s.trim() == "vacuum.start"),
        "batch" => a["actions"]
            .as_array()
            .is_some_and(|items| items.iter().any(starts_cleaning)),
        _ => false,
    }
}

fn mentions(words: &[&str], label: &str) -> bool {
    let name = fastcmd::norm_text(label);
    let parts: Vec<_> = name.split_whitespace().collect();
    fn stem(word: &str) -> &str {
        word.trim_end_matches(['а', 'я', 'у', 'ю', 'е', 'и', 'ы', 'о', 'ь', 'й'])
    }
    !parts.is_empty()
        && words.windows(parts.len()).any(|piece| {
            piece.iter().zip(&parts).all(|(&w, &p)| {
                w == p || (p.chars().count() >= 4 && !stem(p).is_empty() && stem(w) == stem(p))
            })
        })
}

pub(super) fn room_request(text: &str, config: &Value) -> Option<Result<Value, &'static str>> {
    let normalized = fastcmd::norm_text(text);
    if !normalized.contains("пылесос")
        && !normalized.contains("пылик")
        && !normalized.contains("уборку")
        && !normalized.contains("пропылесось")
    {
        return None;
    }
    let words: Vec<_> = normalized.split_whitespace().collect();
    let has = |needle: &[&str]| words.iter().any(|w| needle.contains(w));
    if words.len() > 18
        || !has(&["пылесос", "пылесоса", "пылик", "уборку", "пропылесось"])
        || !has(&[
            "включи",
            "запусти",
            "отправь",
            "пошли",
            "начни",
            "пропылесось",
        ])
        || has(&[
            "не",
            "нет",
            "без",
            "кроме",
            "если",
            "почему",
            "зачем",
            "как",
            "когда",
            "скажи",
            "передай",
            "напомни",
            "сообщение",
            "сообщи",
            "расскажи",
            "напиши",
            "объясни",
            "запомни",
            "сценарий",
            "телеграм",
            "колонку",
            "через",
            "завтра",
            "потом",
            "каждый",
            "вечером",
            "утром",
            "после",
            "базу",
            "зарядку",
            "паузу",
            "останови",
            "выключи",
            "верни",
            "свет",
            "музыку",
            "таймер",
        ])
        || words.iter().any(|w| w.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let mut names = Vec::new();
    for room in config["rooms"].as_array().into_iter().flatten() {
        let Some(name) = room["name"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        if (mentions(&words, name)
            || room["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|s| mentions(&words, s)))
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] if has(&["в", "во", "на", "пропылесось"]) => Some(Err(
            "Не нашёл эту комнату в настройках уборки Home Assistant. Уборку не запускал.",
        )),
        [] => None,
        [name] if !has(&["и", "или"]) => Some(Ok(json!({"action":"clean_room","room":name}))),
        _ if has(&["или"]) || names.len() != 1 + words.iter().filter(|&&w| w == "и").count() => {
            Some(Err("Уточни, какие комнаты убрать. Уборку не запускал."))
        }
        _ => Some(Ok(json!({"action":"clean_room","rooms":names}))),
    }
}

// Older plugins acknowledge HTTP delivery even when the robot stays docked.
pub(super) fn feedback(answer: String) -> String {
    if answer.contains("Жду подтверждения от пылесоса")
        || answer.contains("передана в Home Assistant") && !answer.contains("не подтверждено")
        || answer.starts_with("Пылесос получил команду уборки комнат")
    {
        "Home Assistant принял команду. Начало уборки не подтверждено.".into()
    } else {
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Value {
        json!({"rooms":[{"name":"Спальня","aliases":["Bedroom"],"vacuum":"vacuum.mijia_5","entity":"script.bedroom","room_ids":"4"},
            {"name":"Кухня","entity":"script.kitchen"}]})
    }

    #[test]
    fn spoken_destination_wins_over_unscoped_gemini_start() {
        assert!(starts_cleaning(
            &json!({"action":"start","entity_id":"vacuum.mijia_5"})
        ));
        assert!(starts_cleaning(
            &json!({"action":"batch","actions":[{"action":"call_service","service":"vacuum.start"}]})
        ));
        assert!(!starts_cleaning(
            &json!({"action":"start","entity_id":"timer.tea"})
        ));
        assert!(!starts_cleaning(
            &json!({"action":"stop","entity_id":"vacuum.mijia_5"})
        ));
        for phrase in [
            "Сервис. В спальне пылесос включи, пожалуйста.",
            "Джарвис. В спальню отправь пылесос, пожалуйста.",
            "Ну отправь мне пылесос в спальне работать",
            "Отправь пылесос в Bedroom",
            "Джарвис, пропылесось спальню",
        ] {
            assert_eq!(
                room_request(phrase, &config()),
                Some(Ok(json!({"action":"clean_room","room":"Спальня"}))),
                "{phrase}"
            );
        }
        assert_eq!(
            room_request("запусти уборку в спальне и на кухне", &config()),
            Some(Ok(
                json!({"action":"clean_room","rooms":["Спальня","Кухня"]})
            ))
        );
    }

    #[test]
    fn unknown_rooms_and_non_commands_never_become_local_starts() {
        for phrase in [
            "включи пылесос в гараже",
            "отправь пылесос в спальню и кабинет",
            "запусти уборку в спальне или кухне",
        ] {
            assert!(
                matches!(room_request(phrase, &config()), Some(Err(_))),
                "{phrase}"
            );
        }
        for phrase in [
            "Джарвис, не отправил его",
            "не включи пылесос в спальне",
            "отправь пылесос на базу",
            "запусти пылесос",
            "включи свет в спальне",
            "отправь сообщение на кухню включи пылесос в спальне",
            "выключи пылесос в спальне",
            "скажи как включи пылесос в спальне",
            "через час запусти пылесос в спальне",
            "включи пылесос в спальне в 8 утра",
        ] {
            assert!(room_request(phrase, &config()).is_none(), "{phrase}");
        }
        assert!(
            feedback("Команда для «Робот» передана в Home Assistant.".into())
                .contains("не подтверждено")
        );
        assert_eq!(
            feedback("Пылесос начал уборку.".into()),
            "Пылесос начал уборку."
        );
    }
}
