use super::*;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(super) fn fingerprint(value: impl Hash) -> u64 {
    let mut state = DefaultHasher::new();
    value.hash(&mut state);
    state.finish()
}
// The log and generation advance in the same transaction as the listing.
// A slow reader can always rebuild from the authoritative SQLite snapshot.
pub(super) const LOG_SIZE: i64 = 1024;

pub fn init_changes(c: &Connection) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS listing_changes(
        revision INTEGER PRIMARY KEY AUTOINCREMENT, old_id TEXT, new_id TEXT);
        CREATE TABLE IF NOT EXISTS projection_paused(id INTEGER PRIMARY KEY CHECK(id=1));
        CREATE VIEW IF NOT EXISTS read_revisions AS SELECT
          coalesce((SELECT max(revision) FROM listing_changes),0) AS listings,sent FROM cache_revisions WHERE id=1;",
    )?;
    // Trim a batch at a time. Keep the newest generation, including after a
    // bulk import. AUTOINCREMENT prevents reuse after manual log clearing.
    tx.execute_batch(&format!(
        "CREATE TRIGGER IF NOT EXISTS trim_listing_changes
        AFTER INSERT ON listing_changes WHEN NEW.revision%{LOG_SIZE}=0 BEGIN
        DELETE FROM listing_changes WHERE revision<=NEW.revision-{LOG_SIZE}; END;"
    ))?;
    let changed = listing_changes();
    for (action, old, new, condition) in [
        ("INSERT", "NULL", "NEW.listing_id", "1"),
        ("DELETE", "OLD.listing_id", "NULL", "1"),
        (
            "UPDATE",
            "OLD.listing_id",
            "NEW.listing_id",
            changed.as_str(),
        ),
    ] {
        let event = listing_event(action);
        tx.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS revision_listings_{action};
        DROP TRIGGER IF EXISTS projection_{action};
        CREATE TRIGGER IF NOT EXISTS log_listing_{action} AFTER {event} ON listings
        WHEN ({condition}) AND NOT EXISTS(SELECT 1 FROM projection_paused) BEGIN
          INSERT INTO listing_changes(old_id,new_id) VALUES({old},{new});
        END;"
        ))?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Serialize)]
struct ListingSummary<'a> {
    #[serde(flatten)]
    bike: Option<&'a BikeDetails>,
    listing_id: &'a str,
    title: Option<String>,
    photo: Option<String>,
    location: Option<String>,
    date_scraped: Option<String>,
    fuel: Option<String>,
    engine: Option<String>,
    transmission: Option<String>,
    expired_at: Option<String>,
    relisted_as: Option<String>,
    listed_as: Option<String>,
    price: Option<i64>,
    dropped: Option<i64>,
    kilometres: Option<i64>,
    delta: Option<f64>,
    median: Option<f64>,
    similar: usize,
    #[serde(rename = "inScope")]
    in_scope: bool,
    revision: String,
}

#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
struct MarketScope {
    style: Option<String>,
    lams: Option<String>,
    engine_size_min: Option<u32>,
    engine_size_max: Option<u32>,
    engine_hours_min: Option<u32>,
    engine_hours_max: Option<u32>,
    vehicle_type: Option<VehicleType>,
    outside: bool,
    specs: filters::Attributes,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
enum Tab {
    #[default]
    #[serde(skip)]
    Unselected,
    Active,
    Expired,
    All,
    Saved,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Sort {
    #[default]
    Delta,
    Year,
    Price,
    Kilometres,
    DateScraped,
}

#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct BrowseFilter {
    q: String,
    location: String,
    model: String,
    tab: Tab,
    sort: Sort,
    #[serde(rename = "dir", deserialize_with = "deserialize_descending")]
    descending: bool,
    saved: HashSet<String>,
    low: i64,
    high: i64,
    watch: String,
    // The vehicles of that watch, read again for every request.
    #[serde(skip)]
    found: Option<HashSet<String>>,
}

fn deserialize_descending<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<bool, D::Error> {
    match i8::deserialize(deserializer)? {
        -1 => Ok(true),
        1 => Ok(false),
        _ => Err(serde::de::Error::custom("Sort direction must be 1 or -1")),
    }
}

#[derive(Deserialize)]
struct BrowseQuery {
    #[serde(deserialize_with = "deserialize_object")]
    scope: MarketScope,
    #[serde(flatten)]
    filter: BrowseFilter,
    known: Option<String>,
    #[serde(default)]
    page: usize,
    #[serde(default = "default_page_size")]
    size: usize,
}

fn default_page_size() -> usize {
    10
}

#[derive(Clone, Copy)]
enum PointPosition {
    Rank(usize),
    Bin(usize),
}

#[derive(Clone, Copy)]
enum PointSelection {
    Overview,
    Single(PointPosition),
    Window(PointPosition),
}

struct PointQuery {
    key: String,
    selection: PointSelection,
}

#[derive(Deserialize)]
struct PointInput {
    #[serde(deserialize_with = "deserialize_object")]
    scope: MarketScope,
    key: String,
    #[serde(default)]
    overview: bool,
    #[serde(default)]
    window: bool,
    rank: Option<usize>,
    bin: Option<usize>,
}

impl PointInput {
    fn into_query(self) -> Result<(MarketScope, PointQuery)> {
        let selection = if self.overview {
            ensure!(
                !self.window && self.rank.is_none() && self.bin.is_none(),
                "Overview cannot be combined with a point or window"
            );
            PointSelection::Overview
        } else {
            let position = match (self.rank, self.bin) {
                (Some(rank), None) => PointPosition::Rank(rank),
                (None, Some(bin)) => {
                    ensure!(bin <= 1024, "Point bin must be at most 1024");
                    PointPosition::Bin(bin)
                }
                (Some(_), Some(_)) => anyhow::bail!("Choose a rank or bin"),
                (None, None) => anyhow::bail!("Missing point"),
            };
            if self.window {
                PointSelection::Window(position)
            } else {
                PointSelection::Single(position)
            }
        };
        Ok((
            self.scope,
            PointQuery {
                key: self.key,
                selection,
            },
        ))
    }
}

#[derive(Deserialize)]
struct VehicleQuery {
    #[serde(deserialize_with = "deserialize_object")]
    scope: MarketScope,
    id: String,
}

enum ListingQuery {
    Browse(Box<BrowseQuery>),
    Point(PointQuery),
    Vehicle { id: String },
}

enum ReadRequest {
    Options,
    Review(ReviewQuery),
    Listing {
        scope: MarketScope,
        query: ListingQuery,
    },
}

pub(super) struct ReadQuery(ReadRequest);

impl ReadQuery {
    pub(super) fn parse(route: &str, body: &[u8]) -> Result<Self> {
        let (scope, query) = match route {
            "/api/options" => return Ok(Self(ReadRequest::Options)),
            "/api/deals" => {
                let query: ReviewQuery = decode_request(body)?;
                ensure!(
                    !query.summary
                        || (query.start == 0
                            && query.visible.is_none()
                            && query.listing_id.is_none()),
                    "Summary does not take page or listing selectors"
                );
                ensure!(
                    query.listing_id.is_some()
                        || query.visible.as_ref().is_none_or(|ids| ids.len() <= 100),
                    "Too many badge lookups"
                );
                return Ok(Self(ReadRequest::Review(query)));
            }
            "/api/browse" => {
                let mut query: BrowseQuery = decode_request(body)?;
                (
                    std::mem::take(&mut query.scope),
                    ListingQuery::Browse(Box::new(query)),
                )
            }
            "/api/point" => {
                let (scope, query) = decode_request::<PointInput>(body)?.into_query()?;
                (scope, ListingQuery::Point(query))
            }
            "/api/vehicle" => {
                let VehicleQuery { scope, id } = decode_request(body)?;
                (scope, ListingQuery::Vehicle { id })
            }
            _ => anyhow::bail!("Unknown listing route"),
        };
        ensure!(
            scope
                .specs
                .keys()
                .all(|key| filters::FIELDS.contains(&key.as_str())),
            "Invalid vehicle specification in scope"
        );
        ensure!(
            matches!(scope.lams.as_deref(), None | Some("yes" | "no" | "unknown")),
            "Invalid LAMS status"
        );
        for (min, max) in [
            (scope.engine_size_min, scope.engine_size_max),
            (scope.engine_hours_min, scope.engine_hours_max),
        ] {
            ensure!(
                !matches!((min,max),(Some(a),Some(b)) if a>b),
                "Minimum engine limit exceeds maximum"
            );
        }
        Ok(Self(ReadRequest::Listing { scope, query }))
    }

    pub(super) fn is_review(&self) -> bool {
        matches!(self.0, ReadRequest::Review(_))
    }
}

fn decode_request<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T> {
    let mut decoder = serde_json::Deserializer::from_slice(body);
    let request = deserialize_object(&mut decoder)?;
    decoder.end()?;
    Ok(request)
}

fn deserialize_object<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct ObjectVisitor<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a query object")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            map: A,
        ) -> std::result::Result<T, A::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
struct GroupCounts {
    active: usize,
    expired: usize,
    saved: usize,
    all: usize,
}

#[derive(Serialize)]
#[serde(untagged)]
enum MarketUpdate<'a> {
    Full {
        markets: Vec<MarketSummary<'a>>,
    },
    Reorder {
        #[serde(rename = "marketOrder")]
        order: Vec<&'a str>,
    },
}

#[derive(Serialize)]
struct BrowsePage<'a> {
    total: usize,
    rows: Vec<ListingSummary<'a>>,
    groups: &'a GroupCounts,
    vehicle_counts: &'a VehicleCounts,
    revision: &'a str,
    empty: bool,
    #[serde(flatten)]
    markets: MarketUpdate<'a>,
}

#[derive(Serialize)]
struct ListingOptions {
    makes: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    styles: BTreeSet<String>,
    models: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    motorcycle_models: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    market_labels: BTreeMap<String, String>,
    locations: Vec<String>,
    attributes: BTreeMap<String, BTreeSet<String>>,
    top: i64,
}

#[derive(Serialize)]
#[serde(untagged)]
enum PriceDistribution {
    Bins { bins: Vec<usize> },
    Ranges { ranges: Vec<usize> },
}

impl Default for PriceDistribution {
    fn default() -> Self {
        Self::Bins { bins: Vec::new() }
    }
}

#[derive(Default, Serialize)]
struct MarketStatistics {
    median: Option<f64>,
    min: Option<i64>,
    max: Option<i64>,
    count: usize,
    priced: usize,
    #[serde(flatten)]
    distribution: PriceDistribution,
}

#[derive(Serialize)]
struct MarketSummary<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'a str>,
    key: &'a str,
    #[serde(flatten)]
    statistics: &'a MarketStatistics,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<&'a str>,
}

#[derive(Serialize)]
struct MarketPoint<'a> {
    rank: usize,
    bin: usize,
    total: usize,
    listing_id: &'a str,
    title: Option<String>,
    price: Option<i64>,
    delta: Option<f64>,
    kilometres: Option<i64>,
    photo: Option<String>,
    location: Option<String>,
    transmission: Option<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum PointResponse<'a> {
    Single(MarketPoint<'a>),
    Batch(Vec<MarketPoint<'a>>),
}

#[derive(Serialize)]
struct RelatedListing {
    listing_id: String,
    price: Option<i64>,
    date_scraped: Option<String>,
}

#[derive(Serialize)]
struct ListingRecord<'a> {
    vehicle_type: VehicleType,
    canonical_model: Option<String>,
    listing_id: &'a str,
    title: Option<String>,
    price: Option<i64>,
    kilometres: Option<i64>,
    year: Option<i64>,
    make: Option<String>,
    model: Option<String>,
    url: Option<String>,
    date_scraped: Option<String>,
    is_new: Option<i64>,
    listed_as: Option<String>,
    region_id: Option<i64>,
    expired_at: Option<String>,
    last_seen: Option<String>,
    photo: Option<String>,
    location: Option<String>,
    fuel: Option<String>,
    engine: Option<String>,
    photos: Vec<String>,
    specs: V,
    // Null until its page has been read, then possibly empty.
    description: Option<String>,
    details_at: Option<i64>,
    relisted_as: Option<String>,
    dropped: Option<i64>,
    prices: Vec<prices::Point>,
}

