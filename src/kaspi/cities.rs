//! Kaspi Shop cities: the city picker of kaspi.kz/shop offers a fixed list; `data-city-id` of an entry is the `c=` parameter
//! of the catalogue request (Astana `710000000`, Almaty `750000000`). The list is bundled (`assets/kaspi_cities.txt`,
//! lines `id|name`), so city search works offline and needs no extra request to the site.
use crate::olx::City;

const LIST: &str = include_str!("../../assets/kaspi_cities.txt");

fn key(s: &str) -> String {
    crate::text::fold(s).replace('\u{451}', "\u{435}") // ё → е
}

/// Every city of the picker.
pub fn all() -> Vec<City> {
    LIST.lines()
        .filter_map(|l| {
            let (id, name) = l.split_once('|')?;
            Some(City { id: id.trim().parse().ok()?, name: name.trim().to_string(), region_id: None, region: None, lat: None, lon: None, municipality: None })
        })
        .collect()
}

/// Cities whose name contains `text` (case and «ё» insensitive); names that start with it come first. At most 30.
pub fn search(text: &str) -> Vec<City> {
    let t = key(text.trim());
    if t.is_empty() {
        return vec![];
    }
    let mut hits: Vec<(bool, City)> = all().into_iter().filter_map(|c| {
        let k = key(&c.name);
        k.contains(&t).then(|| (k.starts_with(&t), c))
    }).collect();
    hits.sort_by_key(|(starts, _)| !*starts); // stable: the list is alphabetical
    hits.into_iter().map(|(_, c)| c).take(30).collect()
}

/// Cities and regions of Kaspi Объявления: lines `id|address part|key in the page state|name|region`, taken from the site's own
/// picker. The numbers are ours (the site has none) and must stay as they are: saved searches refer to them.
const CLASSIFIEDS: &str = include_str!("../../assets/kaspi_obyavleniya_cities.txt");

pub struct Place {
    pub id: i64,
    /// First part of the address: `/almaty/…`.
    pub slug: &'static str,
    /// What the page reports as the applied region: `kz/alm/almaty`.
    pub key: &'static str,
    pub name: &'static str,
    /// Empty for a whole region.
    pub region: &'static str,
}

fn classifieds() -> impl Iterator<Item = Place> {
    CLASSIFIEDS.lines().filter_map(|l| {
        let mut p = l.split('|');
        Some(Place { id: p.next()?.parse().ok()?, slug: p.next()?, key: p.next()?, name: p.next()?, region: p.next()? })
    })
}

pub fn classifieds_by_id(id: i64) -> Option<Place> {
    classifieds().find(|p| p.id == id)
}

/// Like [`search`] for Kaspi Объявления; whole regions are offered too. Exact names come first.
pub fn classifieds_search(text: &str) -> Vec<City> {
    let t = key(text.trim());
    if t.is_empty() {
        return vec![];
    }
    let mut hits: Vec<(u8, Place)> = classifieds().filter_map(|p| {
        let k = key(p.name);
        k.contains(&t).then(|| (if k == t { 0 } else if k.starts_with(&t) { 1 } else { 2 }, p))
    }).collect();
    hits.sort_by_key(|h| h.0);
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    hits.into_iter().take(30).map(|(_, p)| City { id: p.id, name: p.name.to_string(), region_id: None, region: some(p.region), lat: None, lon: None, municipality: None }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifieds_places_are_complete_unique_and_fit_into_an_address() {
        let all: Vec<Place> = classifieds().collect();
        assert_eq!(all.len(), 433);
        let ids: std::collections::HashSet<i64> = all.iter().map(|p| p.id).collect();
        let slugs: std::collections::HashSet<&str> = all.iter().map(|p| p.slug).collect();
        assert_eq!((ids.len(), slugs.len()), (433, 433));
        assert!(all.iter().all(|p| crate::kaspi::classifieds::safe_path(&format!("/{}/", p.slug)) && p.key.ends_with(p.slug)));
        let a = classifieds_by_id(classifieds_search("АЛМАТЫ")[0].id).unwrap();
        assert_eq!((a.slug, a.key), ("almaty", "kz/alm/almaty"));
        assert!(classifieds_search("Алматинская область")[0].region.is_none() && classifieds_search("").is_empty());
    }

    #[test]
    fn the_bundled_list_is_complete_and_ids_are_unique() {
        let all = all();
        assert!(all.len() > 300, "{}", all.len());
        let ids: std::collections::HashSet<i64> = all.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), all.len());
        assert!(all.iter().all(|c| (100_000_000..1_000_000_000).contains(&c.id) && !c.name.is_empty()));
    }

    #[test]
    fn search_finds_big_cities_ignoring_case_and_yo() {
        assert_eq!(search("алматы").iter().map(|c| c.id).collect::<Vec<_>>(), [750000000]);
        assert_eq!(search("АСТАНА")[0].id, 710000000);
        assert_eq!(search("молодежный")[0].name, "Молодёжный");
        let aksu = search("акс");
        assert!(aksu.len() >= 5 && aksu.iter().take_while(|c| key(&c.name).starts_with("акс")).count() >= 5, "prefix matches come first");
        assert!(search("").is_empty() && search("zzz").is_empty());
    }
}
