// The asking prices that each listing has had.
use super::*;

// A trigger sees every writer. An auction's price is its current bid, so its
// changes say nothing about the seller.
pub fn init(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS price_changes(
          id INTEGER PRIMARY KEY,listing_id TEXT NOT NULL,old_price INTEGER,new_price INTEGER,changed_at TEXT);
        CREATE INDEX IF NOT EXISTS price_changes_by_listing ON price_changes(listing_id,id);
        CREATE TRIGGER IF NOT EXISTS log_price AFTER UPDATE OF price ON listings
        WHEN OLD.price IS NOT NEW.price
          AND coalesce(OLD.listed_as,'')<>'auctions' AND coalesce(NEW.listed_as,'')<>'auctions' BEGIN
          INSERT INTO price_changes(listing_id,old_price,new_price,changed_at)
          VALUES(NEW.listing_id,OLD.price,NEW.price,NEW.last_seen);
        END;",
    )?;
    Ok(())
}

#[derive(Serialize)]
pub struct Point {
    // Null while the seller asks for offers.
    price: Option<i64>,
    since: Option<String>,
}

// Oldest first. Empty while the listing has only had one price.
pub fn history(c: &Connection, id: &str, first_seen: Option<&str>) -> Result<Vec<Point>> {
    let mut st = c.prepare_cached(
        "SELECT old_price,new_price,changed_at FROM price_changes WHERE listing_id=? ORDER BY id",
    )?;
    let mut rows = st.query([id])?;
    let mut points = Vec::new();
    while let Some(r) = rows.next()? {
        if points.is_empty() {
            points.push(Point {
                price: r.get(0)?,
                since: first_seen.map(str::to_owned),
            });
        }
        points.push(Point {
            price: r.get(1)?,
            since: r.get(2)?,
        });
    }
    Ok(points)
}

// How far the current price has fallen since it last went up.
pub fn dropped(points: &[Point], current: Option<i64>) -> Option<i64> {
    let current = current.filter(|&p| p > 0)?;
    let mut top = current;
    for price in points.iter().rev().filter_map(|p| p.price) {
        if price < top {
            break;
        }
        top = price;
    }
    (top > current).then_some(top - current)
}

#[test]
fn a_drop_ends_at_the_last_rise_and_bids_are_ignored() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,price,listed_as) VALUES('a',100,NULL),('bid',100,'auctions');
        UPDATE listings SET price=100;",
    )?;
    let after = |id: &str, price: Option<i64>| -> Result<_> {
        c.execute(
            "UPDATE listings SET price=?2 WHERE listing_id=?1",
            params![id, price],
        )?;
        let points = history(&c, id, None)?;
        Ok((points.len(), dropped(&points, price)))
    };
    assert_eq!(after("a", Some(100))?, (0, None));
    assert_eq!(after("a", Some(90))?, (2, Some(10)));
    assert_eq!(after("a", Some(80))?, (3, Some(20)));
    assert_eq!(after("a", None)?, (4, None));
    assert_eq!(after("a", Some(70))?, (5, Some(30)));
    assert_eq!(after("a", Some(120))?, (6, None));
    assert_eq!(after("a", Some(110))?, (7, Some(10)));
    assert_eq!(after("bid", Some(50))?, (0, None));
    Ok(())
}
