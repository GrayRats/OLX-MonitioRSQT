//! Kaspi Shop reviews and sellers of one product. Both are the read-only queries the public product page makes.
//! Who wrote a review (name, order number) is never read.
use crate::olx::OlxClient;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// answers are untrusted input: what is kept is bounded
const MAX_ITEMS: usize = 100;
const MAX_TEXT: usize = 5_000;
const MAX_NAME: usize = 120;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub date: Option<String>,
    pub rating: Option<u8>,
    pub plus: Option<String>,
    pub minus: Option<String>,
    pub text: Option<String>,
    pub merchant: Option<String>,
}

/// Figures of all reviews of the product, as the site counts them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub average: Option<f64>,
    pub total: u64,
    /// 4 and 5 stars.
    pub positive: u64,
    /// 3 stars.
    pub neutral: u64,
    /// 1 and 2 stars.
    pub negative: u64,
    /// Index 0 is one star.
    pub by_rating: [u64; 5],
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reviews {
    pub summary: Option<Summary>,
    pub items: Vec<Review>,
    /// How many reviews have a written comment.
    pub with_text: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Offers {
    pub total: Option<u64>,
    pub items: Vec<Offer>,
    /// Pages read so far. Not derived from `items`: sellers without a name or a price and repeats are left out of those.
    #[serde(default)]
    pub pages: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub merchant: String,
    pub price: f64,
    pub rating: Option<f64>,
    pub reviews: Option<u64>,
    pub delivery_days: Option<i64>,
}

// only the listed fields are deserialised, so the author and the order number never enter the program
#[derive(Deserialize)]
struct RawReviews {
    data: Vec<RawReview>,
    #[serde(default)]
    summary: Value,
    #[serde(default, rename = "groupSummary")]
    groups: Value,
}

#[derive(Deserialize)]
struct RawReview {
    #[serde(default)]
    date: Value,
    #[serde(default)]
    rating: Value,
    #[serde(default)]
    comment: Value,
    #[serde(default)]
    merchant: Value,
}

fn text(v: &Value, max: usize) -> Option<String> {
    let t: String = v.as_str()?.trim().chars().take(max).collect();
    (!t.is_empty()).then_some(t)
}

fn unexpected(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{}: {e}", crate::i18n::tr("не удалось разобрать ответ сервера"))
}

fn summary(statistic: &Value) -> Option<Summary> {
    let mut by_rating = [0u64; 5];
    let list = statistic.as_array().filter(|l| !l.is_empty())?;
    for s in list {
        // a broken entry would make every total wrong: better no summary at all
        let (rate, count) = (s["rate"].as_u64()?, s["count"].as_u64()?);
        let slot = by_rating.get_mut(usize::try_from(rate.checked_sub(1)?).ok()?)?;
        *slot = slot.checked_add(count)?;
    }
    let total = by_rating.iter().try_fold(0u64, |a, n| a.checked_add(*n))?;
    let stars: f64 = by_rating.iter().zip(1u8..).map(|(n, r)| *n as f64 * f64::from(r)).sum();
    Some(Summary {
        average: (total > 0).then(|| stars / total as f64),
        total,
        positive: by_rating[3] + by_rating[4],
        neutral: by_rating[2],
        negative: by_rating[0] + by_rating[1],
        by_rating,
    })
}

pub fn parse_reviews(body: &str) -> Result<Reviews> {
    let raw: RawReviews = serde_json::from_str(body).map_err(unexpected)?;
    let items = raw
        .data
        .iter()
        .take(MAX_ITEMS)
        .map(|r| Review {
            date: text(&r.date, MAX_NAME),
            rating: r.rating.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| (1..=5).contains(n)),
            plus: text(&r.comment["plus"], MAX_TEXT),
            minus: text(&r.comment["minus"], MAX_TEXT),
            text: text(&r.comment["text"], MAX_TEXT),
            merchant: text(&r.merchant["name"], MAX_NAME),
        })
        .collect();
    let with_text = raw.groups.as_array().and_then(|g| g.iter().find(|g| g["id"] == "COMMENT")).and_then(|g| g["total"].as_u64());
    Ok(Reviews { summary: summary(&raw.summary["statistic"]), items, with_text })
}

