use anyhow::{Context, Result, ensure};
use chrono::{Local, Timelike};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{env, fs, path::PathBuf, sync::Mutex, thread, time::Duration};
mod activity;
mod alert;
mod browse;
mod deals;
mod discord;
mod email;
mod events;
mod filters;
mod mcp;
mod mcp_access;
mod notify;
mod prices;
mod schedule;
mod scrape;
mod settings;
mod valuation;
mod vehicle;
mod watch;

fn path(name: &str) -> PathBuf {
    PathBuf::from(env::var("DATA_DIR").unwrap_or("data".into())).join(name)
}
type Stamp = Option<(std::time::SystemTime, u64)>;
fn stamp(path: &std::path::Path) -> Result<Stamp> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some((meta.modified()?, meta.len()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
// Reading a bind mount costs several times more than checking a timestamp.
// Take the stamp before the content, so a replacement between them is reread.
fn config(name: &str) -> Result<V> {
    type Documents = std::collections::BTreeMap<PathBuf, (Stamp, V)>;
    static DOCUMENTS: Mutex<Documents> = Mutex::new(Documents::new());
    let path = path(name);
    let current = stamp(&path)?;
    if current.is_none() {
        return Ok(V::Null);
    }
    if let Some((known, value)) = DOCUMENTS.lock().unwrap().get(&path)
        && *known == current
    {
        return Ok(value.clone());
    }
    let value: V = serde_json::from_slice(&fs::read(&path)?).with_context(|| name.to_owned())?;
    DOCUMENTS
        .lock()
        .unwrap()
        .insert(path, (current, value.clone()));
    Ok(value)
}
#[derive(Clone, Copy, Default, Deserialize, serde::Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum VehicleType {
    #[default]
    Car,
    Motorcycle,
}

const BIKE_ROOT: &str = "https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/";

impl VehicleType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Car => "car",
            Self::Motorcycle => "motorcycle",
        }
    }
}

fn vehicle_link(url: &str) -> bool {
    url.starts_with("https://www.trademe.co.nz/a/motors/cars/") || url.starts_with(BIKE_ROOT)
}

#[derive(Clone, Default, Deserialize, serde::Serialize, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct SearchOptions {
    keywords: Option<String>,
    odometer_min: Option<u32>,
    seats_min: Option<u32>,
    seats_max: Option<u32>,
    doors_min: Option<u32>,
    doors_max: Option<u32>,
    engine_hours_min: Option<u32>,
    engine_hours_max: Option<u32>,
    safety_rating: Option<u32>,
    transmission: Option<String>,
    import_history: Option<String>,
    four_wheel_drive: bool,
    background_check: bool,
    special_offer: bool,
    vehicle_condition: Vec<String>,
    vehicle_availability: Vec<String>,
    body_style: Vec<String>,
    colour: Vec<String>,
    fuel_type: Vec<String>,
}

#[derive(Clone, Default, Deserialize, serde::Serialize, Debug)]
#[serde(default)]
struct Filter {
    options: SearchOptions,
    vehicle_type: VehicleType,
    category: Option<String>,
    district_id: Option<u32>,
    year_max: Option<i64>,
    engine_size_min: Option<u32>,
    engine_size_max: Option<u32>,
    lams_approved: Option<bool>,
    // The watch this came from. Results and sent history are filed under it.
    #[serde(skip)]
    id: String,
    name: String,
    attributes: filters::Attributes,
    make: Option<String>,
    model: V,
    year_min: Option<i64>,
    min_price: Option<i64>,
    max_price: Option<i64>,
    max_kms: Option<i64>,
    region_id: Option<i64>,
    classifieds: Option<bool>,
    days_back: Option<u32>,
    min_discount: Option<f64>,
    all_matches: bool,
    min_comps: Option<usize>,
}
impl Filter {
    fn key(&self) -> &str {
        if self.id.is_empty() {
            &self.name
        } else {
            &self.id
        }
    }
    fn motorcycle(&self) -> bool {
        self.vehicle_type == VehicleType::Motorcycle
    }

