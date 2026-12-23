//! What each vehicle is worth, kept up to date as the market changes.
//!
//! Only writers call `refresh`. Everything else reads the `valuations` table.
//! See docs/comparison-engine.md.
use super::*;
use rusqlite::{OptionalExtension, Transaction};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;
mod model;
mod traits;
use model::{Estimate, Factor, RANGE, Vehicle};
pub use traits::Condition;
use traits::{Advert, Family, Gearbox, Traits};

// Raise this when a change to the engine must revalue every vehicle.
const ENGINE: u32 = 1;
// A sold vehicle still shows what its kind asks for, until prices have moved on.
const MEMORY_DAYS: i64 = 120;
// Half as much again either way is a guess, so it stays unsaid.
const WIDEST: f64 = 0.5;
const LEAST_SIMILAR: usize = 2;
// Smaller effects are rounding to a buyer.
const LEAST_EFFECT: f64 = 0.02;

/// How a price compares with its estimate.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    /// So cheap that something is probably wrong with the vehicle or the advert.
    Check,
    Great,
    Good,
    Fair,
    Above,
    High,
}
impl Rating {
    pub fn of(price: f64, estimate: f64, low: f64, high: f64) -> Self {
        // A quarter of prices fall below this point, and a quarter above its mirror.
        let part = 0.6745 / RANGE;
        let good = estimate * (low / estimate).powf(part);
        let above = estimate * (high / estimate).powf(part);
        match price {
            p if p < low && p < estimate * 0.5 => Self::Check,
            p if p < low => Self::Great,
            p if p < good => Self::Good,
            p if p > high => Self::High,
            p if p > above => Self::Above,
            _ => Self::Fair,
        }
    }
    pub fn deal(self) -> bool {
        matches!(self, Self::Check | Self::Great | Self::Good)
    }
}

/// The part of a valuation that lists, alerts and messages use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Worth {
    pub estimate: i64,
    pub low: i64,
    pub high: i64,
    pub similar: usize,
}
/// The columns that `Worth::read` expects, from `valuations v`.
pub const WORTH: &str = "v.estimate,v.low,v.high,v.similar";
impl Worth {
    pub fn read(r: &rusqlite::Row, at: usize) -> rusqlite::Result<Option<Self>> {
        let Some(estimate) = r.get(at)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            estimate,
            low: r.get(at + 1)?,
            high: r.get(at + 2)?,
            similar: r.get(at + 3)?,
        }))
    }
    pub fn rate(&self, price: i64) -> Rating {
        Rating::of(
            price as f64,
            self.estimate as f64,
            self.low as f64,
            self.high as f64,
        )
    }
    pub fn discount(&self, price: i64) -> f64 {
        100. * (1. - price as f64 / self.estimate as f64)
    }
}

// The parts of a listing that can change a valuation.
const INPUTS: [&str; 14] = [
    "make",
    "model",
    "listed_as",
    "title",
    "price",
    "kilometres",
    "year",
    "url",
    "fuel",
    "engine",
    "specs",
    "facts",
    "expired_at",
    "relisted_as",
];
const TRIGGERS: [&str; 6] = [
    "value_INSERT_NEW",
    "value_DELETE_OLD",
    "value_UPDATE_NEW",
    "value_UPDATE_OLD",
    "value_released",
    "value_gone",
];

/// Remove what depends on the generated make and model, before they are rebuilt.
pub fn detach(c: &Connection) -> Result<()> {
    for name in TRIGGERS {
        c.execute_batch(&format!("DROP TRIGGER IF EXISTS {name}"))?;
    }
    c.execute_batch("DROP INDEX IF EXISTS valuation_market")?;
    Ok(())
}

