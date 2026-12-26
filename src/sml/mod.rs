//! Local (no network, no AI) matching of listings: normalises titles, parameters and descriptions, finds similar and
//! possibly identical ads and estimates the usual price. The result is shown on the listing card and is given to the AI
//! as prepared data.
//!
//! Principles: a characteristic counts only when **both** ads state it (a missing one is neither a match nor a mismatch);
//! a stated contradiction (another model, memory size, area…) limits the result no matter how much text agrees.
mod specs;

use crate::listings::{Row, strip_html};
use crate::store::Store;
use anyhow::Result;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Newest listings considered for one lookup.
const CANDIDATES: usize = 3000;
/// Below this score two ads are not called similar.
const MIN_SCORE: u8 = 55;
/// Ads used for the price estimate must match at least this well.
const MARKET_SCORE: u8 = 70;
const MIN_MARKET: usize = 3;
const MAX_ITEMS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Most likely the same thing published twice.
    SameItem,
    /// The same product: model and all characteristics stated by both ads agree.
    SameModel,
    Similar,
    /// Not similar enough, or contradicting characteristics.
    Different,
}

#[derive(Debug, Clone, Serialize)]
pub struct Match {
    pub score: u8,
    pub kind: Kind,
    pub reasons: Vec<String>,
    /// Characteristics both ads state differently.
    pub differences: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SimilarItem {
    pub key: String,
    pub title: String,
    pub url: String,
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub city: Option<String>,
    #[serde(flatten)]
    pub m: Match,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Market {
    pub count: usize,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    /// Price of the ad against the median: -12 = 12 % cheaper.
    pub percent: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub items: Vec<SimilarItem>,
    pub market: Option<Market>,
}

const STOP: &[&str] = &[
    "продам", "продаю", "продается", "продажа", "срочно", "куплю", "обмен", "торг", "новый", "новая", "новое", "новые", "бу", "б", "у", "состояние", "состоянии", "идеальное", "идеальном",
    "отличное", "отличном", "хорошее", "хорошем", "оригинал", "комплект", "полный", "в", "во", "на", "с", "со", "и", "или", "для", "от", "до", "по", "за", "из", "к", "без", "не", "sprzedam",
    "sprzedaje", "nowy", "nowa", "nowe", "stan", "idealny", "uzywany", "używany", "pilnie", "okazja", "do", "na", "w", "z", "i", "dla", "sale", "new", "used", "for", "the", "a", "and", "with",
    "in", "продаж", "терміново", "новий", "нова", "стан", "та", "для", "gb", "гб", "tb", "тб", "дюйм", "дюймов", "дюйма", "inch", "cali",
];
/// Spoken and Cyrillic spellings of names that are usually written in Latin.
const ALIASES: &[(&str, &str)] = &[
    ("айфон", "iphone"), ("айфона", "iphone"), ("iphon", "iphone"), ("айпад", "ipad"), ("макбук", "macbook"), ("эйрподс", "airpods"), ("аирподс", "airpods"), ("эпл", "apple"), ("эппл", "apple"),
    ("эйр", "air"), ("аир", "air"), ("про", "pro"), ("макс", "max"), ("мини", "mini"), ("плюс", "plus"), ("ультра", "ultra"), ("лайт", "lite"), ("самсунг", "samsung"), ("галакси", "galaxy"),
    ("гэлакси", "galaxy"), ("сяоми", "xiaomi"), ("ксиоми", "xiaomi"), ("ксяоми", "xiaomi"), ("редми", "redmi"), ("поко", "poco"), ("хуавей", "huawei"), ("хонор", "honor"), ("леново", "lenovo"),
    ("асус", "asus"), ("сони", "sony"), ("плейстейшен", "ps"), ("плейстейшн", "ps"), ("playstation", "ps"), ("пс", "ps"), ("нот", "note"), ("ноут", "note"), ("тойота", "toyota"), ("камри", "camry"),
    ("хендай", "hyundai"), ("хундай", "hyundai"), ("киа", "kia"), ("бмв", "bmw"), ("мерседес", "mercedes"), ("ауди", "audi"), ("фольксваген", "volkswagen"), ("vw", "volkswagen"), ("лада", "lada"),
    ("бош", "bosch"), ("макита", "makita"), ("дайсон", "dyson"), ("нинтендо", "nintendo"), ("свитч", "switch"),
];
const BRANDS: &[&str] = &[
    "apple", "samsung", "xiaomi", "huawei", "honor", "oppo", "vivo", "realme", "oneplus", "nokia", "motorola", "google", "sony", "microsoft", "nintendo", "lenovo", "asus", "acer", "hp", "dell",
    "msi", "lg", "philips", "bosch", "makita", "dewalt", "dyson", "tefal", "braun", "canon", "nikon", "fujifilm", "gopro", "jbl", "marshall", "garmin", "toyota", "hyundai", "kia", "bmw",
    "mercedes", "audi", "volkswagen", "skoda", "lada", "ford", "opel", "renault", "nissan", "honda", "mazda", "lexus", "chevrolet", "nike", "adidas", "ikea", "gigabyte", "thunderobot", "tcl",
    "haier", "hisense", "infinix", "tecno", "nothing", "trek", "giant", "merida", "kross", "romet",
];
/// Product families and the brand they belong to.
const FAMILIES: &[(&str, &str)] = &[
    ("iphone", "apple"), ("ipad", "apple"), ("macbook", "apple"), ("imac", "apple"), ("airpods", "apple"), ("galaxy", "samsung"), ("redmi", "xiaomi"), ("poco", "xiaomi"), ("ps", "sony"),
    ("xbox", "microsoft"), ("surface", "microsoft"), ("pixel", "google"), ("switch", "nintendo"), ("thinkpad", "lenovo"), ("legion", "lenovo"), ("ideapad", "lenovo"), ("vivobook", "asus"),
    ("zenbook", "asus"), ("camry", "toyota"), ("corolla", "toyota"), ("golf", "volkswagen"), ("passat", "volkswagen"), ("note", ""), ("watch", ""), ("series", ""), ("rtx", ""), ("gtx", ""),
    ("rx", ""), ("ryzen", ""), ("core", ""), ("mi", "xiaomi"),
];
const VARIANTS: &[&str] = &["pro", "max", "mini", "plus", "ultra", "air", "neo", "lite", "se", "fe", "slim", "ti", "super", "digital", "oled"];
/// Words that make an ad one about an accessory, a part or a box rather than about the thing itself.
const ACCESSORY: &[&str] = &[
    "чехол", "чехлы", "бампер", "стекло", "пленка", "кабель", "зарядка", "зарядное", "адаптер", "ремешок", "коробка", "запчасти", "запчасть", "плата", "дисплей", "крышка", "корпус", "держатель",
    "подставка", "etui", "szklo", "szkło", "kabel", "ladowarka", "ładowarka", "pasek", "pudelko", "pudełko", "czesci", "części", "case", "cover", "charger", "strap", "чохол", "скло", "запчастини",
];
/// Endings that mark a number as a measure, not as a model code.
const UNITS: &[&str] = &[
    "gb", "гб", "tb", "тб", "g", "k", "к", "p", "hz", "гц", "ghz", "ггц", "mm", "мм", "cm", "см", "m", "м", "m2", "м2", "km", "км", "kg", "кг", "w", "вт", "kw", "квт", "v", "в", "mah", "мач", "л",
    "l", "шт", "мп", "mp", "x", "г", "г.", "bit", "fps", "th", "nd", "rd", "st", "й", "я", "е", "тг", "тыс", "zl", "грн",
];

/// Cyrillic letters that look like Latin ones: "М1", "А52" are often typed in the wrong layout.
fn latin_twin(c: char) -> char {
    match c {
        'а' => 'a', 'в' => 'b', 'е' => 'e', 'к' => 'k', 'м' => 'm', 'н' => 'h', 'о' => 'o', 'р' => 'p', 'с' => 'c', 'т' => 't', 'х' => 'x', 'у' => 'y',
        c => c,
    }
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let digits = w.chars().any(|c| c.is_ascii_digit());
            let tail: String = w.chars().skip_while(char::is_ascii_digit).collect();
            if digits && !UNITS.contains(&tail.as_str()) && w.chars().all(|c| c.is_ascii_alphanumeric() || latin_twin(c) != c) {
                return w.chars().map(latin_twin).collect();
            }
            ALIASES.iter().find(|(a, _)| *a == w).map_or_else(|| w.to_string(), |(_, b)| b.to_string())
        })
        .collect()
}

