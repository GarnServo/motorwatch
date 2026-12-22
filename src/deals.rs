use super::*;
pub mod materialized;

#[derive(serde::Serialize, Deserialize)]
struct Deal {
    market: (String, String),
    scraped: i64,
    id: String,
    alert: alert::Alert,
}
#[cfg(test)]
fn matches(c: &Connection, f: &Filter, searches: &[Filter]) -> Result<Vec<Deal>> {
    evaluate(c, f, searches, &mut Default::default())
}
struct Comparable {
    id: String,
    year: i64,
    km: Option<i64>,
    price: f64,
}
// Candidates arrive ordered by market, year and odometer. Within a cohort
// each price enters and leaves the mileage window at most once. The tree
// stores counts by sorted price rank, including duplicate prices.
#[derive(Default)]
struct PriceWindow {
    prices: Vec<f64>,
    mileage: Vec<(i64, usize)>,
    tree: Vec<usize>,
    lo: usize,
    hi: usize,
}
impl PriceWindow {
    fn reset(
        &mut self,
        market: &[Comparable],
        year: i64,
        rule: &Filter,
        allowed: impl Fn(&str) -> bool,
    ) {
        self.prices.clear();
        self.mileage.clear();
        self.lo = 0;
        self.hi = 0;
        for other in market {
            if year.abs_diff(other.year) > u64::from(rule.year_window.unwrap_or(2))
                || !allowed(&other.id)
            {
                continue;
            }
            if rule.km_window.is_some() {
                let Some(km) = other.km else { continue };
                self.mileage.push((km, self.prices.len()));
            }
            self.prices.push(other.price);
        }
        self.tree.clear();
        if rule.km_window.is_some() {
            self.mileage.sort_unstable();
            self.tree
                .resize(self.prices.len().next_power_of_two() * 2, 0);
        }
    }
    fn update(&mut self, pos: usize, active: bool) {
        let mut i = self.tree.len() / 2 + self.mileage[pos].1;
        self.tree[i] = active as usize;
        while i > 1 {
            i /= 2;
            self.tree[i] = self.tree[2 * i] + self.tree[2 * i + 1];
        }
    }
    fn at(&self, mut rank: usize) -> f64 {
        if self.tree.is_empty() {
            return self.prices[rank];
        }
        let base = self.tree.len() / 2;
        let mut i = 1;
        while i < base {
            i *= 2;
            if rank >= self.tree[i] {
                rank -= self.tree[i];
                i += 1
            }
        }
        self.prices[i - base]
    }
    fn median(
        &mut self,
        range: Option<(i64, u32)>,
        price: f64,
        included: bool,
        min: usize,
    ) -> Option<(usize, f64)> {
        let count = if let Some((km, r)) = range {
            let r = i64::from(r);
            while self.hi < self.mileage.len() && self.mileage[self.hi].0 <= km.saturating_add(r) {
                self.update(self.hi, true);
                self.hi += 1
            }
            while self.lo < self.hi && self.mileage[self.lo].0 < km.saturating_sub(r) {
                self.update(self.lo, false);
                self.lo += 1
            }
            self.hi - self.lo
        } else {
            self.prices.len()
        };
        let n = count.saturating_sub(usize::from(included));
        if n < min.max(2) {
            return None;
        }
        // Removing any one occurrence of the candidate price gives the same median.
        let at = |rank| {
            let v = self.at(rank);
            if included && v >= price {
                self.at(rank + 1)
            } else {
                v
            }
        };
        Some((n, (at(n / 2) + at((n - 1) / 2)) / 2.))
    }
}
#[derive(Default)]
struct Evaluation {
    eligibility: filters::Eligibility,
    markets: std::collections::HashMap<(String, String, String, bool), Vec<Comparable>>,
}
#[cfg(test)]
fn evaluate(
    c: &Connection,
    f: &Filter,
    searches: &[Filter],
    cache: &mut Evaluation,
) -> Result<Vec<Deal>> {
    let mut deals = calculate(c, f, searches, cache, None, materialized::now())?;
    let mut check =
        c.prepare("SELECT NOT EXISTS(SELECT 1 FROM sent WHERE filter=? AND id=? AND price=?)")?;
    let mut unsent = Vec::new();
    for d in deals.drain(..) {
        if check.query_row(params![f.key(), d.id, d.alert.price], |r| {
            r.get::<_, bool>(0)
        })? {
            unsent.push(d)
        }
    }
    Ok(unsent)
}

