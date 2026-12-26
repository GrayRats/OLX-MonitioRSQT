//! What the bot says: notification texts, AI reports, inline keyboards and the user's notification settings.
//! Pure functions (no network) so every text is unit-tested.
use crate::i18n::{tr, trf};
use crate::listings::{fmt_price, state_label, Ai, Row};
use crate::store::{Pending, Search, Store};
use crate::telegram::escape_html;
use crate::verdict::{cost_level_label, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const SETTINGS_KEY: &str = "tg.notify";
/// Telegram refuses messages over 4096 characters; stay well below.
const MAX_MESSAGE: usize = 3800;

/// Which events are sent to Telegram (global; per-search control stays "assign a chat or not").
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotifySettings {
    pub new_listing: bool,
    pub price_drop: bool,
    pub reappeared: bool,
    /// Follow-up message when an automatic analysis scores at least `good_min_score`.
    pub ai_good: bool,
    pub good_min_score: i64,
    /// Follow-up message for a score below `risk_below_score` or a "high" hidden-cost level.
    pub ai_risk: bool,
    pub risk_below_score: i64,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self { new_listing: true, price_drop: true, reappeared: true, ai_good: true, good_min_score: 80, ai_risk: true, risk_below_score: 20 }
    }
}

impl NotifySettings {
    pub fn load(store: &Store) -> Self {
        store.get_setting(SETTINGS_KEY).ok().flatten().and_then(|s| serde_json::from_str::<NotifySettings>(&s).ok()).unwrap_or_default().sanitized()
    }
    pub fn save(&self, store: &Store) -> anyhow::Result<()> {
        store.set_setting(SETTINGS_KEY, &serde_json::to_string(&self.clone().sanitized())?)
    }
    pub fn sanitized(mut self) -> Self {
        self.good_min_score = self.good_min_score.clamp(1, 100);
        self.risk_below_score = self.risk_below_score.clamp(0, 99);
        self
    }
    /// Should an event produced by the monitor be sent?
    pub fn allows(&self, p: &Pending) -> bool {
        match (p.old_price.is_some(), p.reappeared) {
            (true, _) => self.price_drop,
            (false, true) => self.reappeared,
            (false, false) => self.new_listing,
        }
    }
    /// Does an automatic analysis deserve a follow-up message? Returns the headline if so.
    pub fn ai_followup(&self, a: &Ai) -> Option<String> {
        if self.ai_good && a.score >= self.good_min_score {
            Some(format!("🔥 {}", tr("AI: выгодное предложение")))
        } else if self.ai_risk && (a.score < self.risk_below_score || a.cost_level == "high") {
            Some(format!("⚠️ {}", tr("AI: высокий риск")))
        } else {
            None
        }
    }
}

/// `• a` lines with item and length limits; each item is cut, then HTML-escaped.
pub fn bullets(items: &[String], max_items: usize, max_chars: usize) -> String {
    let non_empty: Vec<&str> = items.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if non_empty.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for item in non_empty.iter().take(max_items) {
        let chars: Vec<char> = item.chars().collect();
        let text = if chars.len() > max_chars { format!("{}…", chars[..max_chars].iter().collect::<String>()) } else { item.to_string() };
        lines.push(format!("• {}", escape_html(&text)));
    }
    let omitted = non_empty.len().saturating_sub(max_items);
    if omitted > 0 {
        lines.push(trf("… и ещё {0}", &[&omitted]));
    }
    lines.join("\n")
}

fn link(url: &str, title: &str) -> String {
    format!("<a href=\"{}\">{}</a>", escape_html(url).replace('"', "&quot;"), escape_html(title))
}

/// The AI part of a message: score, verdict, summary, pros, risks and hidden costs.
pub fn ai_block(a: &Ai) -> String {
    let mut t = format!("🤖 <b>{}/100</b> — {}", a.score, Verdict::from_score(a.score).label());
    if !a.summary.trim().is_empty() {
        t += &format!("\n<i>{}</i>", escape_html(&a.summary.chars().take(300).collect::<String>()));
    }
    if !a.pros.is_empty() {
        t += &format!("\n✅ <b>{}</b>\n{}", tr("Преимущества"), bullets(&a.pros, 3, 120));
    }
    if !a.risks.is_empty() {
        t += &format!("\n⚠️ <b>{}</b>\n{}", tr("Риски"), bullets(&a.risks, 3, 120));
    }
    t += &format!("\n💸 <b>{}</b>: {}", tr("Скрытые затраты"), cost_level_label(&a.cost_level).to_lowercase());
    if !a.hidden_costs.is_empty() {
        t += &format!("\n{}", bullets(&a.hidden_costs, 3, 120));
    }
    t += &format!("\n{}: {:.0}%", tr("Уверенность модели"), a.confidence * 100.0);
    t
}

