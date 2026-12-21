use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};

pub type Attributes = BTreeMap<String, String>;
pub const FIELDS: [&str; 10] = [
    "Transmission",
    "Body style",
    "Fuel type",
    "Exterior colour",
    "Import history",
    "Seats",
    "Doors",
    "Cylinders",
    "Engine size",
    "Number of owners",
];

fn normalize(key: &str, raw: &str) -> String {
    let lower = if raw.chars().any(char::is_whitespace) {
        raw.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    } else {
        raw.to_lowercase()
    };
    let value = match key {
        "Transmission" => match lower.as_str() {
            "auto" | "automatic" => "automatic",
            "manual" | "manual transmission" => "manual",
            other => other,
        },
        "Exterior colour" => lower.strip_suffix(" exterior").unwrap_or(&lower),
        "Seats" | "Doors" | "Cylinders" | "Number of owners" | "Engine size" => {
            let compact = lower.replace([' ', ','], "");
            let suffixes: &[&str] = match key {
                "Seats" => &["seats", "seat"],
                "Doors" => &["doors", "door"],
                "Cylinders" => &["cylinders", "cylinder"],
                "Engine size" => &["cc"],
                _ => &["owners", "owner"],
            };
            let value = suffixes
                .iter()
                .find_map(|suffix| compact.strip_suffix(suffix))
                .unwrap_or(&compact);
            let digits = if key == "Number of owners" {
                value.strip_suffix('+').unwrap_or(value)
            } else {
                value
            };
            return if digits.parse::<u32>().is_ok() {
                value.to_owned()
            } else {
                String::new()
            };
        }
        _ => return lower,
    };
    value.into()
}

pub fn attributes(specs: &V, fuel: Option<&str>, engine: Option<&str>) -> Attributes {
    normalized(raw_attributes(|key| specs[key].as_str(), fuel, engine))
}

pub type RawAttributes<'a> = [Option<&'a str>; FIELDS.len()];

pub fn raw_attributes<'a>(
    get: impl Fn(&str) -> Option<&'a str>,
    fuel: Option<&'a str>,
    engine: Option<&'a str>,
) -> RawAttributes<'a> {
    FIELDS.map(|key| {
        get(key).or(match key {
            "Fuel type" => fuel,
            "Engine size" => engine,
            _ => None,
        })
    })
}

pub fn normalized(values: RawAttributes<'_>) -> Attributes {
    FIELDS
        .into_iter()
        .zip(values)
        .filter_map(|(key, raw)| {
            let value = normalize(key, raw?);
            (!value.is_empty()).then(|| (key.to_owned(), value))
        })
        .collect()
}

impl Filter {
    pub fn check_attributes(&self) -> Result<()> {
        for (key, value) in &self.attributes {
            ensure!(
                FIELDS.contains(&key.as_str())
                    && value.len() <= 80
                    && !normalize(key, value).is_empty(),
                "Invalid vehicle specification: {key}"
            );
        }
        Ok(())
    }
    pub fn accepts(&self, attrs: &Attributes) -> bool {
        self.attributes
            .iter()
            .all(|(k, v)| attrs.get(k).is_some_and(|a| *a == normalize(k, v)))
    }
    pub fn matches_model(&self, make: &str, model: &str, requested: &str) -> bool {
        requested.is_empty()
            || model.eq_ignore_ascii_case(requested)
            || model.eq_ignore_ascii_case(&vehicle::canonical(self.motorcycle(), make, requested))
    }
    fn covers(&self, make: &str, model: &str) -> bool {
        self.make
            .as_deref()
            .is_none_or(|m| m.is_empty() || vehicle::compact(m).eq_ignore_ascii_case(make))
            && {
                let matches = |m: &str| self.matches_model(make, model, m);
                match &self.model {
                    V::Null => true,
                    V::String(m) => matches(m),
                    V::Array(ms) => {
                        ms.iter().all(V::is_string)
                            && ms.iter().any(|m| m.as_str().is_some_and(matches))
                    }
                    _ => false,
                }
            }
    }
}

