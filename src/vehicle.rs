use super::*;

// Only group explicit make/model aliases. Never strip arbitrary trims,
// displacement, ABS or year information from a seller's model.
const ALIASES: &[(&str, &str, &[&str])] = &[
    (
        "yamaha",
        "YZF-R3",
        &[
            "yzf r3",
            "yzfr3",
            "yzf-r3",
            "yzf r3 matte black",
            "yzf-r3 matte black",
        ],
    ),
    ("yamaha", "MT-07", &["mt 07", "mt07", "mt-07"]),
    ("kawasaki", "Ninja 400", &["ninja 400", "ninja400"]),
    ("honda", "CBR500R", &["cbr500r", "cbr 500r", "cbr-500r"]),
];

pub fn canonical<'a>(make: &str, model: &'a str) -> &'a str {
    ALIASES
        .iter()
        .find(|(brand, _, names)| {
            make.eq_ignore_ascii_case(brand)
                && names.iter().any(|n| model.trim().eq_ignore_ascii_case(n))
        })
        .map_or(model, |(_, canonical, _)| canonical)
}

fn canonical_sql() -> String {
    let mut sql = "CASE WHEN vehicle_type='car' THEN model ".to_owned();
    for (brand, canonical, names) in ALIASES {
        sql += &format!(
            "WHEN make='{brand}' COLLATE NOCASE AND lower(trim(model)) IN ('{}') THEN '{canonical}' ",
            names.join("','")
        );
    }
    sql + "ELSE model END"
}

// Reject ranges and arbitrary text instead of SQLite's permissive numeric
// conversion (CAST('unknown' AS INTEGER) would invent zero engine hours).
fn number(source: &str, suffixes: &[&str]) -> String {
    let mut val = format!("replace(replace(lower({source}),',',''),' ','')");
    for suffix in suffixes {
        val = format!("replace({val},'{suffix}','')");
    }
    format!(
        "CASE WHEN {val}<>'' AND {val} NOT GLOB '*[^0-9]*' AND length({val})<=9 THEN CAST({val} AS INTEGER) END"
    )
}

// Generated columns cover existing rows immediately, including databases
// written by earlier versions. Their indexed values persist in SQLite and
// stay in sync with imports and updates from other connections.
pub fn init(c: &Connection) -> Result<()> {
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo('listings') WHERE name='canonical_model')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let tx = c.unchecked_transaction()?;
    let cc = number(
        r#"coalesce(CASE WHEN json_valid(specs) THEN json_extract(specs,'$."Engine size"') END,engine)"#,
        &["cc"],
    );
    let hours = number(
        r#"json_extract(specs,'$."Engine hours"')"#,
        &["hours", "hrs", "hr", "h"],
    );
    let canonical = canonical_sql();
    // SQLite cannot add STORED generated columns to populated tables.
    // Materialize the expensive motorcycle JSON once on migration and writes.
    // The trigger only modifies derived columns, so it cannot invalidate
    // another listing or double-count a revision.
    let facts = format!(
        r#"
        engine_hours=CASE WHEN vehicle_type='motorcycle' AND json_valid(specs) THEN {hours} END,
        style=CASE WHEN vehicle_type='motorcycle' AND json_valid(specs) THEN nullif(trim(json_extract(specs,'$.Style')),'') END,
        lams=CASE WHEN vehicle_type='motorcycle' THEN
            CASE lower(trim(CASE WHEN json_valid(specs) THEN json_extract(specs,'$."LAMS approved"') END))
            WHEN 'yes' THEN 'yes' WHEN 'true' THEN 'yes' WHEN '1' THEN 'yes' WHEN 'approved' THEN 'yes'
            WHEN 'no' THEN 'no' WHEN 'false' THEN 'no' WHEN '0' THEN 'no' WHEN 'not approved' THEN 'no'
            ELSE 'unknown' END END"#
    );
    tx.execute_batch(&format!(r#"
        ALTER TABLE listings ADD COLUMN vehicle_type TEXT GENERATED ALWAYS AS (
          CASE WHEN url GLOB '{BIKE_ROOT}*' THEN 'motorcycle' ELSE 'car' END);
        ALTER TABLE listings ADD COLUMN canonical_model TEXT GENERATED ALWAYS AS ({canonical});
        ALTER TABLE listings ADD COLUMN engine_cc INTEGER GENERATED ALWAYS AS ({cc});
        ALTER TABLE listings ADD COLUMN engine_hours INTEGER;
        ALTER TABLE listings ADD COLUMN style TEXT;
        ALTER TABLE listings ADD COLUMN lams TEXT;
        UPDATE listings SET {facts} WHERE vehicle_type='motorcycle';
        CREATE TRIGGER vehicle_insert AFTER INSERT ON listings WHEN NEW.vehicle_type='motorcycle'
        BEGIN UPDATE listings SET {facts} WHERE listing_id=NEW.listing_id; END;
        CREATE TRIGGER vehicle_edit AFTER UPDATE OF url,specs ON listings
          WHEN (OLD.vehicle_type<>NEW.vehicle_type OR (NEW.vehicle_type='motorcycle' AND OLD.specs IS NOT NEW.specs))
        BEGIN UPDATE listings SET {facts} WHERE listing_id=NEW.listing_id; END;
        DROP INDEX IF EXISTS active_market_price;
        DROP TRIGGER IF EXISTS alert_INSERT_NEW;
        DROP TRIGGER IF EXISTS alert_DELETE_OLD;
        DROP TRIGGER IF EXISTS alert_UPDATE_NEW;
        DROP TRIGGER IF EXISTS alert_UPDATE_OLD;
        DROP TRIGGER IF EXISTS alert_replace;
    "#))?;
    tx.commit()?;
    Ok(())
}

#[test]
fn migrate_and_refresh_vehicle_fields() -> Result<()> {
    let c = Connection::open_in_memory()?;
    c.execute_batch("CREATE TABLE listings(listing_id TEXT PRIMARY KEY,title TEXT,price INTEGER,kilometres INTEGER,year INTEGER,make TEXT,model TEXT,url TEXT,date_scraped TEXT,is_new INTEGER DEFAULT 1,specs TEXT)")?;
    c.execute("INSERT INTO listings(listing_id,make,model,url,specs) VALUES('1','Yamaha','YZF R3 Matte Black',?,?)",params![format!("{BIKE_ROOT}sports/yamaha/listing/1"),json!({"Engine size":"1,200 cc","Engine hours":"0 hrs","Style":"Sports","LAMS approved":"No"}).to_string()])?;
    super::init(&c)?;
    super::init(&c)?;
    assert!(c.query_row("SELECT vehicle_type='motorcycle' AND canonical_model='YZF-R3' AND model='YZF R3 Matte Black' AND engine_cc=1200 AND engine_hours=0 AND style='Sports' AND lams='no' FROM listings",[],|r|r.get::<_,bool>(0))?);
    c.execute_batch("UPDATE listings SET model='YZF R3 ABS',specs='invalid'")?;
    assert!(c.query_row("SELECT canonical_model=model AND lams='unknown' AND engine_cc IS NULL AND engine_hours IS NULL FROM listings",[],|r|r.get::<_,bool>(0))?);
    Ok(())
}