pub fn init(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS valuations(
          listing_id TEXT PRIMARY KEY, estimate INTEGER, low INTEGER, high INTEGER,
          similar INTEGER NOT NULL, odd INTEGER NOT NULL, scope TEXT NOT NULL,
          factors TEXT NOT NULL, peers TEXT NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS valuation_dirty(
          vehicle_type TEXT, make TEXT, model TEXT, version INTEGER NOT NULL,
          PRIMARY KEY(vehicle_type,make,model)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS valuation_state(id INTEGER PRIMARY KEY CHECK(id=1), stamp TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS market_evidence(
          listing_id TEXT PRIMARY KEY, vehicle_type TEXT NOT NULL, make TEXT NOT NULL, model TEXT NOT NULL,
          title TEXT, price INTEGER NOT NULL, year INTEGER NOT NULL, kilometres INTEGER,
          facts TEXT, url TEXT, seen INTEGER NOT NULL) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS evidence_market ON market_evidence(vehicle_type,make,model);
        CREATE INDEX IF NOT EXISTS valuation_market ON listings(
          vehicle_type,canonical_make COLLATE NOCASE,canonical_model COLLATE NOCASE) WHERE year IS NOT NULL;",
    )?;
    let mark = |alias: &str| {
        format!(
            "INSERT INTO valuation_dirty SELECT {alias}.vehicle_type,lower({alias}.canonical_make),lower({alias}.canonical_model),1
             WHERE {alias}.canonical_make<>'' AND {alias}.canonical_model<>'' AND {alias}.year IS NOT NULL
             ON CONFLICT DO UPDATE SET version=version+1;"
        )
    };
    // A description matters only when it says the vehicle is off the road.
    let off = |alias: &str| {
        format!(
            "coalesce({alias}.description LIKE '%deregistered%' OR {alias}.description LIKE '%de-registered%',0)"
        )
    };
    let changed = INPUTS
        .map(|f| format!("OLD.{f} IS NOT NEW.{f}"))
        .join(" OR ");
    let changed = format!("{changed} OR {}<>{}", off("OLD"), off("NEW"));
    let update = format!("UPDATE OF {},description", INPUTS.join(","));
    for (action, alias, when) in [
        ("INSERT", "NEW", "1"),
        ("DELETE", "OLD", "1"),
        ("UPDATE", "NEW", changed.as_str()),
        ("UPDATE", "OLD", changed.as_str()),
    ] {
        let event = if action == "UPDATE" { &update } else { action };
        c.execute_batch(&format!(
            "CREATE TRIGGER IF NOT EXISTS value_{action}_{alias} AFTER {event} ON listings
             WHEN {when} BEGIN {} END;",
            mark(alias)
        ))?;
    }
    c.execute_batch(&format!(
        "CREATE TRIGGER IF NOT EXISTS value_released AFTER DELETE ON awaiting_match BEGIN {} END;
         CREATE TRIGGER IF NOT EXISTS value_gone AFTER DELETE ON listings BEGIN
         DELETE FROM valuations WHERE listing_id=OLD.listing_id; END;",
        mark("l").replace(
            "\n             WHERE",
            " FROM listings l WHERE l.listing_id=OLD.listing_id AND"
        )
    ))?;
    Ok(())
}

type Market = (String, String, String);

struct Row {
    id: String,
    title: String,
    traits: Traits,
    generation: Option<&'static str>,
    price: Option<f64>,
    // Vehicles from a market survey are evidence, and are never shown as listings.
    listed: bool,
}

fn json(text: Option<&str>) -> V {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or(V::Null)
}
fn today() -> i64 {
    chrono::Utc::now().timestamp() / 86400
}
pub fn now_year() -> f64 {
    use chrono::Datelike;
    let now = Local::now();
    f64::from(now.year()) + f64::from(now.ordinal0()) / 365.
}

// Other models in the same market, such as an Axela for a Mazda3.
fn relatives(c: &Connection, market: &Market) -> Result<Vec<String>> {
    let (kind, make, model) = market;
    let Some(family) = Family::of(kind == "motorcycle", make, model) else {
        return Ok(vec![model.clone()]);
    };
    let mut names: Vec<String> = c
        .prepare_cached(
            "SELECT DISTINCT lower(canonical_model) FROM listings
             WHERE vehicle_type=?1 AND canonical_make=?2 COLLATE NOCASE AND year IS NOT NULL
             UNION SELECT DISTINCT model FROM market_evidence WHERE vehicle_type=?1 AND make=?2",
        )?
        .query_map([kind, make], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    names.retain(|m| Family::of(false, make, m).is_some_and(|f| std::ptr::eq(f, family)));
    Ok(names)
}

fn load(c: &Connection, (kind, make, model): &Market, now: f64) -> Result<Vec<Row>> {
    let mut rows = c.prepare_cached(
        "SELECT listing_id,coalesce(title,''),year,price,kilometres,fuel,engine,specs,facts,description,
           coalesce(price>=300 AND coalesce(listed_as,'classifieds')<>'auctions' AND relisted_as IS NULL
             AND coalesce(julianday('now')-julianday(expired_at)<?4,expired_at IS NULL)
             AND listing_id NOT IN (SELECT listing_id FROM awaiting_match),0),1
         FROM listings WHERE vehicle_type=?1 AND canonical_make=?2 COLLATE NOCASE
           AND canonical_model=?3 COLLATE NOCASE AND year IS NOT NULL
         UNION ALL
         SELECT listing_id,coalesce(title,''),year,price,kilometres,NULL,NULL,NULL,facts,NULL,1,0
         FROM market_evidence WHERE vehicle_type=?1 AND make=?2 AND model=?3 AND seen>=?5
           AND listing_id NOT IN (SELECT listing_id FROM listings)",
    )?;
    let mut rows = rows.query(params![
        kind,
        make,
        model,
        MEMORY_DAYS,
        today() - MEMORY_DAYS
    ])?;
    let mut out: Vec<Row> = Vec::new();
    // Dealers advertise one vehicle again under a new number. Keep the newest.
    let mut plates: HashMap<String, usize> = HashMap::new();
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let text = |i| -> rusqlite::Result<Option<&str>> { Ok(r.get_ref(i)?.as_str_or_null()?) };
        let ad = Advert {
            bike: kind == "motorcycle",
            make,
            model,
            title: text(1)?.unwrap_or(""),
            year: r.get(2)?,
            km: r.get(4)?,
            fuel: text(5)?,
            engine: text(6)?,
            specs: json(text(7)?),
            facts: json(text(8)?),
            description: text(9)?,
        };
        let traits = Traits::read(&ad, now);
        let mut price = r.get::<_, Option<f64>>(3)?.filter(|_| !traits.odd);
        if !r.get::<_, bool>(10)? {
            price = None;
        }
        if let (Some(plate), Some(_)) = (ad.facts["plate"].as_str(), price) {
            let number = |id: &str| id.parse::<u64>().unwrap_or(0);
            if let Some(old) = plates.insert(plate.to_owned(), out.len()) {
                if number(&out[old].id) > number(&id) {
                    price = None;
                    plates.insert(plate.to_owned(), old);
                } else {
                    out[old].price = None;
                }
            }
        }
        out.push(Row {
            generation: traits::generation(&ad, traits.era),
            title: ad.title.to_owned(),
            id,
            traits,
            price,
            listed: r.get(11)?,
        });
    }
    Ok(out)
}

/// One step from a typical similar vehicle to this one, in dollars.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub label: String,
    pub dollars: i64,
}

#[derive(PartialEq, Debug)]
struct Valuation {
    worth: Option<Worth>,
    odd: bool,
    // What the similar vehicles have in common.
    scope: String,
    factors: String,
    // The closest vehicles, each with its price moved to match this one.
    peers: String,
}

fn round(price: f64) -> i64 {
    let step = match price {
        p if p >= 10_000. => 100.,
        p if p >= 2_000. => 50.,
        _ => 10.,
    };
    ((price / step).round() * step) as i64
}
fn thousands(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

fn label(factor: Factor, row: &Row, words: &[String]) -> Option<String> {
    let t = &row.traits;
    let choose = |known: Option<bool>, yes: &str, no: &str| {
        known.map(|k| if k { yes.to_owned() } else { no.to_owned() })
    };
    match factor {
        Factor::Age => Some(match row.generation {
            Some(name) => format!("{} {name}", t.year),
            None => t.year.to_string(),
        }),
        Factor::Distance => Some(t.km.map_or("Distance not given".into(), |km| {
            format!("{} km", thousands(km as i64))
        })),
        Factor::Gearbox => choose(
            t.gearbox.map(|g| g == Gearbox::Manual),
            "Manual gearbox",
            "Automatic gearbox",
        ),
        Factor::Engine => {
            let size = t.cc.map(|cc| match t.bike {
                true => format!("{cc} cc"),
                false => format!("{:.1} L", cc / 1000.),
            });
            let fuel = t.fuel.map(|f| {
                match f {
                    traits::Fuel::Petrol => "petrol",
                    traits::Fuel::Diesel => "diesel",
                    traits::Fuel::Hybrid => "hybrid",
                    traits::Fuel::PlugIn => "plug-in hybrid",
                    traits::Fuel::Electric => "electric",
                }
                .to_owned()
            });
            let text = [size, fuel].into_iter().flatten().collect::<Vec<_>>();
            (!text.is_empty()).then(|| format!("Engine: {}", text.join(" ")))
        }
        Factor::Body if t.all_wheels => Some("Four-wheel drive".into()),
        Factor::Body => Some(t.body.clone().unwrap_or("Two-wheel drive".into())),
        Factor::Origin => choose(t.nz_new, "NZ new", "Imported"),
        Factor::Seller => choose(t.dealer, "Sold by a dealer", "Private seller"),
        Factor::Condition => t.condition.map(|c| c.name().to_owned()),
        Factor::Trim => {
            // Give each word back the capitals it has in the title.
            let named: Vec<&str> = words
                .iter()
                .map(|w| {
                    row.title
                        .split(|c: char| !(c.is_alphanumeric() || c == '.'))
                        .find(|part| part.to_lowercase() == *w)
                        .unwrap_or(w)
                })
                .collect();
            Some(match named.is_empty() {
                true => "Trim and extras".into(),
                false => format!("Trim: {}", named.join(", ")),
            })
        }
    }
}

fn valuation(row: &Row, estimate: Option<Estimate>, rows: &[Row]) -> Option<Valuation> {
    if row.traits.odd {
        return Some(Valuation {
            worth: None,
            odd: true,
            scope: String::new(),
            factors: "[]".into(),
            peers: "[]".into(),
        });
    }
    let e = estimate.filter(|e| e.similar.len() >= LEAST_SIMILAR && e.spread * RANGE < WIDEST)?;
    let price = e.log.exp();
    let years = e.similar.iter().map(|&i| rows[i].traits.year);
    let (from, to) = (years.clone().min()?, years.max()?);
    let common = |f: &dyn Fn(&Row) -> bool| f(row) && e.similar.iter().all(|&i| f(&rows[i]));
    let mut scope = Vec::new();
    if let Some(name) = row.generation
        && common(&|r| r.generation == Some(name))
    {
        scope.push(name.to_owned());
    }
    for (kind, name) in [
        (Gearbox::Manual, "manual"),
        (Gearbox::Automatic, "automatic"),
    ] {
        if common(&|r| r.traits.gearbox == Some(kind)) {
            scope.push(name.to_owned());
        }
    }
    for (kind, name) in [(Condition::New, "new"), (Condition::Demo, "ex-demo")] {
        if common(&|r| r.traits.condition == Some(kind)) {
            scope.push(name.to_owned());
        }
    }
    scope.push(match from == to {
        true => from.to_string(),
        false => format!("{from} to {to}"),
    });
    let mut factors: Vec<Effect> = e
        .factors
        .iter()
        .filter(|(_, effect)| effect.abs() >= LEAST_EFFECT)
        .filter_map(|&(factor, effect)| {
            Some(Effect {
                label: label(factor, row, &e.words)?,
                dollars: ((price - price * (-effect).exp()) / 10.).round() as i64 * 10,
            })
        })
        .collect();
    factors.sort_by_key(|f| -f.dollars.abs());
    let peers: Vec<(&str, i64)> = e
        .peers
        .iter()
        .map(|&(i, log)| (rows[i].id.as_str(), round(log.exp())))
        .collect();
    Some(Valuation {
        worth: Some(Worth {
            estimate: round(price),
            low: round((e.log - RANGE * e.spread).exp()),
            high: round((e.log + RANGE * e.spread).exp()),
            similar: e.similar.len(),
        }),
        odd: false,
        scope: scope.join(", "),
        factors: serde_json::to_string(&factors).expect("factors are plain text"),
        peers: serde_json::to_string(&peers).expect("peers are plain text"),
    })
}

fn appraise(rows: &[Row]) -> Vec<Option<Valuation>> {
    let market: Vec<Vehicle> = rows
        .iter()
        .map(|r| Vehicle {
            traits: r.traits.clone(),
            price: r.price,
        })
        .collect();
    model::value(&market)
        .into_iter()
        .zip(rows)
        .map(|(estimate, row)| valuation(row, estimate, rows))
        .collect()
}

/// Mark every market for revaluation when the engine or the month has changed.
fn restamp(c: &Connection) -> Result<()> {
    let stamp = format!("{ENGINE}:{}", Local::now().format("%Y-%m"));
    let known: Option<String> = c
        .query_row("SELECT stamp FROM valuation_state", [], |r| r.get(0))
        .optional()?;
    if known.as_ref() == Some(&stamp) {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "INSERT INTO valuation_dirty
         SELECT DISTINCT vehicle_type,lower(canonical_make),lower(canonical_model),1 FROM listings
         WHERE canonical_make<>'' AND canonical_model<>'' AND year IS NOT NULL
         ON CONFLICT DO UPDATE SET version=version+1;",
    )?;
    tx.execute(
        "DELETE FROM market_evidence WHERE seen<?",
        [today() - MEMORY_DAYS],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO valuation_state VALUES(1,?)",
        [stamp],
    )?;
    tx.commit()?;
    Ok(())
}

/// Revalue the markets that changed. Returns whether any valuation did.
pub fn refresh(c: &Connection) -> Result<bool> {
    static WORKING: Mutex<()> = Mutex::new(());
    let _one = WORKING.lock().unwrap_or_else(|e| e.into_inner());
    restamp(c)?;
    let mut dirty: BTreeMap<Market, i64> = c
        .prepare_cached("SELECT vehicle_type,make,model,version FROM valuation_dirty")?
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?, r.get(2)?), r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let now = now_year();
    let mut any = false;
    while let Some(first) = dirty.keys().next().cloned() {
        let mut names = relatives(c, &first)?;
        // The last vehicle of a model may be gone. Its mark still has to clear.
        if !names.contains(&first.2) {
            names.push(first.2.clone());
        }
        let markets: Vec<Market> = names
            .into_iter()
            .map(|model| (first.0.clone(), first.1.clone(), model))
            .collect();
        let mut rows = Vec::new();
        for market in &markets {
            rows.extend(load(c, market, now)?);
        }
        let values = appraise(&rows);
        let done: Vec<_> = markets
            .iter()
            .filter_map(|m| dirty.remove_entry(m))
            .collect();
        any |= store(c, &markets, &done, &rows, values)?;
    }
    Ok(any)
}

fn store(
    c: &Connection,
    markets: &[Market],
    done: &[(Market, i64)],
    rows: &[Row],
    values: Vec<Option<Valuation>>,
) -> Result<bool> {
    let mut any = false;
    // The estimates took time to work out. Only the writes hold the database.
    let tx = Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate)?;
    {
        let mut known = tx.prepare_cached(&format!(
            "SELECT {WORTH},v.odd,v.scope,v.factors,v.peers FROM valuations v WHERE listing_id=?"
        ))?;
        let mut remove = tx.prepare_cached("DELETE FROM valuations WHERE listing_id=?")?;
        // The vehicle may have been deleted since it was read.
        let mut write = tx.prepare_cached(
            "INSERT OR REPLACE INTO valuations SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9
             WHERE EXISTS(SELECT 1 FROM listings WHERE listing_id=?1)",
        )?;
        let mut log =
            tx.prepare_cached("INSERT INTO listing_changes(old_id,new_id) VALUES(?1,?1)")?;
        for (row, value) in rows.iter().zip(values).filter(|(r, _)| r.listed) {
            let old = known
                .query_row([&row.id], |r| {
                    Ok(Valuation {
                        worth: Worth::read(r, 0)?,
                        odd: r.get(4)?,
                        scope: r.get(5)?,
                        factors: r.get(6)?,
                        peers: r.get(7)?,
                    })
                })
                .optional()?;
            if old == value {
                continue;
            }
            // Lists show the price range. The rest is read when a vehicle opens.
            let shown = |v: &Option<Valuation>| v.as_ref().map(|v| (v.worth.clone(), v.odd));
            if shown(&old) != shown(&value) {
                log.execute([&row.id])?;
                any = true;
            }
            let Some(v) = value else {
                remove.execute([&row.id])?;
                continue;
            };
            let w = v.worth.as_ref();
            write.execute(params![
                row.id,
                w.map(|w| w.estimate),
                w.map(|w| w.low),
                w.map(|w| w.high),
                w.map_or(0, |w| w.similar),
                v.odd,
                v.scope,
                v.factors,
                v.peers
            ])?;
        }
        if any {
            let mut invalidate = tx.prepare_cached(
                "INSERT INTO alert_markets SELECT ?1,?2,1 WHERE EXISTS(SELECT 1 FROM alert_results)
                 ON CONFLICT(make,model) DO UPDATE SET version=version+1",
            )?;
            for (_, make, model) in markets {
                invalidate.execute([make, model])?;
            }
        }
        // A vehicle that arrived in the meantime raised the version. Keep that mark.
        let mut clear = tx.prepare_cached(
            "DELETE FROM valuation_dirty WHERE vehicle_type=? AND make=? AND model=? AND version=?",
        )?;
        for ((kind, make, model), version) in done {
            clear.execute(params![kind, make, model, version])?;
        }
    }
    tx.commit()?;
    Ok(any)
}

