//! Price per m² of a flat against comparable ads: plain statistics of what the program has collected.
//! Rules: nothing is guessed (a missing price, area, room count or city gives a reason, not a number); the
//! comparison never mixes deals, currencies, cities or room counts; too few comparables give no verdict;
//! the numbers are asking prices, not sale prices.
use super::facts::{Deal, Property};
use crate::sml::market::{outliers, stats};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Fewer comparables than this: no estimate at all.
pub const MIN_COMPS: usize = 5;
/// From this many comparables the estimate is no longer called approximate.
pub const ENOUGH_COMPS: usize = 15;
/// Share of the area that still counts as a similar flat, by [`Step`].
const NARROW: f64 = 0.20;
const WIDE: f64 = 0.30;
/// A repost has the area within this many m² and the price within [`COPY_PRICE`] (share).
const COPY_AREA: f64 = 0.5;
const COPY_PRICE: f64 = 0.01;

/// What the program knows about one ad for the comparison.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Ad {
    /// `domain:listing_id`
    pub key: String,
    pub deal: Deal,
    pub property: Property,
    pub rooms: Option<u8>,
    pub area_m2: Option<f64>,
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub city: Option<String>,
    pub district: Option<String>,
    /// `vtorichnyy_rynok` / `novostroyka`…: compared only when both ads state it.
    pub market: Option<String>,
    pub floor: Option<u16>,
    pub floors: Option<u16>,
    pub photo: Option<String>,
    pub title: String,
    /// When the seller published the ad (RFC 3339); the overview groups ads by week with it.
    pub published: Option<String>,
    pub year_built: Option<u16>,
    pub building: Option<String>,
    pub renovation: Option<String>,
    pub housing_class: Option<String>,
    /// Land of a house, in units of 100 m².
    pub plot: Option<f64>,
    /// The first price the program saw.
    pub first_price: Option<f64>,
}

/// What the title says an ad offers instead of an ordinary flat. Such ads have other prices and are compared with nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Special {
    /// A place or a room in a shared flat.
    Share,
    /// Rent by the day, published among long rents.
    Daily,
    /// Rent by the hour: neither a day nor a month.
    Hourly,
    /// A basement or semi-basement.
    Basement,
}

impl Ad {
    /// Only flats: a room is sold as a room in its own category, a basement is an ordinary shop.
    pub fn special(&self) -> Option<Special> {
        super::words::special_of(&self.title).filter(|s| self.property == Property::Flat && !(self.deal == Deal::RentDaily && *s == Special::Daily))
    }

    /// Flats are compared by the number of rooms; the other kinds by area alone.
    fn rooms_key(&self) -> Option<u8> {
        if self.property == Property::Flat { self.rooms } else { Some(0) }
    }

    /// Price of one m²; `None` when the price or the area is unknown.
    pub fn price_m2(&self) -> Option<f64> {
        if !self.property.shows_price_m2() {
            return None;
        }
        match (self.price, self.area_m2) {
            (Some(p), Some(a)) if p > 0.0 && a > 0.0 && p.is_finite() && a.is_finite() => Some(p / a),
            _ => None,
        }
    }
}

/// How wide the search for comparables had to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Step {
    /// The same district, the same room count, the area within 20 %.
    District,
    /// The whole city, the same room count, the area within 20 %.
    City,
    /// The whole city, the same room count, the area within 30 %.
    CityWide,
}

impl Step {
    /// How far the area of a comparable may be, as a share.
    fn share(self) -> f64 {
        if self == Step::CityWide { WIDE } else { NARROW }
    }
}

