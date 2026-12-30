//! The real estate window: what the program has collected about flats of one deal and one city, as plain numbers.
//! Everything is computed from the ads in the database. They are asking prices of the ads the program has seen,
//! which depend on its searches: the result says so (`reference`) instead of passing for the whole market.
use super::assess::{probable_duplicates, Ad, Pool, MIN_COMPS};
use super::metrics::{self, Accuracy, Age, Cuts, Effect, Pick, Trend, Yield};
use super::facts::{category, Deal, Property};
use crate::sml::market::{histogram, outliers, stats, Bin, Stats};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Weeks shown at most (the newest ones).
const MAX_WEEKS: usize = 26;
/// Rows of the district table.
const MAX_DISTRICTS: usize = 30;
const BINS: usize = 10;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Request {
    /// `flat` / `house` / `room` / `commercial` / `land`; the one with most ads when absent or unknown.
    pub property: Option<String>,
    /// `sale` / `rent_long` / `rent_daily`; the one with more ads when absent or unknown.
    pub deal: Option<String>,
    /// The city with most ads when absent.
    pub city: Option<String>,
    /// Only these room counts (empty = all).
    pub rooms: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub key: String,
    pub n: usize,
}

/// A group of ads; `stats` only from [`MIN_COMPS`] ads (a median of three is not a market).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub label: String,
    pub n: usize,
    pub stats: Option<Stats>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    /// Monday of the week, `YYYY-MM-DD`.
    pub from: String,
    pub n: usize,
    pub median: f64,
}

/// How many ads of the segment state each fact: a fall tells that the source changed its pages.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Quality {
    pub ads: usize,
    pub area: usize,
    pub rooms: usize,
    pub district: usize,
    pub floor: usize,
}

/// A search that reads the whole category of the city, without a price limit or a phrase.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reference {
    pub search_id: i64,
    pub name: String,
    pub total_listings: i64,
    /// `none` / `loading` / `waiting_retry` / `failed` / `partial` / `site_limited` / `complete` (see [`crate::loader::Progress`]).
    pub state: String,
    /// Ads the site says there are; `found_is_minimum` when it stops counting.
    pub found: Option<i64>,
    pub found_is_minimum: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Overview {
    pub property: String,
    pub properties: Vec<Choice>,
    pub deal: String,
    pub city: String,
    pub currency: String,
    pub deals: Vec<Choice>,
    pub cities: Vec<Choice>,
    /// Ads of the segment, probable copies left out.
    pub ads: usize,
    pub copies: usize,
    /// Of `ads`: with a price and an area, so with a price per m².
    pub priced: usize,
    pub outliers: usize,
    /// Another currency than the segment's: not counted.
    pub other_currency: usize,
    /// Rooms and shared flats, daily rent, basements: left out by their titles.
    pub special: usize,
    pub stats: Option<Stats>,
    pub bins: Vec<Bin>,
    pub by_rooms: Vec<Group>,
    pub by_district: Vec<Group>,
    pub no_district: usize,
    pub by_area: Vec<Group>,
    pub by_year: Vec<Group>,
    pub by_building: Vec<Group>,
    pub by_renovation: Vec<Group>,
    pub by_market: Vec<Group>,
    pub by_class: Vec<Group>,
    pub weekly: Vec<Week>,
    pub trend: Option<Trend>,
    pub accuracy: Option<Accuracy>,
    pub effects: Vec<Effect>,
    pub age: Option<Age>,
    pub cuts: Option<Cuts>,
    /// By number of rooms, then the whole city; both deals, whatever deal and rooms are chosen.
    pub yields: Vec<Yield>,
    pub below: Vec<Pick>,
    pub suspicious: Vec<Pick>,
    pub quality: Quality,
    /// Set by the caller: the reference search of this city and deal, if there is one.
    pub reference: Option<Reference>,
}

fn fold(s: &Option<String>) -> String {
    s.as_deref().map(str::trim).map(crate::text::fold).unwrap_or_default()
}

