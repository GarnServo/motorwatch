use super::*;
use serde::de::DeserializeOwned;
use std::sync::atomic::AtomicBool;

static MCP: AtomicBool = AtomicBool::new(false);

pub fn init_mcp() -> Result<()> {
    MCP.store(config(Section::Mcp.file())? == true, Ordering::Release);
    Ok(())
}

pub fn mcp_enabled() -> bool {
    MCP.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Section {
    Searches,
    Alerts,
    Schedule,
    Mcp,
}

impl Section {
    fn file(self) -> &'static str {
        match self {
            Self::Searches => "searches.json",
            Self::Alerts => "alerts.json",
            Self::Mcp => "mcp.json",
            Self::Schedule => "schedule.json",
        }
    }
}

pub fn file(key: &str) -> Result<&'static str> {
    Ok(match key {
        "searches" => Section::Searches,
        "alerts" => Section::Alerts,
        "schedule" => Section::Schedule,
        _ => anyhow::bail!("Unknown setting"),
    }
    .file())
}

#[derive(Hash, Serialize)]
pub struct Settings {
    mcp: V,
    searches: V,
    alerts: V,
    schedule: V,
    attribute_fields: [&'static str; filters::FIELDS.len()],
}

impl Settings {
    fn section(&self, key: Section) -> &V {
        match key {
            Section::Searches => &self.searches,
            Section::Alerts => &self.alerts,
            Section::Mcp => &self.mcp,
            Section::Schedule => &self.schedule,
        }
    }
}

fn load_section(key: Section, default: impl FnOnce() -> V) -> Result<V> {
    let content = config(key.file())?;
    Ok(if content.is_null() {
        default()
    } else {
        content
    })
}

pub fn load() -> Result<Settings> {
    Ok(Settings {
        mcp: json!(mcp_enabled()),
        searches: load_section(
            Section::Searches,
            || json!({"filter_sets": [], "max_pages": 10}),
        )?,
        alerts: load_section(Section::Alerts, || json!([]))?,
        schedule: load_section(Section::Schedule, || json!({}))?,
        attribute_fields: filters::FIELDS,
    })
}

// Retain the original document shape so sparse fields and extension data survive edits.
struct Document<T> {
    content: V,
    parsed: T,
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Document<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let content = V::deserialize(deserializer)?;
        let parsed = serde_json::from_value(content.clone())
            .map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(Self { content, parsed })
    }
}

#[derive(Deserialize)]
struct SearchSettings {
    filter_sets: Vec<Filter>,
    max_pages: u64,
}

#[derive(Deserialize)]
#[serde(tag = "key", rename_all = "lowercase")]
enum Mutation {
    Mcp {
        previous: V,
        value: bool,
    },
    Searches {
        previous: V,
        value: Document<SearchSettings>,
    },
    Alerts {
        previous: V,
        value: Document<Vec<Filter>>,
    },
    Schedule {
        previous: V,
        value: Document<schedule::Plan>,
    },
}

impl Mutation {
    fn update(self, settings: &mut Settings) -> Result<Section> {
        let (key, previous) = match &self {
            Self::Mcp { previous, .. } => (Section::Mcp, previous),
            Self::Searches { previous, .. } => (Section::Searches, previous),
            Self::Alerts { previous, .. } => (Section::Alerts, previous),
            Self::Schedule { previous, .. } => (Section::Schedule, previous),
        };
        ensure!(
            settings.section(key) == previous,
            "Settings changed. Reload before editing."
        );
        match self {
            Self::Mcp { value, .. } => settings.mcp = json!(value),
            Self::Searches { value, .. } => {
                ensure!(
                    (1..=100).contains(&value.parsed.max_pages),
                    "Use 1–100 pages"
                );
                validate_filters(&value.parsed.filter_sets)?;
                settings.searches = value.content;
            }
            Self::Alerts { value, .. } => {
                validate_filters(&value.parsed)?;
                settings.alerts = value.content;
            }
            Self::Schedule { value, .. } => {
                value.parsed.scraper.validate_edit()?;
                value.parsed.mailer.validate_edit()?;
                settings.schedule = value.content;
            }
        }
        Ok(key)
    }
}