/// A seller without a name or a price is left out.
fn offer(o: &Value) -> Option<Offer> {
    let kind = o["deliveryType"].as_str();
    Some(Offer {
        merchant: text(&o["merchantName"], MAX_NAME)?,
        price: o["price"].as_f64().filter(|p| *p > 0.0)?,
        rating: o["merchantRating"].as_f64().filter(|r| *r > 0.0),
        reviews: o["merchantReviewsQuantity"].as_u64(),
        // What is stated, nothing derived from dates. The offer's own "today / tomorrow" comes first: an express option
        // says 0 days even when the offer itself promises tomorrow.
        delivery_days: match o["deliveryDuration"].as_str() {
            Some("TODAY") => Some(0),
            Some("TOMORROW") => Some(1),
            _ => kind.and_then(|k| o["deliveryOptions"][k]["deliveryDays"].as_i64()).filter(|d| *d >= 0),
        },
    })
}

pub fn parse_offers(body: &str) -> Result<Offers> {
    let v: Value = serde_json::from_str(body).map_err(unexpected)?;
    let list = v["offers"].as_array().ok_or_else(|| unexpected("offers"))?;
    Ok(Offers { total: v["total"].as_u64().or_else(|| v["offersCount"].as_u64()), items: list.iter().take(MAX_ITEMS).filter_map(offer).collect(), pages: 0 })
}

/// The body of a successful answer; refusals and failures become explained errors.
fn accepted(got: std::result::Result<(reqwest::StatusCode, String), reqwest::Error>) -> Result<String> {
    let (status, body) = got.map_err(|e| super::net_error("Kaspi Shop", e))?;
    if status.as_u16() == 429 {
        bail!("{}", crate::i18n::tr("Kaspi Shop отклонил запрос (429): слишком частые запросы или адрес не из Казахстана. Обход блокировки не применяется"));
    }
    if !status.is_success() {
        bail!("{}", crate::errors::http_message("Kaspi Shop", status, &body));
    }
    Ok(body)
}

impl OlxClient {
    /// The most popular written reviews of a product (at most `limit`) and the figures of all of them.
    pub async fn shop_reviews(&self, domain: &str, id: i64, limit: u32) -> Result<Reviews> {
        let url = format!("{}/yml/review-view/api/v1/reviews/product/{id}", self.site_base(domain)?);
        let query = [("filter", "COMMENT".to_string()), ("sort", "POPULARITY".into()), ("limit", limit.to_string()), ("withAgg", "true".into())];
        let build = || self.http.get(&url).query(&query).header("Accept", "application/json").header("Referer", "https://kaspi.kz/shop/search/");
        parse_reviews(&accepted(self.get_text(domain, build).await)?)
    }

