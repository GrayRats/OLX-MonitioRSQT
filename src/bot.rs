//! Telegram command interface. Only chats approved in the GUI may issue commands.
use crate::core::{Core, SearchInput};
use crate::olx::{valid_domain, Query, Sort};
use crate::telegram::{escape_html, Incoming};

const HELP: &str = "<b>OLX Radar</b>\n\
/add [домен] запрос | мин-макс | город,км — добавить отслеживание\n\
  пример: <code>/add pl iphone 12 | 100-500 | Warszawa,30</code>\n\
/list — ваши поиски\n/search [домен] запрос — разовый поиск\n\
/pause ID · /resume ID · /del ID\n/id — ID этого чата";

#[derive(Debug, PartialEq)]
pub struct AddSpec {
    pub domain: String,
    pub query: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub city: String,
    pub distance: Option<i64>,
}

/// `[domain] query | min-max | city,km` — every part after the query is optional.
pub fn parse_add(args: &str) -> Result<AddSpec, String> {
    let mut parts = args.split('|').map(str::trim);
    let first = parts.next().unwrap_or("");
    let (domain, query) = match first.split_once(' ') {
        Some((d, rest)) if valid_domain(&norm_domain(d)) => (norm_domain(d), rest.trim()),
        _ => ("olx.pl".to_string(), first),
    };
    if query.is_empty() {
        return Err("Укажите запрос: /add pl iphone 12 | 100-500 | Warszawa,30".into());
    }
    let (mut min, mut max, mut city, mut distance) = (None, None, String::new(), None);
    if let Some(range) = parts.next().filter(|r| !r.is_empty()) {
        let (a, b) = range.split_once('-').unwrap_or((range, ""));
        let num = |s: &str| -> Result<Option<f64>, String> {
            let s = s.trim();
            if s.is_empty() { Ok(None) } else { s.replace(',', ".").parse().map(Some).map_err(|_| format!("Неверная цена: {s}")) }
        };
        min = num(a)?;
        max = num(b)?;
    }
    if let Some(c) = parts.next().filter(|c| !c.is_empty()) {
        match c.rsplit_once(',') {
            Some((name, km)) if km.trim().parse::<i64>().is_ok() => {
                city = name.trim().into();
                distance = km.trim().parse().ok();
            }
            _ => city = c.into(),
        }
    }
    Ok(AddSpec { domain, query: query.into(), min, max, city, distance })
}

fn norm_domain(d: &str) -> String {
    let d = d.to_lowercase();
    if d.contains('.') { d } else { format!("olx.{d}") }
}

pub async fn handle(core: &Core, bot_id: i64, u: &Incoming) -> Option<String> {
    let text = u.text.trim();
    if !text.starts_with('/') {
        return None;
    }
    let (cmd, args) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let cmd = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
    let args = args.trim();

    if cmd == "/id" {
        return Some(format!("Chat ID: <code>{}</code>\nBot ID: <code>{bot_id}</code>", u.chat_id));
    }
    let target = match core.store.target(bot_id, u.chat_id) {
        Ok(t) => t,
        Err(e) => return Some(format!("Ошибка: {}", escape_html(&e.to_string()))),
    };
    let Some(target) = target.filter(|t| t.approved) else {
        // Unknown chat: register as pending (visible in the GUI) but never execute commands.
        if cmd == "/start" {
            let _ = core.store.add_target(bot_id, u.chat_id, &u.chat_title, false);
            core.notify_changed();
            return Some(format!("⏳ Чат <code>{}</code> ожидает подтверждения в приложении OLX Radar.", u.chat_id));
        }
        return None;
    };

    let reply = match cmd.as_str() {
        "/start" | "/help" => HELP.to_string(),
        "/add" => match parse_add(args) {
            Err(e) => escape_html(&e),
            Ok(a) => {
                let input = SearchInput {
                    domain: a.domain.clone(), query: a.query.clone(), min_price: a.min, max_price: a.max,
                    city: a.city, distance: a.distance, target_id: Some(target.id), notify_drops: true, ..Default::default()
                };
                match core.save_search(input).await {
                    Ok(id) => format!("✅ Поиск #{id} добавлен: <b>{}</b> ({}). Первый прогон молча запомнит текущие объявления.", escape_html(&a.query), a.domain),
                    Err(e) => format!("❌ {}", escape_html(&e.to_string())),
                }
            }
        },
        "/list" => {
            let mine: Vec<_> = core.store.searches().unwrap_or_default().into_iter().filter(|s| s.target_id == Some(target.id)).collect();
            if mine.is_empty() {
                "Поисков пока нет. /add".into()
            } else {
                mine.iter().map(|s| format!("{} <b>#{}</b> {} · {} ({} объявл.){}", if s.active { "▶️" } else { "⏸" }, s.id, escape_html(&s.query), s.domain, s.total_listings,
                    s.last_error.as_deref().map(|e| format!("\n   ⚠️ {}", escape_html(e))).unwrap_or_default())).collect::<Vec<_>>().join("\n")
            }
        }
        "/pause" | "/resume" | "/del" => match args.trim_start_matches('#').parse::<i64>() {
            Err(_) => format!("Использование: {cmd} ID"),
            Ok(id) => match core.store.search(id) {
                Ok(Some(s)) if s.target_id == Some(target.id) => {
                    let r = match cmd.as_str() {
                        "/pause" => core.store.set_search_active(id, false),
                        "/resume" => core.store.set_search_active(id, true),
                        _ => core.store.delete_search(id),
                    };
                    core.notify_changed();
                    match r { Ok(()) => format!("✅ Готово (#{id})"), Err(e) => format!("❌ {}", escape_html(&e.to_string())) }
                }
                _ => "Поиск не найден".into(),
            },
        },
        "/search" => match parse_add(args) {
            Err(e) => escape_html(&e),
            Ok(a) => {
                let q = Query { domain: a.domain, query: a.query, min_price: a.min, max_price: a.max, sort: Sort::Newest, ..Default::default() };
                match core.olx.search(&q, 0, 5).await {
                    Ok(v) if v.is_empty() => "Ничего не найдено".into(),
                    Ok(v) => v.iter().map(|l| format!("<a href=\"{}\">{}</a> — {}", escape_html(&l.url).replace('"', "&quot;"), escape_html(&l.title),
                        l.price.map(|p| format!("{p} {}", l.currency.clone().unwrap_or_default())).unwrap_or("—".into()))).collect::<Vec<_>>().join("\n"),
                    Err(e) => format!("❌ {}", escape_html(&e.to_string())),
                }
            }
        },
        _ => return None,
    };
    Some(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_and_minimal() {
        let a = parse_add("pl iphone 12 | 100-500 | Warszawa,30").unwrap();
        assert_eq!(a, AddSpec { domain: "olx.pl".into(), query: "iphone 12".into(), min: Some(100.0), max: Some(500.0), city: "Warszawa".into(), distance: Some(30) });
        let b = parse_add("iphone").unwrap();
        assert_eq!((b.domain.as_str(), b.query.as_str(), b.min), ("olx.pl", "iphone", None));
        let c = parse_add("ua велосипед | -2000").unwrap();
        assert_eq!((c.domain.as_str(), c.min, c.max), ("olx.ua", None, Some(2000.0)));
        assert!(parse_add("pl | 1-2").is_err() || parse_add("   ").is_err());
        assert!(parse_add("x | abc-2").is_err());
    }
}