#[derive(Serialize)]
struct VehicleDetail<'a> {
    #[serde(flatten)]
    listing: ListingRecord<'a>,
    delta: Option<f64>,
    #[serde(rename = "inScope")]
    in_scope: bool,
    median: Option<f64>,
    similar: usize,
    inventory: String,
    related: Vec<RelatedListing>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReviewQuery {
    summary: bool,
    start: usize,
    visible: Option<Vec<String>>,
    listing_id: Option<String>,
}

#[derive(Serialize)]
struct ReviewDetail<'a> {
    item: Option<deals::ReviewItem<'a>>,
    inventory: String,
}

#[derive(Serialize)]
struct ReviewBadges<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    expires: Option<i64>,
    revision: &'a str,
    total: usize,
    matches: Vec<String>,
}

#[derive(Serialize)]
struct ReviewRow<'a> {
    #[serde(flatten)]
    item: deals::ReviewItem<'a>,
    photo: Option<String>,
    kilometres: Option<i64>,
    location: Option<String>,
    date_scraped: Option<String>,
}

#[derive(Serialize)]
struct ReviewPage<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    expires: Option<i64>,
    start: usize,
    items: Vec<ReviewRow<'a>>,
    // When nothing matches, the vehicles that came closest.
    near: Vec<ReviewRow<'a>>,
    // Matches that have not been sent yet.
    waiting: usize,
    watches: std::collections::BTreeMap<&'a str, usize>,
    channels: &'a BTreeSet<&'static str>,
    revision: &'a str,
    total: usize,
}

fn review_row<'a>(c: &Connection, item: &'a deals::Item) -> Result<ReviewRow<'a>> {
    let mut st = c.prepare_cached(
        "SELECT photo,kilometres,location,date_scraped FROM listings WHERE listing_id=?",
    )?;
    Ok(st.query_row([item.id()], |r| {
        Ok(ReviewRow {
            item: item.review(),
            photo: r.get(0)?,
            kilometres: r.get(1)?,
            location: r.get(2)?,
            date_scraped: r.get(3)?,
        })
    })?)
}

struct Preview {
    created: i64,
    expires: i64,
    items: Vec<deals::Item>,
    positions: HashMap<String, usize>,
    channels: BTreeSet<&'static str>,
    revision: String,
}
impl Preview {
    fn load(c: &Connection) -> Result<Self> {
        let items = deals::preview(c)?;
        let channels = items
            .iter()
            .flat_map(|i| i.channels().iter().copied())
            .collect();
        let positions = items
            .iter()
            .enumerate()
            .map(|(rank, item)| (item.id().to_owned(), rank))
            .collect();
        let mut hash = DefaultHasher::new();
        for item in &items {
            (item.id(), item.channels()).hash(&mut hash);
        }
        Ok(Self {
            created: deals::materialized::now(),
            expires: items.iter().map(|i| i.expires).min().unwrap_or(i64::MAX),
            items,
            positions,
            channels,
            revision: hash.finish().to_string(),
        })
    }
    fn page(&self, c: &Connection, args: ReviewQuery, inventory: i64) -> Result<String> {
        if let Some(id) = args.listing_id {
            let item = self.positions.get(&id).map(|&i| self.items[i].review());
            return Ok(serde_json::to_string(&ReviewDetail {
                item,
                inventory: inventory.to_string(),
            })?);
        }
        // Deal windows are local wall-clock seconds. Send the remaining
        // lifetime against a Unix clock so browsers can expire badge caches.
        let expires = (self.expires != i64::MAX)
            .then(|| chrono::Utc::now().timestamp() + (self.expires - deals::materialized::now()));
        if let Some(mut ids) = args.visible {
            ids.retain(|id| self.positions.contains_key(id));
            return Ok(serde_json::to_string(&ReviewBadges {
                expires,
                revision: &self.revision,
                total: self.items.len(),
                matches: ids,
            })?);
        }
        let start = args.start.min(self.items.len().saturating_sub(1) / 50 * 50);
        let row = |i| review_row(c, i);
        let shown = if args.summary { 0 } else { 50 };
        let items = self.items.iter().skip(start).take(shown).map(row);
        let items = items.collect::<Result<Vec<_>>>()?;
        let closest = if self.items.is_empty() && !args.summary {
            deals::near(c)?
        } else {
            Vec::new()
        };
        let near = closest.iter().map(row).collect::<Result<Vec<_>>>()?;
        let mut watches = std::collections::BTreeMap::new();
        for rule in self.items.iter().flat_map(deals::Item::rules) {
            *watches.entry(rule.as_str()).or_default() += 1;
        }
        Ok(serde_json::to_string(&ReviewPage {
            expires,
            start,
            items,
            near,
            waiting: self
                .items
                .iter()
                .filter(|i| !i.channels().is_empty())
                .count(),
            watches,
            channels: &self.channels,
            revision: &self.revision,
            total: self.items.len(),
        })?)
    }
}

#[derive(Default)]
pub struct Cache {
    version: (i64, i64, i64),
    index: Option<Index>,
    preview: Option<Preview>,
}
pub static SEARCH_EPOCH: AtomicI64 = AtomicI64::new(0);
pub static EPOCH: AtomicI64 = AtomicI64::new(0);
impl Cache {
    #[cfg(test)]
    fn read(&mut self, c: &Connection, route: &str, args: V) -> Result<String> {
        self.read_query(c, ReadQuery::parse(route, &serde_json::to_vec(&args)?)?)
    }

