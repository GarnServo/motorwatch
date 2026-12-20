use super::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(super) fn fingerprint(value: impl Hash) -> u64 {
    let mut state = DefaultHasher::new();
    value.hash(&mut state);
    state.finish()
}
// The log and generation advance in the same transaction as the listing.
// A slow reader can always rebuild from the authoritative SQLite snapshot.
const LOG_SIZE: i64 = 1024;

pub fn init_changes(c: &Connection) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS listing_changes(
        revision INTEGER PRIMARY KEY AUTOINCREMENT, old_id TEXT, new_id TEXT);
        CREATE VIEW IF NOT EXISTS read_revisions AS SELECT
          coalesce((SELECT max(revision) FROM listing_changes),0) AS listings,sent FROM cache_revisions WHERE id=1;",
    )?;
    // Trim a batch at a time. Keep the newest generation, including after a
    // bulk import. AUTOINCREMENT prevents reuse after manual log clearing.
    tx.execute_batch(&format!(
        "CREATE TRIGGER IF NOT EXISTS trim_listing_changes
        AFTER INSERT ON listing_changes WHEN NEW.revision%{LOG_SIZE}=0 BEGIN
        DELETE FROM listing_changes WHERE revision<=NEW.revision-{LOG_SIZE}; END;"
    ))?;
    let changed = listing_changes();
    for (action, old, new, condition) in [
        ("INSERT", "NULL", "NEW.listing_id", "1"),
        ("DELETE", "OLD.listing_id", "NULL", "1"),
        (
            "UPDATE",
            "OLD.listing_id",
            "NEW.listing_id",
            changed.as_str(),
        ),
    ] {
        let event = listing_event(action);
        tx.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS revision_listings_{action};
        CREATE TRIGGER IF NOT EXISTS projection_{action} AFTER {event} ON listings
        WHEN {condition} BEGIN
          INSERT INTO listing_changes(old_id,new_id) VALUES({old},{new});
        END;"
        ))?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(serde::Serialize)]
struct ListingSummary<'a> {
    listing_id: &'a str,
    title: Option<String>,
    photo: Option<String>,
    location: Option<String>,
    date_scraped: Option<String>,
    fuel: Option<String>,
    engine: Option<String>,
    transmission: Option<String>,
    expired_at: Option<String>,
    relisted_as: Option<String>,
    listed_as: Option<String>,
    price: Option<i64>,
    kilometres: Option<i64>,
    delta: Option<f64>,
    median: Option<f64>,
    priced: usize,
    #[serde(rename = "inScope")]
    in_scope: bool,
    revision: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReviewQuery {
    start: usize,
    visible: Option<Vec<String>>,
}
struct Preview {
    created: i64,
    expires: i64,
    items: Vec<deals::Item>,
    ids: HashSet<String>,
    channels: BTreeSet<&'static str>,
    revision: String,
}
impl Preview {
    fn load(c: &Connection) -> Result<Self> {
        let items = deals::preview(c)?;
        let channels = items
            .iter()
            .flat_map(|i| i.channels().iter().copied())
            .collect();
        let ids = items.iter().map(|i| i.id().to_owned()).collect();
        let mut hash = DefaultHasher::new();
        for item in &items {
            item.id().hash(&mut hash);
        }
        Ok(Self {
            created: deals::materialized::now(),
            expires: items.iter().map(|i| i.expires).min().unwrap_or(i64::MAX),
            items,
            ids,
            channels,
            revision: hash.finish().to_string(),
        })
    }
    fn page(&self, args: ReviewQuery) -> Result<String> {
        if let Some(mut ids) = args.visible {
            ensure!(ids.len() <= 100, "Too many badge lookups");
            ids.retain(|id| self.ids.contains(id));
            return Ok(
                json!({"revision":self.revision,"total":self.items.len(),"matches":ids})
                    .to_string(),
            );
        }
        let start = args.start.min(self.items.len().saturating_sub(1) / 50 * 50);
        let items = self
            .items
            .iter()
            .skip(start)
            .take(50)
            .map(deals::Item::review)
            .collect::<Vec<_>>();
        Ok(json!({"start":start,"items":items,"channels":self.channels,"revision":self.revision,"total":self.items.len()}).to_string())
    }
}

