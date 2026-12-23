//! A watch says what to look for, when to check and who to tell.
//! Searches and alert rules are derived from it, so they cannot disagree.
use super::*;

pub const FILE: &str = "watches.json";
const INTERVALS: [u32; 9] = [0, 15, 30, 60, 120, 240, 360, 720, 1440];

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    All,
    Deals,
}

#[derive(Clone, Default, Deserialize, Serialize, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Alert {
    pub mode: Mode,
    min_price: Option<i64>,
    max_price: Option<i64>,
    days_back: Option<u32>,
    min_discount: Option<f64>,
    min_comps: Option<usize>,
    pub channels: Vec<String>,
    // Read from older files and dropped at the next save. The comparison
    // engine now finds the similar vehicles.
    #[serde(skip_serializing)]
    year_window: serde::de::IgnoredAny,
    #[serde(skip_serializing)]
    km_window: serde::de::IgnoredAny,
}

#[derive(Clone, Deserialize, Serialize, Debug)]
pub struct Watch {
    // Sent history and results refer to this, so a rename keeps both.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    filter: Filter,
    #[serde(default)]
    pub alert: Alert,
    // Minutes between checks. Zero means only when asked.
    pub interval: u32,
    #[serde(default = "evening")]
    hour: u32,
    #[serde(default)]
    minute: u32,
    #[serde(default)]
    paused: bool,
}
fn evening() -> u32 {
    18
}

#[derive(Clone, Deserialize)]
pub struct Book {
    pub watches: Vec<Watch>,
    pub max_pages: u64,
}

// An alert rule with the channels it reports to.
#[derive(Clone)]
pub struct Rule {
    pub filter: Filter,
    pub channels: Vec<String>,
    // Vehicles its search returned, when only Trade Me can tell what fits.
    pub found: Option<std::collections::HashSet<String>>,
}
impl Rule {
    pub fn look_up(&mut self, c: &Connection, searches: &[Filter]) -> Result<()> {
        if let Some(s) = searches.iter().find(|s| s.key() == self.filter.key()) {
            self.found = scrape::found(c, s)?;
        }
        // A motorcycle's model is a search phrase. Trade Me decided what fits.
        if self.filter.motorcycle() && self.found.is_some() {
            self.filter.model = V::Null;
        }
        Ok(())
    }
}

impl Watch {
    // A price limit on the alert is not part of the search, so dearer vehicles
    // still count towards estimates. A limit on the search keeps them out.
    pub fn search(&self) -> Filter {
        Filter {
            id: self.id.clone(),
            name: self.name.clone(),
            ..self.filter.clone()
        }
    }
    pub fn rule(&self) -> Option<Rule> {
        let a = &self.alert;
        (a.mode != Mode::Off).then(|| Rule {
            filter: Filter {
                min_price: a.min_price.or(self.filter.min_price),
                max_price: a.max_price.or(self.filter.max_price),
                days_back: a.days_back,
                min_discount: a.min_discount,
                min_comps: a.min_comps,
                all_matches: a.mode == Mode::All,
                ..self.search()
            },
            channels: a.channels.clone(),
            found: None,
        })
    }
    // The stored vehicles this watch is about, for the MCP tools.
    pub fn query(&self) -> V {
        json!(Filter {
            min_price: self.alert.min_price.or(self.filter.min_price),
            max_price: self.alert.max_price.or(self.filter.max_price),
            ..self.search()
        })
    }
    pub fn due(&self, minute: u32) -> bool {
        !self.paused
            && match self.interval {
                0 => false,
                1440 => minute == self.hour * 60 + self.minute,
                n => minute.is_multiple_of(n),
            }
    }
    // The latest time before `now` that a daily check should have started.
    pub fn last_due(&self, now: chrono::NaiveDateTime) -> Option<chrono::NaiveDateTime> {
        if self.paused || self.interval != 1440 {
            return None;
        }
        let today = now.date().and_hms_opt(self.hour, self.minute, 0)?;
        Some(if today < now {
            today
        } else {
            today - chrono::Duration::days(1)
        })
    }
    pub fn sends(&self) -> bool {
        self.alert.mode != Mode::Off && !self.alert.channels.is_empty()
    }
    fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "Name this watch");
        ensure!(
            self.name.chars().count() <= 80,
            "Use at most 80 characters for a name"
        );
        let f = &self.filter;
        let a = &self.alert;
        let priced = |low: Option<i64>, high: Option<i64>| low.is_some() || high.is_some();
        ensure!(
            !(priced(f.min_price, f.max_price) && priced(a.min_price, a.max_price)),
            "Set price limits on the search or on the alert, not on both"
        );
        ensure!(
            f.motorcycle()
                || f.make.as_deref().is_some_and(|m| !m.trim().is_empty())
                || f.models()?.iter().all(|m| m.trim().is_empty()),
            "Enter a make for the model"
        );
        f.check_attributes()?;
        for model in f.models()? {
            scrape::search(f, model, 1)?;
        }
        ensure!(
            [(a.min_price, a.max_price), (f.min_price, f.max_price)]
                .iter()
                .all(|limits| !matches!(limits, (Some(a), Some(b)) if a > b)),
            "Minimum price exceeds maximum"
        );
        ensure!(
            a.mode != Mode::Deals || a.min_comps.unwrap_or(2) >= 2,
            "Choose at least two comparisons"
        );
        ensure!(
            a.min_discount.unwrap_or(0.) <= 100.,
            "A discount cannot exceed 100%"
        );
        ensure!(
            INTERVALS.contains(&self.interval)
                && self.hour < 24
                && self.minute < 60
                && a.channels
                    .iter()
                    .all(|k| notify::CHANNELS.contains(&k.as_str())),
            "Invalid schedule or channel"
        );
        Ok(())
    }
}

