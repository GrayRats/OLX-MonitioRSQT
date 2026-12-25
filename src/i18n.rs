//! Tiny runtime localisation for the handful of strings Rust generates for the GUI
//! (status messages, cell labels). The QML side keeps its own dictionary; both follow
//! the same language code (`ru` default, `en`, `uk`, `pl`) stored in the `ui.lang` setting.
//!
//! An empty translation cell falls back to Russian, so a language can be filled in
//! incrementally without showing blanks (see docs/TESTING.md for the review note).
use std::sync::RwLock;

/// Language codes in dictionary order.
const LANGS: [&str; 4] = ["ru", "en", "uk", "pl"];

/// `(key, [ru, en, uk, pl])`
const MESSAGES: &[(&str, [&str; 4])] = &[
    // backend status messages
    ("chat.added", ["Чат добавлен", "Chat added", "", ""]),
    ("test.sent", ["Тестовое сообщение отправлено", "Test message sent", "", ""]),
    ("search.saved", ["Поиск №{0} сохранён", "Search №{0} saved", "", ""]),
    ("run.done", ["Проверка завершена, отправлено уведомлений: {0}", "Check finished, notifications sent: {0}", "", ""]),
    ("ai.enqueued", ["В очередь AI поставлено объявлений: {0}", "Listings queued for AI: {0}", "", ""]),
    ("export.bad", ["Некорректные параметры экспорта: {0}", "Invalid export parameters: {0}", "", ""]),
    ("export.done", ["Экспортировано объявлений: {0} → {1}", "Listings exported: {0} → {1}", "", ""]),
    ("export.failed", ["Экспорт не удался: {0}", "Export failed: {0}", "", ""]),
    // bulk operations
    ("bulk.done", ["Operación completada: {0}", "Done: {0}", "", ""]),
    ("bulk.partial", ["Listo: {0}; con errores: {1}", "Done: {0}; with errors: {1}", "", ""]),
    ("bulk.none", ["Sin cambios: {0} errores", "No changes: {0} errors", "", ""]),
    // listing status
    ("status.none", ["—", "—", "", ""]),
    ("status.watch", ["В наблюдация", "Watching", "", ""]),
    ("status.passed", ["Descartado", "Passed", "", ""]),
    ("status.sold", ["Венido", "Sold", "", ""]),
    // condition (state) labels
    ("state.new", ["Новый", "New", "", ""]),
    ("state.used", ["Б.У.", "Used", "", ""]),
    ("state.damaged", ["Повреждённый", "Damaged", "", ""]),
    ("state.refurbished", ["Восстановленный", "Refurbished", "", ""]),
    ("yes", ["Да", "Yes", "", ""]),
    ("no", ["Не", "No", "", ""]),
    ("unknown", ["Неизвестно", "Unknown", "", ""]),
    // verdict labels
    ("verdict.very_good", ["Очень выгодное", "Very good deal", "", ""]),
    ("verdict.good", ["Выгодное", "Good deal", "", ""]),
    ("verdict.interesting", ["Потенциально interesante", "Potentially interesting", "", ""]),
    ("verdict.neutral", ["Нейтральное", "Neutral", "", ""]),
    ("verdict.doubtful", ["Сомнительное", "Doubtful", "", ""]),
    ("verdict.high_risk", ["Высокий риск", "High risk", "", ""]),
];

static LANG: RwLock<&'static str> = RwLock::new("ru");

fn idx(lang: &str) -> usize {
    LANGS.iter().position(|l| *l == lang).unwrap_or(0)
}

/// Accepted language codes.
pub fn supported(lang: &str) -> bool {
    LANGS.contains(&lang)
}

pub fn set_lang(lang: &str) {
    if let Some(l) = LANGS.iter().find(|l| **l == lang) {
        *LANG.write().unwrap_or_else(|e| e.into_inner()) = l;
    }
}

pub fn lang() -> &'static str {
    *LANG.read().unwrap_or_else(|e| e.into_inner())
}

/// The raw four-language cell for `key`, falling back to Russian on empty cells.
fn cell(key: &str) -> [&'static str; 4] {
    let mut row = MESSAGES.iter().find(|m| m.0 == key).map(|m| m.1).unwrap_or(["", "", "", ""]);
    if row[0].is_empty() {
        row[0] = key;
    }
    for v in row.iter_mut() {
        if v.is_empty() {
            *v = row[0];
        }
    }
    row
}

/// Translate `key`; unknown keys are returned unchanged (the Russian source text).
pub fn t(key: &str) -> String {
    cell(key)[idx(lang())].to_string()
}

/// Like [`t`], replacing `{0}`, `{1}`, … with `args`.
pub fn t_fmt(key: &str, args: &[&str]) -> String {
    let mut s = t(key);
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), a);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translation_follows_the_language() {
        set_lang("ru");
        assert_eq!(t("chat.added"), "Чат добавлен");
        set_lang("en");
        assert_eq!(t("chat.added"), "Chat added");
        set_lang("uk"); // empty uk cell falls back to Russian
        assert_eq!(t("state.used"), "Б.У.");
        set_lang("ru");
        assert_eq!(t_fmt("search.saved", &["7"]), "Поиск №7 сохранён");
        assert_eq!(t("no.such.key"), "no.such.key");
        set_lang("zz"); // ignored
        assert_eq!(lang(), "ru");
    }
}