//! Kaspi Объявления (obyavleniya.kaspi.kz): a classifieds board rendered on the server (Nuxt 2). Its public HTML pages carry
//! the whole application state, so nothing but those pages is needed. `robots.txt` of the site forbids `/api/*` and search
//! or sorting in the query string; what it allows is the site's own readable address, which holds every filter in the path:
//!
//! `/[city]/[section/…/category]/[value--parameter/…]/[k--words]/?page=N`
//!
//! The adapter builds only such addresses, checks `robots.txt` before every request and then checks the answer: the page
//! says which city, category and words it was made for, so a filter the site dropped is noticed instead of being shown as
//! a match. The price cannot be a part of the address and is checked here.
use super::{cities, nuxt, robots::Robots};
use crate::olx::attrs::{Choice, FilterDef};
use crate::olx::refs::{build_tree, FacetItem};
use crate::olx::{Category, Listing, OlxClient, Page, Query};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::sync::Arc;

/// Section ids and category ids are separate number spaces on the site (`section 5` ≠ `category 5`);
/// sections are shifted so that one id is unique inside the store.
pub const SECTION_OFFSET: i64 = 100_000;
/// Adverts per page (fixed by the site).
pub const PAGE_SIZE: u32 = 24;
/// Attribute keys look like `filter_enum_k143`: the number is the site's parameter id.
const KEY_PREFIX: &str = "filter_enum_k";

/// The `window.__NUXT__` literal of an HTML page, evaluated safely (no JavaScript is run).
pub fn extract_state(html: &str) -> Result<Value> {
    let start = html.find("window.__NUXT__=").ok_or_else(|| anyhow!("{}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)")))?;
    let end = html[start..].find("</script>").map_or(html.len(), |e| start + e);
    nuxt::parse_nuxt(&html[start..end]).map_err(|e| anyhow!("{}: {e}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)")))
}

