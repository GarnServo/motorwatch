#[test]
fn audit_projection() -> Result<()> {
    use std::hint::black_box;
    use std::time::Instant;

    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch(
        "WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<250000)
         INSERT INTO listings(listing_id,title,price,kilometres,year,make,model,url,date_scraped,location,specs,listed_as)
         SELECT i,'BMW Example '||i,10000+((i*7919)%10001),10000+i,2019,'BMW','Model'||(i%20),
         'https://www.trademe.co.nz/a/motors/cars/bmw/example/listing/'||i,datetime('now'),'Auckland',
         json_object('Transmission','Manual','Body style','Sedan','Fuel type','Petrol'),'classifieds' FROM ids;",
    )?;

    // Keep this projection in sync with Index::load: the comparison isolates
    // SQLite stepping from all index construction work.
    let projection = Instant::now();
    let mut stmt = c.prepare("SELECT listing_id,title,make,model,location,price,year,kilometres,specs,fuel,engine,expired_at,relisted_as,listed_as,date_scraped,vehicle_type,style,lams,engine_hours FROM listings NOT INDEXED")?;
    let mut rows = stmt.query([])?;
    let mut stepped = 0usize;
    while rows.next()?.is_some() {
        stepped += 1;
    }
    let projection_elapsed = projection.elapsed();
    assert_eq!(stepped, 250_000);

    let load_started = Instant::now();
    let mut index = Index::load(&c, None)?;
    let load_elapsed = load_started.elapsed();
    assert_eq!(index.rows.len(), 250_000);

    let repricing_started = Instant::now();
    index.reprice(MarketScope::default(), None);
    let reprice_elapsed = repricing_started.elapsed();
    let mut args = BrowseFilter { tab: Tab::Active, ..BrowseFilter::default() };
    let select_started = Instant::now();
    index.select(args.clone());
    let select_elapsed = select_started.elapsed();

    let summary_started = Instant::now();
    let page = index
        .matches
        .iter()
        .take(10)
        .map(|&i| index.summary(&c, &index.rows[i]))
        .collect::<Result<Vec<_>>>()?;
    let bytes = black_box(serde_json::to_vec(&page)?).len();
    let summary_elapsed = summary_started.elapsed();
    eprintln!("AUDIT step_only={projection_elapsed:?} load={load_elapsed:?} reprice={reprice_elapsed:?} select={select_elapsed:?} ten_summaries_json={summary_elapsed:?} bytes={bytes}");

    // Hold sort order and all filters fixed. A null q forces a full text scan
    // with no extra sort. Equal row positions on this index imply equal IDs.
    let term = "bmw example 250000";
    let mut incremental = Duration::ZERO;
    let mut forced = Duration::ZERO;
    for n in 1..=term.len() {
        let q = &term[..n];
        args.q = q.to_owned();
        let started = Instant::now();
        index.select(args.clone());
        incremental += started.elapsed();
        let positions = index.matches.clone();
        let groups = index.groups.clone();
        index.query.as_mut().unwrap().q.clear();
        let started = Instant::now();
        index.select(args.clone());
        forced += started.elapsed();
        assert_eq!(positions, index.matches, "prefix {q}");
        assert_eq!(groups, index.groups, "group counts for prefix {q}");
    }
    assert_eq!(index.matches.len(), 1);
    eprintln!(
        "AUDIT prefixes={} incremental={incremental:?} forced={forced:?}",
        term.len()
    );

    // Isolated controls, not additive phases. The dense load parses only
    // once. Unique plates defeat the adjacent-specification shortcut.
    let mut specs = c.prepare(
        "SELECT json_set(specs,'$.Number plate',listing_id) FROM listings LIMIT 10000",
    )?;
    let raw = specs
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let start = Instant::now();
    let parsed = raw
        .iter()
        .map(|s| serde_json::from_str::<V>(s))
        .collect::<serde_json::Result<Vec<_>>>()?;
    let parse = start.elapsed();
    let start = Instant::now();
    for value in &parsed {
        black_box(filters::attributes(value, None, None));
    }
    eprintln!(
        "AUDIT unique_specs={} parse={parse:?} normalize={:?}",
        parsed.len(),
        start.elapsed()
    );
    Ok(())
}
