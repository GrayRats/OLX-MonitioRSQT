//! Words of ad titles that tell a flat which is not an ordinary one. Never shown to the user.
use super::assess::Special;

/// Only the title counts: descriptions say "not by the day" and "the basement is dry" about ordinary flats.
pub fn special_of(title: &str) -> Option<Special> {
    let t = crate::text::fold(title);
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let starts = |p: &[&str]| words.iter().any(|w| p.iter().any(|x| w.starts_with(x)));
    let negated = |p: &str| words.windows(2).any(|w| (w[0] == "не" || w[0] == "без") && w[1].starts_with(p));
    // «комнату», but not «2 комнаты» and not «однокомнатную»
    let room = words.iter().enumerate().any(|(i, w)| matches!(*w, "комната" | "комнату") && (i == 0 || !words[i - 1].chars().all(|c| c.is_ascii_digit())));
    if (starts(&["подселен"]) && !negated("подселен")) || (room && !starts(&["квартир"])) {
        Some(Special::Share)
    } else if (starts(&["почасов"]) && !negated("почасов")) || t.contains("по часам") || t.contains("на час") {
        Some(Special::Hourly)
    } else if (starts(&["посуточн"]) && !negated("посуточн")) || t.contains("на сутки") {
        Some(Special::Daily)
    } else if starts(&["цокол", "подвал", "полуподвал"]) && !negated("цокол") && !negated("подвал") {
        Some(Special::Basement)
    } else {
        None
    }
}
