//! Kaspi Shop (kaspi.kz/shop): a product catalogue; one product has many sellers. Requests follow the public
//! endpoints that the `kaspi-mcp-free` MCP server uses (`/yml/product-view/pl/filters`, see `PROMPT_KASPI_SHOP_RESEARCH.md`).
//! Kaspi turns away foreign and data-centre addresses (connection reset / HTTP 429): that is reported as an
//! explained error, never circumvented. Checked live in December 2026: `…/pl/filters` serves pages 0 and 1 only (HTTP 400
//! from page 2 on), the pages after that come from `…/pl/results`, whose `data` is the bare list of cards. A price range in
//! the request is ignored by the server, so the price is checked here.
use crate::olx::attrs::{Choice, FilterDef, SHOP_KEY_PREFIX};
use crate::olx::{Category, Listing, OlxClient, Page, Query, Sort};
use anyhow::{anyhow, Result};
use serde_json::Value;

/// Astana (`kaspi.kz/shop/nur-sultan/`); the default when no city is chosen.
pub const DEFAULT_CITY: &str = "710000000";
/// Cards per page (fixed by the site).
pub const PAGE_SIZE: u32 = 12;

/// Top-level catalogue codes seen in public code that uses the same endpoint (not a complete tree).
pub const CATEGORIES: &[(&str, &str)] = &[
    ("Computers", "Компьютеры"),
    ("Notebooks", "Ноутбуки"),
    ("TV_Audio", "ТВ, Аудио, Видео"),
    ("Home equipment", "Бытовая техника"),
    ("Construction and repair", "Строительство и ремонт"),
    ("Furniture", "Мебель"),
    ("Home", "Товары для дома и дачи"),
    ("Fashion", "Одежда"),
    ("Shoes", "Обувь"),
    ("Fashion accessories", "Аксессуары"),
    ("Jewelry and Bijouterie", "Украшения"),
    ("Car goods", "Автотовары"),
    ("Child goods", "Детские товары"),
    ("Sports and outdoors", "Спорт и туризм"),
    ("Leisure", "Досуг, книги"),
    ("Pet goods", "Товары для животных"),
    ("Beauty care", "Красота и здоровье"),
    ("Pharmacy", "Аптека"),
    ("Office and school supplies", "Канцтовары"),
    ("Gifts and party supplies", "Подарки и праздники"),
    // ids are positions: only ever append
    ("Smartphones and gadgets", "Телефоны и гаджеты"),
    ("Smartphones", "Смартфоны"),
];

/// Bounds of the attribute list of a category.
const MAX_GROUPS: usize = 40;
const MAX_ROWS: usize = 200;

/// Catalogue as a flat list of categories (ids are positions in [`CATEGORIES`], from 1).
pub fn categories() -> Vec<Category> {
    CATEGORIES.iter().enumerate().map(|(i, (code, name))| Category { id: i as i64 + 1, parent_id: None, name: (*name).into(), path: (*code).into(), depth: 1 }).collect()
}

pub fn category_code(id: i64) -> Option<&'static str> {
    usize::try_from(id.checked_sub(1)?).ok().and_then(|i| CATEGORIES.get(i)).map(|c| c.0)
}

fn sort_param(s: Sort) -> &'static str {
    match s {
        Sort::Newest => "created-desc",
        Sort::PriceAsc => "price-asc",
        Sort::PriceDesc => "price-desc",
        Sort::Relevance => "relevance",
    }
}

/// Query parameters of one page.
pub fn params(q: &Query, page: u32) -> Vec<(String, String)> {
    let mut p = vec![
        ("page".to_string(), page.to_string()),
        ("c".into(), q.city_id.map_or_else(|| DEFAULT_CITY.to_string(), |c| c.to_string())),
        ("ui".into(), "d".into()),
        ("sort".into(), sort_param(q.sort).into()),
    ];
    // an empty `text` makes the site answer with a redirect and no products
    if !q.query.is_empty() {
        p.push(("text".into(), q.query.clone()));
    }
    if let Some(code) = q.category_id.and_then(category_code) {
        // attribute rows carry their own `:<filter id>:<value>`
        let attrs: String = q.attrs.iter().map(|(k, v)| format!(":{k}:{v}")).collect();
        p.push(("q".into(), format!(":category:{code}{attrs}")));
    }
    p
}

