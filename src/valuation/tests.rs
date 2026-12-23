use super::*;

fn database() -> Result<Connection> {
    let c = Connection::open_in_memory()?;
    crate::init(&c)?;
    Ok(c)
}
fn add(c: &Connection, id: &str, title: &str, year: i64, price: i64, facts: V) -> Result<()> {
    c.execute(
        "INSERT INTO listings(listing_id,title,make,model,year,price,kilometres,url,facts,date_scraped)
         VALUES(?1,?2,'mazda','mx-5',?3,?4,150000,'link',?5,datetime('now','localtime'))",
        params![id, title, year, price, facts.to_string()],
    )?;
    Ok(())
}
fn worth(c: &Connection, id: &str) -> Result<Option<Worth>> {
    let sql = format!("SELECT {WORTH} FROM valuations v WHERE listing_id=?");
    Ok(c.query_row(&sql, [id], |r| Worth::read(r, 0))
        .optional()?
        .flatten())
}
// Six of each: automatic and manual cars of one generation, and an older one.
fn miatas(c: &Connection) -> Result<()> {
    for i in 0..6 {
        let more = i * 100;
        let auto = json!({"gearbox":"Automatic","dealer":false});
        let manual = json!({"gearbox":"Manual","dealer":false});
        add(
            c,
            &format!("1{i}"),
            "2001 Mazda MX-5",
            2001,
            7000 + more,
            auto,
        )?;
        add(
            c,
            &format!("2{i}"),
            "2001 Mazda MX-5",
            2001,
            11000 + more,
            manual.clone(),
        )?;
        add(
            c,
            &format!("3{i}"),
            "1991 Mazda MX-5",
            1991,
            20000 + more,
            manual,
        )?;
    }
    Ok(())
}

#[test]
fn a_manual_is_judged_by_manuals_of_its_own_generation() -> Result<()> {
    let c = database()?;
    miatas(&c)?;
    assert!(refresh(&c)?);
    let near = |id, price: f64| -> Result<()> {
        let w = worth(&c, id)?.unwrap();
        assert!((w.estimate as f64 / price - 1.).abs() < 0.08, "{id} {w:?}");
        assert_eq!(w.similar, 5);
        Ok(())
    };
    near("12", 7250.)?;
    near("22", 11250.)?;
    near("32", 20250.)?;
    let why = reasons(&c, "22")?.unwrap();
    assert_eq!(why.scope, "NB, manual, 2001");
    assert!(!why.odd);
    assert_eq!(why.peers.len(), 5);
    assert!(
        why.peers
            .iter()
            .all(|p| p.listing_id.starts_with('2') && p.listed && !p.closed)
    );
    Ok(())
}