fn calculate(
    c: &Connection,
    f: &Filter,
    searches: &[Filter],
    cache: &mut Evaluation,
    market: Option<&(String, String)>,
    now: i64,
) -> Result<Vec<Deal>> {
    let eligible = cache.eligibility.eligible(c, f, searches)?;
    let awaiting = materialized::awaiting(c)?;
    let allowed =
        |id: &str| !awaiting.contains(id) && eligible.as_ref().is_none_or(|ids| ids.contains(id));
    let models = f.models()?;
    // Broad rules use a sequential pass. Walking the market index to sort
    // sparse candidates causes a random table read for every vehicle.
    let scan = if market.is_none() && f.make.as_deref().is_none_or(str::is_empty) {
        "NOT INDEXED"
    } else {
        ""
    };
    let restrict = if market.is_some() {
        " AND canonical_make=?9 COLLATE NOCASE AND canonical_model=?10 COLLATE NOCASE"
    } else {
        ""
    };
    let vehicle = f.vehicle_type.as_str();
    let latest = f.year_max.unwrap_or(i64::MAX);
    let mut candidates = c.prepare(&format!(
        "SELECT listing_id,title,price,year,kilometres,canonical_make,canonical_model,url,photo,location,CASE WHEN json_valid(specs) THEN json_extract(specs,'$.Transmission') END,coalesce(listed_as,'classifieds'),relisted_as IS NULL,unixepoch(date_scraped) FROM listings l {scan}
 WHERE expired_at IS NULL AND price>0 AND year IS NOT NULL AND make<>'' AND model<>''
 AND vehicle_type='{vehicle}'
 AND year<={latest} AND unixepoch(date_scraped)>=?1
 AND (?2 IS NULL OR canonical_make=?2 COLLATE NOCASE) AND (?3 IS NULL OR year>=?3)
 AND (?4 IS NULL OR price>=?4) AND (?5 IS NULL OR price<=?5)
 AND (?6 IS NULL OR kilometres<=?6) AND (?7 IS NULL OR region_id=?7)
 AND (?8 IS NULL OR listed_as=?8)
 {restrict}
 ORDER BY canonical_make COLLATE NOCASE,canonical_model COLLATE NOCASE,coalesce(listed_as,'classifieds'),year,kilometres",
    ))?;
    let cutoff = now - materialized::window(f);
    let make = f
        .make
        .as_deref()
        .filter(|m| !m.is_empty())
        .map(vehicle::compact);
    let kind = f.kind();
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![
        &cutoff,
        &make,
        &f.year_min,
        &f.min_price,
        &f.max_price,
        &f.max_kms,
        &f.region_id,
        &kind,
    ];
    if let Some((a, b)) = market {
        args.push(a);
        args.push(b);
    }
    let mut rows = candidates.query(args.as_slice())?;
    let mut comps=c.prepare("SELECT listing_id,year,kilometres,price FROM listings WHERE canonical_make=?1 COLLATE NOCASE AND canonical_model=?2 COLLATE NOCASE AND year IS NOT NULL AND relisted_as IS NULL AND expired_at IS NULL AND price>0 AND coalesce(listed_as,'classifieds')=?3 AND vehicle_type=?4 ORDER BY price")?;
    let mut previous = None;
    let mut window = PriceWindow::default();
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let model: String = r.get(6)?;
        let make = r.get_ref(5)?.as_str()?;
        if !models.iter().any(|m| f.matches_model(make, &model, m)) {
            continue;
        }
        let id: String = r.get(0)?;
        if !allowed(&id) {
            continue;
        }
        let price: i64 = r.get(2)?;
        let key = (
            make.to_ascii_lowercase(),
            model.to_ascii_lowercase(),
            r.get::<_, String>(11)?,
            f.motorcycle(),
        );
        let year: i64 = r.get(3)?;
        let km: Option<i64> = r.get(4)?;
        if !f.all_matches && f.km_window.is_some() && km.is_none() {
            continue;
        }
        let cohort = (key, year);
        if !f.all_matches && previous.as_ref() != Some(&cohort) {
            let market = match cache.markets.entry(cohort.0.clone()) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let (make, model, kind, _) = e.key();
                    let group = comps
                        .query_map(params![make, model, kind, vehicle], |row| {
                            Ok(Comparable {
                                id: row.get(0)?,
                                year: row.get(1)?,
                                km: row.get(2)?,
                                price: row.get(3)?,
                            })
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    e.insert(group)
                }
            };
            window.reset(market, year, f, allowed);
            previous = Some(cohort.clone());
        }
        let (n, median) = if f.all_matches {
            (0, price as f64)
        } else {
            let Some((n, median)) = window.median(
                km.zip(f.km_window),
                price as f64,
                r.get(12)?,
                f.min_comps.unwrap_or(2),
            ) else {
                continue;
            };
            let discount = 100. * (1. - price as f64 / median);
            if discount <= 0. || discount + 1e-9 < f.min_discount.unwrap_or(0.) {
                continue;
            }
            (n, median)
        };
        let title: String = r.get(1)?;
        let url: String = r.get(7)?;
        let alert = alert::Alert {
            simulated: false,
            transmission: r.get(10)?,
            title,
            url,
            photo: r.get(8)?,
            location: r.get(9)?,
            kilometres: r.get(4)?,
            price,
            median,
            comparisons: n,
        };
        out.push(Deal {
            id,
            alert,
            market: (cohort.0.0.clone(), cohort.0.1.clone()),
            scraped: r.get(13)?,
        });
    }

    Ok(out)
}
pub struct Item {
    pub expires: i64,
    deal: Deal,
    rules: Vec<String>,
    // Channels that have not reported this vehicle at this price.
    channels: Vec<&'static str>,
    sent: bool,
    // Only later rules can introduce a different comparison for a new route.
    overrides: Vec<(&'static str, (f64, usize))>,
}

#[derive(serde::Serialize)]
pub struct ReviewItem<'a> {
    title: &'a str,
    filter: String,
    channels: &'a [&'static str],
    sent: bool,
    listing_id: &'a str,
    price: i64,
    discount: f64,
    median: f64,
    comparisons: usize,
    #[serde(rename = "comparisonRule")]
    comparison_rule: Option<&'a str>,
    message: String,
}