fn validate_filters(filters: &[Filter]) -> Result<()> {
    let mut names = std::collections::HashSet::new();
    for f in filters {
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

pub fn save(req: &mut tiny_http::Request) -> Result<Settings> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Settings too large")?;
    let mutation: Mutation = serde_json::from_slice(&buf)?;
    let mut settings = load()?;
    let key = mutation.update(&mut settings)?;
    persist(&settings, key)?;
    Ok(settings)
}

fn persist(settings: &Settings, key: Section) -> Result<()> {
    let name = key.file();
    let tmp = path(&format!("{name}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(settings.section(key))?)?;
    fs::rename(tmp, path(name))?;
    if key == Section::Mcp {
        MCP.store(settings.mcp == true, Ordering::Release);
    }
    if key == Section::Searches {
        browse::SEARCH_EPOCH.fetch_add(1, Ordering::Release);
    }
    Ok(())
}

#[test]
fn reject_invalid_filters() {
    let reject =
        |rows| validate_filters(&serde_json::from_value::<Vec<Filter>>(rows).unwrap()).is_err();
    assert!(reject(json!([{"name":"a","min_price":2,"max_price":1}])));
    assert!(!reject(json!([{"name":"a","model":["i8","i3"]}])));
    assert!(file("../.env").is_err());
}

#[test]
fn edits_preserve_config_content_and_check_previous() -> Result<()> {
    let mut settings = Settings {
        mcp: json!(false),
        searches: json!({"filter_sets": [], "max_pages": 10}),
        alerts: json!([]),
        schedule: json!({}),
        attribute_fields: filters::FIELDS,
    };
    let value = json!([{"name": "i8", "model": ["i8"], "future_field": "retained"}]);
    let request = json!({"key": "alerts", "previous": [], "value": value});
    let mutation: Mutation = serde_json::from_value(request.clone())?;
    mutation.update(&mut settings)?;
    assert_eq!(settings.alerts, value);
    assert!(
        serde_json::from_value::<Mutation>(request)?
            .update(&mut settings)
            .is_err()
    );
    assert!(serde_json::from_value::<Mutation>(json!({"key": "alerts", "value": []})).is_err());
    assert!(
        serde_json::from_value::<Mutation>(json!({"key": "alerts", "previous": [], "value": {}}))
            .is_err()
    );
    let legacy = json!({"enabled":false,"hour":18,"minute":0,"filter_names":[]});
    let value = json!({"scraper":legacy, "mailer":{"rows":[]}, "future_field":true});
    serde_json::from_value::<Mutation>(json!({"key":"schedule","previous":{},"value":value}))?
        .update(&mut settings)?;
    assert_eq!(settings.schedule, value);
    Ok(())
}

pub fn add_search(rule: V) -> Result<()> {
    let mut s = load()?;
    let rules = s.searches["filter_sets"]
        .as_array_mut()
        .context("Invalid searches")?;
    rules.push(rule);
    validate_filters(&serde_json::from_value::<Vec<Filter>>(V::Array(
        rules.clone(),
    ))?)?;
    check_edit_size(&s.searches)?;
    persist(&s, Section::Searches)?;
    browse::EPOCH.fetch_add(1, Ordering::Release);
    Ok(())
}

// Dashboard edits send both the previous and updated section in a 64 KiB request.
fn check_edit_size(section: &V) -> Result<()> {
    ensure!(
        serde_json::to_vec(section)?.len() <= 32000,
        "Settings too large to edit in the dashboard"
    );
    Ok(())
}

fn schedule_row(job: &mut V, rules: &[V], row: V) -> Result<()> {
    // Preserve daily jobs from installations predating per-rule schedules.
    if !job["rows"].is_array() {
        let mut rows = vec![];
        if job["enabled"] == true {
            for rule in rules {
                let name = &rule["name"];
                if job["filter_names"]
                    .as_array()
                    .is_none_or(|a| a.is_empty() || a.contains(name))
                {
                    rows.push(
                        json!({"name":name,"interval":1440,"hour":job["hour"].as_u64().unwrap_or(0),
                        "minute":job["minute"].as_u64().unwrap_or(0),"channels":notify::CHANNELS}),
                    );
                }
            }
        }
        *job = json!({"rows":rows});
    }
    let rows = job["rows"].as_array_mut().unwrap();
    rows.retain(|r| r["name"] != row["name"]);
    rows.push(row);
    Ok(())
}

pub fn subscribe(
    name: &str,
    channel: &str,
    interval: u32,
    hour: u32,
    minute: u32,
    discount: Option<f64>,
) -> Result<()> {
    let mut s = load()?;
    let searches = s.searches["filter_sets"]
        .as_array()
        .context("Invalid searches")?;
    let mut rule = searches
        .iter()
        .find(|r| r["name"] == name)
        .context("Unknown search")?
        .clone();
    let alerts = s.alerts.as_array_mut().context("Invalid alerts")?;
    ensure!(
        !alerts.iter().any(|r| r["name"] == name),
        "Alert already exists. Edit it in Motorwatch."
    );
    rule["all_matches"] = json!(discount.is_none());
    rule["min_discount"] = json!(discount);
    let row =
        json!({"name":name,"interval":interval,"hour":hour,"minute":minute,"channels":[channel]});
    schedule_row(&mut s.schedule["scraper"], searches, row.clone())?;
    schedule_row(&mut s.schedule["mailer"], alerts, row)?;
    alerts.push(rule);
    validate_filters(&serde_json::from_value::<Vec<Filter>>(s.alerts.clone())?)?;
    let plan: schedule::Plan = serde_json::from_value(s.schedule.clone())?;
    plan.scraper.validate_edit()?;
    plan.mailer.validate_edit()?;
    check_edit_size(&s.alerts)?;
    check_edit_size(&s.schedule)?;
    // Publish routing first so a new alert can never default to all channels.
    persist(&s, Section::Schedule)?;
    browse::EPOCH.fetch_add(1, Ordering::Release);
    persist(&s, Section::Alerts)
        .context("Schedule saved but alert write failed. Retry or review Schedule.")
}

#[test]
fn keeps_legacy_daily_routes() -> Result<()> {
    let mut job = json!({"enabled":true,"hour":8,"minute":30,"filter_names":["old"]});
    schedule_row(
        &mut job,
        &[json!({"name":"old"}), json!({"name":"manual"})],
        json!({"name":"new"}),
    )?;
    assert_eq!(job["rows"][0]["interval"], 1440);
    assert_eq!(job["rows"][0]["channels"], json!(notify::CHANNELS));
    assert_eq!(job["rows"].as_array().unwrap().len(), 2);
    Ok(())
}