/// Where the ad stands among its comparables (the quartiles of their price per m²).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Position {
    BelowTypical,
    Typical,
    AboveTypical,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Assessment {
    pub price_m2: f64,
    pub step: Step,
    /// Comparables the numbers are made of (after the outliers were set aside).
    pub n: usize,
    /// Comparables set aside as outliers (1.5 × IQR).
    pub outliers: usize,
    pub median: f64,
    pub q1: f64,
    pub q3: f64,
    /// Price per m² against the median, percent.
    pub deviation_pct: f64,
    pub position: Position,
    /// Fewer than [`ENOUGH_COMPS`] comparables.
    pub approximate: bool,
    /// Comparables with a lower price per m².
    pub cheaper: usize,
}

/// Why there is no estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Gap {
    NoPrice,
    NoArea,
    NoRooms,
    NoCity,
    /// Business premises: some prices are for the whole, some for one m², and kinds differ tenfold. On real ads an
    /// estimate missed by 80 %, so none is given.
    Varied,
    /// Not an ordinary flat.
    Special(Special),
    /// The most comparables found by any step.
    TooFew(usize),
}

pub type Outcome = Result<Assessment, Gap>;

fn fold(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(crate::text::fold)
}

/// An ad with the texts compared in it already folded, so that millions of comparisons allocate nothing.
struct Prep {
    ad: Ad,
    currency: Option<String>,
    city: Option<String>,
    district: Option<String>,
    title: String,
    price_m2: Option<f64>,
    special: Option<Special>,
}

impl Prep {
    fn new(ad: Ad) -> Self {
        Self { currency: fold(&ad.currency), city: fold(&ad.city), district: fold(&ad.district), title: crate::text::fold(ad.title.trim()), price_m2: ad.price_m2(), special: ad.special(), ad }
    }
}

/// Is `b` probably the same flat as `a` published again? Every number must be stated by both and agree, and the
/// photo or the title must be the same: one address with the same figures is not enough (new buildings repeat flats).
fn copy(a: &Prep, b: &Prep) -> bool {
    let (x, y) = (&a.ad, &b.ad);
    // numbers first: they reject almost every pair without touching a string
    // a flat has a floor to agree on; for the rest what is stated must be the same
    let place = x.floor == y.floor && x.floors == y.floors && x.rooms == y.rooms;
    let stated = x.property != Property::Flat || (x.rooms.is_some() && x.floor.is_some() && x.floors.is_some());
    x.deal == y.deal
        && x.property == y.property
        && place && stated
        && matches!((x.area_m2, y.area_m2), (Some(p), Some(q)) if (p - q).abs() <= COPY_AREA)
        && matches!((x.price, y.price), (Some(p), Some(q)) if p > 0.0 && q > 0.0 && (p - q).abs() / p.max(q) <= COPY_PRICE)
        && a.currency.is_some() && a.currency == b.currency
        && a.city.is_some() && a.city == b.city
        && (x.photo.is_some() && x.photo == y.photo || !a.title.is_empty() && a.title == b.title)
}

pub fn looks_like_copy(a: &Ad, b: &Ad) -> bool {
    copy(&Prep::new(a.clone()), &Prep::new(b.clone()))
}

/// Deal, kind, city, rooms, floor and floors: copies agree on all of them (0 = not stated).
type Place<'a> = (Deal, Property, &'a str, u8, u16, u16);

/// `true` for every ad that is a probable copy of a cheaper one (the cheapest copy stays). Nothing is deleted.
fn copies(preps: &[Prep]) -> Vec<bool> {
    let mut groups: HashMap<Place, Vec<usize>> = HashMap::new();
    for (i, p) in preps.iter().enumerate() {
        if let Some(city) = p.city.as_deref() {
            groups.entry((p.ad.deal, p.ad.property, city, p.ad.rooms.unwrap_or(0), p.ad.floor.unwrap_or(0), p.ad.floors.unwrap_or(0))).or_default().push(i);
        }
    }
    let mut out = vec![false; preps.len()];
    for mut g in groups.into_values() {
        g.sort_by(|&x, &y| preps[x].ad.price.unwrap_or(f64::MAX).total_cmp(&preps[y].ad.price.unwrap_or(f64::MAX)).then_with(|| preps[x].ad.key.cmp(&preps[y].ad.key)));
        let mut kept: Vec<usize> = vec![];
        for i in g {
            let Some(price) = preps[i].ad.price.filter(|p| *p > 0.0) else { continue };
            // a copy is at most 1 % cheaper than the ad, and the kept ones are in ascending price
            let from = kept.partition_point(|&k| preps[k].ad.price.unwrap_or(0.0) < price * (1.0 - COPY_PRICE));
            if kept[from..].iter().any(|&k| copy(&preps[k], &preps[i])) {
                out[i] = true;
            } else {
                kept.push(i);
            }
        }
    }
    out
}