#[derive(Default)]
pub struct Cache {
    version: (i64, i64, i64),
    index: Option<Index>,
    preview: Option<Preview>,
}
pub static SEARCH_EPOCH: AtomicI64 = AtomicI64::new(0);
pub static EPOCH: AtomicI64 = AtomicI64::new(0);
impl Cache {
    pub fn read(&mut self, c: &Connection, route: &str, mut args: V) -> Result<String> {
        let (listings, sent) =
            c.query_row("SELECT listings,sent FROM read_revisions", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?;
        let version = if route == "/api/deals" {
            (listings, sent, EPOCH.load(Ordering::Acquire))
        } else {
            (listings, 0, SEARCH_EPOCH.load(Ordering::Acquire))
        };
        if version != self.version {
            if let Some(mut index) = self.index.take()
                && route != "/api/deals"
                && version.2 == self.version.2
                && index.refresh(c, self.version.0, listings)?
            {
                self.index = Some(index);
            }
            self.preview = None;
            self.version = version;
        }
        if route == "/api/deals" {
            if self
                .preview
                .as_ref()
                .is_none_or(|p| !(p.created..p.expires).contains(&deals::materialized::now()))
            {
                self.preview = Some(Preview::load(c)?);
            }
            return self
                .preview
                .as_ref()
                .unwrap()
                .page(serde_json::from_value(args)?);
        }
        if self.index.is_none() {
            self.index = Some(Index::load(c, None)?)
        }
        let index = self.index.as_mut().unwrap();
        if route == "/api/options" {
            return Ok(index.options().to_string());
        }
        let scope = args["scope"].take();
        ensure!(scope.is_object(), "Missing scope");
        if !index.scope.is_object() || scope != index.scope {
            index.reprice(scope, None)
        }
        if route == "/api/point" {
            let m = index
                .models
                .iter()
                .find(|m| args["key"] == m.key)
                .context("Market unavailable")?;
            let ids = &m.by_price;
            let n = ids.len();
            ensure!(n >= 2, "Market changed");
            let price = |i: usize| index.rows[i].price.unwrap();
            let bin = |i: usize| price_bin(price(i), price(ids[0]), price(ids[n - 1]));
            let batch = args["overview"] == true;
            let rank = if batch {
                0
            } else if let Some(rank) = args["rank"].as_u64() {
                rank as usize
            } else {
                let target = args["bin"].as_u64().context("Missing point")? as usize;
                let rank = ids.partition_point(|&i| bin(i) < target);
                ensure!(rank < n && bin(ids[rank]) == target, "Market changed");
                rank
            };
            ensure!(rank < n, "Listing unavailable");
            let mut st=c.prepare_cached("SELECT title,photo,location,json_extract(specs,'$.Transmission') FROM listings WHERE listing_id=?")?;

            let mut preview = |rank: usize| -> Result<V> {
                let i = ids[rank];
                let car = &index.rows[i];
                let id = &index.strings[car.start..car.text];
                let (title, photo, place, transmission) = st.query_row([id], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                })?;

                Ok(
                    json!({"rank":rank,"bin":bin(i),"total":n,"listing_id":id,"title":title,"price":car.price,"delta":car.delta,"kilometres":car.km,"photo":photo,"location":place,"transmission":transmission}),
                )
            };
            if batch {
                // A chart has at most 1025 positions. Skip hidden ties on large markets.
                let mut points = Vec::with_capacity(n.min(1025));
                let mut at = 0;
                while at < n {
                    points.push(preview(at)?);
                    if n <= 1025 {
                        at += 1
                    } else {
                        let current = bin(ids[at]);
                        at += 1;
                        at += ids[at..].partition_point(|&i| bin(i) == current);
                    }
                }
                return Ok(V::Array(points).to_string());
            }
            if args["window"] == true {
                let start = rank.saturating_sub(32);
                return Ok(V::Array(
                    (start..n.min(start + 64))
                        .map(preview)
                        .collect::<Result<_>>()?,
                )
                .to_string());
            }
            return Ok(preview(rank)?.to_string());
        }
        if route == "/api/vehicle" {
            let id = args["id"].as_str().context("Missing listing")?;
            let mut out = index.vehicle(c, id)?;
            let mut st=c.prepare_cached("SELECT listing_id,price,date_scraped FROM listings WHERE relisted_as=?1 OR listing_id=?2 ORDER BY date_scraped DESC,listing_id")?;
            let related=st.query_map(params![id,out["relisted_as"].as_str()],|r|Ok(json!({"listing_id":r.get::<_,String>(0)?,"price":r.get::<_,Option<i64>>(1)?,"date_scraped":r.get::<_,Option<String>>(2)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            out["related"] = json!(related);
            return Ok(out.to_string());
        }
        let known = args["known"].take();
        let size = args["size"].take().as_u64().unwrap_or(10).clamp(1, 100) as usize;
        let page = args["page"].take().as_u64().unwrap_or(0) as usize;
        if !args.is_object() {
            anyhow::bail!("Expected query")
        }
        if args != index.query {
            index.select(args)
        }
        let total = index.matches.len();
        let start = page.min(total.saturating_sub(1) / size) * size;
        let mut stmt = c.prepare_cached(
            "SELECT title,photo,location,date_scraped,fuel,engine,
            CASE WHEN json_valid(specs) THEN json_extract(specs,'$.Transmission') END,
            expired_at,relisted_as,listed_as FROM listings WHERE listing_id=?",
        )?;
        let rows = index
            .matches
            .iter()
            .skip(start)
            .take(size)
            .map(|&i| index.summary(&mut stmt, &index.rows[i]))
            .collect::<Result<Vec<_>>>()?;
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Page<'a> {
            total: usize,
            rows: Vec<ListingSummary<'a>>,
            groups: &'a V,
            revision: &'a str,
            empty: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            markets: Option<Vec<&'a V>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            market_order: Option<Vec<&'a str>>,
        }
        let unchanged = known == index.revision;
        let markets = || index.markets.iter().map(|&i| &index.models[i]);
        Ok(serde_json::to_string(&Page {
            total,
            rows,
            groups: &index.groups,
            revision: &index.revision,
            empty: index.rows.is_empty(),
            markets: (!unchanged).then(|| markets().map(|m| &m.summary).collect()),
            market_order: unchanged.then(|| markets().map(|m| m.key.as_str()).collect()),
        })?)
    }
}
struct Car {
    // Offsets into a single buffer avoid two heap allocations per listing.
    start: usize,
    text: usize,
    end: usize,
    model: usize,
    place: usize,
    attrs: usize,
    date: usize,
    price: Option<i64>,
    km: Option<i64>,
    year: Option<i64>,
    delta: Option<f64>,
    expired: bool,
    relisted: bool,
    auction: bool,
    tracked: bool,
    included: bool,
}
#[derive(Default)]
struct Market {
    key: String,
    count: usize,
    by_price: Vec<usize>,
    median: Option<f64>,
    summary: V,
    signature: u64,
}
#[derive(Default)]
struct Index {
    rows: Vec<Car>,
    strings: String,
    dates: Vec<Option<String>>,
    retired: usize,
    models: Vec<Market>,
    places: Vec<String>,
    specs: Vec<filters::Attributes>,
    options: V,
    scope: V,
    query: V,
    order: Vec<usize>,
    matches: Vec<usize>,
    // First occurrence of the previous nonempty query, independent of filters.
    text_offsets: Vec<usize>,
    groups: V,
    markets: Vec<usize>,
    revision: String,
}
fn price_bin(price: i64, min: i64, max: i64) -> usize {
    if min == max {
        512
    } else {
        ((price - min) as f64 * 1024. / (max - min) as f64).round() as usize
    }
}
impl Index {
    fn load(c: &Connection, ids: Option<&HashSet<String>>) -> Result<Self> {
        let searches = filters::searches()?;
        let mut index = Self {
            scope: json!(false),
            ..Self::default()
        };
        let mut dates = HashMap::<String, usize>::new();
        let mut missing_date = None;
        let mut models = HashMap::new();
        let mut market = String::new();
        let mut places = HashMap::new();
        let mut specs = HashMap::new();
        // Adjacent listings often share the entire specification payload.
        // Keep one exact key so unique plates cannot grow a second index.
        let mut previous: Option<(String, String, String, usize, String)> = None;
        let count: usize = if let Some(ids) = ids {
            ids.len()
        } else {
            c.query_row("SELECT count(*) FROM listings", [], |r| r.get(0))?
        };
        index.rows.reserve_exact(count);
        index.strings.reserve_exact(count.saturating_mul(64));
        let restrict = if ids.is_some() {
            "WHERE listing_id IN (SELECT value FROM json_each(?1))"
        } else {
            // Date order can jump between distant pages on every row.
            "NOT INDEXED"
        };
        let mut st=c.prepare(&format!("SELECT listing_id,title,make,model,location,price,year,kilometres,specs,fuel,engine,expired_at,relisted_as,listed_as,date_scraped FROM listings {restrict}"))?;
        let mut rows = if let Some(ids) = ids {
            st.query([serde_json::to_string(ids)?])?
        } else {
            st.query([])?
        };
        while let Some(r) = rows.next()? {
            let s = |i: usize| {
                r.get_ref(i)
                    .ok()
                    .and_then(|v| v.as_str().ok())
                    .unwrap_or("")
            };
            let (id, make, model, place) = (s(0), s(2), s(3), s(4));
            market.clear();
            market.push_str(make);
            market.push(' ');
            market.push_str(model);
            if market.is_ascii() {
                market.make_ascii_uppercase();
            } else {
                market = market.trim().to_uppercase();
            }
            let key = market.trim();
            let key = if key.is_empty() { "Unknown model" } else { key };
            let mid = if let Some(&i) = models.get(key) {
                i
            } else {
                let i = index.models.len();
                index.models.push(Market {
                    key: key.into(),
                    ..Market::default()
                });
                models.insert(key.to_owned(), i);
                i
            };
            let loc = if let Some(&i) = places.get(place) {
                i
            } else {
                let i = index.places.len();
                index.places.push(place.into());
                places.insert(place.to_owned(), i);
                i
            };
            if previous.as_ref().is_none_or(|(raw, fuel, engine, ..)| {
                raw != s(8) || fuel != s(9) || engine != s(10)
            }) {
                let raw: V = serde_json::from_str(s(8)).unwrap_or_default();
                let attrs = filters::attributes(&raw, Some(s(9)), Some(s(10)));
                let a = *specs.entry(attrs).or_insert_with_key(|attrs| {
                    index.specs.push(attrs.clone());
                    index.specs.len() - 1
                });
                let fields = ["Transmission", "Number plate", "Body style"]
                    .map(|key| raw[key].as_str().unwrap_or(""))
                    .join(" ");
                previous = Some((s(8).into(), s(9).into(), s(10).into(), a, fields));
            }
            let (_, _, _, a, fields) = previous.as_ref().unwrap();
            let tracked = filters::tracked(&searches, make, model, &index.specs[*a]);
            let date = r.get_ref(14)?.as_str().ok();
            let rank = if let Some(date) = date {
                if let Some(&rank) = dates.get(date) {
                    rank
                } else {
                    let rank = index.dates.len();
                    index.dates.push(Some(date.to_owned()));
                    dates.insert(date.to_owned(), rank);
                    rank
                }
            } else {
                *missing_date.get_or_insert_with(|| {
                    index.dates.push(None);
                    index.dates.len() - 1
                })
            };
            let price: Option<i64> = r.get(5)?;
            let start = index.strings.len();
            index.strings.push_str(id);
            let search_start = index.strings.len();
            for (i, part) in [s(1), place, id, make, model, fields.as_str()]
                .iter()
                .enumerate()
            {
                if i > 0 {
                    index.strings.push(' ');
                }
                index.strings.push_str(part);
            }
            let text = &mut index.strings[search_start..];
            if text.is_ascii() {
                text.make_ascii_lowercase()
            } else {
                let lower = text.to_lowercase();
                index.strings.truncate(search_start);
                index.strings.push_str(&lower);
            }
            index.rows.push(Car {
                start,
                text: search_start,
                end: index.strings.len(),
                model: mid,
                place: loc,
                attrs: *a,
                date: rank,
                price,
                year: r.get(6)?,
                km: r.get(7)?,
                expired: !s(11).is_empty(),
                relisted: !s(12).is_empty(),
                auction: s(13) == "auctions",
                tracked,
                included: false,
                delta: None,
            });
        }
        if ids.is_none() {
            index.restore_order();
        }
        Ok(index)
    }
    fn refresh(&mut self, c: &Connection, from: i64, to: i64) -> Result<bool> {
        let gap = to - from;
        // Bound stale strings and retired dictionary entries between compactions.
        if !(1..=LOG_SIZE).contains(&gap) || self.retired > self.rows.len().max(4096) / 4 {
            return Ok(false);
        }
        let mut changes = c.prepare_cached(
            "SELECT revision,old_id,new_id FROM listing_changes WHERE revision>? ORDER BY revision",
        )?;
        let mut rows = changes.query([from])?;
        let mut ids = HashSet::new();
        for revision in from + 1..=to {
            let Some(r) = rows.next()? else {
                return Ok(false);
            };
            if r.get::<_, i64>(0)? != revision {
                return Ok(false);
            }
            for col in [1, 2] {
                if let Some(id) = r.get::<_, Option<String>>(col)? {
                    ids.insert(id);
                }
            }
        }
        let patch = Self::load(c, Some(&ids))?;
        self.merge(patch, ids);
        Ok(true)
    }

    fn merge(&mut self, patch: Self, ids: HashSet<String>) {
        // Local dictionary slots in the patch never escape into the main index.
        fn remap<T: Eq>(all: &mut Vec<T>, incoming: Vec<T>) -> Vec<usize> {
            incoming
                .into_iter()
                .map(|value| {
                    all.iter().position(|v| *v == value).unwrap_or_else(|| {
                        all.push(value);
                        all.len() - 1
                    })
                })
                .collect()
        }
        let places = remap(&mut self.places, patch.places);
        let specs = remap(&mut self.specs, patch.specs);
        let models: Vec<_> = patch
            .models
            .into_iter()
            .map(|m| {
                self.models
                    .iter()
                    .position(|old| old.key == m.key)
                    .unwrap_or_else(|| {
                        self.models.push(m);
                        self.models.len() - 1
                    })
            })
            .collect();
        let dates = remap(&mut self.dates, patch.dates);
        let offset = self.strings.len();
        self.strings.push_str(&patch.strings);
        let mut dirty = vec![false; self.models.len()];
        let mut replacements = HashMap::new();
        for mut row in patch.rows {
            row.place = places[row.place];
            row.attrs = specs[row.attrs];
            row.model = models[row.model];
            row.date = dates[row.date];
            dirty[row.model] = true;
            let id = &patch.strings[row.start..row.text];
            row.start += offset;
            row.text += offset;
            row.end += offset;
            replacements.insert(id, row);
        }
        let mut structural = false;
        self.rows.retain_mut(|old| {
            let id = &self.strings[old.start..old.text];
            if !ids.contains(id) {
                return true;
            }
            self.retired += 1;
            dirty[old.model] = true;
            if let Some(new) = replacements.remove(id) {
                structural |= new.date != old.date;
                *old = new;
                true
            } else {
                structural = true;
                false
            }
        });
        if structural || !replacements.is_empty() {
            self.rows.extend(replacements.into_values());
            self.restore_order();
            // Market point arrays refer to row positions, which may have moved.
            dirty.fill(true);
        }
        self.options = V::Null;
        if self.scope.is_object() {
            self.reprice(self.scope.clone(), Some(&dirty));
        }
    }

    fn restore_order(&mut self) {
        // Preserve SQLite DESC (NULL last) and the stable ID tie-break for every sort.
        let mut order: Vec<_> = (0..self.dates.len()).collect();
        order.sort_unstable_by(|&a, &b| self.dates[b].cmp(&self.dates[a]));
        let mut ranks = vec![0; order.len()];
        for (rank, &i) in order.iter().enumerate() {
            ranks[i] = rank;
        }
        self.dates = order.into_iter().map(|i| self.dates[i].take()).collect();
        for row in &mut self.rows {
            row.date = ranks[row.date];
        }
        self.rows.sort_unstable_by(|a, b| {
            a.date
                .cmp(&b.date)
                .then_with(|| self.strings[a.start..a.text].cmp(&self.strings[b.start..b.text]))
        });
    }

    fn options(&mut self) -> &V {
        if self.options.is_null() {
            let mut choices = std::collections::BTreeMap::<&str, BTreeSet<&str>>::new();
            let mut models = Vec::new();
            let mut places = Vec::new();
            let mut used_models = vec![false; self.models.len()];
            let mut used_places = vec![false; self.places.len()];
            let mut used_specs = vec![false; self.specs.len()];
            let mut top = 10000;
            for v in &self.rows {
                top = top.max(v.price.unwrap_or_default());
                if !std::mem::replace(&mut used_models[v.model], true) {
                    models.push(&self.models[v.model].key);
                }
                if !std::mem::replace(&mut used_places[v.place], true)
                    && !self.places[v.place].is_empty()
                {
                    places.push(&self.places[v.place]);
                }
                if !std::mem::replace(&mut used_specs[v.attrs], true) {
                    for (k, value) in &self.specs[v.attrs] {
                        choices.entry(k).or_default().insert(value);
                    }
                }
            }
            self.options =
                json!({"models":models,"locations":places,"attributes":choices,"top":top});
        }
        &self.options
    }

    fn reprice(&mut self, scope: V, dirty: Option<&[bool]>) {
        let changed = |model: usize| dirty.is_none_or(|flags| flags[model]);
        let outside = scope["outside"] == true;
        let valid: Vec<_> = self
            .specs
            .iter()
            .map(|a| {
                scope["specs"]
                    .as_object()
                    .is_none_or(|f| f.iter().all(|(k, v)| a.get(k).is_some_and(|s| v == s)))
            })
            .collect();
        for (i, m) in self.models.iter_mut().enumerate() {
            if !changed(i) {
                continue;
            }
            m.count = 0;
            m.by_price.clear()
        }
        for (i, v) in self.rows.iter_mut().enumerate() {
            if !changed(v.model) {
                continue;
            }
            v.included = (outside || v.tracked) && valid[v.attrs];
            if !v.included || v.expired || v.relisted {
                continue;
            }
            let m = &mut self.models[v.model];
            m.count += 1;
            if !v.auction && v.price.is_some_and(|p| p > 0) {
                m.by_price.push(i)
            }
        }
        for (i, m) in self.models.iter_mut().enumerate() {
            if !changed(i) {
                continue;
            }
            let ids = &mut m.by_price;
            ids.sort_unstable_by_key(|&i| (self.rows[i].price, i));
            let n = ids.len();
            let price = |i: usize| self.rows[ids[i]].price.unwrap();
            let min = (n > 0).then(|| price(0));
            let max = (n > 0).then(|| price(n - 1));
            m.median = (n >= 2).then(|| (price(n / 2) as f64 + price((n - 1) / 2) as f64) / 2.);
            let mut bins = Vec::new();
            for i in 0..n {
                let bin = price_bin(price(i), price(0), price(n - 1));
                if bins.last() != Some(&bin) {
                    bins.push(bin)
                }
            }
            // Encode consecutive occupied pixels as inclusive runs only when smaller.
            let mut ranges = Vec::new();
            for &bin in &bins {
                match ranges.last_mut() {
                    Some(end) if *end + 1 == bin => *end = bin,
                    _ => ranges.extend([bin, bin]),
                }
            }
            m.summary = json!({"key":m.key,"median":m.median,"min":min,"max":max,"count":m.count,"priced":n,"bins":bins});
            if ranges.len() < bins.len() {
                m.summary.as_object_mut().unwrap().remove("bins");
                m.summary["ranges"] = json!(ranges);
            }
            m.signature = fingerprint(&m.summary);
            m.summary["revision"] = json!(m.signature.to_string());
        }
        for v in &mut self.rows {
            if !changed(v.model) {
                continue;
            }
            v.delta = v
                .price
                .filter(|&p| p > 0 && v.included && !v.expired && !v.auction)
                .and_then(|p| self.models[v.model].median.map(|m| p as f64 - m))
        }
        self.scope = scope;
        self.order.clear();
        self.query = V::Null;
    }

    fn select(&mut self, args: V) {
        let string = |k: &str| args[k].as_str().unwrap_or("");
        let (q, place, model, tab, sort) = (
            string("q"),
            string("location"),
            string("model"),
            string("tab"),
            string("sort"),
        );
        let saved: HashSet<_> = args["saved"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
            .collect();
        let (low, high) = (
            args["low"].as_i64().unwrap_or(0),
            args["high"].as_i64().unwrap_or(0),
        );
        let (mut active, mut expired, mut marked) = (0, 0, 0);
        let finder = memchr::memmem::Finder::new(q.as_bytes());
        let previous = self.query["q"].as_str().unwrap_or("");
        let extending = !previous.is_empty() && q.starts_with(previous);
        if q.is_empty() {
            self.text_offsets.clear();
        } else {
            self.text_offsets.resize(self.rows.len(), usize::MAX);
        }
        let mut mask = vec![false; self.rows.len()];
        self.matches.clear();
        for (i, v) in self.rows.iter().enumerate() {
            if !q.is_empty() {
                let offset = &mut self.text_offsets[i];
                let text = &self.strings.as_bytes()[v.text..v.end];
                if extending {
                    if *offset == usize::MAX {
                        continue;
                    }
                    // A later occurrence may still match when the first one fails.
                    if !text[*offset..].starts_with(q.as_bytes()) {
                        let start = *offset + 1;
                        *offset = finder.find(&text[start..]).map_or(usize::MAX, |n| start + n);
                    }
                } else {
                    *offset = finder.find(text).unwrap_or(usize::MAX);
                }
                if *offset == usize::MAX {
                    continue;
                }
            }
            let p = v.price.unwrap_or_default();
            if !v.included
                || p < low
                || (high > 0 && (p == 0 || p > high))
                || (!place.is_empty() && self.places[v.place] != place)
                || (!model.is_empty() && self.models[v.model].key != model)
            {
                continue;
            }
            let state = if v.expired {
                expired += 1;
                "Expired"
            } else {
                active += 1;
                "Active"
            };
            let is_saved = !saved.is_empty() && saved.contains(&self.strings[v.start..v.text]);
            marked += usize::from(is_saved);
            if tab == state || tab == "All" || (tab == "Saved" && is_saved) {
                mask[i] = true
            }
        }
        self.groups =
            json!({"Active":active,"Expired":expired,"Saved":marked,"All":active+expired});
        if self.order.is_empty()
            || self.query["sort"] != args["sort"]
            || self.query["dir"] != args["dir"]
        {
            self.order.clear();
            self.order.extend(0..self.rows.len());
            let desc = args["dir"] == -1;
            let key = |i: usize| {
                let v = &self.rows[i];
                match sort {
                    "year" => v.year.map(|n| n as f64),
                    "price" => v.price.map(|n| n as f64),
                    "kilometres" => v.km.map(|n| n as f64),
                    "date_scraped" => Some(-(v.date as f64)),
                    _ => v.delta,
                }
                .map(|n| if desc { -n } else { n })
                .unwrap_or(f64::INFINITY)
            };
            // Sort compact keys once. Ties retain the database's first-seen and ID order.
            self.order.sort_by_cached_key(|&i| {
                let bits = key(i).to_bits() as i64;
                bits ^ (((bits >> 63) as u64 >> 1) as i64)
            });
        }
        self.matches
            .extend(self.order.iter().copied().filter(|&i| mask[i]));
        let mut seen = vec![false; self.models.len()];
        self.markets.clear();
        for &i in &self.matches {
            let v = &self.rows[i];
            if !v.expired && !seen[v.model] && self.models[v.model].count > 0 {
                seen[v.model] = true;
                self.markets.push(v.model)
            }
        }
        // A sort or search can change the order without changing any chart geometry.
        let mut signatures = self
            .markets
            .iter()
            .map(|&i| self.models[i].signature)
            .collect::<Vec<_>>();
        signatures.sort_unstable();
        self.revision = fingerprint(signatures).to_string();
        self.query = args;
    }
    fn summary<'a>(
        &'a self,
        stmt: &mut rusqlite::Statement<'_>,
        car: &Car,
    ) -> Result<ListingSummary<'a>> {
        let id = &self.strings[car.start..car.text];
        let mut row = stmt.query_row([id], |r| {
            Ok(ListingSummary {
                listing_id: id,
                title: r.get(0)?,
                photo: r.get(1)?,
                location: r.get(2)?,
                date_scraped: r.get(3)?,
                fuel: r.get(4)?,
                engine: r.get(5)?,
                transmission: r.get(6)?,
                expired_at: r.get(7)?,
                relisted_as: r.get(8)?,
                listed_as: r.get(9)?,
                price: car.price,
                kilometres: car.km,
                delta: car.delta,
                in_scope: car.included,
                median: self.models[car.model].median,
                priced: self.models[car.model].by_price.len(),
                revision: String::new(),
            })
        })?;
        row.revision = fingerprint((
            (
                &row.title,
                &row.photo,
                &row.location,
                &row.date_scraped,
                &row.fuel,
                &row.engine,
                &row.transmission,
            ),
            (
                &row.expired_at,
                &row.relisted_as,
                &row.listed_as,
                row.price,
                row.kilometres,
                row.delta.map(f64::to_bits),
                row.median.map(f64::to_bits),
                row.priced,
                row.in_scope,
            ),
        ))
        .to_string();
        Ok(row)
    }
    fn vehicle(&self, c: &Connection, id: &str) -> Result<V> {
        use rusqlite::OptionalExtension;
        let mut st = c.prepare_cached("SELECT * FROM listings WHERE listing_id=?")?;
        let mut out = st
            .query_row([id], |r| Ok(super::listing(r)))
            .optional()?
            .context("Listing unavailable")??;
        // Details already carry both keys used by restore_order. Avoid a
        // second ID index and avoid scanning the entire inventory on click.
        let date = out["date_scraped"].as_str();
        let pos = self
            .rows
            .binary_search_by(|row| {
                date.cmp(&self.dates[row.date].as_deref())
                    .then_with(|| self.strings[row.start..row.text].cmp(id))
            })
            .ok()
            .context("Listing unavailable")?;
        let car = &self.rows[pos];
        out["delta"] = json!(car.delta);
        out["inScope"] = json!(car.included);
        out["median"] = json!(self.models[car.model].median);
        out["priced"] = json!(self.models[car.model].by_price.len());
        Ok(out)
    }
}

#[test]
fn incremental_queries_match_fresh_snapshots() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,title,make,model,price,date_scraped,expired_at)
        VALUES ('x','Blue','A','B',12000,'2025',NULL),('y','Blush','A','B',22000,'2026',NULL),
               ('z','Été','A','B',18000,'2025','2026')",
    )?;
    let mut cache = Cache::default();
    for sql in [
        "",
        "UPDATE listings SET price=30000 WHERE listing_id='x'",
        "UPDATE listings SET price=NULL WHERE listing_id='x'",
        "UPDATE listings SET price=price+1; UPDATE listings SET price=9000 WHERE listing_id='y'",
        "UPDATE listings SET title='Blue',price=14000 WHERE listing_id='z'",
        "UPDATE listings SET price=1; DELETE FROM listing_changes",
        "UPDATE listings SET date_scraped=NULL WHERE listing_id='z'",
        "UPDATE listings SET date_scraped='2026' WHERE listing_id='x'",
        "DELETE FROM listings WHERE listing_id='x'",
    ] {
        c.execute_batch(sql)?;
        for id in ["y", "z"] {
            let args = json!({"scope":{}, "id":id});
            let detail: V = serde_json::from_str(&cache.read(&c, "/api/vehicle", args)?)?;
            assert_eq!(detail["listing_id"], id);
        }
        for (tab, q) in [
            ("All", "b"),
            ("All", "blu"),
            ("Active", "blue"),
            ("All", ""),
            ("Expired", "été"),
        ] {
            let args = json!({"scope":{},"tab":tab,"q":q,"sort":"date_scraped","dir":-1});
            let mut fresh = Cache::default();
            for route in ["/api/options", "/api/browse"] {
                assert_eq!(
                    cache.read(&c, route, args.clone())?,
                    fresh.read(&c, route, args.clone())?,
                    "{sql} {tab} {q}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn only_market_changes_rebuild_listings() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,make,model,price) VALUES('x','a','b',10),('y','a','b',20)",
    )?;
    let mut cache = Cache::default();
    let mut args = json!({"scope":{},"tab":"All"});
    let get = |cache: &mut Cache, args: &V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            args.clone(),
        )?)?)
    };
    let first = get(&mut cache, &args)?;
    assert!(first["rows"][0]["revision"].is_string());
    assert!(first["rows"][0].get("specs").is_none());
    args["known"] = first["revision"].clone();
    let version = cache.version;
    c.execute_batch(
        "INSERT INTO runs(job) VALUES('mailer'); INSERT INTO sent VALUES('digest/email','x',10);",
    )?;
    assert!(get(&mut cache, &args)?.get("markets").is_none());
    assert_eq!(cache.version, version);
    c.execute_batch("BEGIN; DELETE FROM listings; ROLLBACK;")?;
    assert_eq!(get(&mut cache, &args)?["total"], 2);
    assert_eq!(cache.version, version);
    c.execute_batch("UPDATE listings SET price=30 WHERE listing_id='x'")?;
    let repriced = get(&mut cache, &args)?;
    assert_eq!(repriced["markets"][0]["median"], 25.0);
    let revision = |v: &V| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["listing_id"] == "y")
            .unwrap()["revision"]
            .clone()
    };
    assert_ne!(revision(&first), revision(&repriced));
    c.execute_batch("DELETE FROM listings WHERE listing_id='x'")?;
    assert_eq!(get(&mut cache, &args)?["total"], 1);
    c.execute_batch("INSERT INTO listings(listing_id,title) VALUES('z','中文')")?;
    args["q"] = json!("中文");
    assert_eq!(get(&mut cache, &args)?["rows"][0]["listing_id"], "z");
    Ok(())
}