impl Item {
    pub fn id(&self) -> &str {
        &self.deal.id
    }
    pub fn channels(&self) -> &[&'static str] {
        &self.channels
    }
    fn comparison(&self, channel: &str) -> (f64, usize) {
        self.overrides
            .iter()
            .find(|(k, _)| *k == channel)
            .map(|(_, value)| *value)
            .unwrap_or((self.deal.alert.median, self.deal.alert.comparisons))
    }
    pub fn rules(&self) -> &[String] {
        &self.rules
    }
    pub fn review(&self) -> ReviewItem<'_> {
        let d = &self.deal;
        ReviewItem {
            title: &d.alert.title,
            filter: self.rules.join(", "),
            channels: &self.channels,
            sent: self.sent,
            listing_id: &d.id,
            price: d.alert.price,
            discount: d.alert.discount(),
            median: d.alert.median,
            comparisons: d.alert.comparisons,
            comparison_rule: self.rules.first().map(String::as_str),
            message: d.alert.plain(),
        }
    }
}
// Matches to send, or with `all` also those already sent or with nowhere to go.
fn queue(
    c: &Connection,
    rules: Vec<watch::Rule>,
    searches: &[Filter],
    cfg: &V,
    all: bool,
) -> Result<Vec<Item>> {
    // Keep cached groups and candidates on the same WAL snapshot.
    let snapshot = c.unchecked_transaction()?;
    let mut persisted = materialized::Batch::read(&snapshot)?;

    // The candidate SELECT returns each primary key once per rule.
    let multiple = rules.len() > 1;
    let mut positions = std::collections::HashMap::<String, usize>::new();
    let mut items = Vec::<Item>::new();
    let mut sent = c.prepare(
        "SELECT EXISTS(SELECT 1 FROM sent WHERE filter IN (?,?,?) AND id=? AND price=?)",
    )?;
    let mut cache = Evaluation::default();
    for watch::Rule {
        filter: f,
        channels,
        found,
    } in rules
    {
        let enabled: Vec<_> = notify::CHANNELS
            .into_iter()
            .filter(|&k| cfg[k]["enabled"] == true && channels.iter().any(|c| c == k))
            .map(|k| (k, format!("digest/{k}"), format!("channel/{k}/{}", f.key())))
            .collect();
        if enabled.is_empty() && !all {
            f.check_attributes()?;
            f.models()?;
            continue;
        }
        // Most new rules have no receipts. A single covering-index probe per
        // route avoids a probe for every match in that case.
        let mut routes_with_receipts = Vec::new();
        for (k, digest, channel) in enabled {
            let check: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM sent WHERE filter IN (?,?,?))",
                params![digest, channel, f.key()],
                |r| r.get(0),
            )?;
            routes_with_receipts.push((k, digest, channel, check));
        }
        let matches = persisted.matches(c, &f, searches, &mut cache)?;
        if !multiple {
            items.reserve(matches.len());
        }
        for d in matches {
            if found.as_ref().is_some_and(|ids| !ids.contains(&d.id)) {
                continue;
            }
            let expires = d.scraped + materialized::window(&f) + 1;
            let mut routes = vec![];
            for (k, digest, channel, check) in &routes_with_receipts {
                if !check
                    || !sent.query_row(
                        params![digest, channel, f.key(), d.id, d.alert.price],
                        |r| r.get::<_, bool>(0),
                    )?
                {
                    routes.push(*k)
                }
            }
            let sent = routes.len() < routes_with_receipts.len();
            if routes.is_empty() && !all {
                continue;
            }
            if multiple && let Some(&index) = positions.get(&d.id) {
                let item = &mut items[index];
                item.expires = item.expires.min(expires);
                item.sent |= sent;
                item.rules.push(f.name.clone());
                for k in routes {
                    if !item.channels.contains(&k) {
                        item.overrides
                            .push((k, (d.alert.median, d.alert.comparisons)));
                        item.channels.push(k)
                    }
                }
                continue;
            }
            if multiple {
                positions.insert(d.id.clone(), items.len());
            }
            items.push(Item {
                expires,
                deal: d,
                rules: vec![f.name.clone()],
                channels: routes,
                sent,
                overrides: vec![],
            });
        }
    }
    drop(sent);
    snapshot.commit()?;
    persisted.publish(c)?;
    items.sort_unstable_by(cheapest_first);
    Ok(items)
}
pub fn notify(c: &Connection, names: &[String]) -> Result<String> {
    activity::stage("matching");
    let (items, cfg) = pending(c, Some(names))?;
    activity::stage("sending");
    let mut delivery = notify::Delivery::new(&cfg);
    deliver(c, &items, |k, alerts| {
        activity::report(format!("Sending {} vehicles via {k}", alerts.len()), 0, 0);
        delivery.send(
            k,
            &format!(
                "Motorwatch | {} matching vehicle{}",
                alerts.len(),
                if alerts.len() == 1 { "" } else { "s" }
            ),
            alerts,
        )
    })
}
fn deliver(
    c: &Connection,
    items: &[Item],
    mut send: impl FnMut(&str, &[&alert::Alert]) -> Result<()>,
) -> Result<String> {
    let mut count = 0;
    let mut errors = vec![];
    for k in notify::CHANNELS {
        let mut group: Vec<_> = items.iter().filter(|i| i.channels.contains(&k)).collect();
        let discount = |i: &&Item| 1. - i.deal.alert.price as f64 / i.comparison(k).0;
        group.sort_by(|a, b| discount(b).total_cmp(&discount(a)));
        let key = format!("digest/{k}");
        // Commit each accepted batch before attempting the next. Retries use
        // the same (channel, vehicle, price) history as single digests.
        for batch in group.chunks(500) {
            let selected: Vec<_> = batch
                .iter()
                .map(|i| {
                    let mut alert = i.deal.alert.clone();
                    (alert.median, alert.comparisons) = i.comparison(k);
                    alert
                })
                .collect();
            if let Err(e) = send(k, &selected.iter().collect::<Vec<_>>()) {
                errors.push(format!("{k}: {e}"));
                break;
            }
            let tx = c.unchecked_transaction()?;
            {
                let mut record = tx.prepare("INSERT OR IGNORE INTO sent VALUES(?,?,?)")?;
                for item in batch {
                    let d = &item.deal;
                    record.execute(params![key, d.id, d.alert.price])?;
                }
            }
            tx.commit()?;
            count += 1;
        }
    }
    ensure!(
        errors.is_empty(),
        "{count} digests sent. {}",
        errors.join(" · ")
    );
    Ok(format!("{count} digests sent · {} vehicles", items.len()))
}
#[cfg(test)]
fn routed(filter: Filter, channels: &[&str]) -> watch::Rule {
    watch::Rule {
        filter,
        channels: channels.iter().map(|k| (*k).to_owned()).collect(),
        found: None,
    }
}
#[test]
fn no_routes_still_validates_rules() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    let bad = Filter {
        model: json!(4),
        ..Default::default()
    };
    assert!(queue(&c, vec![routed(bad, &[])], &[], &V::Null, false).is_err());
    Ok(())
}