/// Everything an ad states, in a comparable form. An empty field means "not stated".
#[derive(Debug, Clone, Default)]
struct Features {
    words: BTreeSet<String>,
    text: BTreeSet<String>,
    brand: Option<String>,
    /// Model codes ("a52", "m1", "ku27f144m") and family + number ("iphone13").
    codes: BTreeSet<String>,
    numbered: BTreeSet<String>,
    variants: BTreeSet<String>,
    specs: BTreeMap<&'static str, BTreeSet<u64>>,
    accessory: bool,
    attrs: BTreeMap<String, String>,
}

fn milli(v: f64) -> u64 {
    (v * 1000.0).round().max(0.0) as u64
}

/// The characteristic behind the name of an ad's parameter, for values given as a bare number.
fn spec_of_attr(name: &str) -> Option<&'static str> {
    let has = |l: &[&str]| l.iter().any(|x| name.contains(x));
    if has(&["комнат", "кімнат", "pokoi", "rooms"]) {
        Some("rooms")
    } else if has(&["общая площадь", "загальна площа", "powierzchnia", "площадь"]) && !has(&["участ", "кух", "жил", "dział"]) {
        Some("m2")
    } else if has(&["пробег", "пробіг", "przebieg"]) {
        Some("km")
    } else if has(&["год выпуска", "рік випуску", "rok produkcji"]) {
        Some("year")
    } else if has(&["диагональ", "діагональ", "przekątna"]) {
        Some("inch")
    } else {
        None
    }
}

