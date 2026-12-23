use super::*;
use std::borrow::Cow;

// Compare make and model independently. Keep every letter, digit and
// punctuation mark other than spacing and hyphens. SQL uses COLLATE NOCASE
// and Rust uses eq_ignore_ascii_case for the same ASCII case semantics.
const SEPARATORS: &[char] = &[' ', '-', '\t', '\n', '\r', '\u{a0}', '‐', '‑', '–'];

pub fn compact(value: &str) -> Cow<'_, str> {
    // Keep numeric ranges and multi-part displacement codes distinct from
    // a single number. Only collapse separators when a digit pair is safe.
    if value.contains(SEPARATORS) {
        let mut after_digit = false;
        let mut gap = false;
        for ch in value.chars() {
            if SEPARATORS.contains(&ch) {
                if gap {
                    return Cow::Borrowed(value);
                }
                gap = after_digit;
            } else {
                if gap && ch.is_ascii_digit() {
                    return Cow::Borrowed(value);
                }
                after_digit = ch.is_ascii_digit();
                gap = false;
            }
        }
        let stripped = value.replace(SEPARATORS, "");
        if stripped.is_empty() {
            Cow::Borrowed(value)
        } else {
            Cow::Owned(stripped)
        }
    } else {
        Cow::Borrowed(value)
    }
}

// Preserve the pre-existing display names and explicit cosmetic exception.
// Unseen makes and models require no entries here.
const LABELS: &[(&str, &[&str], &str)] = &[
    ("yamaha", &["yzfr3", "yzfr3matteblack"], "YZF-R3"),
    ("yamaha", &["mt07"], "MT-07"),
    ("kawasaki", &["ninja400"], "Ninja 400"),
    ("honda", &["cbr500r"], "CBR500R"),
];

pub fn canonical<'a>(bike: bool, make: &str, model: &'a str) -> Cow<'a, str> {
    let key = compact(model);
    if !bike {
        return key;
    }
    for (brand, names, label) in LABELS {
        if make.eq_ignore_ascii_case(brand) && names.iter().any(|n| key.eq_ignore_ascii_case(n)) {
            return Cow::Borrowed(label);
        }
    }
    key
}

fn compact_sql(column: &str) -> String {
    let chars: String = SEPARATORS.iter().filter(|&&ch| ch != '-').collect();
    let separators = format!("[{chars}-]");
    let stripped = SEPARATORS.iter().fold(column.to_owned(), |expr, ch| {
        format!("replace({expr},char({}),'')", *ch as u32)
    });
    // As in compact(), keep a digit followed by a separator then another
    // digit or separator unchanged. Put '-' last in each SQLite GLOB set.
    format!(
        "CASE WHEN {column} NOT GLOB '*{separators}*' OR {column} GLOB '*[0-9]{separators}[0-9{chars}-]*' THEN {column} ELSE coalesce(nullif({stripped},''),{column}) END"
    )
}

fn canonical_sql() -> String {
    let mut sql = "CASE ".to_owned();
    let key = compact_sql("model");
    for (brand, names, label) in LABELS {
        sql += &format!(
            "WHEN vehicle_type='motorcycle' AND canonical_make='{brand}' COLLATE NOCASE AND lower({key}) IN ('{}') THEN '{label}' ",
            names.join("','")
        );
    }
    format!("{sql}ELSE {key} END")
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
    let has_column = |name: &str| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo('listings') WHERE name=?)",
            [name],
            |r| r.get::<_, bool>(0),
        )
    };
    let make_expr = compact_sql("make");
    let model_expr = canonical_sql();
    let schema: String = c.query_row(
        "SELECT sql FROM sqlite_schema WHERE name='listings'",
        [],
        |r| r.get(0),
    )?;
    if schema.contains(&make_expr) && schema.contains(&model_expr) {
        return Ok(());
    }
    let upgrade = has_column("canonical_model")?;
    let tx = c.unchecked_transaction()?;
    tx.execute_batch(
        "DROP INDEX IF EXISTS active_market_price;
        DROP INDEX IF EXISTS mcp_active_model;
        DROP TRIGGER IF EXISTS alert_INSERT_NEW;
        DROP TRIGGER IF EXISTS alert_DELETE_OLD;
        DROP TRIGGER IF EXISTS alert_UPDATE_NEW;
        DROP TRIGGER IF EXISTS alert_UPDATE_OLD;
        DROP TRIGGER IF EXISTS alert_replace;",
    )?;
    valuation::detach(&tx)?;
    if tx.table_exists(None, "alert_results")? {
        tx.execute_batch("DELETE FROM alert_results;")?;
    }
    if upgrade {
        tx.execute_batch("ALTER TABLE listings DROP COLUMN canonical_model;")?;
        if has_column("canonical_make")? {
            tx.execute_batch("ALTER TABLE listings DROP COLUMN canonical_make;")?;
        }
    } else {
        let cc = number(
            r#"coalesce(CASE WHEN json_valid(specs) THEN json_extract(specs,'$."Engine size"') END,engine)"#,
            &["cc"],
        );
        let hours = number(
            r#"json_extract(specs,'$."Engine hours"')"#,
            &["hours", "hrs", "hr", "h"],
        );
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
    "#))?;
    }
    tx.execute_batch(&format!(
        "ALTER TABLE listings ADD COLUMN canonical_make TEXT GENERATED ALWAYS AS ({make_expr});
    ALTER TABLE listings ADD COLUMN canonical_model TEXT GENERATED ALWAYS AS ({model_expr});"
    ))?;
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
    assert!(c.query_row("SELECT canonical_model='YZFR3ABS' AND lams='unknown' AND engine_cc IS NULL AND engine_hours IS NULL FROM listings",[],|r|r.get::<_,bool>(0))?);
    Ok(())
}

