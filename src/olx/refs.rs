//! Reference data per marketplace: cities/regions (geo-encoder autocomplete) and the category
//! tree (derived from search facets, because `/api/v1/categories` is closed to non-partners).
//! All ids are only valid inside the domain they were fetched from.
use super::OlxClient;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct City {
    pub id: i64,
    pub name: String,
    pub region_id: Option<i64>,
    pub region: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// Municipality/district — tells apart villages that share a name.
    pub municipality: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Category {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub path: String,
    pub depth: i64,
}

#[derive(Debug, Deserialize, Clone)]
pub struct FacetItem {
    pub id: i64,
    pub label: String,
    #[serde(default)]
    pub url: String,
}

const FACET_LIMIT: usize = 100;
/// Largest value the API accepts for `category_id_2` (200 is rejected, 199 works).
const LEVEL2_LIMIT: usize = 199;

pub fn parse_cities(body: &str) -> Result<Vec<City>> {
    let v: serde_json::Value = serde_json::from_str(body)?;
    Ok(v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    Some(City {
                        id: i["city"]["id"].as_i64()?,
                        name: i["city"]["name"].as_str()?.to_string(),
                        region_id: i["region"]["id"].as_i64(),
                        region: i["region"]["name"].as_str().map(String::from),
                        lat: i["city"]["lat"].as_f64(),
                        lon: i["city"]["lon"].as_f64(),
                        municipality: i["municipality"]["name"].as_str().map(String::from),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Items of one facet field from a `/offers/metadata/search/` response.
pub fn parse_facet(body: &str, field: &str) -> Result<Vec<FacetItem>> {
    let v: serde_json::Value = serde_json::from_str(body)?;
    let Some(items) = v["data"]["facets"].get(field) else { bail!("{}", crate::i18n::trf("в ответе OLX нет данных «{0}»", &[&field])) };
    Ok(serde_json::from_value(items.clone())?)
}

fn segments(url: &str) -> usize {
    url.trim_matches('/').split('/').filter(|s| !s.is_empty()).count()
}
/// Path without the trailing `/q-...` search suffix.
fn clean_path(url: &str) -> String {
    let p = url.split('?').next().unwrap_or("").trim_end_matches('/');
    match p.find("/q-") {
        Some(i) => p[..i].to_string(),
        None => p.to_string(),
    }
}

/// Build the tree: a category's parent is the item with the longest proper path prefix.
pub fn build_tree(items: &[FacetItem]) -> Vec<Category> {
    let by_path: BTreeMap<String, i64> = items.iter().map(|i| (clean_path(&i.url), i.id)).collect();
    let mut out: Vec<Category> = vec![];
    let mut seen = HashSet::new();
    for it in items {
        if !seen.insert(it.id) {
            continue;
        }
        let path = clean_path(&it.url);
        let mut parent = None;
        let mut cut = path.clone();
        while let Some(i) = cut.rfind('/') {
            cut.truncate(i);
            if let Some(id) = by_path.get(&cut) {
                parent = Some(*id);
                break;
            }
        }
        out.push(Category { id: it.id, parent_id: parent, name: it.label.clone(), depth: segments(&path) as i64, path });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

impl OlxClient {
    pub async fn search_cities(&self, domain: &str, name: &str) -> Result<Vec<City>> {
        if self.kind_of(domain) != super::profile::SourceKind::Olx {
            // the Kaspi sources have fixed city lists (bundled), each with its own ids
            return Ok(if self.kind_of(domain) == super::profile::SourceKind::KaspiShop { crate::kaspi::cities::search(name) } else { crate::kaspi::cities::classifieds_search(name) });
        }
        let url = self.endpoint(domain, |p| &p.api_cities)?;
        let resp = self.http.get(&url).query(&[("query", name)]).send().await.map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("поиск города: {0}", &[&crate::errors::net_message(e)])))?;
        if !resp.status().is_success() {
            bail!("{}", crate::errors::http_message(&crate::i18n::tr("Поиск города"), resp.status(), ""));
        }
        let body = resp.text().await.map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("поиск города: {0}", &[&crate::errors::net_message(e)])))?;
        parse_cities(&body)
    }

    /// Best match: exact (case-insensitive) city name, else first result.
    pub async fn lookup_city(&self, domain: &str, name: &str) -> Result<Option<City>> {
        let items = self.search_cities(domain, name).await?;
        let lower = name.to_lowercase();
        Ok(items.iter().find(|c| c.name.to_lowercase() == lower).or_else(|| items.first()).cloned())
    }

    async fn facet(&self, domain: &str, category: Option<i64>, field: &str, limit: usize) -> Result<Vec<FacetItem>> {
        let url = self.endpoint(domain, |p| &p.api_meta)?;
        let facets = serde_json::json!([{"field": field, "fetchLabel": true, "fetchUrl": true, "limit": limit}]).to_string();
        let mut q = vec![("facets".to_string(), facets)];
        if let Some(c) = category {
            q.push(("category_id".into(), c.to_string()));
        }
        let resp = self.http.get(&url).query(&q).send().await.map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("категории: {0}", &[&crate::errors::net_message(e)])))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("категории: {0}", &[&crate::errors::net_message(e)])))?;
        if !status.is_success() {
            bail!("{}", crate::errors::http_message(&crate::i18n::tr("Категории OLX"), status, &body));
        }
        parse_facet(&body, field)
    }

    /// Category tree of a Kaspi source; `None` for OLX markets (they use the facet crawl below).
    async fn non_olx_categories(&self, domain: &str) -> Option<Result<Vec<Category>>> {
        match self.kind_of(domain) {
            super::profile::SourceKind::Olx => None,
            super::profile::SourceKind::KaspiShop => Some(Ok(crate::kaspi::shop::categories())),
            super::profile::SourceKind::KaspiClassifieds => Some(self.classifieds_categories(domain).await),
        }
    }

    /// The marketplace's catalogue of filters (public, one request, ~1 MB).
    pub async fn fetch_filter_catalog(&self, domain: &str) -> Result<Vec<super::attrs::FilterDef>> {
        if self.kind_of(domain) != super::profile::SourceKind::Olx {
            return Ok(vec![]); // category attributes come from the OLX filter catalogue only
        }
        let url = self.endpoint_with(domain, |p, base| p.filters_endpoint(base))?;
        let resp = self.http.get(&url).send().await.map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("категории: {0}", &[&crate::errors::net_message(e)])))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("категории: {0}", &[&crate::errors::net_message(e)])))?;
        if !status.is_success() {
            bail!("{}", crate::errors::http_message(&crate::i18n::tr("Справочник фильтров OLX"), status, &body));
        }
        super::attrs::parse_catalog(&body)
    }

    /// Top-level categories only (one request).
    pub async fn root_categories(&self, domain: &str) -> Result<Vec<Category>> {
        if let Some(r) = self.non_olx_categories(domain).await {
            return r.map(|v| v.into_iter().filter(|c| c.depth == 1).collect());
        }
        Ok(build_tree(&self.facet(domain, None, "category_id_1", FACET_LIMIT).await?))
    }

    /// Levels 1 and 2 in two requests (OLX only exposes `category_id_1` / `category_id_2` facets,
    /// capped at 199 / 100 items). Deeper levels come from `fetch_subtree` on demand.
    pub async fn fetch_categories(&self, domain: &str) -> Result<Vec<Category>> {
        if let Some(r) = self.non_olx_categories(domain).await {
            return r;
        }
        let roots = self.facet(domain, None, "category_id_1", FACET_LIMIT).await?;
        if roots.is_empty() {
            bail!("{}", crate::i18n::trf("{0}: категории не получены", &[&domain]));
        }
        tokio::time::sleep(self.ref_delay).await;
        let level2 = self.facet(domain, None, "category_id_2", LEVEL2_LIMIT).await?;
        let mut all: BTreeMap<i64, FacetItem> = roots.iter().map(|r| (r.id, r.clone())).collect();
        for it in &level2 {
            all.entry(it.id).or_insert_with(|| it.clone());
        }
        // level 2 hit its cap: fill the gaps root by root (one request each, no recursion)
        if level2.len() >= LEVEL2_LIMIT {
            for r in &roots {
                tokio::time::sleep(self.ref_delay).await;
                for it in self.facet(domain, Some(r.id), "category_without_exclusions", FACET_LIMIT).await? {
                    if segments(&it.url) <= 2 {
                        all.entry(it.id).or_insert(it);
                    }
                }
            }
        }
        Ok(build_tree(&all.into_values().collect::<Vec<_>>()))
    }

    /// One category with its descendants (at most 100, most populated first).
    pub async fn fetch_subtree(&self, domain: &str, id: i64) -> Result<Vec<Category>> {
        if self.kind_of(domain) != super::profile::SourceKind::Olx {
            let _ = id;
            return Ok(vec![]); // the Kaspi trees are complete after one request
        }
        let items = self.facet(domain, Some(id), "category_without_exclusions", FACET_LIMIT).await?;
        Ok(items.iter().map(|i| Category { id: i.id, parent_id: None, name: i.label.clone(), path: clean_path(&i.url), depth: segments(&i.url) as i64 }).collect())
    }
}