fn features(r: &Row) -> Features {
    let mut f = Features::default();
    let title = r.title.to_lowercase();
    for (k, v) in specs::extract_specs(&title) {
        f.specs.entry(k).or_default().insert(milli(v));
    }
    let title_numbers: BTreeSet<u64> = f.specs.values().flatten().copied().collect();
    let tw = words(&r.title);
    let mut brand = None;
    let mut prev: Option<&str> = None;
    let mut loose = BTreeSet::new();
    for w in &tw {
        let family = FAMILIES.iter().find(|(x, _)| x == w);
        if brand.is_none() {
            brand = BRANDS.iter().find(|b| *b == w).map(|b| b.to_string()).or_else(|| family.filter(|(_, b)| !b.is_empty()).map(|(_, b)| b.to_string()));
        }
        let digits = w.chars().any(|c| c.is_ascii_digit());
        if VARIANTS.contains(&w.as_str()) {
            f.variants.insert(w.clone());
        } else if digits && w.chars().all(|c| c.is_ascii_digit()) {
            let measured = w.parse::<f64>().is_ok_and(|n| title_numbers.contains(&milli(n)));
            if let Some(p) = prev.filter(|p| w.len() <= 5 && !measured && (FAMILIES.iter().any(|(x, _)| x == p) || BRANDS.contains(p) || VARIANTS.contains(p))) {
                f.numbered.insert(format!("{p}{w}"));
                loose.insert(w.clone());
            }
        } else if digits && w.is_ascii() {
            let tail = w.trim_start_matches(|c: char| c.is_ascii_digit());
            if !UNITS.contains(&tail) && !w.starts_with("ddr") {
                // "s21ultra" = "s21 ultra"
                let (code, variant) = VARIANTS.iter().find_map(|v| w.strip_suffix(v).filter(|c| c.len() > 1 && c.ends_with(|x: char| x.is_ascii_digit())).map(|c| (c, Some(*v)))).unwrap_or((w, None));
                f.variants.extend(variant.map(str::to_string));
                match FAMILIES.iter().find(|(x, _)| code.strip_prefix(x).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))) {
                    Some((family, b)) => {
                        f.numbered.insert(code.to_string());
                        f.words.insert(family.to_string());
                        brand = brand.or_else(|| (!b.is_empty()).then(|| b.to_string()));
                    }
                    None => {
                        f.codes.insert(code.to_string());
                    }
                }
            }
        }
        f.accessory |= ACCESSORY.contains(&w.as_str());
        prev = Some(w);
    }
    // "ps 5" and "ps5" become the same words: "ps", "ps5"
    f.words.extend(tw.into_iter().filter(|w| !STOP.contains(&w.as_str()) && !loose.contains(w)));
    f.words.extend(f.numbered.iter().cloned());

    // the ad's own parameters are more reliable than its text
    let mut given: BTreeMap<&'static str, BTreeSet<u64>> = BTreeMap::new();
    for (n, v) in &r.attrs {
        let (n, v) = (n.to_lowercase(), v.to_lowercase());
        if n.contains("марка") || n.contains("бренд") || n.contains("marka") || n.contains("производитель") || n == "brand" {
            brand = words(&v).into_iter().find(|w| BRANDS.contains(&w.as_str())).or(brand);
        }
        let number = v.split_whitespace().next().and_then(|x| x.replace(',', ".").parse::<f64>().ok());
        if let (Some(k), Some(x)) = (spec_of_attr(&n), number) {
            given.entry(k).or_default().insert(milli(x));
        } else {
            for (k, x) in specs::extract_specs(&v) {
                // a bare number says a year only in a field about years
                if k != "year" || n.contains("год") || n.contains("рік") || n.contains("rok") {
                    given.entry(k).or_default().insert(milli(x));
                }
            }
        }
        f.attrs.insert(n, v);
    }
    for (k, v) in given {
        // memory in the title may list more (RAM and storage) than one parameter does
        let e = f.specs.entry(k).or_default();
        if k == "gb" { e.extend(v) } else { *e = v }
    }
    let description = strip_html(&r.description);
    let mut told: BTreeMap<&'static str, BTreeSet<u64>> = BTreeMap::new();
    for (k, v) in specs::extract_specs(&description.to_lowercase()) {
        told.entry(k).or_default().insert(milli(v));
    }
    for (k, v) in told {
        // several different values in free text: no telling which one is about the thing itself
        if v.len() == 1 && k != "year" {
            f.specs.entry(k).or_insert(v);
        }
    }
    f.text = words(&description).into_iter().filter(|w| w.chars().count() > 2 && !STOP.contains(&w.as_str())).collect();
    f.brand = brand;
    f
}

