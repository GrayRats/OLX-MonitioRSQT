//! Metrics of one deal and city, all computed from the collected ads: how far the estimates are from the real asking
//! prices, what moves the price per m², how long ads stay, price cuts, rental yield, the trend and unusual prices.
//!
//! Principles: no coefficient is written into the program, every one is measured on the user's data and shown with the
//! number of ads behind it; corrections are applied only when a check on ads they were not learned from shows a smaller
//! error; too few ads give no number.
use super::assess::{Ad, Assessment, Pool};
use super::facts::{Deal, Property};
use crate::sml::market::stats;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Ads a level (first floor, panel building…) needs before its effect is measured.
const MIN_LEVEL: usize = 15;
/// Ads needed to check the corrections on ads they were not learned from.
const MIN_CHECK: usize = 100;
const FOLDS: usize = 5;
/// Corrections must lower the typical error at least by this share, otherwise the plain median stays.
const WORTH_IT: f64 = 0.97;
/// Ads needed for a figure about time, price cuts, yield or trend.
const MIN_FIGURE: usize = 15;
/// A price this far below the comparables is a reason to check the ad, not a bargain.
const SUSPICIOUS_PCT: f64 = -40.0;
/// With a larger typical error, percent, nothing is said about single ads.
const MAX_ERROR: f64 = 40.0;
const MAX_LIST: usize = 10;
const PASSES: usize = 6;

/// One estimate checked against the ad's own price; the ad did not take part in its own estimate.
pub struct Checked<'a> {
    pub ad: &'a Ad,
    pub est: Assessment,
    /// `ln(price / median of the comparables)`
    pub dev: f64,
}

/// Every ad that can be estimated, with its estimate.
pub fn check<'a>(pool: &Pool, ads: &[&'a Ad]) -> Vec<Checked<'a>> {
    pool.assess_all(ads)
        .into_iter()
        .zip(ads)
        .filter_map(|(o, ad)| {
            let est = o.ok()?;
            let dev = (est.price_m2 / est.median).ln();
            dev.is_finite().then_some(Checked { ad, est, dev })
        })
        .collect()
}

fn median(v: &mut [f64]) -> Option<f64> {
    quantile(v, 0.5)
}

fn quantile(v: &mut [f64], p: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let pos = p * (v.len() - 1) as f64;
    let (lo, frac) = (pos.floor() as usize, pos.fract());
    Some(v[lo] * (1.0 - frac) + v[(lo + 1).min(v.len() - 1)] * frac)
}

fn pct(log: f64) -> f64 {
    (log.exp() - 1.0) * 100.0
}

// ---------------------------------------------------------------- what moves the price

pub fn year_group(y: u16) -> &'static str {
    match y {
        ..1970 => "y0",
        1970..1990 => "y1970",
        1990..2010 => "y1990",
        2010..2020 => "y2010",
        _ => "y2020",
    }
}

/// The levels of the factors an ad states; an unknown factor is left out, never assumed.
pub fn levels(a: &Ad) -> Vec<(&'static str, String)> {
    let mut v = vec![];
    if let Some(p) = a.plot.filter(|_| a.property == Property::House) {
        v.push(("plot", if p < 6.0 { "p0" } else if p <= 10.0 { "p6" } else { "p10" }.to_string()));
    }
    if let Some(f) = a.floor {
        if f == 1 {
            v.push(("floor", "first".to_string()));
        } else if let Some(n) = a.floors {
            v.push(("floor", if f == n { "last" } else { "middle" }.to_string()));
        }
    }
    if let Some(y) = a.year_built {
        v.push(("year", year_group(y).to_string()));
    }
    for (name, value) in [("building", &a.building), ("renovation", &a.renovation), ("class", &a.housing_class)] {
        if let Some(x) = value {
            v.push((name, x.clone()));
        }
    }
    v
}

/// How a level moves the price per m² against comparables, the other factors being held equal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effect {
    pub factor: String,
    pub level: String,
    pub n: usize,
    pub pct: f64,
    /// Range the effect lies in with about 95 % confidence.
    pub low: f64,
    pub high: f64,
    /// The range does not include zero.
    pub clear: bool,
}

