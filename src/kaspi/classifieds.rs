//! Kaspi Объявления (obyavleniya.kaspi.kz): a classifieds board rendered on the server (Nuxt 2). Its public HTML pages carry
//! the whole application state — the category tree on the home page, the first page of adverts on a category page —
//! so nothing but those pages is needed. `robots.txt` of the site forbids `/api/*` and any URL with a query string for
//! automated clients; this adapter therefore reads only plain category pages, checks `robots.txt` before every request
//! and filters everything else (text, price) locally. Research and evidence: `PROMPT_KASPI_CLASSIFIEDS_RESEARCH.md`.
use super::{nuxt, robots::Robots};
use crate::olx::refs::{build_tree, FacetItem};
use crate::olx::{Category, Listing, OlxClient, Query};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::sync::Arc;

/// Section ids and category ids are separate number spaces on the site (`section 5` ≠ `category 5`);
/// sections are shifted so that one id is unique inside the store.
pub const SECTION_OFFSET: i64 = 100_000;

/// The `window.__NUXT__` literal of an HTML page, evaluated safely (no JavaScript is run).
pub fn extract_state(html: &str) -> Result<Value> {
    let start = html.find("window.__NUXT__=").ok_or_else(|| anyhow!("{}", crate::i18n::tr("неожиданный ответ OLX (формат API мог измениться)")))?;
    let end = html[start..].find("</script>").map_or(html.len(), |e| start + e);
    nuxt::parse_nuxt(&html[start..end]).map_err(|e| anyhow!("{}: {e}", crate::i18n::tr("неожиданный ответ OLX (формат API мог измениться)")))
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
                        created: x["date"].as_str().map(str::to_string),
                        photos: photo.iter().cloned().collect(),
                        photo,
                        promoted: x["isPromoted"].as_bool().unwrap_or(false),
                        state: None,
                        exchange: None,
                        business: x["owner"]["kaspiAccount"]["isBusiness"].as_bool(),
                        seller: None,
                        description: x["text"].as_str().map(str::to_string),
                        attrs,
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

/// Local text and price filters (the site's own would need a query string).
pub fn apply_local(items: Vec<Listing>, q: &Query) -> Vec<Listing> {
    let words: Vec<String> = q.query.split_whitespace().map(crate::text::fold).collect();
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
    async fn robots_for(&self, base: &str) -> Result<Arc<Robots>> {
        if let Some(r) = self.robots.lock().unwrap_or_else(|e| e.into_inner()).get(base) {
            return Ok(r.clone());
        }
        // a missing file means "everything allowed" (RFC 9309); a failure to fetch it for other reasons stops the run
        let resp = self.http.get(format!("{base}/robots.txt")).send().await.map_err(|e| super::net_error("Kaspi", e))?;
        let text = if resp.status().is_success() {
            resp.text().await.unwrap_or_default()
        } else if resp.status().is_client_error() {
            String::new()
        } else {
            bail!("{}", crate::errors::http_message("Kaspi robots.txt", resp.status(), ""));
        };
        let r = Arc::new(Robots::parse(&text, "olx-radar"));
        self.robots.lock().unwrap_or_else(|e| e.into_inner()).insert(base.to_string(), r.clone());
        Ok(r)
    }

    /// One polite GET of a public HTML page, only if `robots.txt` allows it.
    async fn kaspi_page(&self, domain: &str, path: &str) -> Result<String> {
        // the path is checked against robots.txt exactly as it is requested: no dot segments, queries or odd characters
        if !safe_path(path) {
            bail!("{}", crate::i18n::trf("{0}: адрес запрещён правилами robots.txt площадки, запрос не отправлен", &[&domain]));
        }
        let base = self.site_base(domain)?;
        if !self.robots_for(&base).await?.allowed(path) {
            bail!("{}", crate::i18n::trf("{0}: адрес запрещён правилами robots.txt площадки, запрос не отправлен", &[&domain]));
        }
        let resp = self.http.get(format!("{base}{path}")).send().await.map_err(|e| super::net_error("Kaspi", e))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| super::net_error("Kaspi", e))?;
        if !status.is_success() {
            bail!("{}", crate::errors::http_message("Kaspi Объявления", status, ""));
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

    /// First page of a category (24 adverts), filtered locally. Only one page exists for this source.
    pub async fn search_classifieds(&self, q: &Query, offset: u32) -> Result<Vec<Listing>> {
        if offset > 0 {
            return Ok(vec![]);
        }
        let Some(path) = q.category_path.as_deref().filter(|p| !p.is_empty()) else {
            bail!("{}", crate::i18n::tr("Для Kaspi Объявлений выберите категорию"));
        };
        let html = self.kaspi_page(&q.domain, &format!("/{}/", path.trim_matches('/'))).await?;
        let base = self.site_base(&q.domain)?;
        Ok(apply_local(parse_adverts(&extract_state(&html)?, &base, q.category_label.as_deref()), q))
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
        assert_eq!(apply_local(all.clone(), &q("ноутбук", None, None)).len(), 2);
        assert_eq!(apply_local(all.clone(), &q("ноутбук asus", None, None)).iter().map(|l| l.id).collect::<Vec<_>>(), [1]);
        assert_eq!(apply_local(all.clone(), &q("", Some(50_000.0), None)).iter().map(|l| l.id).collect::<Vec<_>>(), [1, 2], "an ad without a price is not dropped by a price filter");
        assert_eq!(apply_local(all, &q("", None, Some(2_000.0))).iter().map(|l| l.id).collect::<Vec<_>>(), [2, 3]);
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
            .and(path("/elektronika/noutbuki/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(page(
                r#"{pinia:{search:{listing:{adverts:[{id:1,alias:"asus",title:"Ноутбук ASUS",price:"78 000 ₸",region:"Астана"},{id:2,title:"Чехол",price:"1 500 ₸"}]}}}}"#,
            )))
            .expect(1)
            .mount(&srv)
            .await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let cats = c.classifieds_categories("obyavleniya.kaspi.kz").await.unwrap();
        assert!(cats.iter().any(|x| x.id == 268 && x.path == "/elektronika/noutbuki"));

        let mut q = Query { domain: "obyavleniya.kaspi.kz".into(), query: "ноутбук".into(), category_path: Some("/elektronika/noutbuki".into()), ..Default::default() };
        let l = c.search(&q, 0, 24).await.unwrap();
        assert_eq!(l.iter().map(|x| x.id).collect::<Vec<_>>(), [1], "the text filter is applied locally");
        assert!(c.search(&q, 24, 24).await.unwrap().is_empty(), "there is only one page");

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
        // a category is mandatory
        q.category_path = None;
        assert!(c.search(&q, 0, 24).await.is_err());
    }

    /// Real site, read-only: robots.txt, the home page and one category page (3 requests). `cargo test live_kaspi -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_kaspi_classifieds() {
        let c = OlxClient::new(None, None).unwrap();
        let cats = c.classifieds_categories("obyavleniya.kaspi.kz").await.unwrap();
        assert!(cats.len() > 300, "{} nodes", cats.len());
        tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
        let leaf = cats.iter().find(|x| x.id < SECTION_OFFSET && x.path.contains("noutbuk")).expect("a laptop category");
        let q = Query { domain: "obyavleniya.kaspi.kz".into(), category_id: Some(leaf.id), category_path: Some(leaf.path.clone()), ..Default::default() };
        let l = c.search(&q, 0, 24).await.unwrap();
        assert!(!l.is_empty() && l.iter().all(|x| x.url.starts_with("https://obyavleniya.kaspi.kz/")), "{} adverts", l.len());
        eprintln!("{} adverts in {}", l.len(), leaf.path);
    }
}
