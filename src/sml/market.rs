//! Price statistics of a set of listings: plain numbers, nothing about demand or sales.
use super::words::{ADD_ONS, CARS, COMPUTER, FAMILIES, VARIANTS};
use super::{Features, Kind, STOP, compare_features, features, overlap, tokens};
use crate::i18n::trf;
use crate::listings::Row;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Basic descriptive statistics of a slice of positive finite values.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub count: usize,
    pub mean: f64,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub q1: f64,
    pub q3: f64,
}

/// Compute descriptive statistics over finite, strictly positive values, or `None` if none remain.
pub fn stats(v: &[f64]) -> Option<Stats> {
    let mut vals: Vec<f64> = v.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(f64::total_cmp);
    let count = vals.len();
    let sum: f64 = vals.iter().sum();
    Some(Stats {
        mean: sum / count as f64,
        median: quantile(&vals, 0.5),
        min: vals[0],
        max: vals[count - 1],
        q1: quantile(&vals, 0.25),
        q3: quantile(&vals, 0.75),
        count,
    })
}

/// Indices (into the input slice) of valid values outside the 1.5*IQR fences; empty if fewer than 5 valid values.
pub fn outliers(v: &[f64]) -> Vec<usize> {
    let idx: Vec<usize> = v.iter().enumerate().filter(|&(_, x)| x.is_finite() && *x > 0.0).map(|(i, _)| i).collect();
    if idx.len() < 5 {
        return Vec::new();
    }
    let vals: Vec<f64> = idx.iter().map(|&i| v[i]).collect();
    let Some(s) = stats(&vals) else { return Vec::new() };
    let iqr = s.q3 - s.q1;
    let lo = s.q1 - 1.5 * iqr;
    let hi = s.q3 + 1.5 * iqr;
    idx.into_iter().filter(|&i| v[i] < lo || v[i] > hi).collect()
}

fn quantile(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    let pos = p * (n - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = (lo + 1).min(n - 1);
    let frac = pos - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

/// A histogram bin spanning the half-open interval `[from, to)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bin {
    pub from: f64,
    pub to: f64,
    pub count: usize,
}

/// Bin `v` into at most `max_bins` equal-width bins, ignoring non-finite and non-positive values.
pub fn histogram(v: &[f64], max_bins: usize) -> Vec<Bin> {
    let valid: Vec<f64> = v.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if valid.is_empty() || max_bins == 0 {
        return Vec::new();
    }
    let min = valid.iter().fold(f64::INFINITY, |a, &x| a.min(x));
    let max = valid.iter().fold(f64::NEG_INFINITY, |a, &x| a.max(x));

    let mut width = max; // fallback: single bin covering everything
    'outer: for k in -2..=15 {
        for m in [1.0_f64, 2.0, 5.0] {
            let w = m * 10.0_f64.powi(k);
            if !w.is_finite() {
                continue;
            }
            let start = (min / w).floor() * w;
            let n = ((max - start) / w).floor() as usize + 1;
            if n <= max_bins {
                width = w;
                break 'outer;
            }
        }
    }

    let start = (min / width).floor() * width;
    let n_bins = (((max - start) / width).floor() as usize).saturating_add(1).min(max_bins);
    let mut counts = vec![0usize; n_bins];
    for &x in &valid {
        let mut idx = ((x - start) / width).floor() as usize;
        if idx >= n_bins {
            idx = n_bins - 1;
        }
        counts[idx] += 1;
    }
    (0..n_bins)
        .map(|i| Bin {
            from: start + (i as f64) * width,
            to: start + (i as f64 + 1.0) * width,
            count: counts[i],
        })
        .collect()
}

/// The bin with the largest count; ties are broken in favor of the earliest bin.
pub fn common_range(b: &[Bin]) -> Option<Bin> {
    let mut best: Option<&Bin> = None;
    for x in b {
        if best.is_none_or(|m| x.count > m.count) {
            best = Some(x);
        }
    }
    best.cloned()
}