/// The public product URL (the API answers with `/p/…`, which only works under `/shop`).
fn product_url(link: Option<&str>, id: i64) -> String {
    // `?c=<city>` is the city of the request, not a part of the product's address
    let link = link.map(|l| l.split(['?', '#']).next().unwrap_or(l));
    match link {
        Some(l) if l.starts_with("http") => l.to_string(),
        Some(l) if l.starts_with("/p/") => format!("https://kaspi.kz/shop{l}"),
        Some(l) => format!("https://kaspi.kz{l}"),
        None => format!("https://kaspi.kz/shop/p/-{id}/"),
    }
}

/// A text field of a card that may be a string, a number or an object with a name.
fn text_of(v: &Value) -> Option<String> {
    let t = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        // a chain of categories, the most specific one last
        Value::Array(a) => return a.iter().rev().find_map(text_of),
        Value::Object(o) => ["name", "title", "label"].iter().find_map(|k| o.get(*k)?.as_str())?.to_string(),
        _ => return None,
    };
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// What a search card tells about a product (brand, category, rating, reviews). The seller, discount and bonus prices and delivery are left out.
fn card_attrs(c: &Value) -> Vec<(String, String)> {
    let mut a: Vec<(String, String)> = vec![];
    let mut put = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            a.push((k.to_string(), v));
        }
    };
    put("Бренд", text_of(&c["brand"]));
    put("Категория", text_of(&c["category"]));
    put("Рейтинг", c["rating"].as_f64().map(|r| format!("{r:.1}")));
    put("Отзывов", c["reviewsQuantity"].as_i64().map(|n| n.to_string()));
    a
}

pub fn parse_cards(body: &str) -> Result<Vec<Listing>> {
    Ok(parse_page(body)?.items)
}

/// The usable cards of a page; `read` counts all cards it had.
fn parse_page(body: &str) -> Result<Page> {
    let v: Value = serde_json::from_str(body).map_err(|e| anyhow!("{}: {e}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)")))?;
    let cards = v["data"]["cards"].as_array().or_else(|| v["data"].as_array()).ok_or_else(|| anyhow!("{}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)")))?;
    let items: Vec<Listing> = cards
        .iter()
        .filter_map(|c| {
            let id = c["id"].as_i64().or_else(|| c["id"].as_str()?.parse().ok())?;
            let price = c["unitSalePrice"].as_f64().or_else(|| c["unitPrice"].as_f64());
            let photo = c["previewImages"][0].as_object().and_then(|i| ["medium", "large", "small"].iter().find_map(|k| i.get(*k)?.as_str())).map(str::to_string);
            let attrs = card_attrs(c);
            Some(Listing {
                id,
                title: c["title"].as_str()?.to_string(),
                url: product_url(c["shopLink"].as_str(), id),
                price,
                currency: price.map(|_| "KZT".to_string()),
                price_local: price,
                city: None,
                address: None,
                // when the product appeared in the catalogue: tells a new product from an old one that moved up
                created: c["createdTime"].as_str().filter(|t| chrono::DateTime::parse_from_rfc3339(t).is_ok()).map(str::to_string),
                refreshed: None,
                photos: photo.iter().cloned().collect(),
                photo,
                promoted: false,
                state: None,
                exchange: None,
                business: None,
                seller: None,
                description: None,
                attrs,
                realty: None,
            })
        })
        .collect();
    Ok(Page { read: cards.len() as u32, total: v["data"]["total"].as_u64(), items, ..Default::default() })
}

