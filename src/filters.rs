//! Search filters beyond the basic query: multiple cities/categories, region, condition, exchange,
//! seller type, publication window. The marketplace profile says which are applied by the API
//! (`server`) and which here (`client`); this module owns the local part.
use crate::olx::{Listing, Query, Sort};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CityRef {
    pub id: i64,
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CategoryRef {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Filters {
    #[serde(default)]
    pub cities: Vec<CityRef>,
    #[serde(default)]
    pub region_id: Option<i64>,
    #[serde(default)]
    pub region_name: Option<String>,
    #[serde(default)]
    pub categories: Vec<CategoryRef>,
    /// `new` / `used`. Empty or both = any.
    #[serde(default)]
    pub states: Vec<String>,
    /// `Some(true)` only exchange offers, `Some(false)` hide them, `None` any.
    #[serde(default)]
    pub exchange: Option<bool>,
    /// `private` / `business`.
    #[serde(default)]
    pub seller: Option<String>,
    #[serde(default)]
    pub published_within_h: Option<i64>,
    /// Inclusive publication date range (local dates): `DD/MM/YY`, `DD/MM/YYYY` or `YYYY-MM-DD`.
    #[serde(default)]
    pub published_from: Option<String>,
    #[serde(default)]
    pub published_to: Option<String>,
    /// Category-dependent attributes (brand, model, year…). Searches saved before 0.5 have none.
    #[serde(default)]
    pub attrs: Vec<crate::olx::attrs::AttrFilter>,
}

/// Upper bound for city × category requests per run (keeps polling polite).
pub const MAX_COMBOS: usize = 12;

/// The phrases of a query: separated by commas, without repeats.
pub fn phrases(s: &crate::store::Search) -> Vec<String> {
    let v = crate::text::split_phrases(&s.query);
    if v.is_empty() { vec![String::new()] } else { v }
}

/// Readable names of the requests [`build_queries`] makes, in the same order.
pub fn query_labels(s: &crate::store::Search) -> Vec<String> {
    let f = &s.filters;
    let names = |v: Vec<String>| if v.is_empty() { vec![String::new()] } else { v };
    let cities = names(f.cities.iter().map(|c| c.name.clone()).collect());
    let cats = names(f.categories.iter().map(|c| c.name.clone()).collect());
    let mut out = vec![];
    for p in phrases(s) {
        for c in &cities {
            for k in &cats {
                out.push([p.as_str(), c, k].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · "));
            }
        }
    }
    out
}

/// Expand a search into API queries: every phrase × city × category (dedup happens on merge).
pub fn build_queries(s: &crate::store::Search) -> anyhow::Result<Vec<Query>> {
    let f = &s.filters;
    let cities: Vec<Option<i64>> = if !f.cities.is_empty() {
        f.cities.iter().map(|c| Some(c.id)).collect()
    } else {
        vec![s.city_id]
    };
    let cats: Vec<Option<i64>> = if !f.categories.is_empty() {
        f.categories.iter().map(|c| Some(c.id)).collect()
    } else {
        vec![s.category_id]
    };
    let phrases = phrases(s);
    let combos = phrases.len() * cities.len() * cats.len();
    if combos > MAX_COMBOS {
        anyhow::bail!("{}", crate::i18n::trf("слишком много запросов: фразы × города × категории = {0}×{1}×{2} = {3}, максимум {4}", &[&phrases.len(), &cities.len(), &cats.len(), &combos, &MAX_COMBOS]));
    }
    let mut out = vec![];
    for p in &phrases {
        for c in &cities {
            for k in &cats {
                out.push(Query {
                    domain: s.domain.clone(),
                    query: p.clone(),
                    min_price: s.min_price,
                    max_price: s.max_price,
                    city_id: *c,
                    distance: if c.is_some() { s.distance } else { None },
                    category_id: *k,
                    region_id: if c.is_none() { f.region_id } else { None },
                    states: f.states.clone(),
                    seller: f.seller.clone(),
                    attrs: crate::olx::attrs::query_params(&f.attrs, *k),
                    category_path: None,
                    category_label: None,
                    // polling always reads newest-first, whatever sort the user picked
                    sort: Sort::Newest,
                });
            }
        }
    }
    Ok(out)
}

/// Merge result pages from several queries, first occurrence wins.
pub fn merge_unique(pages: Vec<Vec<Listing>>) -> Vec<Listing> {
    let mut seen = std::collections::HashSet::new();
    pages.into_iter().flatten().filter(|l| seen.insert(l.id)).collect()
}

/// Publication date as typed in the dialog: `DD/MM/YY`, `DD/MM/YYYY` or `YYYY-MM-DD`.
pub fn parse_pub_date(s: Option<&str>) -> Option<chrono::NaiveDate> {
    let s = s?.trim();
    if s.is_empty() {
        return None;
    }
    for fmt in ["%d/%m/%y", "%d/%m/%Y", "%Y-%m-%d"] {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, fmt) {
            return Some(d);
        }
    }
    None
}

/// The date a listing counts by: published or renewed, whichever is later.
pub fn listed_at(l: &Listing) -> Option<chrono::DateTime<chrono::Utc>> {
    effective_date(l.created.as_deref(), l.refreshed.as_deref())
}

/// The later of the dates that can be read (RFC3339).
pub fn effective_date(created: Option<&str>, refreshed: Option<&str>) -> Option<chrono::DateTime<chrono::Utc>> {
    let read = |s: Option<&str>| s.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&chrono::Utc));
    read(created).max(read(refreshed))
}