/// Most bins in a segment's histogram (also used to find the most common range of a model).
const BINS: usize = 10;
const MAX_MODELS: usize = 50;
const MAX_KEYS: usize = 50;
const MAX_BEST: usize = 20;
/// Other listings of the model needed before a price is called low or high.
const MIN_COMPARABLE: usize = 5;
/// Kept ads one ad is checked against when looking for republished copies.
const MAX_REPEAT_CHECKS: usize = 30;
/// Storage sizes people write without a unit: "iPhone 13 128".
const STORAGE: &[u64] = &[64, 128, 256, 512];
/// Processor classes: they tell two laptops apart but do not name a model.
const CPU_CLASSES: &[&str] = &["i3", "i5", "i7", "i9", "r3", "r5", "r7", "r9"];
/// Components that are sold alone and inside computers.
const COMPONENTS: &[&str] = &["rtx", "gtx", "rx", "ryzen", "core"];

/// The listings of one currency and condition.
#[derive(Debug, Clone, Serialize)]
pub struct Segment {
    pub currency: String,
    /// `new`, `used`, or `None` when the ads do not say.
    pub state: Option<String>,
    pub stats: Stats,
    pub common: Option<Bin>,
    pub bins: Vec<Bin>,
}

/// Listings of the same product within one currency and condition.
#[derive(Debug, Clone, Serialize)]
pub struct Model {
    pub name: String,
    pub currency: String,
    pub state: Option<String>,
    pub count: usize,
    pub stats: Stats,
    pub common: Option<Bin>,
    /// Number of marketplaces.
    pub sources: usize,
    /// Cheapest first.
    pub keys: Vec<String>,
}

/// A price far from that of the other listings of the same model.
#[derive(Debug, Clone, Serialize)]
pub struct Deal {
    pub key: String,
    pub title: String,
    pub url: String,
    pub price: f64,
    pub currency: String,
    pub state: Option<String>,
    /// Of the other listings of the model, this one excluded.
    pub median: f64,
    pub count: usize,
    pub percent: i64,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Overview {
    /// Listings left after repeats are dropped; `priced + without_price`.
    pub listings: usize,
    pub priced: usize,
    pub without_price: usize,
    pub segments: Vec<Segment>,
    pub models: Vec<Model>,
    pub best: Vec<Deal>,
    pub suspicious: Vec<Deal>,
    pub duplicates: usize,
}

/// What names a product, taken from one ad.
struct Ident {
    /// Model codes, numbered families, variants and storage: equal for listings of one model.
    base: String,
    /// Stated by some ads only (maker, family, RAM, screen…): splits a model only when listings state different values.
    extra: BTreeMap<&'static str, String>,
}

struct Item<'a> {
    row: &'a Row,
    f: Features,
    key: String,
    price: Option<f64>,
    currency: Option<&'a str>,
    state: Option<&'static str>,
    ident: Option<Ident>,
}

fn joined(v: impl IntoIterator<Item = impl ToString>) -> String {
    v.into_iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
}

fn state_of(r: &Row) -> Option<&'static str> {
    match r.state.as_deref() {
        Some("new") => Some("new"),
        Some("used") => Some("used"),
        // Kaspi Shop sells new goods only
        None if r.domain == "kaspi.kz" => Some("new"),
        _ => None,
    }
}