/// Overlap of two word sets, 0..1; words with digits weigh double.
fn overlap(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let w = |s: &String| if s.chars().any(|c| c.is_ascii_digit()) { 2.0 } else { 1.0 };
    let (sa, sb): (f64, f64) = (a.iter().map(w).sum(), b.iter().map(w).sum());
    if sa + sb == 0.0 { 0.0 } else { 2.0 * a.intersection(b).map(w).sum::<f64>() / (sa + sb) }
}

/// How far two values of a characteristic may be apart and still be "the same".
fn tolerance(key: &str) -> f64 {
    match key {
        "m2" => 0.1,
        "km" => 0.25,
        "watt" | "liter" => 0.05,
        "inch" => 0.03,
        "mah" => 0.05,
        _ => 0.0,
    }
}

fn number(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") }
}

fn spec_label(key: &str, values: &BTreeSet<u64>) -> String {
    let v = values.iter().map(|v| number(*v as f64 / 1000.0)).collect::<Vec<_>>().join("/");
    let unit = match key {
        "gb" => crate::i18n::tr("ГБ"),
        "ghz" => crate::i18n::tr("ГГц"),
        "inch" => "″".into(),
        "m2" => crate::i18n::tr("м²"),
        "km" => crate::i18n::tr("км"),
        "liter" => crate::i18n::tr("л"),
        "mah" => crate::i18n::tr("мА·ч"),
        "watt" => crate::i18n::tr("Вт"),
        "rooms" => crate::i18n::tr("комн."),
        "year" => crate::i18n::tr("г."),
        _ => String::new(),
    };
    if key == "inch" { format!("{v}{unit}") } else { format!("{v} {unit}") }
}