    fn models(&self) -> Result<Vec<&str>> {
        match &self.model {
            V::Null => Ok(vec![""]),
            V::String(s) => Ok(vec![s]),
            V::Array(a) if !a.is_empty() => a
                .iter()
                .map(|s| s.as_str().context("Invalid model"))
                .collect(),
            _ => anyhow::bail!("Invalid model"),
        }
    }
    fn kind(&self) -> Option<&str> {
        self.classifieds
            .map(|b| if b { "classifieds" } else { "auctions" })
    }
}
fn db() -> Result<Connection> {
    let c = Connection::open(path("motorwatch.db"))?;
    c.busy_timeout(Duration::from_secs(5))?;
    Ok(c)
}
const LISTING_FIELDS: [&str; 18] = [
    "listing_id",
    "make",
    "model",
    "listed_as",
    "title",
    "price",
    "kilometres",
    "year",
    "region_id",
    "url",
    "photo",
    "location",
    "fuel",
    "engine",
    "specs",
    "date_scraped",
    "expired_at",
    "relisted_as",
];
fn listing_event(action: &str) -> String {
    if action == "UPDATE" {
        format!("UPDATE OF {}", LISTING_FIELDS.join(","))
    } else {
        action.to_owned()
    }
}
fn listing_changes() -> String {
    LISTING_FIELDS
        .map(|field| format!("OLD.{field} IS NOT NEW.{field}"))
        .join(" OR ")
}

fn init(c: &Connection) -> Result<()> {
    c.execute_batch("PRAGMA journal_mode=WAL;
 CREATE TABLE IF NOT EXISTS listings(listing_id TEXT PRIMARY KEY,title TEXT,price INTEGER,kilometres INTEGER,year INTEGER,make TEXT,model TEXT,url TEXT,date_scraped TEXT,is_new INTEGER DEFAULT 1);
 CREATE INDEX IF NOT EXISTS by_date ON listings(date_scraped DESC,listing_id);
 CREATE TABLE IF NOT EXISTS sent(filter TEXT,id TEXT,price INTEGER,PRIMARY KEY(filter,id,price));
 CREATE INDEX IF NOT EXISTS sent_by_id ON sent(id);
 CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY,job TEXT,started TEXT,result TEXT,slot TEXT UNIQUE);")?;
    for (table, col, ty) in [
        ("runs", "finished", "TEXT"),
        ("runs", "timings", "TEXT"),
        ("listings", "listed_as", "TEXT"),
        ("listings", "region_id", "INTEGER"),
        ("listings", "expired_at", "TEXT"),
        ("listings", "last_seen", "TEXT"),
        ("listings", "photo", "TEXT"),
        ("listings", "photos", "TEXT"),
        ("listings", "photos_due_at", "INTEGER"),
        ("listings", "location", "TEXT"),
        ("listings", "fuel", "TEXT"),
        ("listings", "engine", "TEXT"),
        ("listings", "specs", "TEXT"),
        ("listings", "description", "TEXT"),
        ("listings", "details_at", "INTEGER"),
        ("listings", "relisted_as", "TEXT"),
        ("listings", "facts", "TEXT"),
    ] {
        if c.query_row(
            "SELECT count(*) FROM pragma_table_info(?) WHERE name=?",
            [table, col],
            |r| r.get::<_, i64>(0),
        )? == 0
        {
            c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {ty}"))?;
        }
    }
    // Earlier Motors extraction mistook the JSON-LD cover for a full gallery.
    // Expire those caches once, keeping their photos visible until refreshed.
    if c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 0 {
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "UPDATE listings SET photos_due_at=0
             WHERE photos IS NOT NULL AND CASE WHEN json_valid(photos) THEN json_array_length(photos)=1 END",
            [],
        )?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
    }
    c.execute_batch("CREATE INDEX IF NOT EXISTS listing_history ON listings(relisted_as) WHERE relisted_as IS NOT NULL")?;
    // Transactional change counters also cover writes from other SQLite connections.
    // Job history never invalidates listings. Delivery receipts only affect previews.
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS cache_revisions (
        id INTEGER PRIMARY KEY CHECK(id=1), listings INTEGER NOT NULL, sent INTEGER NOT NULL
    );
    INSERT OR IGNORE INTO cache_revisions VALUES(1,0,0);",
    )?;
    vehicle::init(c)?;
    watch::init(c)?;
    // Complete searches cover raw slugs. Canonical market aliases must never
    // broaden expiry to a nearby model or trim.
    c.execute_batch("CREATE INDEX IF NOT EXISTS active_search_scope ON listings(make COLLATE NOCASE,model COLLATE NOCASE,vehicle_type) WHERE expired_at IS NULL")?;
    prices::init(c)?;
    deals::materialized::init(c)?;
    valuation::init(c)?;
    browse::init_changes(c)?;
    for action in ["INSERT", "UPDATE", "DELETE"] {
        c.execute_batch(&format!(
            "CREATE TRIGGER IF NOT EXISTS revision_sent_{action}
             AFTER {action} ON sent BEGIN
             UPDATE cache_revisions SET sent=sent+1 WHERE id=1; END;"
        ))?;
    }
    Ok(())
}
#[derive(Clone, Copy)]
enum JobKind {
    Scraper,
    Mailer,
    Test(notify::Channel),
}