/// The model an ad is about, or `None` when its features do not name one.
fn identify(r: &Row, f: &Features) -> Option<Ident> {
    let words = tokens(&r.title);
    if f.accessory || words.first().is_some_and(|w| ADD_ONS.contains(&w.as_str())) {
        return None;
    }
    // memory, in GB
    let mut memory: BTreeSet<u64> = f.specs.get("gb").into_iter().flatten().map(|v| v / 1000).collect();
    memory.extend(words.iter().filter_map(|w| w.parse::<u64>().ok()).filter(|n| STORAGE.contains(n)));
    for part in r.title.split_whitespace() {
        let mut n = part.split('/').map(|x| x.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u64>());
        if let (Some(Ok(a)), Some(Ok(b))) = (n.next(), n.next())
            && a <= 24
            && (b == 32 || STORAGE.contains(&b))
        {
            memory.extend([a, b]);
        }
    }
    let mut ids = BTreeSet::new();
    let mut cpu = BTreeSet::new();
    for c in &f.codes {
        let digits = c.trim_end_matches(|x: char| x.is_alphabetic());
        if CPU_CLASSES.contains(&c.as_str()) {
            cpu.insert(c.clone());
        } else if let (true, Ok(n)) = (matches!(&c[digits.len()..], "ssd" | "hdd"), digits.parse::<u64>()) {
            memory.insert(n);
        } else {
            ids.insert(c.clone());
        }
    }
    for id in &f.numbered {
        let prefix = id.trim_end_matches(|c: char| c.is_ascii_digit());
        // "Pro 128" and "Samsung 256" are not a numbered family
        let memory_size = id[prefix.len()..].parse::<u64>().is_ok_and(|n| STORAGE.contains(&n));
        if !VARIANTS.contains(&prefix) && !memory_size {
            ids.insert(id.clone());
        }
    }
    // cars have no code: the word after the maker and the year of manufacture
    if f.brand.as_deref().is_some_and(|b| CARS.contains(&b))
        && let (Some(series), Some(year)) = (&f.series, f.specs.get("year"))
    {
        ids.insert(format!("{series} {}", joined(year.iter().map(|y| y / 1000))));
    }
    if ids.is_empty() {
        return None;
    }
    // the largest size is the storage; a small one alone is RAM
    let storage = memory.iter().next_back().copied().filter(|m| *m > 24);
    let ram: Vec<u64> = memory.iter().copied().filter(|m| Some(*m) != storage).collect();
    let computer = ids.iter().all(|i| COMPONENTS.iter().any(|c| i.starts_with(c))) && words.iter().any(|w| COMPUTER.contains(&w.as_str()));
    let base = format!("{}|{}|{}|{computer}", joined(&ids), joined(&f.variants), storage.map(|s| s.to_string()).unwrap_or_default());
    let mut extra = BTreeMap::new();
    let mut put = |k: &'static str, v: String| {
        if !v.is_empty() {
            extra.insert(k, v);
        }
    };
    put("brand", f.brand.clone().unwrap_or_default());
    // "Galaxy" is left out as often as written
    put("family", joined(FAMILIES.iter().map(|(x, _)| *x).filter(|x| *x != "galaxy" && f.words.contains(*x))));
    put("cpu", joined(&cpu));
    put("ram", joined(&ram));
    for k in ["ghz", "inch", "liter", "mah", "watt", "year"] {
        if let Some(v) = f.specs.get(k) {
            put(k, joined(v));
        }
    }
    Some(Ident { base, extra })
}

/// The conditions without which `compare_features` never says [`Kind::SameItem`], checked before the costly comparison.
fn may_repeat(a: &Item, b: &Item) -> bool {
    let same_photo = a.row.photo.is_some() && a.row.photo == b.row.photo;
    let same_city = !matches!((&a.row.city, &b.row.city), (Some(x), Some(y)) if x != y);
    same_photo || (same_city && !a.f.text.is_empty() && !b.f.text.is_empty() && overlap(&a.f.text, &b.f.text) >= 0.85 && overlap(&a.f.words, &b.f.words) >= 0.85)
}

/// Drop ads that are one item published twice. `items` come cheapest first, so the cheapest copy stays.
fn drop_republished(items: Vec<Item>) -> Vec<Item> {
    let mut kept: Vec<Item> = Vec::with_capacity(items.len());
    // kept ads by what a copy of them would share: the model or the title words (with and without the city), or the photo
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    for item in items {
        let currency = item.currency.unwrap_or_default();
        let group = item.ident.as_ref().map_or_else(|| joined(&item.f.words), |i| i.base.clone());
        let all = format!("a|{currency}|{group}");
        let by_city = item.row.city.as_ref().map(|c| format!("c|{currency}|{group}|{c}"));
        let nowhere = format!("n|{currency}|{group}");
        let photo = item.row.photo.as_ref().map(|p| format!("p|{currency}|{p}"));
        let mut look: Vec<&String> = match &by_city {
            Some(c) => vec![c, &nowhere],
            None => vec![&all],
        };
        look.extend(photo.as_ref());
        let repeated = look.iter().filter_map(|k| buckets.get(*k)).any(|b| {
            b.iter()
                .rev()
                .map(|&i| &kept[i])
                // prices only grow along a bucket: past 1.25 times cheaper nothing further back can match
                .take_while(|k| item.price.zip(k.price).is_none_or(|(x, y)| x <= y * 1.25))
                .take(MAX_REPEAT_CHECKS)
                .any(|k| may_repeat(k, &item) && compare_features(k.row, &k.f, item.row, &item.f).kind == Kind::SameItem)
        });
        if !repeated {
            let n = kept.len();
            for k in [Some(all), Some(by_city.unwrap_or(nowhere)), photo].into_iter().flatten() {
                buckets.entry(k).or_default().push(n);
            }
            kept.push(item);
        }
    }
    kept
}

