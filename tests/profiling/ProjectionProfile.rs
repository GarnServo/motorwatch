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
    let page = index.summaries(&c,&index.matches[..10])?;
    let bytes = black_box(serde_json::to_vec(&page)?).len();
    let summary_elapsed = summary_started.elapsed();
    eprintln!("AUDIT step_only={projection_elapsed:?} load={load_elapsed:?} reprice={reprice_elapsed:?} select={select_elapsed:?} ten_summaries_json={summary_elapsed:?} bytes={bytes}");

    // Isolate retrieval and decoding from the common comparison and JSON work.
    // The array offset restores the browse order independently of the query plan.
    for n in [10, 50, 100] {
        let ids = index.matches.iter().take(n).map(|&i|index.row_id(i)).collect::<Vec<_>>();
        let fields = "title,photo,location,date_scraped,fuel,engine,
            CASE WHEN json_valid(specs) THEN json_extract(specs,'$.Transmission') END,
            expired_at,relisted_as,listed_as";
        let mut single = c.prepare(&format!("SELECT {fields} FROM listings WHERE listing_id=?"))?;
        let mut batch = c.prepare(&format!("SELECT {fields},j.key FROM json_each(?) j JOIN listings ON listing_id=j.value"))?;
        let decode = |r:&rusqlite::Row<'_>| (0..10).map(|k|r.get::<_,Option<String>>(k)).collect::<rusqlite::Result<Vec<_>>>();
        let mut samples = [Vec::new(),Vec::new()];
        for round in 0..31 {
            let mut expected = None;
            for mode in [round%2,1-round%2] {
                let started = Instant::now();
                let result = if mode==0 {
                    ids.iter().map(|id|single.query_row([id],decode)).collect::<rusqlite::Result<Vec<_>>>()?
                } else {
                    let mut page=vec![Vec::new();n];
                    let mut cursor=batch.query([serde_json::to_string(&ids)?])?;
                    while let Some(r)=cursor.next()? { page[r.get::<_,usize>(10)?]=decode(r)?; }
                    page
                };
                if round>0 {samples[mode].push(started.elapsed().as_micros());}
                assert_eq!(expected.get_or_insert_with(||result.clone()),&result);
            }
        }
        for sample in &mut samples {sample.sort_unstable();}
        eprintln!("AUDIT rows={n} median_us point={} batch={}",samples[0][15],samples[1][15]);
    }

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

#[test]
fn audit_projection_restart() -> Result<()> {
    use std::time::Instant;
    let path = std::env::temp_dir().join("projection-probe.db");
    let c = Connection::open(&path)?;
    init(&c)?;
    c.execute_batch("WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i<100000)
        INSERT INTO listings(listing_id,title,price,make,model,url,date_scraped,specs,listed_as)
        SELECT i,'Example '||i,1000+(i*131)%9000,CASE WHEN i%5=0 THEN 'Yamaha' ELSE 'Mazda' END,
        'Model'||(i%500),CASE WHEN i%5=0 THEN 'https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/' ELSE 'car/' END||i,
        '2026-01-01',json_object('Transmission','Manual','Engine size','321 cc','Style','Sport','Number plate','ID'||i),
        'classifieds' FROM ids;")?;
    let bytes = |db: &Connection| db.query_row("SELECT page_count*page_size FROM pragma_page_count,pragma_page_size", [], |r| r.get::<_, i64>(0));
    let before = bytes(&c)?;
    let build = Instant::now();
    // The catalogue allocates stable identities, independent of row position or display order.
    c.execute_batch("BEGIN;
        CREATE TABLE markets(id INTEGER PRIMARY KEY,kind TEXT,brand TEXT,model TEXT,UNIQUE(kind,brand,model));
        INSERT OR IGNORE INTO markets(kind,brand,model)
            SELECT vehicle_type,canonical_make,canonical_model FROM listings;
        CREATE TABLE projected AS SELECT listing_id,title,make,l.model,location,price,year,kilometres,specs,
            fuel,engine,expired_at,relisted_as,listed_as,date_scraped,vehicle_type,style,lams,engine_hours,photo,m.id AS market_id
            FROM listings l JOIN markets m ON m.kind=l.vehicle_type AND m.brand=l.canonical_make AND m.model=l.canonical_model;
        CREATE UNIQUE INDEX projected_id ON projected(listing_id);
        COMMIT;")?;
    eprintln!("AUDIT persisted build={:?} extra_bytes={}",build.elapsed(),bytes(&c)?-before);
    drop(c);
    let mut expected = None;
    for projected in [false,true,true,false] {
        let db = Connection::open(&path)?;
        if projected {db.execute_batch("CREATE TEMP VIEW listings AS SELECT * FROM projected")?;}
        let t = Instant::now();
        let mut cache = Cache::default();
        let mut results = vec![];
        for kind in ["car","motorcycle"] {
            results.push(cache.read(&db,"/api/browse",json!({"scope":{"vehicle_type":kind},"tab":"All","size":100}))?);
        }
        eprintln!("AUDIT reopen projected={projected} elapsed={:?}",t.elapsed());
        assert_eq!(expected.get_or_insert_with(||results.clone()),&results);
        let index = cache.index.as_ref().unwrap();
        assert_eq!((index.rows.len(),index.models.len()),(100000,500));
    }
    let db = Connection::open(&path)?;
    let identity = || db.query_row("SELECT market_id FROM projected WHERE listing_id='5'",[],|r|r.get::<_,i64>(0));
    let id = identity()?;
    db.execute_batch("UPDATE projected SET price=1234,date_scraped='2030' WHERE listing_id='5';
        DELETE FROM projected WHERE listing_id='4';")?;
    assert_eq!(identity()?,id);
    Ok(())
}