    pub(super) fn read_query(&mut self, c: &Connection, query: ReadQuery) -> Result<String> {
        let review = query.is_review();
        let ReadQuery(query) = query;
        let (listings, sent) =
            c.query_row("SELECT listings,sent FROM read_revisions", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?;
        let version = if review {
            (listings, sent, EPOCH.load(Ordering::Acquire))
        } else {
            (listings, 0, SEARCH_EPOCH.load(Ordering::Acquire))
        };
        if version != self.version {
            if let Some(mut index) = self.index.take()
                && !review
                && version.2 == self.version.2
                && index.refresh(c, self.version.0, listings)?
            {
                self.index = Some(index);
            }
            self.preview = None;
            self.version = version;
        }
        if let ReadRequest::Review(query) = query {
            if self
                .preview
                .as_ref()
                .is_none_or(|p| !(p.created..p.expires).contains(&deals::materialized::now()))
            {
                self.preview = Some(Preview::load(c)?);
                // The preview owns its own WAL transaction. A write between
                // the generation check and that snapshot must not label new
                // rule evidence with an older vehicle's inventory revision.
                if query.listing_id.is_some() {
                    let current: i64 =
                        c.query_row("SELECT listings FROM read_revisions", [], |r| r.get(0))?;
                    if listings != current {
                        self.preview = None;
                        return Ok(serde_json::to_string(&ReviewDetail {
                            item: None,
                            inventory: current.to_string(),
                        })?);
                    }
                }
            }
            return self.preview.as_ref().unwrap().page(c, query, listings);
        }
        if self.index.is_none() {
            self.index = Some(Index::load(c, None)?)
        }
        let index = self.index.as_mut().unwrap();
        match query {
            ReadRequest::Options => Ok(serde_json::to_string(index.options())?),
            ReadRequest::Listing { mut scope, query } => {
                // Car and motorcycle markets are disjoint. Switching type only
                // changes row visibility, never a market's median or sort keys.
                let kind = scope.vehicle_type.take();
                if index.selected_type != kind {
                    index.selected_type = kind;
                    index.query = None;
                }
                if index.scope.as_ref() != Some(&scope) {
                    index.reprice(scope, None);
                }
                match query {
                    ListingQuery::Browse(query) => index.page(c, *query),
                    ListingQuery::Point(query) => {
                        Ok(serde_json::to_string(&index.points(c, query)?)?)
                    }
                    ListingQuery::Vehicle { id } => {
                        let car = index.find_car(&id).context("Listing unavailable")?;
                        Ok(serde_json::to_string(&index.vehicle(c, car, listings)?)?)
                    }
                }
            }
            ReadRequest::Review(_) => unreachable!(),
        }
    }
}
#[derive(Default, Serialize)]
struct VehicleCounts {
    car: usize,
    motorcycle: usize,
}

#[derive(Serialize, Hash)]
struct BikeDetails {
    vehicle_type: &'static str,
    style: Option<String>,
    lams: &'static str,
    engine_cc: Option<u32>,
    engine_hours: Option<u32>,
}

#[derive(Default)]
struct SpecSnapshot {
    raw: String,
    fuel: String,
    engine: String,
    fields: String,
    slot: Option<usize>,
}

impl MarketScope {
    fn matches_bike(&self, bike: Option<&BikeDetails>) -> bool {
        let range = |value: Option<u32>, min: Option<u32>, max: Option<u32>| {
            min.is_none_or(|x| value.is_some_and(|v| v >= x))
                && max.is_none_or(|x| value.is_some_and(|v| v <= x))
        };
        self.style
            .as_deref()
            .is_none_or(|v| bike.and_then(|b| b.style.as_deref()) == Some(v))
            && self
                .lams
                .as_deref()
                .is_none_or(|v| bike.is_some_and(|b| b.lams == v))
            && range(
                bike.and_then(|b| b.engine_cc),
                self.engine_size_min,
                self.engine_size_max,
            )
            && range(
                bike.and_then(|b| b.engine_hours),
                self.engine_hours_min,
                self.engine_hours_max,
            )
    }
}

struct Car {
    bike: Option<Box<BikeDetails>>,
    // Offsets into a single buffer avoid two heap allocations per listing.
    start: usize,
    text: usize,
    end: usize,
    model: usize,
    place: usize,
    attrs: usize,
    date: usize,
    price: Option<i64>,
    km: Option<i64>,
    year: Option<i64>,
    // The other vehicles of the same model and a similar year.
    similar: usize,
    median: Option<f64>,
    delta: Option<f64>,
    expired: bool,
    relisted: bool,
    auction: bool,
    tracked: bool,
    included: bool,
}
#[derive(Default)]
struct Market {
    label: Option<String>,
    make: String,
    model: String,
    key: String,
    vehicle_type: VehicleType,
    count: usize,
    by_price: Vec<usize>,
    statistics: MarketStatistics,
    signature: u64,
    revision: String,
}

impl Market {
    fn summary(&self, include_revision: bool) -> MarketSummary<'_> {
        MarketSummary {
            label: self.label.as_deref(),
            key: &self.key,
            statistics: &self.statistics,
            revision: include_revision.then_some(&self.revision),
        }
    }
}
// The selection owns a single bounded response. A reprice or changed
// vehicle type invalidates the selection, forcing select() before reuse.
struct RenderedPage {
    start: usize,
    size: usize,
    reorder: bool,
    body: String,
}
#[derive(Default)]
struct Index {
    last_page: Option<RenderedPage>,
    selected_type: Option<VehicleType>,
    vehicle_counts: VehicleCounts,
    sorted_by: Option<(Sort, bool)>,
    rows: Vec<Car>,
    by_id: Vec<usize>,
    strings: String,
    dates: Vec<Option<String>>,
    retired: usize,
    models: Vec<Market>,
    places: Vec<String>,
    specs: Vec<filters::Attributes>,
    options: Option<ListingOptions>,
    scope: Option<MarketScope>,
    query: Option<BrowseFilter>,
    order: Vec<usize>,
    matches: Vec<usize>,
    // First occurrence of the previous nonempty query, independent of filters.
    text_offsets: Vec<usize>,
    groups: GroupCounts,
    markets: Vec<usize>,
    revision: String,
}
// Deals use the same range of years unless a watch sets another.
fn similar_years(year: i64) -> std::ops::RangeInclusive<i64> {
    year.saturating_sub(2)..=year.saturating_add(2)
}
// How many other vehicles there are, and their median price. `prices` ascend
// and hold the vehicle's `own` price once, unless it is not for comparison.
fn compare(prices: &[i64], own: Option<i64>) -> (usize, Option<f64>) {
    let n = prices.len() - usize::from(own.is_some());
    // Leaving out any one of several equal prices gives the same median.
    let at = |rank: usize| {
        let price = prices[rank];
        if own.is_some_and(|own| price >= own) {
            prices[rank + 1] as f64
        } else {
            price as f64
        }
    };
    (n, (n >= 2).then(|| (at(n / 2) + at((n - 1) / 2)) / 2.))
}
fn price_bin(price: i64, min: i64, max: i64) -> usize {
    if min == max {
        512
    } else {
        ((price - min) as f64 * 1024. / (max - min) as f64).round() as usize
    }
}
impl Index {
    fn load(c: &Connection, ids: Option<&HashSet<String>>) -> Result<Self> {
        let searches = filters::searches()?;
        let mut index = Self::default();
        let mut dates = HashMap::<String, usize>::new();
        let mut null_date = None;
        let mut last_date: Option<usize> = None;
        let mut models = HashMap::new();
        let mut name = String::new();
        let mut places = HashMap::new();
        let mut last_place: Option<usize> = None;
        let mut specs = HashMap::new();
        // Plates belong in search text, never in the normalisation key.
        // Bound the short-term cache even when every car has different attributes.
        let mut recent =
            std::collections::VecDeque::<([Option<String>; filters::FIELDS.len()], usize)>::new();
        // Interleaved cars and bikes should not evict each other's parsed specs.
        let mut previous = [SpecSnapshot::default(), SpecSnapshot::default()];
        let count: usize = if let Some(ids) = ids {
            ids.len()
        } else {
            c.query_row("SELECT count(*) FROM listings", [], |r| r.get(0))?
        };
        index.rows.reserve_exact(count);
        index.strings.reserve_exact(count.saturating_mul(64));
        let restrict = if ids.is_some() {
            "WHERE listing_id IN (SELECT value FROM json_each(?1))"
        } else {
            // Date order can jump between distant pages on every row.
            "NOT INDEXED"
        };
        let mut st=c.prepare_cached(&format!("SELECT listing_id,title,make,model,location,price,year,kilometres,specs,fuel,engine,expired_at,relisted_as,listed_as,date_scraped,vehicle_type,style,lams,engine_hours FROM listings {restrict}"))?;
        let mut rows = if let Some(ids) = ids {
            st.query([serde_json::to_string(ids)?])?
        } else {
            st.query([])?
        };
        while let Some(r) = rows.next()? {
            let s = |i: usize| {
                r.get_ref(i)
                    .ok()
                    .and_then(|v| v.as_str().ok())
                    .unwrap_or("")
            };
            let (id, place) = (s(0), s(4));
            let bike = s(15) == "motorcycle";
            let brand = vehicle::compact(s(2));
            let make = brand.as_ref();
            let code = vehicle::canonical(bike, make, s(3));
            let model = code.as_ref();
            name.clear();
            name.push_str(make);
            name.push(' ');
            name.push_str(model);
            let vehicle_type = if bike {
                name.push_str(" · Motorcycle");
                VehicleType::Motorcycle
            } else {
                VehicleType::Car
            };
            if name.is_ascii() {
                name.make_ascii_uppercase();
            } else {
                name = name.to_uppercase();
            }
            let key = match name.trim() {
                "" => "Unknown model",
                key => key,
            };
            let mid = models.get(key).copied().unwrap_or_else(|| {
                let id = index.models.len();
                models.insert(key.to_owned(), id);
                index.models.push(Market {
                    // Keep the comparison key stable across spelling variants.
                    // Use the original wording when compacting removed separators.
                    label: if (!bike && (make != s(2) || model != s(3)))
                        || (bike && !model.contains([' ', '-']) && model != s(3))
                    {
                        let suffix = if bike { " · Motorcycle" } else { "" };
                        let display_make = if bike { make } else { s(2) };
                        Some(format!("{} {}{suffix}", display_make, s(3)).to_uppercase())
                    } else {
                        None
                    },
                    make: s(2).to_ascii_lowercase(),
                    model: s(3).to_owned(),
                    key: key.to_owned(),
                    vehicle_type,
                    ..Market::default()
                });
                id
            });
            let loc = last_place
                .filter(|&i| index.places[i] == place)
                .unwrap_or_else(|| {
                    places.get(place).copied().unwrap_or_else(|| {
                        let id = index.places.len();
                        places.insert(place.to_owned(), id);
                        index.places.push(place.into());
                        id
                    })
                });
            last_place = Some(loc);
            let (raw, fuel, engine) = (s(8), s(9), s(10));
            let last = &mut previous[usize::from(bike)];
            let attrs = if let Some(slot) = last.slot
                && raw == last.raw
                && fuel == last.fuel
                && engine == last.engine
            {
                slot
            } else {
                // Ordinary flat string maps borrow directly from SQLite. Escaped
                // JSON or mixed field types use the same value semantics as alerts.
                let borrowed = serde_json::from_str::<std::collections::BTreeMap<&str, &str>>(raw);
                let owned = if borrowed.is_err() {
                    serde_json::from_str::<V>(raw).unwrap_or_default()
                } else {
                    V::Null
                };
                let get = |key: &str| match &borrowed {
                    Ok(map) => map.get(key).copied(),
                    Err(_) => owned[key].as_str(),
                };
                let values = filters::raw_attributes(get, Some(fuel), Some(engine));
                let slot = if let Some((_, slot)) = recent
                    .iter()
                    .find(|(key, _)| key.each_ref().map(Option::as_deref) == values)
                {
                    *slot
                } else {
                    let attrs = filters::normalized(values);
                    let slot = *specs.entry(attrs).or_insert_with_key(|attrs| {
                        index.specs.push(attrs.clone());
                        index.specs.len() - 1
                    });
                    if recent.len() == 8 {
                        recent.pop_back();
                    }
                    recent.push_front((values.map(|v| v.map(str::to_owned)), slot));
                    slot
                };
                last.slot = Some(slot);
                let fields = &mut last.fields;
                fields.clear();
                fields.push_str(get("Transmission").unwrap_or(""));
                fields.push(' ');
                fields.push_str(get("Number plate").unwrap_or(""));
                fields.push(' ');
                fields.push_str(get("Body style").unwrap_or(""));
                if bike {
                    fields.push(' ');
                    fields.push_str(get("Style").unwrap_or(""));
                }
                for (buffer, value) in [
                    (&mut last.raw, raw),
                    (&mut last.fuel, fuel),
                    (&mut last.engine, engine),
                ] {
                    buffer.clear();
                    buffer.push_str(value);
                }
                slot
            };
            let tracked = filters::tracked(
                &searches,
                vehicle_type == VehicleType::Motorcycle,
                make,
                model,
                &index.specs[attrs],
            );
            let date = r.get_ref(14)?.as_str().ok();
            let rank = last_date
                .filter(|&i| index.dates[i].as_deref() == date)
                .unwrap_or_else(|| match date {
                    Some(date) => dates.get(date).copied().unwrap_or_else(|| {
                        let rank = index.dates.len();
                        index.dates.push(Some(date.to_owned()));
                        dates.insert(date.to_owned(), rank);
                        rank
                    }),
                    None => *null_date.get_or_insert_with(|| {
                        index.dates.push(None);
                        index.dates.len() - 1
                    }),
                });
            last_date = Some(rank);
            let price: Option<i64> = r.get(5)?;
            let start = index.strings.len();
            index.strings.push_str(id);
            let search_start = index.strings.len();
            for (i, part) in [s(1), place, id, make, model, last.fields.as_str()]
                .iter()
                .enumerate()
            {
                if i > 0 {
                    index.strings.push(' ');
                }
                index.strings.push_str(part);
            }
            let text = &mut index.strings[search_start..];
            if text.is_ascii() {
                text.make_ascii_lowercase()
            } else {
                let lower = text.to_lowercase();
                index.strings.truncate(search_start);
                index.strings.push_str(&lower);
            }
            let bike = if vehicle_type == VehicleType::Motorcycle {
                Some(Box::new(BikeDetails {
                    vehicle_type: "motorcycle",
                    style: r.get(16)?,
                    lams: match s(17) {
                        "yes" => "yes",
                        "no" => "no",
                        _ => "unknown",
                    },
                    engine_hours: r.get(18)?,
                    engine_cc: index.specs[attrs]
                        .get("Engine size")
                        .and_then(|s| s.parse().ok()),
                }))
            } else {
                None
            };
            index.rows.push(Car {
                bike,
                start,
                text: search_start,
                end: index.strings.len(),
                model: mid,
                place: loc,
                attrs,
                date: rank,
                price,
                year: r.get(6)?,
                km: r.get(7)?,
                expired: !s(11).is_empty(),
                relisted: !s(12).is_empty(),
                auction: s(13) == "auctions",
                tracked,
                included: false,
                similar: 0,
                median: None,
                delta: None,
            });
        }
        if ids.is_none() {
            index.restore_order();
        }
        Ok(index)
    }
    fn refresh(&mut self, c: &Connection, from: i64, to: i64) -> Result<bool> {
        let gap = to - from;
        // Bound stale strings and retired dictionary entries between compactions.
        if !(1..=LOG_SIZE).contains(&gap) || self.retired > self.rows.len().max(4096) / 4 {
            return Ok(false);
        }
        let mut changes = c.prepare_cached(
            "SELECT revision,old_id,new_id FROM listing_changes WHERE revision>? ORDER BY revision",
        )?;
        let mut rows = changes.query([from])?;
        let mut ids = HashSet::new();
        for revision in from + 1..=to {
            let Some(r) = rows.next()? else {
                return Ok(false);
            };
            if r.get::<_, i64>(0)? != revision {
                return Ok(false);
            }
            for col in [1, 2] {
                if let Some(id) = r.get::<_, Option<String>>(col)? {
                    ids.insert(id);
                }
            }
        }
        let patch = Self::load(c, Some(&ids))?;
        self.merge(patch, ids);
        Ok(true)
    }