    /// One page (5 sellers, from 0) of the sellers of a product in `city`.
    pub async fn shop_offers(&self, domain: &str, id: i64, city: Option<i64>, page: u32) -> Result<Offers> {
        let url = format!("{}/yml/offer-view/offers/{id}", self.site_base(domain)?);
        let city = city.map_or_else(|| super::shop::DEFAULT_CITY.to_string(), |c| c.to_string());
        let body = serde_json::json!({"cityId": city, "id": id.to_string(), "merchantUID": "", "limit": 5, "page": page, "sort": true});
        let build = || self.http.post(&url).json(&body).header("Accept", "application/json").header("Referer", "https://kaspi.kz/shop/search/");
        parse_offers(&accepted(self.get_text(domain, build).await)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::{body_json, header, method, path, query_param}, Mock, MockServer, ResponseTemplate};

    const REVIEWS: &str = include_str!("../../fixtures/kaspi-reviews.json");
    const OFFERS: &str = include_str!("../../fixtures/kaspi-offers.json");

    #[test]
    fn reviews_with_the_figures_of_all_of_them() {
        let r = parse_reviews(REVIEWS).unwrap();
        assert_eq!(r.summary, Some(Summary { average: Some(3.9), total: 20, positive: 14, neutral: 3, negative: 3, by_rating: [2, 1, 3, 5, 9] }));
        assert_eq!(r.with_text, Some(7));
        assert_eq!(r.items[0], Review { date: Some("01.02.2026".into()), rating: Some(5), plus: Some("тихий".into()), minus: None, text: Some("Хорошая вещь".into()), merchant: Some("Лавка А".into()) });
        assert_eq!(r.items[1], Review::default());
    }

    #[test]
    fn who_wrote_a_review_is_not_kept() {
        let out = serde_json::to_string(&parse_reviews(REVIEWS).unwrap()).unwrap();
        assert!(REVIEWS.contains("Тестовый Автор") && REVIEWS.contains("ORDER-TEST"));
        for secret in ["Тестовый Автор", "ORDER-TEST", "author", "orderNumber"] {
            assert!(!out.contains(secret), "{secret}");
        }
    }

    #[test]
    fn without_statistic_there_is_no_summary_and_broken_answers_are_errors() {
        for body in [r#"{"data":[{"rating":5}]}"#, r#"{"data":[],"summary":{"global":4.9}}"#, r#"{"data":[],"summary":{"statistic":[]}}"#, r#"{"data":[],"summary":{"statistic":[{"rate":9,"count":1}]}}"#, r#"{"data":[],"summary":{"statistic":[{"rate":5}]}}"#] {
            let r = parse_reviews(body).unwrap();
            assert_eq!((r.summary, r.with_text), (None, None), "{body}");
        }
        assert_eq!(parse_reviews(r#"{"data":[],"summary":{"statistic":[{"rate":5,"count":0}]}}"#).unwrap().summary.and_then(|s| s.average), None);
        for body in ["", "<html>", "{}", r#"{"data":null}"#, r#"{"data":[1]}"#] {
            assert!(parse_reviews(body).is_err(), "{body}");
        }
    }

    #[test]
    fn sellers_with_only_what_is_stated() {
        let o = parse_offers(OFFERS).unwrap();
        assert_eq!(o.total, Some(9));
        assert_eq!(
            o.items,
            [
                Offer { merchant: "Лавка А".into(), price: 1000.0, rating: Some(4.8), reviews: Some(30), delivery_days: Some(2) },
                Offer { merchant: "Лавка Б".into(), price: 1100.0, rating: None, reviews: None, delivery_days: Some(1) },
                Offer { merchant: "Лавка В".into(), price: 1200.0, rating: None, reviews: None, delivery_days: None },
            ]
        );
        assert_eq!(parse_offers(r#"{"offers":[]}"#).unwrap(), Offers::default());
        for body in ["", "<html>", "{}", r#"{"offers":1}"#] {
            assert!(parse_offers(body).is_err(), "{body}");
        }
    }

    #[tokio::test]
    async fn the_requests_are_those_of_the_product_page() {
        let srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/yml/review-view/api/v1/reviews/product/101"))
            .and(query_param("filter", "COMMENT"))
            .and(query_param("sort", "POPULARITY"))
            .and(query_param("limit", "10"))
            .and(query_param("withAgg", "true"))
            .and(header("Accept", "application/json"))
            .and(header("Referer", "https://kaspi.kz/shop/search/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(REVIEWS))
            .expect(1)
            .mount(&srv)
            .await;
        Mock::given(method("POST"))
            .and(path("/yml/offer-view/offers/101"))
            .and(header("Accept", "application/json"))
            .and(header("Referer", "https://kaspi.kz/shop/search/"))
            .and(body_json(serde_json::json!({"cityId": super::super::shop::DEFAULT_CITY, "id": "101", "merchantUID": "", "limit": 5, "page": 1, "sort": true})))
            .respond_with(ResponseTemplate::new(200).set_body_string(OFFERS))
            .expect(1)
            .mount(&srv)
            .await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        assert_eq!(c.shop_reviews("kaspi.kz", 101, 10).await.unwrap().items.len(), 2);
        assert_eq!(c.shop_offers("kaspi.kz", 101, None, 1).await.unwrap().items.len(), 3);
    }

    #[tokio::test]
    async fn a_429_is_reported_and_not_retried() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(429)).expect(1).mount(&srv).await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(429)).expect(1).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        for e in [c.shop_reviews("kaspi.kz", 1, 5).await.unwrap_err(), c.shop_offers("kaspi.kz", 1, Some(750_000_000), 0).await.unwrap_err()] {
            assert!(e.to_string().contains("429"), "{e}");
        }
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// Real site: reviews and sellers of the first product found. `cargo test --lib live_kaspi_reviews -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_kaspi_reviews() {
        let c = OlxClient::new(None, None).unwrap();
        let q = crate::olx::Query { domain: "kaspi.kz".into(), query: "iphone 15".into(), ..Default::default() };
        let id = c.search_many(&q, 1).await.unwrap()[0].id;
        let r = c.shop_reviews("kaspi.kz", id, 5).await.unwrap();
        let o = c.shop_offers("kaspi.kz", id, None, 0).await.unwrap();
        eprintln!("{:?}, {} reviews loaded, {:?} sellers", r.summary, r.items.len(), o.total);
        assert!(r.summary.is_some() && !o.items.is_empty());
    }
}
