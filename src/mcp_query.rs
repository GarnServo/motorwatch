//! Only fixed predicates enter SQL. Bind all client values separately.
use super::*;

pub fn read(c: &Connection, args: &V, summary: bool) -> Result<V> {
    let f: Filter = serde_json::from_value(args.clone())?;
    f.check_attributes()?;
    let mut sql=String::from("SELECT listing_id,title,make,model,year,price,kilometres,location,url,specs,fuel,engine,expired_at,date_scraped
        FROM listings WHERE listing_id > ? AND vehicle_type=?");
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
    if !summary {
        sql.push_str(" ORDER BY listing_id");
    }
    let fields = args["fields"].as_array();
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
    let match_engine = f.engine_size_min.is_some() || f.engine_size_max.is_some();
    let need_specs = match_engine
        || !f.attributes.is_empty()
        || (!summary && fields.is_none_or(|a| a.iter().any(|k| k == "transmission")));
    while let Some(r) = rows.next()? {
        let text = |i: usize| r.get::<_, Option<String>>(i);
        let specs: V = if need_specs {
            r.get_ref(9)?
                .as_str()
                .ok()
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default()
        } else {
            V::Null
        };
        if !f.attributes.is_empty() || match_engine {
            let attrs = filters::attributes(&specs, text(10)?.as_deref(), text(11)?.as_deref());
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
        let price = r.get::<_, Option<i64>>(5)?;
        let kilometres = r.get::<_, Option<i64>>(6)?;
        if summary {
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
        let mut item = json!({"id":text(0)?,"title":text(1)?,"make":text(2)?,"model":text(3)?,
            "year":r.get::<_,Option<i64>>(4)?,"price":price,"kilometres":kilometres,"location":text(7)?,"url":text(8)?,
            "transmission":specs["Transmission"],"expired_at":text(12)?,"scraped":text(13)?});
        if let Some(keys) = fields {
            item.as_object_mut()
                .unwrap()
                .retain(|key, _| key == "id" || keys.iter().any(|k| k == key));
        }
        items.push(item);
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
