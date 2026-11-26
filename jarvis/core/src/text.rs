use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::json;

impl Engine {
    pub async fn text_turn(self: Arc<Self>, text: String, speak: bool) {
        let _ = self.text_turn_reply(text, speak, None).await;
    }

    pub async fn text_turn_reply(
        self: Arc<Self>,
        text: String,
        speak: bool,
        skip_plugin: Option<String>,
    ) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Пустой запрос".into());
        }
        let phrase = self.listener.phrase();
        let command = if phrase == crate::wake_profiles::DEFAULT_PHRASE {
            text.to_owned()
        } else {
            fastcmd::command_for_phrase(text, &phrase)
        };
        let command = command.as_str();
        if fastcmd::is_stop(command) {
            let e = self.clone();
            let all = !self.talking() && fastcmd::is_stop_all(command);
            let _ = tokio::task::spawn_blocking(move || {
                if all {
                    e.stop("написали стоп")
                } else {
                    e.end_chat("написали стоп")
                }
            })
            .await;
            self.journal.note("стоп", text, "");
            return Ok("Остановил.".into());
        }
        let s = self.store.get();
        let p = s.active_profile();
        let llm_engine = p.effective_llm_engine();
        let llm_model = p.effective_llm_model();
        let model = if !llm_model.is_empty() {
            llm_model
        } else if !llm_engine.is_empty() {
            llm_engine
        } else {
            &p.backend_model
        };
        let id = self.journal.new_turn("текст", model);
        self.journal.update(id, |t| {
            t.text = text.into();
            t.live = true;
        });
        let epoch = self.speech_epoch.load(Ordering::SeqCst);
        let work = async {
            if let Some(question) = fastcmd::clarification(command) {
                return Ok(question.into());
            }
            if s.profiles.len() > 1
                && let Some(target) = fastcmd::profile_switch_target(command)
            {
                return Ok(match self.tools.switch_profile(&target) {
                    Ok(answer) | Err(answer) => answer,
                });
            }
            if let Some(answer) = self.host.command_except(command, skip_plugin.as_deref()).await {
                return Ok(answer);
            }
            if let Some(answer) = self.music.control(&self.host, command).await {
                return Ok(answer);
            }
            if let Some(answer) = self.music.play_intent(&self.host, command).await {
                return Ok(answer);
            }
            if let Some(answer) = self.tools.ha_vacuum(command).await {
                return Ok(answer);
            }
            if let Some(answer) = self.tools.smartlife_fast(command).await {
                return Ok(answer);
            }
            if let Some(command) = fastcmd::alice_skill_for(command, s.use_home("yandexmusic")) {
                let answer = format!("Передал Алисе: {command}");
                tokio::task::spawn_blocking(move || alice::text(&command, false))
                    .await
                    .map_err(|e| e.to_string())??;
                return Ok(answer);
            }
            if let Some(answer) = self.tools.fast(command).await {
                return Ok(answer);
            }
            let (context, defs) = self.tools.prepare_except(skip_plugin.as_deref()).await;
            let instructions = format!(
                "{}{}{}\n{context}",
                self.instructions(&s, &p),
                rules::TEXT_RULES,
                rules::BACKEND_RULES
            );
            crate::llm::ask_with_pool(
                &self.host,
                &s,
                &p,
                &instructions,
                text,
                &self.tools,
                defs,
                Some(&self.gemini_pool),
            )
            .await
        };
        let result = tokio::select! {
            value = tokio::time::timeout(Duration::from_secs(90), work) => {
                value.unwrap_or_else(|_| Err("Запрос не завершился за 90 с".into()))
            }
            _ = async {
                loop {
                    let wait = self.speech_notify.notified();
                    if self.speech_epoch.load(Ordering::SeqCst) != epoch { break; }
                    wait.await;
                }
            } => Err("Запрос отменён".into()),
        };
        self.journal.update(id, |t| {
            t.live = false;
            match &result {
                Ok(answer) => t.answer = answer.clone(),
                Err(error) => t.error = error.clone(),
            }
        });
        self.journal.remember(id);
        if speak
            && self.speech_epoch.load(Ordering::SeqCst) == epoch
            && let Ok(answer) = &result
        {
            let e = self.clone();
            let text = answer.clone();
            let _ = tokio::task::spawn_blocking(move || e.say_text(&text)).await;
        }
        result
    }

    pub async fn transcribe_audio(
        &self,
        audio_b64: &str,
        format: &str,
        language: Option<&str>,
    ) -> Result<String, String> {
        let fmt = format.trim().to_ascii_lowercase();
        let fmt = if fmt.is_empty() { "ogg" } else { fmt.as_str() };
        let mime = match fmt {
            "ogg" => "audio/ogg",
            "wav" => "audio/wav",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "webm" => "audio/webm",
            _ => return Err("Неподдерживаемый формат аудио (нужны ogg, wav, mp3, m4a или webm)".into()),
        };
        let clean_b64 = audio_b64.trim();
        let raw = B64
            .decode(clean_b64)
            .map_err(|_| "Некорректные данные аудио base64".to_string())?;
        if raw.is_empty() || raw.len() > 4 * 1024 * 1024 {
            return Err("Размер голосового сообщения: от 1 байта до 4 МБ".into());
        }

        let s = self.store.get();
        let p = s.active_profile();
        let lang = language
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .or_else(|| (!s.language.trim().is_empty()).then_some(s.language.trim()));

        let classic_stt = p.effective_stt_engine();
        if classic_stt == "openai" && !s.openai_key.trim().is_empty() {
            return stt_cloud(&self.host, "openai", &s.openai_key, clean_b64, fmt, &p.stt_model, lang).await;
        }
        if classic_stt == "elevenlabs" && !s.elevenlabs_key.trim().is_empty() {
            return stt_cloud(&self.host, "elevenlabs", &s.elevenlabs_key, clean_b64, fmt, &p.stt_model, lang).await;
        }

        let gemini_keys = crate::gemini_pool::effective_keys(&s.gemini_keys, &s.gemini_key);
        if !gemini_keys.is_empty() && self.host.provider("gemini").is_ok() {
            match stt_gemini(
                &self.host,
                &self.gemini_pool,
                &s,
                &gemini_keys,
                clean_b64,
                mime,
                lang,
            )
            .await
            {
                Ok(text) => return Ok(text),
                Err(err) if s.openai_key.trim().is_empty() && s.elevenlabs_key.trim().is_empty() => {
                    return Err(err);
                }
                Err(err) => {
                    log::warn!("STT через Gemini не удался ({err}), пробую запасной провайдер");
                }
            }
        }

        if !s.openai_key.trim().is_empty() && self.host.provider("openai").is_ok() {
            return stt_cloud(&self.host, "openai", &s.openai_key, clean_b64, fmt, "", lang).await;
        }
        if !s.elevenlabs_key.trim().is_empty() && self.host.provider("elevenlabs").is_ok() {
            return stt_cloud(&self.host, "elevenlabs", &s.elevenlabs_key, clean_b64, fmt, "", lang).await;
        }
        if fmt == "wav" && !matches!(classic_stt, "" | "openai" | "elevenlabs") {
            let v = self
                .host
                .plugin_stt(
                    classic_stt,
                    json!({
                        "audio_b64": clean_b64,
                        "format": "wav",
                        "rate": 16000,
                        "model": p.stt_model,
                        "language": lang.unwrap_or("")
                    }),
                )
                .await?;
            let text = v.as_str().or_else(|| v["text"].as_str()).unwrap_or("").trim();
            if !text.is_empty() {
                return Ok(text.to_string());
            }
            return Err("Речь не распознана".into());
        }

        Err("Для расшифровки голосовых подключите Gemini, OpenAI или ElevenLabs в «Подключениях».".into())
    }
}

