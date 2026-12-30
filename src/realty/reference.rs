//! The reference search: a whole real estate category of a city, without a price limit or a phrase, never sent to
//! Telegram. The statistics of the real estate window are only as wide as the searches behind them, so this one
//! is what makes them describe the city instead of the user's filters.
use super::facts::{category, Deal, Property};
use super::overview::{Overview, Reference, Request};
use crate::core::{Core, SearchInput};
use crate::filters::{CategoryRef, Filters};
use crate::store::Search;
use anyhow::{bail, Result};

/// Marketplace whose real estate the program reads.
pub const DOMAIN: &str = "olx.kz";
/// How often the reference search runs: it only keeps a wide, slowly changing picture.
const INTERVAL_S: i64 = 6 * 3600;

fn label(property: Property, deal: Deal) -> String {
    crate::i18n::tr(match (property, deal) {
        (Property::Flat, Deal::Sale) => "продажа квартир",
        (Property::Flat, Deal::RentLong) => "аренда квартир",
        (Property::Flat, Deal::RentDaily) => "квартиры посуточно",
        (Property::House, Deal::Sale) => "продажа домов",
        (Property::House, _) => "аренда домов",
        (Property::Room, Deal::Sale) => "продажа комнат",
        (Property::Room, _) => "аренда комнат",
        (Property::Commercial, Deal::Sale) => "продажа помещений",
        (Property::Commercial, _) => "аренда помещений",
        (Property::Land, Deal::Sale) => "продажа участков",
        (Property::Land, _) => "аренда участков",
    })
}

/// Does this search read the whole category of the deal in the city, with nothing narrowing it?
/// A search of the whole country counts for every city.
pub fn is_reference(s: &Search, property: Property, deal: Deal, city: &str) -> bool {
    let f = &s.filters;
    let city = crate::text::fold(city.trim());
    let in_city = if s.city_id.is_none() && s.city_name.is_none() && f.cities.is_empty() {
        true
    } else {
        s.city_name.iter().chain(f.cities.iter().map(|c| &c.name)).any(|n| crate::text::fold(n.trim()) == city)
    };
    s.active
        && s.domain == DOMAIN
        && in_city
        && s.query.trim().is_empty()
        && s.min_price.is_none()
        && s.max_price.is_none()
        && s.distance.is_none()
        && s.exclude.trim().is_empty()
        && f.categories.len() == 1
        && Some(f.categories[0].id) == category(deal, property)
        && f.region_id.is_none()
        && f.attrs.is_empty()
        && f.states.is_empty()
        && f.exchange.is_none()
        && f.seller.is_none()
        && f.published_within_h.is_none()
        && f.published_from.is_none()
        && f.published_to.is_none()
        && (f.cities.len() <= 1)
}

pub fn find(searches: &[Search], property: Property, deal: Deal, city: &str) -> Option<Reference> {
    // the one made for this first: a search of the user has the same shape but gathers only its newest ads
    let mut same: Vec<&Search> = searches.iter().filter(|s| is_reference(s, property, deal, city)).collect();
    same.sort_by_key(|s| !s.silent);
    same.first().map(|s| Reference { search_id: s.id, name: s.name.clone(), total_listings: s.total_listings, state: "none".into(), found: None, found_is_minimum: false })
}

/// The search to create for a city and a deal; no chat is assigned, so nothing is ever sent.
pub fn input(property: Property, deal: Deal, city: &str) -> Option<SearchInput> {
    Some(SearchInput {
        name: crate::i18n::trf("Опорный поиск: {0}, {1}", &[&city.trim(), &label(property, deal)]),
        domain: DOMAIN.into(),
        query: String::new(),
        city: city.trim().into(),
        interval_s: Some(INTERVAL_S),
        notify_drops: false,
        target_id: None,
        filters: Filters { categories: vec![CategoryRef { id: category(deal, property)?, name: label(property, deal) }], ..Default::default() },
        ..Default::default()
    })
}

