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
    for (f, ids, model) in sources {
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
        // Require stable, affirmative status on the same listing. Never infer
        // closure from missing markup, redirects, errors or seller prose.
        let script = r#"if(document.readyState!=='complete'||location.hostname!=='www.trademe.co.nz'||
            location.pathname.split('/listing/')[1]?.split('/')[0]!==arguments[0])return false;
            return [...document.querySelectorAll('h1,h2,h3,[role="alert"],tm-alert,.tm-listing-closed')]
             .some(e=>/^(?:this )?(?:listing|auction) (?:has |is )?(?:closed|expired|ended|withdrawn)\b|^this (?:vehicle|item) has been sold\b/i.test(e.innerText.trim()))"#;
        for _ in 0..2 {
            thread::sleep(Duration::from_millis(650));
            if self.post(
                &format!("{}/execute/sync", self.session),
                json!({"script":script,"args":[id]}),
            )? != true
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