#[test]
fn review_and_delivery_keep_their_rule_evidence() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (id, year, price) in [
        ("2", 2019, 50),
        ("10", 2019, 50),
        ("3", 2019, 100),
        ("4", 2019, 120),
        ("5", 2020, 200),
        ("6", 2020, 220),
    ] {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES(?1,'Car','BMW','i8',?2,?3,'link',?4)",params![id,year,price,Local::now().naive_local().to_string()])?;
    }
    let rules: Vec<Filter> = serde_json::from_value(json!([
        {"name":"same year","year_window":0,"max_price":50},
        {"name":"wide","year_window":2,"max_price":50}
    ]))?;
    let [narrow, wide] = [
        routed(rules[0].clone(), &["email"]),
        routed(rules[1].clone(), &["discord"]),
    ];
    let cfg = json!({"email":{"enabled":true},"discord":{"enabled":true}});
    let single = queue(&c, vec![narrow.clone()], &[], &cfg, false)?;
    let both = queue(&c, vec![narrow.clone(), wide], &[], &cfg, false)?;
    // A watch reports only the vehicles its own search returned.
    let elsewhere = watch::Rule {
        found: Some(["10".to_owned()].into()),
        ..narrow
    };
    let own = queue(&c, vec![elsewhere], &[], &cfg, false)?;
    assert_eq!(own.iter().map(Item::id).collect::<Vec<_>>(), ["10"]);
    for items in [&single, &both] {
        assert_eq!(items.iter().map(Item::id).collect::<Vec<_>>(), ["10", "2"]);
        let review = serde_json::to_value(items[0].review())?;
        assert_eq!(review["median"], 100.);
        assert_eq!(review["comparisons"], 3);
        assert_eq!(review["comparisonRule"], "same year");
    }
    let mut sent = vec![];
    deliver(&c, &both, |channel, batch| {
        sent.push((channel.to_owned(), batch[0].median, batch[0].comparisons));
        Ok(())
    })?;
    assert_eq!(
        sent,
        [("email".into(), 100., 3), ("discord".into(), 120., 5)]
    );
    Ok(())
}

