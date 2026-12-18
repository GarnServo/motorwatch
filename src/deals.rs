use super::*;
struct Deal {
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
#[derive(Default)]
struct Evaluation {
    eligibility: filters::Eligibility,
    markets: std::collections::HashMap<(String, String, String), Vec<Comparable>>,
}
fn evaluate(
    c: &Connection,
    f: &Filter,
    searches: &[Filter],
    cache: &mut Evaluation,
) -> Result<Vec<Deal>> {
    let eligible = cache.eligibility.eligible(c, f, searches)?;
    let allowed = |id: &str| eligible.as_ref().is_none_or(|ids| ids.contains(id));
    let models = f.models()?;
    let mut candidates = c.prepare(
        "SELECT listing_id,title,price,year,kilometres,make,model,url,photo,location,json_extract(specs,'$.Transmission'),coalesce(listed_as,'classifieds'),relisted_as IS NULL FROM listings l
 WHERE expired_at IS NULL AND price>0 AND year IS NOT NULL AND make<>'' AND model<>''
 AND datetime(date_scraped)>=datetime(?1)
 AND (?2 IS NULL OR make=?2 COLLATE NOCASE) AND (?3 IS NULL OR year>=?3)
 AND (?4 IS NULL OR price>=?4) AND (?5 IS NULL OR price<=?5)
 AND (?6 IS NULL OR kilometres<=?6) AND (?7 IS NULL OR region_id=?7)
 AND (?8 IS NULL OR listed_as=?8)
 AND NOT EXISTS(SELECT 1 FROM sent WHERE filter=?9 AND id=l.listing_id AND price=l.price)",
    )?;
    let cutoff = Local::now().naive_local()
        - chrono::Duration::days(f.days_back.unwrap_or(3).min(36500).into());
    let mut rows = candidates.query(params![
        cutoff.to_string(),
        f.make.as_deref().filter(|m| !m.is_empty()),
        f.year_min,
        f.min_price,
        f.max_price,
        f.max_kms,
        f.region_id,
        f.kind(),
        f.name
    ])?;
    let mut comps=c.prepare("SELECT listing_id,year,kilometres,price FROM listings WHERE make=?1 COLLATE NOCASE AND model=?2 COLLATE NOCASE AND year IS NOT NULL AND relisted_as IS NULL AND expired_at IS NULL AND price>0 AND coalesce(listed_as,'classifieds')=?3 ORDER BY price")?;
    // A year cohort is valid for this rule only. Bound retained prices even on
    // broad year windows. Mileage windows still use the exact candidate mileage.
    let mut cohorts = std::collections::HashMap::<_, Vec<f64>>::new();
    let mut retained = 0;
    let mut scratch = Vec::new();
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let model: String = r.get(6)?;
        if !models
            .iter()
            .any(|m| m.is_empty() || model.eq_ignore_ascii_case(m))
        {
            continue;
        }
        let id: String = r.get(0)?;
        if !allowed(&id) {
            continue;
        }
        let price: i64 = r.get(2)?;
        let key = (
            r.get::<_, String>(5)?.to_ascii_lowercase(),
            model.to_ascii_lowercase(),
            r.get::<_, String>(11)?,
        );
        let year: i64 = r.get(3)?;
        let cohort = (key.clone(), year);
        let market = match cache.markets.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let (make, model, kind) = e.key();
                let group = comps
                    .query_map(params![make, model, kind], |row| {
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
        let km: Option<i64> = r.get(4)?;
        let prices: &[f64] = if let Some(p) = cohorts.get(&cohort) {
            p
        } else {
            scratch.clear();
            for other in market.iter() {
                if year.abs_diff(other.year) <= u64::from(f.year_window.unwrap_or(2))
                    && f.km_window.is_none_or(|w| {
                        km.zip(other.km)
                            .is_some_and(|(a, b)| a.abs_diff(b) <= u64::from(w))
                    })
                    && allowed(&other.id)
                {
                    scratch.push(other.price)
                }
            }
            if f.km_window.is_none() && retained + scratch.len() <= 131072 {
                retained += scratch.len();
                cohorts
                    .entry(cohort)
                    .or_insert_with(|| std::mem::take(&mut scratch))
            } else {
                &scratch
            }
        };
        // Candidates pass the same market predicates except for relisted rows
        // and missing mileage. Equal prices are interchangeable for the median.
        let included = r.get::<_, bool>(12)? && (f.km_window.is_none() || km.is_some());
        let n = prices.len().saturating_sub(usize::from(included));
        if n < f.min_comps.unwrap_or(2).max(2) {
            continue;
        }
        let skip = if included {
            prices.partition_point(|&p| p < price as f64)
        } else {
            prices.len()
        };
        let at = |i: usize| prices[i + usize::from(i >= skip)];
        let median = (at(n / 2) + at((n - 1) / 2)) / 2.;
        let discount = 100. * (1. - price as f64 / median);
        if discount <= 0. || discount + 1e-9 < f.min_discount.unwrap_or(0.) {
            continue;
        }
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
        out.push(Deal { id, alert });
    }

    Ok(out)
}
struct Item {
    deal: Deal,
    rules: Vec<String>,
    channels: Vec<&'static str>,
    comparisons: std::collections::BTreeMap<&'static str, (f64, usize)>,
}
fn queue(
    c: &Connection,
    rules: Vec<Filter>,
    searches: &[Filter],
    plan: &schedule::Plan,
    cfg: &V,
) -> Result<Vec<Item>> {
    // Keep cached groups and candidates on the same WAL snapshot.
    let snapshot = c.unchecked_transaction()?;
    let c = &*snapshot;
    let mut items = std::collections::BTreeMap::new();
    let mut sent =
        c.prepare("SELECT EXISTS(SELECT 1 FROM sent WHERE filter IN (?,?) AND id=? AND price=?)")?;
    let mut cache = Evaluation::default();
    for f in rules {
        let enabled: Vec<_> = notify::CHANNELS
            .into_iter()
            .filter(|&k| cfg[k]["enabled"] == true && plan.mailer.permits(&f.name, k))
            .map(|k| (k, format!("digest/{k}"), format!("channel/{k}/{}", f.name)))
            .collect();
        if enabled.is_empty() {
            f.check_attributes()?;
            f.models()?;
            continue;
        }
        for d in evaluate(c, &f, searches, &mut cache)? {
            let mut routes = vec![];
            for (k, digest, channel) in &enabled {
                if !sent.query_row(params![digest, channel, d.id, d.alert.price], |r| {
                    r.get::<_, bool>(0)
                })? {
                    routes.push(*k)
                }
            }
            if routes.is_empty() {
                continue;
            }
            let comparison = (d.alert.median, d.alert.comparisons);
            let item = items.entry(d.id.clone()).or_insert_with(|| Item {
                deal: d,
                rules: vec![],
                channels: vec![],
                comparisons: Default::default(),
            });
            item.rules.push(f.name.clone());
            for k in routes {
                if !item.channels.contains(&k) {
                    item.comparisons.insert(k, comparison);
                    item.channels.push(k)
                }
            }
        }
    }
    let mut out: Vec<_> = items.into_values().collect();
    out.sort_by(|a, b| b.deal.alert.discount().total_cmp(&a.deal.alert.discount()));
    Ok(out)
}
pub fn notify(c: &Connection, filters: Vec<Filter>) -> Result<String> {
    let cfg = notify::load()?;
    let items = queue(c, filters, &filters::searches()?, &schedule::load()?, &cfg)?;
    deliver(c, &items, |k, alerts| {
        *PROGRESS.lock().unwrap() = format!("Sending {} vehicles via {k}", alerts.len());
        notify::send(
            k,
            &cfg[k],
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
        let group: Vec<_> = items.iter().filter(|i| i.channels.contains(&k)).collect();
        if group.is_empty() {
            continue;
        }
        // One vehicle can qualify against a different market on each channel.
        let mut selected: Vec<_> = group
            .iter()
            .map(|i| {
                let mut alert = i.deal.alert.clone();
                (alert.median, alert.comparisons) = i.comparisons[k];
                alert
            })
            .collect();
        selected.sort_by(|a, b| b.discount().total_cmp(&a.discount()));
        let alerts: Vec<_> = selected.iter().collect();
        if let Err(e) = send(k, &alerts) {
            errors.push(format!("{k}: {e}"));
            continue;
        }
        let tx = c.unchecked_transaction()?;
        for item in group {
            let d = &item.deal;
            tx.execute(
                "INSERT OR IGNORE INTO sent VALUES(?,?,?)",
                params![format!("digest/{k}"), d.id, d.alert.price],
            )?;
        }
        tx.commit()?;
        count += 1;
    }
    ensure!(
        errors.is_empty(),
        "{count} digests sent. {}",
        errors.join(" · ")
    );
    Ok(format!("{count} digests sent · {} vehicles", items.len()))
}
#[test]
fn no_routes_still_validates_rules() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    let bad = Filter {
        model: json!(4),
        ..Default::default()
    };
    assert!(queue(&c, vec![bad], &[], &Default::default(), &V::Null).is_err());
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

pub fn preview(c: &Connection) -> Result<V> {
    let (rules, searches, plan, cfg) = {
        let _guard = CONFIG.read().unwrap();
        let alerts = config(settings::file("alerts")?)?;
        let rules = if alerts.is_null() {
            Vec::new()
        } else {
            serde_json::from_value(alerts)?
        };
        (
            rules,
            filters::searches()?,
            schedule::load()?,
            notify::load()?,
        )
    };
    let items = queue(c, rules, &searches, &plan, &cfg)?;
    Ok(V::Array(items.into_iter().map(|i|{
 let d=i.deal;
 json!({"filter":i.rules.join(", "),"channels":i.channels,"listing_id":d.id,"price":d.alert.price,"discount":d.alert.discount(),"message":d.alert.plain()})
 }).collect()))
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
            vec![Filter::default(), Filter::default()],
            &[],
            &schedule::Plan::default(),
            &cfg,
        )
    };
    let searches: Vec<Filter> =
        serde_json::from_value(json!([{"name":"wide"},{"name":"cheap","max_price":59}]))?;
    let mut plan: schedule::Plan = serde_json::from_value(json!({"scraper":{"rows":[
 {"name":"wide","interval":1440,"hour":6,"minute":0,"channels":["email"]},
 {"name":"cheap","interval":15,"hour":0,"minute":0,"channels":["discord"]}]}}))?;
    let routed = queue(&c, vec![Filter::default()], &searches, &plan, &cfg)?;
    assert_eq!(routed.len(), 12);
    assert_eq!(routed[0].channels, ["email", "discord"]);
    plan.mailer = serde_json::from_value(
        json!({"rows":[{"name":"","interval":0,"hour":0,"minute":0,"channels":["discord"]}]}),
    )?;
    assert_eq!(
        queue(&c, vec![Filter::default()], &searches, &plan, &cfg)?[0].channels,
        ["discord"]
    );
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
    Ok(())
}
