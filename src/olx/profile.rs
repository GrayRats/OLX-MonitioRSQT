//! Regional marketplace profiles (`profiles/*.toml`) and the URL placeholder engine.
//! A new market = a new TOML file; no business logic knows about specific domains.
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;

/// Where a filter is evaluated for a given market.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Support {
    Server,
    Client,
    #[default]
    None,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FilterSupport {
    #[serde(default)]
    pub price: Support,
    #[serde(default)]
    pub city: Support,
    #[serde(default)]
    pub radius: Support,
    #[serde(default)]
    pub region: Support,
    #[serde(default)]
    pub category: Support,
    #[serde(default)]
    pub condition: Support,
    #[serde(default)]
    pub seller_type: Support,
    #[serde(default)]
    pub published: Support,
    #[serde(default)]
    pub exchange: Support,
    #[serde(default)]
    pub exclude_words: Support,
    /// Category attributes (`filter_enum_*` / `filter_float_*`) from the filter catalogue.
    #[serde(default)]
    pub attributes: Support,
}

/// Which search back-end a profile uses. Each source has its own categories, filters, ids and logic.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// An OLX marketplace (JSON API `/api/v1/offers`).
    #[default]
    Olx,
    /// Kaspi Shop: a product catalogue with several sellers per product.
    KaspiShop,
    /// Kaspi Объявления: a classifieds board, read from its public HTML pages.
    KaspiClassifieds,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub domain: String,
    /// Search back-end; omitted in OLX profiles.
    #[serde(default)]
    pub kind: SourceKind,
    pub country: String,
    pub language: String,
    pub currency: String,
    /// e.g. `https://www.{DOMAIN}`; non-standard hosts just use another template.
    pub site: String,
    pub api_search: String,
    pub api_meta: String,
    pub api_cities: String,
    /// Catalogue of every filter and its allowed values (empty = the standard path on `site`).
    #[serde(default)]
    pub api_filters: String,
    #[serde(default)]
    pub filters: FilterSupport,
}

impl Profile {
    /// `{OLX}` — first label of the domain (`olx`).
    pub fn olx_label(&self) -> &str {
        self.domain.split('.').next().unwrap_or("")
    }
    /// `{TLD}` — everything after the first label (`kz`, `com.br`).
    pub fn tld(&self) -> &str {
        self.domain.split_once('.').map(|x| x.1).unwrap_or("")
    }
    pub fn site_url(&self) -> Result<String> {
        render(&self.site, &self.context(), false)
    }
    /// Rendered endpoint with `{SITE}` replaced by `base` (tests point it at a mock server).
    pub fn endpoint(&self, template: &str, base_override: Option<&str>) -> Result<String> {
        let site = match base_override {
            Some(b) => b.trim_end_matches('/').to_string(),
            None => self.site_url()?,
        };
        let mut ctx = self.context();
        ctx.insert("SITE", site);
        render(template, &ctx, false)
    }
    /// Rendered address of the filter catalogue.
    pub fn filters_endpoint(&self, base_override: Option<&str>) -> Result<String> {
        let t = if self.api_filters.trim().is_empty() { "{SITE}/api/v1/offers/metadata/filters/" } else { self.api_filters.as_str() };
        self.endpoint(t, base_override)
    }
    /// Structural placeholders known from the profile itself.
    pub fn context(&self) -> HashMap<&'static str, String> {
        HashMap::from([
            ("OLX", self.olx_label().to_string()),
            ("TLD", self.tld().to_string()),
            ("DOMAIN", self.domain.clone()),
            ("COUNTRY", self.country.clone()),
            ("LANG", self.language.clone()),
        ])
    }
}

/// Structural placeholders are inserted verbatim; all others are user data.
const STRUCTURAL: &[&str] = &["OLX", "TLD", "DOMAIN", "COUNTRY", "LANG", "SITE"];
/// Every placeholder the engine understands.
pub const PLACEHOLDERS: &[&str] = &[
    "OLX", "TLD", "DOMAIN", "COUNTRY", "LANG", "SITE", "CITY", "CITY_ID", "REGION", "CATEGORY", "CATEGORY_ID", "QUERY", "MIN_PRICE",
    "MAX_PRICE", "RADIUS", "EXCLUDE_WORDS",
];

