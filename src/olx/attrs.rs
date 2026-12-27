//! Category-dependent search attributes (brand, model, year, memory, …).
//!
//! OLX publishes one catalogue of every filter a marketplace knows (`/api/v1/offers/metadata/filters/`,
//! same schema on all seven markets). A definition is valid only for the categories listed in it, and one key can
//! have many definitions (`filter_enum_model` has one per car make, because the make *is* a category).
//! This module parses that catalogue, picks the definitions that fit a set of categories, validates a user's
//! choices against them and turns the choices into the API's query parameters.
//! See `docs/RESEARCH-OLX-KZ.md` for the observations this is based on.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Filters the program already handles with dedicated fields; they never appear as "attributes".
const GENERIC_KEYS: &[&str] = &["filter_enum_price", "filter_float_price", "filter_enum_state", "owner_type", "sort_by"];
/// Of those, the ones that are only valid in some categories (real estate and services have no condition) and are
/// therefore kept in the parsed catalogue, so the program knows where to offer and send them.
const CATEGORY_BOUND_GENERIC: &[&str] = &["filter_enum_state"];
/// Key of the condition filter ("new" / "used").
pub const STATE_KEY: &str = "filter_enum_state";
/// Prefix of a Kaspi Shop attribute key; the rest is the site's own filter id (`Smartphones*Memory size`).
pub const SHOP_KEY_PREFIX: &str = "shop:";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub label: String,
    pub value: String,
}

/// One filter definition from the catalogue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FilterDef {
    /// Full API key, e.g. `filter_enum_mobile_phone_manufacturer`.
    pub key: String,
    /// `enum` | `float` | `bool`.
    pub kind: String,
    /// `select` | `checkboxes` | `input` | `checkbox`.
    pub ui: String,
    pub label: String,
    pub unit: Option<String>,
    pub values: Vec<Choice>,
    /// Categories (ids) the definition is valid for.
    pub categories: Vec<i64>,
    /// Suggested range steps for numeric filters (years, prices…).
    pub ranges: Vec<f64>,
    /// Display order inside the category (smaller first).
    pub order: i64,
}

impl FilterDef {
    /// Short key (`mobile_phone_manufacturer`) — also the key of the listing's `params`.
    pub fn short_key(&self) -> &str {
        self.key.split_once("filter_").map(|x| x.1).and_then(|s| s.split_once('_')).map_or(self.key.as_str(), |x| x.1)
    }
    pub fn applies_to(&self, scope: &HashSet<i64>) -> bool {
        self.categories.iter().any(|c| scope.contains(c))
    }
}

/// Parse the catalogue body. Generic filters are left out; definitions without categories are skipped.
pub fn parse_catalog(body: &str) -> anyhow::Result<Vec<FilterDef>> {
    let v: Value = serde_json::from_str(body).map_err(|e| anyhow::anyhow!("{}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)") + &format!(" ({e})")))?;
    let Some(map) = v["data"].as_object() else { anyhow::bail!("{}", crate::i18n::tr("неожиданный ответ площадки (её формат мог измениться)")) };
    let mut out = vec![];
    for (key, defs) in map {
        let kind = match key.as_str() {
            k if GENERIC_KEYS.contains(&k) && !CATEGORY_BOUND_GENERIC.contains(&k) => continue,
            k if k.starts_with("filter_enum_") => "enum",
            k if k.starts_with("filter_float_") => "float",
            k if k.starts_with("filter_bool_") => "bool",
            _ => continue,
        };
        let Some(defs) = defs.as_array() else { continue };
        for d in defs {
            let options = d["options"].as_array().cloned().unwrap_or_default();
            let mut categories: Vec<i64> = options.iter().flat_map(|o| o["categories"].as_array().cloned().unwrap_or_default()).filter_map(|c| c.as_i64()).filter(|c| *c != 0).collect();
            categories.sort_unstable();
            categories.dedup();
            if categories.is_empty() {
                continue;
            }
            let ranges = options.iter().find_map(|o| o["ranges"].as_array().filter(|r| !r.is_empty()).map(|r| r.iter().filter_map(Value::as_f64).collect())).unwrap_or_default();
            let order = options.iter().filter_map(|o| o["orderForSearch"].as_i64()).min().unwrap_or(1000);
            let values = d["values"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| Some(Choice { label: x["label"].as_str()?.to_string(), value: x["value"].as_str().map(str::to_string).or_else(|| x["value"].as_i64().map(|n| n.to_string()))? })).collect())
                .unwrap_or_default();
            out.push(FilterDef {
                key: key.clone(),
                kind: kind.into(),
                ui: d["type"].as_str().unwrap_or("select").into(),
                label: d["label"].as_str().unwrap_or(key).into(),
                unit: d["unit"].as_str().map(str::to_string),
                values,
                categories,
                ranges,
                order,
            });
        }
    }
    out.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.label.cmp(&b.label)).then_with(|| a.key.cmp(&b.key)));
    Ok(out)
}