    fn merge(&mut self, patch: Self, mut ids: HashSet<String>) {
        // Local dictionary slots in the patch never escape into the main index.
        fn remap<T: Eq>(all: &mut Vec<T>, incoming: Vec<T>) -> Vec<usize> {
            incoming
                .into_iter()
                .map(|value| {
                    all.iter().position(|v| *v == value).unwrap_or_else(|| {
                        all.push(value);
                        all.len() - 1
                    })
                })
                .collect()
        }
        let places = remap(&mut self.places, patch.places);
        let specs = remap(&mut self.specs, patch.specs);
        let models: Vec<_> = patch
            .models
            .into_iter()
            .map(|m| {
                self.models
                    .iter()
                    .position(|old| old.key == m.key)
                    .unwrap_or_else(|| {
                        self.models.push(m);
                        self.models.len() - 1
                    })
            })
            .collect();
        let dates = remap(&mut self.dates, patch.dates);
        let offset = self.strings.len();
        self.strings.push_str(&patch.strings);
        let mut dirty = vec![false; self.models.len()];
        let mut removed = Vec::new();
        let mut added = Vec::new();
        for mut row in patch.rows {
            row.place = places[row.place];
            row.attrs = specs[row.attrs];
            row.model = models[row.model];
            row.date = dates[row.date];
            dirty[row.model] = true;
            let id = &patch.strings[row.start..row.text];
            ids.remove(id);
            row.start += offset;
            row.text += offset;
            row.end += offset;
            if let Some(i) = self.row_position(id) {
                let old = &mut self.rows[i];
                self.retired += 1;
                dirty[old.model] = true;
                if old.date == row.date {
                    *old = row;
                    continue;
                }
                removed.push(i);
            }
            added.push(row);
        }
        for id in ids {
            if let Some(i) = self.row_position(&id) {
                self.retired += 1;
                removed.push(i);
            }
        }
        if !removed.is_empty() || !added.is_empty() {
            self.merge_order(added, &removed);
            // Market point arrays refer to row positions, which may have moved.
            dirty.fill(true);
        }
        self.options = None;
        if let Some(scope) = self.scope.clone() {
            self.reprice(scope, Some(&dirty));
        }
    }

    fn row_id(&self, i: usize) -> &str {
        let row = &self.rows[i];
        &self.strings[row.start..row.text]
    }

    fn row_position(&self, id: &str) -> Option<usize> {
        self.by_id
            .binary_search_by(|&i| self.row_id(i).cmp(id))
            .ok()
            .map(|i| self.by_id[i])
    }

    fn find_car(&self, id: &str) -> Option<&Car> {
        self.row_position(id).map(|i| &self.rows[i])
    }

    fn restore_order(&mut self) {
        let mut by_id: Vec<_> = (0..self.rows.len()).collect();
        // Adaptive sorting exploits runs of ordered IDs in the table scan.
        by_id.sort_by(|&a, &b| self.row_id(a).cmp(self.row_id(b)));
        self.by_id = by_id;
        self.apply_date_order(&[]);
    }

    fn merge_order(&mut self, added: Vec<Car>, removed: &[usize]) {
        let start = self.rows.len();
        self.rows.extend(added);
        let mut by_id = std::mem::take(&mut self.by_id);
        if !removed.is_empty() {
            let mut retire = vec![false; start];
            for &i in removed {
                retire[i] = true;
            }
            by_id.retain(|&i| !retire[i]);
        }
        let mut incoming: Vec<_> = (start..self.rows.len()).collect();
        incoming.sort_unstable_by(|&a, &b| self.row_id(a).cmp(self.row_id(b)));
        if incoming.is_empty() {
            self.by_id = by_id;
        } else {
            let mut merged = Vec::with_capacity(by_id.len() + incoming.len());
            let mut existing = by_id.as_slice();
            for i in incoming {
                let split = existing.partition_point(|&old| self.row_id(old) < self.row_id(i));
                merged.extend_from_slice(&existing[..split]);
                merged.push(i);
                existing = &existing[split..];
            }
            merged.extend_from_slice(existing);
            self.by_id = merged;
        }
        self.apply_date_order(removed);
    }

    fn apply_date_order(&mut self, removed: &[usize]) {
        // Preserve SQLite DESC (NULL last) and the stable ID tie-break for every sort.
        if !self.dates.is_sorted_by(|a, b| a >= b) {
            let mut order: Vec<_> = (0..self.dates.len()).collect();
            order.sort_unstable_by(|&a, &b| self.dates[b].cmp(&self.dates[a]));
            let mut ranks = vec![0; order.len()];
            for (rank, &i) in order.iter().enumerate() {
                ranks[i] = rank;
            }
            self.dates = order.into_iter().map(|i| self.dates[i].take()).collect();
            for row in &mut self.rows {
                row.date = ranks[row.date];
            }
        }

        // Walk IDs once to fill date buckets, then move each row to its final slot.
        let mut positions = vec![0; self.rows.len()];
        if self.dates.len() <= 1 {
            for (position, i) in self.by_id.iter_mut().enumerate() {
                positions[*i] = position;
                *i = position;
            }
        } else {
            let mut starts = vec![0; self.dates.len()];
            for &i in &self.by_id {
                starts[self.rows[i].date] += 1;
            }
            let mut start = 0;
            for count in &mut starts {
                let end = start + *count;
                *count = start;
                start = end;
            }
            for i in &mut self.by_id {
                let next = &mut starts[self.rows[*i].date];
                positions[*i] = *next;
                *i = *next;
                *next += 1;
            }
        }
        for (i, &old) in removed.iter().enumerate() {
            positions[old] = self.by_id.len() + i;
        }
        for i in 0..positions.len() {
            while positions[i] != i {
                let j = positions[i];
                self.rows.swap(i, j);
                positions.swap(i, j);
            }
        }
        self.rows.truncate(self.by_id.len());
    }

    fn options(&mut self) -> &ListingOptions {
        self.options.get_or_insert_with(|| {
            let mut attributes = BTreeMap::<&str, BTreeSet<&str>>::new();
            let mut models = Vec::new();
            let mut motorcycle_models = Vec::new();
            let mut market_labels = BTreeMap::new();
            let mut makes = BTreeMap::<String, BTreeMap<String, BTreeSet<String>>>::new();
            let mut styles = BTreeSet::new();
            let mut locations = Vec::new();
            let mut used_models = vec![false; self.models.len()];
            let mut used_places = vec![false; self.places.len()];
            let mut used_specs = vec![false; self.specs.len()];
            let mut top = 10000;
            for v in &self.rows {
                if let Some(style) = v.bike.as_ref().and_then(|b| b.style.as_ref())
                    && !styles.contains(style)
                {
                    styles.insert(style.clone());
                }
                top = top.max(v.price.unwrap_or_default());
                if !std::mem::replace(&mut used_models[v.model], true) {
                    let market = &self.models[v.model];
                    if market.vehicle_type == VehicleType::Motorcycle {
                        motorcycle_models.push(market.key.clone());
                    }
                    if let Some(label) = &market.label {
                        market_labels.insert(market.key.clone(), label.clone());
                    }
                    if !market.make.is_empty() && !market.model.is_empty() {
                        makes
                            .entry(market.vehicle_type.as_str().into())
                            .or_default()
                            .entry(market.make.clone())
                            .or_default()
                            .insert(market.model.clone());
                    }
                    models.push(market.key.clone());
                }
                if !std::mem::replace(&mut used_places[v.place], true)
                    && !self.places[v.place].is_empty()
                {
                    locations.push(self.places[v.place].clone());
                }
                if !std::mem::replace(&mut used_specs[v.attrs], true) {
                    for (k, value) in &self.specs[v.attrs] {
                        attributes.entry(k).or_default().insert(value);
                    }
                }
            }
            ListingOptions {
                makes,
                styles,
                models,
                motorcycle_models,
                market_labels,
                locations,
                attributes: attributes
                    .into_iter()
                    .map(|(key, values)| {
                        (
                            key.to_owned(),
                            values.into_iter().map(str::to_owned).collect(),
                        )
                    })
                    .collect(),
                top,
            }
        })
    }

    fn reprice(&mut self, scope: MarketScope, dirty: Option<&[bool]>) {
        let changed = |model: usize| dirty.is_none_or(|flags| flags[model]);
        let valid: Vec<_> = self
            .specs
            .iter()
            .map(|a| {
                scope
                    .specs
                    .iter()
                    .all(|(name, wanted)| a.get(name) == Some(wanted))
            })
            .collect();
        for (i, m) in self.models.iter_mut().enumerate() {
            if !changed(i) {
                continue;
            }
            m.count = 0;
            m.by_price.clear()
        }
        for (i, v) in self.rows.iter_mut().enumerate() {
            if !changed(v.model) {
                continue;
            }
            v.included = (scope.outside || v.tracked)
                && valid[v.attrs]
                && scope.matches_bike(v.bike.as_deref());
            if !v.included || v.expired || v.relisted {
                continue;
            }
            let m = &mut self.models[v.model];
            m.count += 1;
            if !v.auction && v.price.is_some_and(|p| p > 0) {
                m.by_price.push(i)
            }
        }
        for (i, m) in self.models.iter_mut().enumerate() {
            if !changed(i) {
                continue;
            }
            let ids = &mut m.by_price;
            ids.sort_unstable_by_key(|&i| (self.rows[i].price, i));
            let n = ids.len();
            let price = |i: usize| self.rows[ids[i]].price.unwrap();
            let min = (n > 0).then(|| price(0));
            let max = (n > 0).then(|| price(n - 1));
            let median = (n >= 2).then(|| (price(n / 2) as f64 + price((n - 1) / 2) as f64) / 2.);
            let mut bins = Vec::new();
            for i in 0..n {
                let bin = price_bin(price(i), price(0), price(n - 1));
                if bins.last() != Some(&bin) {
                    bins.push(bin)
                }
            }
            // Encode consecutive occupied pixels as inclusive runs only when smaller.
            let mut ranges = Vec::new();
            for &bin in &bins {
                match ranges.last_mut() {
                    Some(end) if *end + 1 == bin => *end = bin,
                    _ => ranges.extend([bin, bin]),
                }
            }
            let distribution = if ranges.len() < bins.len() {
                PriceDistribution::Ranges { ranges }
            } else {
                PriceDistribution::Bins { bins }
            };
            m.statistics = MarketStatistics {
                median,
                min,
                max,
                count: m.count,
                priced: n,
                distribution,
            };
            // Keep the same fingerprint as the wire object without its revision.
            m.signature = fingerprint(json!(m.summary(false)));
            m.revision = m.signature.to_string();
        }
        // The prices around each year, in ascending order like `by_price`.
        let mut nearby: HashMap<(usize, i64), Vec<i64>> = HashMap::new();
        for (i, m) in self.models.iter().enumerate() {
            if !changed(i) {
                continue;
            }
            for v in m.by_price.iter().map(|&i| &self.rows[i]) {
                let (Some(year), Some(price)) = (v.year, v.price) else {
                    continue;
                };
                for near in similar_years(year) {
                    nearby.entry((i, near)).or_default().push(price);
                }
            }
        }
        for v in &mut self.rows {
            if !changed(v.model) {
                continue;
            }
            let price = v
                .price
                .filter(|&p| p > 0 && v.included && !v.expired && !v.auction);
            (v.similar, v.median) = v
                .year
                .and_then(|year| nearby.get(&(v.model, year)))
                .map_or((0, None), |prices| {
                    compare(prices, price.filter(|_| !v.relisted))
                });
            v.delta = price.zip(v.median).map(|(p, m)| p as f64 - m);
        }
        self.scope = Some(scope);
        self.sorted_by = None;
        self.order.clear();
        self.query = None;
    }