/// Histogram of the prices without the outliers, so that one absurd price does not flatten it.
fn typical_bins(prices: &[f64]) -> Vec<Bin> {
    let skip: HashSet<usize> = outliers(prices).into_iter().collect();
    let v: Vec<f64> = prices.iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, p)| *p).collect();
    histogram(&v, BINS)
}

/// Median of `sorted` without its element `skip`; `sorted` has at least two.
fn median_without(sorted: &[f64], skip: usize) -> f64 {
    let n = sorted.len() - 1;
    let at = |i: usize| sorted[if i < skip { i } else { i + 1 }];
    if n % 2 == 1 { at(n / 2) } else { (at(n / 2 - 1) + at(n / 2)) / 2.0 }
}

/// The shortest title with the fewest filler words.
fn model_name(group: &[&Item]) -> String {
    group
        .iter()
        .map(|i| i.row.title.trim())
        .min_by_key(|t| (tokens(t).iter().filter(|w| STOP.contains(&w.as_str())).count(), t.chars().count(), *t))
        .unwrap_or_default()
        .to_string()
}

/// Judge every price of one model (cheapest first) against the others.
fn judge(group: &[&Item], prices: &[f64], currency: &str, state: Option<&str>, best: &mut Vec<Deal>, suspicious: &mut Vec<Deal>) {
    if prices.len() <= MIN_COMPARABLE {
        return;
    }
    let odd: HashSet<usize> = outliers(prices).into_iter().collect();
    for (n, (item, &price)) in group.iter().zip(prices).enumerate() {
        let median = median_without(prices, n);
        let ratio = price / median;
        let percent = ((ratio - 1.0) * 100.0).round() as i64;
        let count = prices.len() - 1;
        // when all others cost the same, the fences call any difference an outlier
        let strange = ratio <= 0.5 || (odd.contains(&n) && percent.abs() >= 10);
        let reason = if strange && percent < 0 {
            trf("цена на {0} % ниже обычной: проверьте состояние, комплектность и продавца", &[&percent.abs()])
        } else if strange {
            trf("цена на {0} % выше обычной", &[&percent])
        } else if ratio <= 0.9 {
            trf("цена на {0} % ниже медианы, объявлений для сравнения: {1}", &[&percent.abs(), &count])
        } else {
            continue;
        };
        let deal = Deal {
            key: item.key.clone(),
            title: item.row.title.clone(),
            url: item.row.url.clone(),
            price,
            currency: currency.to_string(),
            state: state.map(str::to_string),
            median,
            count,
            percent,
            reason,
        };
        if strange { suspicious.push(deal) } else { best.push(deal) }
    }
}

/// The first `max` of every currency and condition, so that a large segment does not push out the others.
fn keep_per_segment<T>(v: &mut Vec<T>, max: usize, segment: impl Fn(&T) -> (String, Option<String>)) {
    let mut kept: BTreeMap<(String, Option<String>), usize> = BTreeMap::new();
    v.retain(|x| {
        let n = kept.entry(segment(x)).or_default();
        *n += 1;
        *n <= max
    });
}

