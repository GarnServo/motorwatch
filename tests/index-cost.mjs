import {DatabaseSync} from 'node:sqlite'
import {readFileSync} from 'node:fs'
// Isolate the secondary index cost from browser startup and alert computation.
const source=readFileSync(new URL('./Test-MotorwatchPerformance.ps1',import.meta.url),'utf8')
const seed=source.match(/DELETE FROM listings; WITH RECURSIVE ids[^"]+FROM ids;/)[0].replace('{n}',100000).replace('{models}',100)
const legacy='CREATE INDEX market ON listings(make COLLATE NOCASE,model COLLATE NOCASE,year);'
const priced="CREATE INDEX comparable_price ON listings(make COLLATE NOCASE,model COLLATE NOCASE,coalesce(listed_as,'classifieds'),price,listing_id,year,kilometres) WHERE year IS NOT NULL AND relisted_as IS NULL AND expired_at IS NULL AND price>0;"
const combined=readFileSync(new URL('../src/deals/materialized.rs',import.meta.url),'utf8').match(/CREATE INDEX IF NOT EXISTS active_market_price[^;]+;/)[0]
for(const [name,index] of Object.entries({legacy,dual:legacy+priced,combined})){
 const db=new DatabaseSync(':memory:')
 // This fixture is car-only. Match the generated columns used by its market index.
 db.exec(`CREATE TABLE listings(listing_id TEXT PRIMARY KEY,title TEXT,price INTEGER,kilometres INTEGER,year INTEGER,make TEXT,model TEXT,url TEXT,date_scraped TEXT,location TEXT,specs TEXT,listed_as TEXT,relisted_as TEXT,expired_at TEXT,
   vehicle_type TEXT AS (CASE WHEN url GLOB 'https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/*' THEN 'motorcycle' ELSE 'car' END),
   canonical_make TEXT AS (make), canonical_model TEXT AS (model)); CREATE INDEX by_date ON listings(date_scraped DESC,listing_id);`+index)
 const start=performance.now()
 db.exec(seed)
 const insert=performance.now()-start
 const model=name==='combined'?"vehicle_type='car' AND canonical_model":"model"
 const query="SELECT listing_id,year,kilometres,price FROM listings WHERE "+(name==="combined"?"canonical_make":"make")+"=? COLLATE NOCASE AND "+model+"=? COLLATE NOCASE AND year IS NOT NULL AND relisted_as IS NULL AND expired_at IS NULL AND price>0 AND coalesce(listed_as,'classifieds')=? ORDER BY price"
 const read=db.prepare(query)
 const time=performance.now()
 let sum=0
 for(let i=0;i<100;i++)for(const {price} of read.all('BMW','Model'+i,'classifieds'))sum+=price
 if(sum!==1500006315)throw Error(name+' comparison mismatch')
 console.log(name,{insertMs:Math.round(insert),readMs:Math.round(performance.now()-time),sum,pages:db.prepare('PRAGMA page_count').get().page_count,plan:db.prepare('EXPLAIN QUERY PLAN '+query).all('BMW','Model0','classifieds').map(r=>r.detail)})
 db.close()
}