impl Book {
    fn validate(&self) -> Result<()> {
        ensure!((1..=100).contains(&self.max_pages), "Use 1–100 pages");
        let mut names = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        for w in &self.watches {
            w.validate()?;
            ensure!(!w.id.is_empty() && ids.insert(&w.id), "Invalid watch");
            ensure!(
                names.insert(w.name.trim().to_lowercase()),
                "Another watch is already called {}",
                w.name.trim()
            );
        }
        Ok(())
    }
}

fn empty() -> V {
    json!({"watches":[],"max_pages":10})
}
pub fn document() -> Result<V> {
    let content = config(FILE)?;
    Ok(if content.is_null() { empty() } else { content })
}
pub fn book() -> Result<Book> {
    serde_json::from_value(document()?).context("Check watches.json")
}

// Store only what was chosen.
fn sparse(value: &mut V) {
    let Some(map) = value.as_object_mut() else {
        return;
    };
    for v in map.values_mut() {
        sparse(v);
        // Browsers send 10.0 back as 10, which must still match what is stored.
        if let Some(n) = v.as_f64().filter(|n| v.is_f64() && n.fract() == 0.) {
            *v = json!(n as i64);
        }
    }
    map.retain(|_, v| {
        !v.is_null()
            && *v != json!(false)
            && *v != json!("")
            && v.as_object().is_none_or(|o| !o.is_empty())
            && v.as_array().is_none_or(|a| !a.is_empty())
    });
}
fn stored(w: &Watch) -> Result<V> {
    let mut value = serde_json::to_value(w)?;
    value["filter"].as_object_mut().unwrap().remove("name");
    // An explicit choice of auctions must survive.
    let auctions = w.filter.classifieds == Some(false);
    sparse(&mut value);
    if auctions {
        value["filter"]["classifieds"] = json!(false);
    }
    Ok(value)
}