fn clip(mut s: String) -> String {
    if s.chars().count() > MAX_MESSAGE {
        s = s.chars().take(MAX_MESSAGE).collect::<String>();
        // never leave a half-written tag/entity at the cut
        if let Some(i) = s.rfind(['<', '&'])
            && !s[i..].contains(['>', ';'])
        {
            s.truncate(i);
        }
        s += "…";
    }
    s
}

/// New listing, price drop or comeback — with the AI block when an analysis already exists.
pub fn listing_message(s: &Search, p: &Pending, ai: Option<&Ai>) -> String {
    let l = &p.listing;
    let cur = l.currency.as_deref();
    let price = escape_html(&fmt_price(l.price, cur));
    let head = match (p.old_price, p.reappeared) {
        (Some(old), re) => {
            let pct = l.price.filter(|_| old > 0.0).map(|n| format!(" ({:+.0}%)", (n - old) / old * 100.0)).unwrap_or_default();
            format!("{}📉 <b>{}</b>: {} → <b>{}</b>{}", if re { format!("♻️ {} · ", tr("Снова в выдаче")) } else { String::new() }, tr("Цена снижена"), escape_html(&fmt_price(Some(old), cur)), price, pct)
        }
        (None, true) => format!("♻️ <b>{}</b> · {price}", tr("Снова в выдаче")),
        (None, false) => format!("🆕 <b>{price}</b>"),
    };
    let mut meta = vec![];
    if let Some(c) = &l.city {
        meta.push(format!("📍 {}", escape_html(c)));
    }
    let st = state_label(l.state.as_deref());
    if st != "—" {
        meta.push(st.to_string());
    }
    if l.exchange == Some(true) {
        meta.push(format!("🔄 {}", tr("обмен")));
    }
    let mut t = format!("{head}\n{}", link(&l.url, &l.title));
    if !meta.is_empty() {
        t += &format!("\n{}", meta.join(" · "));
    }
    if let Some(a) = ai {
        t += &format!("\n\n{}", ai_block(a));
    }
    t += &format!("\n<i>{}</i> · <code>{}</code>", escape_html(&s.name), short_ref(&s.domain, l.id));
    clip(t)
}

/// `olx.pl` + 123 → `pl:123` — what `/ai`, `/price` and `/fav` accept.
pub fn short_ref(domain: &str, id: i64) -> String {
    format!("{}:{id}", domain.strip_prefix("olx.").unwrap_or(domain))
}

/// A listing shared by hand ("send to Telegram" in the GUI): link, price, place, condition and the
/// AI block when there is one.
pub fn share_message(r: &Row) -> String {
    let mut t = format!("📌 {}\n<b>{}</b>", link(&r.url, &r.title), escape_html(&fmt_price(r.price, r.currency.as_deref())));
    let mut meta = vec![];
    if let Some(c) = r.city.as_deref().filter(|c| !c.is_empty()) {
        meta.push(format!("📍 {}", escape_html(c)));
    }
    let st = state_label(r.state.as_deref());
    if st != "—" {
        meta.push(st.to_string());
    }
    if !meta.is_empty() {
        t += &format!("\n{}", meta.join(" · "));
    }
    if let Some(a) = &r.ai {
        t += &format!("\n\n{}", ai_block(a));
    }
    t += &format!("\n<code>{}</code>", short_ref(&r.domain, r.listing_id));
    clip(t)
}

/// Result of an analysis (follow-up message or an answer to `/ai`).
pub fn ai_report(r: &Row, headline: &str) -> String {
    let mut t = format!("{headline}\n{}\n{}", link(&r.url, &r.title), escape_html(&fmt_price(r.price, r.currency.as_deref())));
    match &r.ai {
        Some(a) => t += &format!("\n\n{}", ai_block(a)),
        None => t += &format!("\n\n{}", tr("Анализа пока нет.")),
    }
    clip(t)
}

/// Inline buttons under a listing message: favourite toggle and (on demand) AI analysis.
pub fn keyboard(domain: &str, id: i64, favorite: bool, analysed: bool, ai_available: bool) -> Value {
    let mut row = vec![json!({"text": if favorite { format!("★ {}", tr("Из избранного")) } else { format!("⭐ {}", tr("В избранное")) }, "callback_data": format!("fav:{domain}:{id}")})];
    if ai_available {
        row.push(json!({"text": if analysed { format!("🔁 {}", tr("Анализ заново")) } else { format!("🤖 {}", tr("Анализ")) }, "callback_data": format!("ai:{domain}:{id}")}));
    }
    json!({"inline_keyboard": [row]})
}

