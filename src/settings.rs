use super::*;
use serde::de::DeserializeOwned;
use std::sync::atomic::AtomicBool;

static MCP: AtomicBool = AtomicBool::new(false);

#[path = "watch.rs"]
pub(super) mod watch;

fn search_index(enabled: bool) -> Result<()> {
    db()?.execute_batch(if enabled {
        "CREATE INDEX IF NOT EXISTS mcp_active_model ON listings(canonical_make COLLATE NOCASE,canonical_model COLLATE NOCASE,vehicle_type,listing_id) WHERE expired_at IS NULL"
    } else {
        "DROP INDEX IF EXISTS mcp_active_model"
    })?;
    Ok(())
}

pub fn init_mcp() -> Result<()> {
    watch::recover()?;
    let enabled = config(Section::Mcp.file())? == true;
    if enabled || path(Section::Mcp.file()).exists() {
        search_index(enabled)?;
    }
    MCP.store(enabled, Ordering::Release);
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

#[derive(Clone, Hash, Serialize)]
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
                validate_searches(&value.parsed.filter_sets)?;
                follow_rules(
                    &mut settings.schedule["scraper"],
                    list(&settings.searches["filter_sets"]),
                    list(&value.content["filter_sets"]),
                    json!({"interval":1440,"hour":18,"minute":0}),
                );
                settings.searches = value.content;
            }
            Self::Alerts { value, .. } => {
                validate_filters(&value.parsed)?;
                follow_rules(
                    &mut settings.schedule["mailer"],
                    list(&settings.alerts),
                    list(&value.content),
                    json!({"interval":1440,"hour":18,"minute":0,"channels":notify::CHANNELS}),
                );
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

fn list(rules: &V) -> &[V] {
    rules.as_array().map_or(&[], Vec::as_slice)
}

// Schedules refer to rules by name. Carry a rename across, drop rows for
// deleted rules and give each new rule a schedule so that it runs.
fn follow_rules(job: &mut V, before: &[V], after: &[V], default: V) {
    let named = |rules: &[V], name: &V| rules.iter().any(|r| r["name"] == *name);
    let changed: Vec<_> = before
        .iter()
        .zip(after)
        .filter(|(a, b)| a["name"] != b["name"])
        .collect();
    let renamed = match changed[..] {
        [(old, new)]
            if before.len() == after.len()
                && !named(after, &old["name"])
                && !named(before, &new["name"]) =>
        {
            Some((&old["name"], &new["name"]))
        }
        _ => None,
    };
    let added: Vec<_> = after
        .iter()
        .map(|r| &r["name"])
        .filter(|name| !named(before, name))
        .collect();
    if added.is_empty() && before.iter().all(|r| named(after, &r["name"])) {
        return;
    }
    let rows = schedule_rows(job, before);
    if let Some((old, new)) = renamed {
        rows.retain(|r| r["name"] != *new);
        for row in rows.iter_mut().filter(|r| r["name"] == *old) {
            row["name"] = new.clone();
        }
        return;
    }
    rows.retain(|r| named(after, &r["name"]) && !added.contains(&&r["name"]));
    for name in added {
        let mut row = default.clone();
        row["name"] = name.clone();
        rows.push(row);
    }
}
#[test]
fn schedules_follow_added_renamed_and_deleted_rules() {
    let rules = |names: &[&str]| -> Vec<V> { names.iter().map(|n| json!({"name":n})).collect() };
    let daily = json!({"interval":1440,"hour":18,"minute":0});
    let mut job = V::Null;
    follow_rules(&mut job, &[], &rules(&["a"]), daily.clone());
    assert_eq!(
        job["rows"],
        json!([{"name":"a","interval":1440,"hour":18,"minute":0}])
    );
    job["rows"][0]["interval"] = json!(15);
    follow_rules(&mut job, &rules(&["a"]), &rules(&["b"]), daily.clone());
    assert_eq!(job["rows"][0]["name"], "b");
    assert_eq!(job["rows"][0]["interval"], 15);
    // Editing another field leaves a manual rule manual.
    let manual = json!({"rows":[]});
    job = manual.clone();
    follow_rules(&mut job, &rules(&["b"]), &rules(&["b"]), daily.clone());
    assert_eq!(job, manual);
    follow_rules(&mut job, &rules(&["b"]), &rules(&["c"]), daily.clone());
    assert_eq!(job, manual);
    job = json!({"rows":[{"name":"b","interval":15},{"name":"c","interval":30}]});
    follow_rules(&mut job, &rules(&["b", "c"]), &rules(&["c"]), daily);
    assert_eq!(job["rows"], json!([{"name":"c","interval":30}]));
}

// Trade Me addresses need a make before a model. Alert rules do not.
fn validate_searches(searches: &[Filter]) -> Result<()> {
    for f in searches.iter().filter(|f| !f.motorcycle()) {
        ensure!(
            f.make.as_deref().is_some_and(|m| !m.trim().is_empty())
                || f.models()?.iter().all(|m| m.trim().is_empty()),
            "Enter a make for the model in {}",
            f.name
        );
    }
    validate_filters(searches)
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

// Preview only builds the first-page URLs. Never navigate to Trade Me or write settings.
pub fn preview(req: &mut tiny_http::Request) -> Result<String> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Search too large")?;
    let urls = preview_urls(serde_json::from_slice(&buf)?)?;
    Ok(json!({"urls":urls}).to_string())
}

// Load the make and model pages without saving or collecting anything.
pub fn check(req: &mut tiny_http::Request) -> Result<String> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Search too large")?;
    let f: Filter = serde_json::from_slice(&buf)?;
    let Some(_slot) = BrowserSlot::claim() else {
        return Ok(json!({"problems":[]}).to_string());
    };
    let problems = scrape::unknown_vehicles(&f)?;
    Ok(json!({"problems":problems}).to_string())
}

