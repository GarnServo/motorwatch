//! Only fixed predicates enter SQL. Bind all client values separately.
use super::*;

pub fn read(c: &Connection, args: &V, summary: bool) -> Result<V> {
    let f: Filter = serde_json::from_value(args.clone())?;
    f.check_attributes()?;
    let mut sql = String::from(" FROM listings WHERE listing_id > ? AND vehicle_type=?");
    let after = args["after"].as_str().unwrap_or("");
    let kind_name = f.vehicle_type.as_str();
    let make = f.make.as_deref().map(vehicle::compact);
    let kind = f.kind();
    let mut values: Vec<&dyn rusqlite::ToSql> = vec![&after, &kind_name];
    if args["include_expired"] != true {
        sql.push_str(" AND expired_at IS NULL");
    }
    if make.as_ref().is_some_and(|m| !m.is_empty()) {
        sql.push_str(" AND canonical_make=? COLLATE NOCASE");
        values.push(&make);
    }
    let models: Vec<_> = f
        .models()?
        .into_iter()
        .map(|m| vehicle::canonical(f.motorcycle(), make.as_deref().unwrap_or(""), m))
        .collect();
    if !models.iter().any(|m| m.is_empty()) {
        sql.push_str(" AND canonical_model COLLATE NOCASE IN (");
        for (i, model) in models.iter().enumerate() {
            if i > 0 {
                sql.push(',');
            }
            sql.push('?');
            values.push(model);
        }
        sql.push(')');
    }
    for (value, predicate) in [
        (&f.min_price, " AND price>=?"),
        (&f.max_price, " AND price<=?"),
        (&f.max_kms, " AND kilometres<=?"),
        (&f.year_min, " AND year>=?"),
        (&f.year_max, " AND year<=?"),
        (&f.region_id, " AND region_id=?"),
    ] {
        if value.is_some() {
            sql.push_str(predicate);
            values.push(value);
        }
    }
    if kind.is_some() {
        sql.push_str(" AND listed_as=?");
        values.push(&kind);
    }
    let fields = args["fields"].as_array();
    let match_engine = f.engine_size_min.is_some() || f.engine_size_max.is_some();
    let filter_specs = match_engine || !f.attributes.is_empty();
    // Project only the two numeric columns for summaries. The same Rust fold
    // preserves rounding and validation across SQL and specification filters.
    let projection: Vec<_> = [
        ("id", "listing_id"),
        ("title", "title"),
        ("make", "make"),
        ("model", "model"),
        ("year", "year"),
        ("price", "price"),
        ("kilometres", "kilometres"),
        ("location", "location"),
        ("url", "url"),
        ("transmission", "specs"),
        ("condition", "specs"),
        ("expired_at", "expired_at"),
        ("scraped", "date_scraped"),
    ]
    .into_iter()
    .filter(|(key, _)| {
        if summary {
            matches!(*key, "price" | "kilometres")
        } else {
            *key == "id" || fields.is_none_or(|keys| keys.iter().any(|k| k == *key))
        }
    })
    .collect();
    let mut select: Vec<_> = projection.iter().map(|(_, col)| *col).collect();
    let mut specs_index = select.iter().position(|col| *col == "specs");
    if filter_specs && specs_index.is_none() {
        specs_index = Some(select.len());
        select.push("specs");
    }
    let details_index = select.len();
    if filter_specs {
        select.extend(["fuel", "engine"]);
    }
    let mut sql = format!("SELECT {}{sql}", select.join(","));
    if !summary {
        sql.push_str(" ORDER BY listing_id");
        if !filter_specs {
            sql.push_str(" LIMIT 26");
        }
    }
    let mut stmt = c.prepare_cached(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(values))?;
    let mut items: Vec<V> = vec![];
    let mut next = None;
    let mut count = 0u64;
    let mut priced = 0u64;
    let mut sum = 0f64;
    let mut low = i64::MAX;
    let mut high = 0;
    let mut kms = 0f64;
    let mut measured = 0u64;
    while let Some(r) = rows.next()? {
        let text = |i: usize| r.get::<_, Option<String>>(i);
        let specs: V = if let Some(index) = specs_index {
            r.get_ref(index)?
                .as_str()
                .ok()
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default()
        } else {
            V::Null
        };
        if filter_specs {
            let attrs = filters::attributes(
                &specs,
                text(details_index)?.as_deref(),
                text(details_index + 1)?.as_deref(),
            );
            if !f.accepts(&attrs) {
                continue;
            }
            if match_engine {
                let cc = attrs.get("Engine size").and_then(|n| n.parse::<u32>().ok());
                if f.engine_size_min.is_some_and(|n| cc.is_none_or(|v| v < n))
                    || f.engine_size_max.is_some_and(|n| cc.is_none_or(|v| v > n))
                {
                    continue;
                }
            }
        }
        if summary {
            let price = r.get::<_, Option<i64>>(0)?;
            let kilometres = r.get::<_, Option<i64>>(1)?;
            count += 1;
            if let Some(p) = price.filter(|v| *v > 0) {
                priced += 1;
                sum += p as f64;
                low = low.min(p);
                high = high.max(p);
            }
            if let Some(k) = kilometres {
                measured += 1;
                kms += k as f64;
            }
            continue;
        }
        if items.len() == 25 {
            next = Some(items[24]["id"].clone());
            break;
        }
        let mut item = serde_json::Map::new();
        for (index, (key, _)) in projection.iter().enumerate() {
            let value = match *key {
                "year" | "price" | "kilometres" => json!(r.get::<_, Option<i64>>(index)?),
                "transmission" => specs["Transmission"].clone(),
                "condition" => specs["Condition"].clone(),
                _ => json!(text(index)?),
            };
            item.insert((*key).to_owned(), value);
        }
        items.push(V::Object(item));
    }
    if summary {
        return Ok(
            json!({"count":count,"priced":priced,"min_price":(priced>0).then_some(low),
            "max_price":(priced>0).then_some(high),"mean_price":(priced>0).then(||(sum/priced as f64).round()),
            "mean_kms":(measured>0).then(||(kms/measured as f64).round())}),
        );
    }
    Ok(json!({"items":items,"next":next}))
}

