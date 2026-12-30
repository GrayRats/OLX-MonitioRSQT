//! Facts of a real estate ad, read from OLX parameters **by key** (the visible names are translated and may change).
//! Rules: an unknown value is `None` (never 0); a value outside plausible bounds is dropped, not repaired;
//! only categories whose parameters were checked against the live site produce facts.
use serde_json::Value;

/// Bump when the reading changes, so that stored ads can be read again.
pub const PARSER_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize)]
pub enum Deal {
    #[default]
    Sale,
    RentLong,
    /// By the day; rent by the hour is not read at all.
    RentDaily,
}

impl Deal {
    pub fn key(self) -> &'static str {
        match self {
            Deal::Sale => "sale",
            Deal::RentLong => "rent_long",
            Deal::RentDaily => "rent_daily",
        }
    }
    pub fn from_key(k: &str) -> Option<Self> {
        match k {
            "sale" => Some(Deal::Sale),
            "rent_long" => Some(Deal::RentLong),
            "rent_daily" => Some(Deal::RentDaily),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize)]
pub enum Property {
    #[default]
    Flat,
    House,
    Room,
    Commercial,
    Land,
}

impl Property {
    pub const ALL: [Property; 5] = [Property::Flat, Property::House, Property::Room, Property::Commercial, Property::Land];

    pub fn key(self) -> &'static str {
        match self {
            Property::Flat => "flat",
            Property::House => "house",
            Property::Room => "room",
            Property::Commercial => "commercial",
            Property::Land => "land",
        }
    }
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == k)
    }
    /// Plausible areas in m²; anything else is a typing mistake.
    fn areas(self) -> std::ops::RangeInclusive<f64> {
        match self {
            Property::Flat => 10.0..=1000.0,
            Property::House => 15.0..=3000.0,
            Property::Room => 5.0..=100.0,
            Property::Commercial => 3.0..=100_000.0,
            Property::Land => 50.0..=10_000_000.0,
        }
    }
    /// Business premises are priced per m² and for the whole in the same list: a figure per ad would be a guess.
    pub fn shows_price_m2(self) -> bool {
        self != Property::Commercial
    }
    /// Somebody lives there: photos can tell its condition.
    pub fn is_home(self) -> bool {
        matches!(self, Property::Flat | Property::House | Property::Room)
    }
}

/// What the program knows about one real estate ad. Every field but `deal` and `property` may be unknown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    pub deal: Option<Deal>,
    pub property: Option<Property>,
    pub rooms: Option<u8>,
    pub area_m2: Option<f64>,
    pub floor: Option<u16>,
    pub floors: Option<u16>,
    pub year_built: Option<u16>,
    /// Raw keys of the source (`kirpichnyi`, `vtorichnyy_rynok`…): stable, language independent.
    pub building: Option<String>,
    /// The kind that must agree for a comparison when both ads state it: resale or new (flats), purpose (commercial, land).
    pub market: Option<String>,
    pub renovation: Option<String>,
    pub housing_class: Option<String>,
    pub district: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// The price before the last cut, when the site shows it.
    pub previous_price: Option<f64>,
    /// Land of a house, in units of 100 m² (sotka).
    pub plot: Option<f64>,
}

/// OLX categories of real estate, each checked on olx.kz: an ad always carries the id of the lowest level, and only
/// the id tells sale from rent. Daily rent of houses, rooms and hostels has too few ads to compare.
const SCOPE: &[(i64, Deal, Property)] = &[
    (2982, Deal::Sale, Property::Flat),
    (2979, Deal::RentLong, Property::Flat),
    (2974, Deal::RentDaily, Property::Flat),
    (2983, Deal::Sale, Property::House),
    (2980, Deal::RentLong, Property::House),
    (2984, Deal::Sale, Property::Room),
    (2981, Deal::RentLong, Property::Room),
    (14, Deal::Sale, Property::Commercial),
    (11, Deal::RentLong, Property::Commercial),
    (10, Deal::Sale, Property::Land),
    (20, Deal::RentLong, Property::Land),
];

pub fn scope(category_id: i64) -> Option<(Deal, Property)> {
    SCOPE.iter().find(|s| s.0 == category_id).map(|s| (s.1, s.2))
}

/// The category to search for this kind of ads, if the site has one.
pub fn category(deal: Deal, property: Property) -> Option<i64> {
    SCOPE.iter().find(|s| s.1 == deal && s.2 == property).map(|s| s.0)
}