fn preview_urls(mut f: Filter) -> Result<Vec<String>> {
    f.name = "Preview".into();
    let models = f.models()?;
    ensure!(models.len() <= 100, "Preview supports up to 100 models");
    validate_searches(std::slice::from_ref(&f))?;
    models
        .into_iter()
        .map(|model| scrape::search(&f, model, 1))
        .collect()
}

#[test]
fn preview_uses_the_scraper_routes_without_requiring_a_saved_name() -> Result<()> {
    let preview = |value| preview_urls(serde_json::from_value(value)?);
    let urls = preview(json!({"vehicle_type":"motorcycle","make":"yamaha"}))?;
    assert_eq!(urls.len(), 1);
    assert!(urls[0].contains("/motorbikes/motorbikes/search?"));
    assert!(urls[0].contains("&make=yamaha"));
    let urls = preview(json!({"make":"mazda","model":["mx-5","axela"]}))?;
    assert_eq!(urls.len(), 2);
    assert!(urls[0].contains("/cars/mazda/mx-5/search?"));
    assert!(urls[1].contains("/cars/mazda/axela/search?"));
    assert!(preview(json!({"year_min":2020,"year_max":2015})).is_err());
    assert!(preview(json!({"model":"mx-5"})).is_err());
    Ok(())
}

pub fn save(req: &mut tiny_http::Request) -> Result<Settings> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Settings too large")?;
    let mutation: Mutation = serde_json::from_slice(&buf)?;
    let mut settings = load()?;
    let before = settings.clone();
    let key = mutation.update(&mut settings)?;
    if key == Section::Mcp {
        search_index(settings.mcp == true)?;
        if let Err(err) = persist(&settings, key) {
            search_index(mcp_enabled())?;
            return Err(err);
        }
    } else {
        // A rule and its schedule row are saved together or not at all.
        watch::commit(&before, &settings)?;
    }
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
    let previous = settings.schedule.clone();
    assert_eq!(previous["mailer"]["rows"][0]["name"], "i8");
    serde_json::from_value::<Mutation>(
        json!({"key":"schedule","previous":previous,"value":value}),
    )?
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
    validate_searches(&serde_json::from_value::<Vec<Filter>>(V::Array(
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
    let rows = schedule_rows(job, rules);
    rows.retain(|r| r["name"] != row["name"]);
    rows.push(row);
    Ok(())
}

fn schedule_rows<'a>(job: &'a mut V, rules: &[V]) -> &'a mut Vec<V> {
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
    job["rows"].as_array_mut().unwrap()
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