#[test]
fn motorcycle_comparisons_exclude_cars_and_out_of_range_engines() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (id, price, engine) in [
        ("1", 3000, "321cc"),
        ("2", 4900, "321cc"),
        ("3", 5100, "321cc"),
        ("4", 9000, "900cc"),
        ("5", 8000, "321cc"),
    ] {
        let url = if id == "5" {
            "car".to_owned()
        } else {
            format!("{BIKE_ROOT}sports/yamaha/listing/{id}")
        };
        c.execute(
            "INSERT INTO listings(listing_id,title,make,model,year,price,url,engine,date_scraped)
            VALUES(?1,'R3','yamaha','R3',2018,?2,?3,?4,?5)",
            params![
                id,
                price,
                url,
                engine,
                Local::now().naive_local().to_string()
            ],
        )?;
    }
    let mut cache = Evaluation::default();
    assert!(evaluate(&c, &Filter::default(), &[], &mut cache)?.is_empty());
    let mut rule: Filter =
        serde_json::from_value(json!({"vehicle_type":"motorcycle","engine_size_max":750}))?;
    let found = evaluate(&c, &rule, &[], &mut cache)?;
    assert_eq!(found[0].id, "1");
    assert_eq!(found[0].alert.comparisons, 2);
    assert_eq!(found[0].alert.median, 5000.);
    let mut all = rule.clone();
    all.all_matches = true;
    all.max_price = Some(found[0].alert.price);
    let matched = evaluate(&c, &all, &[], &mut cache)?;
    assert_eq!(matched[0].alert.comparisons, 0);
    assert!(!matched[0].alert.plain().contains("median"));
    rule.engine_size_max = Some(300);
    assert!(evaluate(&c, &rule, &[], &mut cache)?.is_empty());
    c.execute_batch("UPDATE listings SET model=CASE listing_id WHEN '1' THEN 'YZF R3 Matte Black' WHEN '2' THEN 'YZF R3' WHEN '3' THEN 'YZF-R3' ELSE 'YZF R3 ABS' END")?;
    rule.model = json!("YZF R3");
    rule.engine_size_max = None;
    let alias = matches(&c, &rule, &[])?;
    assert_eq!(alias[0].alert.median, 5000.);
    assert_eq!(alias[0].alert.comparisons, 2);
    Ok(())
}

