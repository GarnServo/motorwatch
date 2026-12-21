// Node 24. Run with node tests/profiling/WriteCosts.mjs.
import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const source = name => readFileSync(new URL('../../src/' + name, import.meta.url), 'utf8')
const vehicle = source('vehicle.rs')
const scrape = source('scrape.rs')
const bikeRoot = source('main.rs').match(/const BIKE_ROOT: &str = "([^"]+)"/)[1]

// Expand the two invocations of Rust's number() SQL formatter.
const [numberSeed, numberReplace, numberTemplate] = [
  /let mut val = format!\("([^"]+)"/,
  /^\s*val = format!\("([^"]+)"/m,
  /"([^"]*THEN CAST\(\{val\} AS INTEGER\) END)"/,
].map(pattern => vehicle.match(pattern)[1])
function number(name) {
  const [, expression, suffixes] = vehicle.match(
    new RegExp('let ' + name + ' = number\\(\\s*r#"([^"]*(?:[\\s\\S]*?))"#,\\s*&\\[([^\\]]+)\\]')
  )
  const val = [...suffixes.matchAll(/"([^"]+)"/g)].reduce(
    (previous, [, suffix]) => numberReplace.replace('{val}', previous).replace('{suffix}', suffix),
    numberSeed.replace('{source}', expression)
  )
  return numberTemplate.replaceAll('{val}', val)
}
const facts = vehicle.match(/let facts = format!\(\s*r#"([\s\S]+?)"#/)[1]
const derived = vehicle.match(/tx\.execute_batch\(&format!\(r#"\s*(ALTER TABLE listings ADD COLUMN vehicle_type[\s\S]+?)"#/)[1]
  .replace('{BIKE_ROOT}', bikeRoot)
  .replace('{cc}', number('cc'))
  .replaceAll('{facts}', facts.replace('{hours}', number('hours')))
const closureSelect = scrape.match(/let columns = "([^\r\n]+)";/)[1].replaceAll('\\"', '"')
const directPredicates = [...scrape.matchAll(/"((?:vehicle_type=\?)(?: AND (?:make|model)=\? COLLATE NOCASE)*)"/g)]
  .map(([, predicate]) => predicate)
assert.equal(new Set(directPredicates).size, 4)
const indexes = [
  source('settings.rs').match(/"(CREATE INDEX IF NOT EXISTS mcp_active_model[^"]+)"/)[1],
  source('deals/materialized.rs').match(/"(CREATE INDEX IF NOT EXISTS active_market_price[\s\S]+?);/)[1],
]

const rawIndex=source('main.rs').match(/"(CREATE INDEX IF NOT EXISTS active_search_scope[^"]+)"/)[1]
const dir = mkdtempSync(join(tmpdir(), 'motorwatch-write-costs-'))
const rows = 100_000
const insert = `WITH RECURSIVE numbers(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM numbers WHERE i<?)
  INSERT INTO listings(listing_id,year,kilometres,price,location,photo,make,model,url,specs,expired_at)
  SELECT printf('%06d',i+?),2019,i+10000,2000+i%10000,'Auckland','cover-'||i,
    CASE WHEN i%5=0 THEN 'Yamaha' WHEN i%11=0 THEN NULL
      WHEN i%2=0 THEN 'Mazda' ELSE 'BMW' END,
    CASE WHEN i%19=0 THEN NULL WHEN i%7=0 THEN 'Model-'||(i%23) ELSE 'Other' END,
    CASE WHEN i%5=0 THEN '${bikeRoot}' ELSE 'car/' END || i,
    json_object('Engine hours','100 hrs','Engine size','321cc','Style',' Sport ',
      'LAMS approved','Yes','Number plate','ABC'||i,'Padding',hex(zeroblob(250))),
    CASE WHEN i%3=0 THEN '2025-01-01' END FROM numbers`

function fixture(path) {
  const db = new DatabaseSync(path)
  db.exec(`PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA wal_autocheckpoint=0;
    CREATE TABLE listings(listing_id TEXT PRIMARY KEY,year INTEGER,kilometres INTEGER,
      price INTEGER,location TEXT,photo TEXT,make TEXT,model TEXT,url TEXT,specs TEXT,engine TEXT,
      expired_at TEXT,last_seen TEXT,listed_as TEXT,relisted_as TEXT,
      canonical_make TEXT AS (lower(replace(make,'-',''))),
      canonical_model TEXT AS (lower(replace(model,'-',''))));
    ${derived}${indexes.join(';\n')};`)
  db.prepare(insert).run(rows, 0)
  assert.deepEqual(
    { ...db.prepare("SELECT engine_hours,engine_cc,style,lams FROM listings WHERE listing_id='000005'").get() },
    { engine_hours: 100, engine_cc: 321, style: 'Sport', lams: 'yes' }
  )
  db.exec('PRAGMA wal_checkpoint(TRUNCATE)')
  return db
}

const median = values => values.toSorted((a, b) => a - b)[Math.floor(values.length / 2)]
const milliseconds = values => median(values).toFixed(2)
const explain = (db, query, args) =>
  db.prepare('EXPLAIN QUERY PLAN ' + query).all(...args).map(row => row.detail).join(' / ')

function closures(db, label) {
  const old = closureSelect
    + " AND vehicle_type=?1 AND (?2='' OR make=?2 COLLATE NOCASE) AND (?3='' OR model=?3 COLLATE NOCASE)"
  const scopes = [['car', '', ''], ['motorcycle', 'yamaha', ''], ['car', '', 'Model-6'],
    ['car', 'mazda', 'model-6']]
  for (const scope of scopes) {
    const [kind, make, model] = scope
    const predicate = directPredicates.find(clause =>
      clause.includes('make=') === Boolean(make) && clause.includes('model=') === Boolean(model))
    const next = closureSelect + ' AND ' + predicate
    const bound = [kind, ...[make, model].filter(Boolean)]
    const queries = [db.prepare(old), db.prepare(next)]
    const args = [scope, bound]
    const results = queries.map((query, i) => query.all(...args[i]))
    const byId = rows => rows.toSorted((a, b) => a.listing_id.localeCompare(b.listing_id))
    assert.ok(results[0].length > 0)
    assert.deepEqual(byId(results[0]), byId(results[1]))
    const samples = [[], []]
    for (let run = 0; run < 5; run++) {
      for (const i of run % 2 ? [1, 0] : [0, 1]) {
        const start = performance.now()
        assert.equal(queries[i].all(...args[i]).length, results[0].length)
        samples[i].push(performance.now() - start)
      }
    }
    console.log(label, JSON.stringify(scope), results[0].length,
      'rows, old/direct median ms', samples.map(milliseconds).join('/'))
    console.log('  old', explain(db, old, scope))
    console.log('  new', explain(db, next, bound))
  }
}

function writes(path, withTriggers, raw=false) {
  const db = fixture(path)
  try {
    if(raw){
      const size=()=>db.prepare('SELECT page_count*page_size AS n FROM pragma_page_count,pragma_page_size').get().n
      const before=size()
      db.exec(rawIndex)
      console.log('additional bytes',size()-before)
    }
    if (!withTriggers) db.exec('DROP TRIGGER vehicle_insert; DROP TRIGGER vehicle_edit;')
    const changes = db.prepare('SELECT total_changes() AS n')
    const samples = [
      ['sighting', "UPDATE listings SET last_seen='today' WHERE listing_id BETWEEN '000001' AND '010000'"],
      ['unchanged specs', "UPDATE listings SET specs=specs WHERE listing_id BETWEEN '000001' AND '010000'"],
      ['changed specs', `UPDATE listings SET specs=json_set(specs,'$."Engine hours"','101 hrs')
        WHERE listing_id BETWEEN '000001' AND '010000'`],
      ['type changes', `UPDATE listings SET url='car/'||listing_id
        WHERE vehicle_type='motorcycle' AND listing_id BETWEEN '000001' AND '010000'`],
    ]
    const insertBatch = db.prepare(insert)
    for (const [label, write] of [...samples, ['mixed insert', null]]) {
      db.exec('PRAGMA wal_checkpoint(TRUNCATE)')
      const before = changes.get().n
      const start = performance.now()
      if (write) db.exec(write)
      else insertBatch.run(10_000, rows)
      const elapsed = performance.now() - start
      const operations = label === 'type changes' ? 2_000 : 10_000
      const fires = ['changed specs', 'type changes', 'mixed insert'].includes(label)
      assert.equal(changes.get().n - before, operations + (withTriggers && fires ? 2_000 : 0))
      console.log(raw?'raw index':withTriggers ? 'triggers' : 'disabled control', label,
        changes.get().n - before, 'changes', statSync(path + '-wal').size, 'WAL bytes',
        elapsed.toFixed(2), 'ms')
    }
  } finally {
    db.close()
  }
}

try {
  const db = fixture(join(dir, 'closure.db'))
  try {
    console.log(rows, 'listings, SQLite', db.prepare('SELECT sqlite_version() AS version').get().version)
    closures(db, 'baseline indexes')
    db.exec(rawIndex)
    closures(db, 'with active_search_scope')
  } finally {
    db.close()
  }
  writes(join(dir, 'triggers.db'), true)
  writes(join(dir, 'control.db'), false)
  writes(join(dir,'raw.db'),true,true)
} finally {
  try {
    rmSync(dir, { recursive: true, force: true })
  } catch (error) {
    console.warn('Unable to remove profiling directory', dir, error.code)
  }
}