/// The user's choice for one attribute. Old searches have none, so every field has a default.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AttrFilter {
    /// Full API key.
    pub key: String,
    /// Selected values of an enum filter (several = OR).
    #[serde(default)]
    pub values: Vec<String>,
    /// Numeric range.
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    /// The category this choice was made for. With several categories in one search the attribute is sent
    /// only with that category's requests (the server rejects an attribute that does not belong to the category).
    #[serde(default)]
    pub category_id: Option<i64>,
}

impl AttrFilter {
    pub fn is_empty(&self) -> bool {
        self.values.iter().all(|v| v.trim().is_empty()) && self.from.is_none() && self.to.is_none()
    }
}

/// Definitions that fit `scope` (the selected categories and everything below them), without exact duplicates.
/// When a key has several definitions the one that lists the most specific match first wins per key *and* category set.
pub fn applicable<'a>(defs: &'a [FilterDef], scope: &HashSet<i64>) -> Vec<&'a FilterDef> {
    let mut seen: HashSet<(&str, &[i64])> = HashSet::new();
    defs.iter().filter(|d| !GENERIC_KEYS.contains(&d.key.as_str())).filter(|d| d.applies_to(scope)).filter(|d| seen.insert((d.key.as_str(), d.categories.as_slice()))).collect()
}

/// Does the marketplace accept filter `key` in these categories? A catalogue that does not describe the key at all
/// (an old cached copy, a market without it) is taken as "yes": the program never removes a filter on a guess.
pub fn supports(defs: &[FilterDef], key: &str, scope: &HashSet<i64>) -> bool {
    let mut known = false;
    for d in defs.iter().filter(|d| d.key == key) {
        known = true;
        if d.applies_to(scope) {
            return true;
        }
    }
    !known
}

/// Check one choice against the catalogue for the categories it will be sent with.
pub fn validate(defs: &[FilterDef], a: &AttrFilter, scope: &HashSet<i64>) -> Result<(), String> {
    if a.is_empty() {
        return Ok(());
    }
    let fits: Vec<&FilterDef> = defs.iter().filter(|d| d.key == a.key && d.applies_to(scope)).collect();
    if fits.is_empty() {
        return Err(crate::i18n::trf("фильтр «{0}» не подходит выбранной категории", &[&a.key]));
    }
    let shop = a.key.starts_with(SHOP_KEY_PREFIX);
    if shop || a.key.starts_with("filter_enum_") {
        // the shop's values go into the request exactly as the site wrote them
        for v in a.values.iter().map(|v| if shop { v.as_str() } else { v.trim() }).filter(|v| !v.trim().is_empty()) {
            if !fits.iter().any(|d| d.values.is_empty() || d.values.iter().any(|c| c.value == v)) {
                return Err(crate::i18n::trf("значение «{0}» не подходит фильтру «{1}»", &[&v, &a.key]));
            }
        }
    }
    if let (Some(f), Some(t)) = (a.from, a.to)
        && f > t
    {
        return Err(crate::i18n::trf("диапазон «{0}»: «от» больше «до»", &[&a.key]));
    }
    Ok(())
}

/// Query pairs for the chosen attributes of one request. Attributes bound to another category are left out.
pub fn query_params(attrs: &[AttrFilter], category_id: Option<i64>) -> Vec<(String, String)> {
    attrs
        .iter()
        .filter(|a| a.category_id.is_none() || a.category_id == category_id)
        .flat_map(|a| attr_params(&a.key, &a.values, a.from, a.to))
        .collect()
}