impl JobKind {
    fn from_route(route: &str) -> Option<Self> {
        use notify::Channel;
        Some(match route {
            "/api/scraper" => Self::Scraper,
            "/api/mailer" => Self::Mailer,
            "/api/test-email" => Self::Test(Channel::Email),
            "/api/test-discord" => Self::Test(Channel::Discord),
            "/api/test-generic" => Self::Test(Channel::Generic),
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        use notify::Channel;
        match self {
            Self::Scraper => "scraper",
            Self::Mailer => "mailer",
            Self::Test(Channel::Email) => "test-email",
            Self::Test(Channel::Discord) => "test-discord",
            Self::Test(Channel::Generic) => "test-generic",
        }
    }

    fn progress(self) -> &'static str {
        match self {
            Self::Scraper => "Starting Chromium…",
            Self::Mailer => "Checking for deals…",
            Self::Test(_) => "Sending test notification…",
        }
    }
}

// An empty list means every watch.
// A check calls `ready` once its results can be reported.
fn run(job: JobKind, ids: &[String], ready: impl FnOnce()) -> Result<String> {
    match job {
        JobKind::Scraper => {
            let book = {
                let _guard = CONFIG.read().unwrap();
                watch::book()?
            };
            let mut filters: Vec<Filter> = book.watches.iter().map(|w| w.search()).collect();
            filters.retain(|f| ids.is_empty() || ids.contains(&f.id));
            ensure!(!filters.is_empty(), "No watches to check");
            let result = scrape::collect(&mut db()?, filters, book.max_pages, ready);
            // Which watch found a vehicle also decides its alerts.
            browse::EPOCH.fetch_add(1, Ordering::Release);
            result
        }
        JobKind::Mailer => {
            let c = db()?;
            valuation::update(&c);
            deals::notify(&c, ids)
        }
        JobKind::Test(channel) => notify::test(channel.label()),
    }
}
use std::sync::atomic::{AtomicI64, Ordering};
static LAST_RUN: AtomicI64 = AtomicI64::new(0);
// Listing revision after the last committed search results. Health checks use it
// to announce new rows without opening the database.
static INVENTORY: AtomicI64 = AtomicI64::new(0);
fn inventory(c: &Connection) -> Result<i64> {
    Ok(c.query_row("SELECT listings FROM read_revisions", [], |r| r.get(0))?)
}
static BUSY: Mutex<bool> = Mutex::new(false);
#[derive(Serialize)]
struct StartedRun {
    id: i64,
}

// A scheduled check, and the watches whose matches to send as part of it.
#[derive(Clone)]
struct Slot {
    stamp: String,
    send: Vec<String>,
}

// None when this slot has run before.
fn open_run(c: &Connection, job: JobKind, slot: Option<&Slot>) -> Result<Option<i64>> {
    let slot = slot.map(|s| format!("{}-{}", s.stamp, job.label()));
    let added = c.execute(
        "INSERT OR IGNORE INTO runs(job,started,result,slot) VALUES(?,?,'running',?)",
        params![job.label(), Local::now().to_rfc3339(), slot],
    )?;
    if added == 0 {
        return Ok(None);
    }
    let id = c.last_insert_rowid();
    LAST_RUN.store(id, Ordering::Relaxed);
    Ok(Some(id))
}

fn record(c: &Connection, id: i64, job: JobKind, work: impl FnOnce() -> Result<String>) {
    let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(Ok(msg)) => msg,
        Ok(Err(e)) => format!("Error: {e:#}"),
        Err(_) => "Worker failed".into(),
    };
    eprintln!("{}: {result}", job.label());
    // Messages sent during a check share its timings, which the check records.
    let timings = (!matches!(job, JobKind::Mailer)).then(|| activity::timings().to_string());
    if let Err(e) = c.execute(
        "UPDATE runs SET result=?,finished=?,timings=? WHERE id=?",
        params![result, Local::now().to_rfc3339(), timings, id],
    ) {
        eprintln!("{e}")
    }
}

fn send_matches(slot: &Slot) -> Result<()> {
    let c = db()?;
    if let Some(id) = open_run(&c, JobKind::Mailer, Some(slot))? {
        // Which watch found a vehicle also decides its alerts.
        browse::EPOCH.fetch_add(1, Ordering::Release);
        record(&c, id, JobKind::Mailer, || {
            run(JobKind::Mailer, &slot.send, || {})
        });
    }
    Ok(())
}