pub fn searches() -> Result<Vec<Filter>> {
    let cfg = config(settings::file("searches")?)?;
    let list: Vec<Filter> =
        serde_json::from_value(cfg.get("filter_sets").cloned().unwrap_or(json!([])))?;
    for f in &list {
        f.check_attributes()?;
    }
    Ok(list)
}

fn covering<'a>(
    searches: &'a [Filter],
    bike: bool,
    make: &'a str,
    model: &'a str,
) -> impl Iterator<Item = &'a Filter> {
    searches.iter().filter(move |f| {
        f.motorcycle() == bike
            && (if bike {
                f.make
                    .as_deref()
                    .is_none_or(|m| m.is_empty() || vehicle::compact(m).eq_ignore_ascii_case(make))
            } else {
                f.covers(make, model)
            })
    })
}

// The highest price any search collects for a market, or None when one of them
// has no limit. A median cannot see vehicles above it.
pub fn ceiling(searches: &[Filter], bike: bool, make: &str, model: &str) -> Option<i64> {
    covering(searches, bike, make, model)
        .map(|f| f.max_price)
        .reduce(|a, b| a.zip(b).map(|(a, b)| a.max(b)))
        .flatten()
}
#[test]
fn a_ceiling_needs_every_covering_search_to_have_one() {
    let ceiling = |rows| {
        let searches: Vec<Filter> = serde_json::from_value(rows).unwrap();
        ceiling(&searches, false, "Mazda", "MX5")
    };
    let capped = json!({"make":"mazda","model":"mx-5","max_price":8000});
    let wider = json!({"make":"mazda","max_price":25000});
    let open = json!({"make":"mazda","model":"mx-5"});
    let other = json!({"make":"bmw","max_price":90000});
    assert_eq!(ceiling(json!([capped, other])), Some(8000));
    assert_eq!(ceiling(json!([capped, wider])), Some(25000));
    assert_eq!(ceiling(json!([capped, open])), None);
    assert_eq!(ceiling(json!([other])), None);
}

// Search specifications control the visible market. Keep the raw observations
// for expiry, cache reuse and immediate re-filtering when a rule changes.
pub fn tracked(
    searches: &[Filter],
    bike: bool,
    make: &str,
    model: &str,
    attrs: &Attributes,
) -> bool {
    let mut covered = false;
    for f in covering(searches, bike, make, model) {
        covered = true;
        if f.accepts(attrs) {
            return true;
        }
    }
    !covered
}