/// Refresh and tell open pages. The estimates are not worth failing a check for.
pub fn update(c: &Connection) {
    match refresh(c).and_then(|changed| Ok((changed, inventory(c)?))) {
        Ok((true, revision)) => INVENTORY.store(revision, Ordering::Release),
        Ok(_) => {}
        Err(e) => eprintln!("Estimates: {e:#}"),
    }
}
/// Catch up at the start, then with anything that changed outside a check.
pub fn worker() {
    loop {
        match db() {
            Ok(c) => update(&c),
            Err(e) => eprintln!("Estimates: {e:#}"),
        }
        thread::sleep(Duration::from_secs(60));
    }
}

/// Refreshes during a long check without spending more than a small share of it.
pub struct Pace {
    due: Instant,
}
impl Pace {
    pub fn new() -> Self {
        Self {
            due: Instant::now(),
        }
    }
    pub fn update(&mut self, c: &Connection) {
        let start = Instant::now();
        if start >= self.due {
            update(c);
            self.due = Instant::now() + start.elapsed() * 20;
        }
    }
}

/// A vehicle beside the one being viewed.
#[derive(Serialize, Debug)]
pub struct Peer {
    listing_id: String,
    title: Option<String>,
    year: Option<i64>,
    kilometres: Option<i64>,
    price: i64,
    /// Its price if it had this vehicle's age, distance and trim.
    adjusted: i64,
    url: Option<String>,
    /// Whether it has left Trade Me.
    closed: bool,
    /// Whether this app lists it, so its own page can open.
    listed: bool,
}
/// Why a vehicle has its estimate.
#[derive(Serialize, Debug, Default)]
pub struct Reasons {
    pub odd: bool,
    pub scope: String,
    pub factors: Vec<Effect>,
    pub peers: Vec<Peer>,
}
pub fn reasons(c: &Connection, id: &str) -> Result<Option<Reasons>> {
    let found = c
        .prepare_cached("SELECT odd,scope,factors,peers FROM valuations WHERE listing_id=?")?
        .query_row([id], |r| {
            let text = |i| r.get::<_, String>(i);
            Ok((r.get(0)?, text(1)?, text(2)?, text(3)?))
        })
        .optional()?;
    let Some((odd, scope, factors, peers)) = found else {
        return Ok(None);
    };
    let mut find = c.prepare_cached(
        "SELECT title,year,kilometres,price,url,expired_at IS NOT NULL,1 FROM listings
         WHERE listing_id=?1 AND price>0
         UNION ALL SELECT title,year,kilometres,price,url,seen<?2,0 FROM market_evidence WHERE listing_id=?1",
    )?;
    let mut list = Vec::new();
    for (id, adjusted) in serde_json::from_str::<Vec<(String, i64)>>(&peers)? {
        // A survey repeats daily, so two missed days mean the advert is gone.
        let peer = find
            .query_row(params![id, today() - 2], |r| {
                Ok(Peer {
                    title: r.get(0)?,
                    year: r.get(1)?,
                    kilometres: r.get(2)?,
                    price: r.get(3)?,
                    url: r.get(4)?,
                    closed: r.get(5)?,
                    listed: r.get(6)?,
                    listing_id: id.clone(),
                    adjusted,
                })
            })
            .optional()?;
        list.extend(peer);
    }
    Ok(Some(Reasons {
        odd,
        scope,
        factors: serde_json::from_str(&factors)?,
        peers: list,
    }))
}