fn joined<'a>(i: impl Iterator<Item = &'a String>) -> String {
    i.cloned().collect::<Vec<_>>().join(", ")
}

fn compare_features(a: &Row, fa: &Features, b: &Row, fb: &Features) -> Match {
    use crate::i18n::{tr, trf};
    let (mut sum, mut weight, mut cap) = (0.0, 0.0, 100.0_f64);
    let (mut reasons, mut differences) = (vec![], vec![]);
    let mut add = |w: f64, s: f64| {
        sum += w * s;
        weight += w;
    };
    let title = overlap(&fa.words, &fb.words);
    add(35.0, title);

    if let (Some(x), Some(y)) = (&fa.brand, &fb.brand) {
        add(10.0, f64::from(x == y));
        if x != y {
            cap = cap.min(30.0);
            differences.push(trf("марка: {0} — {1}", &[x, y]));
        }
    }
    let ids = |f: &Features| f.codes.union(&f.numbered).cloned().collect::<BTreeSet<_>>();
    let (ia, ib) = (ids(fa), ids(fb));
    let common: Vec<&String> = ia.intersection(&ib).collect();
    let mut same_model = false;
    if !ia.is_empty() && !ib.is_empty() {
        let clash = |x: &BTreeSet<String>, y: &BTreeSet<String>| !x.is_empty() && !y.is_empty() && x.is_disjoint(y);
        if common.is_empty() || clash(&fa.codes, &fb.codes) || clash(&fa.numbered, &fb.numbered) {
            add(25.0, 0.0);
            cap = cap.min(45.0);
            differences.push(trf("модель: {0} — {1}", &[&joined(ia.iter()), &joined(ib.iter())]));
        } else if fa.variants != fb.variants {
            add(25.0, 0.6);
            cap = cap.min(65.0);
            let side = |f: &Features| if f.variants.is_empty() { "—".to_string() } else { joined(f.variants.iter()) };
            differences.push(trf("версия: {0} — {1}", &[&side(fa), &side(fb)]));
        } else {
            add(25.0, 1.0);
            same_model = true;
            reasons.push(trf("модель: {0}", &[&joined(common.into_iter())]));
        }
    }
    if fa.accessory != fb.accessory {
        cap = cap.min(25.0);
        differences.push(tr("одно из объявлений — аксессуар или запчасть"));
    }
    let mut agreed = 0;
    for (k, x) in &fa.specs {
        let Some(y) = fb.specs.get(k) else { continue };
        let near = |v: &u64, s: &BTreeSet<u64>| s.iter().any(|o| (*v as f64 - *o as f64).abs() <= tolerance(k) * (*v).max(*o) as f64);
        // one ad may state less (only the storage of "8/256")
        if x.iter().all(|v| near(v, y)) || y.iter().all(|v| near(v, x)) {
            agreed += 1;
            add(8.0, 1.0);
            reasons.push(spec_label(k, if x.len() <= y.len() { x } else { y }));
        } else {
            add(8.0, 0.0);
            cap = cap.min(65.0);
            differences.push(format!("{} — {}", spec_label(k, x), spec_label(k, y)));
        }
    }
    // parameters with the same name (within one marketplace the names mean the same)
    if a.domain == b.domain {
        let both: Vec<_> = fa.attrs.iter().filter_map(|(n, v)| fb.attrs.get(n).map(|o| v == o)).collect();
        if !both.is_empty() {
            add(12.0, both.iter().filter(|x| **x).count() as f64 / both.len() as f64);
        }
    }
    let text = overlap(&fa.text, &fb.text);
    let long_text = fa.text.len().min(fb.text.len()) >= 8;
    if long_text {
        add(5.0, text);
    }
    let condition_clash = matches!((&a.state, &b.state), (Some(x), Some(y)) if x != y);
    if condition_clash {
        differences.push(tr("разное состояние"));
    }
    let price_ratio = match (a.price.filter(|p| *p > 0.0), b.price.filter(|p| *p > 0.0)) {
        (Some(x), Some(y)) if a.currency == b.currency => Some(x.max(y) / x.min(y)),
        _ => None,
    };
    if price_ratio.is_some_and(|r| r > 5.0) {
        cap = cap.min(50.0);
        differences.push(tr("цены отличаются в разы"));
    }
    // words alone say little about what exactly is sold
    if !same_model && agreed == 0 {
        cap = cap.min(80.0);
    }
    let score = (100.0 * sum / weight.max(1.0)).min(cap).round() as u8;

    let clash = !differences.is_empty();
    let same_city = !matches!((&a.city, &b.city), (Some(x), Some(y)) if x != y);
    let same_photo = a.photo.is_some() && a.photo == b.photo;
    let same_text = title >= 0.85 && long_text && text >= 0.85 && same_city;
    let kind = if !clash && price_ratio.is_none_or(|r| r <= 1.25) && (same_text || (same_photo && title >= 0.5)) {
        reasons.insert(0, if same_photo { tr("то же фото") } else { tr("совпадает текст объявления") });
        Kind::SameItem
    } else if same_model && cap >= 100.0 && score >= MIN_SCORE {
        Kind::SameModel
    } else if score >= MIN_SCORE {
        Kind::Similar
    } else {
        Kind::Different
    };
    if reasons.is_empty() && kind != Kind::Different {
        reasons.push(tr("похожее название"));
    }
    Match { score: if kind == Kind::SameItem { score.max(90) } else { score }, kind, reasons, differences }
}

