mod history;
use super::*;
pub use history::earlier;
use rusqlite::OptionalExtension;
use std::collections::HashMap;
use std::process::{Child, Command};
const DRIVER: &str = "http://127.0.0.1:9515/session";
// The browser's temporary folder. Its processes can outlive ChromeDriver.
struct Profile(PathBuf);
impl Profile {
    fn new() -> Result<Self> {
        let dir = env::temp_dir().join(format!(
            "motorwatch-{}-{}",
            std::process::id(),
            Local::now().timestamp_micros()
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        Ok(Self(dir))
    }
    // Every browser process inherits this folder's path from ChromeDriver.
    fn in_use(&self) -> bool {
        let dir = self.0.to_string_lossy();
        let dir = dir.as_bytes();
        fs::read_dir("/proc").is_ok_and(|all| {
            all.flatten().any(|process| {
                fs::read(process.path().join("environ"))
                    .is_ok_and(|env| env.windows(dir.len()).any(|part| part == dir))
            })
        })
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        // A process that is still closing would create the folder again.
        for _ in 0..100 {
            if !self.in_use() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        for _ in 0..3 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        eprintln!("Could not clean temporary profile {}", self.0.display());
    }
}
struct Browser {
    agent: ureq::Agent,
    driver: Child,
    session: String,
    _profile: Profile,
}
impl Drop for Browser {
    fn drop(&mut self) {
        if !self.session.is_empty() {
            let _ = ureq::delete(&self.session)
                .config()
                .timeout_global(Some(Duration::from_secs(12)))
                .build()
                .call();
        }
        let _ = self.driver.kill();
        let _ = self.driver.wait();
    }
}
impl Browser {
    fn post(&self, url: &str, data: V) -> Result<V> {
        let mut v: V = self
            .agent
            .post(url)
            .config()
            .timeout_global(Some(Duration::from_secs(65)))
            .build()
            .send_json(data)?
            .body_mut()
            .read_json()?;
        Ok(v.get_mut("value").map(V::take).unwrap_or_default())
    }
    fn open() -> Result<Self> {
        let profile = Profile::new()?;
        let mut driver = Command::new("chromedriver");
        driver
            .env("TMPDIR", &profile.0)
            .env("TMP", &profile.0)
            .env("TEMP", &profile.0);
        if env::var_os("CONTAINER_BROWSER").is_some() {
            driver.env("HOME", &profile.0);
        }
        let mut b = Browser {
            agent: ureq::Agent::new_with_defaults(),
            driver: driver.arg("--port=9515").spawn()?,
            session: String::new(),
            _profile: profile,
        };
        for attempt in 0..50 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(100));
            }
            ensure!(b.driver.try_wait()?.is_none(), "ChromeDriver exited");
            if b.agent
                .get("http://127.0.0.1:9515/status")
                .config()
                .timeout_global(Some(Duration::from_secs(1)))
                .build()
                .call()
                .is_ok()
            {
                break;
            }
        }
        let mut args = vec![
            "--disable-features=BackForwardCache",
            "--disk-cache-size=16777216",
            "--blink-settings=imagesEnabled=false",
            "--headless",
            "--disable-background-networking",
            "--window-size=1280,900",
        ];
        if env::var("CONTAINER_BROWSER").is_ok() {
            args.push("--no-sandbox");
            // Docker gives /dev/shm only 64 MB.
            args.push("--disable-dev-shm-usage");
        }
        let mut options =
            json!({"args":args,"prefs":{"profile.managed_default_content_settings.images":2}});
        if env::var_os("CONTAINER_BROWSER").is_some() {
            options["binary"] = json!("/usr/lib/chromium/chromium-headless-shell");
        }
        let v = b.post(
            DRIVER,
            json!({"capabilities":{"alwaysMatch":{"browserName":"chrome","pageLoadStrategy":"eager","goog:chromeOptions":options,"timeouts":{"pageLoad":50000}}}}),
        )?;
        b.session = format!(
            "{DRIVER}/{}",
            v["sessionId"].as_str().context("Missing session")?
        );
        // Without this, some pages only lack the extra facts for estimates.
        if let Err(e) = b.post(
            &format!("{}/goog/cdp/execute", b.session),
            json!({"cmd":"Page.addScriptToEvaluateOnNewDocument",
                "params":{"source":include_str!("records.js")}}),
        ) {
            eprintln!("Results data: {e:#}");
        }
        Ok(b)
    }
    fn navigate_detail(&self, url: &str) -> Result<()> {
        ensure!(vehicle_link(url), "Invalid listing link");
        self.post(&format!("{}/url", self.session), json!({"url":url}))?;
        Ok(())
    }
    fn switch(&self, handle: &str) -> Result<()> {
        self.post(
            &format!("{}/window", self.session),
            json!({"handle":handle}),
        )?;
        Ok(())
    }
    fn details(&self, id: &str, url: &str) -> Result<V> {
        self.navigate_detail(url)?;
        self.read_details(&[(id, "")]).pop().unwrap()
    }
    // Keep one WebDriver session. Alternate tabs only while waiting for hydration.
    fn read_details(&self, tabs: &[(&str, &str)]) -> Vec<Result<V>> {
        let mut previous = vec![V::Null; tabs.len()];
        let mut values: Vec<Option<Result<V>>> = (0..tabs.len()).map(|_| None).collect();
        for (attempt, ms) in [600, 600, 400, 500, 700, 900, 1100].into_iter().enumerate() {
            thread::sleep(Duration::from_millis(ms));
            for (i, (id, handle)) in tabs.iter().enumerate() {
                if values[i].is_some() {
                    continue;
                }
                let value = (|| {
                    if !handle.is_empty() {
                        self.switch(handle)?;
                    }
                    self.post(
                        &format!("{}/execute/sync", self.session),
                        json!({"script":include_str!("details.js"),"args":[id]}),
                    )
                })();
                match value {
                    Ok(v) if attempt > 0 && v.is_object() && v == previous[i] => {
                        values[i] = Some(Ok(v))
                    }
                    Ok(v) => previous[i] = v,
                    Err(e) => values[i] = Some(Err(e)),
                }
            }
            if values.iter().all(Option::is_some) {
                break;
            }
        }
        values
            .into_iter()
            .map(|v| v.unwrap_or_else(|| Err(anyhow::anyhow!("No stable detail fields found"))))
            .collect()
    }
    fn page(&self, url: &str, found: &HashMap<String, V>) -> Result<V> {
        self.post(&format!("{}/url", self.session), json!({"url":url}))?;
        let mut view = PageView::default();
        let mut elapsed = 0;
        // The first samples keep the quickest pages at their existing pace.
        for ms in [250, 350, 600].into_iter().chain(std::iter::repeat(400)) {
            thread::sleep(Duration::from_millis(ms));
            elapsed += ms;
            let v = self.post(
                &format!("{}/execute/sync", self.session),
                json!({"script":include_str!("cards.js"),"args":[url.starts_with(BIKE_ROOT)]}),
            )?;
            if v["missing"] == true {
                return Err(UnknownVehicle.into());
            }
            if view.settled(&v, elapsed, found) {
                return Ok(v);
            }
            if elapsed >= PageView::LIMIT {
                break;
            }
        }
        anyhow::bail!("No recognizable cards at {url}. Check the search or page layout.")
    }
    // How many results a page has, or None when it does not exist. The status
    // code is no help, since Trade Me can send 200 for both.
    fn results(&self, url: &str) -> Result<Option<u64>> {
        self.post(&format!("{}/url", self.session), json!({"url":url}))?;
        for _ in 0..24 {
            thread::sleep(Duration::from_millis(250));
            let v = self.post(
                &format!("{}/execute/sync", self.session),
                json!({"script":include_str!("cards.js"),"args":[url.starts_with(BIKE_ROOT)]}),
            )?;
            if v["missing"] == true {
                return Ok(None);
            }
            if let Some(total) = v["total"].as_u64() {
                return Ok(Some(total));
            }
        }
        anyhow::bail!("Trade Me did not finish loading {url}")
    }
}

// Trade Me answered, so this is a spelling mistake and not an outage.
#[derive(Debug)]
struct UnknownVehicle;
impl std::fmt::Display for UnknownVehicle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "Trade Me has no page for this make and model. Edit the watch to fix the spelling",
        )
    }
}
impl std::error::Error for UnknownVehicle {}

fn failures_in_a_row(previous: usize, e: &anyhow::Error) -> usize {
    if e.is::<UnknownVehicle>() {
        0
    } else {
        previous + 1
    }
}
#[test]
fn only_outages_count_towards_stopping_a_run() {
    let unknown = anyhow::Error::from(UnknownVehicle);
    let outage = anyhow::anyhow!("No recognizable cards");
    assert_eq!(failures_in_a_row(1, &unknown), 0);
    assert_eq!(failures_in_a_row(1, &outage), 2);
}

// People write MX5 where Trade Me uses mx-5.
fn hyphenated(model: &str) -> Option<String> {
    let mut out = String::new();
    let mut last: Option<char> = None;
    for ch in model.trim().chars() {
        if last.is_some_and(|l| l.is_ascii_alphabetic()) && ch.is_ascii_digit() {
            out.push('-');
        }
        out.push(ch);
        last = Some(ch);
    }
    (out != model.trim()).then_some(out)
}
#[test]
fn suggests_a_hyphen_between_letters_and_digits() {
    assert_eq!(hyphenated("mx5").as_deref(), Some("mx-5"));
    assert_eq!(hyphenated("rx8").as_deref(), Some("rx-8"));
    assert_eq!(hyphenated("mx-5"), None);
    assert_eq!(hyphenated("corolla"), None);
}

#[derive(Serialize)]
pub struct Tried {
    problems: Vec<String>,
    // Unknown when Trade Me was too slow to say.
    #[serde(skip_serializing_if = "Option::is_none")]
    found: Option<u64>,
}

// Open the first page of a search to count its vehicles, and explain a make
// or model that Trade Me does not know.
pub fn try_search(f: &Filter) -> Result<Tried> {
    let make = f.make.as_deref().unwrap_or("").trim();
    let models = f.models()?;
    // Check the addresses before starting a browser.
    for model in &models {
        search(f, model, 1)?;
    }
    let browser = Browser::open()?;
    let exists = |model: &str| -> Result<Option<bool>> {
        let page = Filter {
            vehicle_type: f.vehicle_type,
            category: f.category.clone(),
            make: f.make.clone(),
            ..Filter::default()
        };
        // An unclear answer never blocks a save.
        Ok(browser
            .results(&search(&page, model, 1)?)
            .ok()
            .map(|n| n.is_some()))
    };
    let started = std::time::Instant::now();
    let mut problems = Vec::new();
    let mut found = Some(0);
    for model in models {
        if started.elapsed() > Duration::from_secs(10) {
            found = None;
            break;
        }
        match browser.results(&search(f, model, 1)?) {
            Ok(Some(n)) => found = found.map(|total| total + n),
            Err(_) => found = None,
            Ok(None) => {
                found = None;
                if f.motorcycle() || model.is_empty() || exists("")? == Some(false) {
                    problems.push(format!("Trade Me has no make called “{make}”."));
                    break;
                }
                let better = match hyphenated(model) {
                    Some(name) if exists(&name)? == Some(true) => format!(" Try “{name}”."),
                    _ => String::new(),
                };
                problems.push(format!(
                    "Trade Me has no {make} model called “{model}”.{better}"
                ));
            }
        }
    }
    Ok(Tried { problems, found })
}

