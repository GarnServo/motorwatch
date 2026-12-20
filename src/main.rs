use anyhow::{Context, Result, ensure};
use chrono::{Local, Timelike};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value as V, json};
use std::{env, fs, path::PathBuf, sync::Mutex, thread, time::Duration};
mod alert;
mod browse;
mod deals;
fn listing(row: &rusqlite::Row<'_>) -> Result<V> {
    let mut v = json!({});
    for (i, col) in row.as_ref().column_names().into_iter().enumerate() {
        use rusqlite::types::ValueRef::*;
        v[col] = match row.get_ref(i)? {
            Text(s) if col == "specs" => serde_json::from_slice(s).unwrap_or(V::Null),
            Text(s) => V::String(std::str::from_utf8(s)?.to_owned()),
            Integer(n) => json!(n),
            Real(n) => json!(n),
            _ => V::Null,
        };
    }
    Ok(v)
}
mod email;
mod filters;
mod notify;
static PROGRESS: Mutex<String> = Mutex::new(String::new());
mod schedule;
mod scrape;
mod settings;

fn path(name: &str) -> PathBuf {
    PathBuf::from(env::var("DATA_DIR").unwrap_or("data".into())).join(name)
}
fn config(name: &str) -> Result<V> {
    match fs::read(path(name)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).with_context(|| name.to_owned())?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(V::Null),
        Err(e) => Err(e.into()),
    }
}
#[derive(Clone, Default, Deserialize, serde::Serialize, Debug)]
#[serde(default)]
struct Filter {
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
    year_window: Option<u32>,
    km_window: Option<u32>,
    days_back: Option<u32>,
    min_discount: Option<f64>,
    min_comps: Option<usize>,
}
impl Filter {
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
    for (col, ty) in [
        ("listed_as", "TEXT"),
        ("region_id", "INTEGER"),
        ("expired_at", "TEXT"),
        ("last_seen", "TEXT"),
        ("photo", "TEXT"),
        ("location", "TEXT"),
        ("fuel", "TEXT"),
        ("engine", "TEXT"),
        ("specs", "TEXT"),
        ("details_at", "INTEGER"),
        ("relisted_as", "TEXT"),
    ] {
        if c.query_row(
            "SELECT count(*) FROM pragma_table_info('listings') WHERE name=?",
            [col],
            |r| r.get::<_, i64>(0),
        )? == 0
        {
            c.execute_batch(&format!("ALTER TABLE listings ADD COLUMN {col} {ty}"))?;
        }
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
    deals::materialized::init(c)?;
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
fn run(job: &str, names: &[String]) -> Result<String> {
    if let Some(k) = job.strip_prefix("test-") {
        return notify::test(k);
    }
    let mut c = db()?;
    if job != "scraper" {
        return deals::notify(&c, names);
    }
    let cfg = config(settings::file("searches")?)?;
    let mut filters: Vec<Filter> =
        serde_json::from_value(cfg["filter_sets"].clone()).context("Check filter configuration")?;
    filters.retain(|f| names.is_empty() || names.contains(&f.name));
    ensure!(!filters.is_empty(), "No matching filters configured");
    scrape::collect(&mut c, filters, cfg["max_pages"].as_u64().unwrap_or(10))
}
use std::sync::atomic::{AtomicI64, Ordering};
static LAST_RUN: AtomicI64 = AtomicI64::new(0);
static BUSY: Mutex<bool> = Mutex::new(false);
fn start(job: &'static str, names: Vec<String>, slot: Option<String>) -> Result<V> {
    let mut busy = BUSY.lock().unwrap();
    ensure!(!*busy, "Another job is running");
    let c = db()?;
    if c.execute(
        "INSERT OR IGNORE INTO runs(job,started,result,slot) VALUES(?,?,'running',?)",
        params![job, Local::now().to_rfc3339(), slot],
    )? == 0
    {
        return Ok(V::Null);
    }
    let id = c.last_insert_rowid();
    *PROGRESS.lock().unwrap() = match job {
        "scraper" => "Starting Chromium…",
        "mailer" => "Checking alert rules…",
        _ => "Sending test notification…",
    }
    .into();
    LAST_RUN.store(id, Ordering::Relaxed);
    *busy = true;
    thread::spawn(move || {
        let result = match std::panic::catch_unwind(|| run(job, &names)) {
            Ok(Ok(msg)) => msg,
            Ok(Err(e)) => format!("Error: {e:#}"),
            Err(_) => "Worker failed".into(),
        };
        eprintln!("{job}: {result}");
        if let Err(e) = c.execute("UPDATE runs SET result=? WHERE id=?", params![result, id]) {
            eprintln!("{e}")
        }
        *BUSY.lock().unwrap() = false;
    });
    Ok(json!({"id":id}))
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

fn listing_page(q: &str) -> Result<(u32, u32)> {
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
    Ok((offset, limit))
}

#[test]
fn bounded_pages() {
    assert_eq!(listing_page("").unwrap(), (0, 100));
    assert_eq!(listing_page("offset=100").unwrap(), (100, 100));
    assert_eq!(
        listing_page("offset=2000&limit=1000").unwrap(),
        (2000, 1000)
    );
    for q in ["limit=0", "limit=1001", "offset=-1"] {
        assert!(listing_page(q).is_err())
    }
}

#[derive(serde::Serialize)]
struct Dashboard {
    runs: Vec<V>,
    revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<V>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channels: Option<V>,
}

fn dashboard(c: &Connection, known: &str) -> Result<String> {
    let mut stmt = c.prepare_cached("SELECT * FROM runs ORDER BY id DESC LIMIT 20")?;
    let mut cursor = stmt.query([])?;
    let mut runs = Vec::new();
    while let Some(row) = cursor.next()? {
        runs.push(listing(row)?);
    }
    let _guard = CONFIG.read().unwrap();
    let settings = settings::load()?;
    let channels = notify::public()?;
    let revision = browse::fingerprint((&settings, &channels)).to_string();
    let changed = known != revision;
    Ok(serde_json::to_string(&Dashboard {
        runs,
        revision,
        settings: changed.then_some(settings),
        channels: changed.then_some(channels),
    })?)
}

fn api(req: &mut tiny_http::Request, reader: &mut Reader) -> Result<String> {
    let host = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| h.value.as_str())
        .unwrap_or("");
    ensure!(
        matches!(host.split(':').next(), Some("localhost" | "127.0.0.1")),
        "Use localhost"
    );
    if req.url() == "/api/channels" && req.method().as_str() == "POST" {
        let _guard = CONFIG.write().unwrap();
        let value = notify::change(req)?;
        browse::EPOCH.fetch_add(1, Ordering::Release);
        return Ok(value.to_string());
    }
    if req.url() == "/api/settings" {
        return Ok(match req.method().as_str() {
            "POST" => {
                let _guard = CONFIG.write().unwrap();
                let value = settings::save(req)?;
                browse::EPOCH.fetch_add(1, Ordering::Release);
                Ok(value)
            }
            "GET" => settings::load(),
            _ => anyhow::bail!("Invalid method"),
        }?
        .to_string());
    }
    let (route, q) = req.url().split_once('?').unwrap_or((req.url(), ""));
    let value = match (req.method().as_str(), route) {
        ("GET", "/api/dashboard") => {
            return dashboard(reader.get()?, q.strip_prefix("known=").unwrap_or(""));
        }
        ("GET", "/api/channels") => notify::public(),
        ("GET", "/api/deals" | "/api/options")
        | ("POST", "/api/point" | "/api/browse" | "/api/vehicle" | "/api/deals") => {
            let route = route.to_owned();
            let args = if req.method().as_str() == "POST" {
                ensure!(local_run(req.headers()), "Missing X-Local-Run");
                serde_json::from_slice(&bounded_body(req.as_reader(), 8 << 20, "Query too large")?)?
            } else {
                json!({})
            };
            ensure!(args.is_object(), "Expected query");
            reader.get()?;
            let db = reader.0.as_ref().unwrap();
            if route == "/api/deals" {
                // The isolated review worker can publish derived matches after its read snapshot.
                db.pragma_update(None, "query_only", false)?;
                return reader.1.read(db, &route, args);
            }
            let tx = db.unchecked_transaction()?;
            return reader.1.read(&tx, &route, args);
        }
        ("GET", "/api/health") => Ok(
            json!({"queue":schedule::backlog(),"busy":*BUSY.lock().unwrap(),"last":LAST_RUN.load(Ordering::Relaxed),"progress":*PROGRESS.lock().unwrap()}),
        ),
        ("GET", "/api/runs") | ("GET", "/api/listings") => {
            let c = reader.get()?;
            let listings = route.ends_with("listings");
            let (offset, limit) = listing_page(q)?;
            let sql = if listings {
                "SELECT * FROM listings ORDER BY date_scraped DESC,listing_id LIMIT ?2 OFFSET ?1"
            } else {
                "SELECT * FROM runs ORDER BY id DESC LIMIT ?2 OFFSET ?1"
            };
            let mut st = c.prepare_cached(sql)?;

            let mut rows = st.query([offset, if listings { limit } else { 20 }])?;
            // Serialize each row before advancing. Large pages retain only the wire bytes.
            let mut out = Vec::new();
            out.push(b'[');
            let searches = if listings {
                filters::searches()?
            } else {
                Vec::new()
            };
            while let Some(row) = rows.next()? {
                let mut v = listing(row)?;
                if listings {
                    let attrs =
                        filters::attributes(&v["specs"], v["fuel"].as_str(), v["engine"].as_str());
                    v["tracked"] = json!(filters::tracked(
                        &searches,
                        v["make"].as_str().unwrap_or(""),
                        v["model"].as_str().unwrap_or(""),
                        &attrs
                    ));
                    v["attributes"] = json!(attrs);
                }
                if out.len() > 1 {
                    out.push(b',')
                }
                serde_json::to_writer(&mut out, &v)?;
            }
            out.push(b']');
            return Ok(String::from_utf8(out)?);
        }
        (
            "POST",
            "/api/scraper" | "/api/mailer" | "/api/test-email" | "/api/test-discord"
            | "/api/test-generic",
        ) => {
            ensure!(local_run(req.headers()), "Missing X-Local-Run");
            start(
                if route == "/api/test-email" {
                    "test-email"
                } else if route == "/api/test-discord" {
                    "test-discord"
                } else if route == "/api/test-generic" {
                    "test-generic"
                } else if route.ends_with("mailer") {
                    "mailer"
                } else {
                    "scraper"
                },
                vec![],
                None,
            )
        }
        _ => anyhow::bail!("Unknown endpoint"),
    }?;
    Ok(value.to_string())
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
    c.execute(
        "UPDATE runs SET result='interrupted' WHERE result='running'",
        [],
    )?;
    LAST_RUN.store(
        c.query_row("SELECT coalesce(max(id),0) FROM runs", [], |r| r.get(0))?,
        Ordering::Relaxed,
    );
    drop(c);
    thread::spawn(schedule::worker);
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
static ASSETS: std::sync::LazyLock<[Vec<u8>; 2]> = std::sync::LazyLock::new(|| {
    [
        include_bytes!("app.js").as_slice(),
        include_bytes!("app.css").as_slice(),
    ]
    .map(|raw| gzip(raw).unwrap())
});

fn serve(server: &tiny_http::Server, browse: &Queue, preview: &Queue) {
    let mut reader = Reader::default();
    let js = include_str!("app.js");
    let css = include_str!("app.css");
    let tag = |s: &str| {
        format!(
            "\"{:x}\"",
            std::hash::BuildHasher::hash_one(
                &std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(),
                s
            )
        )
    };
    let tags = [tag(js), tag(css)];
    let html = include_str!("index.html")
        .replace("/app.js", &format!("/app.js?{}", tags[0].trim_matches('"')))
        .replace(
            "/app.css",
            &format!("/app.css?{}", tags[1].trim_matches('"')),
        );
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
        if req.url() == "/" {
            let _ = req.respond(
                tiny_http::Response::from_data(html.as_bytes())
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
        let asset = match req.url().split('?').next().unwrap() {
            "/app.js" => Some(("text/javascript", js, &tags[0])),
            "/app.css" => Some(("text/css", css, &tags[1])),
            _ => None,
        };
        if let Some((mime, body, etag)) = asset {
            let compressed = accepts_gzip(&req);
            let idx = usize::from(mime == "text/css");
            let immutable = req
                .url()
                .split_once('?')
                .is_some_and(|(_, q)| q == etag.trim_matches('"'));
            let etag = format!("W/{etag}");
            let unchanged = req
                .headers()
                .iter()
                .any(|h| h.field.equiv("If-None-Match") && h.value.as_str() == etag);
            let bytes = if unchanged {
                &[][..]
            } else if compressed {
                &ASSETS[idx][..]
            } else {
                body.as_bytes()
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
