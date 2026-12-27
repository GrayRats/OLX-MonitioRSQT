//! Bulk actions on listings picked in the table. Every action takes listing keys
//! (`domain:listing_id`, the identity the table hands out) and returns a [`Report`]: one bad key never
//! aborts the rest, and the caller gets exactly which listings failed and why.
use crate::listings::Row;
use crate::store::Store;
use anyhow::{Result, anyhow};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    pub ok: Vec<String>,
    pub failed: Vec<(String, String)>,
}

impl Report {
    pub fn total(&self) -> usize {
        self.ok.len() + self.failed.len()
    }
    pub fn is_clean(&self) -> bool {
        self.failed.is_empty()
    }
    /// One-line summary for the status bar.
    pub fn summary(&self) -> String {
        use crate::i18n::trf;
        match (self.ok.len(), self.failed.len()) {
            (0, 0) => crate::i18n::tr("Ничего не выбрано"),
            (n, 0) => trf("Готово: {0}", &[&n]),
            (0, f) => trf("Не удалось: {0}", &[&f]),
            (n, f) => trf("Выполнено: {0}, с ошибками: {1}", &[&n, &f]),
        }
    }
    /// Multi-line detail of the failures (shown in the result dialog).
    pub fn details(&self) -> String {
        self.failed.iter().map(|(k, e)| format!("{k}: {e}")).collect::<Vec<_>>().join("\n")
    }
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": self.ok.len(), "ok_keys": self.ok, "failed": self.failed.len(), "summary": self.summary(), "details": self.details(),
            "failures": self.failed.iter().map(|(k, e)| serde_json::json!({"key": k, "error": e})).collect::<Vec<_>>(),
        })
    }
    pub fn push(&mut self, key: &str, r: Result<()>) {
        match r {
            Ok(()) => self.ok.push(key.to_string()),
            Err(e) => self.failed.push((key.to_string(), format!("{e:#}"))),
        }
    }
}

/// `olx.pl:123` → `("olx.pl", 123)`. Domains contain dots, never colons, so the last colon splits.
pub fn parse_key(key: &str) -> Result<(&str, i64)> {
    let (d, id) = key.rsplit_once(':').ok_or_else(|| anyhow!("{}", crate::i18n::tr("Некорректный ключ объявления")))?;
    let id = id.parse::<i64>().map_err(|_| anyhow!("{}", crate::i18n::tr("Некорректный ключ объявления")))?;
    anyhow::ensure!(!d.is_empty(), "{}", crate::i18n::tr("Некорректный ключ объявления"));
    Ok((d, id))
}

fn each(keys: &[String], mut f: impl FnMut(&str, i64) -> Result<()>) -> Report {
    let mut rep = Report::default();
    let mut seen = std::collections::HashSet::new();
    for k in keys {
        if !seen.insert(k.as_str()) {
            continue; // the same listing twice is one listing
        }
        rep.push(k, parse_key(k).and_then(|(d, id)| f(d, id)));
    }
    rep
}

pub fn set_favorite(store: &Store, keys: &[String], on: bool) -> Report {
    each(keys, |d, id| {
        anyhow::ensure!(store.listing_row(d, id)?.is_some(), "{}", crate::i18n::tr("Объявление не найдено"));
        store.fav_set(d, id, on)
    })
}

pub fn set_status(store: &Store, keys: &[String], status: &str) -> Report {
    each(keys, |d, id| store.set_status(d, id, status))
}

/// "Delete": excluded listings disappear from lists and searches stop refreshing/alerting them.
pub fn exclude(store: &Store, keys: &[String]) -> Report {
    each(keys, |d, id| store.set_excluded(d, id, true))
}

/// Rows for the keys, in key order, plus a report entry for each key that cannot be resolved.
pub fn rows(store: &Store, keys: &[String]) -> (Vec<Row>, Report) {
    let mut out = vec![];
    let rep = each(keys, |d, id| match store.listing_row(d, id)? {
        Some(r) => {
            out.push(r);
            Ok(())
        }
        None => Err(anyhow!("{}", crate::i18n::tr("Объявление не найдено"))),
    });
    (out, rep)
}

/// Links of the listings, one per line, for "copy links" / "open links".
pub fn urls(store: &Store, keys: &[String]) -> (Vec<String>, Report) {
    let (links, rep) = links(store, keys);
    (links.into_iter().map(|l| l.1).collect(), rep)
}

/// `(key, url)` of the listings that can be opened.
pub fn links(store: &Store, keys: &[String]) -> (Vec<(String, String)>, Report) {
    let (rows, rep) = rows(store, keys);
    (rows.into_iter().filter(|r| r.url.starts_with("http")).map(|r| (r.key(), r.url)).collect(), rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listings::ListingFilter;

    fn store() -> Store {
        crate::listings::test_fixture()
    }

    fn keys(st: &Store) -> Vec<String> {
        st.query_listings(&ListingFilter::default()).unwrap().0.iter().map(Row::key).collect()
    }

    #[test]
    fn keys_parse_and_reject_garbage() {
        assert_eq!(parse_key("olx.pl:12").unwrap(), ("olx.pl", 12));
        for bad in ["", "olx.pl", ":5", "olx.pl:x", "olx.pl:"] {
            assert!(parse_key(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn favorites_status_and_exclusion_are_global_and_partial_errors_are_reported() {
        let st = store();
        let all = keys(&st);
        assert!(all.len() >= 3);
        let mut ask = all[..2].to_vec();
        ask.push("olx.pl:999999".into());
        ask.push("garbage".into());
        ask.push(all[0].clone()); // duplicate

        let r = set_favorite(&st, &ask, true);
        assert_eq!((r.ok.len(), r.failed.len()), (2, 2), "{r:?}");
        assert!(st.query_listings(&ListingFilter { favorites_only: true, ..Default::default() }).unwrap().0.len() == 2);
        let r = set_favorite(&st, &all[..1], false);
        assert!(r.is_clean());
        assert_eq!(st.query_listings(&ListingFilter { favorites_only: true, ..Default::default() }).unwrap().0.len(), 1);

        let r = set_status(&st, &all[..2], "contacted");
        assert!(r.is_clean());
        let (rows, _) = st.query_listings(&ListingFilter { status: Some("contacted".into()), ..Default::default() }).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.status == "contacted"));
        assert!(!set_status(&st, &all[..1], "bogus").is_clean(), "unknown status is refused");
        assert_eq!(set_status(&st, &["olx.pl:999999".into()], "watch").failed.len(), 1, "no row for a missing listing");

        let before = keys(&st).len();
        let r = exclude(&st, &all[..1]);
        assert!(r.is_clean());
        assert_eq!(keys(&st).len(), before - 1);
        assert!(!keys(&st).contains(&all[0]));
        assert_eq!(st.excluded_count().unwrap(), 1);
        assert_eq!(st.restore_excluded().unwrap(), 1);
        assert_eq!(keys(&st).len(), before);
    }

    #[test]
    fn urls_and_summary() {
        let st = store();
        let all = keys(&st);
        let (u, rep) = urls(&st, &all);
        assert_eq!(u.len(), all.len());
        assert!(rep.is_clean());
        assert_eq!(Report::default().summary(), "Ничего не выбрано");
        let mut r = Report::default();
        r.push("a", Ok(()));
        r.push("b", Err(anyhow!("x")));
        assert_eq!(r.summary(), "Выполнено: 1, с ошибками: 1");
        assert_eq!(r.details(), "b: x");
    }
}