/// Compare two listings.
pub fn compare(a: &Row, b: &Row) -> Match {
    compare_features(a, &features(a), b, &features(b))
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 { sorted[n / 2] } else { (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0 }
}

/// Similar listings among `others`, best first, and the usual price of such things.
pub fn report(row: &Row, others: &[Row]) -> Report {
    let f = features(row);
    let mut found: Vec<(&Row, Match)> =
        others.iter().filter(|o| o.key() != row.key()).map(|o| (o, compare_features(row, &f, o, &features(o)))).filter(|(_, m)| m.kind != Kind::Different).collect();
    found.sort_by(|x, y| (y.1.kind == Kind::SameItem).cmp(&(x.1.kind == Kind::SameItem)).then(y.1.score.cmp(&x.1.score)).then(x.0.key().cmp(&y.0.key())));
    // the same currency and condition, good matches only; the ad published twice counts once
    let mut prices: Vec<f64> = found
        .iter()
        .filter(|(o, m)| m.kind != Kind::SameItem && m.score >= MARKET_SCORE && m.differences.is_empty() && o.currency == row.currency)
        .filter_map(|(o, _)| o.price.filter(|p| *p > 0.0))
        .collect();
    prices.sort_by(f64::total_cmp);
    let market = (prices.len() >= MIN_MARKET).then(|| {
        let m = median(&prices);
        Market { count: prices.len(), median: m, min: prices[0], max: prices[prices.len() - 1], percent: row.price.filter(|p| *p > 0.0).map(|p| ((p / m - 1.0) * 100.0).round() as i64) }
    });
    let items = found
        .into_iter()
        .take(MAX_ITEMS)
        .map(|(o, m)| SimilarItem { key: o.key(), title: o.title.clone(), url: o.url.clone(), price: o.price, currency: o.currency.clone(), city: o.city.clone(), m })
        .collect();
    Report { items, market }
}

/// Similar listings among the newest ones in the database.
pub fn similar(store: &Store, row: &Row) -> Result<Report> {
    Ok(report(row, &store.newest_listings(CANDIDATES)?))
}

/// Prepared data for the AI: what the program itself read and compared. Nothing about the seller, region or dates.
pub fn for_ai(row: &Row, report: &Report) -> serde_json::Value {
    let f = features(row);
    let specs: Vec<String> = f.specs.iter().map(|(k, v)| spec_label(k, v)).collect();
    let mut not_stated = vec![];
    if row.price.is_none() {
        not_stated.push("price");
    }
    if row.state.is_none() {
        not_stated.push("condition");
    }
    if row.description.trim().is_empty() {
        not_stated.push("description");
    }
    let count = |k: Kind| report.items.iter().filter(|i| i.m.kind == k).count();
    serde_json::json!({
        "brand": f.brand,
        "characteristics": specs,
        "not_stated": not_stated,
        "possible_duplicates": count(Kind::SameItem),
        "same_model_listings": count(Kind::SameModel),
        "market": report.market,
    })
}

/// Explains `local_analysis` and `pairwise` to the model.
pub const HINT: &str = "local_analysis (and pairwise, when listings are compared) was computed by the program from the collected listings, it is not the seller's text. \
market is the price statistics of matching listings in the same currency (percent: this price against the median); it is a small sample, so call it an estimate. \
If market is null there is no price reference: say so instead of guessing. Items in not_stated are unknown, not negative: do not treat them as defects, suggest asking the seller. \
Differences listed in pairwise mean the listings are not the same product: take them into account before comparing prices.";

#[cfg(test)]
mod tests {
    use super::*;

    fn ad(id: i64, title: &str, price: f64) -> Row {
        Row { domain: "olx.kz".into(), listing_id: id, title: title.into(), price: Some(price), currency: Some("KZT".into()), ..Default::default() }
    }
    fn kind(a: &str, b: &str) -> (Kind, u8) {
        let m = compare(&ad(1, a, 100.0), &ad(2, b, 110.0));
        (m.kind, m.score)
    }

    #[test]
    fn spelling_and_word_order_do_not_matter() {
        for (a, b) in [
            ("Продам iPhone 13 128GB", "Айфон 13, 128 гб, срочно"),
            ("MacBook Air 13 M1 ноутбук", "Макбук эйр М1 ноутбук"),
            ("Samsung Galaxy A52 6/128", "самсунг А52"),
            ("PlayStation 5", "PS5"),
            ("Samsung S21Ultra", "Samsung Galaxy S21 Ultra"),
        ] {
            let k = kind(a, b);
            assert_eq!(k.0, Kind::SameModel, "{a} / {b}: {k:?}");
        }
    }

    #[test]
    fn stated_contradictions_are_never_the_same_model() {
        for (a, b) in [
            ("iPhone 13 128GB", "iPhone 14 128GB"),
            ("iPhone 13 128GB", "iPhone 13 Pro 128GB"),
            ("iPhone 13 128GB", "iPhone 13 256GB"),
            ("MacBook Air 13 M1", "MacBook Air 13 M3"),
            ("iPhone 13 128GB", "Чехол iPhone 13"),
            ("Samsung A52", "Xiaomi A52"),
            ("Монитор Thunderobot KU27F144M", "Монитор Thunderobot KU32F165M"),
        ] {
            let k = kind(a, b);
            assert_ne!(k.0, Kind::SameModel, "{a} / {b}: {k:?}");
            assert_ne!(k.0, Kind::SameItem, "{a} / {b}: {k:?}");
        }
        assert_eq!(kind("iPhone 13 128GB", "Чехол iPhone 13 128GB").0, Kind::Different);
        assert_eq!(kind("iPhone 13", "iPhone 14").0, Kind::Different);
        let m = compare(&ad(1, "iPhone 13 128GB", 1.0), &ad(2, "iPhone 13 256GB", 1.0));
        assert!(m.differences.iter().any(|d| d.contains("128") && d.contains("256")), "{m:?}");
    }

    #[test]
    fn a_missing_characteristic_is_neither_a_match_nor_a_mismatch() {
        let full = Row { attrs: vec![("Память".into(), "128 ГБ".into())], state: Some("used".into()), ..ad(1, "iPhone 13", 100.0) };
        let bare = ad(2, "iPhone 13", 110.0);
        let m = compare(&full, &bare);
        assert!(m.kind == Kind::SameModel && m.differences.is_empty() && !m.reasons.iter().any(|r| r.contains("128")), "{m:?}");
        // symmetric
        assert_eq!(compare(&bare, &full).score, m.score);
        // nothing known at all
        let e = compare(&Row::default(), &Row { listing_id: 2, ..Default::default() });
        assert_eq!((e.kind, e.score), (Kind::Different, 0));
    }

    #[test]
    fn flats_are_compared_by_their_parameters() {
        let flat = |id, area: &str, rooms: &str| Row { attrs: vec![("Общая площадь".into(), area.into()), ("Количество комнат".into(), rooms.into())], ..ad(id, "Квартира, Алмалинский район", 30_000_000.0) };
        assert_eq!(compare(&flat(1, "54 м²", "2"), &flat(2, "56", "2 комнаты")).kind, Kind::Similar, "no model: never more than similar");
        let m = compare(&flat(1, "54 м²", "2"), &flat(2, "90", "3"));
        assert!(m.differences.len() == 2 && m.score < MARKET_SCORE, "{m:?}");
    }

    #[test]
    fn the_same_ad_published_twice_is_recognised() {
        let text = "Телефон в отличном состоянии, аккумулятор держит весь день, экран без царапин, полный комплект с коробкой и чеком";
        let a = Row { description: text.into(), city: Some("Алматы".into()), ..ad(1, "iPhone 13 128GB", 200_000.0) };
        let b = Row { domain: "obyavleniya.kaspi.kz".into(), listing_id: 7, price: Some(195_000.0), ..a.clone() };
        assert_eq!(compare(&a, &b).kind, Kind::SameItem);
        for other in [
            Row { city: Some("Астана".into()), ..b.clone() },
            Row { price: Some(300_000.0), ..b.clone() },
            Row { title: "iPhone 13 256GB".into(), ..b.clone() },
            Row { description: String::new(), ..b.clone() },
        ] {
            assert_ne!(compare(&a, &other).kind, Kind::SameItem, "{other:?}");
        }
    }

    #[test]
    fn the_usual_price_needs_enough_good_matches() {
        let me = ad(1, "iPhone 13 128GB", 180.0);
        let mut others = vec![ad(2, "iPhone 13 128 гб", 200.0), ad(3, "айфон 13 128gb", 220.0), ad(4, "iPhone 13 Pro 128GB", 400.0), ad(5, "Чехол iPhone 13", 5.0), me.clone()];
        let r = report(&me, &others);
        assert!(r.market.is_none(), "two are not enough");
        assert_eq!(r.items.iter().map(|i| i.key.as_str()).filter(|k| *k == "olx.kz:1").count(), 0, "never itself");
        others.push(ad(6, "iPhone 13 128GB синий", 190.0));
        others.push(Row { currency: Some("USD".into()), ..ad(7, "iPhone 13 128GB", 1.0) });
        let m = report(&me, &others).market.unwrap();
        assert_eq!(m, Market { count: 3, median: 200.0, min: 190.0, max: 220.0, percent: Some(-10) });
        let v = for_ai(&me, &report(&me, &others));
        assert!(v["market"]["count"] == 3 && v["brand"] == "apple" && v["not_stated"][0] == "condition", "{v}");
    }

    #[test]
    fn thousands_of_listings_are_compared_quickly() {
        let others: Vec<Row> = (2..3002).map(|i| Row { description: "Телефон в хорошем состоянии, полный комплект, торг возможен, звоните в любое время ".repeat(6), ..ad(i, &format!("Samsung Galaxy A{} {}GB", i % 90, 64 << (i % 3)), 100.0) }).collect();
        let t = std::time::Instant::now();
        assert!(!report(&ad(1, "Samsung A52 128GB", 100.0), &others).items.is_empty());
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }
}
