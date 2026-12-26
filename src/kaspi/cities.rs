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

#[cfg(test)]
mod tests {
    use super::*;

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