    fn select(&mut self, args: BrowseFilter) {
        self.last_page = None;
        let BrowseFilter {
            q,
            location,
            model,
            tab,
            sort,
            descending,
            saved,
            low,
            high,
            watch: _,
            found,
        } = &args;
        let (mut active, mut expired, mut marked) = (0, 0, 0);
        let finder = memchr::memmem::Finder::new(q.as_bytes());
        // A compact model query can match even when the seller's title uses
        // different separators. Keep normal free text and its offset cache intact.
        let compact_query = vehicle::compact(q);
        let aliases: Vec<bool> = if compact_query.is_empty() || compact_query == q.as_str() {
            Vec::new()
        } else {
            self.models
                .iter()
                .map(|m| {
                    let make = vehicle::compact(&m.make);
                    let model = vehicle::compact(&m.model);
                    compact_query.eq_ignore_ascii_case(&model)
                        || compact_query.eq_ignore_ascii_case(&make)
                        || compact_query.eq_ignore_ascii_case(&format!("{make}{model}"))
                })
                .collect()
        };
        let previous = self.query.as_ref().map_or("", |query| query.q.as_str());
        let extending = !previous.is_empty() && q.starts_with(previous);
        if q.is_empty() {
            self.text_offsets.clear();
        } else {
            self.text_offsets.resize(self.rows.len(), usize::MAX);
        }
        let mut mask = vec![false; self.rows.len()];
        let mut counts = VehicleCounts::default();
        self.matches.clear();
        for (i, v) in self.rows.iter().enumerate() {
            if !q.is_empty() {
                let offset = &mut self.text_offsets[i];
                let text = &self.strings.as_bytes()[v.text..v.end];
                if extending && *offset != usize::MAX {
                    // A later occurrence may still match when the first one fails.
                    if !text[*offset..].starts_with(q.as_bytes()) {
                        let start = *offset + 1;
                        *offset = finder
                            .find(&text[start..])
                            .map_or(usize::MAX, |n| start + n);
                    }
                } else if !extending {
                    *offset = finder.find(text).unwrap_or(usize::MAX);
                }
                if *offset == usize::MAX && !aliases.get(v.model).copied().unwrap_or(false) {
                    continue;
                }
            }
            let p = v.price.unwrap_or_default();
            if !v.included
                || p < *low
                || (*high > 0 && (p == 0 || p > *high))
                || (!location.is_empty() && self.places[v.place] != *location)
                || (!model.is_empty() && self.models[v.model].key != *model)
                || found
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(&self.strings[v.start..v.text]))
            {
                continue;
            }
            let is_saved = !saved.is_empty() && saved.contains(&self.strings[v.start..v.text]);
            let visible = *tab == Tab::All
                || (*tab == Tab::Saved && is_saved)
                || (*tab == Tab::Active && !v.expired)
                || (*tab == Tab::Expired && v.expired);
            let kind = self.models[v.model].vehicle_type;
            if visible {
                match kind {
                    VehicleType::Car => counts.car += 1,
                    VehicleType::Motorcycle => counts.motorcycle += 1,
                }
            }
            if self.selected_type.is_some_and(|t| t != kind) {
                continue;
            }
            if v.expired {
                expired += 1;
            } else {
                active += 1;
            }
            marked += usize::from(is_saved);
            mask[i] = visible;
        }
        self.vehicle_counts = counts;
        self.groups = GroupCounts {
            active,
            expired,
            saved: marked,
            all: active + expired,
        };
        if self.sorted_by != Some((*sort, *descending)) {
            self.sorted_by = Some((*sort, *descending));
            self.order.clear();
            self.order.extend(0..self.rows.len());
            let key = |i: usize| {
                let v = &self.rows[i];
                match sort {
                    Sort::Year => v.year.map(|n| n as f64),
                    Sort::Price => v.price.map(|n| n as f64),
                    Sort::Kilometres => v.km.map(|n| n as f64),
                    Sort::DateScraped => Some(-(v.date as f64)),
                    Sort::Delta => v.delta,
                }
                .map(|n| if *descending { -n } else { n })
                .unwrap_or(f64::INFINITY)
            };
            // Sort compact keys once. Ties retain the database's first-seen and ID order.
            self.order.sort_by_cached_key(|&i| {
                let bits = key(i).to_bits() as i64;
                bits ^ (((bits >> 63) as u64 >> 1) as i64)
            });
        }
        self.matches
            .extend(self.order.iter().copied().filter(|&i| mask[i]));
        let mut seen = vec![false; self.models.len()];
        self.markets.clear();
        for &i in &self.matches {
            let v = &self.rows[i];
            if !v.expired && !seen[v.model] && self.models[v.model].count > 0 {
                seen[v.model] = true;
                self.markets.push(v.model)
            }
        }
        // A sort or search can change the order without changing any chart geometry.
        let mut signatures = self
            .markets
            .iter()
            .map(|&i| self.models[i].signature)
            .collect::<Vec<_>>();
        signatures.sort_unstable();
        self.revision = fingerprint(signatures).to_string();
        self.query = Some(args);
    }

    // What a watch found, without vehicles that lack the details it asks for.
    fn found_by(&self, c: &Connection, id: &str) -> Result<HashSet<String>> {
        let _guard = CONFIG.read().unwrap();
        let Some(watch) = watch::book()?.watches.into_iter().find(|w| w.id == id) else {
            return Ok(HashSet::new());
        };
        let search = [watch.search()];
        let outside = self.scope.as_ref().is_some_and(|s| s.outside);
        let mut ids = watch::vehicles(c, id)?;
        ids.retain(|id| {
            self.find_car(id).is_some_and(|car| {
                let m = &self.models[car.model];
                let bike = m.vehicle_type == VehicleType::Motorcycle;
                outside
                    || filters::tracked(&search, bike, &m.make, &m.model, &self.specs[car.attrs])
            })
        });
        Ok(ids)
    }

    fn page(&mut self, c: &Connection, mut query: BrowseQuery) -> Result<String> {
        if !query.filter.watch.is_empty() {
            query.filter.found = Some(self.found_by(c, &query.filter.watch)?);
        }
        if self.query.as_ref() != Some(&query.filter) {
            self.select(query.filter);
        }
        let total = self.matches.len();
        let size = query.size.clamp(1, 100);
        let start = query.page.min(total.saturating_sub(1) / size) * size;
        let reorder = query.known.as_deref() == Some(&self.revision);
        if let Some(last) = &self.last_page
            && (last.start, last.size, last.reorder) == (start, size, reorder)
        {
            return Ok(last.body.clone());
        }
        let rows = self.summaries(c, &self.matches[start..(start + size).min(total)])?;
        let markets = if reorder {
            MarketUpdate::Reorder {
                order: self
                    .markets
                    .iter()
                    .map(|&i| self.models[i].key.as_str())
                    .collect(),
            }
        } else {
            MarketUpdate::Full {
                markets: self
                    .markets
                    .iter()
                    .map(|&i| self.models[i].summary(true))
                    .collect(),
            }
        };
        let body = serde_json::to_string(&BrowsePage {
            total,
            rows,
            groups: &self.groups,
            vehicle_counts: &self.vehicle_counts,
            revision: &self.revision,
            empty: self.rows.is_empty(),
            markets,
        })?;
        self.last_page = (body.len() <= 256 * 1024).then(|| RenderedPage {
            start,
            size,
            reorder,
            body: body.clone(),
        });
        Ok(body)
    }

    fn points(&self, c: &Connection, query: PointQuery) -> Result<PointResponse<'_>> {
        let market = self
            .models
            .iter()
            .find(|m| m.key == query.key && self.selected_type.is_none_or(|t| t == m.vehicle_type))
            .context("Market unavailable")?;
        let ids = &market.by_price;
        let total = ids.len();
        ensure!(total >= 2, "Market changed");
        let price = |i: usize| self.rows[i].price.unwrap();
        let bin = |i: usize| price_bin(price(i), price(ids[0]), price(ids[total - 1]));
        let rank = match query.selection {
            PointSelection::Overview => 0,
            PointSelection::Single(position) | PointSelection::Window(position) => match position {
                PointPosition::Rank(rank) => rank,
                PointPosition::Bin(target) => {
                    let rank = ids.partition_point(|&i| bin(i) < target);
                    ensure!(rank < total && bin(ids[rank]) == target, "Market changed");
                    rank
                }
            },
        };
        ensure!(rank < total, "Listing unavailable");
        let mut stmt = c.prepare_cached(
            "SELECT title,photo,location,CASE WHEN json_valid(specs)
            THEN json_extract(specs,'$.Transmission') END FROM listings WHERE listing_id=?",
        )?;
        let mut point = |rank: usize| -> Result<MarketPoint<'_>> {
            let i = ids[rank];
            let car = &self.rows[i];
            let id = &self.strings[car.start..car.text];
            Ok(stmt.query_row([id], |r| {
                Ok(MarketPoint {
                    rank,
                    bin: bin(i),
                    total,
                    listing_id: id,
                    title: r.get(0)?,
                    price: car.price,
                    delta: car.delta,
                    kilometres: car.km,
                    photo: r.get(1)?,
                    location: r.get(2)?,
                    transmission: r.get(3)?,
                })
            })?)
        };
        match query.selection {
            PointSelection::Overview => {
                // One point per visible position on large markets.
                let mut points = Vec::with_capacity(total.min(1025));
                let mut at = 0;
                while at < total {
                    points.push(point(at)?);
                    let current = bin(ids[at]);
                    at += 1;
                    if total > 1025 {
                        at += ids[at..].partition_point(|&i| bin(i) == current);
                    }
                }
                Ok(PointResponse::Batch(points))
            }
            PointSelection::Window(_) => {
                let start = rank.saturating_sub(32);
                Ok(PointResponse::Batch(
                    (start..total.min(start + 64))
                        .map(point)
                        .collect::<Result<_>>()?,
                ))
            }
            PointSelection::Single(_) => Ok(PointResponse::Single(point(rank)?)),
        }
    }

    fn summaries<'a>(
        &'a self,
        c: &Connection,
        positions: &[usize],
    ) -> Result<Vec<ListingSummary<'a>>> {
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<_> = positions.iter().map(|&i| self.row_id(i)).collect();
        let mut stmt = c.prepare_cached(
            "SELECT title,photo,location,date_scraped,fuel,engine,
            CASE WHEN json_valid(specs) THEN json_extract(specs,'$.Transmission') END,
            expired_at,relisted_as,listed_as,j.key
            FROM json_each(?1) j JOIN listings ON listing_id=j.value",
        )?;
        let mut rows = stmt.query([serde_json::to_string(&ids)?])?;
        // json_each supplies the original array index regardless of SQLite join order.
        let mut page: Vec<_> = (0..positions.len()).map(|_| None).collect();
        while let Some(r) = rows.next()? {
            let offset: usize = r.get(10)?;
            let car = &self.rows[positions[offset]];
            let id = ids[offset];
            let mut row = ListingSummary {
                bike: car.bike.as_deref(),
                listing_id: id,
                title: r.get(0)?,
                photo: r.get(1)?,
                location: r.get(2)?,
                date_scraped: r.get(3)?,
                fuel: r.get(4)?,
                engine: r.get(5)?,
                transmission: r.get(6)?,
                expired_at: r.get(7)?,
                relisted_as: r.get(8)?,
                listed_as: r.get(9)?,
                price: car.price,
                dropped: prices::dropped(&prices::history(c, id, None)?, car.price),
                kilometres: car.km,
                delta: car.delta,
                in_scope: car.included,
                median: car.median,
                similar: car.similar,
                revision: String::new(),
            };
            row.revision = fingerprint((
                row.bike,
                (
                    &row.title,
                    &row.photo,
                    &row.location,
                    &row.date_scraped,
                    &row.fuel,
                    &row.engine,
                    &row.transmission,
                ),
                (
                    &row.expired_at,
                    &row.relisted_as,
                    &row.listed_as,
                    row.price,
                    row.dropped,
                    row.kilometres,
                    row.delta.map(f64::to_bits),
                    row.median.map(f64::to_bits),
                    row.similar,
                    row.in_scope,
                ),
            ))
            .to_string();
            page[offset] = Some(row);
        }
        page.into_iter()
            .map(|row| row.context("Listing unavailable"))
            .collect()
    }
    fn vehicle(&self, c: &Connection, car: &Car, inventory: i64) -> Result<VehicleDetail<'_>> {
        let id = &self.strings[car.start..car.text];
        let (listing, related) = stored_vehicle(c, id)?;
        Ok(VehicleDetail {
            listing,
            delta: car.delta,
            in_scope: car.included
                && self
                    .selected_type
                    .is_none_or(|t| self.models[car.model].vehicle_type == t),
            median: car.median,
            similar: car.similar,
            inventory: inventory.to_string(),
            related,
        })
    }
}

