//! Kaspi Shop product page: description and specifications. The data is the JSON object the page assigns to
//! `BACKEND.components.item`; nothing is executed. The `<meta name=description>` tag is SEO text and is not read.
use crate::olx::OlxClient;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MARKER: &str = "BACKEND.components.item";
// a page is untrusted input: everything taken from it is bounded
const MAX_SPECS: usize = 200;
const MAX_NAME: usize = 120;
const MAX_VALUE: usize = 400;
const MAX_DESCRIPTION: usize = 20_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub description: Option<String>,
    pub specs: Vec<Spec>,
    pub rating: Option<f64>,
    pub reviews: Option<u64>,
    pub price: Option<f64>,
    /// Catalogue code of the most specific category, as used by the search (`Smartphones`).
    pub category_code: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub group: String,
    pub name: String,
    pub value: String,
}

/// The object assigned to [`MARKER`]. The JSON reader stops at the closing brace, so strings and escapes are respected.
fn item_object(html: &str) -> Option<Value> {
    html.match_indices(MARKER).find_map(|(i, _)| {
        let rest = html[i + MARKER.len()..].trim_start().strip_prefix('=')?.trim_start();
        rest.starts_with('{').then(|| serde_json::Deserializer::from_str(rest).into_iter::<Value>().next()?.ok()).flatten()
    })
}