impl Core {
    /// The numbers of the real estate window (JSON of [`Overview`]).
    pub fn realty_overview(&self, req: &Request) -> Result<Overview> {
        let mut o = super::overview::overview(&self.store.realty_pool()?, req);
        if let (Some(property), Some(deal), false) = (Property::from_key(&o.property), Deal::from_key(&o.deal), o.city.is_empty()) {
            let searches = self.store.searches()?;
            o.reference = find(&searches, property, deal, &o.city);
            if let Some(r) = o.reference.as_mut()
                && let Some(s) = searches.iter().find(|s| s.id == r.search_id)
            {
                let p = self.store.load_progress(s)?;
                (r.state, r.found, r.found_is_minimum) = (p.state.to_string(), p.found, p.found_is_minimum);
                if !s.silent && !matches!(p.state, "complete" | "site_limited") {
                    o.reference = None; // the user's own search, not read to the end: it does not describe the city
                }
            }
        }
        // the calculation works with the keys of the source; people read names
        for g in o.by_area.iter_mut().chain(&mut o.by_year).chain(&mut o.by_building).chain(&mut o.by_renovation).chain(&mut o.by_market).chain(&mut o.by_class) {
            g.label = super::labels::level(&g.label);
        }
        o.effects.iter_mut().for_each(|e| e.level = super::labels::level(&e.level));
        Ok(o)
    }