/// The attribute filters of a category, from `data.filters` of the search answer. The price has its own fields and
/// the sellers list is not a property of a product. A row's id is `:<filter id>:<value>`.
pub fn parse_filters(body: &str, category: i64) -> Result<Vec<FilterDef>> {
    let failed = || anyhow!("{}", crate::i18n::trf("{0}: список характеристик не получен (формат ответа мог измениться)", &[&"Kaspi Shop"]));
    let v: Value = serde_json::from_str(body).map_err(|_| failed())?;
    let groups = v["data"]["filters"].as_array().ok_or_else(failed)?;
    let text = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let mut seen = std::collections::HashSet::new();
    let defs: Vec<FilterDef> = groups
        .iter()
        .filter_map(|g| {
            let id = g["id"].as_str().filter(|id| !id.is_empty() && !id.contains(':') && !matches!(*id, "price" | "allMerchants"))?;
            let prefix = format!(":{id}:");
            let values: Vec<Choice> = g["rows"]
                .as_array()?
                .iter()
                .filter_map(|r| {
                    let value = r["id"].as_str()?.strip_prefix(&prefix).filter(|v| !v.trim().is_empty() && !v.contains(':'))?;
                    Some(Choice { label: text(&r["title"])?, value: value.to_string() })
                })
                .take(MAX_ROWS)
                .collect();
            let label = text(&g["title"])?;
            (!values.is_empty() && seen.insert(id)).then(|| FilterDef { key: format!("{SHOP_KEY_PREFIX}{id}"), kind: "enum".into(), ui: "select".into(), label, unit: text(&g["unit"]), values, categories: vec![category], ranges: vec![], order: 0 })
        })
        .take(MAX_GROUPS)
        .enumerate()
        .map(|(i, d)| FilterDef { order: i as i64, ..d })
        .collect();
    // a category of the shop always has at least the brand: nothing usable means the answer was not understood
    if defs.is_empty() {
        return Err(failed());
    }
    Ok(defs)
}

/// Is the price inside the wanted range? A card without a price is kept: it cannot be judged.
fn price_fits(l: &Listing, q: &Query) -> bool {
    l.price.is_none_or(|p| q.min_price.is_none_or(|m| p >= m) && q.max_price.is_none_or(|m| p <= m))
}

impl OlxClient {
    /// One request to the shop; a refusal for too many requests is explained and never worked around.
    async fn shop_get(&self, domain: &str, url: &str, query: &[(String, String)]) -> Result<(reqwest::StatusCode, String)> {
        let build = || self.http.get(url).query(query).header("Accept", "application/json").header("Referer", "https://kaspi.kz/shop/search/");
        let (status, body) = self.get_text(domain, build).await.map_err(|e| super::net_error("Kaspi Shop", e))?;
        if status.as_u16() == 429 {
            return Err(crate::errors::HttpError::new(status, crate::i18n::tr("Kaspi Shop отклонил запрос (429): слишком частые запросы или адрес не из Казахстана. Обход блокировки не применяется")).into());
        }
        Ok((status, body))
    }

    /// The attribute filters of one category (one request, without search words, for the default city).
    pub async fn shop_filters(&self, domain: &str, category: i64) -> Result<Vec<FilterDef>> {
        let url = self.endpoint(domain, |p| &p.api_search)?;
        let q = Query { domain: domain.to_string(), category_id: Some(category), sort: Sort::Relevance, ..Default::default() };
        let (status, body) = self.shop_get(domain, &url, &params(&q, 0)).await?;
        if !status.is_success() {
            return Err(crate::errors::HttpError::new(status, crate::errors::http_message("Kaspi Shop", status, &body)).into());
        }
        parse_filters(&body, category)
    }