#[test]
fn canonical_car_query_preserves_advertised_values() -> Result<()> {
    let c = Connection::open_in_memory()?;
    crate::init(&c)?;
    c.execute_batch("INSERT INTO listings(listing_id,make,model) VALUES('1','Auto Works','GT-R'),('2','Auto-Works','GT R'),('3','AutoWorks','GTR+'),('4','Other','GT-R');")?;
    let args = json!({"make":"autoworks","model":"gtr"});
    let matches = read(&c, &args, false)?;
    assert_eq!(matches["items"].as_array().unwrap().len(), 2);
    assert_eq!(matches["items"][0]["make"], "Auto Works");
    assert_eq!(matches["items"][0]["model"], "GT-R");
    assert_eq!(read(&c, &args, true)?["count"], 2);
    Ok(())
}

#[test]
fn projected_pages_keep_cursor_and_filter_before_limiting() -> Result<()> {
    let c = Connection::open_in_memory()?;
    crate::init(&c)?;
    c.execute_batch(
        "WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<55)
        INSERT INTO listings(listing_id,engine,specs)
        SELECT printf('%02d',i),CASE WHEN i>28 THEN '2000cc' ELSE '1000cc' END,
            json_object('Transmission','Manual') FROM seq;",
    )?;
    let first = read(&c, &json!({"fields":["title; SELECT 1"]}), false)?;
    assert_eq!(first["items"][0], json!({"id":"01"}));
    assert_eq!(first["next"], "25");
    let filtered = read(
        &c,
        &json!({"fields":["transmission"],"after":"25","engine_size_min":1500}),
        false,
    )?;
    assert_eq!(
        filtered["items"][0],
        json!({"id":"29","transmission":"Manual"})
    );
    assert_eq!(filtered["next"], "53");
    Ok(())
}

#[test]
fn projected_summary_keeps_nulls_rounding_and_large_integers() -> Result<()> {
    let c = Connection::open_in_memory()?;
    crate::init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,price,kilometres) VALUES
        ('a',0,-3),('b',NULL,0),('c',1,NULL),('d',2,NULL),('e',-12,NULL);",
    )?;
    assert_eq!(
        read(&c, &json!({}), true)?,
        json!({"count":5,"priced":2,"min_price":1,"max_price":2,"mean_price":2.0,"mean_kms":-2.0})
    );
    let empty = read(&c, &json!({"after":"e"}), true)?;
    assert_eq!(empty["count"], 0);
    assert_eq!(empty["mean_kms"], V::Null);
    c.execute(
        "UPDATE listings SET price=9223372036854775807 WHERE listing_id IN ('c','d')",
        [],
    )?;
    let large = read(&c, &json!({}), true)?;
    assert_eq!(large["max_price"], i64::MAX);
    assert_eq!(large["mean_price"], json!(i64::MAX as f64));
    Ok(())
}