#[test]
fn scope_counts_order_and_history() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("INSERT INTO listings(listing_id,make,model,price,date_scraped,listed_as,expired_at,relisted_as,specs) VALUES
 ('1','BMW','i8',100,'2026','classifieds',NULL,NULL,'{\"Transmission\":\"Manual\"}'),
 ('2','bmw','I8',201,'2026','classifieds',NULL,NULL,NULL),
 ('3','BMW','i8',500,'2025','auctions',NULL,NULL,NULL),
 ('4','BMW','i8',200,'2024','classifieds','2025','1',NULL);")?;
    let mut cache = Cache::default();
    let mut args = json!({"scope":{},"tab":"All","sort":"delta","dir":-1,"saved":["4"],"size":2});
    let mut query = |a: &V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            a.clone(),
        )?)?)
    };
    let data = query(&args)?;
    assert_eq!(
        data["groups"],
        json!({"Active":3,"Expired":1,"All":4,"Saved":1})
    );
    assert_eq!(data["markets"][0]["median"], 150.5);
    assert_eq!(data["rows"][0]["listing_id"], "2");
    args["page"] = json!(1);
    let next = query(&args)?;
    assert_eq!(next["rows"][0]["listing_id"], "3");
    assert!(next["rows"][0]["delta"].is_null());
    args["tab"] = json!("Saved");
    assert_eq!(query(&args)?["rows"][0]["listing_id"], "4");
    args["tab"] = json!("All");
    args["scope"] = json!({"specs":{"Transmission":"manual"}});
    let filtered = query(&args)?;
    assert_eq!(filtered["total"], 1);
    assert!(filtered["markets"][0]["median"].is_null());
    let detail: V =
        serde_json::from_str(&cache.read(&c, "/api/vehicle", json!({"id":"1","scope":{}}))?)?;
    assert_eq!(detail["related"][0]["listing_id"], "4");
    Ok(())
}