#[test]
fn only_changed_markets_are_valued_again() -> Result<()> {
    let c = database()?;
    miatas(&c)?;
    refresh(&c)?;
    let revision = || {
        c.query_row("SELECT listings FROM read_revisions", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let before = revision()?;
    assert!(!refresh(&c)?);
    // Polling and an ordinary description change nothing.
    c.execute_batch("UPDATE listings SET last_seen='x',description='Tidy'")?;
    assert!(!refresh(&c)?);
    assert_eq!(revision()?, before);
    let dirty = || {
        c.query_row("SELECT count(*) FROM valuation_dirty", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    assert_eq!(dirty()?, 0);
    // A sale at a new price moves the others, and tells open pages.
    c.execute_batch("UPDATE listings SET price=16000 WHERE listing_id IN ('20','21','23')")?;
    assert_eq!(dirty()?, 1);
    let old = worth(&c, "22")?.unwrap();
    assert!(refresh(&c)?);
    assert!(worth(&c, "22")?.unwrap().estimate > old.estimate);
    assert!(revision()? > before + 3);
    // Changing the model marks the market it left as well as the one it joined.
    c.execute_batch("UPDATE listings SET model='mx-30' WHERE listing_id='20'")?;
    assert_eq!(dirty()?, 2);
    refresh(&c)?;
    assert_eq!(dirty()?, 0);
    assert!(worth(&c, "20")?.is_none());
    c.execute_batch("DELETE FROM listings WHERE listing_id='21'")?;
    assert!(worth(&c, "21")?.is_none());
    Ok(())
}

#[test]
fn a_new_engine_values_everything_again() -> Result<()> {
    let c = database()?;
    miatas(&c)?;
    refresh(&c)?;
    c.execute_batch("DELETE FROM valuations; UPDATE valuation_state SET stamp='0:2001-01'")?;
    assert!(refresh(&c)?);
    assert!(worth(&c, "22")?.is_some());
    Ok(())
}

#[test]
fn odd_vehicles_and_bids_do_not_set_prices() -> Result<()> {
    let c = database()?;
    miatas(&c)?;
    refresh(&c)?;
    let before = worth(&c, "22")?;
    let manual = || json!({"gearbox":"Manual","dealer":false});
    add(&c, "90", "2001 Mazda MX-5 wrecking", 2001, 900, manual())?;
    add(&c, "91", "2001 Mazda MX-5", 2001, 1, manual())?;
    add(&c, "92", "2001 Mazda MX-5", 2001, 1500, manual())?;
    add(&c, "93", "2001 Mazda MX-5", 2001, 1500, manual())?;
    c.execute_batch(
        "UPDATE listings SET listed_as='auctions' WHERE listing_id='92';
         UPDATE listings SET description='Currently deregistered' WHERE listing_id='93'",
    )?;
    refresh(&c)?;
    assert_eq!(worth(&c, "22")?, before);
    // The bidder still wants to know what the car is worth.
    assert!(worth(&c, "92")?.is_some());
    assert!(worth(&c, "91")?.is_some());
    for id in ["90", "93"] {
        assert!(worth(&c, id)?.is_none());
        assert!(reasons(&c, id)?.unwrap().odd);
    }
    Ok(())
}

#[test]
fn one_car_advertised_twice_counts_once() -> Result<()> {
    let c = database()?;
    miatas(&c)?;
    let again = json!({"gearbox":"Manual","dealer":false,"plate":"TEST1"});
    add(&c, "81", "2001 Mazda MX-5", 2001, 11000, again.clone())?;
    add(&c, "80", "2001 Mazda MX-5", 2001, 11000, again)?;
    refresh(&c)?;
    assert_eq!(worth(&c, "22")?.unwrap().similar, 6);
    Ok(())
}

#[test]
fn surveyed_vehicles_are_evidence_and_never_listings() -> Result<()> {
    let c = database()?;
    add(
        &c,
        "1",
        "2001 Mazda MX-5",
        2001,
        9000,
        json!({"gearbox":"Manual"}),
    )?;
    refresh(&c)?;
    assert!(worth(&c, "1")?.is_none());
    let ids = ["50", "51", "52", "53"];
    let seen = ids.iter().enumerate().map(|(i, id)| Sighting {
        id,
        bike: false,
        make: "Mazda",
        model: "MX-5",
        title: "2002 Mazda MX-5",
        price: 11000 + 100 * i as i64,
        year: 2002,
        kilometres: Some(150_000),
        facts: Some(r#"{"gearbox":"Manual"}"#),
        url: "link",
    });
    assert_eq!(witness(&c, seen)?, 4);
    assert!(refresh(&c)?);
    let w = worth(&c, "1")?.unwrap();
    assert_eq!(w.similar, 4);
    assert_eq!(w.rate(9000), Rating::Great);
    let rows: i64 = c.query_row("SELECT count(*) FROM valuations", [], |r| r.get(0))?;
    assert_eq!(rows, 1);
    let peers = reasons(&c, "1")?.unwrap().peers;
    assert!(peers.iter().all(|p| !p.listed && !p.closed));
    // Old sightings stop counting.
    c.execute_batch(
        "UPDATE market_evidence SET seen=seen-200; UPDATE valuation_state SET stamp='old'",
    )?;
    refresh(&c)?;
    assert!(worth(&c, "1")?.is_none());
    let left: i64 = c.query_row("SELECT count(*) FROM market_evidence", [], |r| r.get(0))?;
    assert_eq!(left, 0);
    Ok(())
}

#[test]
fn sister_models_share_a_market() -> Result<()> {
    let c = database()?;
    for (id, model) in [("1", "Axela"), ("2", "Axela"), ("3", "3"), ("4", "Mazda3")] {
        c.execute(
            "INSERT INTO listings(listing_id,title,make,model,year,price,kilometres,url)
             VALUES(?1,'Mazda','Mazda',?2,2015,12000,90000,'link')",
            [id, model],
        )?;
    }
    refresh(&c)?;
    for id in ["1", "2", "3", "4"] {
        assert_eq!(worth(&c, id)?.unwrap().similar, 3);
    }
    Ok(())
}

#[test]
fn ratings_follow_the_range() {
    let w = Worth {
        estimate: 10_000,
        low: 8_000,
        high: 12_500,
        similar: 9,
    };
    let rates = [3_000, 7_900, 8_700, 10_000, 11_500, 13_000].map(|p| w.rate(p));
    use Rating::*;
    assert_eq!(rates, [Check, Great, Good, Fair, Above, High]);
    assert_eq!(
        rates.map(Rating::deal),
        [true, true, true, false, false, false]
    );
    assert!((w.discount(8_000) - 20.).abs() < 1e-9);
    assert_eq!(thousands(1_234_567), "1,234,567");
}

// Prints how far the estimates are from the prices in a copy of a database.
//   MOTORWATCH_BACKTEST=/data/copy.db cargo test --release backtest -- --ignored --nocapture
#[test]
#[ignore = "needs a copy of a database"]
fn backtest() -> Result<()> {
    let c = Connection::open(env::var("MOTORWATCH_BACKTEST")?)?;
    crate::init(&c)?;
    let markets: Vec<Market> = c
        .prepare(
            "SELECT DISTINCT vehicle_type,lower(canonical_make),lower(canonical_model) FROM listings
             WHERE canonical_model<>'' UNION SELECT DISTINCT vehicle_type,make,model FROM market_evidence",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let half = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
    };
    let mut done = HashSet::new();
    let mut by: HashMap<&str, Vec<f64>> = HashMap::new();
    let (mut before, mut after, mut inside, mut rated, mut time) =
        (vec![], vec![], 0, 0, Duration::ZERO);
    println!(
        "{:32} {:>5} {:>7} {:>7} {:>7}",
        "market", "n", "years", "engine", "inside"
    );
    for market in &markets {
        if done.contains(market) {
            continue;
        }
        let mut rows = Vec::new();
        for model in relatives(&c, market)? {
            let one = (market.0.clone(), market.1.clone(), model);
            rows.extend(load(&c, &one, now_year())?);
            done.insert(one);
        }
        let start = Instant::now();
        let values = appraise(&rows);
        time += start.elapsed();
        let (mut old, mut new, mut hits, mut n) = (vec![], vec![], 0, 0);
        for (i, row) in rows.iter().enumerate() {
            let Some(price) = row.price else { continue };
            let near = rows.iter().enumerate().filter(|(j, r)| {
                *j != i && r.price.is_some() && r.traits.year.abs_diff(row.traits.year) <= 2
            });
            let near: Vec<f64> = near.filter_map(|(_, r)| r.price).collect();
            let Some(w) = values[i].as_ref().and_then(|v| v.worth.as_ref()) else {
                continue;
            };
            n += 1;
            hits += usize::from((w.low as f64..=w.high as f64).contains(&price));
            new.push((w.estimate as f64 / price - 1.).abs());
            by.entry(row.traits.condition.map_or("", |c| c.name()))
                .or_default()
                .push(w.estimate as f64 / price - 1.);
            if near.len() >= 2 {
                old.push((half(near) / price - 1.).abs());
            }
        }
        if n >= 20 {
            println!(
                "{:32} {n:5} {:6.1}% {:6.1}% {:6.1}%",
                format!("{} {}", market.1, market.2),
                100. * half(old.clone()),
                100. * half(new.clone()),
                100. * hits as f64 / n as f64
            );
        }
        before.extend(old);
        after.extend(new);
        inside += hits;
        rated += n;
    }
    for (name, misses) in by {
        println!(
            "{name:32} {:5} {:6.1}% off, {:+.1}% too high",
            misses.len(),
            100. * half(misses.iter().map(|m| m.abs()).collect()),
            100. * half(misses.clone())
        );
    }
    let far = |v: &[f64]| 100. * v.iter().filter(|e| **e > 0.3).count() as f64 / v.len() as f64;
    println!(
        "ALL {rated}: years {:.1}% (over 30% out: {:.1}%), engine {:.1}% (over 30% out: {:.1}%), inside {:.1}%, {time:?}",
        100. * half(before.clone()),
        far(&before),
        100. * half(after.clone()),
        far(&after),
        100. * inside as f64 / rated as f64
    );
    Ok(())
}