/// Substitute `{NAME}` placeholders. Unknown names are an error (typos must not silently
/// produce a wrong URL). Known-but-unset names render as an empty string. With `encode`
/// set, user-data placeholders are percent-encoded; structural ones never are.
pub fn render(template: &str, ctx: &HashMap<&str, String>, encode: bool) -> Result<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else { bail!("{}", crate::i18n::trf("незакрытая «{» в шаблоне «{0}»", &[&template])) };
        let name = &rest[i + 1..i + j];
        if !PLACEHOLDERS.contains(&name) {
            bail!("{}", crate::i18n::trf("неизвестный placeholder {0}", &[&format!("{{{name}}}")]));
        }
        let v = ctx.get(name).map(String::as_str).unwrap_or("");
        if encode && !STRUCTURAL.contains(&name) {
            out.push_str(&urlencoding::encode(v));
        } else {
            out.push_str(v);
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Marketplaces that do not exist (or no longer work). They can never be used: not selectable, not
/// accepted by the bot, and a user-supplied profile for them is ignored.
pub const UNAVAILABLE: &[(&str, &str)] = &[("olx.by", "площадка olx.by недоступна: OLX в Беларуси не работает (домен не существует)")];

/// Why a domain is blocked, if it is (also matches sub-domains such as `www.olx.by`).
pub fn unavailable_reason(domain: &str) -> Option<&'static str> {
    let d = domain.trim().trim_end_matches('.').to_lowercase();
    UNAVAILABLE.iter().find(|(x, _)| d == *x || d.ends_with(&format!(".{x}"))).map(|(_, why)| *why)
}

/// Error text for a domain we cannot use: the specific reason when it is blocked.
pub fn domain_error(domain: &str) -> String {
    match unavailable_reason(domain) {
        Some(why) => crate::i18n::tr(why),
        None => crate::i18n::trf("площадка «{0}» не поддерживается", &[&domain]),
    }
}

/// Built-in profiles; extend by adding a file under `profiles/` and a line here
/// (or just drop a file into the user profile directory — no rebuild needed).
const EMBEDDED: &[(&str, &str)] = &[
    ("pl", include_str!("../../profiles/pl.toml")),
    ("ua", include_str!("../../profiles/ua.toml")),
    ("ro", include_str!("../../profiles/ro.toml")),
    ("bg", include_str!("../../profiles/bg.toml")),
    ("pt", include_str!("../../profiles/pt.toml")),
    ("kz", include_str!("../../profiles/kz.toml")),
    ("uz", include_str!("../../profiles/uz.toml")),
    ("kaspi-shop", include_str!("../../profiles/kaspi-shop.toml")),
    ("kaspi-classifieds", include_str!("../../profiles/kaspi-classifieds.toml")),
];

#[derive(Debug, Clone, Default)]
pub struct Registry {
    map: BTreeMap<String, Profile>,
}

impl Registry {
    pub fn load(extra_dir: Option<&Path>) -> Result<Self> {
        let mut map = BTreeMap::new();
        for (name, src) in EMBEDDED {
            let p: Profile = toml::from_str(src).with_context(|| format!("embedded profile {name}"))?;
            map.insert(p.domain.clone(), p);
        }
        if let Some(dir) = extra_dir.filter(|d| d.is_dir()) {
            for e in std::fs::read_dir(dir)? {
                let path = e?.path();
                if path.extension().and_then(|x| x.to_str()) != Some("toml") {
                    continue;
                }
                let p: Profile = toml::from_str(&std::fs::read_to_string(&path)?).with_context(|| format!("profile {}", path.display()))?;
                if unavailable_reason(&p.domain).is_some() {
                    tracing::warn!("profile {} ignored: {}", path.display(), domain_error(&p.domain));
                    continue;
                }
                map.insert(p.domain.clone(), p);
            }
        }
        Ok(Self { map })
    }
    pub fn get(&self, domain: &str) -> Option<&Profile> {
        self.map.get(domain)
    }
    pub fn require(&self, domain: &str) -> Result<&Profile> {
        self.get(domain).ok_or_else(|| anyhow!("{}", domain_error(domain)))
    }
    pub fn domains(&self) -> Vec<String> {
        self.map.keys().cloned().collect()
    }
}