/// The most frequent spelling of each folded name, with the number of ads.
fn names<'a>(items: impl Iterator<Item = &'a Option<String>>) -> Vec<(String, String, usize)> {
    let mut by: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for s in items {
        let key = fold(s);
        if key.is_empty() {
            continue;
        }
        *by.entry(key).or_default().entry(s.as_deref().unwrap_or("").trim().to_string()).or_default() += 1;
    }
    let mut out: Vec<(String, String, usize)> = by
        .into_iter()
        .map(|(k, spellings)| {
            let n = spellings.values().sum();
            let best = spellings.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0))).map(|x| x.0).unwrap_or_default();
            (k, best, n)
        })
        .collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
    out
}

fn group(label: String, values: &[f64]) -> Group {
    Group { label, n: values.len(), stats: if values.len() >= MIN_COMPS { stats(values) } else { None } }
}

fn monday(published: &str) -> Option<String> {
    use chrono::Datelike;
    let d = chrono::DateTime::parse_from_rfc3339(published).ok()?.date_naive();
    Some((d - chrono::Duration::days(i64::from(d.weekday().num_days_from_monday()))).format("%Y-%m-%d").to_string())
}

/// Groups of a stated fact, the largest first; ads that do not state it are in none.
fn by_fact<'a>(kept: &[(&'a Ad, f64)], fact: impl Fn(&'a Ad) -> Option<String>) -> Vec<Group> {
    let mut m: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (a, v) in kept {
        if let Some(k) = fact(a) {
            m.entry(k).or_default().push(*v);
        }
    }
    m.into_iter().map(|(k, v)| group(k, &v)).filter(|g| g.stats.is_some()).collect()
}

fn area_band(a: f64) -> &'static str {
    match a {
        ..40.0 => "a0",
        ..60.0 => "a40",
        ..80.0 => "a60",
        ..100.0 => "a80",
        _ => "a99",
    }
}

pub fn overview(ads: &[Ad], req: &Request) -> Overview {
    overview_at(ads, req, chrono::Utc::now())
}