/// Query pairs for one attribute filter. `key` is the full API key, e.g. "filter_enum_model" or "filter_float_motor_year".
/// For a Kaspi Shop key the pairs are `(filter id, value)`, one per value.
pub fn attr_params(key: &str, values: &[String], from: Option<f64>, to: Option<f64>) -> Vec<(String, String)> {
    if let Some(id) = key.strip_prefix(SHOP_KEY_PREFIX) {
        let mut out: Vec<(String, String)> = Vec::new();
        for v in values {
            // a ':' would be read by the site as the start of another filter
            if !v.trim().is_empty() && !v.contains(':') && !id.contains(':') && !out.iter().any(|(_, s)| s == v) {
                out.push((id.to_string(), v.clone()));
            }
        }
        return out;
    }
    // Rule 4: only ASCII letters, digits, '_' and ':' are ever allowed.
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(_p) = key.strip_prefix("filter_enum_") {
        let mut i = 0usize;
        for v in values {
            let t = v.trim();
            if t.is_empty() || out.iter().any(|(_, s)| s == t) {
                continue;
            }
            out.push((format!("{}[{}]", key, i), t.to_string()));
            i += 1;
        }
    } else if let Some(_p) = key.strip_prefix("filter_float_") {
        let from = from.filter(|x| x.is_finite());
        let to = to.filter(|x| x.is_finite());
        let (from, to) = match (from, to) {
            (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
            other => (other.0, other.1),
        };
        if let Some(a) = from {
            out.push((format!("{}:from", key), fmt(a)));
        }
        if let Some(b) = to {
            out.push((format!("{}:to", key), fmt(b)));
        }
    } else if key.starts_with("filter_bool_")
        && let Some(first) = values.first()
        && matches!(first.trim().to_ascii_lowercase().as_str(), "1" | "true")
    {
        out.push((key.to_string(), "1".to_string()));
    }
    out
}

/// Serialize a float: integer-valued numbers without a decimal point, else shortest decimal.
fn fmt(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        format!("{}", x)
    }
}

#[cfg(test)]
mod ser_tests {
    use super::attr_params;

    fn vs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn enum_single() {
        assert_eq!(
            attr_params("filter_enum_model", &vs(&["x"]), None, None),
            vec![("filter_enum_model[0]".to_string(), "x".to_string())]
        );
    }

    #[test]
    fn enum_multiple_sequential_indices() {
        assert_eq!(
            attr_params("filter_enum_model", &vs(&["a", "b", "c"]), None, None),
            vec![
                ("filter_enum_model[0]".to_string(), "a".to_string()),
                ("filter_enum_model[1]".to_string(), "b".to_string()),
                ("filter_enum_model[2]".to_string(), "c".to_string()),
            ]
        );
    }

    #[test]
    fn enum_duplicates_removed_in_order() {
        assert_eq!(
            attr_params("filter_enum_model", &vs(&["a", "b", "a", "c", "b"]), None, None),
            vec![
                ("filter_enum_model[0]".to_string(), "a".to_string()),
                ("filter_enum_model[1]".to_string(), "b".to_string()),
                ("filter_enum_model[2]".to_string(), "c".to_string()),
            ]
        );
    }

    #[test]
    fn enum_blanks_skipped_indices_close_up() {
        assert_eq!(
            attr_params("filter_enum_model", &vs(&["", "  ", "a", ""]), None, None),
            vec![("filter_enum_model[0]".to_string(), "a".to_string())]
        );
    }

    #[test]
    fn enum_values_trimmed() {
        assert_eq!(
            attr_params("filter_enum_model", &vs(&["  a  ", "b\t"]), None, None),
            vec![
                ("filter_enum_model[0]".to_string(), "a".to_string()),
                ("filter_enum_model[1]".to_string(), "b".to_string()),
            ]
        );
    }

    #[test]
    fn float_from_only() {
        assert_eq!(
            attr_params("filter_float_motor_year", &[], Some(2015.0), None),
            vec![("filter_float_motor_year:from".to_string(), "2015".to_string())]
        );
    }

    #[test]
    fn float_to_only() {
        assert_eq!(
            attr_params("filter_float_motor_year", &[], None, Some(2020.0)),
            vec![("filter_float_motor_year:to".to_string(), "2020".to_string())]
        );
    }

    #[test]
    fn float_both_from_first() {
        assert_eq!(
            attr_params("filter_float_price", &[], Some(1.0), Some(9.0)),
            vec![
                ("filter_float_price:from".to_string(), "1".to_string()),
                ("filter_float_price:to".to_string(), "9".to_string()),
            ]
        );
    }

    #[test]
    fn float_swapped_when_from_gt_to() {
        assert_eq!(
            attr_params("filter_float_price", &[], Some(9.0), Some(1.0)),
            vec![
                ("filter_float_price:from".to_string(), "1".to_string()),
                ("filter_float_price:to".to_string(), "9".to_string()),
            ]
        );
    }

    #[test]
    fn float_nan_and_inf_ignored() {
        assert!(attr_params("filter_float_price", &[], Some(f64::NAN), None).is_empty());
        assert!(attr_params("filter_float_price", &[], None, Some(f64::INFINITY)).is_empty());
        assert_eq!(
            attr_params("filter_float_price", &[], Some(f64::NAN), Some(3.0)),
            vec![("filter_float_price:to".to_string(), "3".to_string())]
        );
    }

