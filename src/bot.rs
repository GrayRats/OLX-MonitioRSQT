//! Telegram command interface. Only chats approved in the GUI may issue commands.
use crate::core::{Core, SearchInput};
use crate::listings::{fmt_price, ListingFilter, Row};
use crate::notify;
use crate::olx::profile::SourceKind;
use crate::olx::valid_domain;
use crate::store::Target;
use crate::telegram::{escape_html, Incoming};

/// The `/help` text in the interface language.
fn help() -> String {
    let t = crate::i18n::tr;
    format!(
        "<b>OLX Radar</b>\n/add [{}] {} | {} | {} | {} — {}\n  {}: <code>/add pl iphone 12 | 100-500 | Warszawa,30</code>\n/list — {}\n/search [{}] {} | {} | {} | {} — {}\n/pause ID · /resume ID · /del ID\n/favorites — {} · /fav <code>pl:123</code> — {}\n/top [N] — {}\n/ai <code>pl:123</code> — {}\n/price <code>pl:123</code> — {}\n/export [csv|xlsx] [all|rated|ai] — {}\n/id — {}\n<i>{}</i>",
        t("домен"), t("запрос"), t("мин-макс"), t("город,км"), t("категория"), t("добавить отслеживание"), t("пример"), t("ваши поиски"),
        t("домен"), t("запрос"), t("мин-макс"), t("город,км"), t("категория"), t("разовый поиск"), t("избранное"), t("добавить/убрать"), t("лучшие по AI-оценке"),
        t("AI-анализ объявления"), t("история цены"), t("файл с объявлениями"), t("ID этого чата"),
        t("ID объявления указан внизу каждого уведомления.")
    )
}

/// One thing the bot sends back.
#[derive(Debug, Clone)]
pub enum Out {
    Text(String),
    /// A message about a listing: text, buttons and (if the note has any) pictures.
    Listing { note: Box<notify::Note>, search_id: i64, expanded: bool },
    /// The same message changed in place.
    Edit { message: crate::telegram::Sent, note: Box<notify::Note>, search_id: i64, expanded: bool },
    Document { name: String, bytes: Vec<u8>, caption: String },
    /// Short pop-up answering an inline-button press.
    Toast { id: String, text: String },
}

#[derive(Debug, PartialEq)]
pub struct AddSpec {
    pub domain: String,
    pub query: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub city: String,
    pub distance: Option<i64>,
    pub category: String,
}

/// The only marketplace where a category can stand in for the query.
const CLASSIFIEDS: &str = "obyavleniya.kaspi.kz";