fn write(document: &V) -> Result<()> {
    let tmp = path("watches.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(document)?)?;
    fs::rename(tmp, path(FILE))?;
    browse::SEARCH_EPOCH.fetch_add(1, Ordering::Release);
    browse::EPOCH.fetch_add(1, Ordering::Release);
    Ok(())
}

// Replace, add or remove one watch. `previous` must still be what is stored.
fn edit(document: &mut V, previous: &V, value: Option<Watch>) -> Result<Option<String>> {
    let watches = document["watches"]
        .as_array_mut()
        .context("Check watches.json")?;
    let index = if previous.is_null() {
        None
    } else {
        Some(
            watches
                .iter()
                .position(|w| w == previous)
                .context("This watch changed. Reload before editing.")?,
        )
    };
    let id = match (index, value) {
        (Some(i), None) => {
            watches.remove(i);
            None
        }
        (None, None) => anyhow::bail!("Unknown watch"),
        (index, Some(mut w)) => {
            w.name = w.name.trim().to_owned();
            w.id = match index {
                Some(i) => watches[i]["id"].as_str().unwrap_or("").to_owned(),
                None => {
                    // Never reuse an id. A new watch must not inherit sent history.
                    let mut n = Local::now().timestamp_millis();
                    while watches.iter().any(|w| w["id"] == format!("w{n}")) {
                        n += 1;
                    }
                    format!("w{n}")
                }
            };
            let id = w.id.clone();
            let next = stored(&w)?;
            match index {
                Some(i) => watches[i] = next,
                None => watches.push(next),
            }
            Some(id)
        }
    };
    serde_json::from_value::<Book>(document.clone())?.validate()?;
    Ok(id)
}

pub fn save(previous: &V, value: Option<Watch>) -> Result<()> {
    let mut next = document()?;
    edit(&mut next, previous, value)?;
    write(&next)
}

// Every stored vehicle that this watch ever found.
pub fn vehicles(c: &Connection, id: &str) -> Result<std::collections::HashSet<String>> {
    let mut st = c.prepare_cached("SELECT listing_id FROM watch_vehicles WHERE watch=?")?;
    Ok(st
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

// The vehicles that this watch found and no other watch did.
pub fn only_found(c: &Connection, id: &str) -> Result<Vec<String>> {
    let ids: Vec<_> = book()?.watches.into_iter().map(|w| w.id).collect();
    let mut st = c.prepare(
        "SELECT v.listing_id FROM watch_vehicles v JOIN listings USING(listing_id)
         WHERE v.watch=?1 AND NOT EXISTS(SELECT 1 FROM watch_vehicles o
         WHERE o.listing_id=v.listing_id AND o.watch<>?1
         AND o.watch IN (SELECT value FROM json_each(?2)))",
    )?;
    Ok(st
        .query_map(params![id, json!(ids).to_string()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

// Receipts of sent messages stay, so nothing is announced twice.
pub fn remove_with_vehicles(previous: &V) -> Result<()> {
    // A running check could put the vehicles straight back.
    let _slot = BrowserSlot::claim().context("Wait for the current check to finish")?;
    let id = previous["id"].as_str().context("Unknown watch")?;
    let mut c = db()?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let vehicles = only_found(&tx, id)?;
    for table in [
        "listings",
        "awaiting_match",
        "watch_vehicles",
        "search_memberships",
        "closure_checks",
        "price_changes",
    ] {
        // Only the first check creates the memberships and closure checks.
        if tx.table_exists(None, table)? {
            let mut st = tx.prepare(&format!("DELETE FROM {table} WHERE listing_id=?"))?;
            for vehicle in &vehicles {
                st.execute([vehicle])?;
            }
        }
    }
    let mut unlink = tx.prepare("UPDATE listings SET relisted_as=NULL WHERE relisted_as=?")?;
    for vehicle in &vehicles {
        unlink.execute([vehicle])?;
    }
    drop(unlink);
    save(previous, None)?;
    scrape::publish(tx)?;
    valuation::update(&c);
    Ok(())
}

// Forget what deleted watches found.
pub fn adopt(c: &Connection) -> Result<()> {
    // Damaged settings are reported on the page and must not stop the start.
    let Ok(book) = book() else {
        return Ok(());
    };
    let tx = c.unchecked_transaction()?;
    let ids: Vec<_> = book.watches.iter().map(|w| &w.id).collect();
    tx.execute(
        "DELETE FROM watch_vehicles WHERE watch NOT IN (SELECT value FROM json_each(?))",
        [json!(ids).to_string()],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn set_pages(previous: &V, pages: u64) -> Result<()> {
    let mut next = document()?;
    ensure!(
        next["max_pages"] == *previous,
        "Settings changed. Reload before editing."
    );
    ensure!((1..=100).contains(&pages), "Use 1–100 pages");
    next["max_pages"] = json!(pages);
    write(&next)
}

pub fn named(name: &str) -> Result<Watch> {
    book()?
        .watches
        .into_iter()
        .find(|w| w.name == name)
        .context("Unknown watch")
}

// The name of the watch at an address, where its id is percent-encoded.
pub fn title(address: &str) -> Option<String> {
    let encoded = |id: &str| {
        id.bytes()
            .map(|b| match b {
                b if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) => {
                    char::from(b).to_string()
                }
                b => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    let _guard = CONFIG.read().unwrap();
    let watches = book().ok()?.watches;
    let watch = watches.into_iter().find(|w| encoded(&w.id) == address)?;
    Some(watch.name)
}

// The MCP tools use one flat list of arguments.
fn apply(target: &mut V, args: &V) {
    for (key, value) in args.as_object().unwrap() {
        match key.as_str() {
            "run_now" | "name" => {}
            "interval" | "hour" | "minute" => target[key] = value.clone(),
            // A watch that limits its search keeps its limits there.
            "min_price" | "max_price" => {
                let f = &target["filter"];
                let part = if f["min_price"].is_null() && f["max_price"].is_null() {
                    "alert"
                } else {
                    "filter"
                };
                target[part][key] = value.clone();
            }
            "min_discount" => {
                target["alert"][key] = value.clone();
                if target["alert"]["mode"].as_str().unwrap_or("off") != "off" {
                    target["alert"]["mode"] = json!(if value.is_null() { "all" } else { "deals" });
                }
            }
            "channel" => {
                let discount = args
                    .get("min_discount")
                    .unwrap_or(&target["alert"]["min_discount"]);
                let mode = match (value.is_null(), discount.is_null()) {
                    (true, _) => "off",
                    (_, true) => "all",
                    _ => "deals",
                };
                target["alert"]["mode"] = json!(mode);
                target["alert"]["channels"] = if value.is_null() {
                    json!([])
                } else {
                    json!([value])
                };
            }
            _ => target["filter"][key] = value.clone(),
        }
    }
}

pub fn change(tool: &str, args: &V) -> Result<V> {
    let guard = CONFIG.write().unwrap();
    let mut document = document()?;
    let name = args["name"].as_str().context("Missing name")?;
    let previous = document["watches"]
        .as_array()
        .and_then(|a| a.iter().find(|w| w["name"] == name))
        .cloned()
        .unwrap_or(V::Null);
    let creating = matches!(tool, "watch_vehicle" | "preview_watch");
    ensure!(creating || !previous.is_null(), "Unknown watch");
    let mut draft = if creating {
        json!({"name":name,"filter":{},"alert":{}})
    } else {
        previous.clone()
    };
    match tool {
        "pause_watch" => draft["paused"] = json!(true),
        "resume_watch" => draft["paused"] = json!(false),
        _ => apply(&mut draft, args),
    }
    let watch: Watch = serde_json::from_value(draft)?;
    if creating && !previous.is_null() {
        let mut same = stored(&watch)?;
        same["id"] = previous["id"].clone();
        ensure!(
            same == previous,
            "Watch already exists with different settings. Use update_watch or another name."
        );
    }
    let existed = creating && !previous.is_null();
    let channel = args["channel"].as_str();
    let ready = match channel {
        Some(k) => {
            let channels = serde_json::to_value(notify::public()?)?;
            channels[k]["enabled"] == true && channels[k]["configured"] == true
        }
        None => true,
    };
    if tool == "preview_watch" {
        watch.validate()?;
        return Ok(
            json!({"name":name,"watch":stored(&watch)?,"channel_ready":ready,"saved":false}),
        );
    }
    let before = document.clone();
    let id = if existed {
        previous["id"].as_str().map(str::to_owned)
    } else {
        edit(&mut document, &previous, Some(watch))?
    };
    let changed = before != document;
    if changed {
        if let Some(k) = channel {
            ensure!(ready, "Set up and enable {k} in Notifications first");
        }
        write(&document)?;
    }
    drop(guard);
    let saved = document["watches"]
        .as_array()
        .and_then(|a| a.iter().find(|w| w["name"] == name));
    let mut result = json!({"name":name,"watch":saved,"changed":changed,"saved":true});
    if changed && creating && args["run_now"] == true {
        match start(JobKind::Scraper, id.into_iter().collect(), None) {
            Ok(run) => result["run"] = json!(run),
            Err(e) => result["run_error"] = json!(e.to_string()),
        }
    }
    Ok(result)
}

// What the last check of each watch found, for its card.
pub fn init(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS watch_checks(
        watch TEXT PRIMARY KEY, checked TEXT NOT NULL, vehicles INTEGER NOT NULL,
        problem TEXT) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS watch_vehicles(
        watch TEXT NOT NULL, listing_id TEXT NOT NULL,
        PRIMARY KEY(watch,listing_id)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS watch_vehicles_listing ON watch_vehicles(listing_id);",
    )?;
    Ok(())
}
#[derive(Serialize)]
pub struct Check {
    pub watch: String,
    // In local time, without an offset.
    pub checked: String,
    vehicles: i64,
    problem: Option<String>,
}
#[cfg(test)]
impl Check {
    pub fn at(watch: &str, checked: &str) -> Self {
        Self {
            watch: watch.into(),
            checked: checked.into(),
            vehicles: 0,
            problem: None,
        }
    }
}
pub fn checks(c: &Connection) -> Result<Vec<Check>> {
    let mut st = c.prepare_cached("SELECT watch,checked,vehicles,problem FROM watch_checks")?;
    Ok(st
        .query_map([], |r| {
            Ok(Check {
                watch: r.get(0)?,
                checked: r.get(1)?,
                vehicles: r.get(2)?,
                problem: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

// Versions before watches used these files. Starting without their contents
// would look like losing them.
pub fn refuse_old_files() -> Result<()> {
    let old = ["searches.json", "alerts.json"];
    ensure!(
        path(FILE).exists() || !old.iter().any(|name| path(name).exists()),
        OUTDATED
    );
    Ok(())
}

#[test]
fn edits_one_watch_and_refuses_a_stale_copy() -> Result<()> {
    let mut book = empty();
    let watch = |v| serde_json::from_value::<Watch>(v).unwrap();
    let new = json!({"name":" i8 ","interval":1440,"filter":{"make":"bmw","model":"i8","classifieds":false},
        "alert":{"mode":"deals","max_price":9,"min_discount":10,"year_window":2,"km_window":5000}});
    let id = edit(&mut book, &V::Null, Some(watch(new.clone())))?.unwrap();
    assert!(edit(&mut book.clone(), &V::Null, Some(watch(new.clone()))).is_err());
    let before = book["watches"][0].clone();
    assert_eq!(before["name"], "i8");
    assert_eq!(before["filter"]["classifieds"], false);
    assert_eq!(before["alert"]["min_discount"], json!(10));
    // An older file still opens, without the limits the engine replaced.
    assert!(before["alert"].get("year_window").is_none());
    let mut renamed = before.clone();
    renamed["name"] = json!("Coupe");
    edit(&mut book, &before, Some(watch(renamed.clone())))?;
    assert_eq!(book["watches"][0]["id"], id);
    assert!(edit(&mut book, &before, None).is_err());
    for bad in [
        json!({"name":"x","interval":7}),
        json!({"name":"x","interval":60,"filter":{"model":"i8"}}),
        json!({"name":"x","interval":60,"filter":{"max_price":5},"alert":{"max_price":4}}),
        json!({"name":"x","interval":60,"filter":{"min_price":5,"max_price":1}}),
        json!({"name":"x","interval":60,"alert":{"min_price":5,"max_price":1}}),
        json!({"name":"x","interval":60,"alert":{"channels":["fax"]}}),
    ] {
        assert!(edit(&mut book.clone(), &V::Null, Some(watch(bad))).is_err());
    }
    let current = book["watches"][0].clone();
    edit(&mut book, &current, None)?;
    assert_eq!(book, empty());
    Ok(())
}

#[test]
fn price_limits_apply_to_the_alert_or_to_the_search() {
    let w: Watch = serde_json::from_value(json!({"id":"w1","name":"Cheap","interval":15,
        "filter":{"make":"mazda"},"alert":{"mode":"all","max_price":8000,"channels":["email"]}}))
    .unwrap();
    assert_eq!(w.search().max_price, None);
    let rule = w.rule().unwrap();
    assert_eq!(rule.filter.max_price, Some(8000));
    assert_eq!(rule.filter.key(), "w1");
    assert!(w.due(30) && !w.due(31) && w.sends());
    let mut limited = w.clone();
    (limited.filter.max_price, limited.alert.max_price) = (Some(9000), None);
    assert_eq!(limited.search().max_price, Some(9000));
    assert_eq!(limited.rule().unwrap().filter.max_price, Some(9000));
    let paused = Watch { paused: true, ..w };
    assert!(!paused.due(30));
}

#[test]
fn assistant_arguments_map_to_one_watch() {
    let mut w = json!({"filter":{},"alert":{}});
    apply(
        &mut w,
        &json!({"name":"x","make":"mazda","max_price":5,"channel":"email","interval":60}),
    );
    assert_eq!(
        w["alert"],
        json!({"max_price":5,"mode":"all","channels":["email"]})
    );
    apply(&mut w, &json!({"min_discount":10}));
    assert_eq!(w["alert"]["mode"], "deals");
    apply(&mut w, &json!({"channel":null}));
    assert_eq!(w["alert"]["mode"], "off");
    let mut w = json!({"filter":{"min_price":2},"alert":{}});
    apply(&mut w, &json!({"max_price":5}));
    assert_eq!(
        w,
        json!({"filter":{"min_price":2,"max_price":5},"alert":{}})
    );
}