async fn stt_cloud(
    host: &crate::plugins::Host,
    id: &str,
    key: &str,
    audio_b64: &str,
    format: &str,
    configured_model: &str,
    language: Option<&str>,
) -> Result<String, String> {
    let model = if configured_model.trim().is_empty() {
        if id == "openai" { "gpt-4o-mini-transcribe" } else { "scribe_v2" }
    } else {
        configured_model.trim()
    };
    let response = host
        .provider(id)?
        .request(
            id,
            json!({
                "op": "stt",
                "key": key,
                "model": model,
                "format": format,
                "language": language.unwrap_or(""),
                "audio": audio_b64
            }),
            Duration::from_secs(45),
        )
        .await?;
    let text = response
        .as_str()
        .or_else(|| response["text"].as_str())
        .unwrap_or("")
        .trim();
    if text.is_empty() {
        Err("Речь не распознана".into())
    } else {
        Ok(text.to_string())
    }
}

async fn stt_gemini(
    host: &crate::plugins::Host,
    pool: &crate::gemini_pool::GeminiPool,
    s: &Settings,
    all_keys: &[String],
    audio_b64: &str,
    mime: &str,
    language: Option<&str>,
) -> Result<String, String> {
    let model = crate::llm::GEMINI_TEXT_MODEL;
    let prompt = match language {
        Some(lang) => format!(
            "Дословно расшифруй речь из этого аудио (подсказка языка: {lang}, но сохраняй язык оригинала). Верни ТОЛЬКО расшифрованный текст без кавычек и пояснений."
        ),
        None => "Дословно расшифруй речь из этого аудио. Верни ТОЛЬКО расшифрованный текст без кавычек и пояснений.".into(),
    };
    let body = json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "text": prompt },
                { "inlineData": { "mimeType": mime, "data": audio_b64 } }
            ]
        }]
    });
    let tz = jiff::tz::TimeZone::get(&s.timezone).unwrap_or(jiff::tz::TimeZone::UTC);
    let cands = pool.candidates(all_keys, &s.gemini_key, &[model.to_string()], crate::gemini_pool::now_unix());
    if cands.is_empty() {
        let f = pool.all_exhausted_failure(all_keys, &[model.to_string()], crate::gemini_pool::now_unix(), &tz);
        return Err(f.detail);
    }
    let provider = host.provider("gemini")?;
    for (i, cand) in cands.iter().enumerate() {
        match provider
            .request(
                "gemini",
                json!({"op": "text", "key": &cand.key, "model": model, "body": body}),
                Duration::from_secs(45),
            )
            .await
        {
            Ok(val) => {
                pool.record_success(&cand.key, model);
                let mut answer = String::new();
                if let Some(parts) = val["candidates"][0]["content"]["parts"].as_array() {
                    for part in parts {
                        if let Some(text) = part["text"].as_str().filter(|_| part["thought"] != true) {
                            answer.push_str(text);
                        }
                    }
                }
                let clean = answer.trim();
                return if clean.is_empty() {
                    Err("Речь не распознана".into())
                } else {
                    Ok(clean.to_string())
                };
            }
            Err(err) => {
                let failure = crate::voice_error::classify(
                    "gemini",
                    crate::voice_error::Stage::Connect,
                    &err,
                    None,
                    false,
                );
                if let Some(_) = pool.record_failure(
                    &cand.key,
                    cand.key_index,
                    model,
                    &failure,
                    crate::gemini_pool::now_unix(),
                    &tz,
                ) {
                    if i + 1 < cands.len() {
                        continue;
                    }
                    let final_f = pool.all_exhausted_failure(
                        all_keys,
                        &[model.to_string()],
                        crate::gemini_pool::now_unix(),
                        &tz,
                    );
                    return Err(final_f.detail);
                }
                return Err(err);
            }
        }
    }
    Err("Все ключи Gemini в лимите".into())
}