/// Price statistics of stored listings by currency, condition and model. Local only.
pub fn overview(rows: &[Row]) -> Overview {
    let mut seen = HashSet::new();
    let mut items: Vec<Item> = rows
        .iter()
        .filter_map(|row| {
            let key = row.key();
            if !seen.insert(key.clone()) {
                return None;
            }
            let f = features(row);
            let ident = identify(row, &f);
            let currency = row.currency.as_deref().filter(|c| !c.is_empty());
            let price = row.price.filter(|p| p.is_finite() && *p > 0.0 && currency.is_some());
            Some(Item { row, f, key, price, currency, state: state_of(row), ident })
        })
        .collect();
    // cheapest first, unpriced last
    items.sort_by(|a, b| a.price.unwrap_or(f64::INFINITY).total_cmp(&b.price.unwrap_or(f64::INFINITY)).then_with(|| a.key.cmp(&b.key)));
    let items = drop_republished(items);

    let mut segments: BTreeMap<(&str, Option<&str>), Vec<f64>> = BTreeMap::new();
    let mut bases: BTreeMap<(&str, Option<&str>, &str), Vec<&Item>> = BTreeMap::new();
    let mut priced = 0;
    for item in &items {
        let (Some(price), Some(currency)) = (item.price, item.currency) else { continue };
        priced += 1;
        segments.entry((currency, item.state)).or_default().push(price);
        if let Some(i) = &item.ident {
            bases.entry((currency, item.state, &i.base)).or_default().push(item);
        }
    }

    let (mut models, mut best, mut suspicious) = (vec![], vec![], vec![]);
    for ((currency, state, _), members) in bases {
        // the characteristics these listings state differently
        let mut stated: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (k, v) in members.iter().filter_map(|i| i.ident.as_ref()).flat_map(|i| &i.extra) {
            stated.entry(k).or_default().insert(v);
        }
        stated.retain(|_, v| v.len() > 1);
        let mut groups: BTreeMap<Vec<Option<&str>>, Vec<&Item>> = BTreeMap::new();
        for item in members {
            let at = stated.keys().map(|k| item.ident.as_ref().and_then(|i| i.extra.get(k)).map(String::as_str)).collect();
            groups.entry(at).or_default().push(item);
        }
        for group in groups.into_values() {
            let prices: Vec<f64> = group.iter().filter_map(|i| i.price).collect();
            if group.len() < 2 {
                continue;
            }
            let Some(s) = stats(&prices) else { continue };
            judge(&group, &prices, currency, state, &mut best, &mut suspicious);
            models.push(Model {
                name: model_name(&group),
                currency: currency.to_string(),
                state: state.map(str::to_string),
                count: group.len(),
                stats: s,
                common: common_range(&typical_bins(&prices)),
                sources: group.iter().map(|i| i.row.domain.as_str()).collect::<BTreeSet<_>>().len(),
                keys: group.iter().take(MAX_KEYS).map(|i| i.key.clone()).collect(),
            });
        }
    }
    models.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| (&a.name, &a.currency, &a.state, &a.keys).cmp(&(&b.name, &b.currency, &b.state, &b.keys))));
    keep_per_segment(&mut models, MAX_MODELS, |m| (m.currency.clone(), m.state.clone()));
    best.sort_by(|a: &Deal, b| a.percent.cmp(&b.percent).then_with(|| a.key.cmp(&b.key)));
    keep_per_segment(&mut best, MAX_BEST, |d| (d.currency.clone(), d.state.clone()));
    suspicious.sort_by(|a: &Deal, b| b.percent.abs().cmp(&a.percent.abs()).then_with(|| a.key.cmp(&b.key)));

    let mut segments: Vec<Segment> = segments
        .into_iter()
        .filter_map(|((currency, state), prices)| {
            let bins = typical_bins(&prices);
            Some(Segment { currency: currency.to_string(), state: state.map(str::to_string), stats: stats(&prices)?, common: common_range(&bins), bins })
        })
        .collect();
    // stable: equal counts stay ordered by currency and condition
    segments.sort_by_key(|s| std::cmp::Reverse(s.stats.count));

    Overview { listings: items.len(), priced, without_price: items.len() - priced, segments, models, best, suspicious, duplicates: rows.len() - items.len() }
}

#[cfg(test)]
mod overview_tests {
    use super::*;
    use crate::sml::median;

