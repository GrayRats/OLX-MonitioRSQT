//! What the listing card and the figures above the table show beyond the listing itself: the product page, reviews and
//! sellers of Kaspi Shop (read on request, kept for a day), what the user has opened, and the counts of a query.
use crate::core::{Core, SearchInput};
use crate::filters;
use crate::kaspi::{classifieds::AdDetails, product::Product, reviews::{Offers, Reviews}};
use crate::olx::profile::SourceKind;
use crate::store::{Search, Store};
use anyhow::{bail, Result};
use rusqlite::{params, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::json;

/// Reviews read by one request.
const REVIEWS: u32 = 20;

/// Counts of listings. Reviews are a different thing and are counted apart (see [`ReviewStats`]).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ListingStats {
    /// As the sites report it; `None` when a request did not say.
    pub found: Option<i64>,
    pub found_is_minimum: bool,
    /// The sum of several phrases or searches, which may share listings.
    pub found_is_maximum: bool,
    pub loaded: i64,
    pub viewed: i64,
    pub unviewed: i64,
}

/// Reviews of the products in a list. Good and bad ones are known only where the reviews were opened (`known_for` of `with_reviews`).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ReviewStats {
    /// The source has reviews at all; without it the figures are not zero but unknown.
    pub available: bool,
    pub total: i64,
    pub with_reviews: i64,
    pub known_for: i64,
    pub positive: i64,
    pub neutral: i64,
    pub negative: i64,
}