/// Decode named and numeric HTML entities in one pass; an unknown one stays as written.
fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let decoded = end.and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "ndash" => '–',
                "mdash" => '—',
                "laquo" => '«',
                "raquo" => '»',
                "hellip" => '…',
                "deg" => '°',
                "times" => '×',
                "trade" => '™',
                "reg" => '®',
                "copy" => '©',
                n => {
                    let n = n.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code).filter(|c| !c.is_control() || *c == '\n')?
                }
            };
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// HTML of a description as plain text: list items get a bullet, paragraphs and breaks become new lines.
fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut hidden = false; // inside <script> or <style>
    while let Some(i) = rest.find('<') {
        if !hidden {
            out.push_str(&rest[..i]);
        }
        rest = &rest[i..];
        // `< 5 mm` is text, not a tag
        let is_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let end = if is_tag { rest.find('>') } else { None };
        let Some(end) = end else {
            if !hidden {
                out.push('<');
            }
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[1..end];
        let closing = tag.starts_with('/');
        let name: String = tag.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        // an item or list that ends without any text takes its bullet with it
        if closing && matches!(name.as_str(), "li" | "ul" | "ol") && out.trim_end().ends_with('•') {
            out.truncate(out.trim_end().len() - '•'.len_utf8());
        }
        match name.as_str() {
            "script" | "style" => hidden = !closing,
            "li" if !closing => out.push_str("\n• "),
            "li" | "p" | "br" | "ul" | "ol" => out.push('\n'),
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    if !hidden {
        out.push_str(rest);
    }
    let mut lines: Vec<String> = vec![];
    let mut bullet = false; // `<li><p>…`: the bullet waits for the text of its item
    for line in decode_entities(&out).lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line == "•" {
            bullet = true;
        } else {
            lines.push(if bullet && !line.starts_with('•') { format!("• {line}") } else { line.to_string() });
            bullet = false;
        }
    }
    lines.join("\n")
}

/// Decoded, trimmed and cut to `max` characters; empty is `None`.
fn clean(s: &str, max: usize) -> Option<String> {
    let t: String = decode_entities(s).trim().chars().take(max).collect();
    (!t.is_empty()).then_some(t)
}

fn yes_no(b: bool) -> String {
    if b { crate::i18n::tr("да") } else { crate::i18n::tr("нет") }
}

fn feature_value(v: &Value) -> Option<String> {
    if let Some(b) = v["originalValue"].as_bool() {
        return Some(yes_no(b));
    }
    match &v["value"] {
        Value::Bool(b) => Some(yes_no(*b)),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if s == "true" => Some(yes_no(true)),
        Value::String(s) if s == "false" => Some(yes_no(false)),
        Value::String(s) => clean(s, MAX_VALUE),
        _ => None,
    }
}

fn feature(group: &str, f: &Value) -> Option<Spec> {
    let name = clean(f["name"].as_str()?, MAX_NAME)?;
    let values: Vec<String> = f["featureValues"].as_array()?.iter().take(MAX_SPECS).filter_map(feature_value).collect();
    let mut value = values.join(", ");
    if value.is_empty() {
        return None;
    }
    let unit = &f["featureUnit"];
    let unit = unit.as_str().or_else(|| ["symbol", "shortName", "name", "title"].iter().find_map(|k| unit[*k].as_str()));
    // some values already carry their unit
    if let Some(u) = unit.and_then(|u| clean(u, MAX_NAME)).filter(|u| !value.ends_with(u.as_str())) {
        value = format!("{value} {u}");
    }
    Some(Spec { group: group.to_string(), name, value: value.chars().take(MAX_VALUE).collect() })
}

fn specs(item: &Value) -> Vec<Spec> {
    let groups = item["specifications"].as_array().map(Vec::as_slice).unwrap_or_default();
    groups
        .iter()
        .flat_map(|g| {
            let group = g["name"].as_str().and_then(|n| clean(n, MAX_NAME)).unwrap_or_default();
            g["features"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(move |f| feature(&group, f))
        })
        .take(MAX_SPECS)
        .collect()
}

pub fn parse_product(html: &str) -> Result<Product> {
    let item = item_object(html).ok_or_else(|| anyhow!("{}", crate::i18n::tr("Kaspi Shop: на странице нет данных товара (формат страницы мог измениться)")))?;
    let description = item["description"]
        .as_str()
        .or_else(|| item["descriptions"][0]["text"].as_str())
        .map(|h| plain_text(h).chars().take(MAX_DESCRIPTION).collect::<String>())
        .filter(|t| !t.is_empty());
    let card = &item["card"];
    let category = item["breadcrumbs"].as_array().and_then(|b| b.last()).and_then(|b| b["id"].as_str()).or_else(|| card["promoConditions"]["categoryCodes"][0].as_str());
    Ok(Product {
        description,
        specs: specs(&item),
        // zero means "not rated" / "no price"
        rating: card["rating"].as_f64().filter(|r| *r > 0.0),
        reviews: card["reviewsQuantity"].as_u64(),
        price: card["price"].as_f64().filter(|p| *p > 0.0),
        category_code: category.and_then(|c| clean(c, MAX_NAME)),
    })
}

impl OlxClient {
    /// The product page at `url`. Only the path of `url` is used: the request always goes to the site of `domain`.
    // not wired into the application yet
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) async fn shop_product(&self, domain: &str, url: &str, city: Option<i64>) -> Result<Product> {
        let base = self.site_base(domain)?;
        // parsing normalises dot segments before the prefix is checked
        let path = reqwest::Url::parse(&base).ok().and_then(|b| b.join(url).ok()).map(|u| u.path().to_string()).filter(|p| p.starts_with("/shop/p/"));
        let Some(path) = path else { bail!("{}", crate::i18n::tr("Kaspi Shop: это не ссылка на товар")) };
        let target = format!("{base}{path}");
        let city = city.map_or_else(|| super::shop::DEFAULT_CITY.to_string(), |c| c.to_string());
        let build = || self.http.get(&target).query(&[("c", &city)]).header("Accept", "text/html").header("Referer", "https://kaspi.kz/shop/search/");
        let (status, body) = self.get_text(domain, build).await.map_err(|e| super::net_error("Kaspi Shop", e))?;
        if status.as_u16() == 429 {
            bail!("{}", crate::i18n::tr("Kaspi Shop отклонил запрос (429): слишком частые запросы или адрес не из Казахстана. Обход блокировки не применяется"));
        }
        if !status.is_success() {
            bail!("{}", crate::errors::http_message("Kaspi Shop", status, &body));
        }
        parse_product(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{matchers::{method, path, query_param}, Mock, MockServer, ResponseTemplate};

    const PAGE: &str = include_str!("../../fixtures/kaspi-product.html");

    fn spec(group: &str, name: &str, value: &str) -> Spec {
        Spec { group: group.into(), name: name.into(), value: value.into() }
    }

    #[test]
    fn a_full_page_gives_description_specs_and_card_figures() {
        let p = parse_product(PAGE).unwrap();
        assert_eq!(p.description.as_deref(), Some("Чайник \"Пример\" } {\n• мощный & тихий\n• объём < 2 л\nПервая строка\nВторая + третья"));
        assert_eq!(
            p.specs,
            [spec("Общие", "Подсветка", "да"), spec("Общие", "Дисплей", "нет"), spec("Общие", "Цвет", "белый, серый"), spec("Размеры", "Вес", "1.2 кг"), spec("Размеры", "Мощность", "2000 Вт")]
        );
        assert_eq!((p.rating, p.reviews, p.price, p.category_code.as_deref()), (Some(4.5), Some(12), Some(9990.0), Some("Kettles")));
        assert!(!serde_json::to_string(&p).unwrap().contains("SEO"));
    }

    #[test]
    fn absent_fields_are_none() {
        let p = parse_product(r#"<script>BACKEND.components.item = {"card":{"rating":0.0,"price":0}};</script>"#).unwrap();
        assert_eq!(p, Product::default());
        let p = parse_product(r#"BACKEND.components.item={"description":"<p> </p>","specifications":[{"features":[{"name":"x","featureValues":[]},{"featureValues":[{"value":"1"}]}]}]}"#).unwrap();
        assert_eq!(p, Product::default());
    }

    #[test]
    fn a_page_without_the_object_is_an_error() {
        for html in ["", "<html><meta name=description content=SEO></html>", "BACKEND.components.item = {\"card\":{", "BACKEND.components.item = null; {}"] {
            assert!(parse_product(html).unwrap_err().to_string().contains("нет данных товара"), "{html}");
        }
    }

    #[test]
    fn output_is_bounded() {
        let f = serde_json::json!({"name": "н".repeat(300), "featureValues": [{"value": "з".repeat(900)}]});
        let item = serde_json::json!({"description": "о".repeat(30_000), "specifications": [{"name": "g", "features": vec![f; 250]}]});
        let p = parse_product(&format!("{MARKER} = {item};")).unwrap();
        assert_eq!((p.specs.len(), p.specs[0].name.chars().count(), p.specs[0].value.chars().count()), (MAX_SPECS, MAX_NAME, MAX_VALUE));
        assert_eq!(p.description.map(|d| d.chars().count()), Some(MAX_DESCRIPTION));
    }

    #[test]
    fn entities_and_tags() {
        assert_eq!(decode_entities("&#43; &#x41; &lt;b&gt; &amp;lt; &unknown; & конец &"), "+ A <b> &lt; &unknown; & конец &");
        assert_eq!(plain_text("a<br/>b<script>x()</script><div><b>c</b></div><ul><li></li></ul>5 < 6"), "a\nbc\n5 < 6");
        assert_eq!(plain_text("<ul><li><p>x</p></li><li>\ny</li><li></li></ul>"), "• x\n• y");
    }

    #[tokio::test]
    async fn the_product_is_requested_from_the_site_by_path_only() {
        let srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/shop/p/chainik-1/"))
            .and(query_param("c", "750000000"))
            .respond_with(ResponseTemplate::new(200).set_body_string(PAGE))
            .expect(1)
            .mount(&srv)
            .await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let p = c.shop_product("kaspi.kz", "https://elsewhere.invalid/shop/p/chainik-1/?c=1&x=2", Some(750_000_000)).await.unwrap();
        assert_eq!(p.price, Some(9990.0));
        for bad in ["https://kaspi.kz/other/", "/shop/p/../../admin", "/p/chainik-1/", ""] {
            assert!(c.shop_product("kaspi.kz", bad, None).await.is_err(), "{bad}");
        }
        assert_eq!(srv.received_requests().await.map(|r| r.len()), Some(1));
    }

    #[tokio::test]
    async fn a_429_is_reported_and_not_retried() {
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(query_param("c", super::super::shop::DEFAULT_CITY)).respond_with(ResponseTemplate::new(429)).expect(1).mount(&srv).await;
        let c = OlxClient::new(None, Some(srv.uri())).unwrap();
        let e = c.shop_product("kaspi.kz", "/shop/p/x-1/", None).await.unwrap_err().to_string();
        assert!(e.contains("429"), "{e}");
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// Real site: the page of the first product found. `cargo test --lib live_kaspi_product -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_kaspi_product() {
        let c = OlxClient::new(None, None).unwrap();
        let q = crate::olx::Query { domain: "kaspi.kz".into(), query: "iphone 15".into(), ..Default::default() };
        let l = c.search_many(&q, 1).await.unwrap();
        let p = c.shop_product("kaspi.kz", &l[0].url, None).await.unwrap();
        eprintln!("{} specs, rating {:?}, price {:?}, category {:?}", p.specs.len(), p.rating, p.price, p.category_code);
        assert!(!p.specs.is_empty());
    }
}
