//! Client for the public OLX JSON API (olx.pl/ua/ro/bg/pt/kz/uz share one schema).
//! olx.ba (own API) and olx.com.br (HTML scraping) are NOT supported.
use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

pub mod attrs;
pub mod profile;
pub mod refs;
pub use refs::{Category, City};

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36";

/// Upper bound of result pages fetched for one search run.
const MAX_PAGES: usize = 20;

pub fn valid_domain(d: &str) -> bool {
    profile::registry().get(d).is_some()
}

/// All configured marketplaces (embedded + user profiles).
pub fn domains() -> Vec<String> {
    profile::registry().domains()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Newest,
    PriceAsc,
    PriceDesc,
    Relevance,
}
impl Sort {
    pub fn api(self) -> &'static str {
        match self {
            Sort::Newest => "created_at:desc",
            Sort::PriceAsc => "filter_float_price:asc",
            Sort::PriceDesc => "filter_float_price:desc",
            Sort::Relevance => "relevance:desc",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "price_asc" => Sort::PriceAsc,
            "price_desc" => Sort::PriceDesc,
            "relevance" => Sort::Relevance,
            _ => Sort::Newest,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub domain: String,
    pub query: String,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    pub city_id: Option<i64>,
    pub distance: Option<i64>,
    pub category_id: Option<i64>,
    pub region_id: Option<i64>,
    /// `new` / `used` — sent to the API only when exactly one is selected.
    pub states: Vec<String>,
    /// `private` / `business`.
    pub seller: Option<String>,
    /// Category attributes already serialised as API query pairs (`filter_enum_model[0]`, `filter_float_motor_year:from`, …).
    pub attrs: Vec<(String, String)>,
    /// Kaspi Объявления: path of the chosen category page (filled by the core from the stored tree).
    pub category_path: Option<String>,
    /// Kaspi Объявления: readable chain of the chosen category (`Электроника › Компьютеры › Ноутбуки`), shown as an ad parameter.
    pub category_label: Option<String>,
    pub sort: Sort,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Listing {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub price: Option<f64>,
    pub currency: Option<String>,
    /// Price in the marketplace's own currency: OLX's converted value when the ad is priced in
    /// another unit (e.g. olx.uz `UYE`), otherwise equal to `price`. Server price filters use this.
    pub price_local: Option<f64>,
    pub city: Option<String>,
    /// What the ad says about the place beyond the city (district), when the source gives it.
    pub address: Option<String>,
    pub created: Option<String>, // RFC3339
    /// When the seller last renewed the ad (RFC3339). OLX orders its "newest" results by this, not by `created`.
    pub refreshed: Option<String>,
    pub photo: Option<String>,
    /// All photo URLs (400x300), first one equals `photo`.
    pub photos: Vec<String>,
    pub promoted: bool,
    /// Raw OLX state key: new / used / damaged / refurbished.
    pub state: Option<String>,
    /// `Some(true)` only when the ad itself says it is an exchange offer; `None` = unknown.
    pub exchange: Option<bool>,
    pub business: Option<bool>,
    pub seller: Option<String>,
    pub description: Option<String>,
    /// The ad's own parameters as `(name, value)` (rooms, area, floor, brand…); price, condition and exchange are separate fields.
    pub attrs: Vec<(String, String)>,
    /// Typed facts of a real estate ad (rooms, area, floor…); `None` for everything else.
    pub realty: Option<crate::realty::Facts>,
}

#[derive(Deserialize)]
struct Resp {
    data: Vec<Offer>,
    #[serde(default)]
    metadata: Meta,
    #[serde(default)]
    links: Option<Links>,
}
#[derive(Deserialize)]
struct Links {
    #[serde(default, rename = "self")]
    this: Option<Link>,
    #[serde(default)]
    next: Option<Link>,
}
#[derive(Deserialize)]
struct Link {
    href: String,
}
impl Link {
    fn offset(&self) -> Option<u32> {
        self.href.split(['?', '&']).find_map(|p| p.strip_prefix("offset="))?.parse().ok()
    }
}
#[derive(Deserialize, Default)]
struct Meta {
    #[serde(default)]
    /// Positions in `data` (not ids) of the promoted ads. They come on top of `limit`.
    promoted: Vec<usize>,
    #[serde(default)]
    total_elements: Option<u64>,
}
#[derive(Deserialize)]
struct Offer {
    id: i64,
    title: String,
    url: String,
    #[serde(default)]
    created_time: Option<String>,
    #[serde(default)]
    last_refresh_time: Option<String>,
    #[serde(default)]
    params: Vec<Param>,
    #[serde(default)]
    location: Option<Loc>,
    #[serde(default)]
    photos: Vec<Photo>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    business: Option<bool>,
    #[serde(default)]
    offer_type: Option<String>,
    #[serde(default)]
    user: Option<User>,
    #[serde(default)]
    category: Option<Cat>,
    #[serde(default)]
    map: Option<MapPos>,
}
#[derive(Deserialize)]
struct Cat {
    #[serde(default)]
    id: Option<i64>,
}
#[derive(Deserialize)]
struct MapPos {
    lat: Option<f64>,
    lon: Option<f64>,
}
#[derive(Deserialize)]
struct User {
    #[serde(default)]
    name: Option<String>,
}
#[derive(Deserialize)]
struct Param {
    key: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    value: serde_json::Value,
}
#[derive(Deserialize)]
struct Loc {
    city: Option<Named>,
    #[serde(default)]
    district: Option<Named>,
}
#[derive(Deserialize)]
struct Named {
    name: String,
}
#[derive(Deserialize)]
struct Photo {
    link: String,
}

pub fn parse_response(body: &str) -> Result<Vec<Listing>> {
    Ok(parse_page(body)?.items)
}

/// One answer. [`Page::next`] is what the server itself names as the next page; `None` with `links` present is the end.
fn parse_page(body: &str) -> Result<Page> {
    let r: Resp = serde_json::from_str(body).with_context(|| crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)"))?;
    let promoted = r.metadata.promoted;
    let total = r.metadata.total_elements;
    let next = r.links.as_ref().and_then(|l| l.next.as_ref()?.offset());
    let paged = r.links.is_some_and(|l| l.this.is_some());
    let items: Vec<Listing> = r
        .data
        .into_iter()
        .enumerate()
        .map(|(i, o)| {
            let (mut price, mut currency, mut state, mut price_local) = (None, None, None, None);
            let mut exchange = (o.offer_type.as_deref() == Some("exchange")).then_some(true);
            for p in &o.params {
                match p.key.as_str() {
                    "price" => {
                        price = p.value.get("value").and_then(|v| v.as_f64());
                        currency = p.value.get("currency").and_then(|v| v.as_str()).map(String::from);
                        price_local = p.value.get("converted_value").and_then(|v| v.as_f64()).or(price);
                    }
                    "state" => state = p.value.get("key").and_then(|v| v.as_str()).map(String::from),
                    // Only an explicit exchange parameter counts; the API has no universal field.
                    "exchange" => exchange = Some(p.value.get("key").and_then(|v| v.as_str()).map(|k| k != "no").unwrap_or(true)),
                    _ => {}
                }
            }
            let attrs = param_attrs(&o.params);
            let (city, district) = o.location.map_or((None, None), |l| (l.city, l.district));
            let realty = crate::realty::facts::from_olx(
                o.category.and_then(|c| c.id),
                o.params.iter().map(|p| (p.key.as_str(), &p.value)),
                district.as_ref().map(|d| d.name.as_str()),
                o.map.and_then(|m| m.lat.zip(m.lon)),
                chrono::Datelike::year(&chrono::Utc::now()) as u16,
            );
            Listing {
                promoted: promoted.contains(&i),
                id: o.id,
                title: o.title,
                url: o.url,
                price,
                currency,
                price_local,
                city: city.map(|c| c.name),
                address: district.map(|d| d.name).filter(|d| !d.trim().is_empty()),
                created: o.created_time,
                refreshed: o.last_refresh_time,
                photos: o.photos.iter().map(|p| p.link.replace("{width}x{height}", "800x600")).collect(),
                photo: o.photos.first().map(|p| p.link.replace("{width}x{height}", "400x300")),
                state,
                exchange,
                business: o.business,
                seller: o.user.and_then(|u| u.name),
                description: o.description,
                attrs,
                realty,
            }
        })
        .collect();
    let read = items.iter().filter(|l| !l.promoted).count() as u32;
    Ok(Page { items, next, total, read, paged })
}

/// Readable `(name, value)` pairs of the ad's parameters (bounded: an ad is untrusted input).
fn param_attrs(params: &[Param]) -> Vec<(String, String)> {
    params
        .iter()
        // price, condition and exchange are separate fields; the seller type says nothing about the item
        .filter(|p| !matches!(p.key.as_str(), "price" | "state" | "exchange" | "private_business"))
        .filter_map(|p| {
            let name = p.name.as_deref().map(str::trim).filter(|n| !n.is_empty())?;
            let v = &p.value;
            let text = v.get("label").and_then(|x| x.as_str()).filter(|t| !t.trim().is_empty()).map(str::to_string)
                .or_else(|| v.get("value").and_then(|x| x.as_f64()).map(|n| n.to_string()))
                .or_else(|| v.get("key").and_then(|x| x.as_str()).map(str::to_string))
                .or_else(|| v.as_str().map(str::to_string))?;
            let text = text.trim();
            (!text.is_empty()).then(|| (name.chars().take(80).collect(), text.chars().take(160).collect()))
        })
        .take(40)
        .collect()
}

/// One page of results and where the next one starts (`None` = the source has nothing more).
#[derive(Debug, Clone, Default)]
pub struct Page {
    pub items: Vec<Listing>,
    pub next: Option<u32>,
    /// How many results the site says there are.
    pub total: Option<u64>,
    /// Results of this page on the site: without promoted extras, before any local check.
    pub read: u32,
    /// The answer says itself where the next page is (or that there is none).
    pub(crate) paged: bool,
}

/// OLX shows only this many results of one request, whatever the real number is.
pub const MAX_OFFSET: u32 = 1000;

#[derive(Clone)]
pub struct OlxClient {
    pub(crate) http: Client,
    /// Pause between reference-data requests (politeness towards production OLX).
    pub ref_delay: Duration,
    /// First pause of the controlled retries (see [`crate::retry`]).
    pub retry_base: Duration,
    /// Spacing of requests per site.
    pace: std::sync::Arc<crate::retry::Pace>,
    /// Overrides `https://www.<domain>` (tests).
    base_override: Option<String>,
    /// `robots.txt` of the sources that need it (Kaspi Объявления), by base URL.
    pub(crate) robots: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<crate::kaspi::robots::Robots>>>>,
}


impl OlxClient {
    pub fn new(proxy: Option<&str>, base_override: Option<String>) -> Result<Self> {
        let mut b = Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(30))
            .gzip(true)
            .brotli(true);
        if let Some(p) = proxy.filter(|p| !p.is_empty()) {
            b = b.proxy(reqwest::Proxy::all(p).map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("неверный адрес прокси: {0}", &[&e.without_url()])))?);
        }
        // a mock server (tests) needs no politeness
        let retry_base = Duration::from_millis(if base_override.is_some() { 10 } else { 2000 });
        Ok(Self { http: b.build()?, ref_delay: Duration::from_millis(1000), retry_base, pace: Default::default(), base_override, robots: Default::default() })
    }

    /// Endpoint for `domain` rendered from its profile (`kind` picks the template).
    pub(crate) fn endpoint(&self, domain: &str, kind: fn(&profile::Profile) -> &str) -> Result<String> {
        let reg = profile::registry();
        match reg.get(domain) {
            Some(p) => p.endpoint(kind(p), self.base_override.as_deref()),
            None => bail!("{}", profile::domain_error(domain)),
        }
    }

    /// Like [`endpoint`](Self::endpoint) for endpoints built by a profile method (they need the base override too).
    pub(crate) fn endpoint_with(&self, domain: &str, f: fn(&profile::Profile, Option<&str>) -> Result<String>) -> Result<String> {
        match profile::registry().get(domain) {
            Some(p) => f(p, self.base_override.as_deref()),
            None => bail!("{}", profile::domain_error(domain)),
        }
    }

    /// Site root of `domain` (the test override replaces it), without a trailing slash.
    pub(crate) fn site_base(&self, domain: &str) -> Result<String> {
        match profile::registry().get(domain) {
            Some(p) => Ok(match &self.base_override {
                Some(b) => b.trim_end_matches('/').to_string(),
                None => p.site_url()?.trim_end_matches('/').to_string(),
            }),
            None => bail!("{}", profile::domain_error(domain)),
        }
    }

    pub(crate) fn kind_of(&self, domain: &str) -> profile::SourceKind {
        profile::registry().get(domain).map(|p| p.kind).unwrap_or_default()
    }

    /// GET with controlled retries and a minimum gap between requests to the same site. Returns `(status, body)`.
    pub(crate) async fn get_text(&self, domain: &str, build: impl Fn() -> reqwest::RequestBuilder) -> std::result::Result<(reqwest::StatusCode, String), reqwest::Error> {
        if self.base_override.is_none() {
            let gap = match self.kind_of(domain) {
                profile::SourceKind::Olx => Duration::from_millis(700),
                // `Crawl-delay: 10` in the site's robots.txt
                profile::SourceKind::KaspiShop => Duration::from_secs(10),
                profile::SourceKind::KaspiClassifieds => Duration::from_millis(1500),
            };
            self.pace.turn(domain, gap).await;
        }
        crate::retry::fetch(self.retry_base, build).await
    }

    pub async fn search(&self, q: &Query, offset: u32, limit: u32) -> Result<Vec<Listing>> {
        Ok(self.page(q, offset, limit).await?.items)
    }

    /// One page of results, starting at `offset` (always 0 or a value returned as [`Page::next`]).
    pub async fn page(&self, q: &Query, offset: u32, limit: u32) -> Result<Page> {
        match self.kind_of(&q.domain) {
            profile::SourceKind::KaspiShop => return self.shop_page(q, offset).await,
            profile::SourceKind::KaspiClassifieds => return self.classifieds_page(q, offset).await,
            profile::SourceKind::Olx => {}
        }
        let mut params: Vec<(String, String)> = vec![
            ("query".into(), q.query.clone()),
            ("offset".into(), offset.to_string()),
            ("limit".into(), limit.min(50).to_string()),
            ("sort_by".into(), q.sort.api().into()),
        ];
        if let Some(v) = q.min_price {
            params.push(("filter_float_price:from".into(), v.to_string()));
        }
        if let Some(v) = q.max_price {
            params.push(("filter_float_price:to".into(), v.to_string()));
        }
        if let Some(v) = q.city_id {
            params.push(("city_id".into(), v.to_string()));
            if let Some(d) = q.distance {
                params.push(("distance".into(), d.to_string()));
            }
        }
        if let Some(v) = q.category_id {
            params.push(("category_id".into(), v.to_string()));
        }
        if let Some(v) = q.region_id {
            params.push(("region_id".into(), v.to_string()));
        }
        // both states selected == no restriction
        if q.states.len() == 1 {
            params.push(("filter_enum_state[0]".into(), q.states[0].clone()));
        }
        if let Some(v) = q.seller.as_deref().filter(|v| matches!(*v, "private" | "business")) {
            params.push(("owner_type".into(), v.into()));
        }
        params.extend(q.attrs.iter().cloned());
        let url = self.endpoint(&q.domain, |p| &p.api_search)?;
        let (status, body) = self.get_text(&q.domain, || self.http.get(&url).query(&params)).await.map_err(|e| anyhow::anyhow!("OLX: {}", crate::errors::net_message(e)))?;
        if !status.is_success() {
            return Err(crate::errors::HttpError::new(status, crate::errors::http_message("OLX", status, &body)).into());
        }
        let mut page = parse_page(&body)?;
        // promoted ads are extras: counting them as results would skip as many regular ones
        let next = page.next.or_else(|| (!page.paged && page.read > 0).then_some(offset + page.read));
        page.next = next.filter(|n| *n > offset && *n < MAX_OFFSET);
        Ok(page)
    }

    /// Fetch up to `max` listings, paginating.
    pub async fn search_many(&self, q: &Query, max: u32) -> Result<Vec<Listing>> {
        let mut out: Vec<Listing> = Vec::new();
        let mut offset = 0;
        // hard stop as well: a server that ignores `offset` (or keeps returning promoted ads) must not trap us
        for _ in 0..MAX_PAGES {
            if (out.len() as u32) >= max {
                break;
            }
            let Page { items, next, .. } = self.page(q, offset, 50).await?;
            let before = out.len();
            let empty = items.is_empty();
            for l in items {
                if !out.iter().any(|x| x.id == l.id) {
                    out.push(l);
                }
            }
            if out.len() == before && !empty {
                break; // a whole page of already-seen listings: nothing more to learn
            }
            // a page may be empty only because the local filters dropped everything on it
            match next {
                Some(n) => offset = n,
                None => break,
            }
        }
        out.truncate(max as usize);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Shapes seen on olx.kz (30.12.2026); invented values.
    const FLAT_BODY: &str = r#"{"data":[
      {"id":1,"title":"a","url":"u","category":{"id":2982,"type":"real_estate"},"map":{"lat":43.2,"lon":76.9,"zoom":13},
       "location":{"city":{"name":"Алматы"},"district":{"name":"Бостандыкский р-н"}},
       "params":[{"key":"price","name":"Цена","value":{"value":30000000,"currency":"KZT"}},
         {"key":"obshayaploshad","name":"Общая площадь","value":{"key":"57","label":"57 "}},
         {"key":"kolichestvokomnat","name":"Количество комнат","value":{"key":["2"],"label":"2"}},
         {"key":"etazh","name":"Этаж","value":{"key":"4","label":"4 "}}]},
      {"id":2,"title":"b","url":"u","category":{"id":37,"type":"goods"},"params":[{"key":"obshayaploshad","value":{"key":"57"}}]},
      {"id":3,"title":"c","url":"u","params":[]}],"metadata":{}}"#;

    #[test]
    fn real_estate_ads_get_typed_facts_and_other_ads_do_not() {
        let l = parse_response(FLAT_BODY).unwrap();
        let f = l[0].realty.as_ref().expect("a flat for sale");
        assert_eq!((f.rooms, f.area_m2, f.floor, f.floors), (Some(2), Some(57.0), Some(4), None));
        assert_eq!((f.district.as_deref(), f.lat, f.lon), (Some("Бостандыкский р-н"), Some(43.2), Some(76.9)));
        assert!(l[1].realty.is_none() && l[2].realty.is_none(), "another category or none: no facts");
    }

    #[test]
    fn the_ads_own_parameters_are_kept_as_name_value_pairs() {
        let body = r#"{"data":[{"id":1,"title":"a","url":"u","params":[
          {"key":"price","name":"Цена","value":{"value":100,"currency":"KZT"}},
          {"key":"state","name":"Состояние","value":{"key":"used","label":"Б/у"}},
          {"key":"rooms","name":"Количество комнат","type":"select","value":{"key":"2","label":"2"}},
          {"key":"m","name":"Общая площадь","type":"input","value":{"key":"54","label":"54 м²"}},
          {"key":"floor","name":"Этаж","value":{"value":5}},
          {"key":"noname","value":{"label":"x"}},
          {"key":"empty","name":"Пусто","value":{"label":" "}}]}],"metadata":{}}"#;
        let l = parse_response(body).unwrap();
        assert_eq!(l[0].attrs, [("Количество комнат".to_string(), "2".to_string()), ("Общая площадь".into(), "54 м²".into()), ("Этаж".into(), "5".into())]);
        assert_eq!((l[0].price, l[0].state.as_deref()), (Some(100.0), Some("used")));
    }

    #[test]
    fn parses_real_fixtures() {
        for d in domains().iter().filter(|d| profile::registry().get(d).is_some_and(|p| p.kind == profile::SourceKind::Olx)) {
            let body = std::fs::read_to_string(format!("{}/fixtures/{d}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let l = parse_response(&body).unwrap_or_else(|e| panic!("{d}: {e}"));
            assert!(!l.is_empty(), "{d}");
            assert!(l.iter().all(|x| x.id > 0 && !x.url.is_empty()), "{d}");
            assert!(l.iter().any(|x| x.price.is_some()), "{d} has no prices");
            assert!(l.iter().filter(|x| x.price.is_some()).all(|x| x.price_local.is_some()), "{d}: price_local missing");
        }
    }
}

#[cfg(test)]
mod attrs_search_tests {
    use super::*;
    use wiremock::{matchers::{method, path, query_param}, Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn attributes_travel_as_the_api_expects_and_plain_searches_are_unchanged() {
        let srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/offers"))
            .and(query_param("filter_enum_model[0]", "camry"))
            .and(query_param("filter_float_motor_year:from", "2015"))
            .and(query_param("category_id", "1107"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": [], "metadata": {}})))
            .expect(1)
            .mount(&srv)
            .await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let attrs = vec![crate::olx::attrs::AttrFilter { key: "filter_enum_model".into(), values: vec!["camry".into()], ..Default::default() }, crate::olx::attrs::AttrFilter { key: "filter_float_motor_year".into(), from: Some(2015.0), ..Default::default() }];
        let q = Query { domain: "olx.kz".into(), query: "toyota".into(), category_id: Some(1107), attrs: crate::olx::attrs::query_params(&attrs, Some(1107)), ..Default::default() };
        c.search(&q, 0, 10).await.unwrap();
        // without attributes the request carries none of them
        let plain = Query { domain: "olx.kz".into(), query: "toyota".into(), category_id: Some(1107), ..Default::default() };
        let plain_srv = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": [], "metadata": {}}))).mount(&plain_srv).await;
        OlxClient::new(None, Some(plain_srv.uri())).unwrap().search(&plain, 0, 10).await.unwrap();
        let url = plain_srv.received_requests().await.unwrap()[0].url.to_string();
        assert!(!url.contains("filter_enum") && !url.contains("motor_year"), "{url}");
    }

    // multi-thread: a body this large needs the mock server and the client to run on separate threads
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_filter_catalogue_is_fetched_from_the_profile_endpoint() {
        let srv = MockServer::start().await;
        let body = std::fs::read_to_string(format!("{}/fixtures/olx.kz.filters.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        Mock::given(method("GET")).and(path("/api/v1/offers/metadata/filters/")).respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json")).expect(1).mount(&srv).await;
        let cl = OlxClient::new(None, Some(srv.uri())).unwrap();
        let defs = cl.fetch_filter_catalog("olx.kz").await.unwrap();
        assert!(defs.len() >= 8, "{}", defs.len());
        for d in ["olx.pl", "olx.ua", "olx.ro", "olx.bg", "olx.pt", "olx.uz"] {
            assert!(profile::registry().get(d).unwrap().filters_endpoint(None).unwrap().ends_with("/api/v1/offers/metadata/filters/"), "{d}");
        }
    }
}

#[cfg(test)]
mod paging_tests {
    use super::*;
    use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn a_server_that_ignores_offset_cannot_trap_the_client() {
        let srv = MockServer::start().await;
        let page = serde_json::json!({"data": [
            {"id": 1, "title": "a", "url": "u", "params": []}, {"id": 2, "title": "b", "url": "u", "params": []}], "metadata": {}});
        Mock::given(path("/api/v1/offers")).respond_with(ResponseTemplate::new(200).set_body_json(page)).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let q = Query { domain: "olx.pl".into(), query: "q".into(), ..Default::default() };
        let got = tokio::time::timeout(Duration::from_secs(20), c.search_many(&q, 100)).await.expect("must terminate").unwrap();
        assert_eq!(got.len(), 2, "duplicates are not collected twice");
        assert_eq!(srv.received_requests().await.unwrap().len(), 2, "stops after the first page that adds nothing new");
    }
}

#[cfg(test)]
mod conversion_tests {
    use super::*;
    #[test]
    fn price_local_uses_converted_value_for_foreign_units() {
        let body = r#"{"data":[
          {"id":1,"title":"a","url":"u","params":[{"key":"price","value":{"value":225,"currency":"UYE","converted_value":2715277.5,"converted_currency":"UZS"}}]},
          {"id":2,"title":"b","url":"u","params":[{"key":"price","value":{"value":500000,"currency":"UZS","converted_value":null}}]}],"metadata":{}}"#;
        let l = parse_response(body).unwrap();
        assert_eq!((l[0].price, l[0].price_local), (Some(225.0), Some(2715277.5)));
        assert_eq!((l[1].price, l[1].price_local), (Some(500000.0), Some(500000.0)));
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// `cargo test -- --ignored live` — hits the real OLX API.
    /// Live (read-only): the real catalogue of every market parses, and a brand + year filter is accepted by the server.
    #[tokio::test]
    #[ignore = "contacts live OLX"]
    async fn live_filter_catalog_and_attribute_search() {
        let c = OlxClient::new(None, None).unwrap();
        for d in ["olx.kz", "olx.pl", "olx.ua", "olx.uz", "olx.ro", "olx.bg", "olx.pt"] {
            let defs = c.fetch_filter_catalog(d).await.unwrap();
            assert!(defs.len() > 100, "{d}: {}", defs.len());
            assert!(defs.iter().all(|x| !x.categories.is_empty()));
            eprintln!("{d}: {} definitions", defs.len());
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
        let defs = c.fetch_filter_catalog("olx.kz").await.unwrap();
        let brand = defs.iter().find(|d| d.key == "filter_enum_mobile_phone_manufacturer").expect("phone brands");
        let apple = brand.values.iter().find(|v| v.label == "Apple").expect("Apple").value.clone();
        let q = |attrs: Vec<(String, String)>| Query { domain: "olx.kz".into(), query: String::new(), category_id: Some(44), attrs, ..Default::default() };
        let ok = c.search(&q(attrs::query_params(&[attrs::AttrFilter { key: brand.key.clone(), values: vec![apple], ..Default::default() }], Some(44))), 0, 5).await.unwrap();
        assert!(!ok.is_empty());
        // the server refuses a filter that does not belong to the category with HTTP 400
        let e = c.search(&q(vec![("filter_enum_bogus[0]".into(), "1".into())]), 0, 5).await.unwrap_err().to_string();
        assert!(e.contains("400") || e.contains("filter_enum_bogus"), "{e}");
    }

    /// What paging looks like on the real site: totals, promoted ads on top of `limit`, dates, the last offset. Six requests.
    /// `cargo test --lib live_paging_facts -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "contacts live OLX"]
    async fn live_paging_facts() {
        let c = OlxClient::new(None, None).unwrap();
        let url = c.endpoint("olx.kz", |p| &p.api_search).unwrap();
        let mut seen = std::collections::HashMap::new();
        for (offset, query) in [(0u32, "iphone"), (50, "iphone"), (65, "iphone"), (950, "iphone"), (1000, "iphone"), (0, "")] {
            let p = [("query", query.to_string()), ("offset", offset.to_string()), ("limit", "50".into()), ("sort_by", "created_at:desc".into()), ("region_id", "8".into()), ("category_id", "85".into())];
            let (status, body) = c.get_text("olx.kz", || c.http.get(&url).query(&p)).await.unwrap();
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let data = v["data"].as_array().cloned().unwrap_or_default();
            let dup = data.iter().filter(|o| seen.insert(o["id"].as_i64(), offset).is_some()).count();
            let mut meta = v["metadata"].clone();
            meta.as_object_mut().map(|m| m.remove("adverts"));
            let day = |o: &serde_json::Value, k: &str| o[k].as_str().unwrap_or("-").chars().take(16).collect::<String>();
            let dates: Vec<_> = data.iter().map(|o| format!("{}/{}", day(o, "created_time"), day(o, "last_refresh_time"))).collect();
            eprintln!("offset {offset} «{query}» {status}: {} offers, {dup} seen before, meta {}", data.len(), meta.to_string().chars().take(500).collect::<String>());
            eprintln!("  links {}", v["links"].to_string().chars().take(300).collect::<String>());
            eprintln!("  created/refreshed: {:?} … {:?}", &dates[..dates.len().min(18)], dates.last());
            if !status.is_success() { eprintln!("  {}", body.chars().take(300).collect::<String>()); }
        }
    }

    /// Real flats of olx.kz: the facts are read from the live answer and a pool of one page can be compared. Two requests.
    /// `cargo test --lib live_flat_facts -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "contacts live OLX"]
    async fn live_flat_facts() {
        let c = OlxClient::new(None, None).unwrap();
        for (category, deal) in [(2982, crate::realty::Deal::Sale), (2979, crate::realty::Deal::RentLong)] {
            let q = Query { domain: "olx.kz".into(), query: String::new(), category_id: Some(category), ..Default::default() };
            let ads = c.search(&q, 0, 50).await.unwrap();
            let facts: Vec<_> = ads.iter().filter_map(|l| l.realty.as_ref()).collect();
            let have = |f: fn(&crate::realty::Facts) -> bool| facts.iter().filter(|x| f(x)).count();
            eprintln!(
                "{category}: {} ads, {} with facts; rooms {}, area {}, floor {}, floors {}, year {}, district {}, position {}",
                ads.len(), facts.len(), have(|f| f.rooms.is_some()), have(|f| f.area_m2.is_some()), have(|f| f.floor.is_some()), have(|f| f.floors.is_some()),
                have(|f| f.year_built.is_some()), have(|f| f.district.is_some()), have(|f| f.lat.is_some())
            );
            assert_eq!(facts.len(), ads.len(), "every ad of the category has facts");
            assert!(facts.iter().all(|f| f.deal == Some(deal)));
            assert!(have(|f| f.area_m2.is_some()) * 10 >= facts.len() * 8, "the area is stated by most ads");
            assert!(facts.iter().filter_map(|f| f.area_m2).all(|a| (10.0..=1000.0).contains(&a)));
            let pool = crate::realty::Pool::new(
                ads.iter()
                    .map(|l| crate::realty::Ad {
                        key: format!("olx.kz:{}", l.id),
                        deal,
                        rooms: l.realty.as_ref().and_then(|f| f.rooms),
                        area_m2: l.realty.as_ref().and_then(|f| f.area_m2),
                        price: l.price,
                        currency: l.currency.clone(),
                        city: l.city.clone(),
                        district: l.address.clone(),
                        market: l.realty.as_ref().and_then(|f| f.market.clone()),
                        floor: l.realty.as_ref().and_then(|f| f.floor),
                        floors: l.realty.as_ref().and_then(|f| f.floors),
                        photo: l.photo.clone(),
                        title: l.title.clone(),
                        published: l.created.clone(),
                        ..Default::default()
                    })
                    .collect(),
            );
            eprintln!("  pool of {} ads after copies were set aside", pool.len());
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
    }

    #[tokio::test]
    #[ignore]
    async fn live_search_filters_and_city() {
        let c = OlxClient::new(None, None).unwrap();
        let city = c.lookup_city("olx.pl", "Kraków").await.unwrap().expect("city");
        assert_eq!(city.name, "Kraków");
        let q = Query { domain: "olx.pl".into(), query: "rower".into(), min_price: Some(300.0), max_price: Some(800.0), city_id: Some(city.id), distance: Some(20), ..Default::default() };
        let r = c.search(&q, 0, 20).await.unwrap();
        assert!(!r.is_empty());
        assert!(r.iter().filter_map(|l| l.price).all(|p| (300.0..=800.0).contains(&p)));
        // paged fetch used for the first (silent) run: more than one page, no duplicates, and it terminates
        let many = c.search_many(&Query { domain: "olx.pl".into(), query: "rower".into(), ..Default::default() }, 60).await.unwrap();
        let ids: std::collections::HashSet<i64> = many.iter().map(|l| l.id).collect();
        assert!(many.len() > 50 && many.len() <= 60 && ids.len() == many.len(), "{} listings, {} unique", many.len(), ids.len());
    }

    /// Verifies the profile claims on every real marketplace: reference data and server-side
    /// price / condition / region filters. `cargo test live_all_domains -- --ignored --test-threads=1`
    #[tokio::test]
    #[ignore]
    async fn live_all_domains() {
        let cities = [("olx.pl", "Warszawa"), ("olx.ua", "\u{41a}\u{438}\u{457}\u{432}"), ("olx.ro", "Bucure"), ("olx.bg", "\u{421}\u{43e}\u{444}\u{438}\u{44f}"), ("olx.pt", "Lisboa"), ("olx.kz", "\u{410}\u{43b}\u{43c}\u{430}"), ("olx.uz", "\u{422}\u{430}\u{448}")];
        let c = OlxClient::new(None, None).unwrap();
        for (d, city) in cities {
            let pause = || tokio::time::sleep(Duration::from_millis(1000));
            let found = c.search_cities(d, city).await.unwrap_or_else(|e| panic!("{d} cities: {e}"));
            assert!(!found.is_empty(), "{d}: no cities for {city}");
            pause().await;
            let roots = c.root_categories(d).await.unwrap_or_else(|e| panic!("{d} categories: {e}"));
            assert!(roots.len() >= 5 && roots.iter().all(|r| r.depth == 1), "{d}: {} roots", roots.len());
            pause().await;
            let base = Query { domain: d.into(), query: "iphone".into(), ..Default::default() };
            // price ranges that make sense in each local currency
            let (lo, hi) = match d {
                "olx.uz" => (1_000_000.0, 20_000_000.0),
                "olx.kz" => (30_000.0, 600_000.0),
                "olx.ua" => (1_000.0, 30_000.0),
                _ => (100.0, 1000.0),
            };
            let priced = c.search(&Query { min_price: Some(lo), max_price: Some(hi), ..base.clone() }, 0, 30).await.unwrap_or_else(|e| panic!("{d} price: {e}"));
            assert!(!priced.is_empty(), "{d}: no priced results");
            assert!(priced.iter().filter_map(|l| l.price_local).all(|p| (lo..=hi).contains(&p)), "{d}: price filter ignored");
            pause().await;
            let new = c.search(&Query { states: vec!["new".into()], ..base.clone() }, 0, 30).await.unwrap_or_else(|e| panic!("{d} state: {e}"));
            assert!(new.iter().filter_map(|l| l.state.as_deref()).all(|s| s == "new"), "{d}: state filter ignored");
            pause().await;
            // seller type: every returned ad must match, whenever the market returns any
            let biz = c.search(&Query { seller: Some("business".into()), ..base.clone() }, 0, 30).await.unwrap_or_else(|e| panic!("{d} seller: {e}"));
            assert!(biz.iter().filter_map(|l| l.business).all(|b| b), "{d}: seller_type=business ignored");
            pause().await;
            let private = c.search(&Query { seller: Some("private".into()), ..base.clone() }, 0, 30).await.unwrap_or_else(|e| panic!("{d} seller: {e}"));
            assert!(!private.is_empty() && private.iter().filter_map(|l| l.business).all(|b| !b), "{d}: seller_type=private ignored");
            pause().await;
            // city + radius must be accepted and return results
            let near = c.search(&Query { city_id: Some(found[0].id), distance: Some(30), ..base.clone() }, 0, 30).await.unwrap_or_else(|e| panic!("{d} radius: {e}"));
            assert!(!near.is_empty(), "{d}: city+radius returned nothing");
            pause().await;
            let region = found[0].region_id.map(|r| Query { region_id: Some(r), ..base.clone() });
            if let Some(q) = region {
                let r = c.search(&q, 0, 30).await.unwrap_or_else(|e| panic!("{d} region: {e}"));
                assert!(!r.is_empty(), "{d}: region filter returned nothing");
            }
            pause().await;
            eprintln!("{d}: ok ({} cities, {} root categories)", found.len(), roots.len());
        }
    }

    /// Real listings, real CDN: IMG 1 / IMG 2 of a listing on each of olx.kz, ua, uz, pl and ro are valid, public,
    /// reachable image URLs. Reachability is checked with HEAD only: no picture is downloaded.
    /// `OLX_DEMO_DB=/path/demo.db cargo test live_images -- --ignored --nocapture` also writes a demo
    /// database (those listings plus one with broken pictures) for a screenshot of the card.
    #[tokio::test]
    #[ignore]
    async fn live_images() {
        let c = OlxClient::new(None, None).unwrap();
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().unwrap();
        let demo = std::env::var("OLX_DEMO_DB").ok().map(|p| crate::store::Store::open(std::path::Path::new(&p)).unwrap());
        let mut demo_rows: Vec<(String, Vec<Listing>)> = vec![];
        // each market is searched in its own language
        for (d, word) in [("olx.kz", "велосипед"), ("olx.ua", "велосипед"), ("olx.uz", "iphone"), ("olx.pl", "rower"), ("olx.ro", "bicicletă")] {
            let q = Query { domain: d.into(), query: word.into(), ..Default::default() };
            let items = c.search(&q, 0, 40).await.unwrap_or_else(|e| panic!("{d}: {e}"));
            let with_two: Vec<&Listing> = items.iter().filter(|l| crate::images::pick(&l.photos).len() == 2).collect();
            assert!(!with_two.is_empty(), "{d}: no listing with two usable pictures among {}", items.len());
            let l = with_two[0];
            eprintln!("[{d}] «{}» · {} · {} {}", l.title.chars().take(60).collect::<String>(), l.city.clone().unwrap_or_default(), l.price.map(|p| p.to_string()).unwrap_or_default(), l.currency.clone().unwrap_or_default());
            for (i, u) in crate::images::pick(&l.photos).iter().enumerate() {
                let r = http.head(u).send().await.unwrap_or_else(|e| panic!("{d} IMG {}: {}", i + 1, e.without_url()));
                let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                let len: Option<u64> = r.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
                eprintln!("  IMG {}: {u}\n         → HTTP {} · {ct} · {} bytes", i + 1, r.status().as_u16(), len.map(|n| n.to_string()).unwrap_or("?".into()));
                assert!(r.status().is_success(), "{d} IMG {} not reachable: {}", i + 1, r.status());
                assert!(ct.starts_with("image/"), "{d} IMG {}: content-type {ct}", i + 1);
                assert!(len.is_none_or(|n| n <= 5 * 1024 * 1024), "{d} IMG {}: larger than Telegram's 5 MB limit for URL photos", i + 1);
            }
            demo_rows.push((d.into(), vec![l.clone()]));
            tokio::time::sleep(Duration::from_millis(1000)).await;
        }
        // a listing whose pictures do not exist must still be harmless
        let broken = Listing { id: 999_000_001, title: "Тест: картинки недоступны".into(), url: "https://www.olx.kz/d/test".into(), price: Some(1000.0), currency: Some("KZT".into()), city: Some("Алматы".into()), created: Some("2999-01-01T00:00:00+05:00".into()),
            photos: vec!["https://frankfurt.apollo.olxcdn.com/v1/files/does-not-exist-KZ/image;s=800x600".into(), "https://no-such-host.invalid/x.jpg".into()], ..Default::default() };
        let r = http.head(&broken.photos[0]).send().await.unwrap();
        eprintln!("[broken] a missing CDN file answers HTTP {} (the card shows «Изображение недоступно»)", r.status().as_u16());
        assert!(!r.status().is_success());
        if let Some(st) = demo {
            for (d, items) in demo_rows.into_iter().chain([("olx.kz".to_string(), vec![broken])]) {
                let sid = st.add_search(&crate::store::Search { name: format!("demo {d}"), domain: d, query: "iphone".into(), sort: "newest".into(), interval_s: 300, ..Default::default() }).unwrap();
                st.seed(sid, &items).unwrap();
            }
            eprintln!("demo database written");
        }
    }
}