    fn ad(id: i64, title: &str, price: f64) -> Row {
        Row { domain: "olx.kz".into(), listing_id: id, title: title.into(), price: Some(price), currency: Some("KZT".into()), ..Default::default() }
    }

    fn names(o: &Overview) -> Vec<(usize, &str)> {
        o.models.iter().map(|m| (m.count, m.name.as_str())).collect()
    }

    fn ads(titles: &[&str]) -> Vec<Row> {
        titles.iter().enumerate().map(|(i, t)| ad(i as i64, t, 100.0 + i as f64)).collect()
    }

    #[test]
    fn empty_input() {
        let o = overview(&[]);
        assert_eq!((o.listings, o.priced, o.without_price, o.duplicates), (0, 0, 0, 0));
        assert!(o.segments.is_empty() && o.models.is_empty() && o.best.is_empty() && o.suspicious.is_empty());
    }

    #[test]
    fn a_large_segment_does_not_push_out_a_small_one() {
        let mut v: Vec<(&str, u8)> = (0..5).map(|i| ("KZT", i)).collect();
        v.push(("USD", 9));
        keep_per_segment(&mut v, 2, |x| (x.0.into(), None));
        assert_eq!(v, [("KZT", 0), ("KZT", 1), ("USD", 9)]);
    }

    #[test]
    fn conditions_and_currencies_are_never_mixed() {
        let used = |id, p| Row { state: Some("used".into()), ..ad(id, "iPhone 13 128GB", p) };
        let rows = vec![
            used(1, 100.0),
            used(2, 110.0),
            Row { state: Some("new".into()), ..ad(3, "iPhone 13 128GB", 200.0) },
            Row { domain: "kaspi.kz".into(), ..ad(4, "iPhone 13 128GB", 210.0) },
            Row { currency: Some("USD".into()), ..used(5, 1.0) },
            ad(6, "iPhone 13 128GB", 150.0),
        ];
        let o = overview(&rows);
        let got: Vec<_> = o.segments.iter().map(|s| (s.currency.as_str(), s.state.as_deref(), s.stats.count, s.stats.median)).collect();
        assert_eq!(got, [("KZT", Some("new"), 2, 205.0), ("KZT", Some("used"), 2, 105.0), ("KZT", None, 1, 150.0), ("USD", Some("used"), 1, 1.0)]);
        assert_eq!(o.models.len(), 2, "{:?}", o.models);
        assert_eq!(o.models.iter().find(|m| m.state.as_deref() == Some("new")).map(|m| m.sources), Some(2));
    }

    #[test]
    fn spellings_of_one_model_land_together() {
        for titles in [
            &["iPhone 13 128", "айфон 13 128гб", "Apple iPhone 13 128 GB", "iPhone 13, 4/128"][..],
            &["iPhone 13 Pro 128", "Айфон 13 про 128гб"],
            &["Samsung Galaxy A52 8/256", "самсунг А52 256гб", "A52 256"],
            &["MacBook Air 13 M1 8/256", "Макбук эйр М1 256гб", "Air M1 256"],
            &["Toyota Camry 2015 2.5", "Тойота Камри 2015"],
        ] {
            let o = overview(&ads(titles));
            assert_eq!(o.models.iter().map(|m| m.count).collect::<Vec<_>>(), [titles.len()], "{titles:?}: {:?}", names(&o));
        }
    }

    #[test]
    fn different_products_do_not_share_a_group() {
        for (a, b) in [
            ("iPhone 13 128", "iPhone 13 256"),
            ("iPhone 13 128", "iPhone 14 128"),
            ("iPhone 13 128", "iPhone 13 Pro 128"),
            ("iPhone 13 128", "iPhone 13"),
            ("MacBook Air M1 8/256", "MacBook Air M1 16/256"),
            ("MacBook Pro M1", "iPad Pro M1"),
            ("Samsung A52", "Xiaomi A52"),
            ("Ноутбук RTX 3060", "Видеокарта RTX 3060"),
            ("Toyota Camry 2015", "Toyota Camry 2018"),
        ] {
            let o = overview(&ads(&[a, a, b, b]));
            assert_eq!(o.models.len(), 2, "{a} / {b}: {:?}", names(&o));
        }
        // no model named at all
        for t in ["Lenovo i5", "Квартира 54 м2", "Велосипед горный", "Toyota Camry"] {
            assert!(overview(&ads(&[t, t])).models.is_empty(), "{t}");
        }
    }

