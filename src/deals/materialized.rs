// Persist only rule matches. Routing, time eligibility and receipts are applied
// from the caller's snapshot, so a successful batch never needs a market scan.
use super::*;
use rusqlite::OptionalExtension;
use std::collections::BTreeMap;

type Market = (String, String);
type Versions = BTreeMap<Market, i64>;

pub fn init(c: &Connection) -> Result<()> {
    c.execute_batch("CREATE INDEX IF NOT EXISTS active_market_price ON listings(
        vehicle_type,canonical_make COLLATE NOCASE,canonical_model COLLATE NOCASE,coalesce(listed_as,'classifieds'),price,listing_id,year,kilometres,relisted_as)
        WHERE year IS NOT NULL AND expired_at IS NULL AND price>0;
        DROP INDEX IF EXISTS market;
        CREATE TABLE IF NOT EXISTS alert_results(
        rule TEXT PRIMARY KEY, data BLOB NOT NULL, checksum BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS alert_markets(
        make TEXT, model TEXT, version INTEGER NOT NULL, PRIMARY KEY(make,model)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS awaiting_match(listing_id TEXT PRIMARY KEY) WITHOUT ROWID;")?;
    // Polling metadata (last_seen, details_at, is_new) does not affect a match.
    let changes = listing_changes();
    for (action, alias) in [
        ("INSERT", "NEW"),
        ("DELETE", "OLD"),
        ("UPDATE", "NEW"),
        ("UPDATE", "OLD"),
    ] {
        let event = listing_event(action);
        let condition = match (action, alias) {
            ("UPDATE", "OLD") => {
                "OLD.canonical_make IS NOT NEW.canonical_make OR OLD.canonical_model IS NOT NEW.canonical_model"
            }
            ("UPDATE", _) => changes.as_str(),
            _ => "1",
        };
        // Invalidate both sides of a move. The full comparison group includes
        // vehicles that are too old or expensive to be candidates themselves.
        c.execute_batch(&format!(
            "CREATE TRIGGER IF NOT EXISTS alert_{action}_{alias}
            AFTER {event} ON listings WHEN ({condition}) AND EXISTS(SELECT 1 FROM alert_results)
            AND {alias}.canonical_make<>'' AND {alias}.canonical_model<>''
            BEGIN INSERT INTO alert_markets VALUES(lower({alias}.canonical_make),lower({alias}.canonical_model),1)
            ON CONFLICT(make,model) DO UPDATE SET version=version+1; END;"
        ))?;
    }
    // REPLACE can silently delete a row without firing DELETE triggers.
    c.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS alert_replace BEFORE INSERT ON listings
        WHEN EXISTS(SELECT 1 FROM alert_results)
        BEGIN INSERT INTO alert_markets SELECT lower(canonical_make),lower(canonical_model),1 FROM listings
        WHERE listing_id=NEW.listing_id AND make<>'' AND model<>''
        ON CONFLICT(make,model) DO UPDATE SET version=version+1; END;",
    )?;
    Ok(())
}
// New listings wait here while a search runs. Until the search ends, a relisted
// vehicle would count twice in its market and lack its earlier receipts. Rows
// left by an interrupted or failed search wait for the next one that succeeds.
pub fn release<'a>(
    c: &Connection,
    ids: impl IntoIterator<Item = &'a String>,
    now: &str,
) -> Result<()> {
    // Start the alert window at release, so a long wait cannot use it up.
    let mut restart =
        c.prepare("UPDATE listings SET date_scraped=?2 WHERE listing_id=?1 AND date_scraped<?2")?;
    let mut remove = c.prepare("DELETE FROM awaiting_match WHERE listing_id=?")?;
    let mut invalidate = c.prepare(
        "INSERT INTO alert_markets SELECT lower(canonical_make),lower(canonical_model),1 FROM listings
        WHERE listing_id=? AND canonical_make<>'' AND canonical_model<>'' AND EXISTS(SELECT 1 FROM alert_results)
        ON CONFLICT(make,model) DO UPDATE SET version=version+1",
    )?;
    let mut released = None;
    for id in ids {
        if remove.execute([id])? == 1 {
            restart.execute([id.as_str(), now])?;
            invalidate.execute([id])?;
            released = Some(id);
        }
    }
    // One new revision is enough to refresh every cached alert preview.
    if let Some(id) = released {
        c.execute(
            "INSERT INTO listing_changes(old_id,new_id) VALUES(?1,?1)",
            [id],
        )?;
    }
    Ok(())
}
pub(super) fn awaiting(c: &Connection) -> Result<std::collections::HashSet<String>> {
    let mut rows = c.prepare_cached("SELECT listing_id FROM awaiting_match")?;
    Ok(rows
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn now() -> i64 {
    Local::now().naive_local().and_utc().timestamp()
}
pub(super) fn window(f: &Filter) -> i64 {
    i64::from(f.days_back.unwrap_or(3).min(36500)) * 86400
}

#[derive(serde::Serialize, Deserialize)]
struct Stored {
    key: String,
    as_of: i64,
    ceiling: Option<i64>,
    markets: Vec<(Market, i64)>,
    deals: Vec<Deal>,
}
fn checksum(data: &[u8]) -> ring::digest::Digest {
    ring::digest::digest(&ring::digest::SHA256, data)
}
fn load(c: &Connection, name: &str) -> Result<Option<Stored>> {
    let mut st = c.prepare_cached("SELECT data,checksum FROM alert_results WHERE rule=?")?;
    Ok(st
        .query_row([name], |r| {
            let (Ok(bytes), Ok(hash)) = (r.get_ref(0)?.as_blob(), r.get_ref(1)?.as_blob()) else {
                return Ok(None);
            };
            Ok(if checksum(bytes).as_ref() == hash {
                serde_json::from_slice(bytes).ok()
            } else {
                None
            })
        })
        .optional()?
        .flatten())
}

pub(super) struct Batch {
    at: i64,
    listings: i64,
    markets: Versions,
    writes: Vec<(String, Vec<u8>)>,
}
impl Batch {
    pub(super) fn read(c: &Connection) -> Result<Self> {
        let listings = c.query_row("SELECT listings FROM read_revisions", [], |r| r.get(0))?;
        let mut st = c.prepare("SELECT make,model,version FROM alert_markets")?;
        let markets = st
            .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            at: now(),
            listings,
            markets,
            writes: vec![],
        })
    }
    pub(super) fn matches(
        &mut self,
        c: &Connection,
        f: &Filter,
        searches: &[Filter],
        cache: &mut filters::Eligibility,
    ) -> Result<Vec<Deal>> {
        // A price ceiling only leaves vehicles out, so reuse the wider set without replacing it.
        let mut base = f.clone();
        base.max_price = None;
        let key = serde_json::to_string(&(4, &base, searches))?;
        let previous = load(c, f.key())?.filter(|p| {
            p.key == key
                && p.as_of <= self.at
                && p.ceiling.unwrap_or(i64::MAX) >= f.max_price.unwrap_or(i64::MAX)
        });
        let mut rebuild = true;
        let mut changed = true;
        let mut deals = Vec::new();
        if let Some(p) = previous {
            let old: Versions = p.markets.into_iter().collect();
            let dirty: Vec<_> = self
                .markets
                .iter()
                .filter(|(k, v)| old.get(*k) != Some(*v))
                .map(|(k, _)| k)
                .collect();
            if dirty.len() <= 8 && old.keys().all(|k| self.markets.contains_key(k)) {
                rebuild = false;
                changed = !dirty.is_empty();
                deals = p.deals;
                deals.retain(|d| !dirty.contains(&&d.market));
                for market in dirty {
                    deals.extend(calculate(c, f, searches, cache, Some(market), self.at)?);
                }
            }
        }
        if rebuild {
            deals = calculate(c, f, searches, cache, None, self.at)?;
        }
        deals.retain(|d| {
            d.scraped >= self.at - window(f) && f.max_price.is_none_or(|max| d.alert.price <= max)
        });
        if changed {
            let record = Stored {
                key,
                as_of: self.at,
                ceiling: f.max_price,
                markets: self.markets.clone().into_iter().collect(),
                deals,
            };
            self.writes
                .push((f.key().to_owned(), serde_json::to_vec(&record)?));
            deals = record.deals;
        }
        Ok(deals)
    }
    pub(super) fn publish(self, c: &Connection) -> Result<()> {
        if self.writes.is_empty() {
            return Ok(());
        }
        // Never upgrade a long-lived WAL read transaction. Discard stale
        // calculations if a scrape committed while this reader was working.
        let tx = c.unchecked_transaction()?;
        for (name, data) in self.writes {
            tx.execute(
                "INSERT OR REPLACE INTO alert_results(rule,data,checksum)
                SELECT ?1,?2,?3 WHERE (SELECT listings FROM read_revisions)=?4",
                params![name, data, checksum(&data).as_ref(), self.listings],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn seed(c: &Connection) -> Result<()> {
        crate::init(c)?;
        c.execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<40)
          INSERT INTO listings(listing_id,title,make,model,year,price,url,date_scraped)
          SELECT i,'Car','BMW',i%2,2019,CASE WHEN i%9=0 THEN 5000 ELSE 10000+i*10 END,'link',datetime('now','localtime') FROM n",
        )?;
        Ok(())
    }
    fn compare(c: &Connection, rule: &Filter) -> Result<()> {
        valuation::refresh(c)?;
        let mut batch = Batch::read(c)?;
        let mut incremental = batch.matches(c, rule, &[], &mut filters::Eligibility::default())?;
        let mut full = calculate(
            c,
            rule,
            &[],
            &mut filters::Eligibility::default(),
            None,
            batch.at,
        )?;
        for list in [&mut incremental, &mut full] {
            list.sort_by(|a, b| a.id.cmp(&b.id));
        }
        assert_eq!(
            serde_json::to_value(incremental)?,
            serde_json::to_value(full)?
        );
        batch.publish(c)
    }
    #[test]
    fn edits_moves_expiry_and_recovery() -> Result<()> {
        let c = Connection::open_in_memory()?;
        seed(&c)?;
        c.execute_batch("CREATE INDEX market ON listings(make COLLATE NOCASE,model COLLATE NOCASE,year); INSERT INTO sent VALUES('existing','11',111);")?;
        crate::init(&c)?;
        assert_eq!(
            c.query_row("SELECT count(*) FROM sent", [], |r| r.get::<_, i64>(0))?,
            1
        );
        assert_eq!(
            c.query_row("SELECT count(*) FROM listings", [], |r| r.get::<_, i64>(0))?,
            40
        );
        let mut rule = Filter::default();
        compare(&c, &rule)?;
        c.execute_batch("UPDATE listings SET last_seen='later',details_at=5")?;
        assert_eq!(
            c.query_row("SELECT count(*) FROM alert_markets", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        let writes = c.total_changes();
        rule.max_price = Some(5000);
        compare(&c, &rule)?;
        assert_eq!(writes, c.total_changes());
        for sql in [
            "UPDATE listings SET price=5 WHERE listing_id='40'",
            "UPDATE listings SET model='1' WHERE listing_id='4'",
            "UPDATE listings SET expired_at='yes' WHERE listing_id='1'",
            "UPDATE listings SET date_scraped='2001-01-01' WHERE listing_id='3'",
            "DELETE FROM listings WHERE listing_id='2'",
            "INSERT OR REPLACE INTO listings(listing_id,make,model) VALUES ('5','X','Y')",
            "UPDATE alert_results SET data=x'00'",
            "UPDATE alert_results SET data='bad'",
            "DELETE FROM alert_results",
        ] {
            c.execute_batch(sql)?;
            compare(&c, &rule)?;
        }
        rule.max_price = None;
        compare(&c, &rule)?;
        rule.min_discount = Some(8.);
        compare(&c, &rule)?;
        let mut batch = Batch::read(&c)?;
        batch.at += window(&rule) + 2;
        assert!(
            batch
                .matches(&c, &rule, &[], &mut filters::Eligibility::default())?
                .is_empty()
        );
        Ok(())
    }
    #[test]
    fn restart_and_racing_writer() -> Result<()> {
        let path = env::temp_dir().join(format!(
            "motorwatch-test-{}-{}.db",
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap()
        ));
        let rule = Filter::default();
        {
            let c = Connection::open(&path)?;
            seed(&c)?;
            let tx = c.unchecked_transaction()?;
            let mut batch = Batch::read(&tx)?;
            batch.matches(&tx, &rule, &[], &mut filters::Eligibility::default())?;
            Connection::open(&path)?
                .execute_batch("UPDATE listings SET price=2 WHERE listing_id='7'")?;
            tx.commit()?;
            batch.publish(&c)?;
            assert!(load(&c, "")?.is_none());
            compare(&c, &rule)?;
        }
        {
            let c = Connection::open(&path)?;
            crate::init(&c)?;
            let before = c.total_changes();
            compare(&c, &rule)?;
            assert_eq!(before, c.total_changes());
        }
        fs::remove_file(path)?;
        Ok(())
    }
}
