use super::*;
use std::io::Read;

pub fn file(key: &str) -> Result<&'static str> {
    Ok(match key {
        "searches" => "searches.json",
        "alerts" => "alerts.json",
        "schedule" => "schedule.json",
        _ => anyhow::bail!("Unknown setting"),
    })
}

pub fn load() -> Result<V> {
    let mut out = json!({});
    for key in ["searches", "alerts", "schedule"] {
        let data = config(file(key)?)?;
        out[key] = if data.is_null() {
            match key {
                "searches" => json!({"filter_sets":[],"max_pages":10}),
                "alerts" => json!([]),
                _ => json!({}),
            }
        } else {
            data
        };
    }
    out["attribute_fields"] = json!(filters::FIELDS);
    Ok(out)
}

fn validate(key: &str, data: &V) -> Result<()> {
    if key == "schedule" {
        for job in ["scraper", "mailer"] {
            let s = &data[job];
            if s["rows"].is_array() {
                serde_json::from_value::<schedule::Job>(s.clone())?.validate()?;
                continue;
            }
            ensure!(
                s["enabled"].is_boolean()
                    && s["hour"].as_u64().is_some_and(|n| n < 24)
                    && s["minute"].as_u64().is_some_and(|n| n < 60),
                "Invalid time"
            );
            let _: Vec<String> = serde_json::from_value(s["filter_names"].clone())?;
        }
        return Ok(());
    }
    let rows = if key == "searches" {
        ensure!(
            data["max_pages"]
                .as_u64()
                .is_some_and(|n| (1..=100).contains(&n)),
            "Use 1–100 pages"
        );
        &data["filter_sets"]
    } else {
        data
    };
    let filters: Vec<Filter> = serde_json::from_value(rows.clone())?;
    let mut names = std::collections::HashSet::new();
    for f in &filters {
        ensure!(
            !f.name.trim().is_empty() && names.insert(&f.name),
            "Give each rule a unique name"
        );
        ensure!(
            !matches!((f.min_price,f.max_price),(Some(a),Some(b)) if a>b),
            "Minimum price exceeds maximum"
        );
        f.check_attributes()?;
        for model in f.models()? {
            scrape::search(f, model, 1)?;
        }
    }
    Ok(())
}
pub fn save(req: &mut tiny_http::Request) -> Result<V> {
    ensure!(
        req.headers()
            .iter()
            .any(|h| h.field.equiv("X-Local-Run") && h.value.as_str() == "1"),
        "Missing local header"
    );
    let mut buf = vec![];
    req.as_reader().take(65537).read_to_end(&mut buf)?;
    ensure!(buf.len() <= 65536, "Settings too large");
    let v: V = serde_json::from_slice(&buf)?;
    let key = v["key"].as_str().context("Missing key")?;
    let name = file(key)?;
    ensure!(
        load()?[key] == v["previous"],
        "Settings changed. Reload before editing."
    );
    validate(key, &v["value"])?;
    let tmp = path(&format!("{name}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(&v["value"])?)?;
    fs::rename(tmp, path(name))?;
    load()
}

#[test]
fn reject_invalid_filters() {
    assert!(validate("alerts", &json!([{"name":"a","min_price":2,"max_price":1}])).is_err());
    assert!(validate("alerts", &json!([{"name":"a","model":["i8","i3"]}])).is_ok());
    assert!(file("../.env").is_err());
}