const MAX_ROOMS: u8 = 10;
const MAX_FLOORS: u16 = 120;
const MIN_YEAR: u16 = 1800;
/// A building under construction may have a year a few years ahead.
const YEARS_AHEAD: u16 = 8;

/// Facts of one ad, or `None` when the category is not a known real estate one.
/// `params` are `(key, value)` of the ad's parameters; `year_now` bounds the year of construction.
pub fn from_olx<'a>(category_id: Option<i64>, params: impl IntoIterator<Item = (&'a str, &'a Value)>, district: Option<&str>, position: Option<(f64, f64)>, year_now: u16) -> Option<Facts> {
    let (deal, property) = scope(category_id?)?;
    let mut f = Facts { deal: Some(deal), property: Some(property), district: district.map(str::trim).filter(|d| !d.is_empty()).map(|d| d.chars().take(80).collect()), ..Default::default() };
    for (key, v) in params {
        match key {
            // by the hour: neither a day nor a month, compared with nothing
            "srok_arendy" if word(v).as_deref() == Some("pochasovo") => return None,
            "kolichestvokomnat" => f.rooms = number(v).and_then(whole).and_then(|n| u8::try_from(n).ok()).filter(|n| (1..=MAX_ROOMS).contains(n)),
            "obshayaploshad" | "obschayaploschaddoma" | "total_area" => f.area_m2 = number(v).filter(|a| property.areas().contains(a)),
            "ploshadkomnaty" if property == Property::Room => f.area_m2 = number(v).filter(|a| property.areas().contains(a)),
            // land is given in units of 100 m²
            "land_area" if property == Property::Land => f.area_m2 = number(v).map(|a| a * 100.0).filter(|a| property.areas().contains(a)),
            "ploshaduchastka" => f.plot = number(v).filter(|a| (0.1..=100_000.0).contains(a)),
            "etazh" | "floor" => f.floor = number(v).and_then(whole).and_then(|n| u16::try_from(n).ok()).filter(|n| (1..=MAX_FLOORS).contains(n)),
            "etazhnost_doma" | "etazhnostdoma" => f.floors = number(v).and_then(whole).and_then(|n| u16::try_from(n).ok()).filter(|n| (1..=MAX_FLOORS).contains(n)),
            "godpostroiki" => f.year_built = number(v).and_then(whole).and_then(|n| u16::try_from(n).ok()).filter(|y| (MIN_YEAR..=year_now.saturating_add(YEARS_AHEAD)).contains(y)),
            "price" => f.previous_price = v.get("previous_value").and_then(Value::as_f64).filter(|p| p.is_finite() && *p > 0.0),
            "tipstroeniya" | "tipsten" => f.building = word(v),
            "tip_zhilya" => f.market = word(v),
            // the site numbers the kinds of premises; an ad with several has none in particular
            "premise_type" => f.market = one(v).map(|k| format!("c_{k}")),
            "tselevoye_naznacheniye" => f.market = one(v).map(str::to_string),
            "remont" => f.renovation = word(v),
            "klass_zhilya" | "tipdoma" => f.housing_class = word(v),
            _ => {}
        }
    }
    // a floor above the top one is a typing mistake of the seller: neither number can be trusted
    if let (Some(fl), Some(fs)) = (f.floor, f.floors)
        && fl > fs
    {
        f.floor = None;
        f.floors = None;
    }
    if let Some((lat, lon)) = position
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && !(lat == 0.0 && lon == 0.0)
    {
        f.lat = Some(lat);
        f.lon = Some(lon);
    }
    Some(f)
}

/// The number of a parameter: `value.key` (a string, or a one-element array for checkboxes), else `value.label`.
/// Spaces inside a number (`2 020`, with a no-break space too) and a decimal comma are accepted.
fn number(v: &Value) -> Option<f64> {
    let raw = match v.get("key") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Array(a)) if a.len() == 1 => a[0].as_str(),
        _ => None,
    }
    .or_else(|| v.get("label").and_then(Value::as_str))?;
    let digits: String = raw.chars().filter(|c| !c.is_whitespace()).map(|c| if c == ',' { '.' } else { c }).take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0)
}

fn whole(n: f64) -> Option<u32> {
    (n.fract() == 0.0 && n <= f64::from(u32::MAX)).then_some(n as u32)
}