fn stored_vehicle<'a>(
    c: &Connection,
    id: &'a str,
) -> Result<(ListingRecord<'a>, Vec<RelatedListing>)> {
    let mut stmt = c.prepare_cached(
            "SELECT title,price,kilometres,year,make,model,url,date_scraped,is_new,listed_as,
                region_id,expired_at,last_seen,photo,location,fuel,engine,specs,details_at,relisted_as,photos,canonical_model,vehicle_type,description
             FROM listings WHERE listing_id=?",
        )?;
    let mut listing = stmt.query_row([id], |r| {
        Ok(ListingRecord {
            vehicle_type: if r.get_ref(22)?.as_str().ok() == Some("motorcycle") {
                VehicleType::Motorcycle
            } else {
                VehicleType::Car
            },
            canonical_model: r.get(21)?,
            listing_id: id,
            title: r.get(0)?,
            price: r.get(1)?,
            kilometres: r.get(2)?,
            year: r.get(3)?,
            make: r.get(4)?,
            model: r.get(5)?,
            url: r.get(6)?,
            date_scraped: r.get(7)?,
            is_new: r.get(8)?,
            listed_as: r.get(9)?,
            region_id: r.get(10)?,
            expired_at: r.get(11)?,
            last_seen: r.get(12)?,
            photo: r.get(13)?,
            location: r.get(14)?,
            fuel: r.get(15)?,
            engine: r.get(16)?,
            specs: r
                .get_ref(17)?
                .as_str()
                .ok()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default(),
            description: r.get(23)?,
            details_at: r.get(18)?,
            relisted_as: r.get(19)?,
            dropped: None,
            prices: Vec::new(),
            photos: r
                .get_ref(20)?
                .as_str()
                .ok()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default(),
        })
    })?;
    listing.prices = prices::history(c, id, listing.date_scraped.as_deref())?;
    listing.dropped = prices::dropped(&listing.prices, listing.price);
    let mut stmt = c.prepare_cached(
        "SELECT listing_id,price,date_scraped FROM listings
             WHERE relisted_as=?1 OR listing_id=?2 ORDER BY date_scraped DESC,listing_id",
    )?;
    let related = stmt
        .query_map(params![id, listing.relisted_as], |r| {
            Ok(RelatedListing {
                listing_id: r.get(0)?,
                price: r.get(1)?,
                date_scraped: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((listing, related))
}

// Detail reads must not build or reprice the dashboard's in-memory market index.
pub(super) fn vehicle_record(c: &Connection, id: &str) -> Result<V> {
    let tx = c.unchecked_transaction()?;
    let (listing, related) = stored_vehicle(&tx, id)?;
    // Match the outside=true dashboard comparison using only this make/model.
    let inventory: i64 = tx.query_row("SELECT listings FROM read_revisions", [], |r| r.get(0))?;
    let make = listing.make.as_deref().map(vehicle::compact);
    let kind = listing.vehicle_type.as_str();
    let years = listing.year.map(similar_years);
    let prices = tx
        .prepare_cached("SELECT price FROM listings WHERE canonical_make IS ?1 COLLATE NOCASE AND canonical_model IS ?2 COLLATE NOCASE AND vehicle_type=?3 AND expired_at IS NULL AND relisted_as IS NULL AND price>0 AND coalesce(listed_as,'')<>'auctions' AND year BETWEEN ?4 AND ?5 AND listing_id<>?6 ORDER BY price")?
        .query_map(
            params![
                make,
                listing.canonical_model,
                kind,
                years.as_ref().map(|y| *y.start()),
                years.as_ref().map(|y| *y.end()),
                id
            ],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let (similar, median) = compare(&prices, None);
    let delta = listing
        .price
        .filter(|&p| {
            p > 0
                && listing.expired_at.is_none()
                && listing.listed_as.as_deref() != Some("auctions")
        })
        .and_then(|p| median.map(|m| p as f64 - m));
    Ok(serde_json::to_value(VehicleDetail {
        listing,
        related,
        median,
        delta,
        similar,
        in_scope: true,
        inventory: inventory.to_string(),
    })?)
}

#[test]
fn repeated_page_respects_revision_scope_and_payload_shape() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,title,price,make,model) VALUES
        ('a','Alpha',10,'X','Y'),('b','Bravo',20,'X','Y');",
    )?;
    let mut cache = Cache::default();
    let mut q = json!({"scope":{},"tab":"All","size":1,"sort":"price","dir":1});
    let first = cache.read(&c, "/api/browse", q.clone())?;
    assert_eq!(first, cache.read(&c, "/api/browse", q.clone())?);
    q["known"] = serde_json::from_str::<V>(&first)?["revision"].clone();
    for patch in [
        json!({}),
        json!({"page":1}),
        json!({"size":2}),
        json!({"scope":{"vehicle_type":"motorcycle"}}),
        json!({"scope":{}}),
    ] {
        q.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        for _ in 0..2 {
            assert_eq!(
                cache.read(&c, "/api/browse", q.clone())?,
                Cache::default().read(&c, "/api/browse", q.clone())?
            );
        }
    }
    c.execute_batch("UPDATE listings SET title='Changed' WHERE listing_id='a'")?;
    assert!(cache.read(&c, "/api/browse", q)?.contains("Changed"));
    Ok(())
}

#[test]
fn incremental_queries_match_fresh_snapshots() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,title,make,model,price,date_scraped,expired_at)
        VALUES ('x','Blue','A','B',12000,'2025',NULL),('y','Blush','A','B',22000,'2026',NULL),
               ('z','Été','A','B',18000,'2025','2026')",
    )?;
    let mut cache = Cache::default();
    for sql in [
        "",
        "UPDATE listings SET price=30000 WHERE listing_id='x'",
        "UPDATE listings SET price=NULL WHERE listing_id='x'",
        "UPDATE listings SET price=price+1; UPDATE listings SET price=9000 WHERE listing_id='y'",
        "UPDATE listings SET title='Blue',price=14000 WHERE listing_id='z'",
        "UPDATE listings SET price=1; DELETE FROM listing_changes",
        "UPDATE listings SET date_scraped=NULL WHERE listing_id='z'",
        "UPDATE listings SET date_scraped='2026' WHERE listing_id='x'",
        "DELETE FROM listings WHERE listing_id='x'",
    ] {
        c.execute_batch(sql)?;
        for id in ["y", "z"] {
            let args = json!({"scope":{}, "id":id});
            let detail: V = serde_json::from_str(&cache.read(&c, "/api/vehicle", args)?)?;
            assert_eq!(detail["listing_id"], id);
        }
        for (tab, q) in [
            ("All", "b"),
            ("All", "blu"),
            ("Active", "blue"),
            ("All", ""),
            ("Expired", "été"),
        ] {
            let args = json!({"scope":{},"tab":tab,"q":q,"sort":"date_scraped","dir":-1});
            let mut fresh = Cache::default();
            for route in ["/api/options", "/api/browse"] {
                assert_eq!(
                    cache.read(&c, route, args.clone())?,
                    fresh.read(&c, route, args.clone())?,
                    "{sql} {tab} {q}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn only_market_changes_rebuild_listings() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,make,model,price,year) VALUES('x','a','b',10,2016),('y','a','b',20,2016),('w','a','b',40,2017)",
    )?;
    let mut cache = Cache::default();
    let mut args = json!({"scope":{},"tab":"All"});
    let get = |cache: &mut Cache, args: &V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            args.clone(),
        )?)?)
    };
    let first = get(&mut cache, &args)?;
    assert!(first["rows"][0]["revision"].is_string());
    assert!(first["rows"][0].get("specs").is_none());
    args["known"] = first["revision"].clone();
    let version = cache.version;
    c.execute_batch(
        "INSERT INTO runs(job) VALUES('mailer'); INSERT INTO sent VALUES('digest/email','x',10);",
    )?;
    assert!(get(&mut cache, &args)?.get("markets").is_none());
    assert_eq!(cache.version, version);
    c.execute_batch("BEGIN; DELETE FROM listings; ROLLBACK;")?;
    assert_eq!(get(&mut cache, &args)?["total"], 3);
    assert_eq!(cache.version, version);
    c.execute_batch("UPDATE listings SET price=30 WHERE listing_id='x'")?;
    let repriced = get(&mut cache, &args)?;
    assert_eq!(repriced["markets"][0]["median"], 30.0);
    let revision = |v: &V| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["listing_id"] == "y")
            .unwrap()["revision"]
            .clone()
    };
    assert_ne!(revision(&first), revision(&repriced));
    c.execute_batch("DELETE FROM listings WHERE listing_id='x'")?;
    assert_eq!(get(&mut cache, &args)?["total"], 2);
    c.execute_batch("INSERT INTO listings(listing_id,title) VALUES('z','中文')")?;
    args["q"] = json!("中文");
    assert_eq!(get(&mut cache, &args)?["rows"][0]["listing_id"], "z");
    Ok(())
}

