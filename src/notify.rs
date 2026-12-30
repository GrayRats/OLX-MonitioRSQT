//! What the bot says: notification texts, AI reports, inline keyboards and the user's notification settings.
//! Pure functions (no network) so every text is unit-tested.
use crate::i18n::{tr, trf};
use crate::listings::{fmt_price, state_label, Ai, Row};
use crate::store::{Pending, Store};
use crate::telegram::escape_html;
use crate::verdict::{cost_level_label, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const SETTINGS_KEY: &str = "tg.notify";
/// Telegram refuses texts over 4096 characters and photo captions over 1024 (counted without markup); stay below.
pub const MAX_TEXT: usize = 3800;
pub const MAX_CAPTION: usize = 1000;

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
    /// Pictures per notification: 0, 1 or 2, sent by their original address.
    pub photos: u8,
    /// Offer the AI analysis under a notification (the score itself is always shown when there is one).
    pub ai_analysis: bool,
    /// Show the analysis at once instead of behind the button.
    pub ai_expanded: bool,
    /// Characteristics of the item: on/off, how many, and optionally only the ones named here (comma separated).
    pub show_attrs: bool,
    pub max_attrs: u8,
    pub attrs_only: String,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self { new_listing: true, price_drop: true, reappeared: true, ai_good: true, good_min_score: 80, ai_risk: true, risk_below_score: 20, photos: 1, ai_analysis: true, ai_expanded: false, show_attrs: true, max_attrs: 6, attrs_only: String::new() }
    }
}

