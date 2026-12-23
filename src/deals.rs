use super::*;

pub fn init_matches(c: &Connection) -> Result<()> {
    c.execute_batch("CREATE INDEX IF NOT EXISTS active_market_price ON listings(
        vehicle_type,canonical_make COLLATE NOCASE,canonical_model COLLATE NOCASE,coalesce(listed_as,'classifieds'),price,listing_id,year,kilometres,relisted_as)
        WHERE year IS NOT NULL AND expired_at IS NULL AND price>0;
        CREATE TABLE IF NOT EXISTS awaiting_match(listing_id TEXT PRIMARY KEY) WITHOUT ROWID;")?;
    Ok(())
}
// New listings wait here while a search runs. Until the search ends, a relisted
// vehicle would count twice in its market and lack its earlier receipts. Rows
// left by an interrupted or failed search wait for the next one that succeeds.
pub fn release<'a>(
    c: &Connection,
    ids: impl IntoIterator<Item = &'a String>,
    now: &str,
) -> Result<()> {
    // Start the alert window at release, so a long wait cannot use it up.
    let mut restart =
        c.prepare("UPDATE listings SET date_scraped=?2 WHERE listing_id=?1 AND date_scraped<?2")?;
    let mut remove = c.prepare("DELETE FROM awaiting_match WHERE listing_id=?")?;
    let mut released = None;
    for id in ids {
        if remove.execute([id])? == 1 {
            restart.execute([id.as_str(), now])?;
            released = Some(id);
        }
    }
    // One new revision is enough to refresh every alert preview.
    if let Some(id) = released {
        c.execute(
            "INSERT INTO listing_changes(old_id,new_id) VALUES(?1,?1)",
            [id],
        )?;
    }
    Ok(())
}
fn awaiting(c: &Connection) -> Result<std::collections::HashSet<String>> {
    let mut rows = c.prepare_cached("SELECT listing_id FROM awaiting_match")?;
    Ok(rows
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn now() -> i64 {
    Local::now().naive_local().and_utc().timestamp()
}
fn window(f: &Filter) -> i64 {
    i64::from(f.days_back.unwrap_or(3).min(36500)) * 86400
}

struct Deal {
    scraped: i64,
    id: String,
    alert: alert::Alert,
}
#[cfg(test)]
fn matches(c: &Connection, f: &Filter, searches: &[Filter]) -> Result<Vec<Deal>> {
    evaluate(c, f, searches, &mut Default::default())
}
#[cfg(test)]
fn evaluate(
    c: &Connection,
    f: &Filter,
    searches: &[Filter],
    cache: &mut filters::Eligibility,
) -> Result<Vec<Deal>> {
    valuation::refresh(c)?;
    let mut deals = calculate(c, f, searches, cache)?;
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
    cache: &mut filters::Eligibility,
) -> Result<Vec<Deal>> {
    let eligible = cache.eligible(c, f, searches)?;
    let awaiting = awaiting(c)?;
    let allowed =
        |id: &str| !awaiting.contains(id) && eligible.as_ref().is_none_or(|ids| ids.contains(id));
    let models = f.models()?;
    // Broad rules use a sequential pass. Walking the market index to sort
    // sparse candidates causes a random table read for every vehicle.
    let scan = if f.make.as_deref().is_none_or(str::is_empty) {
        "NOT INDEXED"
    } else {
        ""
    };
    // A bid says little about the final price, so only a watch for auctions is
    // told when one is low.
    let bids = if f.all_matches || f.classifieds == Some(false) {
        ""
    } else {
        "AND coalesce(listed_as,'classifieds')<>'auctions'"
    };
    let conditions = match f.conditions() {
        names if names.is_empty() => String::new(),
        // A vehicle last seen before conditions were read still counts.
        names => format!(
            "AND coalesce(CASE WHEN json_valid(specs) THEN json_extract(specs,'$.Condition') END IN ('{}'),1)",
            names.join("','")
        ),
    };
    let vehicle = f.vehicle_type.as_str();
    let latest = f.year_max.unwrap_or(i64::MAX);
    let mut candidates = c.prepare(&format!(
        "SELECT l.listing_id,title,price,kilometres,canonical_make,canonical_model,url,photo,location,CASE WHEN json_valid(specs) THEN json_extract(specs,'$.Transmission') END,unixepoch(date_scraped),{worth}
 FROM listings l {scan} LEFT JOIN valuations v USING(listing_id)
 WHERE expired_at IS NULL AND price>0 AND year IS NOT NULL AND make<>'' AND model<>''
 AND vehicle_type='{vehicle}'
 AND year<={latest} AND unixepoch(date_scraped)>=?1
 AND (?2 IS NULL OR canonical_make=?2 COLLATE NOCASE) AND (?3 IS NULL OR year>=?3)
 AND (?4 IS NULL OR price>=?4) AND (?5 IS NULL OR price<=?5)
 AND (?6 IS NULL OR kilometres<=?6) AND (?7 IS NULL OR region_id=?7)
 AND (?8 IS NULL OR listed_as=?8)
 {bids} {conditions}",
        worth = valuation::WORTH,
    ))?;
    let cutoff = now() - window(f);
    let make = f
        .make
        .as_deref()
        .filter(|m| !m.is_empty())
        .map(vehicle::compact);
    let kind = f.kind();
    let mut rows = candidates.query(params![
        cutoff,
        make,
        f.year_min,
        f.min_price,
        f.max_price,
        f.max_kms,
        f.region_id,
        kind,
    ])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let model: String = r.get(5)?;
        let make: String = r.get(4)?;
        if !models.iter().any(|m| f.matches_model(&make, &model, m)) {
            continue;
        }
        let id: String = r.get(0)?;
        if !allowed(&id) {
            continue;
        }
        let price: i64 = r.get(2)?;
        let worth = valuation::Worth::read(r, 11)?;
        let deal = !f.all_matches;
        if deal {
            let Some(w) = &worth else { continue };
            if !w.rate(price).deal()
                || w.similar < f.min_comps.unwrap_or(2)
                || w.discount(price) + 1e-9 < f.min_discount.unwrap_or(0.)
            {
                continue;
            }
        }
        let title: String = r.get(1)?;
        let url: String = r.get(6)?;
        let alert = alert::Alert {
            simulated: false,
            transmission: r.get(9)?,
            title,
            url,
            photo: r.get(7)?,
            location: r.get(8)?,
            kilometres: r.get(3)?,
            price,
            worth,
            deal,
            watches: vec![],
            dropped: None,
        };
        out.push(Deal {
            id,
            alert,
            scraped: r.get(10)?,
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
}

#[derive(serde::Serialize)]
pub struct ReviewItem<'a> {
    title: &'a str,
    filter: String,
    channels: &'a [&'static str],
    sent: bool,
    listing_id: &'a str,
    price: i64,
    #[serde(flatten)]
    worth: Option<&'a valuation::Worth>,
    rating: Option<valuation::Rating>,
    // Null when the watch reports every match.
    discount: Option<f64>,
    message: String,
}

impl Item {
    pub fn id(&self) -> &str {
        &self.deal.id
    }
    pub fn channels(&self) -> &[&'static str] {
        &self.channels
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
            worth: d.alert.worth.as_ref(),
            rating: d.alert.rating(),
            discount: d.alert.deal.then(|| d.alert.discount()),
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
    // Every rule reads the same WAL snapshot.
    let snapshot = c.unchecked_transaction()?;

    // The candidate SELECT returns each primary key once per rule.
    let multiple = rules.len() > 1;
    let mut positions = std::collections::HashMap::<String, usize>::new();
    let mut items = Vec::<Item>::new();
    let mut sent = c.prepare(
        "SELECT EXISTS(SELECT 1 FROM sent WHERE filter IN (?,?,?) AND id=? AND price=?)",
    )?;
    let mut cache = filters::Eligibility::default();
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
        let matches = calculate(c, &f, searches, &mut cache)?;
        if !multiple {
            items.reserve(matches.len());
        }
        for d in matches {
            if found.as_ref().is_some_and(|ids| !ids.contains(&d.id)) {
                continue;
            }
            let expires = d.scraped + window(&f) + 1;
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
                // One watch may want every match and another only deals.
                item.deal.alert.deal |= d.alert.deal;
                for k in routes {
                    if !item.channels.contains(&k) {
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
            });
        }
    }
    drop(sent);
    snapshot.commit()?;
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
        delivery.send(k, alerts)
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
        group.sort_by(|a, b| cheapest_first(a, b));
        let key = format!("digest/{k}");
        // Commit each accepted batch before attempting the next. Retries use
        // the same (channel, vehicle, price) history as single digests.
        for batch in group.chunks(500) {
            let selected = batch
                .iter()
                .map(|i| {
                    let mut alert = i.deal.alert.clone();
                    alert.watches = i.rules.clone();
                    let history = prices::history(c, &i.deal.id, None)?;
                    alert.dropped = prices::dropped(&history, Some(alert.price));
                    Ok(alert)
                })
                .collect::<Result<Vec<_>>>()?;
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

#[cfg(test)]
fn add(c: &Connection, id: &str, year: i64, price: i64) -> Result<()> {
    c.execute(
        "INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped)
        VALUES(?1,'Car','BMW','i8',?2,?3,'link',?4)",
        params![id, year, price, Local::now().naive_local().to_string()],
    )?;
    Ok(())
}

#[test]
fn review_and_delivery_keep_their_evidence() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (id, price) in [("2", 60_000), ("10", 60_000), ("99", 110_000)] {
        add(&c, id, 2019, price)?;
    }
    for i in 0..9 {
        add(&c, &format!("3{i}"), 2018 + i % 3, 98_000 + 500 * i)?;
    }
    valuation::refresh(&c)?;
    let rules: Vec<Filter> = serde_json::from_value(json!([
        {"name":"every","all_matches":true,"max_price":60000},
        {"name":"deals","min_discount":30}
    ]))?;
    let [every, deals] = [
        routed(rules[0].clone(), &["discord"]),
        routed(rules[1].clone(), &["email"]),
    ];
    let cfg = json!({"email":{"enabled":true},"discord":{"enabled":true}});
    let single = queue(&c, vec![deals.clone()], &[], &cfg, false)?;
    let both = queue(&c, vec![every.clone(), deals.clone()], &[], &cfg, false)?;
    // A watch reports only the vehicles its own search returned.
    let elsewhere = watch::Rule {
        found: Some(["10".to_owned()].into()),
        ..deals
    };
    let own = queue(&c, vec![elsewhere], &[], &cfg, false)?;
    assert_eq!(own.iter().map(Item::id).collect::<Vec<_>>(), ["10"]);
    for items in [&single, &both] {
        assert_eq!(items.iter().map(Item::id).collect::<Vec<_>>(), ["10", "2"]);
        let review = serde_json::to_value(items[0].review())?;
        let near = |key: &str, from: i64, to: i64| {
            let value = review[key].as_i64().unwrap();
            assert!((from..=to).contains(&value), "{key} {value}");
        };
        near("estimate", 93_000, 103_000);
        near("low", 60_000, 95_000);
        near("high", 101_000, 140_000);
        assert_eq!(review["similar"], 11);
        assert!(review["discount"].as_f64().unwrap() > 30.);
        assert_eq!(review["rating"], "great");
    }
    // Without a deals watch the estimate stays, but there is nothing to save.
    let plain = queue(&c, vec![every], &[], &cfg, false)?;
    let review = serde_json::to_value(plain[0].review())?;
    assert!(review["discount"].is_null() && review["estimate"].is_number());
    let mut sent = vec![];
    deliver(&c, &both, |channel, batch| {
        sent.push((channel.to_owned(), batch.len(), batch[0].is_deal()));
        Ok(())
    })?;
    assert_eq!(
        sent,
        [("email".into(), 2, true), ("discord".into(), 2, true)]
    );
    Ok(())
}

#[test]
fn motorcycles_are_judged_without_cars_or_other_engines() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for (id, price, engine) in [
        ("1", 3000, "321cc"),
        ("2", 4900, "321cc"),
        ("3", 5100, "321cc"),
        ("4", 5000, "321cc"),
        ("5", 4950, "321cc"),
        ("6", 5050, "321cc"),
        ("7", 15000, "900cc"),
        ("8", 15000, "900cc"),
        ("car", 30000, "321cc"),
    ] {
        let url = if id == "car" {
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
    let mut cache = filters::Eligibility::default();
    assert!(evaluate(&c, &Filter::default(), &[], &mut cache)?.is_empty());
    let mut rule: Filter =
        serde_json::from_value(json!({"vehicle_type":"motorcycle","engine_size_max":750}))?;
    let near = |found: &[Deal]| {
        let alert = &found.iter().find(|d| d.id == "1").unwrap().alert;
        let estimate = alert.worth.as_ref().unwrap().estimate;
        assert!((4500..=5400).contains(&estimate), "{estimate}");
        assert!(alert.is_deal());
    };
    near(&evaluate(&c, &rule, &[], &mut cache)?);
    let mut all = rule.clone();
    all.all_matches = true;
    all.max_price = Some(3000);
    let matched = evaluate(&c, &all, &[], &mut cache)?;
    assert_eq!(matched.len(), 1);
    assert!(!matched[0].alert.is_deal());
    rule.engine_size_max = Some(300);
    assert!(evaluate(&c, &rule, &[], &mut cache)?.is_empty());
    // One name with different spellings is one market.
    c.execute_batch("UPDATE listings SET model=CASE listing_id WHEN '1' THEN 'YZF R3 Matte Black' WHEN '2' THEN 'YZF R3' WHEN '3' THEN 'YZF-R3' ELSE 'YZF R3 ABS' END WHERE listing_id IN ('1','2','3','7')")?;
    rule.model = json!("YZF R3");
    rule.engine_size_max = None;
    near(&matches(&c, &rule, &[])?);
    Ok(())
}

#[cfg(test)]
fn every() -> Filter {
    Filter {
        all_matches: true,
        max_price: Some(6000),
        ..Default::default()
    }
}

#[test]
fn retry_skips_accepted_batch() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute(
        "WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<1500)
 INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped)
 SELECT i,'Car','BMW','i8',2018,CASE WHEN i<=501 THEN 6000 ELSE 10000 END,'link',? FROM ids",
        [Local::now().naive_local().to_string()],
    )?;
    let build = || {
        queue(
            &c,
            vec![routed(every(), &["email"])],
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
fn a_low_bid_is_a_deal_only_for_a_watch_on_auctions() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for i in 0..9 {
        add(&c, &i.to_string(), 2019, 98_000 + 500 * i)?;
    }
    add(&c, "bid", 2019, 60_000)?;
    c.execute_batch("UPDATE listings SET listed_as='auctions' WHERE listing_id='bid'")?;
    let mut f = Filter::default();
    assert!(matches(&c, &f, &[])?.iter().all(|d| d.id != "bid"));
    f.classifieds = Some(false);
    let found = matches(&c, &f, &[])?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].alert.worth.as_ref().unwrap().similar, 9);
    f.min_comps = Some(10);
    assert!(matches(&c, &f, &[])?.is_empty());
    Ok(())
}

#[test]
fn a_deal_is_reported_once_and_ignores_other_markets() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    init(&c)?;
    for p in [60, 98, 99, 100, 101, 102, 103] {
        add(&c, &p.to_string(), 2018, p * 1000)?;
    }
    c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES ('other','Other','Mazda','MX-5',2018,10000,'link',datetime('now'))",[])?;
    let f = Filter {
        min_discount: Some(30.),
        ..Default::default()
    };
    let deals = matches(&c, &f, &[])?;
    assert_eq!(deals.len(), 1);
    assert!(deals[0].alert.plain().contains("estimate from 6 similar"));
    c.execute("INSERT INTO sent VALUES('','60',60000)", [])?;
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
    let mut cache = filters::Eligibility::default();
    let mut items = Vec::<Item>::new();
    for mut rule in watches.iter().filter_map(|w| w.rule()) {
        if rule.filter.all_matches {
            continue;
        }
        rule.look_up(c, &searches)?;
        rule.filter.min_discount = None;
        rule.filter.days_back = Some(u32::MAX);
        for deal in calculate(c, &rule.filter, &searches, &mut cache)? {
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
fn a_required_gearbox_limits_the_deals() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    let add = |id: &str, price: i64, gearbox: &str| {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,specs,date_scraped) VALUES(?1,'Roadster','Mazda','mx-5',1990,?2,'link',?3,?4)",params![id,price,json!({"Transmission":gearbox}).to_string(),Local::now().naive_local().to_string()])
    };
    for i in 0..6 {
        add(&format!("m{i}"), 14_000 + i * 100, "Manual")?;
        add(&format!("a{i}"), 9_000 + i * 100, "Automatic")?;
    }
    add("m9", 9_000, "Manual")?;
    add("a9", 5_500, "Automatic")?;
    let mut manual: Filter = serde_json::from_value(
        json!({"make":"mazda","model":"MX-5","attributes":{"Transmission":"Manual"}}),
    )?;
    for deals in [
        matches(&c, &manual, &[])?,
        matches(&c, &Filter::default(), std::slice::from_ref(&manual))?,
    ] {
        assert_eq!(deals.len(), 1);
        assert_eq!(deals[0].id, "m9");
        assert_eq!(deals[0].alert.worth.as_ref().unwrap().similar, 6);
    }
    let mut cache = filters::Eligibility::default();
    for (gearbox, expected) in [("Manual", "m9"), ("Automatic", "a9"), ("Manual", "m9")] {
        let mut rule = manual.clone();
        rule.attributes
            .insert("Transmission".into(), gearbox.into());
        let found = evaluate(&c, &rule, &[], &mut cache)?;
        assert_eq!(found.iter().map(|d| &d.id).collect::<Vec<_>>(), [expected]);
    }
    manual.min_comps = Some(7);
    assert!(matches(&c, &manual, &[])?.is_empty());
    manual.all_matches = true;
    let all = matches(&c, &manual, &[])?;
    assert_eq!(all.len(), 7);
    assert!(all.iter().all(|d| d.id.starts_with('m')));
    let message = all[0].alert.webhook("test");
    assert_eq!(message["event"], "match");
    assert!(message["median_nzd"].is_null() && message["estimate_nzd"].is_number());
    Ok(())
}

#[test]
fn retries_only_failed_channel() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for id in 1..=30 {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES(?1,'Car','BMW','i8',2018,?2,'link',?3)",params![id,if id<=12{6000}else{10000},Local::now().naive_local().to_string()])?;
    }
    let cfg = json!({"email":{"enabled":true},"discord":{"enabled":true}});
    let build = || {
        queue(
            &c,
            vec![
                routed(every(), &["email", "discord"]),
                routed(every(), &["email", "discord"]),
            ],
            &[],
            &cfg,
            false,
        )
    };
    let only = |channels: &[&str], all| queue(&c, vec![routed(every(), channels)], &[], &cfg, all);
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
        ("4", "Auto Works", "MX5", 5000),
        ("5", "Auto Works", "MX5", 5000),
        ("6", "Auto Works", "MX5 RF", 20000),
    ] {
        c.execute("INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped) VALUES(?,'Car',?,?,2020,?,'car',?)",params![id,make,model,price,Local::now().naive_local().to_string()])?;
    }
    let rule: Filter = serde_json::from_value(json!({"make":"auto-works","model":"mx 5"}))?;
    let found = matches(&c, &rule, &[])?;
    let worth = found[0].alert.worth.as_ref().unwrap();
    assert_eq!(worth.similar, 4);
    assert!((4500..5500).contains(&worth.estimate));
    Ok(())
}

// Unsent matches for one rule.
#[cfg(test)]
pub(super) fn pending_matches(c: &Connection, f: &Filter) -> Result<Vec<(String, i64)>> {
    valuation::refresh(c)?;
    let found = calculate(c, f, &[], &mut filters::Eligibility::default())?;
    let mut sent = c.prepare("SELECT count(*) FROM sent WHERE filter=? AND id=? AND price=?")?;
    let mut out = Vec::new();
    for d in found {
        if sent.query_row(params![f.name, d.id, d.alert.price], |r| r.get::<_, i64>(0))? == 0 {
            out.push((d.id, d.alert.worth.map_or(0, |w| w.estimate)));
        }
    }
    out.sort();
    Ok(out)
}