    /// Creates the reference search of a city (once) and returns its number.
    pub async fn create_reference_search(&self, property: &str, deal: &str, city: &str) -> Result<i64> {
        let Some((property, deal, wanted)) = Property::from_key(property).zip(Deal::from_key(deal)).and_then(|(p, d)| Some((p, d, input(p, d, city)?))) else { bail!("{}", crate::i18n::tr("неизвестный тип сделки")) };
        if city.trim().is_empty() {
            bail!("{}", crate::i18n::tr("Сначала выберите город"));
        }
        let made: Vec<Search> = self.store.searches()?.into_iter().filter(|s| s.silent).collect();
        if let Some(r) = find(&made, property, deal, city) {
            bail!("{}", crate::i18n::trf("опорный поиск уже есть: №{0}", &[&r.search_id]));
        }
        let id = self.save_search(wanted).await?;
        self.store.set_search_silent(id)?;
        self.notify_changed();
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::CityRef;

    fn search(f: impl FnOnce(&mut Search)) -> Search {
        let mut s = Search { id: 1, name: "s".into(), domain: DOMAIN.into(), active: true, filters: Filters { categories: vec![CategoryRef { id: 2982, name: "x".into() }], ..Default::default() }, ..Default::default() };
        f(&mut s);
        s
    }

    #[test]
    fn only_a_search_with_nothing_narrowing_it_is_a_reference() {
        let yes = |s: Search| is_reference(&s, Property::Flat, Deal::Sale, "Алматы");
        assert!(yes(search(|_| {})), "the whole country covers every city");
        assert!(yes(search(|s| s.city_name = Some("алматы".into()))));
        assert!(yes(search(|s| s.filters.cities = vec![CityRef { id: 2, name: "Алматы".into() }])));
        assert!(!yes(search(|s| s.city_name = Some("Астана".into()))));
        assert!(!yes(search(|s| s.query = "двухкомнатная".into())));
        assert!(!yes(search(|s| s.max_price = Some(1.0))));
        assert!(!yes(search(|s| s.min_price = Some(1.0))));
        assert!(!yes(search(|s| s.active = false)));
        assert!(!yes(search(|s| s.exclude = "хостел".into())));
        assert!(!yes(search(|s| s.distance = Some(10))));
        assert!(!yes(search(|s| s.filters.seller = Some("private".into()))));
        assert!(!yes(search(|s| s.filters.published_within_h = Some(24))));
        assert!(!yes(search(|s| s.filters.categories.push(CategoryRef { id: 2983, name: "y".into() }))));
        assert!(!yes(search(|s| s.domain = "olx.pl".into())));
        assert!(!is_reference(&search(|_| {}), Property::Flat, Deal::RentLong, "Алматы"), "another deal is another category");
        assert!(is_reference(&search(|s| s.filters.categories[0].id = 2979), Property::Flat, Deal::RentLong, "Алматы"));
    }

    #[tokio::test]
    async fn the_reference_search_is_created_once_and_found_by_the_overview() {
        use wiremock::matchers::path_regex;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        Mock::given(path_regex("geo-encoder")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": [{"city": {"id": 2, "name": "Алматы"}, "region": {"id": 1, "name": "Алматы"}}]}))).mount(&srv).await;
        let store = crate::store::Store::memory().unwrap();
        let core = Core::new(store, crate::olx::OlxClient::new(None, Some(srv.uri())).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        assert!(core.realty_overview(&Request::default()).unwrap().reference.is_none());
        let id = core.create_reference_search("flat", "sale", "алматы").await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!((s.domain.as_str(), s.query.as_str(), s.city_name.as_deref(), s.target_id, s.notify_drops, s.interval_s), ("olx.kz", "", Some("Алматы"), None, false, INTERVAL_S));
        assert_eq!(s.filters.categories.iter().map(|c| c.id).collect::<Vec<_>>(), [2982]);
        // a second one for the same city and deal is refused; the other deal is another search
        let e = core.create_reference_search("flat", "sale", "Алматы").await.unwrap_err().to_string();
        assert!(e.contains(&id.to_string()), "{e}");
        assert!(core.create_reference_search("flat", "rent_long", "Алматы").await.is_ok());
        assert!(core.create_reference_search("flat", "barter", "Алматы").await.is_err());
        assert!(core.create_reference_search("flat", "sale", "  ").await.is_err());
        assert!(core.create_reference_search("land", "rent_daily", "Алматы").await.is_err(), "the site has no such category");
        assert!(core.create_reference_search("house", "sale", "Алматы").await.is_ok());
        // one flat of the city is enough to open the overview, and it shows the reference search
        let flat = crate::olx::Listing {
            id: 7, title: "Квартира".into(), url: "u".into(), price: Some(30_000_000.0), currency: Some("KZT".into()), city: Some("Алматы".into()), created: Some("2030-01-01T00:00:00+00:00".into()),
            realty: Some(crate::realty::Facts { deal: Some(Deal::Sale), property: Some(crate::realty::Property::Flat), rooms: Some(2), area_m2: Some(50.0), ..Default::default() }),
            ..Default::default()
        };
        core.store.seed(id, &[flat]).unwrap();
        let o = core.realty_overview(&Request { deal: Some("sale".into()), ..Default::default() }).unwrap();
        assert_eq!((o.city.as_str(), o.ads, o.reference.as_ref().map(|r| r.search_id)), ("Алматы", 1, Some(id)));
        assert_eq!(o.reference.unwrap().state, "none", "nothing was loaded yet: not called complete");
        assert_eq!(core.realty_overview(&Request { deal: Some("rent_long".into()), ..Default::default() }).unwrap().reference, None, "no rent flats yet: no city, no reference");
    }

    /// `n` flats of olx.kz, `created` for all of them.
    fn page(ids: std::ops::Range<i64>, created: &str) -> wiremock::ResponseTemplate {
        let data: Vec<_> = ids
            .map(|i| serde_json::json!({"id": i, "title": format!("Квартира {i}"), "url": "u", "created_time": created, "last_refresh_time": created, "category": {"id": 2982}, "location": {"city": {"name": "Алматы"}},
                "params": [{"key": "price", "value": {"value": 30_000_000 + i * 10_000, "currency": "KZT"}}, {"key": "obshayaploshad", "value": {"key": "50"}}, {"key": "kolichestvokomnat", "value": {"key": ["2"]}}]}))
            .collect();
        wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": data, "metadata": {"total_elements": data.len()}, "links": {"self": {"href": "x"}}}))
    }

    #[tokio::test]
    async fn a_reference_search_collects_quietly_without_errors_messages_or_ai() {
        use wiremock::matchers::{path, path_regex};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        Mock::given(path_regex("geo-encoder")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": [{"city": {"id": 2, "name": "Алматы"}}]}))).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(page(1..21, "2020-01-01T00:00:00+00:00")).up_to_n_times(1).mount(&srv).await;
        let core = Core::new(crate::store::Store::memory().unwrap(), crate::olx::OlxClient::new(None, Some(srv.uri())).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        crate::ai::AiSettings { enabled: true, provider: "openai".into(), endpoint: srv.uri(), model: "m".into(), ..Default::default() }.save(&core.store).unwrap();
        let id = core.create_reference_search("flat", "sale", "Алматы").await.unwrap();
        core.run_search(id).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert!(s.is_silent());
        assert_eq!((s.total_listings, s.load_target), (20, crate::loader::PERIOD_LOAD), "the city, not its newest 300 ads");
        let r = core.realty_overview(&Request::default()).unwrap().reference.unwrap();
        assert_eq!((r.state.as_str(), r.found, r.total_listings), ("complete", Some(20), 20));
        // five new flats later: stored and handled, no error about a missing chat, nothing for the AI
        Mock::given(path("/api/v1/offers")).respond_with(page(21..26, "2099-01-01T00:00:00+00:00")).mount(&srv).await;
        assert_eq!(core.run_search(id).await.unwrap(), 0);
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!((s.total_listings, s.last_error.as_deref()), (25, None));
        assert!(core.store.ai_jobs(10).unwrap().is_empty(), "a whole city is never sent to a model");
        let waiting: i64 = core.store.c().query_row("SELECT COUNT(*) FROM listings WHERE notified=0", [], |r| r.get(0)).unwrap();
        assert_eq!(waiting, 0, "nothing piles up");
    }

    /// The reference search of a small city on the real site: at most a dozen requests, nothing is sent anywhere.
    /// `cargo test --lib live_reference_search -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "contacts live OLX"]
    async fn live_reference_search() {
        let core = Core::new(crate::store::Store::memory().unwrap(), crate::olx::OlxClient::new(None, None).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        let id = core.create_reference_search("flat", "sale", "Петропавловск").await.unwrap();
        core.run_search(id).await.unwrap();
        for _ in 0..9 {
            if !core.load_step(id).await.unwrap() {
                break;
            }
        }
        let s = core.store.search(id).unwrap().unwrap();
        let o = core.realty_overview(&Request { deal: Some("sale".into()), city: s.city_name.clone(), ..Default::default() }).unwrap();
        eprintln!("{:?}\ncities {:?}\nads {} copies {} priced {} outliers {} quality {:?}\n{:?}", o.reference, o.cities, o.ads, o.copies, o.priced, o.outliers, o.quality, o.stats);
        eprintln!("rooms {:?}", o.by_rooms.iter().map(|g| (&g.label, g.n, g.stats.as_ref().map(|s| s.median.round()))).collect::<Vec<_>>());
        assert_eq!(s.last_error, None);
        assert!(o.ads > 20 && o.stats.is_some() && o.reference.is_some());
        assert_eq!(o.cities.len(), 1, "the city filter was applied by the site");
    }

    /// The whole city as a user gets it (about a hundred requests for Almaty, three minutes); the database is kept for a look.
    /// `CITY=Алматы DB=/tmp/city.db cargo test --lib live_full_city -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "contacts live OLX, many requests"]
    async fn live_full_city() {
        let (city, db) = (std::env::var("CITY").expect("CITY"), std::env::var("DB").expect("DB"));
        let core = Core::new(crate::store::Store::open(std::path::Path::new(&db)).unwrap(), crate::olx::OlxClient::new(None, None).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        for deal in ["sale", "rent_long"] {
            let id = core.create_reference_search("flat", deal, &city).await.unwrap();
            core.run_search(id).await.unwrap();
            let (t, mut pages) = (std::time::Instant::now(), 0);
            while core.load_step(id).await.unwrap() && pages < 200 {
                pages += 1;
            }
            let s = core.store.search(id).unwrap().unwrap();
            let p = core.store.load_progress(&s).unwrap();
            eprintln!("{deal}: {} ads, {pages} steps in {:?}, state {}, found {:?} (minimum: {})", s.total_listings, t.elapsed(), p.state, p.found, p.found_is_minimum);
            p.requests.iter().for_each(|l| eprintln!("   {} {} read {} of {:?} {:?}", l.label, l.status, l.scanned, l.total, l.error));
            assert_eq!(s.last_error, None);
            let t = std::time::Instant::now();
            let o = core.realty_overview(&Request { deal: Some(deal.into()), city: s.city_name.clone(), ..Default::default() }).unwrap();
            eprintln!("overview in {:?}: ads {} copies {} special {} median {:?}\n{:?}\n{:?}", t.elapsed(), o.ads, o.copies, o.special, o.stats.map(|s| s.median.round()), o.accuracy, o.trend);
            o.yields.iter().for_each(|y| eprintln!("   yield {:?} {:.1} %", y.rooms, y.pct));
        }
        assert!(core.store.ai_jobs(10).unwrap().is_empty());
    }

    /// Real flats and a real local model: the analysis and a question, with the comparison in the request.
    /// `DB=/tmp/city.db AI_URL=http://127.0.0.1:18997/v1 cargo test --lib live_flat_ai -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a database of live_full_city and a local model"]
    async fn live_flat_ai() {
        let core = Core::new(crate::store::Store::open(std::path::Path::new(&std::env::var("DB").expect("DB"))).unwrap(), crate::olx::OlxClient::new(None, None).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        let ai = crate::ai::AiSettings { enabled: true, provider: "openai".into(), endpoint: std::env::var("AI_URL").expect("AI_URL"), model: "local".into(), timeout_s: 300, disable_thinking: true, ..Default::default() };
        ai.save(&core.store).unwrap();
        let provider = crate::ai::provider::build(&ai).unwrap();
        let o = core.realty_overview(&Request { deal: Some("sale".into()), ..Default::default() }).unwrap();
        for p in o.below.iter().take(2).chain(o.suspicious.iter().take(1)) {
            let (domain, id) = crate::bulk::parse_key(&p.key).unwrap();
            let row = core.store.assessed_row(domain, id).unwrap().unwrap();
            eprintln!("\n=== {} | {:?} | {:.0} per m2, {:+.0} % of the median, n {}", p.title, row.price, p.price_m2, p.pct, p.n);
            let job = crate::ai::queue::Job { id: 0, domain: domain.into(), listing_id: id, status: "running".into(), reason: "manual".into(), attempts: 1, error: None, title: None, notify_target: None };
            core.ai.process(&job, provider.as_ref()).await.unwrap();
            let a = core.store.listing_row(domain, id).unwrap().unwrap().ai.unwrap();
            eprintln!("score {} {}\n{}\n+ {:?}\n- {:?}", a.score, a.verdict, a.summary, a.pros, a.risks);
            for q in ["Стоит ли торговаться и на сколько?", "Есть ли долги по коммунальным услугам?"] {
                eprintln!("Q {q}\nA {}", crate::ai::ask::ask(&core.store, &p.key, q, &[]).await.unwrap());
            }
        }
    }

    /// Every metric on a file with real ads (an answer of the OLX API saved outside the repository), nothing is sent.
    /// `REAL_FLATS=/path/flats.json cargo test --lib real_sample -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a file with real ads"]
    fn real_sample() {
        let body = std::fs::read_to_string(std::env::var("REAL_FLATS").expect("REAL_FLATS")).unwrap();
        let ads = crate::olx::parse_response(&body).unwrap();
        let store = crate::store::Store::memory().unwrap();
        let id = store.add_search(&Search { name: "s".into(), domain: DOMAIN.into(), active: true, ..Default::default() }).unwrap();
        store.seed(id, &ads).unwrap();
        let pool = store.realty_pool().unwrap();
        for city in ["Алматы", "Астана"] {
            for deal in ["sale", "rent_long"] {
                let o = crate::realty::overview::overview(&pool, &Request { deal: Some(deal.into()), city: Some(city.into()), ..Default::default() });
                eprintln!("\n== {city} {deal}: ads {} copies {} priced {} outliers {} median {:?}", o.ads, o.copies, o.priced, o.outliers, o.stats.as_ref().map(|s| s.median.round()));
                eprintln!("accuracy {:?}", o.accuracy);
                o.effects.iter().for_each(|e| eprintln!("  {:<11}{:<22} n {:>3} {:>+6.1} % [{:+.1} … {:+.1}] {}", e.factor, e.level, e.n, e.pct, e.low, e.high, if e.clear { "clear" } else { "" }));
                eprintln!("age {:?}\ncuts {:?}\ntrend {:?}", o.age, o.cuts, o.trend);
                o.below.iter().take(3).for_each(|p| eprintln!("  below {:+.0} % n {} {} {} m² {}", p.pct, p.n, p.price, p.area_m2, p.title));
                o.suspicious.iter().for_each(|p| eprintln!("  odd {:+.0} % n {} {} {} m² {}", p.pct, p.n, p.price, p.area_m2, p.title));
                for (what, g) in [("area", &o.by_area), ("year", &o.by_year), ("building", &o.by_building), ("renovation", &o.by_renovation), ("market", &o.by_market)] {
                    eprintln!("{what}: {}", g.iter().map(|g| format!("{} {} ({})", g.label, g.stats.as_ref().unwrap().median.round(), g.n)).collect::<Vec<_>>().join(", "));
                }
                if deal == "sale" {
                    o.yields.iter().for_each(|y| eprintln!("  yield rooms {:?}: {:.1} % a year, {:.0} years (sale {}, rent {})", y.rooms, y.pct, y.years, y.sale_n, y.rent_n));
                }
            }
        }
    }

    /// The same for houses, rooms, premises, land and daily rent, all cities. `REAL_REALTY=/path/body.json`
    #[test]
    #[ignore = "needs a file with real ads"]
    fn real_other_kinds() {
        let ads = crate::olx::parse_response(&std::fs::read_to_string(std::env::var("REAL_REALTY").expect("REAL_REALTY")).unwrap()).unwrap();
        let store = crate::store::Store::memory().unwrap();
        let id = store.add_search(&Search { name: "s".into(), domain: DOMAIN.into(), active: true, ..Default::default() }).unwrap();
        store.seed(id, &ads).unwrap();
        let pool = store.realty_pool().unwrap();
        eprintln!("{} ads, {} with facts", ads.len(), pool.len());
        for p in Property::ALL {
            for d in [Deal::Sale, Deal::RentLong, Deal::RentDaily] {
                let o = crate::realty::overview::overview(&pool, &Request { property: Some(p.key().into()), deal: Some(d.key().into()), ..Default::default() });
                if category(d, p).is_none() || o.ads == 0 {
                    continue;
                }
                eprintln!("\n== {} {} {}: ads {} copies {} priced {} outliers {} {:?}\n  {:?}", p.key(), d.key(), o.city, o.ads, o.copies, o.priced, o.outliers, o.stats.as_ref().map(|s| (s.q1.round(), s.median.round(), s.q3.round())), o.accuracy);
                for (what, g) in [("rooms", &o.by_rooms), ("market", &o.by_market), ("class", &o.by_class), ("building", &o.by_building)] {
                    eprintln!("  {what}: {}", g.iter().map(|g| format!("{} {:?} ({})", crate::realty::labels::level(&g.label), g.stats.as_ref().map(|s| s.median.round()), g.n)).collect::<Vec<_>>().join(", "));
                }
                o.effects.iter().filter(|e| e.clear).for_each(|e| eprintln!("  {} {} {:+.0} % n {}", e.factor, e.level, e.pct, e.n));
                o.suspicious.iter().take(3).for_each(|x| eprintln!("  odd {:+.0} % {} {} m² {}", x.pct, x.price, x.area_m2, x.title));
                o.yields.iter().for_each(|y| eprintln!("  yield {:.1} %", y.pct));
            }
        }
    }

    #[test]
    fn a_half_read_search_of_the_user_is_no_reference_and_the_made_one_comes_first() {
        let core = Core::new(crate::store::Store::memory().unwrap(), crate::olx::OlxClient::new(None, None).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        let add = || core.store.add_search(&search(|_| {})).unwrap();
        let mine = add();
        let flat = crate::olx::Listing { id: 1, title: "Квартира".into(), url: "u".into(), city: Some("Алматы".into()), currency: Some("KZT".into()), realty: Some(crate::realty::Facts { deal: Some(Deal::Sale), property: Some(crate::realty::Property::Flat), ..Default::default() }), ..Default::default() };
        core.store.seed(mine, &[flat]).unwrap();
        let load = |status: &str| core.store.save_load(mine, &crate::loader::Load { qkey: "k".into(), base: "k".into(), status: status.into(), ..Default::default() }).unwrap();
        let found = || core.realty_overview(&Request::default()).unwrap().reference.map(|r| r.search_id);
        load("open");
        assert_eq!(found(), None);
        load("complete");
        assert_eq!(found(), Some(mine), "read to the end it is as good");
        let made = add();
        core.store.set_search_silent(made).unwrap();
        assert_eq!(found(), Some(made));
    }

    #[test]
    fn a_chat_ends_the_silence() {
        assert!(Search { silent: true, ..Default::default() }.is_silent());
        assert!(!Search { silent: true, target_id: Some(1), ..Default::default() }.is_silent());
        assert!(!Search::default().is_silent(), "a search of the user without a chat still says so");
    }

    #[test]
    fn the_search_to_create_has_a_category_a_city_and_no_chat_and_no_price() {
        let i = input(Property::Flat, Deal::Sale, " Алматы ").unwrap();
        assert_eq!((i.domain.as_str(), i.query.as_str(), i.city.as_str(), i.target_id, i.notify_drops), ("olx.kz", "", "Алматы", None, false));
        assert_eq!((i.min_price, i.max_price, i.filters.categories.iter().map(|c| c.id).collect::<Vec<_>>()), (None, None, vec![2982]));
        assert_eq!(input(Property::Flat, Deal::RentLong, "Астана").unwrap().filters.categories[0].id, 2979);
        assert!(i.name.contains("Алматы"));
    }
}