/// Start of the wanted publication period, if there is one: results older than this need not be read.
pub fn period_start(f: &Filters, now: chrono::DateTime<chrono::Utc>) -> Option<chrono::DateTime<chrono::Utc>> {
    let hours = f.published_within_h.and_then(chrono::Duration::try_hours).and_then(|h| now.checked_sub_signed(h));
    // the day is the one of the ad's own time zone: one day of reserve
    let from = parse_pub_date(f.published_from.as_deref()).and_then(|d| d.pred_opt()).and_then(|d| d.and_hms_opt(0, 0, 0)).map(|d| d.and_utc());
    hours.max(from)
}

/// Is the publication period usable? A date that cannot be read must be reported, never ignored.
pub fn check_dates(f: &Filters) -> anyhow::Result<()> {
    let read = |s: &Option<String>| match s.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => parse_pub_date(Some(t)).map(Some).ok_or_else(|| anyhow::anyhow!("{}", crate::i18n::trf("Не понял дату публикации «{0}»: нужен вид ДД/ММ/ГГГГ", &[&t]))),
        None => Ok(None),
    };
    if let (Some(a), Some(b)) = (read(&f.published_from)?, read(&f.published_to)?)
        && a > b
    {
        anyhow::bail!("{}", crate::i18n::tr("Дата публикации «от» позже даты «до»"));
    }
    if f.published_within_h.is_some_and(|h| h <= 0) {
        anyhow::bail!("{}", crate::i18n::tr("Срок публикации должен быть больше нуля"));
    }
    Ok(())
}