fn start(job: JobKind, names: Vec<String>, slot: Option<Slot>) -> Result<Option<StartedRun>> {
    let mut busy = BUSY.lock().unwrap();
    ensure!(!*busy, "Another job is running");
    let c = db()?;
    let Some(id) = open_run(&c, job, slot.as_ref())? else {
        return Ok(None);
    };
    activity::begin(job.progress());
    *busy = true;
    thread::spawn(move || {
        let mut unsent = slot.filter(|s| !s.send.is_empty());
        let mut send = || {
            if let Some(slot) = unsent.take()
                && let Err(e) = send_matches(&slot)
            {
                eprintln!("Messages: {e:#}");
            }
        };
        record(&c, id, job, || {
            let result = run(job, &names, &mut send);
            // A failed check still retries what an earlier one could not deliver.
            send();
            result
        });
        *BUSY.lock().unwrap() = false;
    });
    Ok(Some(StartedRun { id }))
}
// Holds the single browser slot. Scheduled jobs wait for it to be released.
struct BrowserSlot;
impl BrowserSlot {
    fn claim() -> Option<Self> {
        let mut busy = BUSY.lock().unwrap();
        if *busy {
            return None;
        }
        *busy = true;
        Some(Self)
    }
}
impl Drop for BrowserSlot {
    fn drop(&mut self) {
        *BUSY.lock().unwrap() = false;
    }
}
#[test]
fn a_refused_browser_claim_leaves_the_slot_with_its_owner() {
    let held = BrowserSlot::claim().unwrap();
    assert!(BrowserSlot::claim().is_none());
    assert!(*BUSY.lock().unwrap());
    drop(held);
    assert!(BrowserSlot::claim().is_some());
}
fn local_run(headers: &[tiny_http::Header]) -> bool {
    headers
        .iter()
        .any(|h| h.field.equiv("X-Local-Run") && h.value.as_str() == "1")
}

fn bounded_body(
    reader: impl std::io::Read,
    limit: usize,
    message: &'static str,
) -> Result<zeroize::Zeroizing<Vec<u8>>> {
    use std::io::Read;
    let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(limit.min(8192)));
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, message);
    Ok(bytes)
}

#[test]
fn local_request_policy() {
    assert!(!local_run(&[]));
    assert!(!local_run(&["X-Local-Run: 0".parse().unwrap()]));
    assert!(local_run(&["x-local-run: 1".parse().unwrap()]));
    for limit in [16384, 65536] {
        let bytes = vec![0; limit + 2];
        let accepted = bounded_body(&bytes[..limit], limit, "size").unwrap();
        assert_eq!(accepted.len(), limit);
        let mut input = bytes.as_slice();
        assert!(bounded_body(&mut input, limit, "size").is_err());
        assert_eq!(input.len(), 1);
    }
}

static CONFIG: std::sync::RwLock<()> = std::sync::RwLock::new(());

// Keep one bounded page cache per HTTP worker, without opening databases for health checks.
#[derive(Default)]
struct Reader(Option<Connection>, browse::Cache);
impl Reader {
    fn get(&mut self) -> Result<&Connection> {
        if self.0.is_none() {
            let c = db()?;
            c.execute_batch("PRAGMA query_only=ON; PRAGMA cache_size=-256;")?;
            self.0 = Some(c);
        }
        Ok(self.0.as_ref().unwrap())
    }
}

fn run_offset(q: &str) -> Result<u32> {
    let mut offset = 0;
    let mut limit = 100;
    for param in q.split('&') {
        if let Some(n) = param.strip_prefix("offset=") {
            offset = n.parse()?;
        }
        if let Some(n) = param.strip_prefix("limit=") {
            limit = n.parse()?;
        }
    }
    ensure!((1..=1000).contains(&limit), "Invalid page size");
    Ok(offset)
}

#[test]
fn bounded_pages() {
    assert_eq!(run_offset("").unwrap(), 0);
    assert_eq!(run_offset("offset=100").unwrap(), 100);
    assert_eq!(run_offset("offset=2000&limit=1000").unwrap(), 2000);
    for q in ["limit=0", "limit=1001", "offset=-1"] {
        assert!(run_offset(q).is_err())
    }
}

#[derive(Serialize)]
struct Run {
    id: i64,
    job: Option<String>,
    started: Option<String>,
    finished: Option<String>,
    result: Option<String>,
    slot: Option<String>,
    // What each watch found, as recorded when the run ended.
    searches: V,
}