#[test]
fn point_lookup_preserves_ties() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("INSERT INTO listings(listing_id,make,model,price,listed_as,expired_at) VALUES ('a','BMW','i8',100,NULL,NULL),('b','BMW','i8',100,NULL,NULL),('c','BMW','i8',40,'auctions',NULL),('d','BMW','i8',20,NULL,'2025');")?;
    let mut cache = Cache::default();
    let mut get = |args: V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/point",
            args,
        )?)?)
    };
    let a = get(json!({"scope":{},"key":"BMW I8","bin":512}))?;
    assert_eq!(a["total"], 2);
    let points = get(json!({"scope":{},"key":"BMW I8","overview":true}))?;
    assert_eq!(points[0], a);
    assert_eq!(points.as_array().unwrap().len(), 2);
    let b = get(json!({"scope":{},"key":"BMW I8","rank":1}))?;
    assert_ne!(a["listing_id"], b["listing_id"]);
    assert!(get(json!({"scope":{},"key":"BMW I8","rank":2})).is_err());
    Ok(())
}

#[test]
fn bounded_price_overview_and_tie_window() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("WITH RECURSIVE series(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM series WHERE n<2000)
 INSERT INTO listings(listing_id,make,model,price) SELECT n,'BMW','i8',CASE WHEN n<=1500 THEN 100 ELSE 200 END FROM series")?;
    let mut cache = Cache::default();
    let mut get = |args: V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/point",
            args,
        )?)?)
    };
    let points = get(json!({"scope":{},"key":"BMW I8","overview":true}))?;
    assert_eq!(points.as_array().unwrap().len(), 2);
    assert_eq!(points[1]["rank"], 1500);
    let window = get(json!({"scope":{},"key":"BMW I8","window":true,"rank":800}))?;
    assert_eq!(window.as_array().unwrap().len(), 64);
    assert_eq!(window[32]["rank"], 800);
    Ok(())
}