#[test]
fn retry_skips_accepted_batch() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute(
        "WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<1500)
 INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped)
 SELECT i,'Car','BMW','i8',2018,CASE WHEN i<=501 THEN 60 ELSE 100 END,'link',? FROM ids",
        [Local::now().naive_local().to_string()],
    )?;
    let build = || {
        queue(
            &c,
            vec![routed(Filter::default(), &["email"])],
            &[],
            &json!({"email":{"enabled":true}}),
            false,
        )
    };
    let mut calls = vec![];
    assert!(
        deliver(&c, &build()?, |_, batch| {
            calls.push(batch.len());
            ensure!(batch.len() == 500, "failure");
            Ok(())
        })
        .is_err()
    );
    assert_eq!(calls, [500, 1]);
    let retry = build()?;
    assert_eq!(retry.len(), 1);
    deliver(&c, &retry, |_, _| Ok(()))?;
    assert!(build()?.is_empty());
    Ok(())
}
#[test]
fn cohort_matches_pairwise_reference() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for i in 0..80 {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped,kilometres,relisted_as) VALUES(?1,'Car','BMW','i8',2018+?1%5,100+?1%9,'link',?2,CASE WHEN ?1%6!=0 THEN ?1 END,CASE WHEN ?1%13=0 THEN 'next' END)",params![i,Local::now().naive_local().to_string()])?;
    }
    for window in [None, Some(12)] {
        let f = Filter {
            km_window: window,
            ..Default::default()
        };
        let actual = matches(&c, &f, &[])?;
        let mut expected = 0;
        for i in 0i32..80 {
            let mut prices: Vec<_> = (0i32..80)
                .filter(|&j| {
                    j != i
                        && j % 13 != 0
                        && (i % 5 - j % 5).abs() <= 2
                        && window.is_none_or(|w| i % 6 != 0 && j % 6 != 0 && i.abs_diff(j) <= w)
                })
                .map(|j| f64::from(100 + j % 9))
                .collect();
            prices.sort_by(f64::total_cmp);
            let n = prices.len();
            if n < 2 {
                continue;
            }
            let median = (prices[n / 2] + prices[(n - 1) / 2]) / 2.;
            if f64::from(100 + i % 9) < median {
                expected += 1;
                let a = &actual.iter().find(|d| d.id == i.to_string()).unwrap().alert;
                assert_eq!((a.comparisons, a.median), (n, median));
            }
        }
        assert_eq!(actual.len(), expected);
    }
    Ok(())
}

#[test]
fn shared_market_respects_each_window() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (price, km, year, kind) in [
        (50, 100, 2020, None),
        (100, 101, 2020, Some("classifieds")),
        (120, 99, 2021, None),
        (300, 102, 2020, None),
        (400, 100, 2022, None),
        (500, 100, 2020, Some("auctions")),
    ] {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped,kilometres,listed_as) VALUES(?1,'Car','BMW','i8',?2,?1,'link',?3,?4,?5)",params![price,year,Local::now().naive_local().to_string(),km,kind])?;
    }
    let mut cache = Evaluation::default();
    for (window, median) in [(1, 110.), (2, 120.)] {
        let f = Filter {
            km_window: Some(window),
            year_window: Some(1),
            max_price: Some(50),
            ..Default::default()
        };
        let deals = evaluate(&c, &f, &[], &mut cache)?;
        assert_eq!(deals.len(), 1);
        assert_eq!(deals[0].alert.median, median);
    }
    Ok(())
}

#[test]
fn comparable_prices_and_repeat_suppression() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    init(&c)?;
    for p in [60, 90, 100, 110, 120] {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES(?1,'Car','BMW','i8',2018,?1,'link',?2)",params![p,Local::now().naive_local().to_string()])?;
    }
    c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES ('other','Other','Mazda','MX-5',2018,10000,'link',datetime('now'))",[])?;
    c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped,expired_at) VALUES ('expired','Car','BMW','i8',2018,10000,'link',datetime('now'),datetime('now'))",[])?;
    let f = Filter {
        min_discount: Some(30.),
        ..Default::default()
    };
    let deals = matches(&c, &f, &[])?;
    assert_eq!(deals.len(), 1);
    assert!(deals[0].alert.plain().contains("$105"));
    c.execute("INSERT INTO sent VALUES('','60',60)", [])?;
    assert!(matches(&c, &f, &[])?.is_empty());
    Ok(())
}

