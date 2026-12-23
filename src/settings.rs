use super::*;
use std::sync::atomic::AtomicBool;

static MCP: AtomicBool = AtomicBool::new(false);
const MCP_FILE: &str = "mcp.json";

fn search_index(enabled: bool) -> Result<()> {
    db()?.execute_batch(if enabled {
        "CREATE INDEX IF NOT EXISTS mcp_active_model ON listings(canonical_make COLLATE NOCASE,canonical_model COLLATE NOCASE,vehicle_type,listing_id) WHERE expired_at IS NULL"
    } else {
        "DROP INDEX IF EXISTS mcp_active_model"
    })?;
    Ok(())
}

pub fn init_mcp() -> Result<()> {
    let enabled = config(MCP_FILE)? == true;
    if enabled || path(MCP_FILE).exists() {
        search_index(enabled)?;
    }
    MCP.store(enabled, Ordering::Release);
    Ok(())
}

pub fn mcp_enabled() -> bool {
    MCP.load(Ordering::Acquire)
}

#[derive(Clone, Hash, Serialize)]
pub struct Settings {
    mcp: bool,
    watches: V,
    max_pages: V,
    attribute_fields: [&'static str; filters::FIELDS.len()],
}

pub fn load() -> Result<Settings> {
    let mut document = watch::document()?;
    Ok(Settings {
        mcp: mcp_enabled(),
        watches: document["watches"].take(),
        max_pages: document["max_pages"].take(),
        attribute_fields: filters::FIELDS,
    })
}

// Each edit carries what it replaces, so two tabs cannot overwrite each other.
#[derive(Deserialize)]
#[serde(tag = "key", rename_all = "lowercase")]
enum Mutation {
    Mcp {
        previous: bool,
        value: bool,
    },
    Pages {
        previous: V,
        value: u64,
    },
    Watch {
        #[serde(default)]
        previous: V,
        value: Option<Box<watch::Watch>>,
        // Delete the vehicles that only this watch found as well.
        #[serde(default)]
        vehicles: bool,
    },
}

// The caller holds the configuration lock.
pub fn save(req: &mut tiny_http::Request) -> Result<Settings> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Settings too large")?;
    match serde_json::from_slice(&buf)? {
        Mutation::Mcp { previous, value } => {
            ensure!(
                previous == mcp_enabled(),
                "Settings changed. Reload before editing."
            );
            set_mcp(value)?;
        }
        Mutation::Pages { previous, value } => watch::set_pages(&previous, value)?,
        Mutation::Watch {
            previous,
            value: None,
            vehicles: true,
        } => watch::remove_with_vehicles(&previous)?,
        Mutation::Watch {
            previous, value, ..
        } => watch::save(&previous, value.map(|w| *w))?,
    }
    load()
}

fn set_mcp(value: bool) -> Result<()> {
    search_index(value)?;
    let write = || -> Result<()> {
        let tmp = path("mcp.json.tmp");
        fs::write(&tmp, serde_json::to_vec(&value)?)?;
        fs::rename(tmp, path(MCP_FILE))?;
        Ok(())
    };
    if let Err(err) = write() {
        search_index(mcp_enabled())?;
        return Err(err);
    }
    MCP.store(value, Ordering::Release);
    Ok(())
}

// Preview only builds the first-page URLs. Never navigate to Trade Me or write settings.
pub fn preview(req: &mut tiny_http::Request) -> Result<String> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Search too large")?;
    let urls = preview_urls(&serde_json::from_slice(&buf)?)?;
    Ok(json!({"urls":urls}).to_string())
}

fn preview_urls(f: &Filter) -> Result<Vec<String>> {
    let models = f.models()?;
    ensure!(models.len() <= 100, "Preview supports up to 100 models");
    models
        .into_iter()
        .map(|model| scrape::search(f, model, 1))
        .collect()
}

// Load the first page for each model without saving or collecting anything.
// Only one job can use the browser, so say when another one has it.
pub fn check(req: &mut tiny_http::Request) -> Result<String> {
    ensure!(local_run(req.headers()), "Missing local header");
    let buf = bounded_body(req.as_reader(), 65536, "Search too large")?;
    let f: Filter = serde_json::from_slice(&buf)?;
    let Some(_slot) = BrowserSlot::claim() else {
        return Ok(json!({"busy":true}).to_string());
    };
    Ok(serde_json::to_string(&scrape::try_search(&f)?)?)
}

#[test]
fn preview_uses_the_scraper_routes() -> Result<()> {
    let preview = |value| preview_urls(&serde_json::from_value(value)?);
    let urls = preview(json!({"vehicle_type":"motorcycle","make":"yamaha"}))?;
    assert_eq!(urls.len(), 1);
    assert!(urls[0].contains("/motorbikes/motorbikes/search?"));
    assert!(urls[0].contains("&make=yamaha"));
    let urls = preview(json!({"make":"mazda","model":["mx-5","axela"]}))?;
    assert_eq!(urls.len(), 2);
    assert!(urls[0].contains("/cars/mazda/mx-5/search?"));
    assert!(urls[1].contains("/cars/mazda/axela/search?"));
    assert!(preview(json!({"year_min":2020,"year_max":2015})).is_err());
    Ok(())
}
