//! Storage of finished comparisons: every report is one `comparisons` row plus its numbered listings and is
//! never changed; the newest row of a set is the current report, the older ones are its history.
use crate::store::Store;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

/// One listing of a report, as it was when the report was made.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Item {
    /// Number of the listing in the report text, from 1.
    pub position: i64,
    /// `domain:listing_id`.
    pub key: String,
    pub title: String,
    pub url: String,
    pub price: Option<f64>,
    pub currency: Option<String>,
}

/// A stored report. `id` and `items[].position` are assigned as given by [`Store::comparison_save`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comparison {
    pub id: i64,
    pub set_key: String,
    pub created_at: String,
    pub lang: String,
    pub provider: String,
    pub model: String,
    pub data_hash: String,
    pub source: String,
    pub result: String,
    /// Ordered by `position`.
    pub items: Vec<Item>,
}

/// A line of the saved comparisons list.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    /// Ids travel to QML as strings.
    pub id: String,
    pub created_at: String,
    pub model: String,
    pub provider: String,
    /// Reports stored for the same set of listings.
    pub versions: i64,
    /// The newest report of its set.
    pub current: bool,
    pub keys: Vec<String>,
    pub titles: Vec<String>,
}

const COLS: &str = "id,set_key,created_at,lang,provider,model,data_hash,source,result";

fn row_comparison(r: &rusqlite::Row) -> rusqlite::Result<Comparison> {
    Ok(Comparison {
        id: r.get(0)?,
        set_key: r.get(1)?,
        created_at: r.get(2)?,
        lang: r.get(3)?,
        provider: r.get(4)?,
        model: r.get(5)?,
        data_hash: r.get(6)?,
        source: r.get(7)?,
        result: r.get(8)?,
        items: vec![],
    })
}

fn items(c: &Connection, id: i64) -> rusqlite::Result<Vec<Item>> {
    let mut s = c.prepare("SELECT position,domain,listing_id,title,url,price,currency FROM comparison_items WHERE comparison_id=?1 ORDER BY position")?;
    s.query_map([id], |r| {
        Ok(Item {
            position: r.get(0)?,
            key: format!("{}:{}", r.get::<_, String>(1)?, r.get::<_, i64>(2)?),
            title: r.get(3)?,
            url: r.get(4)?,
            price: r.get(5)?,
            currency: r.get(6)?,
        })
    })?
    .collect()
}

impl Store {
    /// Store a report and its listings in one transaction; returns the new id (`c.id` is ignored).
    pub fn comparison_save(&self, c: &Comparison) -> Result<i64> {
        let mut conn = self.c();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO comparisons(set_key,created_at,lang,provider,model,data_hash,source,result) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![c.set_key, c.created_at, c.lang, c.provider, c.model, c.data_hash, c.source, c.result],
        )?;
        let id = tx.last_insert_rowid();
        for i in &c.items {
            let (domain, listing_id) = crate::bulk::parse_key(&i.key)?;
            tx.execute(
                "INSERT INTO comparison_items(comparison_id,position,domain,listing_id,title,url,price,currency) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![id, i.position, domain, listing_id, i.title, i.url, i.price, i.currency],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn comparison_get(&self, id: i64) -> Result<Option<Comparison>> {
        let c = self.c();
        let found = c.query_row(&format!("SELECT {COLS} FROM comparisons WHERE id=?1"), [id], row_comparison).optional()?;
        let Some(mut found) = found else { return Ok(None) };
        found.items = items(&c, found.id)?;
        Ok(Some(found))
    }

    /// The report to show for a set: the newest one in `lang`, else the newest one in any language.
    pub fn comparison_latest(&self, set_key: &str, lang: &str) -> Result<Option<Comparison>> {
        let c = self.c();
        let found = c
            .query_row(&format!("SELECT {COLS} FROM comparisons WHERE set_key=?1 ORDER BY (lang=?2) DESC, id DESC LIMIT 1"), [set_key, lang], row_comparison)
            .optional()?;
        let Some(mut found) = found else { return Ok(None) };
        found.items = items(&c, found.id)?;
        Ok(Some(found))
    }

    /// How many reports are stored for a set.
    pub fn comparison_versions(&self, set_key: &str) -> Result<i64> {
        Ok(self.c().query_row("SELECT COUNT(*) FROM comparisons WHERE set_key=?1", [set_key], |r| r.get(0))?)
    }

    /// Stored reports, newest first.
    pub fn comparisons_list(&self, limit: i64) -> Result<Vec<Summary>> {
        let c = self.c();
        let mut s = c.prepare(
            "SELECT c.id,c.created_at,c.model,c.provider,
                (SELECT COUNT(*) FROM comparisons x WHERE x.set_key=c.set_key),
                c.id=(SELECT MAX(x.id) FROM comparisons x WHERE x.set_key=c.set_key)
             FROM comparisons c ORDER BY c.id DESC LIMIT ?1",
        )?;
        let found: Vec<(i64, Summary)> = s
            .query_map([limit], |r| {
                let id: i64 = r.get(0)?;
                let s = Summary { id: id.to_string(), created_at: r.get(1)?, model: r.get(2)?, provider: r.get(3)?, versions: r.get(4)?, current: r.get(5)?, keys: vec![], titles: vec![] };
                Ok((id, s))
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = vec![];
        for (id, mut sum) in found {
            for i in items(&c, id)? {
                sum.keys.push(i.key);
                sum.titles.push(i.title);
            }
            out.push(sum);
        }
        Ok(out)
    }

    /// Remove one report (its listings go with it); `false` when there was none.
    pub fn comparison_delete(&self, id: i64) -> Result<bool> {
        Ok(self.c().execute("DELETE FROM comparisons WHERE id=?1", [id])? > 0)
    }
}