fn overview_at(ads: &[Ad], req: &Request, now: chrono::DateTime<chrono::Utc>) -> Overview {
    let mut out = Overview::default();
    // every kind and every deal the site has is offered, also with no ads yet: a reference search can be made for it
    let of = |p: Property, d: Deal| ads.iter().filter(|a| a.property == p && a.deal == d).count();
    let deals = |p: Property| [Deal::Sale, Deal::RentLong, Deal::RentDaily].into_iter().filter(move |d| category(*d, p).is_some());
    out.properties = Property::ALL.into_iter().map(|p| Choice { key: p.key().into(), n: deals(p).map(|d| of(p, d)).sum() }).collect();
    // the first of equals: `max_by_key` alone would take the last one
    let property = req.property.as_deref().and_then(Property::from_key).unwrap_or_else(|| Property::ALL.into_iter().rev().max_by_key(|p| deals(*p).map(|d| of(*p, d)).sum::<usize>()).unwrap_or_default());
    out.property = property.key().into();
    out.deals = deals(property).map(|d| Choice { key: d.key().into(), n: of(property, d) }).collect();
    let deal = req.deal.as_deref().and_then(Deal::from_key).filter(|d| category(*d, property).is_some()).unwrap_or_else(|| deals(property).collect::<Vec<_>>().into_iter().rev().max_by_key(|d| of(property, *d)).unwrap_or_default());
    out.deal = deal.key().into();
    let ads: Vec<Ad> = ads.iter().filter(|a| a.property == property).cloned().collect();
    let of_deal: Vec<&Ad> = ads.iter().filter(|a| a.deal == deal).collect();

    let cities = names(of_deal.iter().map(|a| &a.city));
    out.cities = cities.iter().map(|c| Choice { key: c.1.clone(), n: c.2 }).collect();
    let wanted = req.city.as_deref().map(str::trim).map(crate::text::fold).filter(|c| cities.iter().any(|x| &x.0 == c));
    let Some((city_key, city_name, _)) = wanted.and_then(|w| cities.iter().find(|c| c.0 == w)).or(cities.first()) else { return out };
    out.city = city_name.clone();
    let in_city: Vec<&Ad> = of_deal.into_iter().filter(|a| &fold(&a.city) == city_key).collect();

    // the currency of most ads; the others cannot be compared with them
    let mut cur: BTreeMap<String, usize> = BTreeMap::new();
    for a in &in_city {
        if let Some(c) = a.currency.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            *cur.entry(c.to_uppercase()).or_default() += 1;
        }
    }
    out.currency = cur.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0))).map(|x| x.0.clone()).unwrap_or_default();
    let same_currency = |a: &Ad| a.currency.as_deref().map(|c| c.trim().to_uppercase()) == Some(out.currency.clone());
    out.other_currency = in_city.iter().filter(|a| !same_currency(a)).count();
    let segment: Vec<Ad> = in_city.into_iter().filter(|a| same_currency(a)).cloned().collect();
    out.special = segment.iter().filter(|a| a.special().is_some()).count();
    let segment: Vec<Ad> = segment.into_iter().filter(|a| a.special().is_none()).collect();

    // both deals of the city: the yield compares them
    let both: Vec<Ad> = ads.iter().filter(|a| &fold(&a.city) == city_key && same_currency(a) && a.special().is_none()).cloned().collect();
    let both_copies = probable_duplicates(&both);
    // premises mix prices per m² and per whole, land is rented by a handful of ads
    out.yields = if !property.is_home() { vec![] } else { metrics::yields(&both.iter().filter(|a| !both_copies.contains(&a.key)).collect::<Vec<_>>()) };

    let pool = Pool::new(segment.clone());
    let copies: HashSet<String> = probable_duplicates(&segment);
    out.copies = copies.len();
    let segment: Vec<&Ad> = segment.iter().filter(|a| !copies.contains(&a.key)).filter(|a| property != Property::Flat || req.rooms.is_empty() || a.rooms.is_some_and(|r| req.rooms.contains(&r))).collect();
    out.ads = segment.len();
    out.quality = Quality {
        ads: segment.len(),
        area: segment.iter().filter(|a| a.area_m2.is_some()).count(),
        rooms: segment.iter().filter(|a| a.rooms.is_some()).count(),
        district: segment.iter().filter(|a| !fold(&a.district).is_empty()).count(),
        floor: segment.iter().filter(|a| a.floor.is_some()).count(),
    };

    let priced: Vec<(&Ad, f64)> = segment.iter().filter_map(|a| a.price_m2().map(|m| (*a, m))).collect();
    out.priced = priced.len();
    let all: Vec<f64> = priced.iter().map(|p| p.1).collect();
    let far: HashSet<usize> = outliers(&all).into_iter().collect();
    out.outliers = far.len();
    let kept: Vec<(&Ad, f64)> = priced.iter().enumerate().filter(|(i, _)| !far.contains(i)).map(|(_, p)| *p).collect();
    let values: Vec<f64> = kept.iter().map(|p| p.1).collect();
    if values.len() >= MIN_COMPS {
        out.stats = stats(&values);
        out.bins = histogram(&values, BINS);
    }

    let checked = metrics::check(&pool, &priced.iter().map(|p| p.0).collect::<Vec<_>>());
    if let Some(l) = metrics::learn(&checked, priced.len()) {
        if l.accuracy.usable() {
            (out.below, out.suspicious) = metrics::picks(&checked, &pool);
        }
        (out.accuracy, out.effects) = (Some(l.accuracy), l.effects);
    }
    out.age = metrics::age(&segment, now);
    out.cuts = metrics::cuts(&segment);
    out.trend = metrics::trend(&checked, now);
    if property == Property::Flat {
        out.by_area = by_fact(&kept, |a| a.area_m2.map(|x| area_band(x).into()));
    }
    out.by_class = by_fact(&kept, |a| a.housing_class.clone());
    out.by_year = by_fact(&kept, |a| a.year_built.map(|y| metrics::year_group(y).into()));
    out.by_building = by_fact(&kept, |a| a.building.clone());
    out.by_renovation = by_fact(&kept, |a| a.renovation.clone());
    out.by_market = by_fact(&kept, |a| a.market.clone());

    let mut rooms: BTreeMap<u8, Vec<f64>> = BTreeMap::new();
    let mut districts: HashMap<String, Vec<f64>> = HashMap::new();
    let mut weeks: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (a, m2) in &kept {
        if let Some(r) = a.rooms {
            rooms.entry(r).or_default().push(*m2);
        }
        match fold(&a.district) {
            d if d.is_empty() => out.no_district += 1,
            d => districts.entry(d).or_default().push(*m2),
        }
        if let Some(w) = a.published.as_deref().and_then(monday) {
            weeks.entry(w).or_default().push(*m2);
        }
    }
    out.by_rooms = rooms.into_iter().map(|(r, v)| group(r.to_string(), &v)).collect();
    let labels = names(kept.iter().map(|p| &p.0.district));
    let mut by_district: Vec<Group> = labels.iter().filter_map(|(k, label, _)| districts.get(k).map(|v| group(label.clone(), v))).filter(|g| g.stats.is_some()).collect();
    by_district.sort_by(|a, b| b.n.cmp(&a.n).then_with(|| a.label.cmp(&b.label)));
    by_district.truncate(MAX_DISTRICTS);
    out.by_district = by_district;
    let mut weekly: Vec<Week> = weeks
        .into_iter()
        .filter(|(_, v)| v.len() >= MIN_COMPS)
        .filter_map(|(from, v)| stats(&v).map(|s| Week { from, n: v.len(), median: s.median }))
        .collect();
    let skip = weekly.len().saturating_sub(MAX_WEEKS);
    out.weekly = weekly.split_off(skip);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ad(id: i64, city: &str, rooms: Option<u8>, per_m2: f64, district: Option<&str>, published: Option<&str>) -> Ad {
        Ad {
            key: format!("olx.kz:{id}"),
            deal: Deal::Sale,
            rooms,
            area_m2: Some(50.0),
            price: Some(per_m2 * 50.0),
            currency: Some("KZT".into()),
            city: Some(city.into()),
            district: district.map(Into::into),
            market: None,
            floor: Some(1 + (id % 9) as u16),
            floors: Some(9),
            photo: Some(format!("p{id}")),
            title: format!("Квартира {id}"),
            published: published.map(Into::into),
            ..Default::default()
        }
    }
    fn req(city: &str) -> Request {
        Request { city: Some(city.into()), ..Default::default() }
    }

    #[test]
    fn nothing_collected_gives_an_empty_overview() {
        let o = overview(&[], &Request::default());
        assert_eq!((o.ads, o.priced, o.city.as_str(), o.stats.is_none(), o.cities.len()), (0, 0, "", true, 0));
        assert_eq!(o.deals.iter().map(|d| d.n).sum::<usize>(), 0);
    }

    #[test]
    fn the_city_with_most_ads_is_chosen_and_other_cities_never_mix() {
        let mut ads: Vec<Ad> = (0..12).map(|i| ad(i, "Алматы", Some(2), 800_000.0 + 1_000.0 * i as f64, Some("Бостандыкский"), None)).collect();
        ads.extend((100..106).map(|i| ad(i, "Астана", Some(2), 400_000.0 + 1_000.0 * (i - 100) as f64, None, None)));
        let o = overview(&ads, &Request::default());
        assert_eq!((o.city.as_str(), o.ads, o.priced), ("Алматы", 12, 12));
        assert_eq!(o.cities.iter().map(|c| (c.key.as_str(), c.n)).collect::<Vec<_>>(), [("Алматы", 12), ("Астана", 6)]);
        let m = o.stats.unwrap().median;
        assert!((m - 805_500.0).abs() < 1.0, "{m}");
        let a = overview(&ads, &req("астана"));
        assert_eq!((a.city.as_str(), a.ads), ("Астана", 6), "the choice ignores case");
        assert!((a.stats.unwrap().median - 402_500.0).abs() < 1.0);
        assert_eq!(overview(&ads, &req("Нигде")).city, "Алматы", "an unknown city falls back to the busiest one");
    }

    #[test]
    fn groups_need_five_ads_and_the_districts_without_a_name_are_counted() {
        let mut ads: Vec<Ad> = (0..8).map(|i| ad(i, "Алматы", Some(2), 800_000.0 + 1_000.0 * i as f64, Some("Бостандыкский"), None)).collect();
        ads.extend((10..13).map(|i| ad(i, "Алматы", Some(3), 805_000.0 + 1_000.0 * i as f64, Some("Медеуский"), None)));
        ads.extend((20..24).map(|i| ad(i, "Алматы", Some(1), 790_000.0 + 1_000.0 * i as f64, None, None)));
        let o = overview(&ads, &req("Алматы"));
        let rooms: Vec<(&str, usize, bool)> = o.by_rooms.iter().map(|g| (g.label.as_str(), g.n, g.stats.is_some())).collect();
        assert_eq!(rooms, [("1", 4, false), ("2", 8, true), ("3", 3, false)]);
        assert_eq!(o.by_district.iter().map(|g| (g.label.as_str(), g.n)).collect::<Vec<_>>(), [("Бостандыкский", 8)], "Медеуский has 3 ads: no row");
        assert_eq!(o.no_district, 4);
        assert_eq!((o.quality.ads, o.quality.district, o.quality.area), (15, 11, 15));
    }

    #[test]
    fn a_room_filter_narrows_everything_and_too_few_ads_give_no_statistics() {
        let ads: Vec<Ad> = (0..9).map(|i| ad(i, "Алматы", Some(1 + (i % 2) as u8), 800_000.0 + 1_000.0 * i as f64, None, None)).collect();
        let all = overview(&ads, &req("Алматы"));
        assert!(all.stats.is_some() && all.ads == 9);
        let one = overview(&ads, &Request { rooms: vec![1], ..req("Алматы") });
        assert_eq!((one.ads, one.by_rooms.len()), (5, 1));
        let two = overview(&ads, &Request { rooms: vec![2], ..req("Алматы") });
        assert_eq!((two.ads, two.stats.is_none(), two.bins.is_empty()), (4, true, true), "4 ads: no median");
    }

    #[test]
    fn outliers_copies_and_other_currencies_are_counted_and_left_out() {
        let mut ads: Vec<Ad> = (0..20).map(|i| ad(i, "Алматы", Some(2), 800_000.0 + 1_000.0 * i as f64, None, None)).collect();
        ads.push(ad(90, "Алматы", Some(2), 9_000_000.0, None, None));
        let mut copy = ads[3].clone();
        copy.key = "olx.kz:91".into();
        copy.price = copy.price.map(|p| p * 1.004);
        ads.push(copy);
        ads.push(Ad { currency: Some("USD".into()), ..ad(92, "Алматы", Some(2), 1_000.0, None, None) });
        let o = overview(&ads, &req("Алматы"));
        assert_eq!((o.ads, o.copies, o.other_currency, o.outliers, o.priced, o.currency.as_str()), (21, 1, 1, 1, 21, "KZT"));
        assert!(o.stats.unwrap().max < 900_000.0, "the dear outlier is not in the numbers");
    }

    #[test]
    fn weeks_are_built_from_publication_dates_and_a_thin_week_is_not_shown() {
        let mut ads = vec![];
        // 2026-12-07 is a Monday: six ads in that week (Mon..Sat), six in the next week, three in the one before
        for (i, day) in ["2026-12-07", "2026-12-08", "2026-12-09", "2026-12-10", "2026-12-11", "2026-12-13"].iter().enumerate() {
            ads.push(ad(i as i64, "Алматы", Some(2), 800_000.0 + 1_000.0 * i as f64, None, Some(&format!("{day}T10:00:00+05:00"))));
        }
        for (i, day) in ["2026-12-14", "2026-12-15", "2026-12-16", "2026-12-17", "2026-12-18", "2026-12-20"].iter().enumerate() {
            ads.push(ad(10 + i as i64, "Алматы", Some(2), 810_000.0 + 1_000.0 * i as f64, None, Some(&format!("{day}T10:00:00+05:00"))));
        }
        for (i, day) in ["2026-11-30", "2026-12-01", "2026-12-02"].iter().enumerate() {
            ads.push(ad(20 + i as i64, "Алматы", Some(2), 700_000.0 + 1_000.0 * i as f64, None, Some(&format!("{day}T10:00:00+05:00"))));
        }
        ads.push(ad(30, "Алматы", Some(2), 805_000.0, None, None)); // no date: counted elsewhere, never in a week
        let o = overview(&ads, &req("Алматы"));
        assert_eq!(o.weekly.iter().map(|w| (w.from.as_str(), w.n)).collect::<Vec<_>>(), [("2026-12-07", 6), ("2026-12-14", 6)]);
        assert!((o.weekly[0].median - 802_500.0).abs() < 1.0 && (o.weekly[1].median - 812_500.0).abs() < 1.0, "{:?}", o.weekly);
    }

    #[test]
    fn the_kind_with_most_ads_is_shown_and_every_kind_is_offered() {
        let mut ads: Vec<Ad> = (0..6).map(|i| ad(i, "Алматы", Some(2), 800_000.0, None, None)).collect();
        ads.extend((10..22).map(|i| Ad { property: Property::Land, ..ad(i, "Астана", None, 5_000.0 + i as f64, None, None) }));
        let o = overview(&ads, &Request::default());
        assert_eq!((o.property.as_str(), o.deal.as_str(), o.city.as_str(), o.ads), ("land", "sale", "Астана", 12));
        assert_eq!(o.properties.iter().map(|p| (p.key.as_str(), p.n)).collect::<Vec<_>>(), [("flat", 6), ("house", 0), ("room", 0), ("commercial", 0), ("land", 12)]);
        assert_eq!(o.deals.len(), 2, "no land by the day");
        let f = overview(&ads, &Request { property: Some("flat".into()), deal: Some("rent_daily".into()), ..Default::default() });
        assert_eq!((f.deal.as_str(), f.ads, f.cities.len()), ("rent_daily", 0, 0), "asked for, nothing yet");
        let none = overview(&[], &Request::default());
        assert_eq!((none.property.as_str(), none.deal.as_str()), ("flat", "sale"));
    }

    #[test]
    fn rent_and_sale_are_separate_and_the_busier_deal_is_the_default() {
        let mut ads: Vec<Ad> = (0..6).map(|i| ad(i, "Алматы", Some(2), 800_000.0 + 1_000.0 * i as f64, None, None)).collect();
        ads.extend((10..20).map(|i| Ad { deal: Deal::RentLong, ..ad(i, "Алматы", Some(2), 3_000.0 + 10.0 * i as f64, None, None) }));
        let o = overview(&ads, &Request::default());
        assert_eq!((o.deal.as_str(), o.ads), ("rent_long", 10));
        assert_eq!(o.deals.iter().map(|d| (d.key.as_str(), d.n)).collect::<Vec<_>>(), [("sale", 6), ("rent_long", 10), ("rent_daily", 0)]);
        let s = overview(&ads, &Request { deal: Some("sale".into()), ..Default::default() });
        assert_eq!((s.deal.as_str(), s.ads), ("sale", 6));
        assert_eq!(overview(&ads, &Request { deal: Some("barter".into()), ..Default::default() }).deal, "rent_long", "an unknown deal is ignored");
    }
}
