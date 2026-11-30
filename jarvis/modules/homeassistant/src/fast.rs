use super::*;
use jarvis_home_common::parser::{
    CoverAction, HomeIntent, hex_to_rgb, is_cover_word, is_generic_light,
    parse_intent, room_matches, stems, subset_stems,
};

fn entity_room_hits(e: &Entity, room_query: &str, cfg_rooms: &[Room]) -> bool {
    if room_matches(e.name(), room_query) {
        return true;
    }
    let q_stems = stems(room_query);
    if subset_stems(&q_stems, &stems(e.name())) || subset_stems(&q_stems, &stems(&e.entity_id)) {
        return true;
    }
    for r in cfg_rooms {
        if commands::binding_mention(room_query, r) || room_matches(&r.name, room_query) {
            let r_stems = stems(&r.name);
            if subset_stems(&r_stems, &stems(e.name())) || r.vacuum == e.entity_id || r.entity == e.entity_id {
                return true;
            }
        }
    }
    false
}

fn pick_entities<'a>(
    entities: &'a [Entity],
    cfg_rooms: &[Room],
    target: &str,
    room: Option<&str>,
    everywhere: bool,
    speaker_room: &str,
    allowed_domains: &[&str],
) -> Vec<&'a Entity> {
    let candidates: Vec<&Entity> = entities
        .iter()
        .filter(|e| allowed_domains.contains(&e.domain()) && e.state != "unavailable")
        .collect();
    let generic_light = is_generic_light(target) || everywhere;
    let generic_cover = is_cover_word(target) && stems(target).len() <= 1;

    let mut filtered: Vec<&Entity> = if generic_light {
        candidates
            .into_iter()
            .filter(|e| {
                e.domain() == "light"
                    || (e.domain() == "switch"
                        && ["свет", "ламп", "люстр", "лент"]
                            .iter()
                            .any(|w| norm(e.name()).contains(w)))
            })
            .collect()
    } else if generic_cover {
        candidates
            .into_iter()
            .filter(|e| e.domain() == "cover" || e.name().to_lowercase().contains("штор"))
            .collect()
    } else {
        let q = stems(target);
        if q.is_empty() {
            vec![]
        } else {
            let mut exact = vec![];
            let mut partial = vec![];
            for e in candidates {
                let ns = stems(e.name());
                if ns == q {
                    exact.push(e);
                } else if subset_stems(&q, &ns) {
                    partial.push(e);
                }
            }
            if !exact.is_empty() { exact } else { partial }
        }
    };

    if let Some(r) = room {
        filtered.retain(|e| entity_room_hits(e, r, cfg_rooms));
        return filtered;
    }
    if !everywhere && !speaker_room.is_empty() && filtered.len() > 1 {
        let in_room: Vec<&Entity> = filtered
            .iter()
            .copied()
            .filter(|e| entity_room_hits(e, speaker_room, cfg_rooms))
            .collect();
        if !in_room.is_empty() {
            return in_room;
        }
    }
    filtered
}

fn answer_is_error(res: &str) -> bool {
    res.starts_with("Не ")
        || res.starts_with("Команда не")
        || res.starts_with("Устройство ")
        || res.starts_with("Такое ")
        || res.starts_with("Сценарий ")
}

async fn apply_batch(c: &Client, items: Vec<Value>) -> Value {
    if items.is_empty() {
        return json!({"handled": false, "answer": ""});
    }
    let mut failed = 0usize;
    let mut last_answer = String::new();
    for args in items {
        let res = c.control(args).await;
        if answer_is_error(&res) {
            failed += 1;
        }
        last_answer = res;
    }
    let ok = failed == 0;
    let answer = if ok {
        if last_answer.is_empty() { "Готово.".into() } else { last_answer }
    } else {
        last_answer
    };
    json!({"handled": true, "ok": ok, "silent": ok, "answer": answer})
}