    #[test]
    fn float_fractional_shortest() {
        assert_eq!(
            attr_params("filter_float_price", &[], Some(0.125), Some(2.5)),
            vec![
                ("filter_float_price:from".to_string(), "0.125".to_string()),
                ("filter_float_price:to".to_string(), "2.5".to_string()),
            ]
        );
    }

    #[test]
    fn bool_true_variants() {
        assert_eq!(
            attr_params("filter_bool_has_photo", &vs(&["true"]), None, None),
            vec![("filter_bool_has_photo".to_string(), "1".to_string())]
        );
        assert_eq!(
            attr_params("filter_bool_has_photo", &vs(&["1"]), None, None),
            vec![("filter_bool_has_photo".to_string(), "1".to_string())]
        );
        assert_eq!(
            attr_params("filter_bool_has_photo", &vs(&["TRUE"]), None, None),
            vec![("filter_bool_has_photo".to_string(), "1".to_string())]
        );
    }

    #[test]
    fn bool_false_and_empty() {
        assert!(attr_params("filter_bool_has_photo", &vs(&["false"]), None, None).is_empty());
        assert!(attr_params("filter_bool_has_photo", &vs(&["0"]), None, None).is_empty());
        assert!(attr_params("filter_bool_has_photo", &[], None, None).is_empty());
    }