/// Effects of the levels as log ratios, fitted together: a level is not credited with what another one explains.
#[derive(Debug, Clone, Default)]
pub struct Model {
    base: f64,
    effects: BTreeMap<(&'static str, String), f64>,
}

impl Model {
    /// Median backfitting: each level gets the median of what the other factors leave unexplained, drawn towards
    /// zero when it has few ads.
    fn fit(data: &[(Vec<(&'static str, String)>, f64)]) -> Self {
        let mut m = Model { base: median(&mut data.iter().map(|d| d.1).collect::<Vec<_>>()).unwrap_or(0.0), ..Default::default() };
        let mut members: BTreeMap<(&'static str, String), Vec<usize>> = BTreeMap::new();
        for (i, (l, _)) in data.iter().enumerate() {
            for x in l {
                members.entry(x.clone()).or_default().push(i);
            }
        }
        members.retain(|_, v| v.len() >= MIN_LEVEL);
        for _ in 0..PASSES {
            for (key, idx) in &members {
                let mut rest: Vec<f64> = idx.iter().map(|&i| data[i].1 - m.predict_without(&data[i].0, Some(key.0))).collect();
                let n = rest.len() as f64;
                let e = median(&mut rest).unwrap_or(0.0) * n / (n + 10.0);
                m.effects.insert(key.clone(), e);
            }
        }
        m
    }

    fn predict_without(&self, levels: &[(&'static str, String)], skip: Option<&str>) -> f64 {
        self.base + levels.iter().filter(|l| Some(l.0) != skip).filter_map(|l| self.effects.get(l)).sum::<f64>()
    }

    pub fn predict(&self, ad: &Ad) -> f64 {
        self.predict_without(&levels(ad), None)
    }

    /// The corrections that apply to an ad, in percent.
    pub fn applied(&self, ad: &Ad) -> Vec<(String, String, f64)> {
        levels(ad).into_iter().filter_map(|l| self.effects.get(&l).map(|e| (l.0.to_string(), l.1.clone(), pct(*e)))).collect()
    }

    fn describe(&self, data: &[(Vec<(&'static str, String)>, f64)]) -> Vec<Effect> {
        let mut out: Vec<Effect> = self
            .effects
            .keys()
            .filter_map(|key| {
                let mut rest: Vec<f64> = data.iter().filter(|d| d.0.contains(key)).map(|d| d.1 - self.predict_without(&d.0, Some(key.0))).collect();
                let (low, mid, high) = interval(&mut rest)?;
                let (low, high, n) = (pct(low), pct(high), rest.len());
                Some(Effect { factor: key.0.into(), level: key.1.clone(), n, pct: pct(mid), low, high, clear: low > 0.0 || high < 0.0 })
            })
            .collect();
        // a factor with one level only says nothing: there is nothing to compare it with
        let mut count: HashMap<String, usize> = HashMap::new();
        out.iter().for_each(|e| *count.entry(e.factor.clone()).or_default() += 1);
        out.retain(|e| count[&e.factor] > 1);
        out
    }
}

// ---------------------------------------------------------------- accuracy

/// Estimates against real asking prices.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Accuracy {
    /// Ads with a price per m² and how many of them could be estimated.
    pub ads: usize,
    pub estimated: usize,
    /// Half of the estimates miss by less than this, percent.
    pub typical_error: f64,
    /// Shares of the estimates within 10 and 20 percent of the price, percent.
    pub within_10: f64,
    pub within_20: f64,
    /// The typical error with corrections, measured on ads they were not learned from; `None` = too few ads.
    pub corrected_error: Option<f64>,
    pub corrections_help: bool,
}

impl Accuracy {
    /// Good enough to say something about a single ad.
    pub fn usable(&self) -> bool {
        self.corrected_error.filter(|_| self.corrections_help).unwrap_or(self.typical_error) <= MAX_ERROR
    }
}

pub struct Learned {
    pub accuracy: Accuracy,
    pub effects: Vec<Effect>,
    pub model: Option<Model>,
    /// Middle half of `actual / expected`, as log ratios.
    spread: (f64, f64),
}

pub fn learn(checked: &[Checked], priced: usize) -> Option<Learned> {
    if checked.len() < MIN_FIGURE {
        return None;
    }
    let data: Vec<(Vec<(&'static str, String)>, f64)> = checked.iter().map(|c| (levels(c.ad), c.dev)).collect();
    let errors = |v: &[f64]| -> Vec<f64> { v.iter().map(|x| pct(*x).abs()).collect() };
    let plain: Vec<f64> = data.iter().map(|d| d.1).collect();
    let abs = errors(&plain);
    let share = |limit: f64| 100.0 * abs.iter().filter(|e| **e <= limit).count() as f64 / abs.len() as f64;
    let typical = median(&mut abs.clone())?;

    let (mut corrected_error, mut left) = (None, vec![]);
    if data.len() >= MIN_CHECK {
        // the order of the ads is by age or price: folds are dealt out by key instead
        let mut order: Vec<usize> = (0..data.len()).collect();
        order.sort_by_key(|&i| crate::ai::fnv1a64(&checked[i].ad.key));
        for fold in 0..FOLDS {
            let train: Vec<_> = order.iter().enumerate().filter(|(k, _)| k % FOLDS != fold).map(|(_, &i)| data[i].clone()).collect();
            let m = Model::fit(&train);
            left.extend(order.iter().enumerate().filter(|(k, _)| k % FOLDS == fold).map(|(_, &i)| data[i].1 - m.predict_without(&data[i].0, None)));
        }
        corrected_error = median(&mut errors(&left));
    }
    let help = corrected_error.is_some_and(|c| c < typical * WORTH_IT);
    let model = Model::fit(&data);
    let mut rest = if help { left } else { plain };
    let spread = (quantile(&mut rest, 0.25)?, quantile(&mut rest, 0.75)?);
    Some(Learned {
        accuracy: Accuracy { ads: priced, estimated: checked.len(), typical_error: typical, within_10: share(10.0), within_20: share(20.0), corrected_error, corrections_help: help },
        effects: model.describe(&data),
        model: help.then_some(model),
        spread,
    })
}

/// The price similar flats are offered for, with the range half of the real prices fall into.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Expected {
    pub price: f64,
    pub from: f64,
    pub to: f64,
    /// `(factor, level, percent)`; empty when corrections do not make the estimates better.
    pub corrections: Vec<(String, String, f64)>,
    pub typical_error: f64,
    /// The ad's own price against `price`, percent.
    pub deviation_pct: f64,
}

pub fn expected(l: &Learned, ad: &Ad, est: &Assessment) -> Option<Expected> {
    if !l.accuracy.usable() {
        return None;
    }
    let (area, own) = (ad.area_m2?, ad.price?);
    let shift = l.model.as_ref().map_or(0.0, |m| m.predict(ad));
    let price = est.median * area * shift.exp();
    Some(Expected {
        price,
        from: price * l.spread.0.exp(),
        to: price * l.spread.1.exp(),
        corrections: l.model.as_ref().map(|m| m.applied(ad)).unwrap_or_default(),
        typical_error: l.accuracy.corrected_error.filter(|_| l.model.is_some()).unwrap_or(l.accuracy.typical_error),
        deviation_pct: (own / price - 1.0) * 100.0,
    })
}

// ---------------------------------------------------------------- time, price cuts, trend, yield, unusual prices

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Age {
    pub n: usize,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    /// Share of the ads older than 60 days, percent.
    pub over_60: f64,
}

pub fn days_since(published: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Option<f64> {
    let d = chrono::DateTime::parse_from_rfc3339(published?).ok()?;
    let days = (now - d.with_timezone(&chrono::Utc)).num_minutes() as f64 / 1440.0;
    (days >= 0.0).then_some(days)
}

pub fn age(ads: &[&Ad], now: chrono::DateTime<chrono::Utc>) -> Option<Age> {
    let mut d: Vec<f64> = ads.iter().filter_map(|a| days_since(a.published.as_deref(), now)).collect();
    if d.len() < MIN_FIGURE {
        return None;
    }
    let old = d.iter().filter(|x| **x > 60.0).count();
    Some(Age { n: d.len(), q1: quantile(&mut d, 0.25)?, median: quantile(&mut d, 0.5)?, q3: quantile(&mut d, 0.75)?, over_60: 100.0 * old as f64 / d.len() as f64 })
}

/// Price changes the program has seen itself (the site does not tell earlier prices).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cuts {
    pub n: usize,
    pub lowered: usize,
    pub raised: usize,
    /// Typical cut, percent (negative); `None` = fewer than five cuts.
    pub median_pct: Option<f64>,
}

pub fn cuts(ads: &[&Ad]) -> Option<Cuts> {
    let change: Vec<f64> = ads.iter().filter_map(|a| Some((a.price? / a.first_price.filter(|p| *p > 0.0)? - 1.0) * 100.0)).collect();
    if change.len() < MIN_FIGURE {
        return None;
    }
    let mut low: Vec<f64> = change.iter().copied().filter(|c| *c < -0.1).collect();
    let raised = change.iter().filter(|c| **c > 0.1).count();
    Some(Cuts { n: change.len(), lowered: low.len(), raised, median_pct: if low.len() >= 5 { median(&mut low) } else { None } })
}

/// Ads published in the last 28 days against those of the 28 days before. Not the raw medians: each ad counts by its
/// distance from its own comparables, so another mix of districts, sizes and rooms does not look like a trend.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trend {
    pub recent: usize,
    pub earlier: usize,
    pub pct: f64,
    pub low: f64,
    pub high: f64,
    /// The range does not include zero; otherwise there is no trend to speak of.
    pub clear: bool,
}

pub fn trend(checked: &[Checked], now: chrono::DateTime<chrono::Utc>) -> Option<Trend> {
    let (mut recent, mut earlier) = (vec![], vec![]);
    for c in checked {
        match days_since(c.ad.published.as_deref(), now) {
            Some(d) if d < 28.0 => recent.push(c.dev),
            Some(d) if d < 56.0 => earlier.push(c.dev),
            _ => {}
        }
    }
    let (a, b) = (interval(&mut recent)?, interval(&mut earlier)?);
    // independent groups: the squared half-widths add up
    let side = |x: f64, y: f64| (x * x + y * y).sqrt();
    let d = a.1 - b.1;
    let (low, high) = (pct(d - side(a.1 - a.0, b.2 - b.1)), pct(d + side(a.2 - a.1, b.1 - b.0)));
    Some(Trend { recent: recent.len(), earlier: earlier.len(), pct: pct(d), low, high, clear: low > 0.0 || high < 0.0 })
}

/// A median with its distribution-free 95 % interval (the order statistics n/2 ± 0.98·√n); `None` for few values.
fn interval(v: &mut [f64]) -> Option<(f64, f64, f64)> {
    if v.len() < MIN_FIGURE {
        return None;
    }
    let mid = median(v)?;
    let (n, half) = (v.len(), 0.98 * (v.len() as f64).sqrt());
    let at = |x: f64| v[(x.round().max(0.0) as usize).min(n - 1)];
    Some((at(n as f64 / 2.0 - half), mid, at(n as f64 / 2.0 + half)))
}

/// Yearly rent of an m² against its price, before taxes, repairs and empty months.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Yield {
    /// Number of rooms; empty = all flats of the city.
    pub rooms: String,
    pub sale_n: usize,
    pub rent_n: usize,
    pub sale_m2: f64,
    pub rent_m2: f64,
    pub pct: f64,
    pub years: f64,
}

/// `ads` = all ads of one kind of property, city and currency, both deals, copies left out.
pub fn yields(ads: &[&Ad]) -> Vec<Yield> {
    let of = |deal: Deal, rooms: Option<u8>| -> Option<(usize, f64)> {
        let all: Vec<f64> = ads.iter().filter(|a| a.deal == deal && (rooms.is_none() || a.rooms == rooms)).filter_map(|a| a.price_m2()).collect();
        let far = crate::sml::market::outliers(&all);
        let kept: Vec<f64> = all.iter().enumerate().filter(|(i, _)| far.binary_search(i).is_err()).map(|x| *x.1).collect();
        (kept.len() >= MIN_FIGURE).then(|| stats(&kept).map(|s| (s.count, s.median)))?
    };
    // the mix of small and large flats differs between sale and rent, so the figure per room count is the better one
    let row = |rooms: Option<u8>| {
        let ((sale_n, sale), (rent_n, rent)) = (of(Deal::Sale, rooms)?, of(Deal::RentLong, rooms)?);
        let pct = rent * 12.0 / sale * 100.0;
        Some(Yield { rooms: rooms.map(|r| r.to_string()).unwrap_or_default(), sale_n, rent_n, sale_m2: sale, rent_m2: rent, pct, years: 100.0 / pct })
    };
    let by_rooms = ads.iter().any(|a| a.property == Property::Flat);
    (1..=6).filter(|_| by_rooms).filter_map(|r| row(Some(r))).chain(row(None)).collect()
}

/// An ad with its distance from comparables, for the lists of the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub key: String,
    pub title: String,
    pub price: f64,
    pub price_m2: f64,
    pub area_m2: f64,
    pub district: Option<String>,
    pub pct: f64,
    pub n: usize,
}

/// `(below the typical range, suspiciously cheap)`, the farthest first. Rough estimates and copies do not count.
pub fn picks(checked: &[Checked], pool: &Pool) -> (Vec<Pick>, Vec<Pick>) {
    let mut all: Vec<Pick> = checked
        .iter()
        .filter(|c| !c.est.approximate && c.est.price_m2 < c.est.q1 && !pool.is_copy(&c.ad.key))
        .filter_map(|c| Some(Pick { key: c.ad.key.clone(), title: c.ad.title.clone(), price: c.ad.price?, price_m2: c.est.price_m2, area_m2: c.ad.area_m2?, district: c.ad.district.clone(), pct: c.est.deviation_pct, n: c.est.n }))
        .collect();
    all.sort_by(|a, b| a.pct.total_cmp(&b.pct).then_with(|| a.key.cmp(&b.key)));
    let (mut odd, mut below): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| p.pct <= SUSPICIOUS_PCT);
    odd.truncate(MAX_LIST);
    below.truncate(MAX_LIST);
    (below, odd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339("2026-12-30T00:00:00Z").unwrap().into()
    }
    /// Repeatable noise in -1..1.
    fn noise(i: i64) -> f64 {
        (crate::ai::fnv1a64(&format!("n{i}")) % 2001) as f64 / 1000.0 - 1.0
    }
    fn flat(i: i64, per_m2: f64) -> Ad {
        let area = 40.0 + (i % 21) as f64;
        Ad {
            key: format!("olx.kz:{i}"),
            rooms: Some(2),
            area_m2: Some(area),
            price: Some(per_m2 * area),
            currency: Some("KZT".into()),
            city: Some("Алматы".into()),
            floor: Some(2 + (i % 7) as u16),
            floors: Some(9),
            photo: Some(format!("p{i}")),
            title: format!("Квартира {i}"),
            ..Default::default()
        }
    }
    /// Panel houses are 12 % cheaper and ground floors 6 % cheaper; panel houses have more ground floors, so a naive
    /// comparison would credit the floor with a part of the panel's effect.
    fn city(n: i64) -> Vec<Ad> {
        (0..n)
            .map(|i| {
                let panel = i % 3 == 0;
                let first = if panel { i % 2 == 0 } else { i % 10 == 1 };
                let v = 800_000.0 * (if panel { 0.88 } else { 1.0 }) * (if first { 0.94 } else { 1.0 }) * (1.0 + 0.05 * noise(i));
                let a = flat(i, v);
                Ad { building: Some(if panel { "panelnyi" } else { "kirpichnyi" }.into()), floor: if first { Some(1) } else { a.floor }, ..a }
            })
            .collect()
    }
    fn learned(ads: &[Ad]) -> Learned {
        let pool = Pool::new(ads.to_vec());
        learn(&check(&pool, &ads.iter().collect::<Vec<_>>()), ads.len()).unwrap()
    }

    #[test]
    fn known_effects_are_found_and_not_mixed_up() {
        let l = learned(&city(900));
        let e = |f: &str, v: &str| l.effects.iter().find(|e| e.factor == f && e.level == v).unwrap_or_else(|| panic!("{f}/{v}: {:?}", l.effects)).clone();
        let gap = |a: Effect, b: Effect| ((1.0 + a.pct / 100.0) / (1.0 + b.pct / 100.0) - 1.0) * 100.0;
        let panel = gap(e("building", "panelnyi"), e("building", "kirpichnyi"));
        assert!((panel + 12.0).abs() < 1.5, "panel against brick: {panel}");
        let floor = gap(e("floor", "first"), e("floor", "middle"));
        assert!((floor + 6.0).abs() < 1.5, "the first floor against the middle ones: {floor}");
        assert!(e("building", "panelnyi").clear && e("floor", "first").clear);
        assert!(l.accuracy.corrections_help && l.model.is_some(), "{:?}", l.accuracy);
        assert!(l.accuracy.corrected_error.unwrap() < 3.5 && l.accuracy.typical_error > 4.0, "{:?}", l.accuracy);
    }

    #[test]
    fn noise_does_not_become_a_correction() {
        // the house type is random here and moves nothing
        let ads: Vec<Ad> = (0..600).map(|i| Ad { building: Some(["a", "b", "c"][(crate::ai::fnv1a64(&format!("b{i}")) % 3) as usize].into()), ..flat(i, 800_000.0 * (1.0 + 0.15 * noise(i))) }).collect();
        let l = learned(&ads);
        assert!(!l.accuracy.corrections_help && l.model.is_none(), "{:?}", l.accuracy);
        assert!(l.effects.iter().all(|e| e.pct.abs() < 3.5), "{:?}", l.effects);
        let pool = Pool::new(ads.clone());
        let x = expected(&l, &ads[5], &pool.assess(&ads[5]).unwrap()).unwrap();
        assert!(x.corrections.is_empty());
    }

    #[test]
    fn the_accuracy_is_measured_without_the_ad_itself() {
        // all prices equal but one: its error is its distance from the others, not zero
        let mut ads: Vec<Ad> = (0..40).map(|i| flat(i, 800_000.0)).collect();
        ads[0] = flat(0, 1_000_000.0);
        let pool = Pool::new(ads.clone());
        let c = check(&pool, &ads.iter().collect::<Vec<_>>());
        assert!((pct(c[0].dev) - 25.0).abs() < 0.01, "{}", pct(c[0].dev));
        let a = learned(&ads).accuracy;
        assert_eq!((a.ads, a.estimated, a.corrected_error, a.corrections_help), (40, 40, None, false), "too few ads to check corrections");
        assert!(a.typical_error < 0.01 && (a.within_10 - 97.5).abs() < 0.01);
        assert!(learn(&c[..10], 10).is_none());
    }

    #[test]
    fn the_expected_price_uses_the_corrections_and_a_range_from_real_errors() {
        let ads = city(900);
        let (l, pool) = (learned(&ads), Pool::new(ads.clone()));
        let panel = ads.iter().find(|a| a.building.as_deref() == Some("panelnyi") && a.floor == Some(1)).unwrap();
        let est = pool.assess(panel).unwrap();
        let x = expected(&l, panel, &est).unwrap();
        let truth = 800_000.0 * 0.88 * 0.94 * panel.area_m2.unwrap();
        assert!((x.price / truth - 1.0).abs() < 0.03, "{} against {truth}", x.price);
        assert!(x.price < est.median * panel.area_m2.unwrap(), "cheaper than the plain median");
        assert!(x.from < x.price && x.price < x.to && x.corrections.len() == 2, "{x:?}");
        // the range holds about half of the prices
        let inside = ads.iter().filter(|a| pool.assess(a).ok().and_then(|e| expected(&l, a, &e)).is_some_and(|x| a.price.unwrap() >= x.from && a.price.unwrap() <= x.to)).count();
        assert!((400..500).contains(&inside), "{inside} of 900");
    }

    #[test]
    fn a_wild_market_gets_its_error_but_no_expected_price() {
        // prices from a third to three times the middle
        let ads: Vec<Ad> = (0..200).map(|i| flat(i, 800_000.0 * (1.1 * noise(i)).exp())).collect();
        let (l, pool) = (learned(&ads), Pool::new(ads.clone()));
        assert!(l.accuracy.typical_error > MAX_ERROR && !l.accuracy.usable(), "{:?}", l.accuracy);
        assert!(expected(&l, &ads[5], &pool.assess(&ads[5]).unwrap()).is_none());
    }

    #[test]
    fn age_cuts_and_trend_need_enough_ads() {
        let at = |d: i64| (now() - chrono::Duration::days(d)).to_rfc3339();
        let ads: Vec<Ad> = (0..40).map(|i| Ad { published: Some(at(i * 2)), first_price: Some(100.0), price: Some(if i < 6 { 95.0 } else if i == 6 { 105.0 } else { 100.0 }), ..flat(i, 1.0) }).collect();
        let r: Vec<&Ad> = ads.iter().collect();
        let a = age(&r, now()).unwrap();
        assert_eq!((a.n, a.median, a.over_60), (40, 39.0, 100.0 * 9.0 / 40.0));
        assert!(age(&r[..14], now()).is_none());
        let c = cuts(&r).unwrap();
        assert_eq!((c.n, c.lowered, c.raised, c.median_pct.map(f64::round)), (40, 6, 1, Some(-5.0)));
        assert_eq!(cuts(&r[4..]).unwrap().median_pct, None, "two cuts have no typical size");
        assert_eq!(days_since(Some("2099-01-01T00:00:00Z"), now()), None);
    }

    #[test]
    fn a_trend_is_not_made_of_another_mix_or_of_noise() {
        let at = |d: i64| (now() - chrono::Duration::days(d)).to_rfc3339();
        // `up` = change of the last 28 days; the recent ads are mostly in a district twice as dear
        let run = |up: f64| {
            let ads: Vec<Ad> = (0..240)
                .map(|i| {
                    let recent = i % 2 == 0;
                    let dear = if recent { i % 6 != 0 } else { i % 6 == 1 };
                    let v = if dear { 1_600_000.0 } else { 800_000.0 } * if recent { 1.0 + up } else { 1.0 } * (1.0 + 0.04 * noise(i));
                    Ad { published: Some(at(if recent { i % 27 } else { 29 + i % 26 })), district: Some(if dear { "A" } else { "B" }.into()), ..flat(i, v) }
                })
                .collect();
            let pool = Pool::new(ads.clone());
            trend(&check(&pool, &ads.iter().collect::<Vec<_>>()), now()).unwrap()
        };
        let none = run(0.0);
        assert!(!none.clear && none.pct.abs() < 2.0, "only the mix changed: {none:?}");
        let up = run(0.10);
        assert!(up.clear && (up.pct - 10.0).abs() < 3.0, "{up:?}");
    }

    #[test]
    fn the_yield_compares_rent_and_price_of_the_same_rooms() {
        let mut ads: Vec<Ad> = (0..20).map(|i| flat(i, 800_000.0)).collect();
        ads.extend((100..120).map(|i| Ad { deal: Deal::RentLong, ..flat(i, 5_000.0) }));
        ads.extend((200..205).map(|i| Ad { deal: Deal::RentLong, rooms: Some(1), ..flat(i, 9_000.0) }));
        let y = yields(&ads.iter().collect::<Vec<_>>());
        assert_eq!(y.iter().map(|y| y.rooms.as_str()).collect::<Vec<_>>(), ["2", ""], "five rents of 1 room are too few");
        assert!((y[0].pct - 7.5).abs() < 1e-9 && (y[0].years - 13.333).abs() < 0.01, "{y:?}");
        assert!(yields(&ads[..20].iter().collect::<Vec<_>>()).is_empty(), "no rent, no yield");
    }

    #[test]
    fn cheap_ads_are_listed_and_very_cheap_ones_are_kept_apart() {
        let mut ads: Vec<Ad> = (0..60).map(|i| flat(i, 800_000.0 * (1.0 + 0.05 * noise(i)))).collect();
        ads.push(flat(100, 650_000.0));
        ads.push(flat(101, 200_000.0));
        let pool = Pool::new(ads.clone());
        let (below, odd) = picks(&check(&pool, &ads.iter().collect::<Vec<_>>()), &pool);
        assert_eq!((below[0].key.as_str(), odd.iter().map(|p| p.key.as_str()).collect::<Vec<_>>()), ("olx.kz:100", vec!["olx.kz:101"]));
        assert!(below.len() <= MAX_LIST && below.windows(2).all(|w| w[0].pct <= w[1].pct));
    }
}