// Decides when a search page has stopped changing. Times are in milliseconds
// after navigation.
#[derive(Default)]
struct PageView {
    last: V,
    since: u64,
}
impl PageView {
    const LIMIT: u64 = 12_000;
    const UNCERTAIN: u64 = 2_000;
    fn settled(&mut self, v: &V, elapsed: u64, found: &HashMap<String, V>) -> bool {
        if self.last != *v {
            self.last = v.clone();
            self.since = elapsed;
            return false;
        }
        if v["loading"] == true {
            return false;
        }
        let ids: std::collections::HashSet<_> = v["cards"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|card| card["id"].as_str())
            .collect();
        let new = ids.iter().filter(|id| !found.contains_key(**id)).count();
        let more = v["next"] == true;
        // The last page completes the search total together with earlier pages.
        if !ids.is_empty() && (more || v["total"] == (found.len() + new) as u64) {
            return true;
        }
        if elapsed - self.since < Self::UNCERTAIN {
            return false;
        }
        // A zero counter also appears while a page loads. Accept an empty
        // search only at the end of the window.
        !ids.is_empty() || (v["total"] == 0 && !more && elapsed >= Self::LIMIT)
    }
}
#[test]
fn search_pages_settle_only_when_complete_or_long_unchanged() {
    let view = |ids: &[&str], total: V, next: bool, loading: bool| {
        let cards: Vec<_> = ids.iter().map(|id| json!({"id":id})).collect();
        json!({"cards":cards,"total":total,"next":next,"loading":loading})
    };
    // Return when a page that shows `v` from the first sample is accepted.
    let accepted = |v: &V, found: &[&str]| {
        let found = found.iter().map(|id| ((*id).to_owned(), V::Null)).collect();
        let mut page = PageView::default();
        (1..=30)
            .map(|n| n * 400)
            .find(|elapsed| page.settled(v, *elapsed, &found))
    };
    let first = view(&["a", "b"], json!(3), true, false);
    assert_eq!(accepted(&first, &[]), Some(800));
    let last = view(&["c"], json!(3), false, false);
    assert_eq!(accepted(&last, &["a", "b"]), Some(800));
    // Neither a missing vehicle nor a repeated one completes the total.
    assert_eq!(accepted(&last, &["a"]), Some(2400));
    let repeated = view(&["b", "b"], json!(4), false, false);
    assert_eq!(accepted(&repeated, &["a", "b"]), Some(2400));
    let empty = view(&[], json!(0), false, false);
    assert_eq!(accepted(&empty, &[]), Some(PageView::LIMIT));
    assert_eq!(accepted(&view(&[], V::Null, false, false), &[]), None);
    assert_eq!(accepted(&view(&["a"], json!(1), false, true), &[]), None);
    // A change restarts the wait.
    let mut page = PageView::default();
    let none = HashMap::new();
    let short = view(&["a"], json!(2), false, false);
    assert!(!page.settled(&short, 400, &none));
    assert!(!page.settled(&view(&["a", "b"], json!(2), false, false), 800, &none));
    assert!(page.settled(&view(&["a", "b"], json!(2), false, false), 1200, &none));
}
fn append_query(url: &mut String, key: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    url.push_str(&format!("&{key}="));
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
}

fn path_slug(value: &str) -> String {
    value.to_lowercase().replace(' ', "-")
}

pub(super) fn search(f: &Filter, model: &str, page: u64) -> Result<String> {
    let make = f.make.as_deref().unwrap_or("");
    let opts = &f.options;
    for (min, max, label) in [
        (f.engine_size_min, f.engine_size_max, "engine size"),
        (opts.seats_min, opts.seats_max, "seats"),
        (opts.doors_min, opts.doors_max, "doors"),
        (opts.engine_hours_min, opts.engine_hours_max, "engine hours"),
    ] {
        ensure!(
            !matches!((min,max),(Some(a),Some(b)) if a>b),
            "Minimum {label} exceeds maximum"
        );
    }
    ensure!(
        !matches!((opts.odometer_min,f.max_kms),(Some(a),Some(b)) if i64::from(a)>b),
        "Minimum km exceeds maximum"
    );
    ensure!(
        !matches!((f.year_min,f.year_max),(Some(a),Some(b)) if a>b),
        "Earliest year exceeds latest year"
    );
    let style = f.category.as_deref().unwrap_or("");
    let make_query = f.motorcycle() && style.is_empty();
    let (root, slugs) = if f.motorcycle() {
        (
            BIKE_ROOT.trim_end_matches('/'),
            [style, if make_query { "" } else { make }],
        )
    } else {
        ("https://www.trademe.co.nz/a/motors/cars", [make, model])
    };
    let mut url = root.to_string();
    for slug in slugs {
        ensure!(
            slug.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_ ".contains(c)),
            "Use only letters, numbers, spaces and hyphens in the make and model"
        );
        if !slug.is_empty() {
            url.push('/');
            url.push_str(&path_slug(slug))
        }
    }
    url += &format!("/search?auto_category_jump=false&page={page}");
    if make_query {
        append_query(&mut url, "make", &make.to_lowercase());
    }
    for (key, val) in [
        ("year_min", f.year_min),
        ("odometer_max", f.max_kms),
        ("price_min", f.min_price),
        ("price_max", f.max_price),
        ("user_region", f.region_id),
    ] {
        if let Some(n) = val {
            url += &format!("&{key}={n}")
        }
    }
    let keywords = if f.motorcycle() {
        model
    } else {
        opts.keywords.as_deref().unwrap_or("")
    };
    append_query(&mut url, "search_string", keywords);
    for (key, val) in [
        ("year_max", f.year_max),
        ("engine_size_min", f.engine_size_min.map(i64::from)),
        ("engine_size_max", f.engine_size_max.map(i64::from)),
        ("user_district", f.district_id.map(i64::from)),
        ("odometer_min", opts.odometer_min.map(i64::from)),
    ] {
        if let Some(n) = val {
            url += &format!("&{key}={n}");
        }
    }
    if opts.special_offer {
        url += "&special_offer=true";
    }
    for fuel in &opts.fuel_type {
        append_query(&mut url, "fuel_type", fuel);
    }
    if f.motorcycle() {
        if f.lams_approved == Some(true) {
            url += "&lams_approved=true";
        }
        for (key, val) in [
            ("engine_hours_min", opts.engine_hours_min),
            ("engine_hours_max", opts.engine_hours_max),
        ] {
            if let Some(n) = val {
                url += &format!("&{key}={n}");
            }
        }
    } else {
        for (key, val) in [
            ("seats_min", opts.seats_min),
            ("seats_max", opts.seats_max),
            ("doors_min", opts.doors_min),
            ("doors_max", opts.doors_max),
            ("safety_rating", opts.safety_rating),
        ] {
            if let Some(n) = val {
                url += &format!("&{key}={n}");
            }
        }
        if opts.four_wheel_drive {
            url += "&4wd=true";
        }
        if opts.background_check {
            url += "&background_check=true";
        }
        if let Some(value) = &opts.transmission {
            append_query(&mut url, "transmission", value);
        }
        if let Some(value) = &opts.import_history {
            append_query(&mut url, "import_history", value);
        }
        for (key, values) in [
            ("vehicle_condition", &opts.vehicle_condition),
            ("vehicle_availability", &opts.vehicle_availability),
            ("body_style", &opts.body_style),
            ("colour", &opts.colour),
        ] {
            for value in values {
                append_query(&mut url, key, value);
            }
        }
    }
    if let Some(k) = f.kind() {
        url += &format!("&listed_as={k}")
    }
    Ok(url)
}
// Only reconcile the subset described by a verified complete result.
fn reconcile(
    tx: &Connection,
    cars: &HashMap<String, V>,
    scopes: &[(Filter, String)],
    now: &str,
    checks: &history::Checks,
) -> Result<usize> {
    if scopes.is_empty() {
        return Ok(0);
    }
    let mut plates = HashMap::new();
    let mut photos = HashMap::new();
    let mut distances = std::collections::BTreeMap::new();
    for (id, v) in cars {
        if let Some(p) = v["specs"]["Number plate"].as_str().and_then(history::plate) {
            plates.entry(p).or_insert_with(Vec::new).push(id);
        }
        if let Some(p) = v["photo"].as_str() {
            photos.entry(p).or_insert_with(Vec::new).push(id);
        }
        if let Some(k) = v["km"].as_i64() {
            distances.entry(k).or_insert_with(Vec::new).push(id);
        }
    }
    let mut closed = 0;
    let mut seen = std::collections::HashSet::new();
    let mut expire = tx.prepare(
        "UPDATE listings SET expired_at=?,relisted_as=? WHERE listing_id=? AND expired_at IS NULL",
    )?;
    let mut inherit =
        tx.prepare("INSERT OR IGNORE INTO sent SELECT filter,?1,price FROM sent WHERE id=?2")?;
    // A relisting starts after its original was last seen. Sellers also reuse
    // photos across listings that are up at the same time.
    let mut started_later =
        tx.prepare("SELECT coalesce(date_scraped>?2,1) FROM listings WHERE listing_id=?1")?;
    let columns = "SELECT listing_id,year,kilometres,price,location,photo,canonical_make,canonical_model,CASE WHEN json_valid(specs) THEN json_extract(specs,'$.\"Number plate\"') END,vehicle_type,make,model,last_seen FROM listings WHERE expired_at IS NULL";
    // A complete Trade Me search covers only the requested raw slugs.
    enum Coverage<'a> {
        Market(&'a str, &'a str, &'a str),
        Confirmed(&'a str, &'a Option<String>),
    }
    let markets = scopes.iter().filter_map(|(f, model)| {
        if history::filtered(f, model) {
            return None;
        }
        let kind = f.vehicle_type.as_str();
        let make = f.make.as_deref().unwrap_or("");
        seen.insert((kind, make, model))
            .then_some(Coverage::Market(kind, make, model))
    });
    // Only feed confirmed closures into the same relisting matcher used for
    // complete, unrestricted markets.
    let confirmed = checks
        .iter()
        .filter_map(|(id, (stamp, closed))| closed.then_some(Coverage::Confirmed(id, stamp)));
    for batch in markets.chain(confirmed) {
        let (predicate, values) = match batch {
            Coverage::Market(kind, make, model) => {
                let (make, model) = if kind == "car" {
                    (path_slug(make), path_slug(model))
                } else {
                    (make.to_owned(), model.to_owned())
                };
                let mut values = vec![Some(kind.to_owned())];
                let predicate = match (make.is_empty(), model.is_empty()) {
                    (true, true) => "vehicle_type=?",
                    (false, true) => "vehicle_type=? AND make=? COLLATE NOCASE",
                    (true, false) => "vehicle_type=? AND model=? COLLATE NOCASE",
                    (false, false) => {
                        "vehicle_type=? AND make=? COLLATE NOCASE AND model=? COLLATE NOCASE"
                    }
                };
                values.extend(
                    [make, model]
                        .into_iter()
                        .filter(|v| !v.is_empty())
                        .map(Some),
                );
                (predicate, values)
            }
            Coverage::Confirmed(id, stamp) => (
                "listing_id=? AND last_seen IS ?",
                vec![Some(id.to_owned()), stamp.clone()],
            ),
        };
        let mut stmt = tx.prepare_cached(&format!("{columns} AND {predicate}"))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(values))?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            if cars.contains_key(&id) {
                continue;
            }
            let year: Option<i64> = r.get(1)?;
            let km: Option<i64> = r.get(2)?;
            let price: Option<i64> = r.get(3)?;
            let location: Option<String> = r.get(4)?;
            let photo: Option<String> = r.get(5)?;
            let make: String = r.get::<_, Option<String>>(6)?.unwrap_or_default();
            let model: String = r.get::<_, Option<String>>(7)?.unwrap_or_default();
            let plate = r
                .get::<_, Option<String>>(8)?
                .and_then(|p| history::plate(&p));
            let bike = r.get::<_, String>(9)? == "motorcycle";
            let raw_make = r.get_ref(10)?.as_str().unwrap_or("");
            let raw_model = r.get_ref(11)?.as_str().unwrap_or("");
            // Every match must share a plate, photo, or odometer within five km.
            // Deduplicate IDs before the ambiguity check when several keys agree.
            let mut candidates = std::collections::HashSet::new();
            if let Some(ids) = plate.as_ref().and_then(|p| plates.get(p)) {
                candidates.extend(ids.iter().copied());
            }
            if let Some(ids) = photo.as_deref().and_then(|p| photos.get(p)) {
                candidates.extend(ids.iter().copied());
            }
            if let Some(k) = km.filter(|k| *k > 1000) {
                for (_, ids) in distances.range(k.saturating_sub(5)..=k.saturating_add(5)) {
                    candidates.extend(ids.iter().copied());
                }
            }
            let last_seen: Option<String> = r.get(12)?;
            let mut later = Vec::new();
            for id in candidates {
                if started_later.query_row(params![id, last_seen], |r| r.get(0))? {
                    later.push(id);
                }
            }
            let mut possible = later
                .into_iter()
                .map(|id| (id, &cars[id]))
                .filter(|(_, v)| {
                    if bike != v["url"].as_str().is_some_and(|u| u.starts_with(BIKE_ROOT))
                        || year != v["year"].as_i64()
                        || !make.eq_ignore_ascii_case(&vehicle::compact(
                            v["make"].as_str().unwrap_or(""),
                        ))
                    {
                        return false;
                    }
                    let candidate = v["model"].as_str().unwrap_or("");
                    let comparable = vehicle::canonical(bike, &make, candidate);
                    if make.is_empty()
                        || model.is_empty()
                        || !model.eq_ignore_ascii_case(&comparable)
                    {
                        return false;
                    }
                    let other = v["specs"]["Number plate"].as_str().and_then(history::plate);
                    if let Some((a, b)) = plate.as_ref().zip(other) {
                        return *a == b;
                    }
                    if location
                        .as_deref()
                        .zip(v["location"].as_str())
                        .is_some_and(|(a, b)| a != b)
                    {
                        return false;
                    }
                    let same_photo = photo.is_some() && photo.as_deref() == v["photo"].as_str();
                    // A spelling change alone cannot transfer a car's alert history.
                    // Require a matching plate (above) or photo across different slugs.
                    if !bike
                        && (!raw_make.eq_ignore_ascii_case(v["make"].as_str().unwrap_or(""))
                            || !raw_model.eq_ignore_ascii_case(candidate))
                    {
                        return same_photo && photo.as_deref().is_some_and(|p| !p.is_empty());
                    }
                    let mileage = km
                        .zip(v["km"].as_i64())
                        .is_some_and(|(a, b)| a > 1000 && a % 100 != 0 && (a - b).abs() <= 5);
                    let close_price = price
                        .zip(v["price"].as_i64())
                        .is_some_and(|(a, b)| a > 0 && (a - b).abs() <= a / 20);
                    same_photo
                        || (mileage && close_price)
                        || (km.is_some_and(|x| x > 1000)
                            && km == v["km"].as_i64()
                            && price.is_some()
                            && price == v["price"].as_i64())
                });
            let target = possible
                .next()
                .map(|(id, _)| id)
                .filter(|_| possible.next().is_none());
            closed += expire.execute(params![now, target, id])?;
            if let Some(new_id) = target {
                inherit.execute(params![new_id, id])?;
            }
        }
    }
    Ok(closed)
}
fn save(
    c: &mut Connection,
    cars: HashMap<String, V>,
    scopes: &[(Filter, String)],
) -> Result<String> {
    history::init(c)?;
    save_checked(c, cars, scopes, &[], &history::Checks::new())
}
// Save sightings and close missing listings as one unit.
fn save_checked(
    c: &mut Connection,
    cars: HashMap<String, V>,
    scopes: &[(Filter, String)],
    sources: &[Source],
    checks: &history::Checks,
) -> Result<String> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let now = timestamp();
    let added = upsert(&tx, &cars.iter().collect::<Vec<_>>(), &now, false)?;
    let closed = settle(&tx, &cars, scopes, sources, checks, &now)?;
    deals::materialized::release(&tx, cars.keys(), &now)?;
    tx.commit()?;
    Ok(format!(
        "{} listings seen, {added} new, {closed} closed · {} searches verified",
        cars.len(),
        scopes.len()
    ))
}

