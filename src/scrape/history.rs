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
        CREATE TABLE IF NOT EXISTS market_surveys(url TEXT PRIMARY KEY, at INTEGER NOT NULL) WITHOUT ROWID;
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

// Sellers type plates by hand. Words such as "TBA" are not plates, so one
// without a digit proves nothing.
pub(super) fn plate(text: &str) -> Option<String> {
    let plate: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    ((3..=8).contains(&plate.len())
        && plate.chars().all(|c| c.is_ascii_alphanumeric())
        && plate.chars().any(|c| c.is_ascii_digit()))
    .then_some(plate)
}

struct Plated {
    id: String,
    model: String,
    year: Option<i64>,
    km: Option<i64>,
    started: String,
}
impl Plated {
    // Owners move personalised plates between their cars. A seller can also
    // correct the model or the year, and then the mileage must agree.
    fn became(&self, later: &Self) -> bool {
        let driven = self.km.zip(later.km).map(|(a, b)| b - a);
        let model = self.model.eq_ignore_ascii_case(&later.model);
        let year = self.year == later.year;
        self.started < later.started
            && if model && year {
                driven.is_none_or(|km| km >= -1000)
            } else {
                (model || year) && driven.is_some_and(|km| (-1000..=5000).contains(&km))
            }
    }
}

// Link closed listings to the open one with the same plate, however long ago
// they closed. The matcher at closing time sees only the vehicles of that run.
pub(super) fn link_plates(tx: &Connection) -> Result<()> {
    let mut st = tx.prepare(
        "SELECT listing_id,canonical_model,year,kilometres,date_scraped,expired_at IS NULL,
            vehicle_type,canonical_make,json_extract(specs,'$.\"Number plate\"')
         FROM listings WHERE (expired_at IS NULL OR relisted_as IS NULL)
            AND CASE WHEN json_valid(specs) THEN json_type(specs,'$.\"Number plate\"')='text' END
            AND canonical_make<>'' AND canonical_model<>'' AND date_scraped IS NOT NULL
         ORDER BY date_scraped,listing_id",
    )?;
    let mut rows = st.query([])?;
    let mut open = HashMap::<_, Vec<Plated>>::new();
    let mut closed = vec![];
    while let Some(r) = rows.next()? {
        let Some(plate) = plate(r.get_ref(8)?.as_str()?) else {
            continue;
        };
        let make = r.get::<_, String>(7)?.to_ascii_lowercase();
        let key = (r.get::<_, String>(6)?, make, plate);
        let listing = Plated {
            id: r.get(0)?,
            model: r.get(1)?,
            year: r.get(2)?,
            km: r.get(3)?,
            started: r.get(4)?,
        };
        if r.get(5)? {
            open.entry(key).or_default().push(listing);
        } else {
            closed.push((key, listing));
        }
    }
    let mut link = tx.prepare("UPDATE listings SET relisted_as=? WHERE listing_id=?")?;
    let mut inherit =
        tx.prepare("INSERT OR IGNORE INTO sent SELECT filter,?1,price FROM sent WHERE id=?2")?;
    for (key, old) in closed {
        let newest = open
            .get(&key)
            .and_then(|all| all.iter().rfind(|new| old.became(new)));
        if let Some(new) = newest {
            link.execute([&new.id, &old.id])?;
            inherit.execute([&new.id, &old.id])?;
        }
    }
    Ok(())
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

#[test]
fn a_plate_links_the_same_vehicle_and_not_the_next_one_that_wears_it() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    super::super::init(&c)?;
    init(&mut c)?;
    // The closed listing, the open one, and whether they are one vehicle.
    let old = ("ABC123", "mx-5", 2016, Some(60000), "2026-01-01");
    let cases = [
        (("abc 123", "mx-5", 2016, Some(60400), "2026-02-01"), true),
        (("ABC-123", "mx-5", 2016, None, "2026-02-01"), true),
        (("ABC123", "MX-5", 2017, Some(61000), "2026-02-01"), true),
        (("ABC123", "cx-5", 2016, Some(61000), "2026-02-01"), true),
        // Another car that got the plate.
        (("ABC123", "mx-5", 2016, Some(20000), "2026-02-01"), false),
        (("ABC123", "mx-5", 2019, Some(90000), "2026-02-01"), false),
        (("ABC123", "mx-5", 2019, None, "2026-02-01"), false),
        (("ABC123", "cx-5", 2019, Some(60000), "2026-02-01"), false),
        // Another plate, and a listing that is older than the closed one.
        (("ABC124", "mx-5", 2016, Some(60000), "2026-02-01"), false),
        (("ABC123", "mx-5", 2016, Some(60000), "2025-12-01"), false),
    ];
    for (new, same) in cases {
        c.execute_batch("DELETE FROM listings; DELETE FROM sent; INSERT INTO sent VALUES('digest/email','old',9000)")?;
        for (id, (plate, model, year, km, started), expired) in
            [("old", old, Some("2026-01-10")), ("new", new, None)]
        {
            c.execute(
                "INSERT INTO listings(listing_id,make,model,year,kilometres,date_scraped,expired_at,specs)
                 VALUES(?1,'mazda',?2,?3,?4,?5,?6,?7)",
                params![id, model, year, km, started, expired, json!({"Number plate":plate}).to_string()],
            )?;
        }
        link_plates(&c)?;
        let linked: Option<String> = c.query_row(
            "SELECT relisted_as FROM listings WHERE listing_id='old'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(linked.is_some(), same, "{new:?}");
        let told: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sent WHERE id='new' AND price=9000)",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(told, same, "{new:?}");
    }
    assert_eq!(plate("TBA"), None);
    assert_eq!(plate("Not listed 1"), None);
    Ok(())
}
