mod history;
use super::*;
use std::collections::HashMap;
use std::process::{Child, Command};
const DRIVER: &str = "http://127.0.0.1:9515/session";
// ChromeDriver's own profile teardown can lag behind session deletion.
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
}
impl Drop for Profile {
    fn drop(&mut self) {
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
            args.push("--no-sandbox")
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
    fn page(&self, url: &str) -> Result<V> {
        self.post(&format!("{}/url", self.session), json!({"url":url}))?;
        // Require two identical early samples. Keep the original fallback for slow pages.
        let mut previous = V::Null;
        for (attempt, ms) in [250, 350, 600, 800, 2000, 2000, 2000, 2000, 2000]
            .into_iter()
            .enumerate()
        {
            thread::sleep(Duration::from_millis(ms));
            let v = self.post(
                &format!("{}/execute/sync", self.session),
                json!({"script":include_str!("cards.js"),"args":[url.starts_with(BIKE_ROOT)]}),
            )?;
            let ready = v["cards"][0].is_object();
            let complete = v["next"] == true
                || v["total"]
                    .as_u64()
                    .is_some_and(|n| v["cards"].as_array().is_some_and(|a| a.len() as u64 == n));
            // A zero counter is also rendered during hydration. Only accept a
            // stable, settled empty view at the end of the polling window.
            let settled = v["loading"] != true && previous == v;
            let empty = attempt == 8 && v["total"] == 0 && !ready && v["next"] != true;
            if settled && (empty || (ready && (complete || attempt >= 3))) {
                return Ok(v);
            }
            previous = v;
        }
        anyhow::bail!(
            "No recognizable cards at {url}. Check the search or page layout. History unchanged."
        )
    }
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
            "Invalid search slug"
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
        if let Some(p) = v["specs"]["Number plate"].as_str() {
            plates
                .entry(p.to_ascii_uppercase())
                .or_insert_with(Vec::new)
                .push(id);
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
    let columns = "SELECT listing_id,year,kilometres,price,location,photo,canonical_make,canonical_model,CASE WHEN json_valid(specs) THEN json_extract(specs,'$.\"Number plate\"') END,vehicle_type,make,model FROM listings WHERE expired_at IS NULL";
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
            let plate: Option<String> = r.get(8)?;
            let bike = r.get::<_, String>(9)? == "motorcycle";
            let raw_make = r.get_ref(10)?.as_str().unwrap_or("");
            let raw_model = r.get_ref(11)?.as_str().unwrap_or("");
            // Every match must share a plate, photo, or odometer within five km.
            // Deduplicate IDs before the ambiguity check when several keys agree.
            let mut candidates = std::collections::HashSet::new();
            if let Some(ids) = plate
                .as_ref()
                .and_then(|p| plates.get(&p.to_ascii_uppercase()))
            {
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
            let mut possible = candidates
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
                    if let Some((a, b)) = plate.as_deref().zip(v["specs"]["Number plate"].as_str())
                        && [a, b].iter().all(|s| {
                            s.len() >= 3
                                && s.len() <= 8
                                && s.chars().all(|c| c.is_ascii_alphanumeric())
                                && s.chars().any(|c| c.is_ascii_digit())
                        })
                    {
                        return a.eq_ignore_ascii_case(b);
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
fn save_checked(
    c: &mut Connection,
    cars: HashMap<String, V>,
    scopes: &[(Filter, String)],
    sources: &[(Filter, std::collections::HashSet<String>, String)],
    checks: &history::Checks,
) -> Result<String> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let now = Local::now()
        .naive_local()
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string();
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
            "UPDATE listings SET last_seen=?15,is_new=0
         WHERE listing_id=?16 AND ?1 IS NULL AND expired_at IS NULL AND relisted_as IS NULL
         AND photo IS coalesce(?2,photo) AND location IS coalesce(?3,location)
         AND fuel IS coalesce(?4,fuel) AND engine IS coalesce(?5,engine)
         AND title IS ?6 AND price IS ?7 AND kilometres IS ?8 AND year IS ?9
         AND make IS ?10 AND model IS ?11 AND url IS ?12 AND listed_as IS ?13 AND region_id IS ?14",
        )?;
        let mut insert=tx.prepare("INSERT INTO listings(listing_id,date_scraped,last_seen,is_new,specs,details_at,
            photo,location,fuel,engine,title,price,kilometres,year,make,model,url,listed_as,region_id,photos,photos_due_at)
            SELECT ?16,?15,?15,1,json_patch('{}',?1),CASE WHEN ?1 IS NOT NULL THEN unixepoch() END,
            ?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?17,
            CASE WHEN ?1 IS NOT NULL THEN unixepoch()+CASE WHEN ?17 IS NULL THEN 86400 ELSE 604800 END END
            WHERE NOT EXISTS (SELECT 1 FROM listings WHERE listing_id=?16)")?;
        let mut update=tx.prepare("UPDATE listings SET
        photos_due_at=CASE WHEN ?1 IS NOT NULL THEN unixepoch()+CASE WHEN ?17 IS NULL THEN 86400 ELSE 604800 END
            WHEN photo IS NOT coalesce(?2,photo) THEN 0 ELSE photos_due_at END,
        photos=CASE WHEN photo IS NOT coalesce(?2,photo) THEN ?17 ELSE coalesce(?17,photos) END,
        specs=CASE WHEN ?1 IS NULL THEN specs ELSE json_patch(coalesce(specs,'{}'),?1) END,
        details_at=CASE WHEN ?1 IS NOT NULL THEN unixepoch()
            WHEN price IS NOT ?7 OR kilometres IS NOT ?8 THEN NULL ELSE details_at END,
        photo=coalesce(?2,photo),location=coalesce(?3,location),fuel=coalesce(?4,fuel),engine=coalesce(?5,engine),
        relisted_as=NULL,title=?6,price=?7,kilometres=?8,year=?9,make=?10,model=?11,url=?12,listed_as=?13,
        region_id=?14,last_seen=?15,expired_at=NULL,is_new=0 WHERE listing_id=?16")?;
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
                v["photos"].as_array().map(|_| v["photos"].to_string())
            ];
            if seen.execute(&values[..16])? == 0 {
                if insert.execute(values)? == 1 {
                    added += 1;
                } else {
                    update.execute(values)?;
                }
            }
        }
    }
    history::record(&tx, sources)?;
    for id in checks.keys() {
        tx.execute(
            "INSERT OR REPLACE INTO closure_checks VALUES(?,unixepoch())",
            [id],
        )?;
    }
    let closed = reconcile(&tx, &cars, scopes, &now, checks)?;
    if paused {
        tx.execute("DELETE FROM projection_paused", [])?;
    }
    tx.commit()?;
    Ok(format!(
        "{} listings seen, {added} new, {closed} closed · {} searches verified",
        cars.len(),
        scopes.len()
    ))
}
// Retry missing galleries daily. A confirmed single photo follows the weekly
// detail cadence. Keep cached specifications available if a gallery refresh fails.
const DETAIL_CACHE: &str = "SELECT specs,
    photo IS coalesce(?4,photo) AND coalesce(photos_due_at,details_at+86400)>unixepoch()
    FROM listings WHERE listing_id=?1 AND details_at>unixepoch()-604800 AND price IS ?2 AND kilometres IS ?3";
fn enrich(
    browser: &Browser,
    c: &Connection,
    cars: &mut HashMap<String, V>,
) -> Result<(usize, usize)> {
    let mut lookup = c.prepare(DETAIL_CACHE)?;
    let mut missing = 0;
    let mut fresh = 0;
    let mut failed = 0;
    let total = cars.len();
    let mut pending = Vec::new();
    for (id, card) in cars.iter_mut() {
        use rusqlite::OptionalExtension;
        let cached: Option<(String, bool)> = lookup
            .query_row(
                params![
                    id,
                    card["price"].as_i64(),
                    card["km"].as_i64(),
                    card["photo"].as_str()
                ],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((data, gallery_current)) = cached {
            card["specs"] = serde_json::from_str(&data)?;
            if gallery_current {
                continue;
            }
        }
        pending.push(id.clone());
    }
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
        if failed >= 4 {
            missing += batch.len();
            continue;
        }
        *PROGRESS.lock().unwrap() = format!(
            "Vehicle details · {} of {total}",
            total - pending.len() + fresh + missing + 1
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
        for (id, result) in answers {
            match result {
                Ok(mut specs) => {
                    let card = cars.get_mut(id).unwrap();
                    if let Some(photos) = specs.as_object_mut().and_then(|s| s.remove("_photos")) {
                        card["photos"] = photos;
                    }
                    card["specs"] = specs;
                    card["fresh"] = json!(true);
                    fresh += 1;
                    failed = 0;
                }
                Err(e) => {
                    eprintln!("Listing {id}: {e}");
                    failed += 1;
                    missing += 1;
                }
            }
        }
    }
    Ok((fresh, missing))
}
pub fn collect(c: &mut Connection, filters: Vec<Filter>, limit: u64) -> Result<String> {
    let started = std::time::Instant::now();
    history::init(c)?;
    let browser = Browser::open()?;
    let opened = std::time::Instant::now();
    let mut cars = HashMap::new();
    let mut scopes = vec![];
    let mut searches = 0;
    let mut source_filters = Vec::new();
    for f in filters {
        f.check_attributes()?;
        for model in f.models()? {
            searches += 1;
            let mut ids = std::collections::HashSet::new();
            let mut total = None;
            let mut consistent = true;
            let mut terminal = false;
            for page in 1..=limit {
                *PROGRESS.lock().unwrap() = format!(
                    "{} {} · page {page} of up to {limit} · {} vehicles found",
                    f.name,
                    model,
                    cars.len()
                );
                let mut v = browser.page(&search(&f, model, page)?)?;
                if page == 1 {
                    total = v["total"].as_u64();
                }
                consistent &= total == v["total"].as_u64();
                let before = ids.len();
                for mut card in v["cards"]
                    .as_array_mut()
                    .context("Invalid cards")?
                    .drain(..)
                {
                    card["region"] = json!(f.region_id);
                    if card["kind"].is_null() {
                        card["kind"] = json!(f.kind())
                    }
                    ids.insert(card["id"].as_str().context("Missing ID")?.to_owned());
                    cars.insert(card["id"].as_str().context("Missing ID")?.to_owned(), card);
                }
                terminal = v["next"] != true;
                if terminal || (page > 1 && before == ids.len()) {
                    break;
                }
            }
            if terminal && consistent && total == Some(ids.len() as u64) {
                // Independently confirm an empty search before using it to expire history.
                let verified = if ids.is_empty() {
                    let check = browser.page(&search(&f, model, 1)?)?;
                    check["total"] == 0
                        && check["next"] != true
                        && check["cards"].as_array().is_some_and(Vec::is_empty)
                } else {
                    true
                };
                if verified {
                    scopes.push((f.clone(), model.to_owned()));
                }
            }
            source_filters.push((f.clone(), ids, model.to_owned()));
        }
    }
    let pages_done = std::time::Instant::now();
    let (fresh, missing) = enrich(&browser, c, &mut cars)?;
    for card in cars.values_mut() {
        if card["url"]
            .as_str()
            .is_some_and(|url| url.starts_with(BIKE_ROOT))
            && card["specs"]["Model"].is_string()
        {
            card["model"] = card["specs"]["Model"].clone();
        }
    }
    let checks = history::check_missing(c, &cars, &scopes, |id, url| {
        browser.confirmed_closed(id, url)
    })?;
    let enriched = std::time::Instant::now();
    drop(browser);
    let matched = matched_count(&cars, &source_filters);
    let cached = cars.len() - fresh - missing;
    let saving = std::time::Instant::now();
    let result = save_checked(c, cars, &scopes, &source_filters, &checks)?;
    if env::var_os("MOTORWATCH_TIMINGS").is_some() {
        eprintln!(
            "scraper startup={:?} pages={:?} details={:?} cleanup_and_match={:?} save={:?} cached={cached} fresh={fresh} missing={missing}",
            opened - started,
            pages_done - opened,
            enriched - pages_done,
            saving - enriched,
            saving.elapsed()
        );
    }
    Ok(format!(
        "{result} out of {searches} · {matched} matches · {fresh} details updated, {missing} unavailable"
    ))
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
    let page=b.page("data:text/html,<tm-search-header-result-count>1 result</tm-search-header-result-count><a href='https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/123'>2017 BMW i8<br>41,000 km<br>Asking price $62,000</a>")?;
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
        let submit =
            |c: &mut Connection, v: &V| save(c, HashMap::from([("1".into(), v.clone())]), &[]);
        let current = |c: &Connection, cover: &str| {
            c.query_row(
                DETAIL_CACHE,
                params!["1", v["price"].as_i64(), v["km"].as_i64(), cover],
                |r| r.get::<_, bool>(1),
            )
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
            "SELECT json_array_length(photos)=1 AND photos_due_at-details_at=604800 FROM listings",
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
        assert!(
            c.query_row("SELECT details_at IS NULL FROM listings", [], |r| r
                .get::<_, bool>(0))?
        );
        v["fresh"] = json!(true);
        v["specs"] = json!({"Seats":"5"});
        submit(&mut c, &v)?;
        assert_eq!(version(&c)?, 3);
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