#[test]
fn upgrade_existing_motorcycle_aliases() -> Result<()> {
    let c = Connection::open_in_memory()?;
    c.execute_batch("CREATE TABLE listings(make TEXT,model TEXT,vehicle_type TEXT,canonical_model TEXT AS (model)); CREATE INDEX active_market_price ON listings(canonical_model);
 CREATE TABLE alert_results(rule TEXT); INSERT INTO alert_results VALUES('old');
 INSERT INTO listings VALUES ('CF MOTO','450 SR-S','motorcycle'),('CF MOTO','450 SR-S','car');")?;
    init(&c)?;
    init(&c)?;
    assert!(c.query_row("SELECT canonical_make='CFMOTO' AND canonical_model='450SRS' AND model='450 SR-S' AND NOT EXISTS(SELECT 1 FROM alert_results) FROM listings WHERE vehicle_type='motorcycle'",[],|r|r.get::<_,bool>(0))?);
    assert!(c.query_row("SELECT canonical_make='CFMOTO' AND canonical_model='450SRS' FROM listings WHERE vehicle_type='car'",[],|r|r.get::<_,bool>(0))?);
    for (make, names, expected) in LABELS {
        for name in *names {
            assert_eq!(canonical(true, make, name), *expected);
            let sql: String = c.query_row(
                &format!(
                    "SELECT {} FROM (SELECT 'motorcycle' vehicle_type,?1 canonical_make,?2 model)",
                    canonical_sql()
                ),
                params![make, name],
                |r| r.get(0),
            )?;
            assert_eq!(sql, *expected);
        }
    }
    Ok(())
}

#[test]
fn arbitrary_motorcycle_codes_keep_significant_characters() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    for (id, raw) in [
        "7 XR-9", "7XR9", "7 XR 9", "7-XR‑9", "7XR", "7XR9 ABS", "7.0XR9", "7XR9+", "7XR90", "XR79",
    ]
    .iter()
    .enumerate()
    {
        let make = ["Test Works", "Test-Works", "TESTWORKS"][id % 3];
        let url = format!("{BIKE_ROOT}sports/test-works/listing/{id}");
        c.execute(
            "INSERT INTO listings(listing_id,make,model,url,price) VALUES(?,?,?,?,1000)",
            params![id, make, raw, url],
        )?;
        let (brand, model): (String, String) = c.query_row(
            "SELECT canonical_make,canonical_model FROM listings WHERE listing_id=?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(brand, compact(make));
        assert_eq!(model, canonical(true, &brand, raw));
        assert_eq!(model == "7XR9", id < 4);
    }
    let count:i64=c.query_row("SELECT count(*) FROM listings WHERE canonical_make='testworks' COLLATE NOCASE AND canonical_model='7xr9' COLLATE NOCASE",[],|r|r.get(0))?;
    assert_eq!(count, 4);
    Ok(())
}

#[test]
fn shared_market_keys_agree_with_sql() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    for (raw, key) in [
        ("MX-5", "MX5"),
        ("MX 5 RF", "MX5RF"),
        ("2.0 T", "2.0T"),
        ("20 T", "20T"),
        ("1-2", "1-2"),
        ("-", "-"),
        ("1 - 2", "1 - 2"),
        ("GT-R+", "GTR+"),
        ("X/4", "X/4"),
        ("YZF R3 Matte Black", "YZFR3MatteBlack"),
    ] {
        c.execute(
            "INSERT OR REPLACE INTO listings(listing_id,make,model) VALUES('test','Yamaha',?)",
            [raw],
        )?;
        assert_eq!(canonical(false, "yamaha", raw), key);
        assert_eq!(
            c.query_row("SELECT canonical_model FROM listings", [], |r| r
                .get::<_, String>(0))?,
            key
        );
    }
    Ok(())
}