impl Store {
    pub fn mark_viewed(&self, domain: &str, listing_id: i64) -> Result<()> {
        self.c().execute(
            "INSERT INTO listing_meta(domain,listing_id,status,excluded,updated_at,viewed_at) SELECT ?1,?2,'new',0,?3,?3 WHERE EXISTS(SELECT 1 FROM listings WHERE domain IS ?1 AND listing_id=?2)
             ON CONFLICT(domain,listing_id) DO UPDATE SET viewed_at=excluded.viewed_at",
            params![domain, listing_id, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// A stored answer not older than a day and when it was read; `any_age` also gives an old one.
    fn cached<T: DeserializeOwned>(&self, domain: &str, id: i64, kind: &str, any_age: bool) -> Result<Option<(T, String)>> {
        let row: Option<(String, String)> =
            self.c().query_row("SELECT json,fetched_at FROM product_cache WHERE domain=?1 AND listing_id=?2 AND kind=?3", params![domain, id, kind], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let fresh = |t: &str| chrono::DateTime::parse_from_rfc3339(t).is_ok_and(|t| chrono::Utc::now() - t.with_timezone(&chrono::Utc) < chrono::Duration::days(1));
        Ok(row.filter(|r| any_age || fresh(&r.1)).and_then(|(j, at)| Some((serde_json::from_str(&j).ok()?, at))))
    }
    fn cache<T: Serialize>(&self, domain: &str, id: i64, kind: &str, v: &T) -> Result<String> {
        let at = chrono::Utc::now().to_rfc3339();
        self.c().execute("INSERT OR REPLACE INTO product_cache(domain,listing_id,kind,json,fetched_at) VALUES(?1,?2,?3,?4,?5)", params![domain, id, kind, serde_json::to_string(v)?, at])?;
        Ok(at)
    }

    /// `(domain, loaded, viewed)` of the listings these searches hold, each listing once, without the deleted ones.
    fn listing_counts(&self, searches: &[i64]) -> Result<Vec<(String, i64, i64)>> {
        let ids = searches.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT l.domain, COUNT(*), SUM(m.viewed_at IS NOT NULL) FROM (SELECT DISTINCT domain, listing_id FROM listings WHERE search_id IN ({ids})) l
             LEFT JOIN listing_meta m ON m.domain IS l.domain AND m.listing_id=l.listing_id WHERE COALESCE(m.excluded,0)=0 GROUP BY l.domain ORDER BY l.domain"
        ))?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    fn review_counts(&self, searches: &[i64], domain: &str) -> Result<ReviewStats> {
        let kind = crate::olx::profile::registry().get(domain).map(|p| p.kind).unwrap_or_default();
        let mut s = ReviewStats { available: kind == SourceKind::KaspiShop, ..Default::default() };
        if !s.available {
            return Ok(s);
        }
        let ids = searches.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT l.attrs, (SELECT p.json FROM product_cache p WHERE p.domain=l.domain AND p.listing_id=l.listing_id AND p.kind='reviews') FROM listings l
             WHERE l.domain IS ?1 AND l.rowid IN (SELECT MAX(rowid) FROM listings WHERE search_id IN ({ids}) GROUP BY domain, listing_id)
             AND NOT EXISTS(SELECT 1 FROM listing_meta m WHERE m.domain IS l.domain AND m.listing_id=l.listing_id AND m.excluded=1)"
        ))?;
        let rows = st.query_map([domain], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for (attrs, reviews) in rows {
            let attrs: Vec<(String, String)> = attrs.and_then(|a| serde_json::from_str(&a).ok()).unwrap_or_default();
            let summary = reviews.and_then(|r| serde_json::from_str::<Reviews>(&r).ok()).and_then(|r| r.summary);
            let listed = attrs.iter().find(|a| a.0 == "Отзывов").and_then(|a| a.1.parse::<i64>().ok());
            let total = summary.as_ref().map(|s| s.total as i64).or(listed).unwrap_or(0);
            s.total += total;
            s.with_reviews += i64::from(total > 0);
            if let Some(x) = summary.filter(|x| x.total > 0) {
                s.known_for += 1;
                s.positive += x.positive as i64;
                s.neutral += x.neutral as i64;
                s.negative += x.negative as i64;
            }
        }
        Ok(s)
    }
}

fn norm(q: &str) -> Vec<String> {
    let mut v: Vec<String> = crate::text::split_phrases(q).iter().map(|p| p.to_lowercase()).collect();
    v.sort();
    v
}

impl Core {
    fn shop_key<'a>(&self, key: &'a str) -> Result<(&'a str, i64)> {
        let (domain, id) = crate::bulk::parse_key(key)?;
        if self.olx.kind_of(domain) != SourceKind::KaspiShop {
            bail!("{}", crate::i18n::tr("Эти данные есть только у товаров Kaspi Магазина"));
        }
        if std::env::var_os("OLX_RADARS_QT_OFFLINE").is_some() {
            bail!("{}", crate::i18n::tr("Автономный режим: запросы к площадкам отключены"));
        }
        Ok((domain, id))
    }

    /// City of the search that found the product: prices and sellers depend on it.
    fn shop_city(&self, search_id: i64) -> Option<i64> {
        let s = self.store.search(search_id).ok()??;
        s.filters.cities.first().map(|c| c.id).or(s.city_id)
    }

    /// Description and characteristics from the product page. They are also stored with the listing: search, matching and AI use them.
    pub async fn product(&self, key: &str, refresh: bool) -> Result<serde_json::Value> {
        let (domain, id) = self.shop_key(key)?;
        if !refresh && let Some((p, at)) = self.store.cached::<Product>(domain, id, "product", false)? {
            return Ok(json!({"key": key, "product": p, "fetched_at": at}));
        }
        let Some(row) = self.store.listing_row(domain, id)? else { bail!("{}", crate::i18n::tr("Объявление не найдено")) };
        let p = self.olx.shop_product(domain, &row.url, self.shop_city(row.search_id)).await?;
        let attrs = p.specs.iter().take(40).map(|s| (s.name.clone(), s.value.chars().take(160).collect())).collect();
        self.store.save_details(domain, id, &AdDetails { attrs, description: p.description.clone(), ..Default::default() })?;
        let at = self.store.cache(domain, id, "product", &p)?;
        self.notify_changed();
        Ok(json!({"key": key, "product": p, "fetched_at": at}))
    }

    pub async fn reviews(&self, key: &str, refresh: bool) -> Result<serde_json::Value> {
        let (domain, id) = self.shop_key(key)?;
        if !refresh && let Some((r, at)) = self.store.cached::<Reviews>(domain, id, "reviews", false)? {
            return Ok(json!({"key": key, "reviews": r, "fetched_at": at}));
        }
        let r = self.olx.shop_reviews(domain, id, REVIEWS).await?;
        let at = self.store.cache(domain, id, "reviews", &r)?;
        self.notify_changed();
        Ok(json!({"key": key, "reviews": r, "fetched_at": at}))
    }

    /// Sellers of the product, cheapest first as the site orders them; `more` reads the next five.
    pub async fn offers(&self, key: &str, more: bool, refresh: bool) -> Result<serde_json::Value> {
        let (domain, id) = self.shop_key(key)?;
        let have = if refresh { None } else { self.store.cached::<Offers>(domain, id, "offers", false)? };
        let mut all = match have {
            Some((o, at)) if !more => return Ok(json!({"key": key, "offers": o, "fetched_at": at})),
            Some((o, _)) => o,
            None => Offers::default(),
        };
        let Some(row) = self.store.listing_row(domain, id)? else { bail!("{}", crate::i18n::tr("Объявление не найдено")) };
        let page = self.olx.shop_offers(domain, id, self.shop_city(row.search_id), all.pages).await?;
        all.total = page.total.or(all.total);
        all.pages += 1;
        for o in page.items {
            if !all.items.iter().any(|x| x.merchant == o.merchant) {
                all.items.push(o);
            }
        }
        let at = self.store.cache(domain, id, "offers", &all)?;
        self.notify_changed();
        Ok(json!({"key": key, "offers": all, "fetched_at": at}))
    }

    /// Figures of the given searches (none = all): per marketplace and together. For a single search the same query on
    /// other marketplaces is included in the split, so that the platforms can be compared.
    pub fn figures(&self, searches: &[i64]) -> Result<serde_json::Value> {
        let all = self.store.searches()?;
        let chosen: Vec<&Search> = all.iter().filter(|s| searches.is_empty() || searches.contains(&s.id)).collect();
        let related: Vec<&Search> = match chosen.as_slice() {
            [one] if !one.query.is_empty() => all.iter().filter(|s| s.id == one.id || norm(&s.query) == norm(&one.query)).collect(),
            v => v.to_vec(),
        };
        let mut domains: Vec<&str> = related.iter().map(|s| s.domain.as_str()).collect();
        domains.sort_unstable();
        domains.dedup();
        let count = |set: &[&Search], domain: Option<&str>| -> Result<(ListingStats, ReviewStats)> {
            let set: Vec<&&Search> = set.iter().filter(|s| domain.is_none_or(|d| s.domain == d)).collect();
            let ids: Vec<i64> = set.iter().map(|s| s.id).collect();
            let mut l = ListingStats { found: Some(0), ..Default::default() };
            for s in &set {
                let p = self.store.load_progress(s)?;
                l.found = l.found.zip(p.found).map(|(a, b)| a + b);
                l.found_is_minimum |= p.found_is_minimum;
                l.found_is_maximum |= p.found_is_maximum || set.len() > 1;
            }
            let mut r = ReviewStats::default();
            for (d, loaded, viewed) in self.store.listing_counts(&ids)? {
                l.loaded += loaded;
                l.viewed += viewed;
                let x = self.store.review_counts(&ids, &d)?;
                r.available |= x.available;
                r.total += x.total;
                r.with_reviews += x.with_reviews;
                r.known_for += x.known_for;
                r.positive += x.positive;
                r.neutral += x.neutral;
                r.negative += x.negative;
            }
            l.unviewed = l.loaded - l.viewed;
            Ok((l, r))
        };
        let pack = |(l, r): (ListingStats, ReviewStats)| json!({"listings": l, "reviews": r});
        let mut sources = vec![];
        for d in domains {
            let mut v = pack(count(&related, Some(d))?);
            v["domain"] = json!(d);
            sources.push(v);
        }
        let loading = match chosen.as_slice() {
            [one] => Some(self.store.load_progress(one)?),
            _ => None,
        };
        Ok(json!({"this": pack(count(&chosen, None)?), "all_sources": pack(count(&related, None)?), "sources": sources, "loading": loading}))
    }

    /// Price statistics (see [`crate::sml::market`]) of the chosen listings, or of everything the given searches hold (none = all).
    pub async fn market(&self, searches: Vec<i64>, keys: Vec<String>) -> Result<serde_json::Value> {
        let store = self.store.clone();
        let overview = tokio::task::spawn_blocking(move || -> Result<_> {
            let rows = if keys.is_empty() {
                store.query_listings_all(&crate::listings::ListingFilter { search_ids: searches, ..Default::default() })?
            } else {
                crate::bulk::rows(&store, &keys).0
            };
            Ok(crate::sml::market::overview(&rows))
        })
        .await??;
        Ok(serde_json::to_value(overview)?)
    }

    /// What a search would ask for, before it is saved: one label per request, their number, and what is wrong with it.
    pub fn plan(&self, i: &SearchInput) -> serde_json::Value {
        let s = Search { domain: i.domain.clone(), query: i.query.clone(), min_price: i.min_price, max_price: i.max_price, filters: i.filters.clone(), ..Default::default() };
        let labels = filters::query_labels(&s);
        let empty = crate::text::split_phrases(&i.query).is_empty() && i.filters.categories.is_empty();
        let error = if empty {
            Some(crate::i18n::tr("Укажите поисковый запрос или выберите категорию"))
        } else {
            filters::build_queries(&s).err().or_else(|| filters::check_dates(&i.filters).err()).map(|e| e.to_string())
        };
        json!({"phrases": crate::text::split_phrases(&i.query), "requests": labels, "count": labels.len(), "max": filters::MAX_COMBOS, "error": error})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{olx::{Listing, OlxClient}, telegram::Telegram};
    use wiremock::{matchers::{body_partial_json, method, path}, Mock, MockServer, ResponseTemplate};

    const SHOP: &str = "kaspi.kz";

    fn add(core: &Core, domain: &str, query: &str, ids: &[i64], reviews: Option<&str>) -> i64 {
        let id = core.store.add_search(&Search { name: query.into(), domain: domain.into(), query: query.into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let items: Vec<Listing> = ids
            .iter()
            .map(|i| Listing { id: *i, title: format!("t{i}"), url: format!("https://kaspi.kz/shop/p/x-{i}/"), attrs: reviews.map(|r| ("Отзывов".to_string(), r.to_string())).into_iter().collect(), ..Default::default() })
            .collect();
        core.store.seed(id, &items).unwrap();
        id
    }

    #[tokio::test]
    async fn figures_keep_marketplaces_and_reviews_apart_and_say_what_is_unknown() {
        let core = Core::new(Store::memory().unwrap(), OlxClient::new(None, Some("http://127.0.0.1:1".into())).unwrap(), Telegram::new(None).unwrap());
        let olx = add(&core, "olx.kz", "iPhone 13, айфон 13", &[1, 2, 3], None);
        let shop = add(&core, SHOP, "айфон 13,iphone 13", &[7, 8], Some("30"));
        let other = add(&core, "olx.kz", "oled", &[3, 4], None);
        core.store.mark_viewed("olx.kz", 1).unwrap();
        core.store.mark_viewed("olx.kz", 1).unwrap();
        core.store.mark_viewed("olx.kz", 99).unwrap(); // not a listing of ours
        core.store.set_excluded("olx.kz", 2, true).unwrap();
        let f = core.figures(&[olx]).unwrap();
        assert_eq!((f["this"]["listings"]["loaded"].as_i64(), f["this"]["listings"]["viewed"].as_i64(), f["this"]["listings"]["unviewed"].as_i64()), (Some(2), Some(1), Some(1)));
        assert_eq!(f["this"]["reviews"]["available"], false, "OLX has no reviews: unknown, not zero");
        assert!(f["this"]["listings"]["found"].is_null(), "nothing was read yet");
        assert_eq!(f["sources"].as_array().unwrap().iter().map(|s| s["domain"].as_str().unwrap()).collect::<Vec<_>>(), [SHOP, "olx.kz"], "the same phrases in another order");
        assert_eq!((f["all_sources"]["listings"]["loaded"].as_i64(), f["all_sources"]["reviews"]["total"].as_i64()), (Some(4), Some(60)));
        let r = &f["all_sources"]["reviews"];
        assert_eq!((r["with_reviews"].as_i64(), r["known_for"].as_i64()), (Some(2), Some(0)), "good and bad ones are not known yet");
        core.store.cache(SHOP, 7, "reviews", &crate::kaspi::reviews::parse_reviews(include_str!("../fixtures/kaspi-reviews.json")).unwrap()).unwrap();
        let r = core.figures(&[shop]).unwrap()["this"]["reviews"].clone();
        assert_eq!((r["total"].as_i64(), r["known_for"].as_i64(), r["positive"].as_i64(), r["negative"].as_i64()), (Some(50), Some(1), Some(14), Some(3)));
        // a listing found by two searches counts once
        assert_eq!(core.figures(&[olx, other]).unwrap()["this"]["listings"]["loaded"], 3);
        assert_eq!(core.figures(&[]).unwrap()["this"]["listings"]["loaded"], 5);
    }

    #[tokio::test]
    async fn product_reviews_and_sellers_are_read_once_and_kept() {
        if std::env::var_os("OLX_RADARS_QT_OFFLINE").is_some() {
            return;
        }
        let srv = MockServer::start().await;
        let ok = |b: &str| ResponseTemplate::new(200).set_body_string(b);
        Mock::given(method("GET")).and(path("/shop/p/x-7/")).respond_with(ok(include_str!("../fixtures/kaspi-product.html"))).expect(1).mount(&srv).await;
        Mock::given(method("GET")).and(path("/yml/review-view/api/v1/reviews/product/7")).respond_with(ok(include_str!("../fixtures/kaspi-reviews.json"))).expect(2).mount(&srv).await;
        Mock::given(method("POST")).and(path("/yml/offer-view/offers/7")).and(body_partial_json(json!({"page": 0}))).respond_with(ok(include_str!("../fixtures/kaspi-offers.json"))).expect(1).mount(&srv).await;
        Mock::given(method("POST")).and(path("/yml/offer-view/offers/7")).and(body_partial_json(json!({"page": 1}))).respond_with(ok(r#"{"total":9,"offers":[{"merchantName":"Лавка А","price":1000},{"merchantName":"Лавка Г","price":1300}]}"#)).expect(1).mount(&srv).await;
        let core = Core::new(Store::memory().unwrap(), OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());
        add(&core, SHOP, "чайник", &[7], None);
        let key = "kaspi.kz:7";
        for _ in 0..2 {
            assert!(core.product(key, false).await.unwrap()["product"]["specs"].as_array().unwrap().len() > 2);
            assert_eq!(core.offers(key, false, false).await.unwrap()["offers"]["items"][0]["merchant"], "Лавка А");
            core.reviews(key, false).await.unwrap();
        }
        core.reviews(key, true).await.unwrap(); // asked to refresh
        // the first page had only 3 usable sellers of 5: the next request still asks for the second page
        let more = core.offers(key, true, false).await.unwrap()["offers"].clone();
        assert_eq!((more["items"].as_array().unwrap().len(), more["pages"].as_i64()), (4, Some(2)));
        let row = core.store.listing_row(SHOP, 7).unwrap().unwrap();
        assert!(row.description.contains("Чайник") && row.attrs.iter().any(|a| a.0 == "Цвет"), "usable for matching and the AI");
        assert!(row.seller.is_none(), "the seller stays in the card");
        assert!(core.product("olx.kz:7", false).await.is_err());
    }

    #[tokio::test]
    async fn the_plan_names_every_request_and_what_is_wrong() {
        let core = Core::new(Store::memory().unwrap(), OlxClient::new(None, None).unwrap(), Telegram::new(None).unwrap());
        let cat = |n: &str| filters::CategoryRef { id: 1, name: n.into() };
        let mut i = SearchInput { domain: "olx.kz".into(), query: "a, b,a".into(), ..Default::default() };
        i.filters.categories = vec![cat("X"), cat("Y")];
        let p = core.plan(&i);
        assert_eq!((p["count"].as_i64(), p["requests"][1].as_str()), (Some(4), Some("a · Y")));
        assert!(p["error"].is_null());
        i.query = (0..7).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        assert!(core.plan(&i)["error"].as_str().unwrap().contains("7×1×2 = 14"));
        assert!(core.plan(&SearchInput { domain: "olx.kz".into(), query: " , ".into(), ..Default::default() })["error"].as_str().unwrap().contains("категорию"));
    }
}