/// Union of the cached tree and freshly fetched nodes, parents recomputed from paths.
pub fn merge_tree(existing: Vec<Category>, fetched: Vec<Category>) -> Vec<Category> {
    let items: Vec<FacetItem> = existing.into_iter().chain(fetched).map(|c| FacetItem { id: c.id, label: c.name, url: c.path }).collect();
    build_tree(&items)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(n: &str) -> String {
        std::fs::read_to_string(format!("{}/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn parses_real_kz_category_fixtures() {
        let root = parse_facet(&fx("olx.kz.categories.root.json"), "category_id_1").unwrap();
        assert_eq!(root.len(), 13);
        let sub = parse_facet(&fx("olx.kz.categories.37.json"), "category_without_exclusions").unwrap();
        let mut items = root.clone();
        items.extend(sub);
        let tree = build_tree(&items);
        let el = tree.iter().find(|c| c.id == 37).unwrap();
        assert_eq!((el.parent_id, el.depth), (None, 1));
        let phones = tree.iter().find(|c| c.id == 44).unwrap();
        assert_eq!(phones.parent_id, Some(37));
        let smart = tree.iter().find(|c| c.id == 85).unwrap();
        assert_eq!((smart.parent_id, smart.depth), (Some(44), 3));
    }

    #[test]
    fn parses_real_city_fixture_shape() {
        let body = r#"{"data":[{"city":{"id":8959,"name":"Kraków","lat":50.07,"lon":19.93},"region":{"id":4,"name":"Małopolskie"}}]}"#;
        let c = parse_cities(body).unwrap();
        assert_eq!((c[0].id, c[0].region_id), (8959, Some(4)));
    }

    #[test]
    fn same_named_villages_keep_distinct_ids_and_municipality() {
        let body = r#"{"data":[
          {"city":{"id":1245,"name":"Алмалы"},"municipality":{"name":"Алакольский район"},"region":{"id":1,"name":"Алматинская область"}},
          {"city":{"id":1671,"name":"Алмалы"},"municipality":{"name":"Райымбекский район"},"region":{"id":1,"name":"Алматинская область"}}]}"#;
        let c = parse_cities(body).unwrap();
        assert_eq!(c.len(), 2);
        assert_ne!(c[0].id, c[1].id);
        assert_eq!(c[1].municipality.as_deref(), Some("Райымбекский район"));
    }

    #[tokio::test]
    async fn loads_two_levels_then_expands_on_demand_against_mock() {
        use wiremock::{matchers::{path, query_param_contains}, Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let facet = |field: &str, items: serde_json::Value| ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": {"facets": {field: items}}}));
        let m = || Mock::given(path("/api/v1/offers/metadata/search/"));
        m().and(query_param_contains("facets", "category_id_1")).respond_with(facet("category_id_1", serde_json::json!([{"id":1,"label":"Root","url":"/root"}]))).mount(&srv).await;
        m().and(query_param_contains("facets", "category_id_2")).respond_with(facet("category_id_2", serde_json::json!([{"id":2,"label":"Child","url":"/root/child"}]))).mount(&srv).await;
        m().and(query_param_contains("facets", "category_without_exclusions")).and(query_param_contains("category_id", "2"))
            .respond_with(facet("category_without_exclusions", serde_json::json!([{"id":2,"label":"Child","url":"/root/child"},{"id":3,"label":"Grandchild","url":"/root/child/gc"}]))).mount(&srv).await;
        let mut c = OlxClient::new(None, Some(srv.uri())).unwrap();
        c.ref_delay = std::time::Duration::ZERO;
        let tree = c.fetch_categories("olx.kz").await.unwrap();
        assert_eq!(tree.len(), 2);
        assert_eq!(tree.iter().find(|x| x.id == 2).unwrap().parent_id, Some(1));
        let sub = c.fetch_subtree("olx.kz", 2).await.unwrap();
        let merged = merge_tree(tree, sub);
        let gc = merged.iter().find(|x| x.id == 3).expect("grandchild merged");
        assert_eq!((gc.parent_id, gc.depth), (Some(2), 3));
        assert_eq!(merged.iter().filter(|x| x.id == 2).count(), 1, "no duplicates after merge");
    }
}