pub fn preview(c: &Connection) -> Result<Vec<Item>> {
    Ok(pending(c, None)?.0)
}
// The best few that are cheaper than similar vehicles, but not by enough or
// not found recently enough. These are only shown, never stored or sent.
pub fn near(c: &Connection) -> Result<Vec<Item>> {
    let watches = {
        let _guard = CONFIG.read().unwrap();
        watch::book()?.watches
    };
    let searches: Vec<_> = watches.iter().map(|w| w.search()).collect();
    let mut cache = Evaluation::default();
    let mut items = Vec::<Item>::new();
    for mut rule in watches.iter().filter_map(|w| w.rule()) {
        if rule.filter.all_matches {
            continue;
        }
        rule.look_up(c, &searches)?;
        rule.filter.min_discount = None;
        rule.filter.days_back = Some(u32::MAX);
        for deal in calculate(
            c,
            &rule.filter,
            &searches,
            &mut cache,
            None,
            materialized::now(),
        )? {
            if rule
                .found
                .as_ref()
                .is_some_and(|ids| !ids.contains(&deal.id))
                || items.iter().any(|i| i.deal.id == deal.id)
            {
                continue;
            }
            items.push(Item {
                expires: i64::MAX,
                deal,
                rules: vec![rule.filter.name.clone()],
                channels: vec![],
                sent: false,
                overrides: vec![],
            });
        }
    }
    items.sort_by(cheapest_first);
    items.truncate(5);
    Ok(items)
}
fn cheapest_first(a: &Item, b: &Item) -> std::cmp::Ordering {
    let (x, y) = (&a.deal, &b.deal);
    let order = y.alert.discount().total_cmp(&x.alert.discount());
    order.then_with(|| x.id.cmp(&y.id))
}
fn pending(c: &Connection, selected: Option<&[String]>) -> Result<(Vec<Item>, V)> {
    let (watches, cfg) = {
        let _guard = CONFIG.read().unwrap();
        (watch::book()?.watches, notify::load()?)
    };
    let searches: Vec<_> = watches.iter().map(|w| w.search()).collect();
    let mut rules: Vec<_> = watches.iter().filter_map(|w| w.rule()).collect();
    // Retire only derived results for deleted rules, never receipts. Check
    // against the full configuration before applying a scheduled subset.
    let mut existing = c.prepare_cached("SELECT rule FROM alert_results")?;
    let stale = existing
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for name in stale {
        if !rules.iter().any(|rule| rule.filter.key() == name) {
            c.execute("DELETE FROM alert_results WHERE rule=?", [name])?;
        }
    }
    if let Some(ids) = selected {
        rules.retain(|r| ids.is_empty() || ids.iter().any(|id| id == r.filter.key()));
        ensure!(!rules.is_empty(), "No watch sends alerts");
    }
    for rule in &mut rules {
        rule.look_up(c, &searches)?;
    }
    Ok((queue(c, rules, &searches, &cfg, selected.is_none())?, cfg))
}
#[test]
fn transmission_is_required_for_candidates_and_every_comparison() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (id, price, transmission) in [
        ("m1", 8000, "Manual"),
        ("m2", 10000, "Manual"),
        ("m3", 14000, "Manual"),
        ("a1", 1000, "Automatic"),
        ("a2", 40000, "Automatic"),
        ("unknown", 90000, ""),
    ] {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,specs,date_scraped) VALUES(?1,'Roadster','Mazda','mx-5',1990,?2,'link',?3,?4)",params![id,price,json!({"Transmission":transmission}).to_string(),Local::now().naive_local().to_string()])?;
    }
    let mut manual: Filter = serde_json::from_value(
        json!({"make":"mazda","model":"MX-5","attributes":{"Transmission":"Manual"}}),
    )?;
    for deals in [
        matches(&c, &manual, &[])?,
        matches(&c, &Filter::default(), std::slice::from_ref(&manual))?,
    ] {
        assert_eq!(deals.len(), 2);
        assert_eq!(deals[0].id, "m1");
        assert_eq!(deals[0].alert.comparisons, 2);
        assert_eq!(deals[0].alert.median, 12000.);
        assert!(deals.iter().all(|d| d.id.starts_with('m')));
    }
    let mut cache = Evaluation::default();
    for (transmission, expected) in [("Manual", 2), ("Automatic", 0), ("Manual", 2)] {
        let mut rule = manual.clone();
        rule.attributes
            .insert("Transmission".into(), transmission.into());
        assert_eq!(evaluate(&c, &rule, &[], &mut cache)?.len(), expected);
    }
    manual.min_comps = Some(3);
    assert!(matches(&c, &manual, &[])?.is_empty());
    manual.all_matches = true;
    manual.km_window = Some(100);
    let all = matches(&c, &manual, &[])?;
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|d| d.id.starts_with('m')));
    let alert = &all[0].alert;
    assert_eq!(alert.webhook("generic", "test")["event"], "match");
    assert!(
        !alert
            .webhook("discord", "test")
            .to_string()
            .contains("median")
    );
    Ok(())
}