/// Local filters: exclude words always, the rest as configured. Unknown values (e.g. exchange not
/// stated by the ad) are never used to drop a listing unless the filter explicitly asks for them; a publication
/// period does: an ad without a date cannot be shown as published within it.
pub fn apply_client(items: Vec<Listing>, f: &Filters, exclude: &str, now: chrono::DateTime<chrono::Utc>) -> Vec<Listing> {
    let words: Vec<String> = exclude.split(',').map(|w| crate::text::fold(w.trim())).filter(|w| !w.is_empty()).collect();
    items
        .into_iter()
        .filter(|l| {
            let t = crate::text::fold(&l.title);
            if words.iter().any(|w| t.contains(w)) {
                return false;
            }
            if f.states.len() == 1 && l.state.as_deref().is_some_and(|s| s != f.states[0]) {
                return false;
            }
            match f.exchange {
                Some(true) if l.exchange != Some(true) => return false,
                Some(false) if l.exchange == Some(true) => return false,
                _ => {}
            }
            let want_business = f.seller.as_deref().and_then(|s| match s {
                "business" => Some(true),
                "private" => Some(false),
                _ => None,
            });
            if want_business.is_some_and(|biz| l.business.is_some_and(|b| b != biz)) {
                return false;
            }
            // a renewed ad counts by its renewal: that is also the date the site itself shows and orders by
            let at = listed_at(l);
            if let (Some(h), Some(at)) = (f.published_within_h, at)
                && now - at > chrono::Duration::hours(h)
            {
                return false;
            }
            let created = [&l.created, &l.refreshed].into_iter().filter_map(|c| chrono::DateTime::parse_from_rfc3339(c.as_deref()?).ok()).max();
            let (from, to) = (parse_pub_date(f.published_from.as_deref()), parse_pub_date(f.published_to.as_deref()));
            match created.as_ref().map(|c| c.date_naive()) {
                Some(d) if from.is_some_and(|f| d < f) || to.is_some_and(|t| d > t) => return false,
                None if f.published_within_h.is_some() || from.is_some() || to.is_some() => return false,
                _ => {}
            }
            true
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Search;

    fn l(id: i64, title: &str) -> Listing {
        Listing { id, title: title.into(), ..Default::default() }
    }

    #[test]
    fn combos_dedup_and_cap() {
        let mut s = Search { domain: "olx.pl".into(), query: "q".into(), city_id: Some(9), distance: Some(5), ..Default::default() };
        s.filters.cities = vec![CityRef { id: 1, name: "a".into() }, CityRef { id: 2, name: "b".into() }];
        s.filters.categories = vec![CategoryRef { id: 10, name: "x".into() }, CategoryRef { id: 11, name: "y".into() }];
        let q = build_queries(&s).unwrap();
        assert_eq!(q.len(), 4);
        assert!(q.iter().all(|q| q.distance == Some(5)));
        s.filters.cities = (0..7).map(|i| CityRef { id: i, name: "c".into() }).collect();
        assert!(build_queries(&s).is_err());
        // region only applies without a city
        let r = Search { domain: "olx.pl".into(), filters: Filters { region_id: Some(4), ..Default::default() }, ..Default::default() };
        assert_eq!(build_queries(&r).unwrap()[0].region_id, Some(4));
        assert_eq!(merge_unique(vec![vec![l(1, "a"), l(2, "b")], vec![l(2, "b"), l(3, "c")]]).len(), 3);
    }

    #[test]
    fn exclude_words_ignore_case_and_diacritics_in_every_market_language() {
        let now = chrono::Utc::now();
        let items = vec![l(1, "Rower USZKODZONY rama"), l(2, "Telefon stricată ecranul"), l(3, "Велосипед ёлка"), l(4, "Rower w dobrym stanie"), l(5, "Bicicletă bună")];
        let kept = |ex: &str| apply_client(items.clone(), &Filters::default(), ex, now).into_iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(kept("uszkodzony"), vec![2, 3, 4, 5]);
        assert_eq!(kept("STRICATA, defect"), vec![1, 3, 4, 5], "Romanian: «stricata» matches «stricată»");
        assert_eq!(kept("елка"), vec![1, 2, 4, 5], "Russian ё/е");
        assert_eq!(kept("bicicleta"), vec![1, 2, 3, 4], "«bicicleta» matches «Bicicletă»");
        assert_eq!(kept("stanie, bună"), vec![1, 2, 3], "the word «bună» typed with its diacritic matches the same title, both sides are folded");
    }

    #[test]
    fn client_filters() {
        let now = chrono::Utc::now();
        let mut ex = l(1, "Zamiana na iphone");
        ex.exchange = Some(true);
        let plain = l(2, "plain");
        let mut old = l(3, "old");
        old.created = Some((now - chrono::Duration::hours(48)).to_rfc3339());
        let mut biz = l(4, "biz");
        biz.business = Some(true);
        let all = || vec![ex.clone(), plain.clone(), old.clone(), biz.clone()];
        let ids = |v: Vec<Listing>| v.into_iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(apply_client(all(), &Filters { exchange: Some(true), ..Default::default() }, "", now)), vec![1]);
        assert_eq!(ids(apply_client(all(), &Filters { exchange: Some(false), ..Default::default() }, "", now)), vec![2, 3, 4]);
        assert_eq!(ids(apply_client(all(), &Filters { published_within_h: Some(24), ..Default::default() }, "", now)), Vec::<i64>::new(), "no date or an old one: not published within a day");
        assert_eq!(ids(apply_client(all(), &Filters { seller: Some("private".into()), ..Default::default() }, "", now)), vec![1, 2, 3]);
        assert_eq!(ids(apply_client(all(), &Filters::default(), "zamiana, biz", now)), vec![2, 3]);
    }

    #[test]
    fn published_date_range_is_inclusive_and_unreadable_dates_are_reported() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-26T12:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let mut a = l(1, "a");
        a.created = Some("2026-12-20T10:00:00Z".into());
        let mut b = l(2, "b");
        b.created = Some("2026-11-01T10:00:00Z".into());
        let all = || vec![a.clone(), b.clone()];
        let ids = |v: Vec<Listing>| v.into_iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(apply_client(all(), &Filters { published_from: Some("01/12/2026".into()), ..Default::default() }, "", now)), vec![1]);
        assert_eq!(ids(apply_client(all(), &Filters { published_to: Some("30/11/2026".into()), ..Default::default() }, "", now)), vec![2]);
        assert_eq!(
            ids(apply_client(all(), &Filters { published_from: Some("20/12/2026".into()), published_to: Some("20/12/2026".into()), ..Default::default() }, "", now)),
            vec![1],
            "the range ends are inclusive"
        );
        // an ad without a date cannot be claimed to be published within the period; without a period it stays
        assert!(ids(apply_client(vec![l(3, "c")], &Filters { published_from: Some("01/01/2026".into()), ..Default::default() }, "", now)).is_empty());
        assert_eq!(ids(apply_client(vec![l(3, "c")], &Filters::default(), "", now)), vec![3]);
        // half an hour over the limit is over the limit
        let mut c = l(4, "d");
        c.created = Some("2026-12-25T11:30:00Z".into());
        assert!(apply_client(vec![c], &Filters { published_within_h: Some(24), ..Default::default() }, "", now).is_empty());
        let f = |from: &str, to: &str| Filters { published_from: Some(from.into()), published_to: Some(to.into()), ..Default::default() };
        assert!(check_dates(&f("basura", "")).unwrap_err().to_string().contains("basura"));
        assert!(check_dates(&f("31/12/2026", "01/12/2026")).is_err() && check_dates(&f(" ", "2026-12-01")).is_ok() && check_dates(&Filters::default()).is_ok());
        assert!(check_dates(&Filters { published_within_h: Some(0), ..Default::default() }).is_err());
    }
}