    #[test]
    fn accessories_are_not_the_device() {
        let o = overview(&ads(&["iPhone 13 128", "Чехол iPhone 13 128", "Стекло на айфон 13", "iPhone 13 128GB", "PS5", "PlayStation 5", "Джойстик PS5", "Игра PS5"]));
        assert_eq!(o.models.iter().map(|m| m.count).collect::<Vec<_>>(), [2, 2], "{:?}", names(&o));
        let keys: Vec<_> = o.models.iter().flat_map(|m| &m.keys).map(String::as_str).collect();
        assert!(["olx.kz:1", "olx.kz:2", "olx.kz:6", "olx.kz:7"].iter().all(|k| !keys.contains(k)), "{keys:?}");
    }

    #[test]
    fn repeats_count_once() {
        let text = "Телефон в отличном состоянии, аккумулятор держит весь день, экран без царапин, полный комплект с чеком";
        let a = Row { description: text.into(), city: Some("Алматы".into()), ..ad(1, "iPhone 13 128GB", 200_000.0) };
        let b = Row { domain: "obyavleniya.kaspi.kz".into(), price: Some(195_000.0), ..a.clone() };
        let flat = Row { photo: Some("p.jpg".into()), ..ad(3, "Квартира у парка", 50.0) };
        let o = overview(&[a.clone(), a, b, flat.clone(), Row { listing_id: 4, ..flat }]);
        assert_eq!((o.listings, o.duplicates), (2, 3));
        assert_eq!(o.segments[0].stats.max, 195_000.0, "the cheapest copy stays");
    }

    #[test]
    fn low_and_high_prices() {
        let mut rows: Vec<Row> = [100.0, 102.0, 104.0, 106.0, 108.0, 80.0, 40.0, 900.0].iter().enumerate().map(|(i, p)| ad(i as i64, "iPhone 13 128GB", *p)).collect();
        rows.push(Row { price: None, ..ad(20, "iPhone 13 128GB", 0.0) });
        let o = overview(&rows);
        assert_eq!((o.listings, o.priced, o.without_price), (9, 8, 1));
        assert_eq!(o.best.iter().map(|d| (d.price, d.median, d.count, d.percent)).collect::<Vec<_>>(), [(80.0, 104.0, 7, -23)]);
        assert_eq!(o.suspicious.iter().map(|d| d.price).collect::<Vec<_>>(), [900.0, 40.0]);
        assert!(o.suspicious[0].reason.contains("782") && o.suspicious[1].reason.contains("62"), "{:?}", o.suspicious);
        assert_eq!(o.segments[0].stats.max, 900.0);
        assert!(o.segments[0].bins.iter().all(|b| b.from < 900.0) && o.segments[0].bins.len() <= BINS);
    }

    #[test]
    fn fewer_than_five_others_give_no_verdict() {
        let rows: Vec<Row> = [100.0, 100.0, 100.0, 100.0, 20.0].iter().enumerate().map(|(i, p)| ad(i as i64, "iPhone 13 128GB", *p)).collect();
        let o = overview(&rows);
        assert!(o.models.len() == 1 && o.best.is_empty() && o.suspicious.is_empty(), "{o:?}");
        // and a difference of a percent is nothing even if all the others cost the same
        let rows: Vec<Row> = [100.0, 100.0, 100.0, 100.0, 100.0, 101.0].iter().enumerate().map(|(i, p)| ad(i as i64, "iPhone 13 128GB", *p)).collect();
        assert!(overview(&rows).suspicious.is_empty());
    }

