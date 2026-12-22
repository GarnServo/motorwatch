use super::*;
use std::collections::HashSet;

// A make/model-only car search or a make-only motorcycle search covers its
// market. All other searches can lose a listing after a seller edits it.
pub(super) fn filtered(f: &Filter, model: &str) -> bool {
    f.options != SearchOptions::default()
        || f.year_min.is_some()
        || f.year_max.is_some()
        || f.min_price.is_some()
        || f.max_price.is_some()
        || f.region_id.is_some()
        || f.district_id.is_some()
        || f.classifieds.is_some()
        || f.max_kms.is_some()
        || f.engine_size_min.is_some()
        || f.engine_size_max.is_some()
        || (f.motorcycle()
            && (!model.is_empty()
                || f.lams_approved == Some(true)
                || f.category.as_deref().is_some_and(|style| !style.is_empty())))
}

pub(super) fn init(c: &mut Connection) -> Result<()> {
    let tx = c.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS search_definitions(
        id INTEGER PRIMARY KEY,url TEXT NOT NULL UNIQUE);
        CREATE TABLE IF NOT EXISTS search_memberships(
        search_id INTEGER NOT NULL, listing_id TEXT NOT NULL,
        PRIMARY KEY(search_id,listing_id)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS closure_checks(
        listing_id TEXT PRIMARY KEY, checked_at INTEGER NOT NULL) WITHOUT ROWID;",
    )?;
    if tx.table_exists(None, "bike_results")? {
        tx.execute_batch("INSERT OR IGNORE INTO search_definitions(url) SELECT DISTINCT search FROM bike_results;
            INSERT OR IGNORE INTO search_memberships
            SELECT d.id,b.listing_id FROM bike_results b JOIN search_definitions d ON b.search=d.url;
            DROP TABLE bike_results;")?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn record(c: &Connection, sources: &[(Filter, HashSet<String>, String)]) -> Result<()> {
    let mut define = c.prepare("INSERT OR IGNORE INTO search_definitions(url) VALUES(?)")?;
    let mut find = c.prepare("SELECT id FROM search_definitions WHERE url=?")?;
    let mut add = c.prepare("INSERT OR IGNORE INTO search_memberships VALUES(?,?)")?;
    let mut own = c.prepare("INSERT OR IGNORE INTO watch_vehicles VALUES(?,?)")?;
    for (f, ids, model) in sources {
        for id in ids {
            own.execute([f.key(), id])?;
        }
        if !filtered(f, model) || ids.is_empty() {
            continue;
        }
        let query = search(f, model, 1)?;
        define.execute([&query])?;
        let key: i64 = find.query_row([query], |r| r.get(0))?;
        for id in ids {
            add.execute(params![key, id])?;
        }
    }
    Ok(())
}

// What the exact searches of this watch returned. Only filtered ones are noted.
pub(super) fn members(c: &Connection, f: &Filter) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    if c.table_exists(None, "search_memberships")? {
        let mut st = c.prepare_cached(
            "SELECT m.listing_id FROM search_definitions d
             JOIN search_memberships m ON m.search_id=d.id WHERE d.url=?",
        )?;
        for model in f.models()? {
            for id in st.query_map([search(f, model, 1)?], |r| r.get(0))? {
                ids.insert(id?);
            }
        }
    }
    Ok(ids)
}

// The vehicles this watch must have found before they were noted per watch.
pub fn earlier(c: &Connection, f: &Filter) -> Result<HashSet<String>> {
    if f.models()?.iter().any(|model| filtered(f, model)) {
        return members(c, f);
    }
    let mut st = c.prepare(
        "SELECT listing_id,canonical_make,canonical_model FROM listings
         WHERE vehicle_type=? AND canonical_make IS NOT NULL AND canonical_model IS NOT NULL",
    )?;
    let mut rows = st.query([f.vehicle_type.as_str()])?;
    let mut ids = HashSet::new();
    while let Some(row) = rows.next()? {
        if f.covers(row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?) {
            ids.insert(row.get(0)?);
        }
    }
    Ok(ids)
}

// Keyed by listing ID. Keep the previous sighting for an optimistic check
// inside the write transaction, since network checks must not hold its lock.
pub(super) type Checks = HashMap<String, (Option<String>, bool)>;

pub(super) fn check_missing(
    c: &Connection,
    cars: &HashMap<String, V>,
    scopes: &[(Filter, String)],
    mut verify: impl FnMut(&str, &str) -> Result<bool>,
) -> Result<Checks> {
    const LIMIT: usize = 8;
    let mut due = HashMap::new();
    let mut prior=c.prepare("SELECT l.listing_id,l.url,l.last_seen,coalesce(t.checked_at,0)
        FROM search_definitions d JOIN search_memberships m ON m.search_id=d.id
        JOIN listings l ON l.listing_id=m.listing_id LEFT JOIN closure_checks t ON t.listing_id=l.listing_id
        WHERE d.url=? AND l.expired_at IS NULL AND (t.checked_at IS NULL OR t.checked_at<=unixepoch()-86400)")?;
    for (f, model) in scopes {
        if !filtered(f, model) {
            continue;
        }
        let mut rows = prior.query([search(f, model, 1)?])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if cars.contains_key(&id) {
                continue;
            }
            if let Some(url) = row.get::<_, Option<String>>(1)?.filter(|s| vehicle_link(s)) {
                due.insert(
                    id,
                    (row.get::<_, i64>(3)?, url, row.get::<_, Option<String>>(2)?),
                );
            }
        }
    }
    let mut due: Vec<_> = due.into_iter().collect();
    due.sort_unstable_by_key(|(_, v)| v.0);
    let mut checks = Checks::new();
    for (id, (_, url, last_seen)) in due.into_iter().take(LIMIT) {
        let closed = verify(&id, &url).unwrap_or(false);
        checks.insert(id, (last_seen, closed));
    }
    Ok(checks)
}

impl Browser {
    pub(super) fn confirmed_closed(&self, id: &str, url: &str) -> Result<bool> {
        self.navigate_detail(url)?;
        // The message for a withdrawn listing appears after a redirect and
        // then fades. Watch for it, and accept only two matching readings.
        let mut previous = V::Null;
        let mut open = 0;
        for _ in 0..12 {
            thread::sleep(Duration::from_millis(500));
            let status = self.post(
                &format!("{}/execute/sync", self.session),
                json!({"script":include_str!("../closed.js"),"args":[id]}),
            )?;
            if status == "closed" && previous == "closed" {
                return Ok(true);
            }
            open = if status == "open" { open + 1 } else { 0 };
            if open == 4 {
                break;
            }
            previous = status;
        }
        Ok(false)
    }
}