/// Category tree from the home page state (`pinia.category.categoriesByLevel`).
pub fn parse_categories(state: &Value) -> Vec<Category> {
    let levels = state["pinia"]["category"]["categoriesByLevel"].as_array().cloned().unwrap_or_default();
    let mut items = vec![];
    for node in levels.iter().flat_map(|l| l.as_array().cloned().unwrap_or_default()) {
        let (Some(id), Some(name)) = (node["id"].as_i64(), node["name"].as_str()) else { continue };
        let crumbs: Vec<&str> = node["breadcrumbs"].as_array().map(|b| b.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        if crumbs.is_empty() || !safe_path(&format!("/{}", crumbs.join("/"))) {
            continue; // a path that is not a plain site path is never requested
        }
        let id = if node["type"] == "section" { id + SECTION_OFFSET } else { id };
        items.push(FacetItem { id, label: name.to_string(), url: format!("/{}", crumbs.join("/")) });
    }
    build_tree(&items)
}

/// A plain site path: segments of letters, digits, `-` and `_` only (no `.`/`..`, `//`, query, fragment or escapes).
pub fn safe_path(path: &str) -> bool {
    path.starts_with('/') && path.split('/').skip(1).all(|seg| seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// A value or a city as it appears in an address: lower-case Latin letters, digits, `-` and `_`.
fn safe_slug(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// An address this program may ask for: a [`safe_path`] whose segments may also hold percent-encoded non-ASCII letters,
/// with nothing but `?page=N` after it. An encoded `/`, `.`, `?` or control character is never accepted.
pub fn safe_request(target: &str) -> bool {
    let (path, page) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    if page.is_some_and(|q| q.strip_prefix("page=").is_none_or(|n| n.is_empty() || n.len() > 4 || !n.bytes().all(|b| b.is_ascii_digit()))) {
        return false;
    }
    let mut plain = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(i) = rest.find('%') {
        plain.push_str(&rest[..i]);
        let Some(hex) = rest.get(i + 1..i + 3) else { return false };
        if !u8::from_str_radix(hex, 16).is_ok_and(|b| b >= 0x80) {
            return false;
        }
        rest = &rest[i + 3..];
    }
    plain.push_str(rest);
    safe_path(&plain)
}

/// Words as the site writes them into the address: `игровой ноутбук` → `игровой-ноутбук` (percent-encoded).
fn words_slug(text: &str) -> String {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    urlencoding::encode(&words.join("-")).into_owned()
}

/// Chosen attribute values of a query: `(parameter id, value)`.
fn chosen(q: &Query) -> Vec<(&str, &str)> {
    q.attrs.iter().filter_map(|(k, v)| Some((k.strip_prefix(KEY_PREFIX)?.split('[').next()?, v.as_str()))).collect()
}

/// The address of result page `page` (from 1) for a query.
pub fn build_path(q: &Query, page: u32) -> Result<String> {
    let mut segs: Vec<String> = vec![];
    if let Some(id) = q.city_id {
        let c = cities::classifieds_by_id(id).ok_or_else(|| anyhow!("{}", crate::i18n::trf("город «{0}» не найден на площадке {1}", &[&id, &q.domain])))?;
        segs.push(c.slug.to_string());
    }
    if let Some(p) = q.category_path.as_deref().map(|p| p.trim_matches('/')).filter(|p| !p.is_empty()) {
        segs.push(p.to_string());
    } else if q.category_id.is_some() {
        // never widen the search silently: without its path the category would simply disappear from the request
        bail!("{}", crate::i18n::tr("Путь категории неизвестен: откройте поиск, обновите категории и выберите её заново"));
    }
    for (id, v) in chosen(q) {
        if !safe_slug(v) || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            bail!("{}", crate::i18n::trf("значение «{0}» не подходит фильтру «{1}»", &[&v, &id]));
        }
        segs.push(format!("{v}--{id}"));
    }
    let words = words_slug(&q.query);
    if !words.is_empty() {
        segs.push(format!("k--{words}"));
    }
    if segs.is_empty() {
        bail!("{}", crate::i18n::tr("Укажите поисковый запрос или выберите категорию"));
    }
    let page = if page > 1 { format!("?page={page}") } else { String::new() };
    Ok(format!("/{}/{page}", segs.join("/")))
}

/// Filters a category page offers. Only the ones the site puts into its addresses are returned: the others
/// (price, delivery, numeric ranges) would need a query string that `robots.txt` forbids.
pub fn parse_filters(state: &Value, category: i64) -> Vec<FilterDef> {
    let Some(map) = state["pinia"]["search"]["parameters"]["category"].as_object() else { return vec![] };
    map.values()
        .enumerate()
        .filter(|(_, p)| p["inUrl"].as_i64() == Some(1) || p["inUrl"].as_bool() == Some(true))
        .filter_map(|(i, p)| {
            let values: Vec<Choice> = p["options"]
                .as_array()?
                .iter()
                .filter_map(|o| Some(Choice { label: o["value"].as_str()?.to_string(), value: o["data"]["value_en"].as_str().filter(|v| safe_slug(v))?.to_string() }))
                .collect();
            (!values.is_empty()).then_some(FilterDef {
                key: format!("{KEY_PREFIX}{}", p["paramId"].as_i64()?),
                kind: "enum".into(),
                ui: "select".into(),
                label: p["label"].as_str()?.to_string(),
                unit: None,
                values,
                categories: vec![category],
                ranges: vec![],
                order: i as i64,
            })
        })
        .collect()
}

/// `78 000 ₸` → 78000; text such as «Договорная» → `None`.
pub fn parse_price(s: &str) -> Option<f64> {
    // the first run of digits with space-like thousands separators; a range («5 000 – 7 000 ₸») is not glued into one number
    let mut digits = String::new();
    for c in s.chars().skip_while(|c| !c.is_ascii_digit()) {
        match c {
            '0'..='9' => digits.push(c),
            ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}' => {}
            _ => break,
        }
    }
    digits.parse().ok()
}

/// Adverts of a category page (`pinia.search.listing.adverts`). The seller's name is never read.
pub fn parse_adverts(state: &Value, base: &str, category: Option<&str>) -> Vec<Listing> {
    state["pinia"]["search"]["listing"]["adverts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let id = x["id"].as_i64()?;
                    let title = x["title"].as_str()?.to_string();
                    let alias = x["alias"].as_str().filter(|s| !s.is_empty());
                    let price = x["price"].as_str().and_then(parse_price);
                    let attrs = advert_attrs(category);
                    let photo = x["photoUrl"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string);
                    Some(Listing {
                        id,
                        title,
                        url: match alias {
                            Some(a) => format!("{base}/a/{a}-{id}"),
                            None => format!("{base}/a/{id}"),
                        },
                        price,
                        currency: price.map(|_| "KZT".to_string()),
                        price_local: price,
                        city: x["region"].as_str().map(str::to_string),
                        address: None,
                        created: x["date"].as_str().map(str::to_string),
                        refreshed: None,
                        photos: photo.iter().cloned().collect(),
                        photo,
                        promoted: x["isPromoted"].as_bool().unwrap_or(false),
                        state: None,
                        exchange: None,
                        business: x["owner"]["kaspiAccount"]["isBusiness"].as_bool(),
                        seller: None,
                        description: x["text"].as_str().map(str::to_string),
                        attrs,
                        // the real estate section of Kaspi Объявления is not checked yet: no typed facts
                        realty: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What the list page tells about an advert beyond its fields. Only the category says something about the item: the region
/// is the listing's city, and the seller, the number of photos and the date it was bumped are not parameters of the item.
fn advert_attrs(category: Option<&str>) -> Vec<(String, String)> {
    let mut a: Vec<(String, String)> = vec![];
    let mut put = |k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
            a.push((k.to_string(), v));
        }
    };
    put("Категория", category.map(str::to_string));
    a
}

/// Does the page answer the question that was asked? `Ok(true)`: the site itself searched for the words, `Ok(false)`: it did
/// not (it opened a matching section instead), so the words are checked here. `Err`: a filter was dropped.
fn check_answer(state: &Value, q: &Query) -> Result<bool> {
    let s = &state["pinia"]["search"];
    let dropped = |what: &str| anyhow!("{}", crate::i18n::trf("{0}: площадка не применила фильтр «{1}», результаты не показаны", &[&q.domain, &crate::i18n::tr(what)]));
    if let Some(c) = q.city_id.and_then(cities::classifieds_by_id)
        && s["region"]["key"].as_str() != Some(c.key)
    {
        return Err(dropped("Город"));
    }
    let asked = q.query.trim();
    let trusted = !asked.is_empty() && s["query"].as_str().is_some_and(|x| words_slug(&crate::text::fold(x)) == words_slug(&crate::text::fold(asked)));
    if let Some(want) = q.category_path.as_deref().map(|p| p.trim_matches('/')).filter(|p| !p.is_empty()) {
        let got: Vec<&str> = s["category"]["breadcrumbs"].as_array().map(|b| b.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let got = got.join("/");
        let inside = got == want || got.starts_with(&format!("{want}/"));
        if !inside && (asked.is_empty() || !chosen(q).is_empty()) {
            return Err(dropped("Категория"));
        }
    }
    Ok(trusted)
}

/// The chosen attribute values as readable parameters of the found adverts: every advert of the page has them. With several
/// values of one parameter («HP или ASUS») it is unknown which one an advert has, so nothing is claimed.
fn known_attrs(state: &Value, q: &Query) -> (Vec<(String, String)>, Option<String>) {
    let picked = chosen(q);
    let (mut out, mut condition) = (vec![], None);
    for d in parse_filters(state, 0) {
        let id = d.key.trim_start_matches(KEY_PREFIX);
        let vals: Vec<&str> = picked.iter().filter(|p| p.0 == id).map(|p| p.1).collect();
        if let [v] = vals[..]
            && let Some(c) = d.values.iter().find(|c| c.value == v)
        {
            if d.values.iter().all(|c| c.value == "new" || c.value == "used") {
                condition = Some(v.to_string()); // the condition is a field of its own
            } else {
                out.push((d.label.clone(), c.label.clone()));
            }
        }
    }
    (out, condition)
}

/// What an advert's own page adds to its card.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AdDetails {
    pub attrs: Vec<(String, String)>,
    /// `new` / `used`.
    pub state: Option<String>,
    pub description: Option<String>,
    pub address: Option<String>,
    pub photos: Vec<String>,
    /// How many times the advert page was viewed.
    pub views: Option<i64>,
    /// The owner's public name, for the card.
    pub seller_name: Option<String>,
    /// Since when the owner is on the site, as the site writes it.
    pub seller_since: Option<String>,
    pub is_business: Option<bool>,
}

/// Parameters, full text, address, pictures, view count and seller from the state of an advert page. Of the owner only the
/// public name (for the card, never sent to the AI), the date on the site and the business flag are read.
pub fn parse_ad(state: &Value) -> Option<AdDetails> {
    let entry = state["fetch"].as_object()?.values().find(|v| v["advert"]["itemData"].is_object())?;
    let ad = &entry["advert"];
    let mut d = AdDetails::default();
    for p in ad["parameters"].as_array().into_iter().flatten() {
        let (Some(name), Some(value)) = (p["label"].as_str().map(str::trim), p["value"].as_str().map(str::trim).map(str::to_string).or_else(|| p["value"].as_f64().map(|n| n.to_string()))) else { continue };
        if name.is_empty() || value.is_empty() {
            continue;
        }
        match (p["name"].as_str(), crate::text::fold(&value).as_str()) {
            (Some("sostoyanie"), "б/у") => d.state = Some("used".into()),
            (Some("sostoyanie"), "новый" | "новое" | "новая") => d.state = Some("new".into()),
            _ => d.attrs.push((name.chars().take(80).collect(), value.chars().take(160).collect())),
        }
    }
    d.attrs.truncate(40);
    let text = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    d.description = text(&ad["itemData"]["text"]);
    d.address = text(&ad["itemData"]["address"]);
    d.photos = ad["images"].as_array().into_iter().flatten().filter_map(|i| i["src"].as_str()).filter(|u| u.starts_with("https://")).take(10).map(str::to_string).collect();
    // these are either inside the advert object or next to it
    let near = |key: &str| if ad[key].is_object() { &ad[key] } else { &entry[key] };
    d.views = near("views")["nb_views"].as_i64().filter(|n| *n >= 0);
    let owner = near("owner");
    let short = |v: &Value, max: usize| text(v).map(|t| t.chars().take(max).collect());
    d.seller_name = short(&owner["name"], 120);
    d.seller_since = short(&owner["dateOnSite"], 60);
    d.is_business = owner["kaspiAccount"]["isBusiness"].as_bool();
    Some(d)
}

/// Text (when `words`) and price checked here.
pub fn apply_local(items: Vec<Listing>, q: &Query, check_words: bool) -> Vec<Listing> {
    let words: Vec<String> = if check_words { q.query.as_str() } else { "" }.split_whitespace().map(crate::text::fold).collect();
    items
        .into_iter()
        .filter(|l| {
            let hay = crate::text::fold(&format!("{} {}", l.title, l.description.as_deref().unwrap_or("")));
            words.iter().all(|w| hay.contains(w.as_str()))
                && q.min_price.is_none_or(|m| l.price.is_none_or(|p| p >= m))
                && q.max_price.is_none_or(|m| l.price.is_none_or(|p| p <= m))
        })
        .collect()
}

impl OlxClient {
    async fn robots_for(&self, domain: &str, base: &str) -> Result<Arc<Robots>> {
        if let Some(r) = self.robots.lock().unwrap_or_else(|e| e.into_inner()).get(base) {
            return Ok(r.clone());
        }
        // a missing file means "everything allowed" (RFC 9309); a failure to fetch it for other reasons stops the run
        let url = format!("{base}/robots.txt");
        let (status, body) = self.get_text(domain, || self.http.get(&url)).await.map_err(|e| super::net_error("Kaspi", e))?;
        let text = if status.is_success() {
            body
        } else if status.is_client_error() && status.as_u16() != 429 {
            String::new()
        } else {
            bail!("{}", crate::errors::http_message("Kaspi robots.txt", status, ""));
        };
        let r = Arc::new(Robots::parse(&text, "olx-radars-qt"));
        self.robots.lock().unwrap_or_else(|e| e.into_inner()).insert(base.to_string(), r.clone());
        Ok(r)
    }

    /// One polite GET of a public HTML page, only if `robots.txt` allows it.
    async fn kaspi_page(&self, domain: &str, path: &str) -> Result<String> {
        // the path is checked against robots.txt exactly as it is requested: no dot segments, queries or odd characters
        if !safe_request(path) {
            bail!("{}", crate::i18n::trf("{0}: адрес запрещён правилами robots.txt площадки, запрос не отправлен", &[&domain]));
        }
        let base = self.site_base(domain)?;
        if !self.robots_for(domain, &base).await?.allowed(path) {
            bail!("{}", crate::i18n::trf("{0}: адрес запрещён правилами robots.txt площадки, запрос не отправлен", &[&domain]));
        }
        let url = format!("{base}{path}");
        let (status, body) = self.get_text(domain, || self.http.get(&url)).await.map_err(|e| super::net_error("Kaspi", e))?;
        if status.as_u16() == 404 {
            bail!("{}", crate::i18n::trf("{0}: такой страницы нет (категория, характеристика или объявление больше не существует)", &[&domain]));
        }
        if !status.is_success() {
            return Err(crate::errors::HttpError::new(status, crate::errors::http_message("Kaspi Объявления", status, "")).into());
        }
        Ok(body)
    }

    /// Category tree: the home page (cheap, one request).
    pub async fn classifieds_categories(&self, domain: &str) -> Result<Vec<Category>> {
        let html = self.kaspi_page(domain, "/").await?;
        let cats = parse_categories(&extract_state(&html)?);
        if cats.is_empty() {
            bail!("{}", crate::i18n::trf("{0}: категории не получены", &[&domain]));
        }
        Ok(cats)
    }

    /// Filters the site offers in a category (one request).
    pub async fn classifieds_filters(&self, domain: &str, category: i64, path: &str) -> Result<Vec<FilterDef>> {
        let html = self.kaspi_page(domain, &format!("/{}/", path.trim_matches('/'))).await?;
        Ok(parse_filters(&extract_state(&html)?, category))
    }

    /// The advert's own page: all its parameters and the full text (one request).
    pub async fn classifieds_ad(&self, domain: &str, url: &str) -> Result<AdDetails> {
        let path = url.split_once("/a/").map(|(_, p)| format!("/a/{}/", p.trim_end_matches('/'))).unwrap_or_default();
        let html = self.kaspi_page(domain, &path).await?;
        parse_ad(&extract_state(&html)?).ok_or_else(|| anyhow!("{}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)")))
    }

    /// One page of results (24 adverts); city, category, attributes and words are applied by the site, the price here.
    pub(crate) async fn classifieds_page(&self, q: &Query, offset: u32) -> Result<Page> {
        let page = offset / PAGE_SIZE + 1;
        let html = self.kaspi_page(&q.domain, &build_path(q, page)?).await?;
        let state = extract_state(&html)?;
        let listing = &state["pinia"]["search"]["listing"];
        let raw = listing["adverts"].as_array().map_or(0, Vec::len);
        if raw == 0 {
            return Ok(Page::default());
        }
        let trusted = check_answer(&state, q)?;
        let base = self.site_base(&q.domain)?;
        let mut items = parse_adverts(&state, &base, q.category_label.as_deref());
        let (attrs, condition) = known_attrs(&state, q);
        for l in &mut items {
            l.attrs.extend(attrs.iter().cloned());
            l.state = condition.clone();
        }
        // without a total the next page is asked for as long as this one was full
        let more = listing["count"].as_u64().map_or(raw as u32 >= PAGE_SIZE, |n| u64::from(page * PAGE_SIZE) < n);
        Ok(Page { items: apply_local(items, q, !trusted), next: more.then_some(page * PAGE_SIZE), total: listing["count"].as_u64(), read: raw as u32, ..Default::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn home() -> Value {
        json!({"pinia": {"category": {"categoriesByLevel": [
            [{"id": 5, "type": "section", "name": "Электроника", "breadcrumbs": ["elektronika"], "level": 0},
             {"id": 3, "type": "section", "name": "Детям", "breadcrumbs": ["detyam"], "level": 0}],
            [{"id": 12, "type": "section", "name": "Компьютеры", "breadcrumbs": ["elektronika", "computery"], "level": 1}],
            [{"id": 268, "type": "category", "name": "Ноутбуки", "breadcrumbs": ["elektronika", "computery", "noutbuki"], "level": 2},
             {"id": 5, "type": "category", "name": "Кофеварки", "breadcrumbs": ["elektronika", "tehnika-dlya-kuhni", "kofevarki"], "level": 2}]]}}})
    }

    #[test]
    fn section_and_category_ids_do_not_collide_and_parents_follow_the_path() {
        let cats = parse_categories(&home());
        let by = |id: i64| cats.iter().find(|c| c.id == id).unwrap();
        assert_eq!((by(SECTION_OFFSET + 5).name.as_str(), by(5).name.as_str()), ("Электроника", "Кофеварки"));
        assert_eq!(by(268).parent_id, Some(SECTION_OFFSET + 12));
        assert_eq!(by(SECTION_OFFSET + 12).parent_id, Some(SECTION_OFFSET + 5));
        assert_eq!(by(268).path, "/elektronika/computery/noutbuki");
        assert_eq!(by(268).depth, 3);
        assert_eq!(cats.len(), 5);
    }

    #[test]
    fn prices_adverts_and_local_filters() {
        assert_eq!(parse_price("78 000 ₸"), Some(78000.0));
        assert_eq!(parse_price("1\u{a0}300\u{202f}000 ₸"), Some(1_300_000.0));
        assert_eq!(parse_price("Договорная"), None);
        assert_eq!(parse_price("5 000 – 7 000 ₸"), Some(5000.0), "a range is not glued together");
        let state = json!({"pinia": {"search": {"listing": {"adverts": [
            {"id": 1, "alias": "asus-noutbuk", "title": "Ноутбук ASUS", "text": "8 ГБ, SSD", "price": "78 000 ₸", "priceType": "price", "photoNumber": 5, "appliedServices": {"up": "2026-12-26T16:35:19+05:00"}, "region": "Астана", "date": "2026-12-26T16:35:19+05:00", "photoUrl": "https://cdn.example/1.jpg", "isPromoted": false, "owner": {"name": "Secret Name", "kaspiAccount": {"isBusiness": true}}},
            {"id": 2, "alias": "", "title": "Ноутбук Acer", "text": "", "price": "Договорная", "priceType": "contract", "region": "Алматы", "date": "2026-12-26T10:00:00+05:00", "owner": {"kaspiAccount": {"isBusiness": false}}},
            {"id": 3, "title": "Чехол", "price": "1 500 ₸", "region": "Астана"},
            {"title": "no id"}]}}}});
        let all = parse_adverts(&state, "https://obyavleniya.kaspi.kz", Some("Электроника › Ноутбуки"));
        assert_eq!(all.len(), 3);
        let a = |l: &Listing, k: &str| l.attrs.iter().find(|x| x.0 == k).map(|x| x.1.clone());
        assert_eq!(all[0].attrs, [("Категория".to_string(), "Электроника › Ноутбуки".to_string())], "only the category; no seller, region, photo count or bump date");
        assert!(a(&all[1], "Категория").is_some() && all[1].price.is_none());
        assert_eq!((all[0].url.as_str(), all[0].price, all[0].currency.as_deref(), all[0].business, all[0].seller.clone()), ("https://obyavleniya.kaspi.kz/a/asus-noutbuk-1", Some(78000.0), Some("KZT"), Some(true), None), "the owner's name is not kept");
        assert_eq!((all[1].url.as_str(), all[1].price, all[1].currency.clone()), ("https://obyavleniya.kaspi.kz/a/2", None, None));
        let q = |text: &str, min: Option<f64>, max: Option<f64>| Query { query: text.into(), min_price: min, max_price: max, ..Default::default() };
        assert_eq!(apply_local(all.clone(), &q("ноутбук", None, None), true).len(), 2);
        assert_eq!(apply_local(all.clone(), &q("ноутбук asus", None, None), true).iter().map(|l| l.id).collect::<Vec<_>>(), [1]);
        assert_eq!(apply_local(all.clone(), &q("", Some(50_000.0), None), true).iter().map(|l| l.id).collect::<Vec<_>>(), [1, 2], "an ad without a price is not dropped by a price filter");
        assert_eq!(apply_local(all, &q("", None, Some(2_000.0)), true).iter().map(|l| l.id).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn state_is_read_from_the_page_without_running_javascript() {
        let html = r#"<html><script>window.__NUXT__=(function(a,b){return {pinia:{x:a,y:[b]}}}(7,"q"));</script></html>"#;
        assert_eq!(extract_state(html).unwrap(), json!({"pinia": {"x": 7, "y": ["q"]}}));
        assert!(extract_state("<html>nothing</html>").is_err());
    }

    use wiremock::{matchers::{method, path}, Mock, MockServer, ResponseTemplate};

    const ROBOTS: &str = "User-agent: *\nDisallow: /api/\nDisallow: /*?\nDisallow: /secret/\n";

    fn page(state: &str) -> String {
        format!("<html><script>window.__NUXT__=(function(){{return {state}}}());</script></html>")
    }

    #[tokio::test]
    async fn categories_and_first_page_are_read_and_robots_txt_is_obeyed() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/robots.txt")).respond_with(ResponseTemplate::new(200).set_body_string(ROBOTS)).mount(&srv).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(page(
                r#"{pinia:{category:{categoriesByLevel:[[{id:5,type:"section",name:"Электроника",breadcrumbs:["elektronika"],level:0}],[{id:268,type:"category",name:"Ноутбуки",breadcrumbs:["elektronika","noutbuki"],level:1}]]}}}"#,
            )))
            .expect(1)
            .mount(&srv)
            .await;
        Mock::given(method("GET"))
            .and(path("/elektronika/noutbuki/k--%D0%BD%D0%BE%D1%83%D1%82%D0%B1%D1%83%D0%BA/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(page(
                r#"{pinia:{search:{listing:{adverts:[{id:1,alias:"asus",title:"Ноутбук ASUS",price:"78 000 ₸",region:"Астана"},{id:2,title:"Чехол",price:"1 500 ₸"}]},category:{breadcrumbs:["elektronika","noutbuki"]}}}}"#,
            )))
            .mount(&srv)
            .await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let cats = c.classifieds_categories("obyavleniya.kaspi.kz").await.unwrap();
        assert!(cats.iter().any(|x| x.id == 268 && x.path == "/elektronika/noutbuki"));

        let mut q = Query { domain: "obyavleniya.kaspi.kz".into(), query: "ноутбук".into(), category_path: Some("/elektronika/noutbuki".into()), ..Default::default() };
        let l = c.search(&q, 0, 24).await.unwrap();
        assert_eq!(l.iter().map(|x| x.id).collect::<Vec<_>>(), [1], "the text filter is applied locally");
        // a path forbidden by robots.txt is not requested at all (no mock is mounted for it: a request would fail differently)
        q.category_path = Some("secret/x".into());
        let e = c.search(&q, 0, 24).await.unwrap_err().to_string();
        assert!(e.contains("robots.txt"), "{e}");
        // dot segments, queries and escapes are never requested, whatever robots.txt says about the literal text
        for bad in ["elektronika/../api/v1", "a//b", "a?query=1", "a%2e%2e/b", "a/./b", "a#x"] {
            q.category_path = Some(bad.into());
            assert!(c.search(&q, 0, 24).await.is_err(), "{bad}");
        }
        assert!(safe_path("/elektronika/noutbuki/") && safe_path("/") && !safe_path("elektronika") && !safe_path("/a/../b"));
        // neither words nor a category: nothing to ask for; a category without a known path is not dropped silently
        q.category_path = None;
        q.category_id = Some(268);
        assert!(c.search(&q, 0, 24).await.unwrap_err().to_string().contains("категори"));
        q.category_id = None;
        q.query = " ".into();
        assert!(c.search(&q, 0, 24).await.is_err());
    }

    fn full() -> Query {
        let city = cities::classifieds_search("шымкент")[0].id;
        Query { domain: "obyavleniya.kaspi.kz".into(), query: "Игровой  ноутбук!".into(), city_id: Some(city), category_id: Some(268), category_path: Some("/elektronika/computery/noutbuki".into()),
            attrs: vec![("filter_enum_k143[0]".into(), "asus".into()), ("filter_enum_k143[1]".into(), "hp".into()), ("filter_enum_k205[0]".into(), "used".into())], ..Default::default() }
    }

    #[test]
    fn every_filter_becomes_a_part_of_the_address() {
        let words = "k--%D0%B8%D0%B3%D1%80%D0%BE%D0%B2%D0%BE%D0%B9-%D0%BD%D0%BE%D1%83%D1%82%D0%B1%D1%83%D0%BA";
        let p = build_path(&full(), 3).unwrap();
        assert_eq!(p, format!("/shymkent/elektronika/computery/noutbuki/asus--143/hp--143/used--205/{words}/?page=3"));
        assert!(safe_request(&p) && Robots::parse(include_str!("../../fixtures/kaspi-robots.txt"), "olx-radars-qt").allowed(&p), "{p}");
        assert_eq!(build_path(&Query { query: "iphone".into(), ..Default::default() }, 1).unwrap(), "/k--iphone/");
        assert!(build_path(&Query { city_id: Some(999_999), query: "x".into(), ..Default::default() }, 1).is_err(), "an unknown city is an error, not \"all cities\"");
        assert!(build_path(&Query { attrs: vec![("filter_enum_k1[0]".into(), "a/../b".into())], ..full() }, 1).is_err());
        for bad in ["/a/?page=", "/a/?page=2&x=1", "/a/?query=1", "/a%2fb/", "/a%2e%2e/", "/a%/", "/a/?page=12345", "/a/../b/"] {
            assert!(!safe_request(bad), "{bad}");
        }
    }

    fn params_state() -> Value {
        json!({"pinia": {"search": {"query": "", "region": {"key": "kz/uko/shymkent"}, "category": {"breadcrumbs": ["elektronika", "computery", "noutbuki"]},
            "listing": {"count": 50, "adverts": [{"id": 1, "alias": "a", "title": "Lenovo", "price": "10 ₸", "region": "Шымкент"}]},
            "parameters": {"category": {
                "proizvoditel": {"label": "Производитель", "inUrl": 1, "paramId": 143, "options": [{"value": "HP", "data": {"value_en": "hp"}}, {"value": "Плохой", "data": {"value_en": "a/b"}}]},
                "sostoyanie": {"label": "Состояние", "inUrl": 1, "paramId": 205, "options": [{"value": "Б/у", "data": {"value_en": "used"}}, {"value": "Новый", "data": {"value_en": "new"}}]},
                "dostavka": {"label": "Доставка", "inUrl": 0, "paramId": 668, "options": [{"value": "Да", "data": {"value_en": "1"}}]}}}}}})
    }

    #[test]
    fn filters_of_a_category_are_offered_only_when_the_address_can_carry_them() {
        let d = parse_filters(&params_state(), 268);
        assert_eq!(d.iter().map(|x| (x.key.as_str(), x.label.as_str(), x.values.len())).collect::<Vec<_>>(), [("filter_enum_k143", "Производитель", 1), ("filter_enum_k205", "Состояние", 2)]);
        assert!(d.iter().all(|x| x.categories == [268]));
        let q = Query { attrs: vec![("filter_enum_k143[0]".into(), "hp".into()), ("filter_enum_k205[0]".into(), "used".into())], ..Default::default() };
        assert_eq!(known_attrs(&params_state(), &q), (vec![("Производитель".to_string(), "HP".to_string())], Some("used".to_string())));
    }

    #[test]
    fn a_dropped_filter_is_noticed() {
        let st = params_state();
        let ok = Query { query: String::new(), ..full() };
        assert!(!check_answer(&st, &ok).unwrap(), "no words: nothing to trust");
        let astana = cities::classifieds_search("астана")[0].id;
        assert!(check_answer(&st, &Query { city_id: Some(astana), ..ok.clone() }).unwrap_err().to_string().contains("Город"));
        assert!(check_answer(&st, &Query { category_path: Some("/transport".into()), ..ok.clone() }).is_err());
        // words may move the search to a matching section, but then no attribute can be guaranteed
        let moved = Query { query: "macbook".into(), category_path: Some("/transport".into()), attrs: vec![], ..ok.clone() };
        assert!(!check_answer(&st, &moved).unwrap());
        assert!(check_answer(&st, &Query { attrs: ok.attrs.clone(), ..moved }).is_err());
        let mut found = st.clone();
        found["pinia"]["search"]["query"] = json!("игровой ноутбук");
        assert!(check_answer(&found, &full()).unwrap(), "the site searched for the same words");
    }

    #[test]
    fn an_advert_page_gives_parameters_text_pictures_and_the_public_name_of_the_owner() {
        let st = json!({"fetch": {"x:0": {"ownerTitle": "Secret"}, "y:0": {"advert": {"owner": {"name": "Secret"}, "images": [{"src": "https://cdn.example.com/1.jpg"}, {"src": "http://x/2.jpg"}],
            "parameters": [{"name": "sostoyanie", "label": "Состояние", "value": "Б/у"}, {"name": "ram", "label": "Память", "value": 16}, {"label": "Пусто", "value": " "}],
            "itemData": {"address": null, "text": " Полный текст "}}}}});
        let d = parse_ad(&st).unwrap();
        assert_eq!(d, AdDetails { attrs: vec![("Память".into(), "16".into())], state: Some("used".into()), description: Some("Полный текст".into()), address: None, photos: vec!["https://cdn.example.com/1.jpg".into()], views: None, seller_name: Some("Secret".into()), seller_since: None, is_business: None });
        assert!(parse_ad(&json!({"fetch": {}})).is_none() && parse_ad(&json!({})).is_none());
    }

    #[test]
    fn views_and_seller_are_read_from_the_advert_or_next_to_it() {
        let views = json!({"nb_views": 42, "nb_phone_views": 7, "nb_views_private": 3});
        let owner = json!({"id": 9001, "name": "  Айдар  ", "dateOnSite": " с мая 2020 ", "phones": ["+7 700 000 00 00"], "logo": "https://cdn.example.com/logo.jpg", "kaspiAccount": {"isBusiness": false}});
        let want = AdDetails { views: Some(42), seller_name: Some("Айдар".into()), seller_since: Some("с мая 2020".into()), is_business: Some(false), ..Default::default() };
        let inside = json!({"fetch": {"a:0": {"advert": {"itemData": {}, "views": views, "owner": owner}}}});
        assert_eq!(parse_ad(&inside).unwrap(), want);
        let beside = json!({"fetch": {"a:0": {"advert": {"itemData": {}}, "views": views, "owner": owner}}});
        assert_eq!(parse_ad(&beside).unwrap(), want);
        // nothing deeper, and nothing from another part of the state
        let elsewhere = json!({"fetch": {"a:0": {"advert": {"itemData": {"views": views, "owner": owner}}, "other": {"views": views, "owner": owner}}, "b:0": {"views": views, "owner": owner}}});
        assert_eq!(parse_ad(&elsewhere).unwrap(), AdDetails::default());

        let long = json!({"fetch": {"a:0": {"advert": {"itemData": {}, "views": {"nb_views": 0}, "owner": {"name": "я".repeat(200), "dateOnSite": "д".repeat(100)}}}}});
        let d = parse_ad(&long).unwrap();
        assert_eq!((d.views, d.seller_name, d.seller_since), (Some(0), Some("я".repeat(120)), Some("д".repeat(60))));
    }

    #[test]
    fn missing_or_malformed_views_and_seller_are_left_empty() {
        for (views, owner) in [
            (json!(null), json!(null)),
            (json!({}), json!({})),
            (json!({"nb_views": "42"}), json!({"name": 5, "dateOnSite": 2020, "kaspiAccount": {"isBusiness": "true"}})),
            (json!({"nb_views": -1}), json!({"name": "   ", "dateOnSite": "", "kaspiAccount": null})),
            (json!({"nb_views": 1.5}), json!("Айдар")),
            (json!([42]), json!(["Айдар"])),
        ] {
            let st = json!({"fetch": {"a:0": {"advert": {"itemData": {}, "views": views, "owner": owner}}}});
            assert_eq!(parse_ad(&st).unwrap(), AdDetails::default(), "{st}");
        }
    }

    #[test]
    fn views_and_seller_survive_the_state_written_as_function_arguments() {
        let html = r#"<html><script>window.__NUXT__=(function(a,b,c,d,e){return {fetch:{"x:0":{advert:{itemData:{text:a},views:{nb_views:b},owner:{id:e,name:c,dateOnSite:d,kaspiAccount:{isBusiness:!0}}}}}}}("Текст",15,"Магазин Пример","2021-03-01",1));</script></html>"#;
        let want = AdDetails { description: Some("Текст".into()), views: Some(15), seller_name: Some("Магазин Пример".into()), seller_since: Some("2021-03-01".into()), is_business: Some(true), ..Default::default() };
        assert_eq!(parse_ad(&extract_state(html).unwrap()).unwrap(), want);
    }

    #[tokio::test]
    async fn pages_follow_each_other_until_the_total_and_the_price_is_checked_locally() {
        let srv = MockServer::start().await;
        Mock::given(path("/robots.txt")).respond_with(ResponseTemplate::new(200).set_body_string(include_str!("../../fixtures/kaspi-robots.txt"))).expect(1).mount(&srv).await;
        let body = |id: i64, price: &str| page(&format!(r#"{{pinia:{{search:{{query:"iphone",region:{{}},listing:{{count:30,adverts:[{{id:{id},title:"Айфон",price:"{price}"}}]}}}}}}}}"#));
        let get = |p: &str| Mock::given(method("GET")).and(path(p));
        get("/k--iphone/").and(wiremock::matchers::query_param("page", "2")).respond_with(ResponseTemplate::new(200).set_body_string(body(2, "100 ₸"))).mount(&srv).await;
        get("/k--iphone/").respond_with(ResponseTemplate::new(200).set_body_string(body(1, "900 ₸"))).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let q = Query { domain: "obyavleniya.kaspi.kz".into(), query: "iPhone".into(), max_price: Some(500.0), ..Default::default() };
        let first = c.page(&q, 0, 50).await.unwrap();
        assert_eq!((first.items.len(), first.next), (0, Some(24)), "the only advert is too expensive, but there is another page");
        let all = c.search_many(&q, 50).await.unwrap();
        // the title «Айфон» does not contain «iphone»: the site matched it, so it is trusted
        assert_eq!(all.iter().map(|l| l.id).collect::<Vec<_>>(), [2]);
    }

    /// Real site, read-only: robots.txt, the home page and one category page (3 requests). `cargo test live_kaspi -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_kaspi_classifieds() {
        let c = OlxClient::new(None, None).unwrap();
        let cats = c.classifieds_categories("obyavleniya.kaspi.kz").await.unwrap();
        assert!(cats.len() > 300, "{} nodes", cats.len());
        tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
        let leaf = cats.iter().find(|x| x.id < SECTION_OFFSET && x.path.ends_with("/noutbuki")).expect("a laptop category");
        let q = Query { domain: "obyavleniya.kaspi.kz".into(), category_id: Some(leaf.id), category_path: Some(leaf.path.clone()), ..Default::default() };
        let l = c.search(&q, 0, 24).await.unwrap();
        let defs = c.classifieds_filters(&q.domain, leaf.id, &leaf.path).await.unwrap();
        assert!(defs.iter().any(|d| d.key == "filter_enum_k205"), "{defs:?}");
        // city + category + condition + words + price, two pages
        let city = cities::classifieds_search("Алматы").iter().find(|c| c.name == "Алматы").unwrap().id;
        let all = Query { query: "ноутбук".into(), city_id: Some(city), max_price: Some(300_000.0), attrs: vec![("filter_enum_k205[0]".into(), "used".into())], ..q.clone() };
        let found = c.search_many(&all, 30).await.unwrap();
        eprintln!("{} used laptops in Almaty up to 300 000", found.len());
        assert!(found.len() > 5 && found.iter().all(|x| x.city.as_deref() == Some("Алматы") && x.state.as_deref() == Some("used") && x.price.is_none_or(|p| p <= 300_000.0)));
        let ad = c.classifieds_ad(&q.domain, &found[0].url).await.unwrap();
        assert_eq!(ad.state.as_deref(), Some("used"));
        assert!(!l.is_empty() && l.iter().all(|x| x.url.starts_with("https://obyavleniya.kaspi.kz/")), "{} adverts", l.len());
        eprintln!("{} adverts in {}", l.len(), leaf.path);
    }
}