#[test]
fn listing_requests_validate_types_and_point_choices() {
    for (route, body) in [
        ("/api/browse", r#"{"scope":{}}"#),
        (
            "/api/browse",
            r#"{"scope":{"outside":false,"specs":{"Transmission":"manual"}},"tab":"Saved","dir":-1,"sort":"date_scraped","saved":["1"]}"#,
        ),
        (
            "/api/point",
            r#"{"scope":{},"key":"BMW I8","overview":true}"#,
        ),
        (
            "/api/point",
            r#"{"scope":{},"key":"BMW I8","window":true,"rank":1}"#,
        ),
        ("/api/point", r#"{"scope":{},"key":"BMW I8","bin":512}"#),
        ("/api/vehicle", r#"{"scope":{},"id":"1"}"#),
        ("/api/deals", r#"{"visible":["1"]}"#),
        ("/api/deals", r#"{"summary":true}"#),
    ] {
        assert!(
            ReadQuery::parse(route, body.as_bytes()).is_ok(),
            "{route} {body}"
        );
    }
    for (route, body) in [
        ("/api/browse", r#"{}"#),
        ("/api/browse", r#"{"scope":[]}"#),
        ("/api/browse", r#"{"scope":{"outside":"true"}}"#),
        (
            "/api/browse",
            r#"{"scope":{"specs":{"Transmission":null}}}"#,
        ),
        ("/api/browse", r#"{"scope":{},"tab":"Other"}"#),
        ("/api/browse", r#"{"scope":{},"sort":"other"}"#),
        ("/api/browse", r#"{"scope":{},"dir":0}"#),
        ("/api/browse", r#"{"scope":{},"saved":[1]}"#),
        (
            "/api/point",
            r#"{"scope":{},"key":"BMW I8","rank":1,"bin":1}"#,
        ),
        (
            "/api/point",
            r#"{"scope":{},"key":"BMW I8","overview":true,"rank":1}"#,
        ),
        ("/api/point", r#"{"scope":{},"key":"BMW I8","window":true}"#),
        ("/api/vehicle", r#"{"scope":{},"id":1}"#),
        ("/api/deals", r#"[]"#),
        ("/api/deals", r#"{"summary":true,"start":50}"#),
    ] {
        assert!(
            ReadQuery::parse(route, body.as_bytes()).is_err(),
            "{route} {body}"
        );
    }
}

#[test]
fn listing_contract_preserves_market_revisions_and_wire_fields() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,make,model,price,location,specs,last_seen) VALUES
         ('a','BMW','i8',100,'Town','{\"Transmission\":\"Auto\"}','today'),
         ('b','BMW','i8',200,'Town','invalid JSON',NULL);",
    )?;
    let mut cache = Cache::default();
    let mut read =
        |route, args| -> Result<V> { Ok(serde_json::from_str(&cache.read(&c, route, args)?)?) };

    let options = read("/api/options", json!({}))?;
    assert_eq!(
        options,
        json!({
            "makes":{"car":{"bmw":["i8"]}},"styles":[],"models":["BMW I8"],"locations":["Town"],
            "attributes":{"Transmission":["automatic"]},"top":10000
        })
    );
    let mut market = json!({
        "key":"BMW I8","median":150.0,"min":100,"max":200,"count":2,"priced":2,"bins":[0,1024]
    });
    let market_revision = fingerprint(&market);
    market["revision"] = json!(market_revision.to_string());
    let known = fingerprint(vec![market_revision]).to_string();
    let full = read(
        "/api/browse",
        json!({"scope":{},"tab":"All","size":1,"page":99}),
    )?;
    assert_eq!(full["rows"][0]["listing_id"], "b");
    assert_eq!(full["markets"], json!([market]));
    assert_eq!(full["revision"], known);
    assert!(full.get("marketOrder").is_none());
    let cached = read("/api/browse", json!({"scope":{},"tab":"All","known":known}))?;
    assert_eq!(cached["marketOrder"], json!(["BMW I8"]));
    assert!(cached.get("markets").is_none());

    let detail = read("/api/vehicle", json!({"scope":{},"id":"a"}))?;
    assert_eq!(detail["listing_id"], "a");
    assert_eq!(detail["specs"], json!({"Transmission":"Auto"}));
    assert_eq!(detail["last_seen"], "today");
    assert_eq!(detail["related"], json!([]));
    assert!(detail["inventory"].is_string());
    assert_eq!(detail["inScope"], true);
    let bad_specs = read("/api/point", json!({"scope":{},"key":"BMW I8","rank":1}))?;
    assert_eq!(bad_specs["listing_id"], "b");
    assert!(bad_specs["transmission"].is_null());
    Ok(())
}

#[test]
fn motorcycle_scope_and_aliases_survive_repricing() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    for (id, model, specs) in [
        (
            "1",
            "YZF R3",
            json!({"Style":"Sports","Engine size":"321cc","Engine hours":"0 hr","LAMS approved":"Yes","Fuel type":"Petrol"}),
        ),
        (
            "2",
            "YZF R3 Matte Black",
            json!({"Style":"Sports","Engine size":"321 cc"}),
        ),
        ("3", "YZF-R3 ABS", json!({"LAMS approved":"No"})),
    ] {
        c.execute("INSERT INTO listings(listing_id,make,model,price,url,specs) VALUES(?1,'Yamaha',?2,?1*100,?3,?4)",
          params![id,model,format!("{BIKE_ROOT}sports/yamaha/listing/{id}"),specs.to_string()])?;
    }
    let mut cache = Cache::default();
    let mut query = |scope: V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            json!({"scope":scope,"tab":"All","sort":"price","size":5}),
        )?)?)
    };
    let all = query(json!({}))?;
    assert_eq!(all["markets"][0]["median"], 150.);
    assert_eq!(all["vehicle_counts"], json!({"car":0,"motorcycle":3}));
    assert_eq!(all["markets"].as_array().unwrap().len(), 2);
    let filtered = query(
        json!({"vehicle_type":"motorcycle","style":"Sports","lams":"yes","engine_size_min":321,"engine_size_max":321,"engine_hours_max":0,"specs":{"Fuel type":"petrol"}}),
    )?;
    assert_eq!(filtered["total"], 1);
    assert_eq!(filtered["rows"][0]["engine_hours"], 0);
    assert_eq!(filtered["rows"][0]["engine_cc"], 321);
    assert!(filtered["markets"][0]["median"].is_null());
    assert_eq!(
        query(json!({"lams":"unknown"}))?["rows"][0]["listing_id"],
        "2"
    );
    assert_eq!(query(json!({"lams":"no"}))?["rows"][0]["listing_id"], "3");
    assert_eq!(query(json!({}))?["revision"], all["revision"]);
    Ok(())
}

#[test]
fn vehicle_scope_filters_rows_counts_and_markets() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("INSERT INTO listings(listing_id,make,model,price,url,expired_at) VALUES
        ('1','BMW','i8',100,NULL,NULL),
        ('2','Yamaha','R3',200,'https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/sports/yamaha/listing/2',NULL),
        ('3','Yamaha','R3',300,'https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/sports/yamaha/listing/3','2026');")?;
    let mut cache = Cache::default();
    let options: V = serde_json::from_str(&cache.read(&c, "/api/options", json!({}))?)?;
    assert_eq!(
        options["motorcycle_models"],
        json!(["YAMAHA R3 · MOTORCYCLE"])
    );
    let mut args = json!({"scope":{"vehicle_type":"motorcycle"},"tab":"All","size":1,"saved":["1","3"],"sort":"price","dir":1});
    let mut query = |a: &V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            a.clone(),
        )?)?)
    };
    let bikes = query(&args)?;
    assert_eq!(
        bikes["groups"],
        json!({"Active":1,"Expired":1,"All":2,"Saved":1})
    );
    assert_eq!(bikes["markets"].as_array().unwrap().len(), 1);
    assert_eq!(bikes["rows"][0]["listing_id"], "2");
    args["page"] = json!(1);
    assert_eq!(query(&args)?["rows"][0]["listing_id"], "3");
    args["page"] = json!(0);
    args["scope"] = json!({"vehicle_type":"car"});
    let cars = query(&args)?;
    assert_eq!(cars["groups"]["All"], 1);
    assert_eq!(cars["rows"][0]["listing_id"], "1");
    args["scope"] = json!({});
    assert_eq!(query(&args)?["groups"]["All"], 3);
    Ok(())
}

#[test]
fn scope_counts_order_and_history() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("INSERT INTO listings(listing_id,make,model,price,date_scraped,listed_as,expired_at,relisted_as,specs) VALUES
 ('1','BMW','i8',100,'2026','classifieds',NULL,NULL,'{\"Transmission\":\"Manual\"}'),
 ('2','bmw','I8',201,'2026','classifieds',NULL,NULL,NULL),
 ('3','BMW','i8',500,'2025','auctions',NULL,NULL,NULL),
 ('4','BMW','i8',200,'2024','classifieds','2025','1',NULL),
 ('5','BMW','i8',150,'2023','classifieds',NULL,NULL,NULL);
 UPDATE listings SET year=2016;")?;
    let mut cache = Cache::default();
    let mut args = json!({"scope":{},"tab":"All","sort":"delta","dir":-1,"saved":["4"],"size":2});
    let mut query = |a: &V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            a.clone(),
        )?)?)
    };
    let data = query(&args)?;
    assert_eq!(
        data["groups"],
        json!({"Active":4,"Expired":1,"All":5,"Saved":1})
    );
    assert_eq!(data["markets"][0]["median"], 150.);
    assert_eq!(data["rows"][0]["listing_id"], "2");
    // The vehicle itself does not count.
    assert_eq!(data["rows"][0]["median"], 125.);
    assert_eq!(data["rows"][0]["similar"], 2);
    args["page"] = json!(1);
    let next = query(&args)?;
    assert_eq!(next["rows"][1]["listing_id"], "3");
    assert!(next["rows"][1]["delta"].is_null());
    args["tab"] = json!("Saved");
    assert_eq!(query(&args)?["rows"][0]["listing_id"], "4");
    args["tab"] = json!("All");
    args["scope"] = json!({"specs":{"Transmission":"manual"}});
    let filtered = query(&args)?;
    assert_eq!(filtered["total"], 1);
    assert!(filtered["markets"][0]["median"].is_null());
    let detail: V =
        serde_json::from_str(&cache.read(&c, "/api/vehicle", json!({"id":"1","scope":{}}))?)?;
    assert_eq!(detail["related"][0]["listing_id"], "4");
    Ok(())
}

#[test]
fn point_lookup_preserves_ties() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    c.execute_batch("INSERT INTO listings(listing_id,make,model,price,listed_as,expired_at) VALUES ('a','BMW','i8',100,NULL,NULL),('b','BMW','i8',100,NULL,NULL),('c','BMW','i8',40,'auctions',NULL),('d','BMW','i8',20,NULL,'2025');")?;
    let mut cache = Cache::default();
    let mut get = |args: V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/point",
            args,
        )?)?)
    };
    let a = get(json!({"scope":{},"key":"BMW I8","bin":512}))?;
    assert_eq!(a["total"], 2);
    let points = get(json!({"scope":{},"key":"BMW I8","overview":true}))?;
    assert_eq!(points[0], a);
    assert_eq!(points.as_array().unwrap().len(), 2);
    let b = get(json!({"scope":{},"key":"BMW I8","rank":1}))?;
    assert_ne!(a["listing_id"], b["listing_id"]);
    assert!(get(json!({"scope":{},"key":"BMW I8","rank":2})).is_err());
    Ok(())
}

#[test]
fn bounded_price_overview_and_tie_window() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch("WITH RECURSIVE series(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM series WHERE n<2000)
 INSERT INTO listings(listing_id,make,model,price) SELECT n,'BMW','i8',CASE WHEN n<=1500 THEN 100 ELSE 200 END FROM series")?;
    let mut cache = Cache::default();
    let mut get = |args: V| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/point",
            args,
        )?)?)
    };
    let points = get(json!({"scope":{},"key":"BMW I8","overview":true}))?;
    assert_eq!(points.as_array().unwrap().len(), 2);
    assert_eq!(points[1]["rank"], 1500);
    let window = get(json!({"scope":{},"key":"BMW I8","window":true,"rank":800}))?;
    assert_eq!(window.as_array().unwrap().len(), 64);
    assert_eq!(window[32]["rank"], 800);
    Ok(())
}

#[test]
fn typed_prefixes_and_bulk_edits_match_a_fresh_index() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
         INSERT INTO listings(listing_id,title,make,model,price,expired_at,specs)
         SELECT i,CASE WHEN i%2=0 THEN 'ĀA ĀBC' ELSE 'AB ABC' END,'Car',i%3,100+i,
         CASE WHEN i%5=0 THEN 'old' END,
         CASE WHEN i%7=0 THEN json_object('Transmission','Manual') END FROM n;",
    )?;
    let mut warm = Cache::default();
    for edit in [
        "SELECT 1",
        "UPDATE listings SET last_seen='today'",
        "UPDATE listings SET price=price+1 WHERE rowid<=100",
        "UPDATE listings SET price=price+2,title=title||' ABC'",
    ] {
        c.execute_batch(edit)?;
        for (q, tab, low) in [
            ("a", "Active", 500),
            ("ab", "Expired", 0),
            ("abc", "All", 0),
            ("abcd", "All", 0),
            ("ab", "Saved", 0),
            ("ā", "All", 0),
            ("ābc", "All", 0),
            ("", "All", 0),
        ] {
            let args = json!({"scope":{},"tab":tab,"q":q,"low":low,"page":3,"saved":["1","2"]});
            assert_eq!(
                warm.read(&c, "/api/browse", args.clone())?,
                Cache::default().read(&c, "/api/browse", args)?,
                "{edit} {q}"
            );
        }
        for (path, args) in [
            ("/api/vehicle", json!({"scope":{},"id":"1"})),
            ("/api/point", json!({"scope":{},"key":"CAR 1","rank":25})),
        ] {
            assert_eq!(
                warm.read(&c, path, args.clone())?,
                Cache::default().read(&c, path, args)?
            );
        }
    }
    Ok(())
}

