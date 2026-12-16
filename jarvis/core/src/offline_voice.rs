//! Локальные ответы: что считать вопросом о времени и что — выполненным действием.

pub fn asks_time(text: &str) -> bool {
    let n = crate::fastcmd::norm_text(text);
    let s = n
        .trim()
        .trim_start_matches("скажи ")
        .trim_end_matches(" пожалуйста");
    matches!(
        s,
        "время"
            | "который час"
            | "которой час"
            | "сколько время"
            | "сколько времени"
            | "сколько сейчас времени"
            | "сколько сейчас время"
            | "какое сейчас время"
            | "время сейчас"
            | "текущее время"
            | "назови время"
    )
}

// Do not substitute an acknowledgement for a question, error, remaining
// duration, or an alarm list. Match only successful local mutations.
pub fn confirmed_action(answer: &str) -> bool {
    let text = answer.trim().trim_end_matches('.');
    (text.starts_with("Хорошо, ") && text.ends_with("отсчёт пошёл"))
        || ["Поставил будильник на ", "Будильник поставлен на ", "Напомню ", "Отложил на ",
            "Продлил таймер на "].iter().any(|p| text.starts_with(p))
        || matches!(text, "Отменил таймер" | "Отменил будильник" | "Удалил напоминание" | "Запустил заново"
            | "Продолжаю отсчёт" | "Таймер на паузе" | "Выключил сигнал" | "Сигнал выключен")
}

#[cfg(test)]
#[test]
fn short_answers_do_not_replace_details() {
    assert!(confirmed_action("Хорошо, 5 минут, отсчёт пошёл."));
    assert!(confirmed_action("Поставил будильник на 18:23."));
    assert!(confirmed_action("Напомню через 5 минут в 18:30 — снять чайник."));
    assert!(confirmed_action("Таймер на паузе."));
    for text in ["Осталось 2 минуты.", "Сейчас 17:00.", "До будильника осталось 6 часов.",
                 "Уточните время будильника.", "Не удалось поставить таймер.", "Нет таймеров."] {
        assert!(!confirmed_action(text));
    }
}