#[test]
fn incremental_pages_match_cold_snapshots() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<60)
    INSERT INTO listings(listing_id,title,make,model,price,kilometres,year,location,date_scraped,specs)
    SELECT i,'Test '||i,'BMW',i%3,10000+i%7,i*7,2000+i%5,'Town',2020+i%2,json_object('Transmission','Manual') FROM n;")?;
    let mut warm = Cache::default();
    for change in [
        "SELECT 1",
        "UPDATE listings SET price=2 WHERE listing_id='21'",
        "UPDATE listings SET model='New',location='Other',specs=json_object('Transmission','Automatic'),title='ĀĒ' WHERE listing_id='5'",
        "UPDATE listings SET expired_at='now',relisted_as='5' WHERE listing_id='2'",
        "UPDATE listings SET date_scraped=NULL WHERE listing_id='7'",
        "UPDATE listings SET listing_id='abc' WHERE listing_id='4'",
        "INSERT INTO listings(listing_id,make,model,price,date_scraped) VALUES ('new','BMW','0',500,'2030')",
        "DELETE FROM listings WHERE listing_id IN ('1','5')",
        "UPDATE listings SET listed_as='auctions' WHERE price<10003",
        "BEGIN; UPDATE listings SET model='rolled back'; ROLLBACK",
    ] {
        c.execute_batch(change)?;
        let mut cold = Cache::default();
        for sort in ["price", "date_scraped", "year", "kilometres", "delta"] {
            for dir in [-1, 1] {
                let args = json!({"scope":{},"tab":"All","size":100,"sort":sort,"dir":dir,"saved":["5","abc"]});
                assert_eq!(
                    warm.read(&c, "/api/browse", args.clone())?,
                    cold.read(&c, "/api/browse", args)?,
                    "{change}"
                );
            }
        }
        for (path, args) in [
            ("/api/options", json!({})),
            ("/api/point", json!({"scope":{},"key":"BMW 0","rank":1})),
            (
                "/api/browse",
                json!({"scope":{"specs":{"Transmission":"manual"}},"tab":"All","q":"manual"}),
            ),
            ("/api/browse", json!({"scope":{},"tab":"All","q":"āē"})),
        ] {
            assert_eq!(
                warm.read(&c, path, args.clone())?,
                cold.read(&c, path, args)?,
                "{change}"
            );
        }
    }
    assert!(warm.index.as_ref().unwrap().retired > 0);
    c.execute_batch("UPDATE listings SET title='Gap';DELETE FROM listing_changes")?;
    let args = json!({"scope":{},"tab":"All","q":"gap"});
    assert_eq!(
        warm.read(&c, "/api/browse", args.clone())?,
        Cache::default().read(&c, "/api/browse", args.clone())?
    );
    assert_eq!(warm.index.as_ref().unwrap().retired, 0);
    for _ in 0..18 {
        c.execute_batch("UPDATE listings SET price=price+1")?;
    }
    assert_eq!(
        warm.read(&c, "/api/browse", args.clone())?,
        Cache::default().read(&c, "/api/browse", args)?
    );
    let count = c.query_row("SELECT count(*) FROM listing_changes", [], |r| {
        r.get::<_, i64>(0)
    })?;
    assert!((LOG_SIZE..2 * LOG_SIZE).contains(&count));
    Ok(())
}
