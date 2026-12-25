//! Bulk actions on the selected listings, shared by the GUI (multi-select column and
//! the bulk bar) and exercised in tests. Everything here works off listing keys
//! (`"{domain}:{id}"`), the same identifiers the QML tables hand around.
use crate::store::{Row, Store};
use crate::{listings, telegram};
use anyhow::{bail, Result};

/// Outcome of a bulk operation: how many listings were affected and which ones failed.
#[derive(Debug, Default)]
pub struct Report {
    pub done: usize,
    pub failed: Vec<(String, String)>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.failed.is_empty() && self.done > 0
    }

    /// Human summary used for the GUI status line.
    pub fn summary(&self) -> String {
        if self.failed.is_empty() {
            crate::i18n::t_fmt("bulk.done", &[&self.done.to_string()])
        } else if self.done == 0 {
            crate::i18n::t_fmt("bulk.none", &[&self.failed.len().to_string()])
        } else {
            crate::i18n::t_fmt(
                "bulk.partial",
                &[&self.done.to_string(), &self.failed.len().to_string()],
            )
        }
    }

    /// Detail lines for the failing keys, for a tooltip or the log.
    pub fn failures_text(&self) -> String {
        self.failed
            .iter()
            .map(|(k, e)| format!("{k}: {e}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Split keys into `(domain, id)` pairs, reporting unparseable ones.
pub fn split_keys(keys: &[String]) -> (Vec<(String, i64)>, Vec<(String, String)>) {
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    for k in keys {
        match k.split_once(':') {
            Some((d, id)) if !d.is_empty() => match id.parse() {
                Ok(n) => ok.push((d.to_string(), n)),
                Err(_) => bad.push((k.clone(), "identificador no vàlid".into())),
            },
            _ => bad.push((k.clone(), "clau no vàlida".into())),
        }
    }
    (ok, bad)
}

/// Mark listings as favourite / unfavourite.
pub fn set_favorite(store: &Store, keys: &[String], on: bool) -> Result<Report> {
    let (ok, bad) = split_keys(keys);
    let mut rep = Report {
        done: 0,
        failed: bad,
    };
    for (domain, id) in ok {
        match store.set_favorite(&domain, id, on) {
            Ok(()) => rep.done += 1,
            Err(e) => rep.failed.push((format!("{domain}:{id}"), e.to_string())),
        }
    }
    Ok(rep)
}

/// Set the workflow status (`none`/`watch`/`passed`/`sold`).
pub fn set_status(store: &Store, keys: &[String], status: &str) -> Result<Report> {
    if !["none", "watch", "passed", "sold"].contains(&status) {
        bail!("estat desconegut: {status}");
    }
    let (ok, bad) = split_keys(keys);
    let mut rep = Report {
        done: 0,
        failed: bad,
    };
    for (domain, id) in ok {
        match store.set_status(&domain, id, status) {
            Ok(()) => rep.done += 1,
            Err(e) => rep.failed.push((format!("{domain}:{id}"), e.to_string())),
        }
    }
    Ok(rep)
}

/// Soft-delete (hide) listings: they leave searches and the list, history stays.
pub fn delete(store: &Store, keys: &[String]) -> Result<Report> {
    let (ok, bad) = split_keys(keys);
    let mut rep = Report {
        done: 0,
        failed: bad,
    };
    for (domain, id) in ok {
        match store.set_hidden(&domain, id, true) {
            Ok(()) => rep.done += 1,
            Err(e) => rep.failed.push((format!("{domain}:{id}"), e.to_string())),
        }
    }
    Ok(rep)
}

/// Compact Telegram message for one listing: title, price, city, state and a link.
pub fn message_for(r: &Row) -> String {
    let price = listings::fmt_price(r.price, r.currency.as_deref());
    let city = r
        .city
        .as_deref()
        .filter(|c| !c.is_empty())
        .map(|c| format!(" · {}", telegram::escape_html(c)))
        .unwrap_or_default();
    let state = if r.state.is_empty() {
        String::new()
    } else {
        format!(" · {}", telegram::escape_html(&r.state))
    };
    format!(
        "<b>{}</b>\n{}{}{}<a href=\"{}\">OLX</a>",
        telegram::escape_html(&r.title),
        telegram::escape_html(&price),
        city,
        state,
        r.url
    )
}