impl NotifySettings {
    pub fn load(store: &Store) -> Self {
        let raw: Option<Value> = store.get_setting(SETTINGS_KEY).ok().flatten().and_then(|s| serde_json::from_str(&s).ok());
        let chosen = raw.as_ref().is_some_and(|v| v.get("photos").is_some());
        let mut s: NotifySettings = raw.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        if !chosen && crate::images::ImageSettings::load(store).telegram {
            s.photos = 2; // the switch of earlier versions meant both pictures
        }
        s.sanitized()
    }
    pub fn save(&self, store: &Store) -> anyhow::Result<()> {
        store.set_setting(SETTINGS_KEY, &serde_json::to_string(&self.clone().sanitized())?)
    }
    pub fn sanitized(mut self) -> Self {
        self.good_min_score = self.good_min_score.clamp(1, 100);
        self.risk_below_score = self.risk_below_score.clamp(0, 99);
        self.photos = self.photos.min(crate::images::MAX_IMAGES as u8);
        self.max_attrs = self.max_attrs.clamp(1, 12);
        self.attrs_only = self.attrs_only.trim().chars().take(400).collect();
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

/// Length as Telegram counts it: UTF-16 units of the text without tags, an entity being one character.
pub fn visible_len(html: &str) -> usize {
    let (mut n, mut rest) = (0, html);
    while let Some(c) = rest.chars().next() {
        let end = match c {
            '<' => rest.find('>'),
            '&' => rest.find(';').filter(|i| *i <= 10),
            _ => None,
        };
        match end {
            Some(i) => {
                n += usize::from(c == '&');
                rest = &rest[i + 1..];
            }
            None => {
                n += c.len_utf16();
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    n
}

fn short(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>().trim_end()) }
}

/// The analysis itself: conclusion, pros, risks, hidden costs, confidence. `items` × `chars` bound every list.
fn ai_block(a: &Ai, items: usize, chars: usize) -> String {
    let mut t = format!("🤖 <b>{}</b>", tr("AI-анализ"));
    if !a.summary.trim().is_empty() {
        t += &format!("\n<i>{}</i>", escape_html(&short(&a.summary, chars * 2)));
    }
    for (mark, name, list) in [("✅", "Преимущества", &a.pros), ("⚠️", "Риски", &a.risks)] {
        let b = bullets(list, items, chars);
        if !b.is_empty() {
            t += &format!("\n{mark} <b>{}</b>\n{b}", tr(name));
        }
    }
    t += &format!("\n💸 <b>{}</b>: {}", tr("Скрытые затраты"), cost_level_label(&a.cost_level).to_lowercase());
    let costs = bullets(&a.hidden_costs, items, chars);
    if !costs.is_empty() {
        t += &format!("\n{costs}");
    }
    if a.confidence > 0.0 {
        t += &format!("\n{}: {:.0}%", tr("Уверенность модели"), a.confidence * 100.0);
    }
    t
}

/// A listing as a chat message. Everything the bot sends about one listing is rendered from this, so a message can be
/// rebuilt later when the analysis is shown, hidden or finished.
#[derive(Debug, Clone, Default)]
pub struct Note {
    pub domain: String,
    pub id: i64,
    pub title: String,
    pub url: String,
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub city: Option<String>,
    pub address: Option<String>,
    pub state: Option<String>,
    pub exchange: bool,
    pub attrs: Vec<(String, String)>,
    pub photos: Vec<String>,
    pub favorite: bool,
    pub ai: Option<Ai>,
    /// Why the message is sent (ready HTML): a price drop, a comeback, a good or risky find.
    pub headline: String,
    /// Price of one m² of a flat (and its place among comparables), already worded; plain text.
    pub realty_line: Option<String>,
}

impl Note {
    pub fn from_row(r: &Row, photos: &[String]) -> Self {
        Note {
            domain: r.domain.clone(),
            id: r.listing_id,
            title: r.title.clone(),
            url: r.url.clone(),
            price: r.price,
            currency: r.currency.clone(),
            city: r.city.clone(),
            address: r.address.clone(),
            state: r.state.clone(),
            exchange: r.exchange == Some(true),
            attrs: r.attrs.clone(),
            photos: photos.to_vec(),
            favorite: r.favorite,
            ai: r.ai.clone(),
            headline: String::new(),
            realty_line: crate::listings::realty_line(r),
        }
    }

    /// A monitoring event; the stored row (when there is one) adds the analysis and the favourite mark.
    pub fn from_event(domain: &str, p: &Pending, row: Option<&Row>) -> Self {
        let l = &p.listing;
        Note {
            domain: domain.to_string(),
            id: l.id,
            title: l.title.clone(),
            url: l.url.clone(),
            price: l.price,
            currency: l.currency.clone(),
            city: l.city.clone(),
            address: l.address.clone().or_else(|| row.and_then(|r| r.address.clone())),
            state: l.state.clone().or_else(|| row.and_then(|r| r.state.clone())),
            exchange: l.exchange == Some(true),
            // the stored row keeps what the ad's own page said, the search page knows less
            attrs: row.map(|r| r.attrs.clone()).filter(|a| a.len() > l.attrs.len()).unwrap_or_else(|| l.attrs.clone()),
            photos: l.photos.clone(),
            favorite: row.is_some_and(|r| r.favorite),
            ai: row.and_then(|r| r.ai.clone()),
            headline: event_headline(p),
            // the stored row knows the comparison; without it the ad's own price and area still give the price of an m²
            realty_line: row.and_then(crate::listings::realty_line).or_else(|| {
                let f = l.realty.as_ref().filter(|f| f.property.is_none_or(|p| p.shows_price_m2()))?;
                let (area, price) = (f.area_m2?, l.price?);
                Some(format!("{}/{}", fmt_price(Some((price / area).round()), l.currency.as_deref()), tr("м²")))
            }),
        }
    }

    /// Characteristics to show: the ones the user searched by (`first`) lead, repeats of the other lines are dropped.
    fn shown_attrs(&self, cfg: &NotifySettings, first: &[String]) -> Vec<String> {
        if !cfg.show_attrs {
            return vec![];
        }
        let fold = |s: &str| crate::text::fold(s.trim());
        let only: Vec<String> = cfg.attrs_only.split(',').map(fold).filter(|s| !s.is_empty()).collect();
        let own_line = [fold("Состояние"), fold("Город"), fold("Цена")];
        let mut list: Vec<&(String, String)> = vec![];
        for a in &self.attrs {
            let k = fold(&a.0);
            if a.1.trim().is_empty() || own_line.contains(&k) || (!only.is_empty() && !only.iter().any(|o| k.contains(o))) || list.iter().any(|x| fold(&x.0) == k) {
                continue;
            }
            list.push(a);
        }
        let first: Vec<String> = first.iter().map(|f| fold(f)).collect();
        list.sort_by_key(|a| !first.contains(&fold(&a.0)));
        list.into_iter().take(cfg.max_attrs as usize).map(|(k, v)| format!("{}: {}", escape_html(&short(k, 40)), escape_html(&short(v, 60)))).collect()
    }

    /// The message text, at most `limit` characters as Telegram counts them. A line without a value is left out. When it
    /// does not fit the analysis is shortened first, then the characteristics, then the title: never the price, the score or the id.
    pub fn html(&self, cfg: &NotifySettings, first: &[String], expanded: bool, limit: usize) -> String {
        let attrs = self.shown_attrs(cfg, first);
        for (items, chars, keep, title) in [(3, 120, attrs.len(), 200), (3, 80, attrs.len(), 200), (2, 60, 4, 120), (1, 50, 2, 100), (0, 40, 0, 80)] {
            let mut lines = vec![];
            if !self.headline.is_empty() {
                lines.push(self.headline.clone());
            }
            lines.push(format!("<b>{}</b>", link(&self.url, &short(&self.title, title))));
            if self.price.is_some() {
                lines.push(format!("💰 <b>{}</b>", escape_html(&fmt_price(self.price, self.currency.as_deref()))));
            }
            if let Some(line) = &self.realty_line {
                lines.push(format!("📐 {}", escape_html(line)));
            }
            if let Some(a) = &self.ai {
                let v = Verdict::from_score(a.score);
                let (mark, tone) = v.tone();
                lines.push(format!("{mark} <b>{}/100</b> · {} ({tone})", a.score, v.label()));
            }
            let place: Vec<String> = [&self.city, &self.address].into_iter().flatten().filter(|s| !s.trim().is_empty()).map(|s| escape_html(&short(s, 80))).collect();
            if !place.is_empty() {
                lines.push(format!("📍 {}", place.join(", ")));
            }
            let mut cond = vec![];
            if self.state.is_some() && state_label(self.state.as_deref()) != "—" {
                cond.push(format!("{}: {}", tr("Состояние"), state_label(self.state.as_deref())));
            }
            if self.exchange {
                cond.push(format!("🔄 {}", tr("обмен")));
            }
            if !cond.is_empty() {
                lines.push(format!("📦 {}", cond.join(" · ")));
            }
            if keep > 0 && !attrs.is_empty() {
                lines.push(format!("⚙️ {}", attrs.iter().take(keep).cloned().collect::<Vec<_>>().join(" · ")));
            }
            lines.push(format!("🆔 <code>{}</code>", short_ref(&self.domain, self.id)));
            if let Some(a) = self.ai.as_ref().filter(|_| expanded) {
                lines.push(String::new());
                lines.push(ai_block(a, items, chars));
            }
            let t = lines.join("\n");
            if visible_len(&t) <= limit {
                return t;
            }
        }
        // unreachable with the bounds above; a plain link is still better than no message
        link(&self.url, &short(&self.title, 80))
    }

    /// Inline buttons: show / hide the analysis (when there is one), favourite, ask for a (new) analysis.
    pub fn keyboard(&self, cfg: &NotifySettings, expanded: bool, ai_available: bool) -> Value {
        let data = |kind: &str| format!("{kind}:{}:{}", self.domain, self.id);
        let mut rows = vec![];
        let offer = ai_available && cfg.ai_analysis;
        if offer && self.ai.is_some() {
            rows.push(json!([if expanded {
                json!({"text": format!("🔼 {}", tr("Скрыть AI-анализ")), "callback_data": data("hide")})
            } else {
                json!({"text": format!("🤖 {}", tr("Показать AI-анализ")), "callback_data": data("show")})
            }]));
        }
        let mut row = vec![json!({"text": if self.favorite { format!("★ {}", tr("Из избранного")) } else { format!("⭐ {}", tr("В избранное")) }, "callback_data": data("fav")})];
        if offer {
            row.push(json!({"text": if self.ai.is_some() { format!("🔁 {}", tr("Анализ заново")) } else { format!("🤖 {}", tr("Анализ")) }, "callback_data": data("ai")}));
        }
        rows.push(json!(row));
        json!({"inline_keyboard": rows})
    }
}

/// The first line of a monitoring message; a new listing needs none.
fn event_headline(p: &Pending) -> String {
    let cur = p.listing.currency.as_deref();
    let mut parts = vec![];
    if p.reappeared {
        parts.push(format!("♻️ <b>{}</b>", tr("Снова в выдаче")));
    }
    if let Some(old) = p.old_price {
        let pct = p.listing.price.filter(|_| old > 0.0).map(|n| format!(" ({:+.0}%)", (n - old) / old * 100.0)).unwrap_or_default();
        parts.push(format!("📉 <b>{}</b>: {} → {}{pct}", tr("Цена снижена"), escape_html(&fmt_price(Some(old), cur)), escape_html(&fmt_price(p.listing.price, cur))));
    }
    parts.join(" · ")
}

/// `olx.pl` + 123 → `pl:123` — what `/ai`, `/price` and `/fav` accept.
pub fn short_ref(domain: &str, id: i64) -> String {
    format!("{}:{id}", domain.strip_prefix("olx.").unwrap_or(domain))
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
            listing: Listing { id: 5, title: "Rower <górski> & co".into(), url: "https://x/?a=1&b=2".into(), price: Some(price), currency: Some("PLN".into()), city: Some("Łódź".into()), address: Some("Widzew".into()), state: Some("used".into()), exchange: Some(true),
                attrs: vec![("Rama".into(), "19\"".into()), ("Состояние".into(), "Б/у".into()), ("Marka".into(), "Kross".into()), ("Пусто".into(), " ".into())], ..Default::default() },
            old_price: old,
            reappeared: re,
        }
    }
    fn ai(score: i64, cost: &str) -> Ai {
        Ai { score, verdict: "x".into(), summary: "Хорошая <цена>".into(), pros: vec!["Цена ниже рынка".into(), "Комплект".into()], risks: vec!["Нет гарантии".into()], hidden_costs: vec!["Доставка".into()], cost_level: cost.into(), confidence: 0.83, ..Default::default() }
    }
    fn note(p: &Pending, a: Option<Ai>) -> Note {
        Note { ai: a, ..Note::from_event("olx.pl", p, None) }
    }
    fn cfg() -> NotifySettings {
        NotifySettings::default()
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
    fn a_message_is_compact_complete_and_html_safe() {
        let n = note(&pend(5000.0, None, false), Some(ai(55, "low")));
        let m = n.html(&cfg(), &["marka".into()], false, MAX_TEXT);
        assert_eq!(m, "<b><a href=\"https://x/?a=1&amp;b=2\">Rower &lt;górski&gt; &amp; co</a></b>\n💰 <b>5\u{a0}000 PLN</b>\n🟡 <b>55/100</b> · Нейтральное (нейтральная)\n📍 Łódź, Widzew\n📦 Состояние: Б.У. · 🔄 обмен\n⚙️ Marka: Kross · Rama: 19\"\n🆔 <code>pl:5</code>");
        // expanded: the same message plus the analysis
        let e = n.html(&cfg(), &[], true, MAX_TEXT);
        for needle in ["<i>Хорошая &lt;цена&gt;</i>", "Преимущества", "• Цена ниже рынка", "Риски", "• Нет гарантии", "Скрытые затраты</b>: низкие", "• Доставка", "Уверенность модели: 83%"] {
            assert!(e.contains(needle) && !m.contains(needle), "{needle:?} in:\n{e}");
        }
        // what is unknown has no line, and nothing is invented
        let bare = Note { domain: "kaspi.kz".into(), id: 7, title: "T".into(), url: "https://k/7".into(), ..Default::default() };
        assert_eq!(bare.html(&cfg(), &[], true, MAX_TEXT), "<b><a href=\"https://k/7\">T</a></b>\n🆔 <code>kaspi.kz:7</code>");
        assert_eq!(Ai { confidence: 0.0, ..ai(1, "low") }.confidence, 0.0);
        assert!(!note(&pend(1.0, None, false), Some(Ai { confidence: 0.0, ..ai(1, "low") })).html(&cfg(), &[], true, MAX_TEXT).contains("Уверенность"));
        for (score, tone) in [(60, "🟢"), (59, "🟡"), (40, "🟡"), (39, "🔴")] {
            assert!(note(&pend(1.0, None, false), Some(ai(score, "low"))).html(&cfg(), &[], false, MAX_TEXT).contains(tone));
        }
    }

    #[test]
    fn characteristics_follow_the_settings() {
        let n = note(&pend(1.0, None, false), None);
        let line = |c: NotifySettings| n.html(&c, &[], false, MAX_TEXT).lines().find(|l| l.starts_with("⚙️")).map(str::to_string);
        assert_eq!(line(NotifySettings { max_attrs: 1, ..cfg() }).as_deref(), Some("⚙️ Rama: 19\""));
        assert_eq!(line(NotifySettings { attrs_only: " MARKA, x".into(), ..cfg() }).as_deref(), Some("⚙️ Marka: Kross"));
        assert_eq!(line(NotifySettings { show_attrs: false, ..cfg() }), None);
    }

    #[test]
    fn drop_and_comeback_headlines() {
        let m = |p: Pending| note(&p, None).html(&cfg(), &[], false, MAX_TEXT);
        assert!(m(pend(80.0, Some(100.0), false)).starts_with("📉 <b>Цена снижена</b>: 100 PLN → 80 PLN (-20%)\n"));
        assert!(m(pend(100.0, None, true)).starts_with("♻️ <b>Снова в выдаче</b>\n"));
        assert!(m(pend(80.0, Some(100.0), true)).starts_with("♻️ <b>Снова в выдаче</b> · 📉"));
    }

    #[test]
    fn long_messages_fit_without_broken_markup_and_keep_the_essentials() {
        assert_eq!((visible_len("<b>a&amp;b</b>"), visible_len("ж😀"), visible_len("a & b < c")), (3, 3, 9));
        let long = |n: usize| (0..n).map(|i| format!("{i} {}", "<ж&>".repeat(60))).collect::<Vec<_>>();
        let a = Ai { summary: "&ж<".repeat(900), pros: long(9), risks: long(9), hidden_costs: long(9), ..ai(90, "high") };
        let mut p = pend(1234.0, None, false);
        p.listing.title = "<&>".repeat(1500);
        p.listing.attrs = (0..40).map(|i| (format!("Имя {i} {}", "к".repeat(90)), "<знач>".repeat(40))).collect();
        for limit in [MAX_CAPTION, MAX_TEXT] {
            let m = note(&p, Some(a.clone())).html(&NotifySettings { max_attrs: 12, ..cfg() }, &[], true, limit);
            assert!(visible_len(&m) <= limit, "{} > {limit}", visible_len(&m));
            for needle in ["1\u{a0}234 PLN", "90/100", "pl:5", "AI-анализ", "Уверенность"] {
                assert!(m.contains(needle), "{needle} lost:\n{m}");
            }
            for tag in ["b", "a", "i", "code"] {
                assert_eq!(m.matches(&format!("<{tag}>")).count() + m.matches(&format!("<{tag} ")).count(), m.matches(&format!("</{tag}>")).count(), "<{tag}>");
            }
        }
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
    fn the_old_picture_switch_becomes_a_number() {
        let st = Store::memory().unwrap();
        assert_eq!(NotifySettings::load(&st).photos, 1);
        crate::images::ImageSettings { card: true, telegram: true }.save(&st).unwrap();
        assert_eq!(NotifySettings::load(&st).photos, 2);
        st.set_setting(SETTINGS_KEY, r#"{"new_listing":false}"#).unwrap();
        let l = NotifySettings::load(&st);
        assert_eq!((l.photos, l.new_listing, l.ai_analysis, l.ai_expanded), (2, false, true, false), "settings saved by an older version keep working");
        NotifySettings { photos: 9, max_attrs: 0, ..l }.save(&st).unwrap();
        let l = NotifySettings::load(&st);
        assert_eq!((l.photos, l.max_attrs), (2, 1));
        NotifySettings { photos: 0, ..l }.save(&st).unwrap();
        assert_eq!(NotifySettings::load(&st).photos, 0, "an explicit choice wins over the old switch");
    }

    #[test]
    fn buttons_and_callbacks_roundtrip() {
        let data = |k: &Value| k["inline_keyboard"].as_array().unwrap().iter().flat_map(|r| r.as_array().unwrap().clone()).map(|b| b["callback_data"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let n = Note { domain: "obyavleniya.kaspi.kz".into(), id: 123456789012, ..Default::default() };
        assert_eq!(data(&n.keyboard(&cfg(), false, true)), ["fav:obyavleniya.kaspi.kz:123456789012", "ai:obyavleniya.kaspi.kz:123456789012"], "no analysis yet: nothing to show");
        let n = Note { ai: Some(ai(50, "low")), ..n };
        let (shut, open) = (data(&n.keyboard(&cfg(), false, true)), data(&n.keyboard(&cfg(), true, true)));
        assert!(shut[0].starts_with("show:") && open[0].starts_with("hide:") && shut.iter().all(|d| d.len() <= 64));
        // AI switched off, in the program or in the notification settings: only the favourite button
        assert_eq!(data(&n.keyboard(&cfg(), false, false)).len(), 1);
        assert_eq!(data(&n.keyboard(&NotifySettings { ai_analysis: false, ..cfg() }, false, true)).len(), 1);
        assert_eq!(parse_callback("show:olx.pl:123"), Some(("show", "olx.pl", 123)));
        assert_eq!(parse_callback("fav:olx.com.br:9"), Some(("fav", "olx.com.br", 9)), "dots in the domain are fine");
        assert_eq!(parse_callback("garbage"), None);
        assert_eq!(parse_callback("fav:olx.pl:abc"), None);
    }
}
