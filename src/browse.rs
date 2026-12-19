use super::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

fn fingerprint(value: impl Hash) -> u64 {
    let mut state = DefaultHasher::new();
    value.hash(&mut state);
    state.finish()
}
struct Preview {
    created: Instant,
    items: Vec<V>,
    channels: BTreeSet<String>,
    revision: String,
}
impl Preview {
    fn load(c: &Connection) -> Result<Self> {
        let V::Array(items) = deals::preview(c)? else {
            anyhow::bail!("Invalid preview")
        };
        let channels = items
            .iter()
            .flat_map(|i| i["channels"].as_array().into_iter().flatten())
            .filter_map(V::as_str)
            .map(str::to_owned)
            .collect();
        let mut hash = DefaultHasher::new();
        for item in &items {
            item["listing_id"].as_str().hash(&mut hash)
        }
        Ok(Self {
            created: Instant::now(),
            items,
            channels,
            revision: hash.finish().to_string(),
        })
    }
    fn page(&self, args: &V) -> String {
        let start = args["start"].as_u64().unwrap_or(0) as usize;
        let start = start.min(self.items.len().saturating_sub(1) / 50 * 50);
        let mut page = json!({"start":start,"items":self.items.iter().skip(start).take(50).collect::<Vec<_>>(),"channels":self.channels,"revision":self.revision});
        if args["known"] != self.revision {
            page["ids"] = V::Array(self.items.iter().map(|i| i["listing_id"].clone()).collect());
        }
        page.to_string()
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
        let (listings, sent) = c.query_row(
            "SELECT listings,sent FROM cache_revisions WHERE id=1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )?;
        let version = if route == "/api/deals" {
            (listings, sent, EPOCH.load(Ordering::Acquire))
        } else {
            (listings, 0, SEARCH_EPOCH.load(Ordering::Acquire))
        };
        if version != self.version {
            self.index = None;
            self.preview = None;
            self.version = version;
        }
        if route == "/api/deals" {
            if self
                .preview
                .as_ref()
                .is_none_or(|p| p.created.elapsed().as_secs() >= 30)
            {
                self.preview = Some(Preview::load(c)?);
            }
            return Ok(self.preview.as_ref().unwrap().page(&args));
        }
        if self.index.is_none() {
            self.index = Some(Index::load(c)?)
        }
        let index = self.index.as_mut().unwrap();
        if route == "/api/options" {
            return Ok(index.options.to_string());
        }
        let scope = args["scope"].take();
        ensure!(scope.is_object(), "Missing scope");
        if !index.scope.is_object() || scope != index.scope {
            index.reprice(scope)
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
            let rank = if let Some(rank) = args["rank"].as_u64() {
                rank as usize
            } else {
                let target = args["bin"].as_u64().context("Missing point")? as usize;
                let rank = ids.partition_point(|&i| bin(i) < target);
                ensure!(rank < n && bin(ids[rank]) == target, "Market changed");
                rank
            };
            let &i = ids.get(rank).context("Listing unavailable")?;
            let car = &index.rows[i];
            let id = &index.strings[car.start..car.text];
            let mut st=c.prepare_cached("SELECT title,photo,location,json_extract(specs,'$.Transmission') FROM listings WHERE listing_id=?")?;
            let (title, photo, place, transmission) = st.query_row([id], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?;
            return Ok(json!({"rank":rank,"bin":bin(i),"total":n,"listing_id":id,"title":title,"price":car.price,"delta":car.delta,"kilometres":car.km,"photo":photo,"location":place,"transmission":transmission}).to_string());
        }
        if route == "/api/vehicle" {
            let id = args["id"].as_str().context("Missing listing")?;
            let car = index
                .rows
                .iter()
                .find(|v| &index.strings[v.start..v.text] == id)
                .context("Listing unavailable")?;
            let mut out = index.vehicle(c, car)?;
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
        let rows = index
            .matches
            .iter()
            .skip(start)
            .take(size)
            .map(|&i| index.vehicle(c, &index.rows[i]))
            .collect::<Result<Vec<_>>>()?;
        let mut page = json!({"total":total,"rows":rows,"groups":index.groups,"revision":index.revision,"empty":index.rows.is_empty()});
        if known != index.revision {
            page["markets"] = V::Array(
                index
                    .markets
                    .iter()
                    .map(|&i| index.models[i].summary.clone())
                    .collect(),
            );
        } else {
            page["marketOrder"] = json!(
                index
                    .markets
                    .iter()
                    .map(|&i| &index.models[i].key)
                    .collect::<Vec<_>>()
            );
        }
        Ok(page.to_string())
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
    models: Vec<Market>,
    places: Vec<String>,
    specs: Vec<filters::Attributes>,
    options: V,
    scope: V,
    query: V,
    order: Vec<usize>,
    matches: Vec<usize>,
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
    fn load(c: &Connection) -> Result<Self> {
        let searches = filters::searches()?;
        let mut index = Self {
            scope: json!(false),
            ..Self::default()
        };
        let mut models = HashMap::new();
        let mut places = HashMap::new();
        let mut specs = HashMap::new();
        let mut choices = std::collections::BTreeMap::<String, BTreeSet<String>>::new();
        let mut top = 10000;
        let mut date = String::new();
        let mut rank = 0;
        let count: usize = c.query_row("SELECT count(*) FROM listings", [], |r| r.get(0))?;
        index.rows.reserve_exact(count);
        index.strings.reserve_exact(count.saturating_mul(64));
        let mut st=c.prepare("SELECT listing_id,title,make,model,location,price,year,kilometres,specs,fuel,engine,expired_at,relisted_as,listed_as,date_scraped FROM listings ORDER BY date_scraped DESC,listing_id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let s = |i: usize| {
                r.get_ref(i)
                    .ok()
                    .and_then(|v| v.as_str().ok())
                    .unwrap_or("")
            };
            let (id, make, model, place) = (s(0), s(2), s(3), s(4));
            let key = format!("{make} {model}").trim().to_uppercase();
            let key = if key.is_empty() {
                "Unknown model".into()
            } else {
                key
            };
            let mid = *models.entry(key.clone()).or_insert_with(|| {
                index.models.push(Market {
                    key,
                    ..Market::default()
                });
                index.models.len() - 1
            });
            let loc = *places.entry(place.to_owned()).or_insert_with(|| {
                index.places.push(place.into());
                index.places.len() - 1
            });
            let raw: V = serde_json::from_str(s(8)).unwrap_or_default();
            let attrs = filters::attributes(&raw, Some(s(9)), Some(s(10)));
            let tracked = filters::tracked(&searches, make, model, &attrs);
            let a = *specs.entry(attrs).or_insert_with_key(|attrs| {
                for (k, v) in attrs {
                    choices.entry(k.clone()).or_default().insert(v.clone());
                }
                index.specs.push(attrs.clone());
                index.specs.len() - 1
            });
            let field = |k: &str| raw[k].as_str().unwrap_or("");
            let text = [
                s(1),
                place,
                id,
                make,
                model,
                field("Transmission"),
                field("Number plate"),
                field("Body style"),
            ]
            .join(" ")
            .to_lowercase();
            if date != s(14) {
                date = s(14).into();
                rank += 1
            }
            let price: Option<i64> = r.get(5)?;
            top = top.max(price.unwrap_or_default());
            let start = index.strings.len();
            index.strings.push_str(id);
            let search_start = index.strings.len();
            index.strings.push_str(&text);
            index.rows.push(Car {
                start,
                text: search_start,
                end: index.strings.len(),
                model: mid,
                place: loc,
                attrs: a,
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
        index.options = json!({"models":index.models.iter().map(|m|&m.key).collect::<Vec<_>>(),"locations":index.places.iter().filter(|p|!p.is_empty()).collect::<Vec<_>>(),"attributes":choices,"top":top});
        Ok(index)
    }
    fn reprice(&mut self, scope: V) {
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
        for m in &mut self.models {
            m.count = 0;
            m.by_price.clear()
        }
        for (i, v) in self.rows.iter_mut().enumerate() {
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
        for m in &mut self.models {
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
            m.summary = json!({"key":m.key,"median":m.median,"min":min,"max":max,"count":m.count,"priced":n,"bins":bins});
            m.signature = fingerprint(m.summary.to_string());
        }
        for v in &mut self.rows {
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
        let mut mask = vec![false; self.rows.len()];
        self.matches.clear();
        for (i, v) in self.rows.iter().enumerate() {
            let p = v.price.unwrap_or_default();
            if !v.included
                || p < low
                || (high > 0 && (p == 0 || p > high))
                || (!place.is_empty() && self.places[v.place] != place)
                || (!model.is_empty() && self.models[v.model].key != model)
                || (!q.is_empty()
                    && finder
                        .find(&self.strings.as_bytes()[v.text..v.end])
                        .is_none())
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
        let mut hash = DefaultHasher::new();
        for (i, visible) in seen.into_iter().enumerate() {
            if visible {
                self.models[i].signature.hash(&mut hash);
            }
        }
        self.revision = hash.finish().to_string();
        self.query = args;
    }
    fn vehicle(&self, c: &Connection, car: &Car) -> Result<V> {
        let mut st = c.prepare_cached("SELECT * FROM listings WHERE listing_id=?")?;
        let mut out = st.query_row([&self.strings[car.start..car.text]], |r| {
            Ok(super::listing(r))
        })??;
        out["delta"] = json!(car.delta);
        out["inScope"] = json!(car.included);
        out["median"] = json!(self.models[car.model].median);
        Ok(out)
    }
}

#[test]
fn only_market_changes_rebuild_listings() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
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
    assert_eq!(get(&mut cache, &args)?["markets"][0]["median"], 25.0);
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
    init(&c)?;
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
    init(&c)?;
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
    let b = get(json!({"scope":{},"key":"BMW I8","rank":1}))?;
    assert_ne!(a["listing_id"], b["listing_id"]);
    assert!(get(json!({"scope":{},"key":"BMW I8","rank":2})).is_err());
    Ok(())
}