    #[test]
    fn median_skips_the_ad_itself() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        for skip in 0..v.len() {
            let mut rest = v.to_vec();
            rest.remove(skip);
            assert_eq!(median_without(&v, skip), median(&rest), "{skip}");
        }
    }

    /// The worst case: one model, one city, long texts, close prices.
    #[test]
    fn thousands_of_listings_quickly() {
        let rows: Vec<Row> = (0..5000)
            .map(|i| Row {
                description: format!("Телефон в хорошем состоянии, полный комплект, торг возможен, звоните, номер {i} код {} метка {}", i * 7, i * 13).repeat(4),
                city: Some("Алматы".into()),
                ..ad(i, "Samsung Galaxy A52 128GB", 100_000.0 + (i % 100) as f64)
            })
            .collect();
        let t = std::time::Instant::now();
        let o = overview(&rows);
        println!("overview of 5000: {:?}, dropped {}", t.elapsed(), o.duplicates);
        assert!(o.listings > 0 && o.models.len() == 1);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_empty_returns_none() {
        assert_eq!(stats(&[]), None);
    }

    #[test]
    fn stats_ignores_invalid() {
        let s = stats(&[1.0, f64::NAN, -2.0, 3.0, 0.0, f64::INFINITY]).unwrap();
        assert_eq!(s.count, 2);
        assert_eq!(s.mean, 2.0);
    }

    #[test]
    fn stats_all_invalid_returns_none() {
        assert_eq!(stats(&[0.0, -1.0, f64::NAN]), None);
    }

    #[test]
    fn stats_min_max_median() {
        let s = stats(&[5.0, 1.0, 3.0, 2.0, 4.0]).unwrap();
        assert_eq!((s.min, s.max, s.median), (1.0, 5.0, 3.0));
    }

    #[test]
    fn stats_quartiles_interpolated() {
        let s = stats(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(s.q1, 1.75);
        assert_eq!(s.q3, 3.25);
    }

    #[test]
    fn outliers_too_few_is_empty() {
        assert!(outliers(&[1.0, 100.0, 1.0, 1.0]).is_empty());
    }

    #[test]
    fn outliers_finds_extreme() {
        let v = [5.0, 5.1, 5.2, 5.0, 4.9, 500.0];
        assert_eq!(outliers(&v), vec![5]);
    }

    #[test]
    fn outliers_skips_invalid_indices() {
        let v = [5.0, -1.0, 5.1, 5.2, 5.0, 4.9, 5.0, 5.0, 5.0, 900.0];
        assert_eq!(outliers(&v), vec![9]);
    }
}

#[cfg(test)]
mod histogram_tests {
    use super::*;

    #[test]
    fn empty_inputs() {
        assert!(histogram(&[], 5).is_empty());
        assert!(histogram(&[1.0], 0).is_empty());
    }

    #[test]
    fn filters_invalid_values() {
        let v = [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.0, 2.0];
        let bins = histogram(&v, 4);
        assert_eq!(bins.iter().map(|b| b.count).sum::<usize>(), 2);
    }

    #[test]
    fn picks_width_five() {
        let v: Vec<f64> = (1..=10).map(|x| x as f64).collect();
        let bins = histogram(&v, 5);
        assert_eq!(bins.len(), 3);
        assert_eq!(bins[0], Bin { from: 0.0, to: 5.0, count: 4 });
        assert_eq!(bins[1], Bin { from: 5.0, to: 10.0, count: 5 });
        assert_eq!(bins[2], Bin { from: 10.0, to: 15.0, count: 1 });
    }

    #[test]
    fn picks_unit_width() {
        let bins = histogram(&[0.5, 1.5], 2);
        assert_eq!(bins, vec![Bin { from: 0.0, to: 1.0, count: 1 }, Bin { from: 1.0, to: 2.0, count: 1 },]);
    }

    #[test]
    fn common_range_ties_go_first() {
        assert_eq!(common_range(&[]), None);
        let bins = vec![Bin { from: 0.0, to: 1.0, count: 2 }, Bin { from: 1.0, to: 2.0, count: 5 }, Bin { from: 2.0, to: 3.0, count: 2 }];
        assert_eq!(common_range(&bins), bins.get(1).cloned());
        let tie = vec![Bin { from: 0.0, to: 1.0, count: 3 }, Bin { from: 1.0, to: 2.0, count: 3 }];
        assert_eq!(common_range(&tie), tie.first().cloned());
    }
}