/// Split a long reply into several messages at line boundaries (Telegram rejects over 4096 characters,
/// and a rejected message means the user sees nothing). A single over-long line is cut by characters.
pub fn split_message(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for line in text.split('\n') {
        let mut rest = line;
        loop {
            let n = rest.chars().count();
            let sep = usize::from(cur_len > 0);
            if cur_len + sep + n <= max {
                if sep == 1 {
                    cur.push('\n');
                }
                cur.push_str(rest);
                cur_len += sep + n;
                break;
            }
            if cur_len > 0 {
                out.push(std::mem::take(&mut cur));
                cur_len = 0;
                continue;
            }
            // longer than a whole message on its own
            let head: String = rest.chars().take(max).collect();
            rest = &rest[head.len()..];
            out.push(head);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `fav:olx.pl:123` → ("fav", "olx.pl", 123)
pub fn parse_callback(data: &str) -> Option<(&str, &str, i64)> {
    let (kind, rest) = data.split_once(':')?;
    let (domain, id) = rest.rsplit_once(':')?;
    Some((kind, domain, id.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::olx::Listing;

    fn pend(price: f64, old: Option<f64>, re: bool) -> Pending {
        Pending {
            listing: Listing { id: 5, title: "Rower <górski> & co".into(), url: "https://x/?a=1&b=2".into(), price: Some(price), currency: Some("PLN".into()), city: Some("Łódź".into()), state: Some("used".into()), exchange: Some(true), ..Default::default() },
            old_price: old,
            reappeared: re,
        }
    }
    fn search() -> Search {
        Search { name: "мой <поиск>".into(), ..Default::default() }
    }
    fn ai(score: i64, cost: &str) -> Ai {
        Ai { score, verdict: "x".into(), summary: "Хорошая <цена>".into(), pros: vec!["Цена ниже рынка".into(), "Комплект".into()], risks: vec!["Нет гарантии".into()], hidden_costs: vec!["Доставка".into()], cost_level: cost.into(), confidence: 0.83, ..Default::default() }
    }

    #[test]
    fn bullets_from_the_spec() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(bullets(&s(&["a", "b"]), 10, 100), "• a\n• b");
        assert_eq!(bullets(&s(&[" x ", "", "  ", "y"]), 10, 100), "• x\n• y");
        assert_eq!(bullets(&s(&["a", "b", "c", "d"]), 2, 100), "• a\n• b\n… и ещё 2");
        assert_eq!(bullets(&s(&["Привет, мир"]), 5, 6), "• Привет…");
        assert_eq!(bullets(&s(&["<b>&"]), 5, 100), "• &lt;b&gt;&amp;");
        assert_eq!(bullets(&[], 5, 100), "");
    }

    #[test]
    fn new_listing_message_is_complete_and_html_safe() {
        let m = listing_message(&search(), &pend(5000.0, None, false), Some(&ai(92, "low")));
        for needle in [
            "🆕 <b>5\u{a0}000 PLN</b>", "href=\"https://x/?a=1&amp;b=2\"", "Rower &lt;górski&gt; &amp; co", "📍 Łódź", "Б.У.", "🔄 обмен",
            "<b>92/100</b> — Очень выгодное", "<i>Хорошая &lt;цена&gt;</i>", "Преимущества", "• Цена ниже рынка", "Риски", "• Нет гарантии",
            "Скрытые затраты</b>: низкие", "• Доставка", "Уверенность модели: 83%", "мой &lt;поиск&gt;",
        ] {
            assert!(m.contains(needle), "missing {needle:?} in:\n{m}");
        }
        assert!(!m.contains("<górski>") && !m.contains("<цена>"), "raw angle brackets leaked");
        let plain = listing_message(&search(), &pend(5000.0, None, false), None);
        assert!(!plain.contains("🤖"), "no AI block without an analysis");
    }

    #[test]
    fn drop_and_comeback_headlines() {
        let d = listing_message(&search(), &pend(80.0, Some(100.0), false), None);
        assert!(d.contains("📉 <b>Цена снижена</b>: 100 PLN → <b>80 PLN</b> (-20%)"), "{d}");
        let r = listing_message(&search(), &pend(100.0, None, true), None);
        assert!(r.contains("♻️ <b>Снова в выдаче</b> · 100 PLN"), "{r}");
        let both = listing_message(&search(), &pend(80.0, Some(100.0), true), None);
        assert!(both.contains("♻️ Снова в выдаче · 📉"), "{both}");
    }

    #[test]
    fn long_messages_are_cut_below_the_telegram_limit_without_broken_markup() {
        let mut a = ai(90, "low");
        a.summary = "ж".repeat(250);
        let mut p = pend(1.0, None, false);
        p.listing.title = "<&>".repeat(1500);
        let m = listing_message(&search(), &p, Some(&a));
        assert!(m.chars().count() <= MAX_MESSAGE + 1, "{}", m.chars().count());
        assert!(m.ends_with('…'));
        let tail = &m[..m.len() - '…'.len_utf8()];
        assert!(!tail.rfind('<').is_some_and(|i| !tail[i..].contains('>')), "cut inside a tag: {}", &m[m.len().saturating_sub(40)..]);
        assert!(!tail.rfind('&').is_some_and(|i| !tail[i..].contains(';')), "cut inside an entity");
    }

    #[test]
    fn settings_decide_what_is_sent() {
        let s = NotifySettings::default();
        assert!(s.allows(&pend(1.0, None, false)) && s.allows(&pend(1.0, Some(2.0), false)) && s.allows(&pend(1.0, None, true)));
        let off = NotifySettings { new_listing: false, price_drop: false, reappeared: false, ..Default::default() };
        assert!(!off.allows(&pend(1.0, None, false)) && !off.allows(&pend(1.0, Some(2.0), false)) && !off.allows(&pend(1.0, None, true)));
        assert_eq!(s.ai_followup(&ai(80, "low")).as_deref(), Some("🔥 AI: выгодное предложение"));
        assert_eq!(s.ai_followup(&ai(79, "low")), None, "79 is below the default 80");
        assert_eq!(s.ai_followup(&ai(50, "high")).as_deref(), Some("⚠️ AI: высокий риск"), "high hidden costs");
        assert_eq!(s.ai_followup(&ai(19, "low")).as_deref(), Some("⚠️ AI: высокий риск"));
        assert_eq!(NotifySettings { ai_good: false, ai_risk: false, ..Default::default() }.ai_followup(&ai(99, "high")), None);
        let st = Store::memory().unwrap();
        assert_eq!(NotifySettings::load(&st), s);
        NotifySettings { good_min_score: 500, risk_below_score: -3, ..Default::default() }.save(&st).unwrap();
        let l = NotifySettings::load(&st);
        assert_eq!((l.good_min_score, l.risk_below_score), (100, 0));
    }

    #[test]
    fn long_replies_are_split_on_line_boundaries() {
        assert_eq!(split_message("коротко", 100), vec!["коротко"]);
        let lines: Vec<String> = (0..50).map(|i| format!("{i:02} строка поиска номер {i}")).collect();
        let parts = split_message(&lines.join("\n"), 200);
        assert!(parts.len() > 3, "{}", parts.len());
        assert!(parts.iter().all(|p| p.chars().count() <= 200 && !p.is_empty()));
        assert_eq!(parts.join("\n"), lines.join("\n"), "nothing lost, nothing reordered, no line broken");
        // one monster line is cut by characters (never inside a UTF-8 sequence)
        let long = "ж".repeat(450);
        let p = split_message(&long, 200);
        assert_eq!(p.iter().map(|x| x.chars().count()).collect::<Vec<_>>(), vec![200, 200, 50]);
        assert_eq!(p.concat(), long);
        assert!(split_message("", 10).is_empty());
    }

    #[test]
    fn buttons_and_callbacks_roundtrip() {
        let k = keyboard("olx.pl", 123, false, false, true);
        let row = k["inline_keyboard"][0].as_array().unwrap();
        assert_eq!(row.len(), 2);
        assert_eq!(row[0]["callback_data"], "fav:olx.pl:123");
        assert!(row[0]["callback_data"].as_str().unwrap().len() <= 64);
        assert_eq!(parse_callback("ai:olx.pl:123"), Some(("ai", "olx.pl", 123)));
        assert_eq!(parse_callback("fav:olx.com.br:9"), Some(("fav", "olx.com.br", 9)), "dots in the domain are fine");
        assert_eq!(parse_callback("garbage"), None);
        assert_eq!(parse_callback("fav:olx.pl:abc"), None);
        assert_eq!(keyboard("d", 1, true, true, false)["inline_keyboard"][0].as_array().unwrap().len(), 1, "no AI button when AI is off");
    }
}