#[test]
fn retries_only_failed_channel() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for id in 1..=30 {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES(?1,'Car','BMW','i8',2018,?2,'link',?3)",params![id,if id<=12{60}else{100},Local::now().naive_local().to_string()])?;
    }
    let cfg = json!({"email":{"enabled":true},"discord":{"enabled":true}});
    let build = || {
        queue(
            &c,
            vec![
                routed(Filter::default(), &["email", "discord"]),
                routed(Filter::default(), &["email", "discord"]),
            ],
            &[],
            &cfg,
            false,
        )
    };
    let only = |channels: &[&str], all| {
        queue(
            &c,
            vec![routed(Filter::default(), channels)],
            &[],
            &cfg,
            all,
        )
    };
    let both = only(&["email", "discord"], false)?;
    assert_eq!(both.len(), 12);
    assert_eq!(both[0].channels, ["email", "discord"]);
    assert_eq!(only(&["discord"], false)?[0].channels, ["discord"]);
    // Without a channel nothing is sent, but the dashboard still lists them.
    assert!(only(&[], false)?.is_empty());
    assert_eq!(only(&[], true)?.len(), 12);
    let mut calls = vec![];
    assert!(
        deliver(&c, &build()?, |k, a| {
            calls.push((k.to_string(), a.len()));
            ensure!(k != "discord", "failed");
            Ok(())
        })
        .is_err()
    );
    assert_eq!(calls, [("email".into(), 12), ("discord".into(), 12)]);
    deliver(&c, &build()?, |k, a| {
        assert_eq!(k, "discord");
        assert_eq!(a.len(), 12);
        Ok(())
    })?;
    assert!(build()?.is_empty());
    let history = only(&["email"], true)?;
    assert_eq!(history.len(), 12);
    assert!(history.iter().all(|i| i.sent && i.channels.is_empty()));
    Ok(())
}

#[test]
fn car_alerts_compare_equivalent_codes_only() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (id, make, model, price) in [
        ("1", "Auto Works", "MX5", 3000),
        ("2", "Auto-Works", "MX-5", 4900),
        ("3", "autoworks", "MX 5", 5100),
        ("4", "Auto Works", "MX5 RF", 20000),
    ] {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES(?,'Car',?,?,2020,?,'car',?)",params![id,make,model,price,Local::now().naive_local().to_string()])?;
    }
    let rule: Filter = serde_json::from_value(json!({"make":"auto-works","model":"mx 5"}))?;
    let found = matches(&c, &rule, &[])?;
    assert_eq!(found[0].alert.comparisons, 2);
    assert_eq!(found[0].alert.median, 5000.);
    Ok(())
}

// Unsent matches for one rule through the persisted results used by delivery.
#[cfg(test)]
pub(super) fn pending_matches(c: &Connection, f: &Filter) -> Result<Vec<(String, i64)>> {
    let mut batch = materialized::Batch::read(c)?;
    let found = batch.matches(c, f, &[], &mut Evaluation::default())?;
    batch.publish(c)?;
    let mut sent = c.prepare("SELECT count(*) FROM sent WHERE filter=? AND id=? AND price=?")?;
    let mut out = Vec::new();
    for d in found {
        if sent.query_row(params![f.name, d.id, d.alert.price], |r| r.get::<_, i64>(0))? == 0 {
            out.push((d.id, d.alert.median as i64));
        }
    }
    out.sort();
    Ok(out)
}