/// A vehicle from a results page, as evidence only.
pub struct Sighting<'a> {
    pub id: &'a str,
    pub bike: bool,
    pub make: &'a str,
    pub model: &'a str,
    pub title: &'a str,
    pub price: i64,
    pub year: i64,
    pub kilometres: Option<i64>,
    pub facts: Option<&'a str>,
    pub url: &'a str,
}
/// Save what a market survey saw. Its vehicles never appear in lists or alerts.
pub fn witness<'a>(c: &Connection, seen: impl IntoIterator<Item = Sighting<'a>>) -> Result<usize> {
    let tx = Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate)?;
    let mut markets = HashSet::new();
    let mut count = 0;
    {
        let mut write = tx.prepare_cached(
            "INSERT OR REPLACE INTO market_evidence VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        )?;
        for s in seen {
            let kind = if s.bike { "motorcycle" } else { "car" };
            let make = vehicle::compact(s.make).to_ascii_lowercase();
            let model = vehicle::canonical(s.bike, &make, s.model).to_ascii_lowercase();
            write.execute(params![
                s.id,
                kind,
                make,
                model,
                s.title,
                s.price,
                s.year,
                s.kilometres,
                s.facts,
                s.url,
                today()
            ])?;
            markets.insert((kind, make, model));
            count += 1;
        }
        let mut mark = tx.prepare_cached(
            "INSERT INTO valuation_dirty VALUES(?,?,?,1) ON CONFLICT DO UPDATE SET version=version+1",
        )?;
        for (kind, make, model) in &markets {
            mark.execute(params![kind, make, model])?;
        }
    }
    tx.commit()?;
    Ok(count)
}
#[cfg(test)]
mod tests;