/// Keys of the ads that are probable copies of a cheaper one.
pub fn probable_duplicates(ads: &[Ad]) -> HashSet<String> {
    let preps: Vec<Prep> = ads.iter().cloned().map(Prep::new).collect();
    copies(&preps).into_iter().zip(&preps).filter(|(c, _)| *c).map(|(_, p)| p.ad.key.clone()).collect()
}

type Segment = (Deal, Property, String, String, u8);

/// Everything collected so far, ready for comparisons. Probable copies are left out of the comparables.
pub struct Pool {
    ads: Vec<Prep>,
    /// Ads of one deal, currency, city and room count, by area (ascending).
    index: HashMap<Segment, Vec<usize>>,
    /// The same, further split by district.
    by_district: HashMap<(Segment, String), Vec<usize>>,
    /// Keys of the ads that were left out as probable copies of a cheaper one.
    copies: HashSet<String>,
}

impl Pool {
    pub fn new(ads: Vec<Ad>) -> Self {
        let preps: Vec<Prep> = ads.into_iter().map(Prep::new).collect();
        let dup = copies(&preps);
        let copy_keys: HashSet<String> = preps.iter().zip(&dup).filter(|(_, d)| **d).map(|(p, _)| p.ad.key.clone()).collect();
        let ads: Vec<Prep> = preps.into_iter().zip(dup).filter(|(_, d)| !*d).map(|(p, _)| p).collect();
        let mut index: HashMap<Segment, Vec<usize>> = HashMap::new();
        let mut by_district: HashMap<(Segment, String), Vec<usize>> = HashMap::new();
        for (i, p) in ads.iter().enumerate().filter(|(_, p)| p.special.is_none()) {
            if let (Some(cur), Some(city), Some(rooms), Some(_), Some(_)) = (&p.currency, &p.city, p.ad.rooms_key(), p.ad.area_m2, p.price_m2) {
                let seg = (p.ad.deal, p.ad.property, cur.clone(), city.clone(), rooms);
                if let Some(d) = &p.district {
                    by_district.entry((seg.clone(), d.clone())).or_default().push(i);
                }
                index.entry(seg).or_default().push(i);
            }
        }
        for v in index.values_mut().chain(by_district.values_mut()) {
            v.sort_by(|&x, &y| ads[x].ad.area_m2.unwrap_or(0.0).total_cmp(&ads[y].ad.area_m2.unwrap_or(0.0)));
        }
        Self { ads, index, by_district, copies: copy_keys }
    }

    /// Is this ad a probable copy of a cheaper one (and so not a comparable of anything)?
    pub fn is_copy(&self, key: &str) -> bool {
        self.copies.contains(key)
    }

    pub fn len(&self) -> usize {
        self.ads.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ads.is_empty()
    }

    /// Ads one step looks at, by area.
    fn list_of(&self, step: Step, seg: &Segment, me: &Prep) -> &[usize] {
        let found = match (step, &me.district) {
            (Step::District, Some(d)) => self.by_district.get(&(seg.clone(), d.clone())),
            (Step::District, None) => None,
            _ => self.index.get(seg),
        };
        found.map_or(&[], Vec::as_slice)
    }