    /// One page (12 products) with the price checked locally. `offset` is the number of products already read.
    pub(crate) async fn shop_page(&self, q: &Query, offset: u32) -> Result<Page> {
        let page = offset / PAGE_SIZE;
        // the first two pages come from the search endpoint, the rest from the endpoint the site itself scrolls with
        let url = if page < 2 { self.endpoint(&q.domain, |p| &p.api_search)? } else { self.endpoint(&q.domain, |p| &p.api_meta)? };
        let (status, body) = self.shop_get(&q.domain, &url, &params(q, page)).await?;
        if status.as_u16() == 400 && page > 0 {
            return Ok(Page::default()); // the server has no such page: the results end here
        }
        if !status.is_success() {
            return Err(crate::errors::HttpError::new(status, crate::errors::http_message("Kaspi Shop", status, &body)).into());
        }
        let mut p = parse_page(&body)?;
        p.items.retain(|l| price_fits(l, q));
        p.next = (p.read > 0).then_some((page + 1) * PAGE_SIZE);
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_codes_survive_extreme_ids() {
        assert_eq!((category_code(1), category_code(0), category_code(i64::MIN), category_code(i64::MAX)), (Some("Computers"), None, None, None));
    }

    #[test]
    fn cards_become_listings_with_a_working_public_link() {
        let body = r#"{"data":{"total":2,"limit":12,"cards":[
          {"id":"101","title":"Ноутбук X","brand":"Acme","unitSalePrice":250000,"unitPrice":260000,"rating":4.75,"reviewsQuantity":31,"bestMerchant":"Shop A","shopLink":"/p/noutbuk-x-101/","previewImages":[{"medium":"https://img/1.jpg"}]},
          {"id":102,"title":"Чехол","unitPrice":1500,"shopLink":"https://kaspi.kz/shop/p/chehol-102/"},
          {"title":"no id"}]}}"#;
        let l = parse_cards(body).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].id, l[0].price, l[0].currency.as_deref(), l[0].url.as_str()), (101, Some(250000.0), Some("KZT"), "https://kaspi.kz/shop/p/noutbuk-x-101/"));
        assert_eq!(l[0].photo.as_deref(), Some("https://img/1.jpg"));
        let a = |i: usize, k: &str| l[i].attrs.iter().find(|x| x.0 == k).map(|x| x.1.clone());
        assert_eq!((a(0, "Бренд").as_deref(), a(0, "Рейтинг").as_deref(), a(0, "Отзывов").as_deref(), a(0, "Бренд").as_deref().map(|_| "")), (Some("Acme"), Some("4.8"), Some("31"), Some("")));
        assert!(l[0].attrs.iter().all(|x| !x.0.contains("скидк") && !x.0.contains("бонус")), "no discount or bonus prices");
        assert!(l[1].attrs.is_empty(), "nothing is invented for a bare card");
        assert_eq!((l[1].price, l[1].url.as_str()), (Some(1500.0), "https://kaspi.kz/shop/p/chehol-102/"));
        assert!(parse_cards("{}").is_err() && parse_cards("<html>").is_err());
    }

    #[test]
    fn request_parameters_and_category_codes() {
        let q = Query { domain: "kaspi.kz".into(), query: "ноутбук".into(), category_id: Some(2), sort: Sort::PriceAsc, ..Default::default() };
        let p: std::collections::HashMap<_, _> = params(&q, 3).into_iter().collect();
        assert_eq!((p["text"].as_str(), p["page"].as_str(), p["sort"].as_str(), p["c"].as_str()), ("ноутбук", "3", "price-asc", DEFAULT_CITY));
        assert_eq!(p["q"], ":category:Notebooks");
        assert!(!params(&Query::default(), 0).iter().any(|x| x.0 == "q"));
        assert_eq!((category_code(1), category_code(0), category_code(999)), (Some("Computers"), None, None));
        assert_eq!(categories().len(), CATEGORIES.len());
    }

    use wiremock::{matchers::{method, path, query_param}, Mock, MockServer, ResponseTemplate};

    fn q(cat: Option<i64>) -> Query {
        Query { domain: "kaspi.kz".into(), query: "ноутбук".into(), category_id: cat, ..Default::default() }
    }

    #[tokio::test]
    async fn search_sends_the_documented_parameters_and_returns_cards() {
        let srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/yml/product-view/pl/filters"))
            .and(query_param("text", "ноутбук"))
            .and(query_param("page", "1"))
            .and(query_param("c", DEFAULT_CITY))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":{"cards":[{"id":"7","title":"Ноутбук","unitPrice":1000,"shopLink":"/p/x-7/"}]}}"#))
            .expect(1)
            .mount(&srv)
            .await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let l = c.search(&q(None), 12, 12).await.unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, 7);
    }

    #[tokio::test]
    async fn a_card_that_fails_to_parse_does_not_shift_the_next_page() {
        let srv = MockServer::start().await;
        let page0 = r#"{"data":{"cards":[{"id":"1","title":"A","unitPrice":1},{"title":"no id"}]}}"#;
        let page1 = r#"{"data":{"cards":[{"id":"2","title":"B","unitPrice":2}]}}"#;
        Mock::given(method("GET")).and(query_param("page", "0")).respond_with(ResponseTemplate::new(200).set_body_string(page0)).expect(1).mount(&srv).await;
        Mock::given(method("GET")).and(query_param("page", "1")).respond_with(ResponseTemplate::new(200).set_body_string(page1)).expect(1).mount(&srv).await;
        Mock::given(method("GET")).and(query_param("page", "2")).respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":{"cards":[]}}"#)).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let ids: Vec<i64> = c.search_many(&q(None), 50).await.unwrap().iter().map(|l| l.id).collect();
        assert_eq!(ids, [1, 2]);
    }

    #[tokio::test]
    async fn deep_pages_use_the_other_endpoint_the_price_is_checked_here_and_400_ends_the_list() {
        let srv = MockServer::start().await;
        let get = |p: &str, n: &str| Mock::given(method("GET")).and(path(p)).and(query_param("page", n));
        let ok = |b: &str| ResponseTemplate::new(200).set_body_string(b);
        get("/yml/product-view/pl/filters", "0").respond_with(ok(r#"{"data":{"cards":[{"id":"1","title":"A","unitPrice":100,"category":["Телефоны","Смартфоны"],"createdTime":"2026-01-02T03:04:05.000Z","shopLink":"/p/a-1/?c=710000000"},{"id":"2","title":"B","unitPrice":900}]}}"#)).expect(1).mount(&srv).await;
        get("/yml/product-view/pl/filters", "1").respond_with(ok(r#"{"data":{"cards":[{"id":"3","title":"C","unitPrice":901}]}}"#)).expect(1).mount(&srv).await;
        get("/yml/product-view/pl/results", "2").respond_with(ok(r#"{"data":[{"id":"4","title":"D","unitPrice":200}]}"#)).expect(1).mount(&srv).await;
        get("/yml/product-view/pl/results", "3").respond_with(ResponseTemplate::new(400)).expect(1).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let l = c.search_many(&Query { max_price: Some(500.0), ..q(None) }, 50).await.unwrap();
        assert_eq!(l.iter().map(|x| x.id).collect::<Vec<_>>(), [1, 4], "a page emptied by the price filter does not end the search");
        assert_eq!(l[0].url, "https://kaspi.kz/shop/p/a-1/");
        assert_eq!((l[0].attrs[0].1.as_str(), l[0].created.as_deref()), ("Смартфоны", Some("2026-01-02T03:04:05.000Z")));
        // a refusal of the very first page is an error, not an empty result
        let bad = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(400)).mount(&bad).await;
        assert!(OlxClient::new(None, Some(bad.uri())).unwrap().search(&q(None), 0, 12).await.is_err());
    }

    #[tokio::test]
    async fn a_429_is_reported_and_not_worked_around() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(429)).expect(1).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let e = c.search(&q(None), 0, 12).await.unwrap_err().to_string();
        assert!(e.contains("429"), "{e}");
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// Real site: one page of shop search. `cargo test --lib live_kaspi_shop -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_kaspi_shop() {
        let c = OlxClient::new(None, None).unwrap();
        let q = Query { domain: "kaspi.kz".into(), query: "iphone 15".into(), ..Default::default() };
        let l = c.search_many(&Query { max_price: Some(600_000.0), ..q.clone() }, 30).await.unwrap();
        assert!(l.len() >= 24 && l.iter().filter_map(|x| x.price).all(|p| p <= 600_000.0), "{} products", l.len());
        eprintln!("{} products, first: {} | {} | {:?} {}", l.len(), l[0].id, l[0].title, l[0].price, l[0].url);
        assert!(!l.is_empty());
    }
}