type Groups = HashMap<(bool, String, String, Attributes), Vec<String>>;
// Shared only within one evaluation, so changed searches cannot leave stale attributes.
#[derive(Default)]
pub struct Eligibility {
    vehicles: [Option<Groups>; 2],
    last: Option<(Filter, HashSet<String>)>,
}
impl Eligibility {
    pub fn eligible(
        &mut self,
        c: &Connection,
        rule: &Filter,
        searches: &[Filter],
    ) -> Result<Option<&HashSet<String>>> {
        rule.check_attributes()?;
        let bike = rule.motorcycle();
        let slot = &mut self.vehicles[usize::from(bike)];
        if rule.attributes.is_empty()
            && searches
                .iter()
                .all(|s| s.motorcycle() != bike || s.attributes.is_empty())
        {
            if rule.engine_size_min.is_none() && rule.engine_size_max.is_none() {
                return Ok(None);
            }
            // An engine-only rule does not need any specification JSON or model grouping.
            if self.last.as_ref().is_none_or(|(f, _)| {
                f.vehicle_type != rule.vehicle_type
                    || f.engine_size_min != rule.engine_size_min
                    || f.engine_size_max != rule.engine_size_max
                    || !f.attributes.is_empty()
            }) {
                let mut st=c.prepare_cached("SELECT listing_id FROM listings WHERE vehicle_type=?1 AND expired_at IS NULL AND price>0 AND engine_cc BETWEEN ?2 AND ?3")?;
                let ids = st
                    .query_map(
                        params![
                            rule.vehicle_type.as_str(),
                            rule.engine_size_min.unwrap_or(0),
                            rule.engine_size_max.unwrap_or(u32::MAX)
                        ],
                        |r| r.get(0),
                    )?
                    .collect::<rusqlite::Result<HashSet<String>>>()?;
                self.last = Some((rule.clone(), ids));
            }
            return Ok(self.last.as_ref().map(|(_, ids)| ids));
        }
        if slot.is_none() {
            let mut query=c.prepare("SELECT listing_id,canonical_make,canonical_model,specs,fuel,engine FROM listings WHERE vehicle_type=? AND expired_at IS NULL AND price>0 AND make IS NOT NULL AND model IS NOT NULL")?;
            let mut rows = query.query([rule.vehicle_type.as_str()])?;
            let mut vehicles = Groups::new();
            while let Some(r) = rows.next()? {
                let make: String = r.get(1)?;
                let model: String = r.get(2)?;
                let data: V = r
                    .get::<_, Option<String>>(3)?
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                let attrs = attributes(
                    &data,
                    r.get::<_, Option<String>>(4)?.as_deref(),
                    r.get::<_, Option<String>>(5)?.as_deref(),
                );
                vehicles
                    .entry((bike, make, model, attrs))
                    .or_default()
                    .push(r.get(0)?);
            }
            vehicles.retain(|(bike, make, model, attrs), _| {
                tracked(searches, *bike, make, model, attrs)
            });
            *slot = Some(vehicles);
        }
        // Only these fields affect eligibility. Keep one set to bound memory across many rules.
        if self.last.as_ref().is_none_or(|(f, _)| {
            f.vehicle_type != rule.vehicle_type
                || f.engine_size_min != rule.engine_size_min
                || f.engine_size_max != rule.engine_size_max
                || f.make != rule.make
                || f.model != rule.model
                || f.attributes != rule.attributes
        }) {
            let needed: Attributes = rule
                .attributes
                .iter()
                .map(|(k, v)| (k.clone(), normalize(k, v)))
                .collect();
            let ids = slot
                .iter()
                .flatten()
                .filter(|((bike, make, model, attrs), _)| {
                    let cc = attrs.get("Engine size").and_then(|n| n.parse::<u32>().ok());
                    *bike == rule.motorcycle()
                        && rule
                            .engine_size_min
                            .is_none_or(|min| cc.is_some_and(|v| v >= min))
                        && rule
                            .engine_size_max
                            .is_none_or(|max| cc.is_some_and(|v| v <= max))
                        && rule.covers(make, model)
                        && needed.iter().all(|(k, v)| attrs.get(k) == Some(v))
                })
                .flat_map(|(_, ids)| ids.iter().cloned())
                .collect();
            self.last = Some((rule.clone(), ids));
        }
        Ok(self.last.as_ref().map(|(_, ids)| ids))
    }
}

#[test]
fn normalized_and_missing() {
    let f:Filter=serde_json::from_value(json!({"make":"mazda","model":"mx-5","attributes":{"Transmission":"manual","Engine size":"1597","Exterior colour":"red","Seats":"2"}})).unwrap();
    let mut attrs = attributes(
        &json!({"Transmission":"Manual","Engine size":"1,597 cc","Exterior colour":"Red exterior","Seats":"2 seats"}),
        None,
        None,
    );
    assert!(f.accepts(&attrs));
    assert_eq!(normalize("Engine size", "1.6L"), "");
    assert_eq!(normalize("Number of owners", "5+ owners"), "5+");
    attrs.remove("Transmission");
    assert!(!f.accepts(&attrs));
    assert!(!tracked(
        std::slice::from_ref(&f),
        false,
        "Mazda",
        "MX-5",
        &attrs
    ));
    assert!(tracked(
        std::slice::from_ref(&f),
        false,
        "BMW",
        "i8",
        &attrs
    ));
    assert!(tracked(
        &[f, Filter::default()],
        false,
        "Mazda",
        "mx-5",
        &attrs
    ));
}