    /// The comparables of `list` (ads by area) whose area is within `share` of `area`, outliers set aside:
    /// `(kept, set aside)`. The ad itself and its copies never count.
    fn prices(&self, list: &[usize], ad: &Ad, me: &Prep, area: f64, share: f64) -> (Vec<&Prep>, usize) {
        let (lo, hi) = (area * (1.0 - share), area * (1.0 + share));
        let start = list.partition_point(|&i| self.ads[i].ad.area_m2.unwrap_or(0.0) < lo);
        let all: Vec<&Prep> = list[start..]
            .iter()
            .map(|&i| &self.ads[i])
            .take_while(|c| c.ad.area_m2.unwrap_or(f64::MAX) <= hi)
            .filter(|c| c.ad.key != ad.key)
            .filter(|c| match (&ad.market, &c.ad.market) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            })
            .filter(|c| c.price_m2.is_some() && !copy(me, c))
            .collect();
        let values: Vec<f64> = all.iter().filter_map(|c| c.price_m2).collect();
        let out: HashSet<usize> = outliers(&values).into_iter().collect();
        let kept = all.iter().enumerate().filter(|(i, _)| !out.contains(i)).map(|(_, c)| *c).collect();
        (kept, out.len())
    }

    /// The ads an estimate of this step was made of, the nearest in area first.
    pub fn comparables(&self, ad: &Ad, step: Step, limit: usize) -> Vec<Ad> {
        let me = Prep::new(ad.clone());
        let (Some(area), Some(rooms), Some(city), Some(cur)) = (ad.area_m2, ad.rooms_key(), me.city.clone(), me.currency.clone()) else { return vec![] };
        let list = self.list_of(step, &(ad.deal, ad.property, cur, city, rooms), &me);
        let (mut found, _) = self.prices(list, ad, &me, area, step.share());
        let far = |c: &Prep| (c.ad.area_m2.unwrap_or(f64::MAX) - area).abs();
        found.sort_by(|a, b| far(a).total_cmp(&far(b)).then_with(|| a.ad.key.cmp(&b.ad.key)));
        found.into_iter().take(limit).map(|c| c.ad.clone()).collect()
    }

    /// [`assess`](Self::assess) of many ads, on several threads when there are enough of them.
    pub fn assess_all(&self, ads: &[&Ad]) -> Vec<Outcome> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        if ads.len() < 500 || threads == 1 {
            return ads.iter().map(|a| self.assess(a)).collect();
        }
        std::thread::scope(|s| {
            let parts: Vec<_> = ads.chunks(ads.len().div_ceil(threads)).map(|c| s.spawn(move || c.iter().map(|a| self.assess(a)).collect::<Vec<_>>())).collect();
            parts.into_iter().flat_map(|p| p.join().expect("an estimate does not panic")).collect()
        })
    }

    /// The ad's price per m² against comparables of the same segment. The ad itself and its copies are not counted.
    pub fn assess(&self, ad: &Ad) -> Outcome {
        let me = Prep::new(ad.clone());
        if let Some(s) = me.special {
            return Err(Gap::Special(s));
        }
        if !ad.property.shows_price_m2() {
            return Err(Gap::Varied);
        }
        let (Some(_), Some(price_m2)) = (ad.price.filter(|p| *p > 0.0), me.price_m2) else {
            return Err(if ad.price.is_none_or(|p| p <= 0.0) { Gap::NoPrice } else { Gap::NoArea });
        };
        let area = ad.area_m2.ok_or(Gap::NoArea)?;
        let rooms = ad.rooms_key().ok_or(Gap::NoRooms)?;
        let city = me.city.clone().ok_or(Gap::NoCity)?;
        let cur = me.currency.clone().ok_or(Gap::NoPrice)?;
        let seg = (ad.deal, ad.property, cur, city, rooms);
        // The steps from the most specific one; the walk stops at the first with enough comparables.
        let mut tried: Vec<(Step, Vec<f64>, usize)> = vec![];
        for step in [Step::District, Step::City, Step::CityWide] {
            let (kept, out) = self.prices(self.list_of(step, &seg, &me), ad, &me, area, step.share());
            let kept: Vec<f64> = kept.into_iter().filter_map(|c| c.price_m2).collect();
            let enough = kept.len() >= ENOUGH_COMPS;
            tried.push((step, kept, out));
            if enough {
                break;
            }
        }
        // enough comparables: the last step tried; else the step with the most (the more specific one on a tie), if it reaches the minimum
        let pick = tried.last().filter(|t| t.1.len() >= ENOUGH_COMPS).or_else(|| tried.iter().rev().max_by_key(|t| t.1.len()).filter(|t| t.1.len() >= MIN_COMPS));
        let Some((step, prices, set_aside)) = pick else {
            return Err(Gap::TooFew(tried.iter().map(|t| t.1.len()).max().unwrap_or(0)));
        };
        let s = stats(prices).ok_or(Gap::TooFew(0))?;
        let position = if price_m2 < s.q1 {
            Position::BelowTypical
        } else if price_m2 > s.q3 {
            Position::AboveTypical
        } else {
            Position::Typical
        };
        Ok(Assessment {
            price_m2,
            step: *step,
            n: s.count,
            outliers: *set_aside,
            median: s.median,
            q1: s.q1,
            q3: s.q3,
            deviation_pct: (price_m2 / s.median - 1.0) * 100.0,
            position,
            approximate: s.count < ENOUGH_COMPS,
            cheaper: prices.iter().filter(|p| **p < price_m2).count(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ad(id: i64, price_m2: f64, area: f64) -> Ad {
        Ad {
            key: format!("olx.kz:{id}"),
            deal: Deal::Sale,
            rooms: Some(2),
            area_m2: Some(area),
            price: Some(price_m2 * area),
            currency: Some("KZT".into()),
            city: Some("Алматы".into()),
            district: Some("Бостандыкский".into()),
            market: None,
            floor: Some(3),
            floors: Some(9),
            photo: Some(format!("p{id}")),
            title: format!("Квартира {id}"),
            ..Default::default()
        }
    }
    /// `n` comparables of 50 m² with the price per m² from 800 000 upwards in steps of 1 000.
    fn pool(n: i64) -> Vec<Ad> {
        (0..n).map(|i| ad(100 + i, 800_000.0 + 1_000.0 * i as f64, 50.0 + (i % 5) as f64)).collect()
    }

    #[test]
    fn the_price_per_m2_needs_a_price_and_an_area() {
        assert_eq!(ad(1, 1.0, 50.0).price_m2(), Some(1.0));
        for (p, a) in [(None, Some(50.0)), (Some(1.0), None), (Some(0.0), Some(50.0)), (Some(1.0), Some(0.0)), (Some(f64::NAN), Some(5.0))] {
            assert_eq!(Ad { price: p, area_m2: a, ..ad(1, 1.0, 50.0) }.price_m2(), None, "{p:?} {a:?}");
        }
    }

    /// Titles seen on olx.kz.
    #[test]
    fn shared_daily_and_basement_ads_are_told_from_ordinary_flats() {
        use Special::*;
        for (t, want) in [
            ("Подселение в 1 комнату большую", Some(Share)),
            ("Астана СРОЧНО! Подселениеге 1 қыз керек", Some(Share)),
            ("Сдается комната на Аксай 3", Some(Share)),
            ("сдам срочно в аренду комнату", Some(Share)),
            ("Сдам квартиру посуточно  ,по часам,на ночь.", Some(Hourly)),
            ("Квартира посуточно на сутки", Some(Daily)),
            ("Почасовая аренда квартиры", Some(Hourly)),
            ("2ух комнатная квартира в цокольном этаже", Some(Basement)),
            ("Продам квартиру ПОДВАЛ", Some(Basement)),
            ("Продоем полуподвал.Можно под бизнес.", Some(Basement)),
            ("2 комнатная квартира", None),
            ("Квартира 2 комнаты", None),
            ("Сдам квартиру, не посуточно", None),
            ("Сдам квартиру без подселения", None),
            ("Однокомнатная квартира", None),
        ] {
            assert_eq!(crate::realty::words::special_of(t), want, "{t}");
        }
        // they are neither compared nor comparables
        let mut ads = pool(20);
        ads.extend((0..10).map(|i| Ad { title: "Квартира в подвале".into(), ..ad(500 + i, 200_000.0, 52.0) }));
        let p = Pool::new(ads.clone());
        assert_eq!(p.assess(&ads[25]), Err(Gap::Special(Basement)));
        assert_eq!(p.assess(&ad(1, 815_000.0, 52.0)).unwrap().n, 20);
    }

    #[test]
    fn kinds_of_property_never_mix_and_only_flats_need_rooms() {
        let house = |id: i64, v: f64| Ad { property: Property::House, rooms: None, floor: None, floors: None, ..ad(id, v, 100.0) };
        let mut ads: Vec<Ad> = (0..20).map(|i| house(i, 300_000.0 + 1_000.0 * i as f64)).collect();
        ads.extend((100..120).map(|i| Ad { property: Property::Commercial, ..ad(i, 900_000.0, 100.0) }));
        let p = Pool::new(ads.clone());
        let a = p.assess(&house(500, 310_000.0)).unwrap();
        assert!(a.n == 20 && (a.median - 309_500.0).abs() < 1.0, "{a:?}");
        // the same house published twice: same photo, area and price
        let copy = Ad { key: "x:1".into(), title: "другое".into(), ..ads[3].clone() };
        assert!(looks_like_copy(&ads[3], &copy) && !looks_like_copy(&ads[3], &Ad { floors: Some(2), ..copy }));
        assert_eq!(p.assess(&ads[25]), Err(Gap::Varied));
        assert_eq!(Ad { title: "Комната в подвале".into(), ..house(1, 1.0) }.special(), None, "the words are about flats");
    }

    #[test]
    fn a_missing_fact_gives_its_reason_and_never_a_number() {
        let p = Pool::new(pool(30));
        let base = ad(1, 850_000.0, 52.0);
        assert_eq!(p.assess(&Ad { price: None, ..base.clone() }), Err(Gap::NoPrice));
        assert_eq!(p.assess(&Ad { area_m2: None, ..base.clone() }), Err(Gap::NoArea));
        assert_eq!(p.assess(&Ad { rooms: None, ..base.clone() }), Err(Gap::NoRooms));
        assert_eq!(p.assess(&Ad { city: Some("  ".into()), ..base.clone() }), Err(Gap::NoCity));
        assert!(p.assess(&base).is_ok());
    }

    #[test]
    fn the_estimate_is_the_median_and_quartiles_of_the_comparables() {
        let p = Pool::new(pool(30));
        let a = p.assess(&ad(1, 815_000.0, 52.0)).unwrap();
        assert_eq!((a.n, a.outliers, a.step, a.approximate), (30, 0, Step::District, false));
        assert!((a.median - 814_500.0).abs() < 1.0, "{}", a.median);
        assert!(a.deviation_pct.abs() < 0.1 && a.position == Position::Typical);
        assert_eq!(p.assess(&ad(1, 700_000.0, 52.0)).unwrap().position, Position::BelowTypical);
        let hi = p.assess(&ad(1, 2_000_000.0, 52.0)).unwrap();
        assert_eq!(hi.position, Position::AboveTypical);
        assert!(hi.deviation_pct > 100.0);
    }

    #[test]
    fn fewer_than_five_comparables_give_no_estimate_and_five_to_fourteen_an_approximate_one() {
        for (n, want) in [(4, None), (5, Some(true)), (14, Some(true)), (15, Some(false))] {
            let r = Pool::new(pool(n)).assess(&ad(1, 810_000.0, 52.0));
            match want {
                None => assert_eq!(r, Err(Gap::TooFew(4)), "n={n}"),
                Some(approx) => assert_eq!(r.unwrap().approximate, approx, "n={n}"),
            }
        }
        assert_eq!(Pool::new(vec![]).assess(&ad(1, 1.0, 50.0)), Err(Gap::TooFew(0)));
    }

    #[test]
    fn segments_are_never_mixed() {
        let mut ads = pool(30);
        // 40 cheaper ads that must not count: other room count, other city, rent, other currency
        for i in 0..10 {
            ads.push(Ad { rooms: Some(3), ..ad(500 + i, 100_000.0, 52.0) });
            ads.push(Ad { city: Some("Астана".into()), ..ad(600 + i, 100_000.0, 52.0) });
            ads.push(Ad { deal: Deal::RentLong, ..ad(700 + i, 100_000.0, 52.0) });
            ads.push(Ad { currency: Some("USD".into()), ..ad(800 + i, 100_000.0, 52.0) });
        }
        let a = Pool::new(ads).assess(&ad(1, 815_000.0, 52.0)).unwrap();
        assert!((a.median - 814_500.0).abs() < 1.0 && a.n == 30, "{a:?}");
    }

    #[test]
    fn the_search_widens_from_the_district_to_the_city() {
        let mut ads: Vec<Ad> = pool(6); // the district has 6
        ads.extend((0..20).map(|i| Ad { district: Some("Алмалинский".into()), ..ad(300 + i, 806_000.0 + 1_000.0 * i as f64, 51.0) }));
        let pool = Pool::new(ads);
        let a = pool.assess(&ad(1, 850_000.0, 52.0)).unwrap();
        assert_eq!((a.step, a.n, a.approximate), (Step::City, 26, false), "6 in the district are not enough, 26 in the city are");
        // an ad without a district never uses the district step
        let none = pool.assess(&Ad { district: None, ..ad(1, 850_000.0, 52.0) }).unwrap();
        assert_eq!(none.step, Step::City);
    }

    #[test]
    fn the_wide_area_window_is_used_when_the_narrow_ones_are_too_small() {
        // 8 flats near 50 m², 8 near 62 m² (a 24 % difference): a 50 m² flat sees 8 in ±20 %, 16 in ±30 %
        let mut ads: Vec<Ad> = (0..8).map(|i| ad(100 + i, 800_000.0 + 1_000.0 * i as f64, 50.0)).collect();
        ads.extend((0..8).map(|i| ad(200 + i, 810_000.0 + 1_000.0 * i as f64, 61.0)));
        let a = Pool::new(ads).assess(&ad(1, 805_000.0, 50.0)).unwrap();
        assert_eq!((a.step, a.n), (Step::CityWide, 16));
    }

    #[test]
    fn outliers_are_set_aside_before_the_median() {
        let mut ads = pool(20);
        ads.push(ad(900, 8_000_000.0, 52.0));
        let a = Pool::new(ads).assess(&ad(1, 815_000.0, 52.0)).unwrap();
        assert_eq!((a.n, a.outliers), (20, 1));
    }

    #[test]
    fn the_ad_itself_and_its_copy_are_not_its_own_comparables() {
        let mine = ad(1, 815_000.0, 52.0);
        let copy = Ad { key: "olx.kz:2".into(), photo: mine.photo.clone(), ..mine.clone() };
        let mut ads = pool(30);
        ads.push(mine.clone());
        ads.push(copy);
        let a = Pool::new(ads).assess(&mine).unwrap();
        assert_eq!(a.n, 30, "{a:?}");
    }

    #[test]
    fn market_is_compared_only_when_both_ads_state_it() {
        let mut ads: Vec<Ad> = pool(20).into_iter().map(|a| Ad { market: Some("vtorichnyy_rynok".into()), ..a }).collect();
        ads.extend((0..20).map(|i| Ad { market: Some("novostroyka".into()), ..ad(400 + i, 1_500_000.0 + 1_000.0 * i as f64, 52.0) }));
        let pool = Pool::new(ads);
        let resale = pool.assess(&Ad { market: Some("vtorichnyy_rynok".into()), ..ad(1, 810_000.0, 52.0) }).unwrap();
        assert_eq!(resale.n, 20);
        let unknown = pool.assess(&ad(1, 810_000.0, 52.0)).unwrap();
        assert_eq!(unknown.n, 40, "an ad that does not say which market it is counts all");
    }

    #[test]
    fn copies_need_every_figure_and_the_same_photo_or_title() {
        let a = ad(1, 800_000.0, 50.0);
        let same_photo = Ad { key: "x:2".into(), photo: a.photo.clone(), title: "другое".into(), price: Some(a.price.unwrap() * 1.005), area_m2: Some(50.3), ..a.clone() };
        assert!(looks_like_copy(&a, &same_photo));
        let same_title = Ad { key: "x:3".into(), photo: Some("other".into()), title: " КВАРТИРА 1 ".into(), ..a.clone() };
        assert!(looks_like_copy(&a, &same_title), "case and spaces do not matter");
        // the same address and figures but another photo and title: a different flat of a new building
        let sibling = Ad { key: "x:4".into(), photo: Some("p".into()), title: "Квартира у парка".into(), ..a.clone() };
        assert!(!looks_like_copy(&a, &sibling));
        for other in [
            Ad { floor: Some(4), ..same_photo.clone() },
            Ad { floors: None, ..same_photo.clone() },
            Ad { rooms: Some(3), ..same_photo.clone() },
            Ad { price: Some(a.price.unwrap() * 1.05), ..same_photo.clone() },
            Ad { area_m2: Some(51.0), ..same_photo.clone() },
            Ad { city: Some("Астана".into()), ..same_photo.clone() },
            Ad { deal: Deal::RentLong, ..same_photo.clone() },
            Ad { currency: None, ..same_photo.clone() },
        ] {
            assert!(!looks_like_copy(&a, &other), "{other:?}");
        }
    }

    #[test]
    fn the_cheapest_copy_stays_and_nothing_else_is_marked() {
        let a = ad(1, 800_000.0, 50.0);
        let dear = Ad { key: "x:2".into(), price: Some(a.price.unwrap() * 1.008), ..a.clone() };
        let other = ad(3, 900_000.0, 70.0);
        let d = probable_duplicates(&[dear.clone(), a.clone(), other]);
        assert_eq!(d, HashSet::from([dear.key]));
    }

    #[test]
    fn a_large_pool_is_assessed_quickly() {
        // 20 000 ads of one city: 8 districts, 4 room counts, floors 1..9 of 5-, 9- and 12-storey houses
        let ads: Vec<Ad> = (0..20_000)
            .map(|i| Ad {
                rooms: Some(1 + (i % 4) as u8),
                district: Some(format!("район {}", i % 8)),
                floor: Some(1 + (i % 9) as u16),
                floors: Some([5, 9, 12][(i % 3) as usize]),
                ..ad(i, 700_000.0 + (i % 997) as f64 * 500.0, 30.0 + (i % 60) as f64)
            })
            .collect();
        let t = std::time::Instant::now();
        let pool = Pool::new(ads.clone());
        let built = t.elapsed();
        let t = std::time::Instant::now();
        let ok = ads.iter().take(5_000).filter(|a| pool.assess(a).is_ok()).count();
        let all = t.elapsed();
        eprintln!("pool of 20k built in {built:?}, 5k assessed in {all:?}");
        assert!(ok > 4_000);
        assert!(built < std::time::Duration::from_secs(3) && all < std::time::Duration::from_secs(8), "too slow: {built:?} / {all:?}");
    }
}