    #[test]
    fn malformed_keys_empty() {
        assert!(attr_params("filter_enum_a b", &vs(&["x"]), None, None).is_empty());
        assert!(attr_params("filter_enum_x[0]", &vs(&["x"]), None, None).is_empty());
        assert!(attr_params("owner_type", &vs(&["x"]), None, None).is_empty());
        assert!(attr_params("", &vs(&["x"]), Some(1.0), Some(2.0)).is_empty());
        assert!(attr_params("filter_float_p\x00rice", &[], Some(1.0), None).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trimmed copy of the real olx.kz catalogue (see docs/RESEARCH-OLX-KZ.md).
    fn catalog() -> Vec<FilterDef> {
        parse_catalog(&std::fs::read_to_string(format!("{}/fixtures/olx.kz.filters.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap()
    }
    fn scope(ids: &[i64]) -> HashSet<i64> {
        ids.iter().copied().collect()
    }
    fn enum_choice(key: &str, values: &[&str]) -> AttrFilter {
        AttrFilter { key: key.into(), values: values.iter().map(|v| v.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn parses_the_real_catalogue_and_leaves_generic_filters_out() {
        let defs = catalog();
        assert!(defs.iter().all(|d| !GENERIC_KEYS.contains(&d.key.as_str()) || d.key == STATE_KEY), "price/owner/sort are handled elsewhere");
        assert!(applicable(&defs, &scope(&[38])).iter().all(|d| d.key != STATE_KEY), "the condition is not an 'attribute'");
        let phone = defs.iter().find(|d| d.key == "filter_enum_mobile_phone_manufacturer").unwrap();
        assert_eq!((phone.kind.as_str(), phone.ui.as_str(), phone.label.as_str(), phone.categories.clone()), ("enum", "select", "Марка телефона", vec![85]));
        assert_eq!(phone.short_key(), "mobile_phone_manufacturer");
        assert!(phone.values.iter().any(|c| c.label == "Apple" && c.value == "2065"));
        let year = defs.iter().find(|d| d.key == "filter_float_motor_year").unwrap();
        assert_eq!(year.kind, "float");
        assert!(year.ranges.contains(&2015.0) && year.values.is_empty());
        assert!(defs.iter().any(|d| d.kind == "bool"), "boolean filters are kept");
        assert!(parse_catalog("not json").is_err() && parse_catalog("{}").is_err());
    }

    #[test]
    fn one_key_has_one_definition_per_car_make() {
        let defs = catalog();
        let models: Vec<&FilterDef> = defs.iter().filter(|d| d.key == "filter_enum_model").collect();
        assert_eq!(models.len(), 3, "Toyota, Honda and BMW in the fixture");
        let toyota = models.iter().find(|d| d.categories == [1107]).unwrap();
        assert!(toyota.values.iter().any(|c| c.value == "camry" && c.label == "Camry"));
        // the make decides which model list is offered
        let for_honda: Vec<_> = applicable(&defs, &scope(&[1019])).into_iter().filter(|d| d.key == "filter_enum_model").collect();
        assert_eq!(for_honda.len(), 1);
        assert!(!for_honda[0].values.iter().any(|c| c.value == "camry"));
    }

    #[test]
    fn the_condition_filter_exists_only_where_the_marketplace_has_it() {
        let defs = catalog();
        // 38 (computers) has a condition, 1 (real estate) and 2982 (apartments for sale) do not
        assert!(supports(&defs, STATE_KEY, &scope(&[38])));
        assert!(!supports(&defs, STATE_KEY, &scope(&[1])) && !supports(&defs, STATE_KEY, &scope(&[1, 2982])));
        // an unknown key, or a catalogue without the key (old cache), never removes a filter
        assert!(supports(&defs, "filter_enum_nothing", &scope(&[1])));
        assert!(supports(&[], STATE_KEY, &scope(&[1])));
    }

    #[test]
    fn applicability_follows_the_category_scope() {
        let defs = catalog();
        let keys = |ids: &[i64]| applicable(&defs, &scope(ids)).into_iter().map(|d| d.key.clone()).collect::<Vec<_>>();
        assert!(keys(&[44]).is_empty(), "phones' parent alone has none of the leaf attributes");
        assert!(keys(&[44, 85]).contains(&"filter_enum_mobile_phone_manufacturer".to_string()), "a parent offers the attributes of its sub-categories");
        assert!(keys(&[108, 1107]).contains(&"filter_float_motor_year".to_string()));
        assert!(!keys(&[85]).contains(&"filter_float_motor_year".to_string()));
        assert!(keys(&[999_999]).is_empty());
    }

    #[test]
    fn validation_accepts_real_values_and_refuses_what_the_server_would_reject() {
        let defs = catalog();
        let phones = scope(&[44, 85]);
        assert!(validate(&defs, &enum_choice("filter_enum_mobile_phone_manufacturer", &["2065", "2062"]), &phones).is_ok());
        let bad_value = validate(&defs, &enum_choice("filter_enum_mobile_phone_manufacturer", &["999999"]), &phones).unwrap_err();
        assert!(bad_value.contains("999999"), "{bad_value}");
        let elsewhere = validate(&defs, &enum_choice("filter_enum_mobile_phone_manufacturer", &["2065"]), &scope(&[108])).unwrap_err();
        assert!(elsewhere.contains("не подходит"), "{elsewhere}");
        assert!(validate(&defs, &enum_choice("filter_enum_bogus", &["1"]), &phones).is_err());
        let years = |f, t| AttrFilter { key: "filter_float_motor_year".into(), from: f, to: t, ..Default::default() };
        assert!(validate(&defs, &years(Some(2015.0), Some(2018.0)), &scope(&[108])).is_ok());
        assert!(validate(&defs, &years(Some(2020.0), Some(2010.0)), &scope(&[108])).is_err());
        assert!(validate(&defs, &enum_choice("filter_enum_bogus", &[""]), &phones).is_ok(), "an empty choice is ignored, not validated");
    }

    #[test]
    fn an_attribute_is_sent_only_with_its_own_category() {
        let attrs = vec![
            AttrFilter { category_id: Some(1107), ..enum_choice("filter_enum_model", &["camry", "corolla"]) },
            AttrFilter { from: Some(2015.0), ..AttrFilter { key: "filter_float_motor_year".into(), ..Default::default() } },
        ];
        let toyota = query_params(&attrs, Some(1107));
        assert_eq!(
            toyota,
            [("filter_enum_model[0]", "camry"), ("filter_enum_model[1]", "corolla"), ("filter_float_motor_year:from", "2015")].map(|(a, b)| (a.to_string(), b.to_string()))
        );
        let phones = query_params(&attrs, Some(85));
        assert_eq!(phones, [("filter_float_motor_year:from".to_string(), "2015".to_string())], "the Toyota model is not sent with a phone request");
        assert!(query_params(&[], Some(1)).is_empty());
    }

    #[test]
    fn old_searches_without_attributes_still_load_and_stay_identical() {
        let old: crate::filters::Filters = serde_json::from_str(r#"{"cities":[{"id":1,"name":"A"}],"states":["new"],"exchange":null,"seller":"private"}"#).unwrap();
        assert!(old.attrs.is_empty());
        let back: crate::filters::Filters = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(back, old);
        let with: crate::filters::Filters = serde_json::from_str(r#"{"attrs":[{"key":"filter_enum_model","values":["camry"]}]}"#).unwrap();
        assert_eq!((with.attrs[0].values.clone(), with.attrs[0].category_id), (vec!["camry".to_string()], None));
    }
}