/// The only key of a list parameter, `None` for several.
fn one(v: &Value) -> Option<&str> {
    let a = v.get("key")?.as_array()?;
    a.first()?.as_str().filter(|k| a.len() == 1 && k.len() <= 48 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// A key of an enumerated parameter, kept only if it looks like one (short, ASCII letters, digits, `_` and `-`).
fn word(v: &Value) -> Option<String> {
    let k = v.get("key")?.as_str()?;
    (!k.is_empty() && k.len() <= 48 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then(|| k.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Shapes observed on olx.kz (category 2982), 30.12.2026.
    fn flat() -> Vec<(&'static str, Value)> {
        vec![
            ("price", json!({"value": 12000000, "currency": "KZT"})),
            ("etazh", json!({"key": "4", "label": "4 "})),
            ("obshayaploshad", json!({"key": "57", "label": "57 "})),
            ("etazhnost_doma", json!({"key": "5", "label": "5 "})),
            ("kolichestvokomnat", json!({"key": ["2"], "label": "2"})),
            ("godpostroiki", json!({"key": "2020", "label": "2 020 "})),
            ("tipstroeniya", json!({"key": "kirpichnyi", "label": "Кирпичный"})),
            ("tip_zhilya", json!({"key": "vtorichnyy_rynok", "label": "Вторичный рынок"})),
            ("remont", json!({"key": "kosmeticheskiy_remont", "label": "Косметический ремонт"})),
            ("klass_zhilya", json!({"key": "komfort", "label": "Комфорт"})),
            ("sanuzel", json!({"key": "sovmestnyy", "label": "Совместный"})),
        ]
    }
    fn read(cat: i64, p: &[(&'static str, Value)]) -> Option<Facts> {
        from_olx(Some(cat), p.iter().map(|(k, v)| (*k, v)), Some(" Бостандыкский р-н "), Some((43.2, 76.9)), 2026)
    }

    #[test]
    fn a_flat_for_sale_is_read_by_keys() {
        let f = read(2982, &flat()).unwrap();
        assert_eq!((f.deal, f.property), (Some(Deal::Sale), Some(Property::Flat)));
        assert_eq!((f.rooms, f.area_m2, f.floor, f.floors, f.year_built), (Some(2), Some(57.0), Some(4), Some(5), Some(2020)));
        assert_eq!((f.building.as_deref(), f.market.as_deref(), f.renovation.as_deref(), f.housing_class.as_deref()), (Some("kirpichnyi"), Some("vtorichnyy_rynok"), Some("kosmeticheskiy_remont"), Some("komfort")));
        assert_eq!((f.district.as_deref(), f.lat, f.lon), (Some("Бостандыкский р-н"), Some(43.2), Some(76.9)));
    }

    #[test]
    fn long_rent_is_a_separate_deal_and_other_categories_give_nothing() {
        assert_eq!(read(2979, &flat()).unwrap().deal, Some(Deal::RentLong));
        for c in [2973, 2975, 1453, 1449, 37, 0] {
            assert!(read(c, &flat()).is_none(), "category {c}");
        }
        assert!(from_olx(None, std::iter::empty(), None, None, 2026).is_none());
    }

    #[test]
    fn the_price_before_a_cut_is_read_when_the_site_shows_it() {
        let p = |v: Value| read(2982, &[("price", v)]).unwrap().previous_price;
        assert_eq!(p(json!({"value": 95, "previous_value": 100})), Some(100.0));
        assert_eq!((p(json!({"value": 95, "previous_value": null})), p(json!({"value": 95, "previous_value": 0}))), (None, None));
    }

    /// Shapes observed on olx.kz, 30.12.2026.
    #[test]
    fn houses_rooms_premises_land_and_daily_rent_have_their_own_keys() {
        let h = read(2983, &[("obshayaploshad", json!({"key": "120"})), ("ploshaduchastka", json!({"key": "8", "label": "8 "})), ("etazhnostdoma", json!({"key": ["4_plyus"], "label": "4+"})), ("kolichestvokomnat", json!({"key": ["10_plyus"], "label": "10+"})), ("tipdoma", json!({"key": "chast_doma"}))]).unwrap();
        assert_eq!((h.deal, h.property, h.area_m2, h.plot, h.floors, h.rooms, h.housing_class.as_deref()), (Some(Deal::Sale), Some(Property::House), Some(120.0), Some(8.0), Some(4), Some(10), Some("chast_doma")));
        let r = read(2981, &[("ploshadkomnaty", json!({"key": "16", "label": "16 м²"})), ("etazh", json!({"key": "2"}))]).unwrap();
        assert_eq!((r.property, r.area_m2, r.floor), (Some(Property::Room), Some(16.0), Some(2)));
        let c = |k: Value| read(14, &[("total_area", json!({"key": "7000", "label": "7 000 м²"})), ("floor", json!({"key": "0"})), ("premise_type", json!({"key": k}))]).unwrap();
        assert_eq!((c(json!(["5"])).area_m2, c(json!(["5"])).floor, c(json!(["5"])).market.as_deref(), c(json!(["5", "4"])).market), (Some(7000.0), None, Some("c_5"), None));
        let l = read(10, &[("land_area", json!({"key": "10", "label": "10 соток"})), ("tselevoye_naznacheniye", json!({"key": ["individualnogo_zhilishchnogo_stroitelstva"]}))]).unwrap();
        assert_eq!((l.property, l.area_m2, l.market.as_deref()), (Some(Property::Land), Some(1000.0), Some("individualnogo_zhilishchnogo_stroitelstva")));
        let day = read(2974, &[("srok_arendy", json!({"key": "posutochno"})), ("obshayaploshad", json!({"key": "40"}))]).unwrap();
        assert_eq!((day.deal, day.area_m2), (Some(Deal::RentDaily), Some(40.0)));
        assert!(read(2974, &[("srok_arendy", json!({"key": "pochasovo"}))]).is_none(), "a price per hour is no price per day");
        for (c, d, p) in SCOPE {
            assert_eq!((scope(*c), category(*d, *p)), (Some((*d, *p)), Some(*c)));
        }
        assert_eq!(category(Deal::RentDaily, Property::Land), None);
    }

    #[test]
    fn missing_parameters_stay_unknown_and_never_become_zero() {
        let only_price = [("price", json!({"value": 1}))];
        let f = read(2982, &only_price).unwrap();
        assert_eq!((f.rooms, f.area_m2, f.floor, f.floors, f.year_built, f.building), (None, None, None, None, None, None));
    }

    #[test]
    fn implausible_values_are_dropped_not_repaired() {
        let bad = [
            ("obshayaploshad", json!({"key": "5"})),
            ("kolichestvokomnat", json!({"key": ["0"]})),
            ("godpostroiki", json!({"key": "1500"})),
            ("etazhnost_doma", json!({"key": "500"})),
            ("tipstroeniya", json!({"key": "Кирпичный дом"})),
        ];
        let f = read(2982, &bad).unwrap();
        assert_eq!((f.area_m2, f.rooms, f.year_built, f.floors, f.building), (None, None, None, None, None));
        let far = [("godpostroiki", json!({"key": "2040"}))];
        assert_eq!(read(2982, &far).unwrap().year_built, None);
        let soon = [("godpostroiki", json!({"key": "2028"}))];
        assert_eq!(read(2982, &soon).unwrap().year_built, Some(2028));
    }

    #[test]
    fn a_floor_above_the_top_one_discards_both_numbers() {
        let p = [("etazh", json!({"key": "9"})), ("etazhnost_doma", json!({"key": "5"}))];
        let f = read(2982, &p).unwrap();
        assert_eq!((f.floor, f.floors), (None, None));
        let ok = [("etazh", json!({"key": "5"})), ("etazhnost_doma", json!({"key": "5"}))];
        assert_eq!((read(2982, &ok).unwrap().floor, read(2982, &ok).unwrap().floors), (Some(5), Some(5)));
    }

    #[test]
    fn numbers_tolerate_spaces_commas_and_labels() {
        let p = [("obshayaploshad", json!({"label": "57,5 м²"})), ("godpostroiki", json!({"key": "2\u{a0}012"})), ("kolichestvokomnat", json!({"key": "3"}))];
        let f = read(2982, &p).unwrap();
        assert_eq!((f.area_m2, f.year_built, f.rooms), (Some(57.5), Some(2012), Some(3)));
        // a fraction is not a number of rooms, floors or a year; an array of several rooms is no single answer
        let q = [("kolichestvokomnat", json!({"key": ["2", "3"]})), ("etazh", json!({"key": "2.5"}))];
        let g = read(2982, &q).unwrap();
        assert_eq!((g.rooms, g.floor), (None, None));
    }

    #[test]
    fn positions_outside_the_globe_or_at_zero_are_ignored() {
        for pos in [(95.0, 10.0), (10.0, 190.0), (0.0, 0.0)] {
            let f = from_olx(Some(2982), std::iter::empty(), None, Some(pos), 2026).unwrap();
            assert_eq!((f.lat, f.lon), (None, None), "{pos:?}");
        }
        assert_eq!(from_olx(Some(2982), std::iter::empty(), Some("  "), None, 2026).unwrap().district, None);
    }
}