#[cfg(test)]
mod attr_tests {
    use super::*;
    use crate::olx::attrs::AttrFilter;

    #[test]
    fn queries_carry_only_the_attributes_of_their_own_category() {
        let mut s = crate::store::Search { domain: "olx.kz".into(), query: "x".into(), ..Default::default() };
        s.filters.categories = vec![CategoryRef { id: 1107, name: "Toyota".into() }, CategoryRef { id: 85, name: "Phones".into() }];
        s.filters.attrs = vec![
            AttrFilter { key: "filter_enum_model".into(), values: vec!["camry".into()], category_id: Some(1107), ..Default::default() },
            AttrFilter { key: "filter_enum_mobile_phone_manufacturer".into(), values: vec!["2065".into()], category_id: Some(85), ..Default::default() },
        ];
        let qs = build_queries(&s).unwrap();
        let keys = |cat: i64| qs.iter().find(|q| q.category_id == Some(cat)).unwrap().attrs.iter().map(|a| a.0.clone()).collect::<Vec<_>>();
        assert_eq!(keys(1107), ["filter_enum_model[0]"]);
        assert_eq!(keys(85), ["filter_enum_mobile_phone_manufacturer[0]"]);
    }

    #[test]
    fn a_search_without_attributes_builds_the_same_queries_as_before() {
        let mut s = crate::store::Search { domain: "olx.kz".into(), query: "x".into(), ..Default::default() };
        s.filters.categories = vec![CategoryRef { id: 44, name: "Phones".into() }];
        assert!(build_queries(&s).unwrap().iter().all(|q| q.attrs.is_empty()));
    }
}

#[cfg(test)]
mod date_tests {
    use super::*;

    #[test]
    fn effective_date_prefers_later() {
        let dt = effective_date(
            Some("2024-01-01T00:00:00Z"),
            Some("2024-06-01T00:00:00Z"),
        )
        .unwrap();
        assert_eq!(dt.to_rfc3339(), "2024-06-01T00:00:00+00:00");
    }

    #[test]
    fn effective_date_created_later() {
        let dt = effective_date(
            Some("2025-01-01T00:00:00Z"),
            Some("2024-01-01T00:00:00Z"),
        )
        .unwrap();
        assert_eq!(dt.to_rfc3339(), "2025-01-01T00:00:00+00:00");
    }

    #[test]
    fn effective_date_single_and_garbage() {
        let dt = effective_date(Some("2024-01-01T00:00:00Z"), Some("not a date"))
            .unwrap();
        assert_eq!(dt.to_rfc3339(), "2024-01-01T00:00:00+00:00");
    }

    #[test]
    fn effective_date_none_when_unparseable() {
        assert_eq!(effective_date(None, None), None);
        assert_eq!(effective_date(Some("junk"), None), None);
        assert_eq!(effective_date(None, Some("")), None);
    }
}