static REGISTRY: OnceLock<Registry> = OnceLock::new();

/// Load profiles once at startup (embedded + optional user directory).
pub fn init(extra_dir: Option<&Path>) -> Result<()> {
    let r = Registry::load(extra_dir)?;
    let _ = REGISTRY.set(r);
    Ok(())
}
pub fn registry() -> &'static Registry {
    REGISTRY.get_or_init(|| Registry::load(None).expect("embedded profiles are valid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_profiles_are_consistent() {
        let r = Registry::load(None).unwrap();
        assert_eq!(r.domains().len(), 9, "seven OLX markets and two Kaspi sources");
        for d in r.domains().into_iter().filter(|d| r.get(d).unwrap().kind == SourceKind::Olx) {
            let p = r.get(&d).unwrap();
            assert_eq!(format!("olx.{}", p.country), p.domain);
            assert!(p.endpoint(&p.api_search, None).unwrap().starts_with(&format!("https://www.{d}/api/v1/")));
        }
    }

    #[test]
    fn placeholders() {
        let p = Registry::load(None).unwrap().require("olx.kz").unwrap().clone();
        assert_eq!((p.olx_label(), p.tld()), ("olx", "kz"));
        let mut ctx = p.context();
        ctx.insert("QUERY", "велосипед & рама".into());
        ctx.insert("MIN_PRICE", "10000".into());
        let url = render("https://{OLX}.{TLD}/?q={QUERY}&min={MIN_PRICE}&c={CITY}", &ctx, true).unwrap();
        assert_eq!(url, "https://olx.kz/?q=%D0%B2%D0%B5%D0%BB%D0%BE%D1%81%D0%B8%D0%BF%D0%B5%D0%B4%20%26%20%D1%80%D0%B0%D0%BC%D0%B0&min=10000&c=");
        assert!(render("{NOPE}", &ctx, true).is_err());
        assert!(render("{QUERY", &ctx, true).is_err());
    }

    #[test]
    fn olx_by_is_unavailable_even_if_a_profile_is_supplied() {
        assert!(unavailable_reason("olx.by").is_some() && unavailable_reason("WWW.OLX.BY.").is_some() && unavailable_reason("m.olx.by").is_some());
        assert!(unavailable_reason("olx.pl").is_none() && unavailable_reason("olx.by.example.com").is_none() && unavailable_reason("notolx.by").is_none());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("by.toml"),
            "domain = \"olx.by\"\ncountry = \"by\"\nlanguage = \"ru\"\ncurrency = \"BYN\"\nsite = \"https://www.{DOMAIN}\"\napi_search = \"{SITE}/api/v1/offers\"\napi_meta = \"{SITE}/m\"\napi_cities = \"{SITE}/c\"\n",
        )
        .unwrap();
        let r = Registry::load(Some(dir.path())).unwrap();
        assert!(r.get("olx.by").is_none(), "a user profile cannot switch it back on");
        assert_eq!(r.domains().len(), 9);
        let e = r.require("olx.by").unwrap_err().to_string();
        assert!(e.contains("недоступна") && e.contains("не работает"), "{e}");
        assert_eq!(domain_error("olx.xx"), "площадка «olx.xx» не поддерживается");
    }

    #[test]
    fn new_domain_without_code_changes_and_second_level_tld() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("br.toml"),
            r#"domain = "olx.com.br"
country = "br"
language = "pt"
currency = "BRL"
site = "https://{OLX}.{TLD}"
api_search = "{SITE}/api/v1/offers"
api_meta = "{SITE}/m"
api_cities = "{SITE}/c"
"#,
        )
        .unwrap();
        let r = Registry::load(Some(dir.path())).unwrap();
        let p = r.require("olx.com.br").unwrap();
        assert_eq!(p.tld(), "com.br");
        assert_eq!(p.endpoint(&p.api_search, None).unwrap(), "https://olx.com.br/api/v1/offers");
        assert_eq!(r.domains().len(), 10);
        assert!(r.get("olx.xx").is_none());
    }
}
