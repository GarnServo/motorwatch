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
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(100));
            ensure!(b.driver.try_wait()?.is_none(), "ChromeDriver exited");
            if ureq::get("http://127.0.0.1:9515/status")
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
    fn details(&self, id: &str, url: &str) -> Result<V> {
        ensure!(
            url.starts_with("https://www.trademe.co.nz/a/motors/cars/"),
            "Invalid listing link"
        );
        self.post(&format!("{}/url", self.session), json!({"url":url}))?;
        let mut previous = V::Null;
        for (attempt, ms) in [600, 600, 400, 500, 700, 900, 1100].into_iter().enumerate() {
            thread::sleep(Duration::from_millis(ms));
            let value = self.post(
                &format!("{}/execute/sync", self.session),
                json!({"script":include_str!("details.js"),"args":[id]}),
            )?;
            if attempt > 0 && value.is_object() && value == previous {
                return Ok(value);
            }
            previous = value;
        }
        anyhow::bail!("No detail fields found")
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
                json!({"script":include_str!("cards.js"),"args":[]}),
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
pub(super) fn search(f: &Filter, model: &str, page: u64) -> Result<String> {
    let mut url = "https://www.trademe.co.nz/a/motors/cars".to_string();
    for slug in [f.make.as_deref().unwrap_or(""), model] {
        ensure!(
            slug.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_ ".contains(c)),
            "Invalid search slug"
        );
        if !slug.is_empty() {
            url.push('/');
            url.push_str(&slug.to_lowercase().replace(' ', "-"))
        }
    }
    url += &format!("/search?auto_category_jump=false&page={page}");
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
) -> Result<usize> {
    let mut groups = HashMap::new();
    if !scopes.is_empty() {
        for (id, v) in cars {
            let key = (
                v["make"].as_str().unwrap_or("").to_ascii_lowercase(),
                v["model"].as_str().unwrap_or("").to_ascii_lowercase(),
                v["year"].as_i64(),
            );
            groups.entry(key).or_insert_with(Vec::new).push((id, v));
        }
    }
    if scopes.is_empty() {
        return Ok(0);
    }
    let mut closed = 0;
    let mut seen = std::collections::HashSet::new();
    let mut expire = tx.prepare(
        "UPDATE listings SET expired_at=?,relisted_as=? WHERE listing_id=? AND expired_at IS NULL",
    )?;
    let mut inherit =
        tx.prepare("INSERT OR IGNORE INTO sent SELECT filter,?1,price FROM sent WHERE id=?2")?;
    let mut q=tx.prepare("SELECT listing_id,year,kilometres,price,location,photo,make,model,json_extract(specs,'$.\"Number plate\"') FROM listings
 WHERE expired_at IS NULL AND (?1='' OR make=?1 COLLATE NOCASE) AND (?2='' OR model=?2 COLLATE NOCASE)
 AND (?3 IS NULL OR year>=?3) AND (?4 IS NULL OR price>=?4) AND (?5 IS NULL OR price<=?5)
 AND (?6 IS NULL OR kilometres<=?6) AND (?7 IS NULL OR region_id=?7) AND (?8 IS NULL OR listed_as=?8)")?;
    for (f, model) in scopes {
        let make = f.make.as_deref().unwrap_or("");
        // Completed searches can differ in name or attributes but cover the same SQL scope.
        if !seen.insert((
            make,
            model,
            f.year_min,
            f.min_price,
            f.max_price,
            f.max_kms,
            f.region_id,
            f.kind(),
        )) {
            continue;
        }
        let mut rows = q.query(params![
            make,
            model,
            f.year_min,
            f.min_price,
            f.max_price,
            f.max_kms,
            f.region_id,
            f.kind()
        ])?;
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
            let key = (make.to_ascii_lowercase(), model.to_ascii_lowercase(), year);
            let mut possible = groups
                .get(&key)
                .into_iter()
                .flatten()
                .copied()
                .filter(|(_, v)| {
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
    let tx = c.transaction()?;
    let now = Local::now()
        .naive_local()
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string();
    let mut added = 0;
    {
        let mut insert =
            tx.prepare("INSERT OR IGNORE INTO listings(listing_id,date_scraped) VALUES(?,?)")?;
        let mut update=tx.prepare("UPDATE listings SET
        specs=CASE WHEN ?1 IS NULL THEN specs ELSE json_patch(coalesce(specs,'{}'),?1) END,
        details_at=CASE WHEN ?1 IS NOT NULL THEN unixepoch()
            WHEN price IS NOT ?7 OR kilometres IS NOT ?8 THEN NULL ELSE details_at END,
        photo=coalesce(?2,photo),location=coalesce(?3,location),fuel=coalesce(?4,fuel),engine=coalesce(?5,engine),
        relisted_as=NULL,title=?6,price=?7,kilometres=?8,year=?9,make=?10,model=?11,url=?12,listed_as=?13,
        region_id=?14,last_seen=?15,expired_at=NULL,is_new=?16 WHERE listing_id=?17")?;
        for (id, v) in &cars {
            let n = insert.execute(params![id, now])?;
            added += n;
            update.execute(params![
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
                n,
                id
            ])?;
        }
    }
    let closed = reconcile(&tx, &cars, scopes, &now)?;
    tx.commit()?;
    Ok(format!(
        "{} listings seen, {added} new, {closed} closed · {} searches verified",
        cars.len(),
        scopes.len()
    ))
}
// Read details once per listing per week unless a card changes.
fn enrich(
    browser: &Browser,
    c: &Connection,
    cars: &mut HashMap<String, V>,
) -> Result<(usize, usize)> {
    let mut lookup=c.prepare("SELECT specs FROM listings WHERE listing_id=?1 AND details_at>unixepoch()-604800 AND price IS ?2 AND kilometres IS ?3")?;
    let mut missing = 0;
    let mut fresh = 0;
    let mut failed = 0;
    let total = cars.len();
    for (i, (id, card)) in cars.iter_mut().enumerate() {
        use rusqlite::OptionalExtension;
        let cached: Option<String> = lookup
            .query_row(
                params![id, card["price"].as_i64(), card["km"].as_i64()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(data) = cached {
            card["specs"] = serde_json::from_str(&data)?;
            continue;
        }
        if failed >= 4 {
            missing += 1;
            continue;
        }
        *PROGRESS.lock().unwrap() = format!("Vehicle details · {} of {total}", i + 1);
        match browser.details(id, card["url"].as_str().unwrap_or("")) {
            Ok(specs) => {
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
    Ok((fresh, missing))
}
pub fn collect(c: &mut Connection, filters: Vec<Filter>, limit: u64) -> Result<String> {
    let started = std::time::Instant::now();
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
                if !ids.is_empty() || browser.page(&search(&f, model, 1)?)?["total"] == 0 {
                    scopes.push((f.clone(), model.to_owned()));
                }
            }
            source_filters.push((f.clone(), ids));
        }
    }
    let pages_done = std::time::Instant::now();
    let (fresh, missing) = enrich(&browser, c, &mut cars)?;
    let enriched = std::time::Instant::now();
    drop(browser);
    let matched = cars
        .iter()
        .filter(|(id, card)| {
            let attrs = filters::attributes(
                &card["specs"],
                card["fuel"].as_str(),
                card["engine"].as_str(),
            );
            source_filters
                .iter()
                .any(|(f, ids)| ids.contains(id.as_str()) && f.accepts(&attrs))
        })
        .count();
    let cached = cars.len() - fresh - missing;
    let saving = std::time::Instant::now();
    let result = save(c, cars, &scopes)?;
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