#[test]
fn incremental_pages_match_cold_snapshots() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<60)
    INSERT INTO listings(listing_id,title,make,model,price,kilometres,year,location,date_scraped,specs)
    SELECT i,'Test '||i,'BMW',i%3,10000+i%7,i*7,2000+i%5,'Town',2020+i%2,json_object('Transmission','Manual') FROM n;")?;
    let mut warm = Cache::default();
    for change in [
        "SELECT 1",
        "UPDATE listings SET price=2 WHERE listing_id='21'",
        "UPDATE listings SET model='New',location='Other',specs=json_object('Transmission','Automatic'),title='ĀĒ' WHERE listing_id='5'",
        "UPDATE listings SET expired_at='now',relisted_as='5' WHERE listing_id='2'",
        "UPDATE listings SET date_scraped=NULL WHERE listing_id='7'",
        "UPDATE listings SET listing_id='abc' WHERE listing_id='4'",
        "INSERT INTO listings(listing_id,make,model,price,date_scraped) VALUES ('new','BMW','0',500,'2030')",
        "DELETE FROM listings WHERE listing_id IN ('1','5')",
        "BEGIN;
         UPDATE listings SET date_scraped=CASE listing_id WHEN '39' THEN '2031' ELSE '2019' END WHERE listing_id IN ('39','42');
         UPDATE listings SET listing_id='moved',date_scraped='2030' WHERE listing_id='new';
         INSERT INTO listings(listing_id,make,model,price,date_scraped) VALUES ('4','BMW','0',500,'2030');
         DELETE FROM listings WHERE listing_id IN ('30','abc');
         COMMIT;",
        "UPDATE listings SET price=price+3 WHERE listing_id IN ('4','39','42','moved')",
        "UPDATE listings SET listed_as='auctions' WHERE price<10003",
        "BEGIN; UPDATE listings SET model='rolled back'; ROLLBACK",
    ] {
        c.execute_batch(change)?;
        let mut cold = Cache::default();
        for sort in ["price", "date_scraped", "year", "kilometres", "delta"] {
            for dir in [-1, 1] {
                let args = json!({"scope":{},"tab":"All","size":100,"sort":sort,"dir":dir,"saved":["5","abc"]});
                assert_eq!(
                    warm.read(&c, "/api/browse", args.clone())?,
                    cold.read(&c, "/api/browse", args)?,
                    "{change}"
                );
            }
        }
        for (path, args) in [
            ("/api/options", json!({})),
            ("/api/vehicle", json!({"scope":{},"id":"39"})),
            ("/api/point", json!({"scope":{},"key":"BMW 0","rank":1})),
            (
                "/api/browse",
                json!({"scope":{"specs":{"Transmission":"manual"}},"tab":"All","q":"manual"}),
            ),
            ("/api/browse", json!({"scope":{},"tab":"All","q":"āē"})),
        ] {
            assert_eq!(
                warm.read(&c, path, args.clone())?,
                cold.read(&c, path, args)?,
                "{change}"
            );
        }
    }
    assert!(warm.index.as_ref().unwrap().retired > 0);
    c.execute_batch("UPDATE listings SET title='Gap';DELETE FROM listing_changes")?;
    let args = json!({"scope":{},"tab":"All","q":"gap"});
    assert_eq!(
        warm.read(&c, "/api/browse", args.clone())?,
        Cache::default().read(&c, "/api/browse", args.clone())?
    );
    assert_eq!(warm.index.as_ref().unwrap().retired, 0);
    for _ in 0..18 {
        c.execute_batch("UPDATE listings SET price=price+1")?;
    }
    assert_eq!(
        warm.read(&c, "/api/browse", args.clone())?,
        Cache::default().read(&c, "/api/browse", args)?
    );
    let count = c.query_row("SELECT count(*) FROM listing_changes", [], |r| {
        r.get::<_, i64>(0)
    })?;
    assert!((LOG_SIZE..2 * LOG_SIZE).contains(&count));
    Ok(())
}

#[test]
fn unique_plates_preserve_text_and_filter_values() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    for n in 0..32 {
        let raw = json!({"Number plate":format!("NZ{n:02}"),"Transmission":if n%2==0{" AUTO "}else{"Manual   Transmission"},"Seats":"5 seats","Body style":"Coupé"});
        c.execute("INSERT INTO listings(listing_id,title,specs,fuel,engine,price) VALUES (?1,'Car',?2,?3,'2,000 cc',100)",params![n.to_string(),raw.to_string(),if n%3==0{"Petrol"}else{"Diesel"}])?;
    }
    let index = Index::load(&c, None)?;
    assert_eq!(index.specs.len(), 4);
    for row in &index.rows {
        let n = index.strings[row.start..row.text].parse::<usize>()?;
        let attrs = &index.specs[row.attrs];
        assert_eq!(
            attrs["Fuel type"],
            if n % 3 == 0 { "petrol" } else { "diesel" }
        );
        assert_eq!(
            attrs["Transmission"],
            if n % 2 == 0 { "automatic" } else { "manual" }
        );
        assert_eq!(attrs["Engine size"], "2000");
        assert!(index.strings[row.text..row.end].contains(&format!("nz{n:02} coupé")));
    }
    Ok(())
}

#[test]
fn mixed_json_preserves_alert_attributes_and_search_text() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    let examples = [
        r#"{"Transmission":"Auto","Number plate":"NZ\u0031","Body style":"Sport\tWagon","Seats":5}"#,
        r#"{"Transmission":"Manual","Number plate":"NZ2","Fuel type":null,"Engine size":{"cc":1200}}"#,
        r#"{"Transmission":"CVT","Fuel type":"Electric","Engine size":"1200 cc","Number plate":"NZ3"}"#,
        "not json",
    ];
    for (i, raw) in examples.iter().enumerate() {
        c.execute(
            "INSERT INTO listings(listing_id,specs,fuel,engine) VALUES (?1,?2,'Petrol','2,000 cc')",
            params![i.to_string(), raw],
        )?;
    }
    let index = Index::load(&c, None)?;
    for row in &index.rows {
        let id = index.strings[row.start..row.text].parse::<usize>()?;
        let raw: V = serde_json::from_str(examples[id]).unwrap_or_default();
        assert_eq!(
            index.specs[row.attrs],
            filters::attributes(&raw, Some("Petrol"), Some("2,000 cc"))
        );
        if id < 3 {
            assert!(index.strings[row.text..row.end].contains(&format!("nz{}", id + 1)));
        }
    }
    Ok(())
}

#[test]
fn upgrading_the_journal_does_not_double_log_changes() -> Result<()> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch(
        "INSERT INTO listings(listing_id,price) VALUES ('old',1);
        DROP TRIGGER log_listing_UPDATE;
        CREATE TRIGGER projection_UPDATE AFTER UPDATE ON listings BEGIN
        INSERT INTO listing_changes(old_id,new_id) VALUES(OLD.listing_id,NEW.listing_id); END;",
    )?;
    init(&c)?;
    init(&c)?;
    c.execute_batch("UPDATE listings SET last_seen='today'; UPDATE listings SET price=2;")?;
    assert_eq!(
        c.query_row("SELECT listings FROM read_revisions", [], |r| r
            .get::<_, i64>(0))?,
        2
    );
    Ok(())
}

#[test]
fn direct_vehicle_matches_dashboard() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    let mut cache = Cache::default();
    for (i, kind, price, year) in [
        ("1", "classifieds", 2500, Some(2016)),
        ("2", "classifieds", 7500, Some(2017)),
        ("3", "auctions", 50, Some(2016)),
        ("4", "classifieds", 4000, Some(2018)),
        ("5", "classifieds", 2500, Some(2016)),
        ("6", "classifieds", 9000, Some(2020)),
        ("7", "classifieds", 9000, None),
    ] {
        c.execute("INSERT INTO listings(listing_id,make,model,listed_as,price,year) VALUES(?,'Nissan','350Z',?,?,?)",params![i,kind,price,year])?;
        let raw = cache.read(&c, "/api/vehicle", json!({"scope":{"outside":true},"id":i}))?;
        assert_eq!(vehicle_record(&c, i)?, serde_json::from_str::<V>(&raw)?);
    }
    let compared = |id| -> Result<[V; 3]> {
        let mut v = vehicle_record(&c, id)?;
        Ok(["similar", "median", "delta"].map(|key| v[key].take()))
    };
    // Others within two years, without the auction.
    assert_eq!(compared("1")?, [json!(3), json!(4000.), json!(-1500.)]);
    assert_eq!(compared("6")?, [json!(1), V::Null, V::Null]);
    assert_eq!(compared("7")?, [json!(0), V::Null, V::Null]);
    Ok(())
}

#[test]
fn motorcycle_markets_keep_trims_separate() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    for (id, (make, model)) in [
        ("CF MOTO", "450 SR"),
        ("CFMOTO", "450SR"),
        ("cf-moto", "450SR-S"),
        ("CF MOTO", "450 SR-S"),
        ("cfmoto", "450SRS"),
        ("cf-moto", "450SR-S Limited Edition"),
        ("Other", "450 SR"),
    ]
    .iter()
    .enumerate()
    {
        c.execute(
            "INSERT INTO listings(listing_id,make,model,price,url,year) VALUES(?1,?2,?3,?4,?5,2024)",
            params![
                id,
                make,
                model,
                (id + 1) * 100,
                format!("{BIKE_ROOT}sports/cf-moto/listing/{id}")
            ],
        )?;
    }
    let data: V = serde_json::from_str(&Cache::default().read(
        &c,
        "/api/browse",
        json!({"scope":{"vehicle_type":"motorcycle"},"tab":"All","sort":"price","size":10}),
    )?)?;
    assert_eq!(vehicle_record(&c, "2")?["median"], 450.);
    assert!(data["markets"].as_array().unwrap().iter().any(|m| {
        m["label"]
            .as_str()
            .is_some_and(|label| label.contains("LIMITED EDITION"))
    }));
    assert_eq!(data["markets"].as_array().unwrap().len(), 4);
    assert_eq!(data["markets"][0]["median"], 150.);
    assert_eq!(data["markets"][1]["median"], 400.);
    assert_eq!(data["rows"][2]["median"], 450.);
    assert!(data["rows"][5]["median"].is_null());
    Ok(())
}

#[test]
fn car_markets_match_variants_and_keep_original_details() -> Result<()> {
    let c = Connection::open_in_memory()?;
    super::init(&c)?;
    for (i, (brand, model)) in [
        ("Auto Works", "MX-5"),
        ("Auto-Works", "MX 5"),
        ("autoworks", "mx5"),
        ("Auto Works", "MX-5 RF"),
        ("Other", "MX5"),
        ("Auto Works", "MX5"),
    ]
    .iter()
    .enumerate()
    {
        let url = if i == 5 {
            format!("{BIKE_ROOT}sports/example/listing/5")
        } else {
            "car".to_owned()
        };
        c.execute(
            "INSERT INTO listings(listing_id,make,model,price,url,year) VALUES(?,?,?,?,?,2016)",
            params![i, brand, model, 100 * (i + 1), url],
        )?;
    }
    let mut cache = Cache::default();
    let mut get = |q: &str| -> Result<V> {
        Ok(serde_json::from_str(&cache.read(
            &c,
            "/api/browse",
            json!({"scope":{"vehicle_type":"car"},"q":q,"tab":"All","size":20,"sort":"price"}),
        )?)?)
    };
    let all = get("")?;
    assert_eq!(all["markets"].as_array().unwrap().len(), 3);
    assert_eq!(all["markets"][0]["median"], 200.);
    assert_eq!(all["rows"][0]["median"], 250.);
    assert_eq!(get("mx")?["total"], 5);
    assert_eq!(get("mx-5")?["total"], 4);
    assert_eq!(get("mx-5 rf")?["total"], 1);
    let detail = vehicle_record(&c, "0")?;
    assert_eq!(detail["model"], "MX-5");
    assert_eq!(detail["median"], 250.);
    Ok(())
}