fn runs(c: &Connection, offset: u32) -> Result<Vec<Run>> {
    let mut stmt = c.prepare_cached(
        "SELECT id,job,started,result,slot,finished,
         CASE WHEN json_valid(timings) THEN json_extract(timings,'$.searches') END
         FROM runs ORDER BY id DESC LIMIT 20 OFFSET ?",
    )?;
    let rows = stmt.query_map([offset], |row| {
        Ok(Run {
            id: row.get(0)?,
            job: row.get(1)?,
            started: row.get(2)?,
            result: row.get(3)?,
            slot: row.get(4)?,
            finished: row.get(5)?,
            searches: row
                .get::<_, Option<String>>(6)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(V::Null),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn run_history_keeps_order_page_size_and_wire_fields() -> Result<()> {
    let c = Connection::open_in_memory()?;
    c.execute_batch(
        "CREATE TABLE runs(id INTEGER PRIMARY KEY, job TEXT, started TEXT, result TEXT, slot TEXT, finished TEXT, timings TEXT);",
    )?;
    for id in 1..=22 {
        c.execute(
            r#"INSERT INTO runs VALUES(?, 'scraper', '2026-01-01', 'done', NULL, NULL, '{"searches":[{"name":"i8"}]}')"#,
            [id],
        )?;
    }
    let history = runs(&c, 1)?;
    assert_eq!(history.len(), 20);
    assert_eq!(history[0].id, 21);
    assert_eq!(history[0].searches[0]["name"], "i8");
    assert_eq!(history[19].id, 2);
    assert_eq!(
        serde_json::to_value(&history[0])?,
        json!({
            "id":21,"job":"scraper","started":"2026-01-01","result":"done","slot":null,"searches":[{"name":"i8"}],"finished":null
        })
    );
    let unchanged = Dashboard {
        inventory: 5,
        runs: history,
        checks: vec![],
        revision: "7".into(),
        settings: None,
        channels: None,
    };
    let wire = serde_json::to_value(unchanged)?;
    assert_eq!(wire["revision"], "7");
    assert!(wire.get("settings").is_none());
    assert!(wire.get("channels").is_none());
    Ok(())
}

#[derive(Serialize)]
struct Health {
    queue: schedule::Backlog,
    busy: bool,
    last: i64,
    inventory: i64,
    #[serde(flatten)]
    progress: activity::Progress,
}

#[derive(Serialize)]
struct Dashboard {
    inventory: i64,
    runs: Vec<Run>,
    checks: Vec<watch::Check>,
    revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<settings::Settings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channels: Option<notify::PublicChannels>,
}

fn dashboard(c: &Connection, known: &str) -> Result<Dashboard> {
    // Read this first, so the page can never miss a later save.
    let inventory = INVENTORY.load(Ordering::Acquire);
    let runs = runs(c, 0)?;
    let _guard = CONFIG.read().unwrap();
    let settings = settings::load()?;
    let channels = notify::public()?;
    let revision = browse::fingerprint((&settings, &channels)).to_string();
    let changed = known != revision;
    Ok(Dashboard {
        inventory,
        runs,
        checks: watch::checks(c)?,
        revision,
        settings: changed.then_some(settings),
        channels: changed.then_some(channels),
    })
}

fn health() -> Result<String> {
    Ok(serde_json::to_string(&Health {
        queue: schedule::backlog(),
        busy: *BUSY.lock().unwrap(),
        last: LAST_RUN.load(Ordering::Relaxed),
        inventory: INVENTORY.load(Ordering::Acquire),
        progress: activity::progress(),
    })?)
}
fn local_host(req: &tiny_http::Request) -> bool {
    let host = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| h.value.as_str())
        .unwrap_or("");
    matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"))
}

fn api(req: &mut tiny_http::Request, reader: &mut Reader) -> Result<String> {
    ensure!(local_host(req), "Use localhost");
    if req.url() == "/api/mcp-access" && req.method().as_str() == "POST" {
        return mcp_access::manage(req);
    }
    if req.url() == "/api/channels" && req.method().as_str() == "POST" {
        let _guard = CONFIG.write().unwrap();
        let value = notify::change(req)?;
        browse::EPOCH.fetch_add(1, Ordering::Release);
        return Ok(serde_json::to_string(&value)?);
    }
    if req.url() == "/api/search-preview" && req.method().as_str() == "POST" {
        return settings::preview(req);
    }
    if req.url() == "/api/search-check" && req.method().as_str() == "POST" {
        return settings::check(req);
    }
    if req.url() == "/api/settings" {
        let value = match req.method().as_str() {
            "POST" => {
                let _guard = CONFIG.write().unwrap();
                let value = settings::save(req)?;
                browse::EPOCH.fetch_add(1, Ordering::Release);
                value
            }
            "GET" => {
                let _guard = CONFIG.read().unwrap();
                settings::load()?
            }
            _ => anyhow::bail!("Invalid method"),
        };
        return Ok(serde_json::to_string(&value)?);
    }
    let (route, q) = req.url().split_once('?').unwrap_or((req.url(), ""));
    match (req.method().as_str(), route) {
        ("GET", "/api/dashboard") => Ok(serde_json::to_string(&dashboard(
            reader.get()?,
            q.strip_prefix("known=").unwrap_or(""),
        )?)?),
        ("GET", "/api/channels") => {
            let _guard = CONFIG.read().unwrap();
            Ok(serde_json::to_string(&notify::public()?)?)
        }
        ("GET", "/api/deals" | "/api/options")
        | ("POST", "/api/point" | "/api/browse" | "/api/vehicle" | "/api/deals") => {
            let route = route.to_owned();
            let body = if req.method().as_str() == "POST" {
                ensure!(local_run(req.headers()), "Missing X-Local-Run");
                Some(bounded_body(req.as_reader(), 8 << 20, "Query too large")?)
            } else {
                None
            };
            let query = browse::ReadQuery::parse(
                &route,
                body.as_deref().map_or(b"{}".as_slice(), Vec::as_slice),
            )?;
            reader.get()?;
            let db = reader.0.as_ref().unwrap();
            if query.is_review() {
                // The isolated review worker can publish derived matches after its read snapshot.
                db.pragma_update(None, "query_only", false)?;
                return reader.1.read_query(db, query);
            }
            let tx = db.unchecked_transaction()?;
            reader.1.read_query(&tx, query)
        }
        ("POST", "/api/watch-vehicles") => {
            ensure!(local_run(req.headers()), "Missing X-Local-Run");
            #[derive(Deserialize)]
            struct Which {
                watch: String,
            }
            let body = bounded_body(req.as_reader(), 1024, "Request too large")?;
            let Which { watch } = serde_json::from_slice(&body)?;
            let _guard = CONFIG.read().unwrap();
            let only = watch::only_found(reader.get()?, &watch)?;
            Ok(json!({"only":only.len()}).to_string())
        }
        ("GET", "/api/health") => health(),
        ("GET", "/api/runs") => Ok(serde_json::to_string(&runs(
            reader.get()?,
            run_offset(q)?,
        )?)?),
        ("POST", _) => {
            let job = JobKind::from_route(route).context("Unknown endpoint")?;
            ensure!(local_run(req.headers()), "Missing X-Local-Run");
            #[derive(Deserialize)]
            struct Only {
                watch: Option<String>,
            }
            let body = bounded_body(req.as_reader(), 1024, "Request too large")?;
            let only = if body.is_empty() {
                None
            } else {
                serde_json::from_slice::<Only>(&body)?.watch
            };
            Ok(serde_json::to_string(&start(
                job,
                only.into_iter().collect(),
                None,
            )?)?)
        }
        _ => anyhow::bail!("Unknown endpoint"),
    }
}

fn nosniff() -> tiny_http::Header {
    "X-Content-Type-Options: nosniff".parse().unwrap()
}

fn browse_sequence(req: &tiny_http::Request) -> Option<(&str, u64)> {
    if req.url() != "/api/browse" {
        return None;
    }
    let (client, seq) = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("X-Browse-Sequence"))?
        .value
        .as_str()
        .rsplit_once(':')?;
    Some((client, seq.parse().ok()?))
}

fn main() -> Result<()> {
    if env::args().nth(1).as_deref() == Some("--smoke") {
        return scrape::smoke();
    }
    fs::create_dir_all(path(""))?;
    let listener =
        std::net::TcpListener::bind(env::var("BIND").unwrap_or("127.0.0.1:5000".into()))?;
    // Linux inherits this setting on accepted sockets. Avoid waiting for an ACK
    // between tiny_http's separate writes of headers and short JSON bodies.
    #[cfg(target_os = "linux")]
    socket2::SockRef::from(&listener).set_tcp_nodelay(true)?;
    let server =
        tiny_http::Server::from_listener(listener, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    let c = db()?;
    init(&c)?;
    notify::init_store()?;
    watch::convert()?;
    watch::adopt(&c)?;
    settings::init_mcp()?;
    mcp_access::init()?;
    c.execute(
        "UPDATE runs SET result='interrupted' WHERE result='running'",
        [],
    )?;
    LAST_RUN.store(
        c.query_row("SELECT coalesce(max(id),0) FROM runs", [], |r| r.get(0))?,
        Ordering::Relaxed,
    );
    INVENTORY.store(inventory(&c)?, Ordering::Release);
    drop(c);
    thread::spawn(schedule::worker);
    thread::spawn(valuation::worker);
    let queue = || {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Queued>(16);
        thread::spawn(move || {
            let mut reader = Reader::default();
            while let Ok(first) = rx.recv() {
                let mut first = first;
                loop {
                    // Bound each drain so a busy tab cannot starve other clients.
                    let batch: Vec<_> = std::iter::once(first)
                        .chain(rx.try_iter().take(15))
                        .collect();
                    let mut latest = std::collections::HashMap::new();
                    for (client, seq) in batch.iter().filter_map(|(req, _)| browse_sequence(req)) {
                        let n = latest.entry(client.to_owned()).or_insert(seq);
                        *n = seq.max(*n);
                    }
                    for (req, queued) in batch {
                        if browse_sequence(&req).is_some_and(|(id, n)| n < latest[id]) {
                            let _ = req.respond(tiny_http::Response::empty(204));
                        } else {
                            respond(req, &mut reader, Some(queued.elapsed()));
                        }
                    }
                    let Ok(next) = rx.recv_timeout(Duration::from_secs(120)) else {
                        break;
                    };
                    first = next;
                }
                reader = Reader::default();
            }
        });
        tx
    };
    let browse = queue();
    let preview = queue();
    let server = std::sync::Arc::new(server);
    for _ in 0..3 {
        let server = server.clone();
        let (b, p) = (browse.clone(), preview.clone());
        thread::spawn(move || serve(&server, &b, &p));
    }
    serve(&server, &browse, &preview);
    Ok(())
}

// The dashboard draws every page from one document.
fn page(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or("");
    matches!(path, "/" | "/watches" | "/activity" | "/settings") || path.starts_with("/watches/")
}
#[test]
fn pages_have_real_addresses() {
    for url in ["/", "/?tab=deals&q=mx-5", "/watches/new", "/settings?x"] {
        assert!(page(url), "{url}");
    }
    for url in ["/api/health", "/watchesx", "/app.js", "/mcp"] {
        assert!(!page(url), "{url}");
    }
}

// The heading is already right when the page appears, before any data arrives.
fn shell(html: &str, url: &str) -> String {
    let path = url.split('?').next().unwrap_or("");
    let title = match path.strip_prefix("/watches/") {
        Some("new") => "New watch".into(),
        Some(id) => watch::title(id).unwrap_or("Watch".into()),
        None => match path {
            "/watches" => "Watches".into(),
            "/activity" => "Activity".into(),
            "/settings" => "Settings".into(),
            _ => "Vehicles".to_owned(),
        },
    };
    let title = title.replace('&', "&amp;").replace('<', "&lt;");
    let html = html
        .replace("<title>", &format!("<title>{title} · "))
        .replace(">Vehicles</h1>", &format!(">{title}</h1>"));
    if path == "/" {
        html
    } else {
        html.replace("Loading vehicles…", "Loading…")
            .replace(" data-view=\"listings\"", "")
    }
}

type Queued = (tiny_http::Request, std::time::Instant);
type Queue = std::sync::mpsc::SyncSender<Queued>;
fn gzip(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes)?;
    encoder.finish()
}
fn accepts_gzip(req: &tiny_http::Request) -> bool {
    req.headers()
        .iter()
        .filter(|h| h.field.equiv("Accept-Encoding"))
        .any(|h| {
            h.value.as_str().split(',').any(|entry| {
                let mut parts = entry.split(';').map(str::trim);
                parts.next().is_some_and(|s| s.eq_ignore_ascii_case("gzip"))
                    && parts.all(|p| {
                        p.strip_prefix("q=")
                            .and_then(|v| v.parse::<f32>().ok())
                            .is_some_and(|v| v > 0. && v <= 1.)
                    })
            })
        })
}
mod assets;

fn serve(server: &tiny_http::Server, browse: &Queue, preview: &Queue) {
    let mut reader = Reader::default();
    let html = &assets::SITE.html;
    for req in server.incoming_requests() {
        let lane = match req.url().split('?').next().unwrap() {
            "/api/point" | "/api/browse" | "/api/options" | "/api/vehicle" => Some(browse),
            "/api/deals" => Some(preview),
            _ => None,
        };
        if let Some(lane) = lane {
            if let Err(
                std::sync::mpsc::TrySendError::Full((r, _))
                | std::sync::mpsc::TrySendError::Disconnected((r, _)),
            ) = lane.try_send((req, std::time::Instant::now()))
            {
                let _ = r.respond(
                    tiny_http::Response::from_string(
                        json!({"error":"Busy, please retry"}).to_string(),
                    )
                    .with_status_code(503),
                );
            }
            continue;
        }
        if req.url() == "/api/events" {
            events::open(req);
            continue;
        }
        if page(req.url()) {
            let html = shell(html, req.url());
            let _ = req.respond(
                tiny_http::Response::from_data(html)
                    .with_header(nosniff())
                    .with_header(
                        "Content-Type: text/html; charset=utf-8"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    )
                    .with_header(
                        "Cache-Control: no-store"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    )
                    .with_header(
                        "X-Frame-Options: DENY"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    ),
            );
            continue;
        }
        let font: Option<&[u8]> = match req.url() {
            "/inter.woff2" => Some(include_bytes!(
                "fonts/inter/files/inter-latin-wght-normal.woff2"
            )),
            "/geist.woff2" => Some(include_bytes!(
                "fonts/geist-mono/files/geist-mono-latin-wght-normal.woff2"
            )),
            _ => None,
        };
        if let Some(bytes) = font {
            let _ = req.respond(
                tiny_http::Response::from_data(bytes)
                    .with_header(nosniff())
                    .with_header(
                        "Content-Type: font/woff2"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    )
                    .with_header(
                        "Cache-Control: public, max-age=604800"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    ),
            );
            continue;
        }
        if let Some((asset, immutable)) = assets::SITE.lookup(req.url()) {
            let compressed = accepts_gzip(&req);
            let etag = &asset.etag;
            let mime = asset.mime;
            let unchanged = req
                .headers()
                .iter()
                .any(|h| h.field.equiv("If-None-Match") && h.value.as_str() == etag.as_str());
            let bytes = if unchanged {
                &[][..]
            } else if compressed {
                &asset.compressed[..]
            } else {
                asset.body.as_bytes()
            };
            let _ = req.respond(tiny_http::Response::new(
                tiny_http::StatusCode(if unchanged { 304 } else { 200 }),
                {
                    let mut headers = vec![
                        nosniff(),
                        "Vary: Accept-Encoding".parse().unwrap(),
                        tiny_http::Header::from_bytes("ETag", etag.as_bytes()).unwrap(),
                        tiny_http::Header::from_bytes(
                            "Content-Type",
                            format!("{mime}; charset=utf-8"),
                        )
                        .unwrap(),
                        (if immutable {
                            "Cache-Control: public, max-age=31536000, immutable"
                        } else {
                            "Cache-Control: no-cache"
                        })
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                        "X-Frame-Options: DENY"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    ];
                    if compressed {
                        headers.push("Content-Encoding: gzip".parse().unwrap());
                    }
                    headers
                },
                bytes,
                Some(bytes.len()),
                None,
            ));
            continue;
        }
        respond(req, &mut reader, None);
    }
}
fn respond(mut req: tiny_http::Request, reader: &mut Reader, wait: Option<Duration>) {
    let started = std::time::Instant::now();
    let (code, mime, body) = {
        if req.url() == "/mcp" {
            return mcp::respond(req, reader);
        }
        let result = api(&mut req, reader);
        let (code, v) = match result {
            Ok(v) => (200, v),
            Err(e) => (400, json!({"error":e.to_string()}).to_string()),
        };
        (code, "application/json", v)
    };
    let compressed = code == 200
        && body.len() >= 2048
        && matches!(
            req.url().split('?').next(),
            Some("/api/browse" | "/api/deals" | "/api/point" | "/api/options")
        )
        && accepts_gzip(&req);
    let response = if let Some(bytes) = compressed
        .then(|| gzip(body.as_bytes()).ok())
        .flatten()
        .filter(|v| v.len() < body.len())
    {
        tiny_http::Response::from_data(bytes).with_header(
            "Content-Encoding: gzip"
                .parse::<tiny_http::Header>()
                .unwrap(),
        )
    } else {
        tiny_http::Response::from_data(body.into_bytes())
    };
    let response = if let Some(wait) = wait {
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.;
        let timing = format!(
            "Server-Timing: queue;dur={:.2}, worker;dur={:.2}",
            ms(wait),
            ms(started.elapsed())
        );
        response.with_header(timing.parse::<tiny_http::Header>().unwrap())
    } else {
        response
    };
    let _ = req.respond(
        response
            .with_header(
                "Vary: Accept-Encoding"
                    .parse::<tiny_http::Header>()
                    .unwrap(),
            )
            .with_header(nosniff())
            .with_status_code(code)
            .with_header(
                "Cache-Control: no-store"
                    .parse::<tiny_http::Header>()
                    .unwrap(),
            )
            .with_header(
                "X-Frame-Options: DENY"
                    .parse::<tiny_http::Header>()
                    .unwrap(),
            )
            .with_header(
                tiny_http::Header::from_bytes("Content-Type", format!("{mime}; charset=utf-8"))
                    .unwrap(),
            ),
    );
}

#[test]
fn replaced_documents_are_reread() -> Result<()> {
    let name = format!("motorwatch-config-{}.json", std::process::id());
    let file = env::temp_dir().join(&name);
    let name = file.to_str().unwrap();
    assert_eq!(config(name)?, V::Null);
    for value in [json!({"a":1}), json!({"a":22})] {
        fs::write(&file, value.to_string())?;
        assert_eq!(config(name)?, value);
        assert_eq!(config(name)?, value);
    }
    fs::write(&file, "{")?;
    assert!(config(name).is_err());
    fs::remove_file(&file)?;
    assert_eq!(config(name)?, V::Null);
    Ok(())
}
