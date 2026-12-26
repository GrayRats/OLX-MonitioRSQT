//! Kaspi Shop (kaspi.kz/shop): a product catalogue; one product has many sellers. Requests follow the public
//! endpoints that the `kaspi-mcp-free` MCP server uses (`/yml/product-view/pl/filters`, see `PROMPT_KASPI_SHOP_RESEARCH.md`).
//! Kaspi turns away foreign and data-centre addresses (connection reset / HTTP 429): that is reported as an
//! explained error, never circumvented. The shape of the answer below comes from that source code and was not
//! confirmed against a live answer from the test network.
use crate::olx::{Category, Listing, OlxClient, Query, Sort};
use anyhow::{anyhow, bail, Result};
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
];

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
        ("text".to_string(), q.query.clone()),
        ("page".into(), page.to_string()),
        ("c".into(), q.city_id.map_or_else(|| DEFAULT_CITY.to_string(), |c| c.to_string())),
        ("ui".into(), "d".into()),
        ("sort".into(), sort_param(q.sort).into()),
    ];
    if let Some(code) = q.category_id.and_then(category_code) {
        p.push(("q".into(), format!(":category:{code}:availableInZones:Magnum_ZONE1")));
    }
    p
}

/// The public product URL (the API answers with `/p/…`, which only works under `/shop`).
fn product_url(link: Option<&str>, id: i64) -> String {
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
    let v: Value = serde_json::from_str(body).map_err(|e| anyhow!("{}: {e}", crate::i18n::tr("неожиданный ответ OLX (формат API мог измениться)")))?;
    let cards = v["data"]["cards"].as_array().ok_or_else(|| anyhow!("{}", crate::i18n::tr("неожиданный ответ OLX (формат API мог измениться)")))?;
    Ok(cards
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
                created: None,
                photos: photo.iter().cloned().collect(),
                photo,
                promoted: false,
                state: None,
                exchange: None,
                business: None,
                seller: None,
                description: None,
                attrs,
            })
        })
        .collect())
}

impl OlxClient {
    /// One page (12 products). `offset` is the number of products already read.
    pub async fn search_shop(&self, q: &Query, offset: u32) -> Result<Vec<Listing>> {
        let url = self.endpoint(&q.domain, |p| &p.api_search)?;
        let resp = self
            .http
            .get(&url)
            .query(&params(q, offset / PAGE_SIZE))
            .header("Accept", "application/json")
            .header("Referer", "https://kaspi.kz/shop/search/")
            .send()
            .await
            .map_err(|e| super::net_error("Kaspi Shop", e))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| super::net_error("Kaspi Shop", e))?;
        if status.as_u16() == 429 {
            bail!("{}", crate::i18n::tr("Kaspi Shop отклонил запрос (429): слишком частые запросы или адрес не из Казахстана. Обход блокировки не применяется"));
        }
        if !status.is_success() {
            bail!("{}", crate::errors::http_message("Kaspi Shop", status, &body));
        }
        parse_cards(&body)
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
        assert_eq!(p["q"], ":category:Notebooks:availableInZones:Magnum_ZONE1");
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
        let l = c.search(&q, 0, 12).await.unwrap();
        eprintln!("{} products, first: {} | {} | {:?} {}", l.len(), l[0].id, l[0].title, l[0].price, l[0].url);
        assert!(!l.is_empty());
    }
}