impl Client {
    pub(crate) async fn fast(&self, text: &str, speaker_room: &str) -> Value {
        if !self.cfg.ready() {
            return json!({"handled": false, "answer": ""});
        }
        let Ok(entities) = self.catalog(false).await else {
            return json!({"handled": false, "answer": ""});
        };

        // Проверка прямого совпадения со сценой / скриптом (например "Я дома")
        let bare_text = bare(text);
        if let Some(scene) = entities.iter().find(|e| {
            matches!(e.domain(), "scene" | "script")
                && !norm(e.name()).is_empty()
                && norm(e.name()) == bare_text
        }) {
            let answer = self
                .control(json!({"entity_id": scene.entity_id, "action": "turn_on"}))
                .await;
            let ok = !answer_is_error(&answer);
            return json!({"handled": true, "ok": ok, "silent": ok, "answer": answer});
        }

        let Some(intent) = parse_intent(text) else {
            return json!({"handled": false, "answer": ""});
        };

        match intent {
            HomeIntent::Scene { name } => {
                let q = stems(&name);
                let hits: Vec<&Entity> = entities
                    .iter()
                    .filter(|e| {
                        matches!(e.domain(), "scene" | "script")
                            && (norm(e.name()) == norm(&name) || subset_stems(&q, &stems(e.name())))
                    })
                    .collect();
                if hits.len() != 1 {
                    return json!({"handled": false, "answer": ""});
                }
                let answer = self
                    .control(json!({"entity_id": hits[0].entity_id, "action": "turn_on"}))
                    .await;
                let ok = !answer_is_error(&answer);
                json!({"handled": true, "ok": ok, "silent": ok, "answer": answer})
            }
            HomeIntent::Power { on, target, room, everywhere } => {
                let picked = pick_entities(
                    &entities,
                    &self.cfg.rooms,
                    &target,
                    room.as_deref(),
                    everywhere,
                    speaker_room,
                    &["light", "switch", "fan", "climate", "input_boolean", "media_player"],
                );
                if picked.is_empty() {
                    return json!({"handled": false, "answer": ""});
                }
                let action = if on { "turn_on" } else { "turn_off" };
                let items = picked
                    .into_iter()
                    .map(|e| json!({"entity_id": e.entity_id, "action": action}))
                    .collect();
                apply_batch(self, items).await
            }
            HomeIntent::Brightness { pct, delta, target, room, everywhere } => {
                let picked = pick_entities(
                    &entities,
                    &self.cfg.rooms,
                    &target,
                    room.as_deref(),
                    everywhere,
                    speaker_room,
                    &["light"],
                );
                if picked.is_empty() {
                    return json!({"handled": false, "answer": ""});
                }
                let items = picked
                    .into_iter()
                    .map(|e| {
                        let p = pct.unwrap_or_else(|| {
                            let d = delta.unwrap_or(0) as i32;
                            if let Some(cur) = e.attributes["brightness"].as_f64() {
                                ((cur * 100.0 / 255.0).round() as i32 + d).clamp(5, 100) as u8
                            } else if d > 0 {
                                75
                            } else {
                                25
                            }
                        });
                        json!({"entity_id": e.entity_id, "action": "turn_on", "brightness_pct": p})
                    })
                    .collect();
                apply_batch(self, items).await
            }
            HomeIntent::Color { hex, temp_k, target, room, everywhere } => {
                let picked = pick_entities(
                    &entities,
                    &self.cfg.rooms,
                    &target,
                    room.as_deref(),
                    everywhere,
                    speaker_room,
                    &["light"],
                );
                if picked.is_empty() {
                    return json!({"handled": false, "answer": ""});
                }
                let items = picked
                    .into_iter()
                    .map(|e| {
                        let mut v = json!({"entity_id": e.entity_id, "action": "turn_on"});
                        if let Some((r, g, b)) = hex.and_then(hex_to_rgb) {
                            v["rgb_color"] = json!([r, g, b]);
                        }
                        if let Some(k) = temp_k {
                            v["color_temp_kelvin"] = json!(k);
                        }
                        v
                    })
                    .collect();
                apply_batch(self, items).await
            }
            HomeIntent::Cover { action, target, room, everywhere } => {
                let picked = pick_entities(
                    &entities,
                    &self.cfg.rooms,
                    &target,
                    room.as_deref(),
                    everywhere,
                    speaker_room,
                    &["cover"],
                );
                if picked.is_empty() {
                    return json!({"handled": false, "answer": ""});
                }
                let act = match action {
                    CoverAction::Open => "open_cover",
                    CoverAction::Close => "close_cover",
                    CoverAction::Stop => "stop_cover",
                };
                let items = picked
                    .into_iter()
                    .map(|e| json!({"entity_id": e.entity_id, "action": act}))
                    .collect();
                apply_batch(self, items).await
            }
            HomeIntent::ClimateTemp { temp_c, target, room } => {
                let picked = pick_entities(
                    &entities,
                    &self.cfg.rooms,
                    &target,
                    room.as_deref(),
                    false,
                    speaker_room,
                    &["climate"],
                );
                if picked.is_empty() {
                    return json!({"handled": false, "answer": ""});
                }
                let items = picked
                    .into_iter()
                    .map(|e| json!({"entity_id": e.entity_id, "action": "set_temperature", "temperature": temp_c}))
                    .collect();
                apply_batch(self, items).await
            }
            HomeIntent::Vacuum { action: _, room: _ } => {
                let has_vac = entities.iter().any(|e| e.domain() == "vacuum") || !self.cfg.rooms.is_empty();
                if !has_vac || !self.intent(text) {
                    return json!({"handled": false, "answer": ""});
                }
                let answer = self.vacuum_command(text).await;
                let ok = !answer_is_error(&answer);
                json!({"handled": true, "ok": ok, "silent": false, "answer": answer})
            }
            HomeIntent::Status { target, room } => {
                let picked = pick_entities(
                    &entities,
                    &self.cfg.rooms,
                    &target,
                    room.as_deref(),
                    false,
                    speaker_room,
                    &["sensor", "climate", "light", "switch", "cover", "fan", "vacuum"],
                );
                if picked.len() != 1 {
                    return json!({"handled": false, "answer": ""});
                }
                let answer = self
                    .control(json!({"entity_id": picked[0].entity_id, "action": "status"}))
                    .await;
                let ok = !answer_is_error(&answer);
                json!({"handled": true, "ok": ok, "silent": false, "answer": answer})
            }
        }
    }
}