type Source = (Filter, std::collections::HashSet<String>, String);

fn timestamp() -> String {
    Local::now()
        .naive_local()
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

// Publish vehicles while a search is still running. New listings stay out of
// alerts until `finish` has compared them with the ones that disappeared.
fn save_sightings(c: &mut Connection, cars: &[(&String, &V)], now: &str) -> Result<usize> {
    let started = std::time::Instant::now();
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let added = upsert(&tx, cars, now, true)?;
    publish(tx)?;
    activity::saved(started.elapsed());
    Ok(added)
}

fn finish(
    c: &mut Connection,
    cars: &HashMap<String, V>,
    scopes: &[(Filter, String)],
    sources: &[Source],
    checks: &history::Checks,
    now: &str,
    matched: &std::collections::HashSet<String>,
) -> Result<usize> {
    let started = std::time::Instant::now();
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let closed = settle(&tx, cars, scopes, sources, checks, now)?;
    deals::materialized::release(&tx, matched, now)?;
    publish(tx)?;
    activity::saved(started.elapsed());
    Ok(closed)
}

pub fn publish(tx: rusqlite::Transaction) -> Result<()> {
    let revision = inventory(&tx)?;
    tx.commit()?;
    INVENTORY.store(revision, Ordering::Release);
    Ok(())
}

fn settle(
    tx: &Connection,
    cars: &HashMap<String, V>,
    scopes: &[(Filter, String)],
    sources: &[Source],
    checks: &history::Checks,
    now: &str,
) -> Result<usize> {
    history::record(tx, sources)?;
    for id in checks.keys() {
        tx.execute(
            "INSERT OR REPLACE INTO closure_checks VALUES(?,unixepoch())",
            [id],
        )?;
    }
    let closed = reconcile(tx, cars, scopes, now, checks)?;
    history::link_plates(tx)?;
    Ok(closed)
}

fn upsert(tx: &Connection, cars: &[(&String, &V)], now: &str, hold: bool) -> Result<usize> {
    let mut added = 0;
    // Once this write alone forces a full reload, nobody can consume more IDs
    // from this transaction. Never pause market tracking or external writers.
    let interval = browse::LOG_SIZE as usize + 1;
    let revision = || {
        tx.query_row("SELECT listings FROM read_revisions", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let initial = (cars.len() > interval).then(revision).transpose()?;
    let mut paused = false;
    {
        // Avoid touching price/history indexes when only the sighting changed.
        // NULL optional card fields retain the last known detail, as in the full update.
        let mut seen = tx.prepare(
            "UPDATE listings SET is_new=(is_new AND last_seen IS ?15),last_seen=?15
         WHERE listing_id=?16 AND ?1 IS NULL AND expired_at IS NULL AND relisted_as IS NULL
         AND photo IS coalesce(?2,photo) AND location IS coalesce(?3,location)
         AND fuel IS coalesce(?4,fuel) AND engine IS coalesce(?5,engine)
         AND title IS ?6 AND price IS ?7 AND kilometres IS ?8 AND year IS ?9
         AND make IS ?10 AND model IS ?11 AND url IS ?12 AND listed_as IS coalesce(?13,listed_as) AND region_id IS coalesce(?14,region_id)
         AND facts IS coalesce(?17,facts)",
        )?;
        let mut insert=tx.prepare("INSERT INTO listings(listing_id,date_scraped,last_seen,is_new,specs,details_at,
            photo,location,fuel,engine,title,price,kilometres,year,make,model,url,listed_as,region_id,facts,photos,description,photos_due_at)
            SELECT ?16,?15,?15,1,json_patch('{}',coalesce(?1,?20)),CASE WHEN ?1 IS NOT NULL THEN unixepoch() END,
            ?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?17,?18,?19,
            CASE WHEN ?1 IS NOT NULL THEN unixepoch()+CASE WHEN ?18 IS NULL THEN 86400 ELSE 2592000 END END
            WHERE NOT EXISTS (SELECT 1 FROM listings WHERE listing_id=?16)")?;
        let mut update=tx.prepare("UPDATE listings SET
        photos_due_at=CASE WHEN ?1 IS NOT NULL THEN unixepoch()+CASE WHEN ?18 IS NULL THEN 86400 ELSE 2592000 END
            WHEN photo IS NOT coalesce(?2,photo) THEN 0 ELSE photos_due_at END,
        photos=CASE WHEN photo IS NOT coalesce(?2,photo) THEN ?18 ELSE coalesce(?18,photos) END,
        description=coalesce(?19,description),facts=coalesce(?17,facts),
        specs=CASE WHEN coalesce(?1,?20) IS NULL THEN specs
            ELSE json_patch(iif(json_valid(specs),specs,'{}'),coalesce(?1,?20)) END,
        details_at=CASE WHEN ?1 IS NOT NULL THEN unixepoch()
            WHEN kilometres IS NOT ?8 THEN NULL ELSE details_at END,
        photo=coalesce(?2,photo),location=coalesce(?3,location),fuel=coalesce(?4,fuel),engine=coalesce(?5,engine),
        relisted_as=NULL,title=?6,price=?7,kilometres=?8,year=?9,make=?10,model=?11,url=?12,listed_as=coalesce(?13,listed_as),
        region_id=coalesce(?14,region_id),is_new=(is_new AND last_seen IS ?15),last_seen=?15,expired_at=NULL WHERE listing_id=?16")?;
        let mut wait = tx.prepare("INSERT OR IGNORE INTO awaiting_match VALUES(?)")?;
        for (i, (id, v)) in cars.iter().enumerate() {
            if let Some(start) = initial
                && !paused
                && i != 0
                && i.is_multiple_of(interval)
                && revision()? - start > browse::LOG_SIZE
            {
                tx.execute("INSERT INTO projection_paused VALUES(1)", [])?;
                paused = true;
            }
            let values = params![
                (v["fresh"] == true).then(|| v["specs"].to_string()),
                v["photo"].as_str(),
                v["location"].as_str(),
                v["fuel"].as_str(),
                v["engine"].as_str(),
                v["title"].as_str(),
                v["price"].as_i64(),
                v["km"].as_i64(),
                v["year"].as_i64(),
                v["make"].as_str(),
                v["model"].as_str(),
                v["url"].as_str(),
                v["kind"].as_str(),
                v["region"].as_i64(),
                now,
                id,
                v["facts"].as_object().map(|_| v["facts"].to_string()),
                v["photos"].as_array().map(|_| v["photos"].to_string()),
                v["description"].as_str(),
                // Known before the vehicle's own page is read.
                (v["specs"]["Condition"].as_str()).map(|c| json!({"Condition":c}).to_string())
            ];
            if seen.execute(&values[..17])? == 0 {
                if insert.execute(values)? == 1 {
                    added += 1;
                    if hold {
                        wait.execute([id])?;
                    }
                } else {
                    update.execute(values)?;
                }
            }
        }
    }
    if paused {
        tx.execute("DELETE FROM projection_paused", [])?;
    }
    Ok(added)
}
// When a vehicle's own page was last read, or zero if it changed since. NULL
// when the stored details are good enough. Vehicles stored before descriptions
// were collected are read once more, and missing galleries again after a day.
const DETAILS_DUE: &str = "SELECT specs,
    CASE WHEN details_at IS NULL OR kilometres IS NOT ?2 OR photo IS NOT coalesce(?3,photo) OR photos_due_at=0 THEN 0
    WHEN description IS NULL OR details_at<=unixepoch()-2592000
        OR coalesce(photos_due_at,details_at+86400)<=min(unixepoch(),details_at+86400) THEN details_at END
    FROM listings WHERE listing_id=?1 AND (details_at IS NOT NULL OR photos_due_at IS NOT NULL)";

// The vehicle pages to read. Only new vehicles can hold back messages.
#[derive(Default)]
struct Pending {
    new: Vec<String>,
    // With the time of the last reading.
    known: Vec<(i64, String)>,
}
impl Pending {
    // The vehicles that changed and then the oldest details. Vehicles found
    // together also grow old together, so spread them over several checks.
    fn refresh(mut self, seen: usize) -> Vec<String> {
        self.known.sort_unstable();
        let most = (seen / 20).max(20);
        self.known.into_iter().take(most).map(|v| v.1).collect()
    }
}

// Apply stored specifications to new sightings and note the vehicles whose
// details are missing or stale. Run this before saving, while the previous
// mileage and photo are still stored.
fn restore_details(
    c: &Connection,
    cars: &mut HashMap<String, V>,
    ids: &[String],
    pending: &mut Pending,
) -> Result<()> {
    let mut lookup = c.prepare_cached(DETAILS_DUE)?;
    for id in ids {
        let card = cars.get_mut(id).context("Unknown listing")?;
        let stored: Option<(String, Option<i64>)> = lookup
            .query_row(
                params![id, card["km"].as_i64(), card["photo"].as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((specs, due)) = stored {
            // Keep these until the page is read again. A title alone could
            // move a motorcycle into another market.
            card["specs"] = serde_json::from_str(&specs)?;
            pending.known.extend(due.map(|at| (at, id.clone())));
        } else {
            pending.new.push(id.clone());
        }
        complete(card);
    }
    Ok(())
}

// Fill in what the results page and the vehicle's own page say together.
fn complete(card: &mut V) {
    let bike = card["url"]
        .as_str()
        .is_some_and(|url| url.starts_with(BIKE_ROOT));
    if let Some(condition) = valuation::Condition::read(
        bike,
        &card["facts"],
        card["year"].as_i64().unwrap_or(0),
        card["km"].as_i64(),
        valuation::now_year(),
    ) {
        card["specs"]["Condition"] = json!(condition.name());
    }
    if bike && card["specs"]["Model"].is_string() {
        card["model"] = card["specs"]["Model"].clone();
    }
}

#[derive(Default)]
struct Enriched {
    fresh: usize,
    missing: usize,
    // Pages that failed in a row.
    failed: usize,
}
impl Enriched {
    fn stopped(&self) -> bool {
        self.failed >= 4
    }
}

fn enrich(
    browser: &Browser,
    cars: &mut HashMap<String, V>,
    pending: &[String],
    label: &str,
    mut save: impl FnMut(&[(&String, &V)]) -> Result<()>,
) -> Result<Enriched> {
    let mut read = Enriched::default();
    let mut handles = Vec::new();
    if pending.len() > 1 {
        // The original search tab can be reused after coverage is recorded.
        if let Ok(current) = browser
            .agent
            .get(format!("{}/window", browser.session))
            .call()
            .and_then(|mut r| r.body_mut().read_json::<V>())
            && let Some(first) = current["value"].as_str()
        {
            handles.push(first.to_owned());
            for _ in 1..pending.len().min(3) {
                let Ok(new) = browser.post(
                    &format!("{}/window/new", browser.session),
                    json!({"type":"tab"}),
                ) else {
                    break;
                };
                let Some(handle) = new["handle"].as_str() else {
                    break;
                };
                handles.push(handle.to_owned());
            }
        }
    }
    for batch in pending.chunks(handles.len().max(1)) {
        if read.stopped() {
            read.missing += batch.len();
            continue;
        }
        activity::report(
            format!(
                "{label} · {} of {}",
                read.fresh + read.missing + 1,
                pending.len()
            ),
            read.fresh + read.missing,
            pending.len(),
        );
        let url = |id: &String| cars[id]["url"].as_str().unwrap_or("");
        let mut answers = Vec::new();
        if batch.len() == 1 {
            let id = &batch[0];
            answers.push((id, browser.details(id, url(id))));
        } else {
            let mut tabs = Vec::new();
            for (id, handle) in batch.iter().zip(&handles) {
                match browser
                    .switch(handle)
                    .and_then(|_| browser.navigate_detail(url(id)))
                {
                    Ok(()) => tabs.push((id.as_str(), handle.as_str())),
                    Err(e) => answers.push((id, Err(e))),
                }
            }
            if !tabs.is_empty() {
                let results = browser.read_details(&tabs);
                for ((id, _), result) in tabs.into_iter().zip(results) {
                    answers.push((batch.iter().find(|key| key.as_str() == id).unwrap(), result));
                }
            }
        }
        let mut ready = Vec::new();
        for (id, result) in answers {
            match result {
                Ok(mut specs) => {
                    let card = cars.get_mut(id).unwrap();
                    if let Some(photos) = specs.as_object_mut().and_then(|s| s.remove("_photos")) {
                        card["photos"] = photos;
                    }
                    if let Some(text) = specs.as_object_mut().and_then(|s| s.remove("_description"))
                    {
                        card["description"] = text;
                    }
                    card["specs"] = specs;
                    card["fresh"] = json!(true);
                    complete(card);
                    ready.push(id);
                    read.fresh += 1;
                    read.failed = 0;
                }
                Err(e) => {
                    eprintln!("Listing {id}: {e}");
                    read.failed += 1;
                    read.missing += 1;
                }
            }
        }
        if !ready.is_empty() {
            let rows: Vec<_> = ready.iter().map(|id| (*id, &cars[*id])).collect();
            save(&rows)?;
        }
    }
    Ok(read)
}
#[derive(Default)]
struct Found {
    cards: HashMap<String, V>,
    pages: u64,
    total: Option<u64>,
    // The page limit ended the search before its last page.
    cut_short: bool,
    // Every result was read, so listings missing from it have disappeared.
    verified: bool,
}

// On failure, `found` keeps the vehicles from the pages already read.
fn read_search(
    browser: &Browser,
    f: &Filter,
    model: &str,
    limit: u64,
    found: &mut Found,
    report: impl Fn(u64, usize),
    mut save: impl FnMut(HashMap<String, V>) -> Result<()>,
) -> Result<()> {
    let mut total = None;
    let mut consistent = true;
    let mut terminal = false;
    for page in 1..=limit {
        found.pages = page;
        report(page, found.cards.len());
        let mut v = browser.page(&search(f, model, page)?, &found.cards)?;
        if page == 1 {
            total = v["total"].as_u64();
            found.total = total;
        }
        consistent &= total == v["total"].as_u64();
        let before = found.cards.len();
        let mut cards = HashMap::new();
        for mut card in v["cards"]
            .as_array_mut()
            .context("Invalid cards")?
            .drain(..)
        {
            card["region"] = json!(f.region_id);
            if card["kind"].is_null() {
                card["kind"] = json!(f.kind())
            }
            let id = card["id"].as_str().context("Missing ID")?.to_owned();
            cards.insert(id, card);
        }
        found.cards.extend(cards.clone());
        save(cards)?;
        terminal = v["next"] != true;
        if terminal || (page > 1 && before == found.cards.len()) {
            break;
        }
    }
    found.cut_short = !terminal && total.is_none_or(|n| n > found.cards.len() as u64);
    if terminal && consistent && total == Some(found.cards.len() as u64) {
        // Independently confirm an empty search before using it to expire history.
        found.verified = if found.cards.is_empty() {
            let check = browser.page(&search(f, model, 1)?, &found.cards)?;
            check["total"] == 0
                && check["next"] != true
                && check["cards"].as_array().is_some_and(Vec::is_empty)
        } else {
            true
        };
    }
    Ok(())
}

// Add one search's cards to the run. The first sighting wins, so overlapping
// searches cannot rewrite a listing twice. A later search can only supply the
// region or sale type that the first could not tell.
fn merge(cars: &mut HashMap<String, V>, cards: HashMap<String, V>) -> (Vec<String>, Vec<String>) {
    use std::collections::hash_map::Entry;
    let mut new = Vec::new();
    let mut completed = Vec::new();
    for (id, mut card) in cards {
        match cars.entry(id) {
            Entry::Vacant(entry) => {
                new.push(entry.key().clone());
                entry.insert(card);
            }
            Entry::Occupied(mut entry) => {
                let mut changed = false;
                for key in ["region", "kind"] {
                    if entry.get()[key].is_null() && !card[key].is_null() {
                        entry.get_mut()[key] = card[key].take();
                        changed = true;
                    }
                }
                if changed {
                    completed.push(entry.key().clone());
                }
            }
        }
    }
    (new, completed)
}

// Calls `ready` when new vehicles can be reported. What follows only keeps
// stored details and estimates fresh.
pub fn collect(
    c: &mut Connection,
    filters: Vec<Filter>,
    limit: u64,
    ready: impl FnOnce(),
) -> Result<String> {
    // Two failures in a row suggest a problem with the site or browser.
    // Stop there instead of sending it every remaining search.
    const MAX_CONSECUTIVE_FAILURES: usize = 2;
    activity::stage("browser");
    history::init(c)?;
    let mut plan = Vec::new();
    for f in &filters {
        f.check_attributes()?;
        plan.extend(f.models()?.into_iter().map(|model| (f, model)));
    }
    let browser = Browser::open()?;
    activity::stage("searches");
    let now = timestamp();
    let mut cars = HashMap::new();
    let mut scopes = vec![];
    let mut sources: Vec<Source> = Vec::new();
    let mut pending = Pending::default();
    let mut added = 0;
    let mut failures = Vec::new();
    // A failed search cannot tell whether a new listing replaced an old one.
    let mut matched = std::collections::HashSet::new();
    let mut consecutive = 0;
    let mut checks = Checked::default();
    let mut pace = valuation::Pace::new();
    for (i, (f, model)) in plan.iter().enumerate() {
        if consecutive == MAX_CONSECUTIVE_FAILURES {
            failures.push(format!("{} more not tried", plan.len() - i));
            for (f, _) in &plan[i..] {
                checks.add(
                    f,
                    0,
                    Some("Not checked, because Trade Me stopped answering".into()),
                );
            }
            break;
        }
        let label = format!("{} {model}", f.name);
        let label = label.trim();
        let started = std::time::Instant::now();
        let mut found = Found::default();
        let known = cars.len();
        let report = |page, n| {
            activity::report(
                format!(
                    "{label} · page {page} of up to {limit} · {} vehicles found",
                    known + n
                ),
                i,
                plan.len(),
            )
        };
        let mut store = |cards| {
            let (mut changed, completed) = merge(&mut cars, cards);
            restore_details(c, &mut cars, &changed, &mut pending)?;
            changed.extend(completed);
            if !changed.is_empty() {
                let rows: Vec<_> = changed.iter().map(|id| (id, &cars[id])).collect();
                added += save_sightings(c, &rows, &now)?;
                pace.update(c);
            }
            Ok(())
        };
        // A page that cannot be stored ends the check. It says nothing about Trade Me.
        let mut unsaved = None;
        let outcome = read_search(&browser, f, model, limit, &mut found, report, |cards| {
            store(cards).map_err(|e| {
                unsaved = Some(e);
                anyhow::anyhow!("Could not save the results")
            })
        });
        if let Some(e) = unsaved {
            return Err(e);
        }
        let problem = match &outcome {
            Err(e) => Some(format!("{e:#}")),
            Ok(()) if found.cut_short => Some(format!(
                "Read {} of {} vehicles. Narrow this watch or read more pages",
                found.cards.len(),
                found.total.map_or("more".into(), |n| n.to_string())
            )),
            Ok(()) => None,
        };
        activity::searched(json!({
            "watch":f.key(),"name":f.name,"model":model,"pages":found.pages,
            "vehicles":found.cards.len(),"ms":started.elapsed().as_millis() as u64,"problem":problem
        }));
        checks.add(f, found.cards.len(), problem);
        if outcome.is_ok() {
            matched.extend(found.cards.keys().cloned());
        }
        sources.push((
            (*f).clone(),
            found.cards.into_keys().collect(),
            (*model).to_owned(),
        ));
        match outcome {
            Ok(()) => {
                consecutive = 0;
                if found.verified {
                    scopes.push(((*f).clone(), (*model).to_owned()));
                }
            }
            Err(e) => {
                eprintln!("Search {label}: {e:#}");
                consecutive = failures_in_a_row(consecutive, &e);
                failures.push(format!("{label}: {e:#}"));
            }
        }
    }
    checks.save(c, &now)?;
    ensure!(
        failures.is_empty() || !cars.is_empty() || !scopes.is_empty(),
        "{}",
        failures.join(" · ")
    );
    // Send nothing more to a site that is failing. The next run fetches
    // whatever is still missing.
    let halted = consecutive == MAX_CONSECUTIVE_FAILURES;
    if halted {
        pending = Pending::default();
    }
    activity::stage("details");
    let mut save = |c: &mut Connection, rows: &[(&String, &V)]| {
        save_sightings(c, rows, &now)?;
        pace.update(c);
        Ok(())
    };
    let new = std::mem::take(&mut pending.new);
    let mut read = enrich(&browser, &mut cars, &new, "Vehicle details", |rows| {
        save(c, rows)
    })?;
    activity::stage("closures");
    activity::report("Checking for closed listings".into(), 0, 0);
    let checks = if halted {
        history::Checks::new()
    } else {
        history::check_missing(c, &cars, &scopes, |id, url| {
            browser.confirmed_closed(id, url)
        })?
    };
    activity::stage("matching");
    let closed = finish(c, &cars, &scopes, &sources, &checks, &now, &matched)?;
    let matches = matched_count(&cars, &sources);
    activity::stage("values");
    valuation::update(c);
    ready();
    if !halted {
        if !read.stopped() {
            activity::stage("details");
            let known = pending.refresh(cars.len());
            let label = "Refreshing details";
            let more = enrich(&browser, &mut cars, &known, label, |rows| save(c, rows))?;
            read.fresh += more.fresh;
            read.missing += more.missing;
        }
        activity::stage("market");
        survey(c, &browser, &plan, limit);
    }
    activity::stage("values");
    valuation::update(c);
    activity::stage("cleanup");
    drop(browser);
    eprintln!("scraper timings {}", activity::timings());
    let summary = format!(
        "{} listings seen, {added} new, {closed} closed · {} searches verified out of {} · {matches} matches · {} details updated, {} unavailable",
        cars.len(),
        scopes.len(),
        plan.len(),
        read.fresh,
        read.missing
    );
    Ok(if failures.is_empty() {
        summary
    } else {
        format!("Incomplete: {summary} · Failed: {}", failures.join(" · "))
    })
}

// A search with limits sees only part of its market, such as the cheapest cars.
// Read the rest once a day as evidence for the estimates. A problem here only
// leaves the estimates less certain, so it never fails the check.
fn survey(c: &Connection, browser: &Browser, plan: &[(&Filter, &str)], limit: u64) {
    const MOST_PER_CHECK: usize = 3;
    const MOST_PAGES: u64 = 8;
    let mut left = MOST_PER_CHECK;
    let markets = match unread_markets(c, plan) {
        Ok(markets) => markets,
        Err(e) => return eprintln!("Market survey: {e:#}"),
    };
    for (url, market, model) in markets {
        if left == 0 {
            break;
        }
        left -= 1;
        let name = format!("{} {model}", market.make.as_deref().unwrap_or(""));
        let mut found = Found::default();
        let outcome = read_search(
            browser,
            &market,
            &model,
            limit.min(MOST_PAGES),
            &mut found,
            |page, n| {
                activity::report(
                    format!(
                        "Prices of every {} · page {page} · {n} vehicles",
                        name.trim()
                    ),
                    0,
                    0,
                )
            },
            |_| Ok(()),
        );
        let saved = witness(c, &found.cards).and_then(|_| {
            // Mark a failure as well, so it waits a day instead of repeating.
            Ok(c.execute(
                "INSERT OR REPLACE INTO market_surveys VALUES(?,unixepoch())",
                [url],
            )?)
        });
        if let Err(e) = outcome.and(saved) {
            eprintln!("Market survey {name}: {e:#}");
            break;
        }
    }
}
// The markets that limited searches see only in part, longest unread first.
fn unread_markets(
    c: &Connection,
    plan: &[(&Filter, &str)],
) -> Result<Vec<(String, Filter, String)>> {
    let mut due = std::collections::BTreeMap::new();
    let mut read = c.prepare("SELECT at FROM market_surveys WHERE url=?")?;
    let whole: Vec<String> = plan
        .iter()
        .filter(|(f, model)| !history::filtered(f, model))
        .map(|(f, model)| search(f, model, 1))
        .collect::<Result<_>>()?;
    for (f, model) in plan.iter().filter(|(f, model)| history::filtered(f, model)) {
        if f.make.as_deref().is_none_or(|make| make.trim().is_empty()) {
            continue;
        }
        let model = if f.motorcycle() { "" } else { model };
        let market = Filter {
            vehicle_type: f.vehicle_type,
            make: f.make.clone(),
            // Older and newer vehicles shape the trend, but not without end.
            year_min: f.year_min.map(|y| y - 4),
            year_max: f.year_max.map(|y| y + 4),
            ..Default::default()
        };
        let url = search(&market, model, 1)?;
        let at: i64 = read
            .query_row([&url], |r| r.get(0))
            .optional()?
            .unwrap_or(0);
        if chrono::Utc::now().timestamp() - at > 20 * 3600 && !whole.contains(&url) {
            due.insert((at, url), (market, model.to_owned()));
        }
    }
    Ok(due
        .into_iter()
        .map(|((_, url), (f, m))| (url, f, m))
        .collect())
}
fn witness(c: &Connection, cards: &HashMap<String, V>) -> Result<usize> {
    let facts: HashMap<&String, String> = cards
        .iter()
        .filter(|(_, v)| v["facts"].is_object())
        .map(|(id, v)| (id, v["facts"].to_string()))
        .collect();
    let sightings = cards.iter().filter_map(|(id, v)| {
        let url = v["url"].as_str()?;
        Some(valuation::Sighting {
            id,
            bike: url.starts_with(BIKE_ROOT),
            make: v["make"].as_str()?,
            model: v["model"].as_str()?,
            title: v["title"].as_str()?,
            // A bid is not a price.
            price: v["price"]
                .as_i64()
                .filter(|p| *p >= 300 && v["kind"] != "auctions")?,
            year: v["year"].as_i64()?,
            kilometres: v["km"].as_i64(),
            facts: facts.get(id).map(String::as_str),
            url,
        })
    });
    valuation::witness(c, sightings)
}

// The result of each watch in a run. One watch can search for several models.
#[derive(Default)]
struct Checked(Vec<(String, usize, Vec<String>)>);
impl Checked {
    fn add(&mut self, f: &Filter, vehicles: usize, problem: Option<String>) {
        let i = self.0.iter().position(|(id, ..)| id == f.key());
        let i = i.unwrap_or_else(|| {
            self.0.push((f.key().to_owned(), 0, vec![]));
            self.0.len() - 1
        });
        self.0[i].1 += vehicles;
        let problems = &mut self.0[i].2;
        problems.extend(problem.filter(|p| !problems.contains(p)));
    }
    fn save(self, c: &Connection, now: &str) -> Result<()> {
        for (id, vehicles, problems) in self.0 {
            c.execute(
                "INSERT OR REPLACE INTO watch_checks VALUES(?,?,?,?)",
                params![
                    id,
                    now,
                    vehicles as i64,
                    (!problems.is_empty()).then(|| problems.join(". "))
                ],
            )?;
        }
        Ok(())
    }
}

// The vehicles a watch's own search returned, when it uses something only
// Trade Me can judge, such as keywords. None when its filters can be applied here.
pub fn found(c: &Connection, f: &Filter) -> Result<Option<std::collections::HashSet<String>>> {
    let style = f.category.as_deref().is_some_and(|s| !s.is_empty());
    let phrase = f.motorcycle() && f.models()?.iter().any(|m| !m.is_empty());
    let only_there = f.options != SearchOptions::default()
        || f.district_id.is_some()
        || f.lams_approved == Some(true)
        || (f.motorcycle() && style)
        || phrase;
    if !only_there {
        return Ok(None);
    }
    history::members(c, f).map(Some)
}

fn matched_count(
    cars: &HashMap<String, V>,
    sources: &[(Filter, std::collections::HashSet<String>, String)],
) -> usize {
    let mut memberships: HashMap<&str, Vec<&Filter>> = HashMap::new();
    for (filter, ids, _) in sources {
        for id in ids {
            memberships.entry(id).or_default().push(filter);
        }
    }
    cars.iter()
        .filter_map(|(id, card)| Some((memberships.get(id.as_str())?, card)))
        .filter(|(filters, card)| {
            let attrs = filters::attributes(
                &card["specs"],
                card["fuel"].as_str(),
                card["engine"].as_str(),
            );
            filters.iter().any(|f| f.accepts(&attrs))
        })
        .count()
}
pub fn smoke() -> Result<()> {
    let b = Browser::open()?;
    let page=b.page("data:text/html,<tm-search-header-result-count>1 result</tm-search-header-result-count><a href='https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/123'>2017 BMW i8<br>41,000 km<br>Asking price $62,000</a>", &HashMap::new())?;
    let mut c = Connection::open_in_memory()?;
    init(&c)?;
    let cars = HashMap::from([("123".into(), page["cards"][0].clone())]);
    save(&mut c, cars.clone(), &[])?;
    save(&mut c, cars, &[])?;
    ensure!(c.query_row("SELECT count(*) FROM listings WHERE price=62000 AND kilometres=41000 AND year=2017 AND model='i8'",[],|r|r.get::<_,i64>(0))?==1,"Unexpected card {page}");
    println!("Browser to SQLite passed");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn car(id: &str, model: &str) -> V {
        json!({"id":id,"year":2015,"make":"bmw","model":model,"price":89500,"km":33500,"title":"Car","url":"test"})
    }

    #[test]
    fn source_matches_use_only_searches_that_saw_each_listing() -> Result<()> {
        let manual: Filter =
            serde_json::from_value(json!({"attributes":{"Transmission":"manual"}}))?;
        let unrestricted: Filter = serde_json::from_value(json!({}))?;
        let cars = HashMap::from([
            (
                "overlap".into(),
                json!({"specs":{"Transmission":"Automatic"}}),
            ),
            (
                "restricted".into(),
                json!({"specs":{"Transmission":"Automatic"}}),
            ),
            ("manual".into(), json!({"specs":{"Transmission":"Manual"}})),
            ("unseen".into(), json!({"specs":{"Transmission":"Manual"}})),
        ]);
        let sources = [
            (
                manual,
                ["overlap", "restricted", "manual"].map(String::from).into(),
                String::new(),
            ),
            (
                unrestricted,
                ["overlap"].map(String::from).into(),
                String::new(),
            ),
        ];
        assert_eq!(matched_count(&cars, &sources), 2);
        Ok(())
    }

    #[test]
    fn extended_car_filters_and_scope() -> Result<()> {
        let mut f: Filter = serde_json::from_value(json!({
            "make":"bmw","year_max":2026,"engine_size_min":1000,"district_id":13,
            "options":{"keywords":"M & Sport","odometer_min":100,"transmission":"2|3",
                "seats_min":2,"doors_max":4,"four_wheel_drive":true,"background_check":true,
                "vehicle_condition":["brandnew"],"vehicle_availability":["instock"],
                "body_style":["sedan","suv"],"fuel_type":["plug-in hybrid"],"colour":["red"],
                "special_offer":true,"import_history":"nznew","safety_rating":8}
        }))?;
        let url = search(&f, "i8", 1)?;
        assert_eq!(
            url,
            "https://www.trademe.co.nz/a/motors/cars/bmw/i8/search?auto_category_jump=false&page=1&search_string=M%20%26%20Sport&year_max=2026&engine_size_min=1000&user_district=13&odometer_min=100&special_offer=true&fuel_type=plug-in%20hybrid&seats_min=2&doors_max=4&safety_rating=8&4wd=true&background_check=true&transmission=2%7C3&import_history=nznew&vehicle_condition=brandnew&vehicle_availability=instock&body_style=sedan&body_style=suv&colour=red"
        );
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        history::init(&mut c)?;
        let mut matched = car("1", "i8");
        matched["url"] = json!("https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/1");
        save_checked(
            &mut c,
            HashMap::from([("1".into(), matched), ("2".into(), car("2", "i8"))]),
            &[],
            &[(f.clone(), ["1".to_owned()].into(), "i8".into())],
            &history::Checks::new(),
        )?;
        let scopes = [(f.clone(), "i8".into())];
        let checks = history::check_missing(&c, &HashMap::new(), &scopes, |_, _| Ok(true))?;
        save_checked(&mut c, HashMap::new(), &scopes, &[], &checks)?;
        assert_eq!(
            c.query_row(
                "SELECT listing_id FROM listings WHERE expired_at IS NULL",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "2"
        );
        f.options.seats_max = Some(1);
        assert!(search(&f, "i8", 1).is_err());
        Ok(())
    }

    #[test]
    fn motorcycle_make_without_style_is_a_query_parameter() -> Result<()> {
        let f: Filter = serde_json::from_value(json!({
            "vehicle_type":"motorcycle","make":"Yamaha",
            "options":{"engine_hours_min":0,"engine_hours_max":500,"fuel_type":["petrol"]}
        }))?;
        assert_eq!(
            search(&f, "", 1)?,
            format!(
                "{BIKE_ROOT}search?auto_category_jump=false&page=1&make=yamaha&fuel_type=petrol&engine_hours_min=0&engine_hours_max=500"
            )
        );
        Ok(())
    }

    #[test]
    fn motorcycle_search_and_history() -> Result<()> {
        let f: Filter = serde_json::from_value(json!({
            "vehicle_type":"motorcycle","make":"Yamaha","category":"sports",
            "engine_size_min":50,"engine_size_max":750,"year_min":1999,"year_max":2026,
            "min_price":500,"max_price":20000,"region_id":2,"district_id":13,"lams_approved":true
        }))?;
        let url = search(&f, "R3", 2)?;
        assert_eq!(
            url,
            format!(
                "{BIKE_ROOT}sports/yamaha/search?auto_category_jump=false&page=2&year_min=1999&price_min=500&price_max=20000&user_region=2&search_string=R3&year_max=2026&engine_size_min=50&engine_size_max=750&user_district=13&lams_approved=true"
            )
        );
        assert!(search(&f, "R3 & MT", 1)?.contains("search_string=R3%20%26%20MT"));
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let bike = json!({"id":"1","make":"yamaha","model":"R3","title":"Yamaha R3 2018",
            "year":2018,"price":4900,"engine":"321cc","url":format!("{BIKE_ROOT}sports/yamaha/listing/1"),
            "photo":"7.jpg"});
        c.execute_batch("CREATE TABLE bike_results(search TEXT, listing_id TEXT, PRIMARY KEY(search, listing_id)) WITHOUT ROWID;")?;
        c.execute(
            "INSERT INTO bike_results VALUES(?,'1')",
            [search(&f, "R3", 1)?],
        )?;
        c.execute("INSERT INTO sent VALUES('bike','1',4900)", [])?;
        save(&mut c, HashMap::from([("1".to_owned(), bike)]), &[])?;
        c.execute("UPDATE listings SET last_seen='2019-01-01T00:00:00'", [])?;
        let active = |db: &Connection| {
            db.query_row(
                "SELECT expired_at IS NULL FROM listings WHERE listing_id='1'",
                [],
                |r| r.get::<_, bool>(0),
            )
        };
        save(
            &mut c,
            HashMap::new(),
            &[(Filter::default(), String::new()), (f.clone(), "MT".into())],
        )?;
        assert!(active(&c)?);
        let scopes = [(f, "R3".into())];
        let checks = history::check_missing(&c, &HashMap::new(), &scopes, |_, _| {
            anyhow::bail!("timeout")
        })?;
        assert_eq!(checks.len(), 1);
        save_checked(&mut c, HashMap::new(), &scopes, &[], &checks)?;
        assert!(active(&c)?);
        assert!(history::check_missing(&c, &HashMap::new(), &scopes, |_, _| Ok(true))?.is_empty());
        c.execute("DELETE FROM closure_checks", [])?;
        let checks = history::check_missing(&c, &HashMap::new(), &scopes, |_, _| Ok(true))?;
        let next = json!({"id":"2","make":"yamaha","model":"R3","title":"Yamaha R3 2018",
            "year":2018,"price":4900,"engine":"321cc","url":format!("{BIKE_ROOT}sports/yamaha/listing/2"),
            "photo":"7.jpg"});
        save_checked(
            &mut c,
            HashMap::from([("2".to_owned(), next)]),
            &scopes,
            &[],
            &checks,
        )?;
        assert!(!active(&c)?);
        assert_eq!(
            c.query_row(
                "SELECT relisted_as FROM listings WHERE listing_id='1'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "2"
        );
        assert_eq!(
            c.query_row(
                "SELECT price FROM sent WHERE filter='bike' AND id='2'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            4900
        );
        Ok(())
    }

    #[test]
    fn bulk_saves_bound_the_journal_and_restore_external_tracking() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let total = browse::LOG_SIZE + 60;
        let cars: HashMap<_, _> = (0..total)
            .map(|i| (i.to_string(), car(&i.to_string(), "i8")))
            .collect();
        let revision = |db: &Connection| {
            db.query_row("SELECT listings FROM read_revisions", [], |r| {
                r.get::<_, i64>(0)
            })
        };
        c.execute_batch("INSERT INTO alert_results VALUES ('test',x'00',x'00')")?;
        save(&mut c, cars.clone(), &[])?;
        assert_eq!(revision(&c)?, browse::LOG_SIZE + 1);
        assert_eq!(
            c.query_row("SELECT count(*) FROM listings", [], |r| r.get::<_, i64>(0))?,
            total
        );
        assert_eq!(
            c.query_row("SELECT version FROM alert_markets", [], |r| r
                .get::<_, i64>(0))?,
            total
        );
        save(&mut c, cars.clone(), &[])?;
        assert_eq!(revision(&c)?, browse::LOG_SIZE + 1);
        c.execute_batch("UPDATE listings SET title='external' WHERE listing_id='0'")?;
        assert_eq!(revision(&c)?, browse::LOG_SIZE + 2);
        c.execute_batch(
            "UPDATE listings SET price=1;
            CREATE TRIGGER stop_save BEFORE UPDATE ON listings
            WHEN EXISTS(SELECT 1 FROM projection_paused)
            BEGIN SELECT RAISE(ABORT,'cancel'); END;",
        )?;
        let before = revision(&c)?;
        assert!(
            save(&mut c, cars, &[])
                .unwrap_err()
                .to_string()
                .contains("cancel")
        );
        assert_eq!(revision(&c)?, before);
        assert_eq!(
            c.query_row("SELECT max(price) FROM listings", [], |r| r
                .get::<_, i64>(0))?,
            1
        );
        c.execute_batch("UPDATE listings SET price=2 WHERE listing_id='0'")?;
        assert_eq!(revision(&c)?, before + 1);
        assert_eq!(
            c.query_row("SELECT count(*) FROM projection_paused", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
    #[test]
    fn gallery_cache_tracks_cover_and_retries_missing_photos() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let mut v = car("1", "i8");
        v["fresh"] = json!(true);
        v["specs"] = json!({"Seats":"4"});
        v["photo"] = json!("1.jpg");
        v["photos"] = json!(["1.jpg", "2.jpg"]);
        v["description"] = json!("<p>One owner</p>");
        let submit =
            |c: &mut Connection, v: &V| save(c, HashMap::from([("1".into(), v.clone())]), &[]);
        let current = |c: &Connection, cover: &str| {
            c.query_row(DETAILS_DUE, params!["1", v["km"].as_i64(), cover], |r| {
                Ok(r.get::<_, Option<i64>>(1)?.is_none())
            })
        };
        submit(&mut c, &v)?;
        assert!(current(&c, "1.jpg")?);
        assert!(!current(&c, "3.jpg")?);
        let mut next = v.clone();
        next["photos"] = V::Null;
        submit(&mut c, &next)?;
        assert!(c.query_row(
            "SELECT json_array_length(photos)=2 AND photos_due_at-details_at=86400 FROM listings",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        c.execute("UPDATE listings SET photos_due_at=0", [])?;
        assert!(!current(&c, "1.jpg")?);
        next["photo"] = json!("3.jpg");
        next["fresh"] = json!(false);
        submit(&mut c, &next)?;
        assert!(!current(&c, "3.jpg")?);
        next["fresh"] = json!(true);
        next["photos"] = json!(["3.jpg"]);
        submit(&mut c, &next)?;
        assert!(current(&c, "3.jpg")?);
        c.pragma_update(None, "user_version", 0)?;
        init(&c)?;
        assert!(!current(&c, "3.jpg")?);
        submit(&mut c, &next)?;
        init(&c)?;
        assert!(current(&c, "3.jpg")?);
        assert!(c.query_row(
            "SELECT json_array_length(photos)=1 AND photos_due_at-details_at=2592000 FROM listings",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        Ok(())
    }
    #[test]
    fn sightings_preserve_details_and_skip_revisions() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let mut v = car("1", "i8");
        v["fresh"] = json!(true);
        v["specs"] = json!({"Transmission":"Manual","Seats":"4"});
        v["photo"] = json!("123.jpg");
        v["photos"] = json!(["123.jpg", "456.jpg"]);
        let submit =
            |c: &mut Connection, v: &V| save(c, HashMap::from([("1".into(), v.clone())]), &[]);
        let version = |c: &Connection| {
            c.query_row("SELECT listings FROM read_revisions", [], |r| {
                r.get::<_, i64>(0)
            })
        };
        submit(&mut c, &v)?;
        assert_eq!(version(&c)?, 1);
        v["photo"] = V::Null;
        v["fresh"] = json!(false);
        c.execute_batch("UPDATE listings SET last_seen='yesterday'")?;
        submit(&mut c, &v)?;
        assert_eq!(version(&c)?, 1);
        assert_eq!(c.query_row("SELECT count(*) FROM listings WHERE photo='123.jpg' AND json_extract(photos,'$[1]')='456.jpg' AND is_new=0 AND details_at IS NOT NULL AND last_seen<>'yesterday'",[],|r|r.get::<_,i64>(0))?,1);
        v["price"] = json!(80000);
        submit(&mut c, &v)?;
        assert_eq!(version(&c)?, 2);
        let read_again = |c: &Connection| {
            c.query_row("SELECT details_at IS NULL FROM listings", [], |r| {
                r.get::<_, bool>(0)
            })
        };
        assert!(!read_again(&c)?);
        v["km"] = json!(20000);
        submit(&mut c, &v)?;
        assert_eq!(version(&c)?, 3);
        assert!(read_again(&c)?);
        v["fresh"] = json!(true);
        v["specs"] = json!({"Seats":"5"});
        submit(&mut c, &v)?;
        assert_eq!(version(&c)?, 4);
        assert!(c.query_row("SELECT json_extract(specs,'$.Seats')='5' AND json_extract(specs,'$.Transmission')='Manual' FROM listings",[],|r|r.get::<_,bool>(0))?);
        Ok(())
    }

    #[test]
    fn closure_requires_coverage_and_keeps_price_history() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        save(
            &mut c,
            HashMap::from([
                ("old".into(), car("old", "i8")),
                ("other".into(), car("other", "i3")),
            ]),
            &[],
        )?;
        c.execute("INSERT INTO sent VALUES ('rule','old',89500)", [])?;
        c.execute("UPDATE listings SET last_seen='2019-01-01T00:00:00'", [])?;
        let current = HashMap::from([("new".into(), car("new", "i8"))]);
        save(&mut c, current.clone(), &[])?;
        let active = |conn: &Connection| {
            conn.query_row(
                "SELECT count(*) FROM listings WHERE expired_at IS NULL",
                [],
                |r| r.get::<_, usize>(0),
            )
        };
        assert_eq!(active(&c)?, 3);
        let filter = Filter {
            make: Some("BMW".into()),
            ..Default::default()
        };
        save(&mut c, current, &[(filter, "i8".into())])?;
        assert_eq!(active(&c)?, 2);
        assert_eq!(
            c.query_row(
                "SELECT relisted_as FROM listings WHERE listing_id='old'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "new"
        );
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM sent WHERE id='new' AND price=89500",
                [],
                |r| r.get::<_, usize>(0)
            )?,
            1
        );
        Ok(())
    }
    #[test]
    fn ambiguous_matches_are_not_linked() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        save(
            &mut c,
            HashMap::from([("old".into(), car("old", "i8"))]),
            &[],
        )?;
        save(
            &mut c,
            HashMap::from([("x".into(), car("x", "i8")), ("y".into(), car("y", "i8"))]),
            &[(Filter::default(), "i8".into())],
        )?;
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM listings WHERE relisted_as IS NOT NULL",
                [],
                |r| r.get::<_, usize>(0)
            )?,
            0
        );
        Ok(())
    }
}
#[test]
fn browser_profile_cleanup() {
    let dir;
    {
        let p = Profile::new().unwrap();
        dir = p.0.clone();
        fs::create_dir(dir.join("user")).unwrap();
        fs::write(dir.join("user/cache"), b"temporary").unwrap();
    }
    assert!(!dir.exists());
}

#[test]
fn cache_and_registration_matching() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    init(&c)?;
    let car = |plate: &str| json!({"title":"Roadster","make":"Mazda","model":"mx-5","year":1990,"price":10000,"km":227000,"specs":{"Transmission":"Manual","Number plate":plate},"fresh":true});
    save(
        &mut c,
        HashMap::from([("one".into(), car("ABC123")), ("two".into(), car("XYZ987"))]),
        &[],
    )?;
    c.execute("UPDATE listings SET last_seen='2019-01-01T00:00:00'", [])?;
    let mut replacement = car("abc123");
    replacement["price"] = json!(8500);
    replacement["model"] = json!("MX5");
    save(
        &mut c,
        HashMap::from([("three".into(), replacement)]),
        &[(Filter::default(), "mx-5".into())],
    )?;
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM listings WHERE relisted_as='three' AND listing_id='one'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM listings WHERE relisted_as IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    Ok(())
}

#[test]
fn car_market_variants_do_not_expand_search_coverage_or_prove_relisting() -> Result<()> {
    let mut c = Connection::open_in_memory()?;
    init(&c)?;
    let car = |make: &str, model: &str| json!({"make":make,"model":model,"year":2020,"price":5000,"km":15001,"url":"car","title":"Test"});
    save(
        &mut c,
        HashMap::from([
            ("old".into(), car("auto-works", "mx-5")),
            ("other".into(), car("autoworks", "mx-5")),
            ("variant".into(), car("auto-works", "mx5")),
        ]),
        &[],
    )?;
    let search_filter: Filter = serde_json::from_value(json!({"make":"auto-works"}))?;
    assert!(search(&search_filter, "mx-5", 1)?.contains("/cars/auto-works/mx-5/"));
    save(
        &mut c,
        HashMap::from([("new".into(), car("autoworks", "mx5"))]),
        &[(search_filter, "mx-5".into())],
    )?;
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM listings WHERE expired_at IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    assert!(c.query_row("SELECT expired_at IS NOT NULL AND relisted_as IS NULL FROM listings WHERE listing_id='old'",[],|r|r.get::<_,bool>(0))?);
    Ok(())
}

#[cfg(test)]
mod live_results {
    use super::*;

    fn card(price: i64, photo: &str) -> V {
        json!({"title":"2017 BMW i8","make":"bmw","model":"i8","year":2017,"km":41000,
            "price":price,"photo":photo,"kind":"classifieds","url":"link"})
    }
    fn rows(cars: &HashMap<String, V>) -> Vec<(&String, &V)> {
        cars.iter().collect()
    }
    fn cars<const N: usize>(cards: [(&str, V); N]) -> HashMap<String, V> {
        cards.map(|(id, v)| (id.to_owned(), v)).into()
    }
    fn ids(cars: &HashMap<String, V>) -> std::collections::HashSet<String> {
        cars.keys().cloned().collect()
    }
    fn rule() -> Result<Filter> {
        Ok(serde_json::from_value(
            json!({"name":"bargain","make":"bmw"}),
        )?)
    }
    // Pairs of listing ID and estimate, through the same cache as real alerts.
    fn alerts(c: &Connection) -> Result<Vec<(String, i64)>> {
        deals::pending_matches(c, &rule()?)
    }
    fn seed() -> Result<Connection> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let old = cars([
            ("a", card(50000, "1.jpg")),
            ("b", card(60000, "2.jpg")),
            ("old", card(30000, "3.jpg")),
        ]);
        save(&mut c, old, &[])?;
        c.execute("UPDATE listings SET last_seen='2019-01-01T00:00:00'", [])?;
        // The deal was already sent under its original listing ID.
        c.execute("INSERT INTO sent VALUES('bargain','old',30000)", [])?;
        Ok(c)
    }
    fn scope() -> [(Filter, String); 1] {
        let f = Filter {
            make: Some("bmw".into()),
            ..Default::default()
        };
        [(f, "i8".into())]
    }

    #[test]
    fn new_listings_wait_for_relist_matching_before_alerts() -> Result<()> {
        let mut c = seed()?;
        assert!(alerts(&c)?.is_empty());
        let seen = cars([
            ("a", card(50000, "1.jpg")),
            ("b", card(60000, "2.jpg")),
            ("relisted", card(30000, "3.jpg")),
            ("new", card(40000, "4.jpg")),
        ]);
        let now = timestamp();
        assert_eq!(save_sightings(&mut c, &rows(&seen), &now)?, 2);
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM listings WHERE expired_at IS NULL",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            5
        );
        assert!(alerts(&c)?.is_empty());

        let checks = history::Checks::new();
        // Another search ending first must not release these listings.
        finish(&mut c, &cars([]), &[], &[], &checks, &now, &ids(&cars([])))?;
        assert!(alerts(&c)?.is_empty());

        assert_eq!(
            finish(&mut c, &seen, &scope(), &[], &checks, &now, &ids(&seen))?,
            1
        );
        // Only the new vehicle alerts. The relisted one counts once.
        let found = alerts(&c)?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "new");
        assert_eq!(
            c.query_row(
                "SELECT relisted_as FROM listings WHERE listing_id='old'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "relisted"
        );
        Ok(())
    }

    #[test]
    fn an_interrupted_search_recovers_on_the_next_run() -> Result<()> {
        let mut c = seed()?;
        let seen = cars([
            ("a", card(50000, "1.jpg")),
            ("b", card(60000, "2.jpg")),
            ("relisted", card(30000, "3.jpg")),
        ]);
        save_sightings(&mut c, &rows(&seen), "2026-01-01T00:00:00")?;
        init(&c)?;
        assert!(alerts(&c)?.is_empty());
        let now = timestamp();
        assert_eq!(save_sightings(&mut c, &rows(&seen), &now)?, 0);
        assert!(alerts(&c)?.is_empty());
        finish(
            &mut c,
            &seen,
            &scope(),
            &[],
            &history::Checks::new(),
            &now,
            &ids(&seen),
        )?;
        assert!(alerts(&c)?.is_empty());
        assert_eq!(
            c.query_row("SELECT count(*) FROM awaiting_match", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }

    #[test]
    fn a_failed_search_holds_its_new_listings_until_one_succeeds() -> Result<()> {
        let mut c = seed()?;
        let seen = cars([
            ("a", card(50000, "1.jpg")),
            ("b", card(60000, "2.jpg")),
            ("relisted", card(30000, "3.jpg")),
            ("new", card(40000, "4.jpg")),
        ]);
        let none = history::Checks::new();
        // This run began before the alert window, and its search then failed.
        let earlier = "2020-01-01T00:00:00";
        save_sightings(&mut c, &rows(&seen), earlier)?;
        finish(&mut c, &seen, &[], &[], &none, earlier, &ids(&cars([])))?;
        assert!(alerts(&c)?.is_empty());
        let now = timestamp();
        save_sightings(&mut c, &rows(&seen), &now)?;
        finish(&mut c, &seen, &scope(), &[], &none, &now, &ids(&seen))?;
        let found = alerts(&c)?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "new");
        Ok(())
    }

    #[test]
    fn a_closed_listing_never_links_to_one_that_was_up_alongside_it() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        history::init(&mut c)?;
        let none = history::Checks::new();
        let twins = cars([("x", card(40000, "1.jpg")), ("y", card(40000, "1.jpg"))]);
        let run = "2026-01-02T00:00:00";
        save_sightings(&mut c, &rows(&twins), run)?;
        finish(&mut c, &twins, &[], &[], &none, run, &ids(&twins))?;
        let link = |c: &Connection, id: &str| {
            c.query_row(
                "SELECT relisted_as FROM listings WHERE listing_id=? AND expired_at IS NOT NULL",
                [id],
                |r| r.get::<_, Option<String>>(0),
            )
        };
        let run = "2026-01-03T00:00:00";
        let seen = cars([("y", card(40000, "1.jpg"))]);
        save_sightings(&mut c, &rows(&seen), run)?;
        finish(&mut c, &seen, &scope(), &[], &none, run, &ids(&seen))?;
        assert_eq!(link(&c, "x")?, None);
        let run = "2026-01-04T00:00:00";
        let seen = cars([("z", card(40000, "1.jpg"))]);
        save_sightings(&mut c, &rows(&seen), run)?;
        finish(&mut c, &seen, &scope(), &[], &none, run, &ids(&seen))?;
        assert_eq!(link(&c, "y")?.as_deref(), Some("z"));
        Ok(())
    }

    #[test]
    fn repeated_saves_in_one_run_keep_new_listings_new() -> Result<()> {
        let mut c = seed()?;
        let is_new = |c: &Connection| {
            c.query_row(
                "SELECT is_new FROM listings WHERE listing_id='new'",
                [],
                |r| r.get::<_, i64>(0),
            )
        };
        let mut seen = cars([("new", card(40000, "4.jpg"))]);
        assert_eq!(save_sightings(&mut c, &rows(&seen), "run 1")?, 1);
        seen.get_mut("new").unwrap()["fresh"] = json!(true);
        seen.get_mut("new").unwrap()["specs"] = json!({"Transmission":"Manual"});
        assert_eq!(save_sightings(&mut c, &rows(&seen), "run 1")?, 0);
        assert_eq!(is_new(&c)?, 1);
        save_sightings(&mut c, &rows(&seen), "run 2")?;
        assert_eq!(is_new(&c)?, 0);
        Ok(())
    }

    #[test]
    fn overlapping_searches_settle_on_one_version() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        history::init(&mut c)?;
        let broad = card(40000, "4.jpg");
        let mut regional = broad.clone();
        regional["region"] = json!(5);
        let mut revisions = Vec::new();
        for run in ["run 1", "run 2", "run 3"] {
            let mut all = HashMap::new();
            for found in [&broad, &regional] {
                let (new, completed) = merge(&mut all, cars([("x", found.clone())]));
                let ids: Vec<_> = new.iter().chain(&completed).collect();
                let rows: Vec<_> = ids.into_iter().map(|id| (id, &all[id])).collect();
                save_sightings(&mut c, &rows, run)?;
            }
            finish(
                &mut c,
                &all,
                &[],
                &[],
                &history::Checks::new(),
                run,
                &ids(&all),
            )?;
            revisions.push(inventory(&c)?);
        }
        assert_eq!(revisions[1], revisions[2]);
        assert_eq!(
            c.query_row("SELECT region_id FROM listings", [], |r| r.get::<_, i64>(0))?,
            5
        );
        Ok(())
    }

    #[test]
    fn a_vehicle_saved_without_a_condition_gets_one_at_its_next_sighting() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let mut all = cars([(
            "1",
            json!({"title":"Mazda MX-5","make":"mazda","model":"mx-5","year":2025,"price":50000,
            "km":20,"url":"","specs":{"Transmission":"Manual"},"fresh":true}),
        )]);
        save_sightings(&mut c, &rows(&all), "run 1")?;
        let card = all.get_mut("1").unwrap();
        card["specs"] = V::Null;
        card["fresh"] = V::Null;
        card["facts"] = json!({"condition":"new"});
        // Its details are recent, so its own page is not read again.
        let mut pending = Pending::default();
        restore_details(&c, &mut all, &["1".to_owned()], &mut pending)?;
        save_sightings(&mut c, &rows(&all), "run 2")?;
        let specs: String = c.query_row("SELECT specs FROM listings", [], |r| r.get(0))?;
        assert_eq!(
            serde_json::from_str::<V>(&specs)?,
            json!({"Transmission":"Manual","Condition":"New"})
        );
        Ok(())
    }

    #[test]
    fn a_motorcycle_keeps_its_model_until_details_refresh() -> Result<()> {
        let mut c = Connection::open_in_memory()?;
        init(&c)?;
        let bike = json!({"title":"Yamaha R3 ABS 2018","make":"yamaha","model":"R3 ABS","year":2018,
            "price":4900,"km":10,"url":format!("{BIKE_ROOT}sports/yamaha/listing/1"),
            "specs":{"Model":"YZF-R3"},"fresh":true});
        let mut all = cars([("1", bike)]);
        complete(all.get_mut("1").unwrap());
        save_sightings(&mut c, &rows(&all), "run 1")?;
        let mut ridden = all["1"].clone();
        ridden["model"] = json!("R3 ABS");
        ridden["km"] = json!(500);
        ridden["specs"] = V::Null;
        ridden["fresh"] = V::Null;
        let mut next = cars([("1", ridden)]);
        let mut pending = Pending::default();
        restore_details(&c, &mut next, &["1".to_owned()], &mut pending)?;
        assert!(pending.new.is_empty());
        assert_eq!(pending.refresh(1), ["1"]);
        assert_eq!(next["1"]["model"], "YZF-R3");
        Ok(())
    }
}