/// `[domain] query | min-max | city,km | category` — every part after the query is optional.
pub fn parse_add(args: &str) -> Result<AddSpec, String> {
    let mut parts = args.split('|').map(str::trim);
    let first = parts.next().unwrap_or("");
    // an explicitly named but blocked marketplace must be refused, not silently searched on olx.pl
    if let Some((d, _)) = first.split_once(' ')
        && let Some(why) = crate::olx::profile::unavailable_reason(&norm_domain(d))
    {
        return Err(why.to_string());
    }
    let (domain, query) = match first.split_once(' ') {
        Some((d, rest)) if valid_domain(&norm_domain(d)) => (norm_domain(d), rest.trim()),
        // the domain alone: the category says what to look for
        None if norm_domain(first) == CLASSIFIEDS => (CLASSIFIEDS.to_string(), ""),
        _ => ("olx.pl".to_string(), first),
    };
    let (mut min, mut max, mut city, mut distance) = (None, None, String::new(), None);
    if let Some(range) = parts.next().filter(|r| !r.is_empty()) {
        let (a, b) = range.split_once('-').unwrap_or((range, ""));
        let num = |s: &str| -> Result<Option<f64>, String> {
            let s = s.trim();
            if s.is_empty() { Ok(None) } else { s.replace(',', ".").parse().map(Some).map_err(|_| crate::i18n::trf("Неверная цена: {0}", &[&s])) }
        };
        min = num(a)?;
        max = num(b)?;
    }
    if let (Some(a), Some(b)) = (min, max)
        && a > b
    {
        return Err(crate::i18n::tr("Цена «от» больше цены «до»"));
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
    let category = parts.next().unwrap_or("").to_string();
    if parts.any(|p| !p.is_empty()) {
        return Err(crate::i18n::tr("Слишком много частей: запрос | мин-макс | город,км | категория"));
    }
    if query.is_empty() && !(domain == CLASSIFIEDS && !category.is_empty()) {
        return Err(crate::i18n::trf("Укажите запрос: /add pl iphone 12 | 100-500 | Warszawa,30", &[]));
    }
    Ok(AddSpec { domain, query: query.into(), min, max, city, distance, category })
}

/// What `/add` and `/search` ask for; parts the marketplace cannot apply are refused, not ignored.
async fn search_input(core: &Core, a: AddSpec) -> anyhow::Result<SearchInput> {
    if a.distance.is_some() && core.olx.kind_of(&a.domain) != SourceKind::Olx {
        anyhow::bail!("{}", crate::i18n::trf("{0}: поиск по радиусу не поддерживается, укажите только город", &[&a.domain]));
    }
    let mut filters = crate::filters::Filters::default();
    if !a.category.is_empty() {
        filters.categories.push(core.find_category(&a.domain, &a.category).await?);
    }
    Ok(SearchInput { domain: a.domain, query: a.query, min_price: a.min, max_price: a.max, city: a.city, distance: a.distance, filters, notify_drops: true, ..Default::default() })
}

fn norm_domain(d: &str) -> String {
    let d = d.to_lowercase();
    if d == "kaspi" { return "kaspi.kz".to_string(); }
    if d == "obyavleniya" { return CLASSIFIEDS.to_string(); }
    if d.contains('.') { d } else { format!("olx.{d}") }
}

/// Everything the bot answers to one incoming update (a command or a button press).
pub async fn handle(core: &Core, bot_id: i64, u: &Incoming) -> Vec<Out> {
    let target = core.store.target(bot_id, u.chat_id).ok().flatten().filter(|t| t.approved);
    if let Some(cb) = &u.callback {
        // buttons only work in approved chats and only on that chat's own listings
        let Some(t) = target else { return vec![Out::Toast { id: cb.id.clone(), text: crate::i18n::tr("Чат не подтверждён") }] };
        return handle_callback(core, &t, cb).await;
    }
    if let Some(t) = target {
        let text = u.text.trim();
        let (cmd, args) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let cmd = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
        if let Some(out) = extra_command(core, &t, &cmd, args.trim()).await {
            return out;
        }
    }
    handle_text(core, bot_id, u).await.map(Out::Text).into_iter().collect()
}

async fn handle_text(core: &Core, bot_id: i64, u: &Incoming) -> Option<String> {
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
        Err(e) => return Some(format!("{}: {}", crate::i18n::tr("Ошибка"), escape_html(&e.to_string()))),
    };
    let Some(target) = target.filter(|t| t.approved) else {
        // Unknown chat: register as pending (visible in the GUI) but never execute commands.
        if cmd == "/start" {
            let _ = core.store.add_target(bot_id, u.chat_id, &u.chat_title, false);
            core.notify_changed();
            return Some(crate::i18n::trf("⏳ Чат <code>{0}</code> ожидает подтверждения в приложении OLX Radar.", &[&u.chat_id]));
        }
        return None;
    };

    let reply = match cmd.as_str() {
        "/start" | "/help" => help(),
        "/add" => match parse_add(args) {
            Err(e) => escape_html(&e),
            Ok(a) => {
                let domain = a.domain.clone();
                let saved = async {
                    let input = SearchInput { target_id: Some(target.id), ..search_input(core, a).await? };
                    let id = core.save_search(input).await?;
                    let name = core.store.search(id)?.map(|s| if s.query.is_empty() { s.name } else { s.query }).unwrap_or_default();
                    anyhow::Ok((id, name))
                }
                .await;
                match saved {
                    Ok((id, name)) => crate::i18n::trf("✅ Поиск #{0} добавлен: <b>{1}</b> ({2}). Первый прогон молча запомнит текущие объявления.", &[&id, &escape_html(&name), &domain]),
                    Err(e) => format!("❌ {}", escape_html(&e.to_string())),
                }
            }
        },
        "/list" => {
            let mine: Vec<_> = core.store.searches().unwrap_or_default().into_iter().filter(|s| s.target_id == Some(target.id)).collect();
            if mine.is_empty() {
                crate::i18n::tr("Поисков пока нет. /add")
            } else {
                mine.iter().map(|s| format!("{} <b>#{}</b> {} · {} ({} {}){}", if s.active { "▶️" } else { "⏸" }, s.id, escape_html(if s.query.is_empty() { &s.name } else { &s.query }), s.domain, s.total_listings, crate::i18n::tr("объявл."),
                    s.last_error.as_deref().map(|e| format!("\n   ⚠️ {}", escape_html(e))).unwrap_or_default())).collect::<Vec<_>>().join("\n")
            }
        }
        "/pause" | "/resume" | "/del" => match args.trim_start_matches('#').parse::<i64>() {
            Err(_) => crate::i18n::trf("Использование: {0} ID", &[&cmd]),
            Ok(id) => match core.store.search(id) {
                Ok(Some(s)) if s.target_id == Some(target.id) => {
                    let r = match cmd.as_str() {
                        "/pause" => core.store.set_search_active(id, false),
                        "/resume" => core.store.set_search_active(id, true),
                        _ => core.store.delete_search(id),
                    };
                    core.notify_changed();
                    match r { Ok(()) => crate::i18n::trf("✅ Готово (#{0})", &[&id]), Err(e) => format!("❌ {}", escape_html(&e.to_string())) }
                }
                _ => crate::i18n::tr("Поиск не найден"),
            },
        },
        "/search" => match parse_add(args) {
            Err(e) => escape_html(&e),
            Ok(a) => {
                let found = async {
                    let input = search_input(core, a).await?;
                    core.preview(input, 5).await
                }
                .await;
                match found {
                    Ok(v) if v.is_empty() => crate::i18n::tr("Ничего не найдено"),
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

// ------------------------------------------------------------------ commands that read listings

fn not_found() -> String {
    crate::i18n::tr("Объявление не найдено среди поисков этого чата.")
}

fn tail_line(r: &Row) -> String {
    let ai = r.ai.as_ref().map(|a| format!(" · 🤖 {}", a.score)).unwrap_or_default();
    format!("<a href=\"{}\">{}</a> — {}{}\n   <code>{}</code>", escape_html(&r.url).replace('"', "&quot;"), escape_html(&r.title), escape_html(&fmt_price(r.price, r.currency.as_deref())), ai, notify::short_ref(&r.domain, r.listing_id))
}

/// `pl:123`, `olx.pl:123` or a bare `123` → a listing of this chat's own searches.
fn resolve_ref(core: &Core, t: &Target, arg: &str) -> Result<Row, String> {
    let arg = arg.trim();
    if arg.is_empty() {
        return Err(crate::i18n::tr("Укажите объявление, например <code>/ai pl:1120601373</code> (ID внизу уведомления)."));
    }
    let scope = core.own_search_ids(t.id);
    let (domain, id) = match arg.rsplit_once(':') {
        Some((d, i)) => (Some(norm_domain(d.trim())), i.trim()),
        None => (None, arg),
    };
    let id: i64 = id.parse().map_err(|_| crate::i18n::tr("ID объявления — число, например <code>pl:1120601373</code>."))?;
    let domain = match domain {
        Some(d) => d,
        None => {
            let ds = core.store.domains_of_listing(id, &scope).map_err(|e| escape_html(&e.to_string()))?;
            match ds.len() {
                0 => return Err(not_found()),
                1 => ds[0].clone(),
                _ => return Err(crate::i18n::trf("Такой ID есть на нескольких площадках, укажите домен: {0}", &[&ds.iter().map(|d| format!("<code>{}</code>", notify::short_ref(d, id))).collect::<Vec<_>>().join(", ")])),
            }
        }
    };
    core.store.listing_in_scope(&domain, id, &scope).map_err(|e| escape_html(&e.to_string()))?.ok_or_else(not_found)
}

fn ai_ready(core: &Core) -> bool {
    let s = crate::ai::AiSettings::load(&core.store);
    s.enabled && s.is_ready()
}

/// Ask for an analysis, or show the stored one.
async fn ai_command(core: &Core, t: &Target, row: Row) -> Vec<Out> {
    if row.ai.is_some() {
        let note = Box::new(notify::Note { headline: format!("🤖 <b>{}</b>", crate::i18n::tr("AI-анализ")), ..notify::Note::from_row(&row, &[]) });
        return vec![Out::Listing { note, search_id: row.search_id, expanded: true }];
    }
    if !ai_ready(core) {
        return vec![Out::Text(crate::i18n::tr("AI выключен или не настроен: включите его на вкладке «AI-анализ» в приложении."))];
    }
    match core.store.ai_enqueue_for(&row.domain, row.listing_id, "manual", Some(t.id)) {
        Ok(_) => {
            core.ai.wake();
            core.notify_changed();
            vec![Out::Text(crate::i18n::tr("🤖 Поставил анализ в очередь, пришлю результат сюда."))]
        }
        Err(e) => vec![Out::Text(format!("❌ {}", escape_html(&e.to_string())))],
    }
}

async fn extra_command(core: &Core, t: &Target, cmd: &str, args: &str) -> Option<Vec<Out>> {
    let scope = core.own_search_ids(t.id);
    let text = |s: String| Some(vec![Out::Text(s)]);
    // An empty scope must never mean "no restriction": a chat without searches sees no listings at all.
    if scope.is_empty() && matches!(cmd, "/favorites" | "/top") {
        return text(crate::i18n::tr("У этого чата нет поисков, поэтому показывать нечего. Добавьте поиск командой /add."));
    }
    match cmd {
        "/favorites" => {
            let rows = core.store.query_listings_all(&ListingFilter { search_ids: scope.clone(), favorites_only: true, sort: "date".into(), desc: true, ..Default::default() }).unwrap_or_default();
            if rows.is_empty() {
                return text(crate::i18n::tr("В избранном пока пусто. Нажмите «⭐ В избранное» под уведомлением или отправьте <code>/fav pl:123</code>."));
            }
            let shown: Vec<String> = rows.iter().take(10).enumerate().map(|(i, r)| format!("{}. {}", i + 1, tail_line(r))).collect();
            let more = if rows.len() > 10 { format!("\n{}", crate::i18n::trf("… и ещё {0}", &[&(rows.len() - 10)])) } else { String::new() };
            text(format!("⭐ <b>{}</b> ({})\n{}{}", crate::i18n::tr("Избранное"), rows.len(), shown.join("\n"), more))
        }
        "/fav" => match resolve_ref(core, t, args) {
            Err(e) => text(e),
            Ok(r) => match core.store.fav_toggle(&r.domain, r.listing_id) {
                Ok(on) => {
                    core.notify_changed();
                    text(format!("{} {}", if on { format!("⭐ {}:", crate::i18n::tr("Добавлено в избранное")) } else { format!("{}:", crate::i18n::tr("Убрано из избранного")) }, escape_html(&r.title)))
                }
                Err(e) => text(format!("❌ {}", escape_html(&e.to_string()))),
            },
        },
        "/top" => {
            let n: usize = args.trim().parse::<usize>().unwrap_or(5).clamp(1, 10);
            let rows = core.store.query_listings_all(&ListingFilter { search_ids: scope.clone(), only_analyzed: true, sort: "ai".into(), desc: true, ..Default::default() }).unwrap_or_default();
            if rows.is_empty() {
                return text(crate::i18n::tr("Пока нет объявлений с AI-оценкой (AI выключен или анализ ещё не выполнен)."));
            }
            let lines: Vec<String> = rows.iter().take(n).enumerate().map(|(i, r)| format!("{}. {}", i + 1, tail_line(r))).collect();
            text(format!("🏆 <b>{}</b>\n{}", crate::i18n::tr("Лучшие по AI-оценке"), lines.join("\n")))
        }
        "/ai" => match resolve_ref(core, t, args) {
            Err(e) => text(e),
            Ok(r) => Some(ai_command(core, t, r).await),
        },
        "/price" => match resolve_ref(core, t, args) {
            Err(e) => text(e),
            Ok(r) => {
                let hist = core.store.price_history_of(r.search_id, r.listing_id).unwrap_or_default();
                let pts: Vec<(String, f64)> = hist.into_iter().filter_map(|(at, p)| Some((crate::listings::fmt_date(Some(&at)), p?))).collect();
                let cur = r.currency.as_deref();
                let head = format!("💹 <b>{}</b>\n<a href=\"{}\">{}</a>", crate::i18n::tr("История цены"), escape_html(&r.url).replace('"', "&quot;"), escape_html(&r.title));
                if pts.len() <= 1 {
                    return text(format!("{head}\n{}: <b>{}</b>", crate::i18n::tr("Цена не менялась"), escape_html(&fmt_price(r.price, cur))));
                }
                let (lo, hi) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), (_, p)| (lo.min(*p), hi.max(*p)));
                let lines: Vec<String> = pts.iter().rev().take(12).map(|(d, p)| format!("{d} — {}", escape_html(&fmt_price(Some(*p), cur)))).collect();
                text(format!("{head}\n{}\n{}", lines.join("\n"), crate::i18n::trf("Мин. {0} · макс. {1} · изменений: {2}", &[&escape_html(&fmt_price(Some(lo), cur)), &escape_html(&fmt_price(Some(hi), cur)), &(pts.len() - 1)])))
            }
        },
        "/export" => {
            let (mut fmt, mut mode) = (crate::export::Format::Xlsx, crate::export::Mode::All);
            for a in args.split_whitespace() {
                match a.to_lowercase().as_str() {
                    "csv" => fmt = crate::export::Format::Csv,
                    "xlsx" => fmt = crate::export::Format::Xlsx,
                    "all" => mode = crate::export::Mode::All,
                    "rated" => mode = crate::export::Mode::Rated,
                    "ai" => mode = crate::export::Mode::WithAi,
                    other => return text(crate::i18n::trf("Не понял «{0}». Использование: /export [csv|xlsx] [all|rated|ai]", &[&escape_html(other)])),
                }
            }
            if !core.export_allowed(t.id) {
                return text(crate::i18n::tr("Экспорт можно запрашивать не чаще раза в минуту."));
            }
            if scope.is_empty() {
                return text(crate::i18n::tr("У этого чата нет поисков, экспортировать нечего."));
            }
            let req = crate::export::Request {
                format: fmt,
                mode,
                columns: crate::export::all_columns().iter().map(|c| c.0.to_string()).collect(),
                delimiter: ";".into(),
                bom: true,
                selected: vec![],
            };
            let (store, scope2) = (core.store.clone(), scope.clone());
            let built = tokio::task::spawn_blocking(move || {
                let rows = crate::export::select(&store, &req, &ListingFilter::default(), &scope2)?;
                crate::export::render(&store, &req, &rows).map(|b| (rows.len(), b))
            })
            .await;
            match built {
                Ok(Ok((n, bytes))) => {
                    let ext = if fmt == crate::export::Format::Csv { "csv" } else { "xlsx" };
                    Some(vec![Out::Document { name: format!("olx-radar-{}.{ext}", chrono::Local::now().format("%Y-%m-%d")), bytes, caption: crate::i18n::trf("Экспорт: {0} объявл.", &[&n]) }])
                }
                Ok(Err(e)) => text(format!("❌ {}", escape_html(&e.to_string()))),
                Err(e) => text(format!("❌ {}", escape_html(&e.to_string()))),
            }
        }
        _ => None,
    }
}

/// Inline buttons under notifications.
async fn handle_callback(core: &Core, t: &Target, cb: &crate::telegram::Callback) -> Vec<Out> {
    let toast = |s: &str| vec![Out::Toast { id: cb.id.clone(), text: s.to_string() }];
    let Some((kind, domain, id)) = notify::parse_callback(&cb.data) else { return toast(&crate::i18n::tr("Неизвестная кнопка")) };
    let scope = core.own_search_ids(t.id);
    let Ok(Some(row)) = core.store.listing_in_scope(domain, id, &scope) else { return toast(&crate::i18n::tr("Объявление недоступно")) };
    match kind {
        "fav" => match core.store.fav_toggle(domain, id) {
            Ok(on) => {
                core.notify_changed();
                toast(&if on { format!("⭐ {}", crate::i18n::tr("Добавлено в избранное")) } else { crate::i18n::tr("Убрано из избранного") })
            }
            Err(_) => toast(&crate::i18n::tr("Ошибка")),
        },
        "show" | "hide" => {
            if kind == "show" && (row.ai.is_none() || !ai_ready(core)) {
                return toast(&crate::i18n::tr("AI-анализ недоступен"));
            }
            let headline = core.store.tg_messages_of(domain, id).unwrap_or_default().into_iter().find(|m| m.1 == t.chat_id && m.2.message_id == cb.message.message_id).map(|m| m.3).unwrap_or_default();
            let mut out = toast("");
            out.push(Out::Edit { message: cb.message, note: Box::new(notify::Note { headline, ..notify::Note::from_row(&row, &[]) }), search_id: row.search_id, expanded: kind == "show" });
            out
        }
        "ai" => {
            if !ai_ready(core) {
                return toast(&crate::i18n::tr("AI выключен или не настроен"));
            }
            // the result appears in the message itself, so a short pop-up is enough
            match core.store.ai_enqueue_for(&row.domain, row.listing_id, "button", Some(t.id)) {
                Ok(new) => {
                    core.ai.wake();
                    core.notify_changed();
                    toast(&format!("🤖 {}", if new { crate::i18n::tr("Анализирую, результат появится в этом сообщении") } else { crate::i18n::tr("Анализ уже выполняется") }))
                }
                Err(_) => toast(&crate::i18n::tr("Ошибка")),
            }
        }
        _ => toast(&crate::i18n::tr("Неизвестная кнопка")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_and_minimal() {
        let a = parse_add("pl iphone 12 | 100-500 | Warszawa,30").unwrap();
        assert_eq!(a, AddSpec { domain: "olx.pl".into(), query: "iphone 12".into(), min: Some(100.0), max: Some(500.0), city: "Warszawa".into(), distance: Some(30), category: String::new() });
        let b = parse_add("iphone").unwrap();
        assert_eq!((b.domain.as_str(), b.query.as_str(), b.min), ("olx.pl", "iphone", None));
        let c = parse_add("ua велосипед | -2000").unwrap();
        assert_eq!((c.domain.as_str(), c.min, c.max), ("olx.ua", None, Some(2000.0)));
        assert!(parse_add("pl | 1-2").is_err() || parse_add("   ").is_err());
        assert!(parse_add("x | abc-2").is_err());
        for line in ["by iphone", "olx.by iphone | 10-20", "BY телефон"] {
            let e = parse_add(line).unwrap_err();
            assert!(e.contains("недоступна") && e.contains("olx.by"), "{line}: {e}");
        }
        assert_eq!(parse_add("bystro rower").unwrap().domain, "olx.pl", "an ordinary first word that merely starts with «by» is a query");
        assert_eq!(parse_add("kaspi iphone 15 | 100000-400000 | Алматы").unwrap().domain, "kaspi.kz");
        assert_eq!(parse_add("kaspi.kz iphone 15").unwrap().domain, "kaspi.kz");
        assert_eq!(parse_add("kaspiano rower").unwrap().domain, "olx.pl");
    }

    // ------------------------------------------------------------ command behaviour (no network needed)
    use crate::olx::OlxClient;
    use crate::store::{Search, Store};
    use crate::telegram::Telegram;
    use std::sync::Arc;

    /// Chat 42 (target 1) owns search 1 with three olx.pl listings; chat 77 (target 2) is approved but owns nothing.
    fn world() -> Arc<Core> {
        let st = Store::memory().unwrap();
        st.upsert_bot(1, "b", None, "1:T").unwrap();
        let t1 = st.add_target(1, 42, "mine", true).unwrap();
        let _t2 = st.add_target(1, 77, "other", true).unwrap();
        st.add_target(1, 99, "stranger", false).unwrap();
        let sid = st.add_search(&Search { name: "rower".into(), domain: "olx.pl".into(), query: "rower".into(), sort: "newest".into(), interval_s: 300, active: true, target_id: Some(t1), ..Default::default() }).unwrap();
        {
            let c = st.c();
            for (id, title, price, created) in [(101, "Rower <górski>", 500.0, "2026-12-01T10:00:00+01:00"), (102, "Rower miejski", 900.0, "2026-12-03T10:00:00+01:00"), (103, "Rower BMX", 150.0, "2026-12-02T10:00:00+01:00")] {
                c.execute(
                    "INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,city,created,first_seen,notified,domain,state) VALUES(?1,?2,?3,'https://www.olx.pl/d/'||?2,?4,'PLN',?4,'Kraków',?5,?5,1,'olx.pl','used')",
                    rusqlite::params![sid, id, title, price, created],
                )
                .unwrap();
            }
            for (id, score, cost) in [(101, 92, "low"), (102, 40, "high")] {
                c.execute(
                    "INSERT INTO ai_analysis(domain,listing_id,score,verdict,summary,pros,risks,hidden_costs,cost_level,confidence,analyzed_at,model) VALUES('olx.pl',?1,?2,'x','Кратко','[\"Цена\"]','[\"Риск\"]','[]',?3,0.8,'2026-12-05T00:00:00Z','m')",
                    rusqlite::params![id, score, cost],
                )
                .unwrap();
            }
            c.execute("INSERT INTO price_history VALUES(?1,101,600.0,'2026-12-01T10:00:00+01:00')", [sid]).unwrap();
            c.execute("INSERT INTO price_history VALUES(?1,101,500.0,'2026-12-02T10:00:00+01:00')", [sid]).unwrap();
        }
        Core::new(st, OlxClient::new(None, None).unwrap(), Telegram::new(None).unwrap())
    }
    fn say(chat: i64, text: &str) -> Incoming {
        Incoming { update_id: 1, chat_id: chat, chat_title: String::new(), text: text.into(), callback: None }
    }
    fn press(chat: i64, data: &str) -> Incoming {
        Incoming { update_id: 1, chat_id: chat, chat_title: String::new(), text: String::new(), callback: Some(crate::telegram::Callback { id: "cb1".into(), data: data.into(), message: crate::telegram::Sent { message_id: 3, has_photo: false } }) }
    }
    fn text_of(out: &[Out]) -> String {
        out.iter().map(|o| match o {
            Out::Text(t) => t.clone(),
            Out::Listing { note, expanded, .. } | Out::Edit { note, expanded, .. } => note.html(&Default::default(), &[], *expanded, notify::MAX_TEXT),
            Out::Toast { text, .. } => format!("toast:{text}"),
            Out::Document { name, .. } => format!("doc:{name}"),
        }).collect::<Vec<_>>().join("\n")
    }

    #[tokio::test]
    async fn favorites_roundtrip_and_other_chats_cannot_touch_them() {
        let core = world();
        assert!(text_of(&handle(&core, 1, &say(42, "/favorites")).await).contains("пока пусто"));
        let t = text_of(&handle(&core, 1, &say(42, "/fav pl:101")).await);
        assert!(t.contains("Добавлено в избранное") && t.contains("&lt;górski&gt;"), "{t}");
        let t = text_of(&handle(&core, 1, &say(42, "/favorites")).await);
        assert!(t.contains("Избранное</b> (1)") && t.contains("pl:101") && t.contains("🤖 92"), "{t}");
        assert!(text_of(&handle(&core, 1, &say(42, "/fav 101")).await).contains("Убрано"), "bare id works while unambiguous");
        // chat 77 owns no searches: every lookup fails, nothing changes
        for cmd in ["/fav pl:101", "/ai pl:101", "/price pl:101"] {
            assert!(text_of(&handle(&core, 1, &say(77, cmd)).await).contains("не найдено"), "{cmd}");
        }
        assert!(!core.store.query_listings_all(&ListingFilter { favorites_only: true, ..Default::default() }).unwrap().iter().any(|r| r.listing_id == 101));
    }

    #[tokio::test]
    async fn unapproved_chats_get_nothing() {
        let core = world();
        let out = handle(&core, 1, &say(99, "/favorites")).await;
        assert!(out.is_empty(), "unapproved chat: silence ({})", text_of(&out));
        assert_eq!(text_of(&handle(&core, 1, &press(99, "fav:olx.pl:101")).await), "toast:Чат не подтверждён");
        assert_eq!(text_of(&handle(&core, 1, &press(77, "fav:olx.pl:101")).await), "toast:Объявление недоступно", "approved but not its listing");
        assert_eq!(text_of(&handle(&core, 1, &press(42, "evil:data")).await), "toast:Неизвестная кнопка");
    }

    #[tokio::test]
    async fn top_is_sorted_by_ai_and_limited() {
        let core = world();
        let t = text_of(&handle(&core, 1, &say(42, "/top")).await);
        assert!(t.find("🤖 92").unwrap() < t.find("🤖 40").unwrap(), "best first: {t}");
        assert!(!t.contains("Rower BMX"), "unanalysed listings are not ranked");
        assert!(text_of(&handle(&core, 1, &say(42, "/top 1")).await).matches("<code>").count() == 1);
        assert!(text_of(&handle(&core, 1, &say(77, "/top")).await).contains("нет поисков"), "a chat without searches must not see other chats' listings");
        core.store.fav_toggle("olx.pl", 101).unwrap();
        let t = text_of(&handle(&core, 1, &say(77, "/favorites")).await);
        assert!(t.contains("нет поисков") && !t.contains("górski"), "favourites of other chats stay private: {t}");
    }

    #[tokio::test]
    async fn price_history_and_unchanged_price() {
        let core = world();
        let t = text_of(&handle(&core, 1, &say(42, "/price pl:101")).await);
        assert!(t.contains("600") && t.contains("500") && t.contains("изменений: 1"), "{t}");
        let t = text_of(&handle(&core, 1, &say(42, "/price pl:102")).await);
        assert!(t.contains("Цена не менялась"), "{t}");
        assert!(text_of(&handle(&core, 1, &say(42, "/price")).await).contains("Укажите объявление"));
        assert!(text_of(&handle(&core, 1, &say(42, "/price abc")).await).contains("число"));
    }

    #[tokio::test]
    async fn ai_command_shows_stored_analysis_or_queues_one_for_the_asker() {
        let core = world();
        let out = handle(&core, 1, &say(42, "/ai pl:101")).await;
        assert!(matches!(out[0], Out::Listing { expanded: true, .. }));
        assert!(text_of(&out).contains("92/100"));
        // not analysed + AI off
        assert!(text_of(&handle(&core, 1, &say(42, "/ai pl:103")).await).contains("AI выключен"));
        // AI on: the job remembers who asked
        crate::ai::AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://x/v1".into(), model: "m".into(), ..Default::default() }.save(&core.store).unwrap();
        assert!(text_of(&handle(&core, 1, &say(42, "/ai pl:103")).await).contains("Поставил анализ в очередь"));
        let job = core.store.ai_claim_next().unwrap().unwrap();
        assert_eq!((job.listing_id, job.reason.as_str(), job.notify_target), (103, "manual", Some(1)));
        // the button on a notification forces a fresh analysis even when one exists
        let t = text_of(&handle(&core, 1, &press(42, "ai:olx.pl:101")).await);
        assert!(t.starts_with("toast:🤖 Анализирую"), "{t}");
        let job = core.store.ai_claim_next().unwrap().unwrap();
        assert_eq!((job.listing_id, job.reason.as_str(), job.notify_target), (101, "button", Some(1)));
        assert_eq!(text_of(&handle(&core, 1, &press(42, "ai:olx.pl:101")).await), "toast:🤖 Анализ уже выполняется");
        assert!(text_of(&handle(&core, 1, &press(42, "show:olx.pl:103")).await).contains("недоступен"), "nothing to show yet");
        assert_eq!(text_of(&handle(&core, 1, &press(77, "show:olx.pl:101")).await), "toast:Объявление недоступно", "another chat's listing");
    }

    #[tokio::test]
    async fn fav_button_toggles_and_answers() {
        let core = world();
        assert_eq!(text_of(&handle(&core, 1, &press(42, "fav:olx.pl:102")).await), "toast:⭐ Добавлено в избранное");
        assert!(core.store.listing_row("olx.pl", 102).unwrap().unwrap().favorite);
        assert_eq!(text_of(&handle(&core, 1, &press(42, "fav:olx.pl:102")).await), "toast:Убрано из избранного");
    }

    #[tokio::test]
    async fn export_sends_a_scoped_file_and_is_rate_limited() {
        let core = world();
        let out = handle(&core, 1, &say(42, "/export csv rated")).await;
        let Out::Document { name, bytes, caption } = &out[0] else { panic!("expected a document, got {}", text_of(&out)) };
        assert!(name.ends_with(".csv"));
        assert_eq!(caption, "Экспорт: 1 объявл.", "only AI ≥ 80");
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(text_of(&handle(&core, 1, &say(42, "/export")).await).contains("не чаще раза в минуту"));
        assert!(text_of(&handle(&core, 1, &say(77, "/export")).await).contains("нет поисков"), "a chat without searches exports nothing");
        assert!(text_of(&handle(&core, 1, &say(42, "/export weird")).await).contains("Не понял"));
        let x = handle(&core, 1, &say(77, "/export xlsx")).await;
        assert!(!matches!(x.first(), Some(Out::Document { .. })));
    }

    #[tokio::test]
    async fn old_commands_still_work_and_help_lists_the_new_ones() {
        let core = world();
        let h = text_of(&handle(&core, 1, &say(42, "/help")).await);
        for c in ["/favorites", "/top", "/ai", "/price", "/export", "/add", "/pause"] {
            assert!(h.contains(c), "help misses {c}");
        }
        assert!(text_of(&handle(&core, 1, &say(42, "/list")).await).contains("rower"));
        assert!(text_of(&handle(&core, 1, &say(42, "/id")).await).contains("42"));
        assert!(handle(&core, 1, &say(42, "just chatting")).await.is_empty());
    }

    #[test]
    fn category_is_the_fourth_part_and_may_replace_the_query_on_classifieds() {
        let a = parse_add("obyavleniya | | Алматы | Ноутбуки").unwrap();
        assert_eq!((a.domain.as_str(), a.query.as_str(), a.city.as_str(), a.category.as_str()), (CLASSIFIEDS, "", "Алматы", "Ноутбуки"));
        assert_eq!(parse_add("obyavleniya телефон").unwrap().domain, CLASSIFIEDS);
        assert_eq!(parse_add("pl iphone ||| Телефоны").unwrap().category, "Телефоны");
        assert!(parse_add("obyavleniya").is_err() && parse_add("pl iphone | 9-1").is_err() && parse_add("pl a ||| b | c").is_err());
    }

    #[tokio::test]
    async fn add_and_search_honour_city_and_category() {
        use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        Mock::given(path("/robots.txt")).respond_with(ResponseTemplate::new(200).set_body_string("")).mount(&srv).await;
        let page = r#"<script>window.__NUXT__=(function(){return {pinia:{search:{region:{key:"kz/alm/almaty"},listing:{adverts:[{id:1,title:"Ноутбук Acer",price:"5 ₸"}]},category:{breadcrumbs:["elektronika","noutbuki"]}}}}}());</script>"#;
        Mock::given(path("/almaty/elektronika/noutbuki/")).respond_with(ResponseTemplate::new(200).set_body_string(page)).expect(1).mount(&srv).await;
        let st = Store::memory().unwrap();
        st.upsert_bot(1, "b", None, "1:T").unwrap();
        st.add_target(1, 42, "mine", true).unwrap();
        let c = |id, name: &str, path: &str, depth| crate::olx::Category { id, parent_id: None, name: name.into(), path: path.into(), depth };
        st.replace_categories(CLASSIFIEDS, &[c(268, "Ноутбуки", "/elektronika/noutbuki", 2), c(269, "Сумки для ноутбуков", "/elektronika/sumki", 3), c(270, "Сумки", "/moda/sumki", 2)]).unwrap();
        let core = Core::new(st, OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());

        let t = text_of(&handle(&core, 1, &say(42, "/search obyavleniya || Алматы | ноутбуки")).await);
        assert!(t.contains("Ноутбук Acer"), "{t}");
        let t = text_of(&handle(&core, 1, &say(42, "/add obyavleniya || Алматы | ноутбуки")).await);
        assert!(t.contains("добавлен: <b>Ноутбуки</b>"), "{t}");
        let s = core.store.searches().unwrap().remove(0);
        assert_eq!((s.filters.categories[0].id, s.city_name.as_deref(), s.target_id.is_some()), (268, Some("Алматы"), true));

        assert_eq!(core.find_category(CLASSIFIEDS, "СУМКИ").await.unwrap().id, 270, "an exact name wins over a part of one");
        assert_eq!(core.find_category(CLASSIFIEDS, "для ноутбук").await.unwrap().id, 269);
        for (cmd, expect) in [
            ("/add obyavleniya || Алматы | сумк", "несколько категорий"),
            ("/add obyavleniya || Алматы | трактор", "не найдена"),
            ("/add obyavleniya ноутбук || Алматы,30", "радиусу"),
            ("/search kaspi ноутбук || Алматы,30", "радиусу"),
        ] {
            let t = text_of(&handle(&core, 1, &say(42, cmd)).await);
            assert!(t.contains(expect), "{cmd}: {t}");
        }
        assert_eq!(core.store.searches().unwrap().len(), 1);
    }

}
