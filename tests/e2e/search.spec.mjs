// Real server and Chromium against the fake Trade Me.
import {suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {join} from 'node:path'
import {DatabaseSync} from 'node:sqlite'
import {setTimeout as sleep} from 'node:timers/promises'
import {startApp} from '../world/app.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

const mx5={name:'MX-5',filter:{make:'mazda',model:['mx-5']}}
// First seen times have whole seconds. A relisting must start in a later one.
const nextSecond=()=>sleep(1100)
const pages=site=>site.searches().map(url=>new URL(url).searchParams.get('page'))
const vehicle=(app,id)=>app.post('vehicle',{id,scope:{outside:true,specs:{}}})
async function start(t,{watch=mx5,cars=market(),...options}={}){
 const site=await fakeTradeMe(t,cars),app=await startApp(t,{site,...options})
 await app.addWatch(watch)
 assert.match(await app.run('scraper'),new RegExp(`^${cars.length} listings seen, ${cars.length} new, 0 closed`))
 return {app,site}
}

suite('searches',{concurrency:2},()=>{
 test('S-01 S-02 first search stores every page of vehicles with details',async t=>{
  const {app,site}=await start(t)
  const listings=await app.listings()
  assert.deepEqual([...listings.keys()],['104','101','102','103'])
  const {title,price,kilometres,location,transmission,photo,expired_at}=listings.get('104')
  assert.deepEqual({title,price,kilometres,location,transmission,photo,expired_at},{title:'2016 mazda mx-5',price:15000,
   kilometres:63000,location:'Auckland City, Auckland',transmission:'Manual',photo:'1041.jpg',expired_at:null})
  assert.deepEqual((await vehicle(app,'104')).photos,['1041.jpg','1042.jpg'])
  assert.deepEqual(pages(site),['1','2'])
  const [check]=(await app.get('dashboard')).checks
  assert.deepEqual([check.vehicles,check.problem],[4,null])
 })

 test('S-02 the search depth limits the pages and closes nothing it did not read',async t=>{
  const {app,site}=await start(t)
  await app.post('settings',{key:'pages',previous:10,value:1})
  site.requests.length=0
  assert.match(await app.run('scraper'),/^3 listings seen, 0 new, 0 closed/)
  assert.deepEqual(pages(site),['1'])
  assert.equal((await app.listings()).get('104').expired_at,null)
  assert.match((await app.get('dashboard')).checks[0].problem,/^Read 3 of 4 vehicles/)
 })

 test('S-03 vehicles appear while the search is still running',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site})
  await app.addWatch(mx5)
  site.answer=url=>url.pathname.includes('/listing/')
  await app.post('scraper')
  await app.until('the first vehicles',20,async()=>(await app.listings()).size===4)
  const health=await app.until('the detail pages',10,async()=>{
   const state=await app.get('health')
   return state.progress?.includes('Vehicle details')&&state
  })
  assert.equal(health.busy,true)
 })

 test('S-24 each results page appears before the next one has loaded',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site})
  await app.addWatch(mx5)
  site.answer=url=>url.searchParams.get('page')==='2'
  await app.post('scraper')
  await app.until('the first page',10,async()=>(await app.listings()).size===3)
  assert.equal((await app.get('health')).busy,true)
 })

 test('S-25 old details are read again a few at a time',async t=>{
  const {app,site}=await start(t,{cars:Array.from({length:25},(_,i)=>car(101+i,{km:60000+i*1000}))})
  await app.stop()
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  db.exec('UPDATE listings SET details_at=unixepoch()-40*86400')
  db.close()
  await app.launch()
  const read=[]
  for(let i=0;i<3;i++){
   site.requests.length=0
   await app.run('scraper')
   read.push(site.details())
  }
  assert.deepEqual(read.map(ids=>ids.length),[20,5,0])
  assert.equal(new Set(read.flat()).size,25)
 })

 test('S-04 a changed mileage reads the details again, and a changed price does not',async t=>{
  const {app,site}=await start(t)
  site.cars=site.cars.map(c=>c.id==='101'?{...c,price:19000}:c.id==='102'?{...c,km:61500}:c)
  site.requests.length=0
  assert.match(await app.run('scraper'),/^4 listings seen, 0 new, 0 closed/)
  const listings=await app.listings()
  assert.equal(listings.get('101').price,19000)
  assert.equal(listings.get('101').transmission,'Manual')
  assert.equal(listings.get('102').kilometres,61500)
  assert.deepEqual(site.details(),['102'])
 })

 test('S-21 every price change is kept, and a drop counts from the last rise',async t=>{
  const {app,site}=await start(t)
  const check=async prices=>{
   site.cars=site.cars.map(c=>c.id in prices?{...c,price:prices[c.id]}:c)
   await app.run('scraper')
  }
  // 101 falls twice. 102 falls after a rise. 103 falls and rises. 104 is unpriced for a while.
  await check({101:19000,102:23000,103:20000,104:null})
  await check({101:18500,102:22500,103:21000,104:14000})
  await check({})
  const drops=new Map([...await app.listings()].map(([id,v])=>[id,v.dropped]))
  assert.deepEqual(Object.fromEntries(drops),{101:1500,102:500,103:null,104:1000})
  const first=await vehicle(app,'101')
  assert.equal(first.dropped,1500)
  assert.deepEqual(first.prices.map(p=>p.price),[20000,19000,18500])
  assert.equal(first.prices[0].since,first.date_scraped)
  assert.deepEqual((await vehicle(app,'104')).prices.map(p=>p.price),[15000,null,14000])
  // The history survives a restart and leaves with its vehicle.
  await app.stop()
  await app.launch()
  assert.equal((await vehicle(app,'101')).prices.length,3)
  const [watch]=await app.watches()
  await app.post('settings',{key:'watch',previous:watch,value:null,vehicles:true})
  await app.addWatch(mx5)
  await app.run('scraper')
  assert.deepEqual((await vehicle(app,'101')).prices,[])
 })

 test('S-05 a complete search closes the listing that disappeared',async t=>{
  const {app,site}=await start(t)
  site.cars=site.cars.filter(c=>c.id!=='103')
  assert.match(await app.run('scraper'),/^3 listings seen, 0 new, 1 closed/)
  const listings=await app.listings()
  assert.ok(listings.get('103').expired_at)
  assert.deepEqual(['101','102','104'].map(id=>listings.get(id).expired_at),[null,null,null])
 })

 test('S-05 a filtered search opens each missing listing before closing it',async t=>{
  const {app,site}=await start(t,{watch:{name:'Low km',filter:{make:'mazda',model:['mx-5'],max_kms:65000}}})
  // 103 is withdrawn. 102 is still for sale, but no longer matches the search.
  site.cars=site.cars.filter(c=>c.id!=='103').map(c=>c.id==='102'?{...c,km:70000}:c)
  site.requests.length=0
  assert.match(await app.run('scraper'),/^2 listings seen, 0 new, 1 closed/)
  assert.deepEqual(site.details().sort(),['102','103'])
  const listings=await app.listings()
  assert.ok(listings.get('103').expired_at)
  assert.equal(listings.get('102').expired_at,null)
 })

 test('S-07 an empty search is read twice before it closes anything',async t=>{
  const {app,site}=await start(t)
  site.cars=[]
  site.requests.length=0
  assert.match(await app.run('scraper'),/^0 listings seen, 0 new, 4 closed/)
  assert.deepEqual(pages(site),['1','1'])
 })

 test('S-10 a result count that changes between pages closes nothing',async t=>{
  const {app,site}=await start(t)
  const cars=[...site.cars.filter(c=>c.id!=='101'),car(105,{km:64000})]
  // The first page counts one more vehicle than the second.
  site.answer=url=>{
   site.cars=url.searchParams.get('page')==='1'?[...cars,car(106)]:cars
   return false
  }
  assert.match(await app.run('scraper'),/^4 listings seen, 1 new, 0 closed · 0 searches verified/)
  assert.equal((await app.listings()).get('101').expired_at,null)
 })

 test('S-14 a motorcycle takes its model, engine and approval from its own page',async t=>{
  const bike=car(201,{style:'sports',make:'yamaha',model:'r3',title:'2019 yamaha r3 learner bike',lams:true,
   specs:{Model:'YZF-R3','Engine size':'321 cc','Engine hours':'120'}})
  const {app}=await start(t,{cars:[bike],watch:{name:'Bikes',filter:{vehicle_type:'motorcycle',make:'yamaha'}}})
  const row=(await app.listings()).get('201'),{model}=await vehicle(app,'201')
  assert.deepEqual([row.vehicle_type,model,row.engine_cc,row.engine_hours,row.lams],['motorcycle','YZF-R3',321,120,'yes'])
 })

 test('C-07 checking one watch searches only for that watch',async t=>{
  const site=await fakeTradeMe(t,[car(101),car(301,{make:'toyota',model:'prius'})]),app=await startApp(t,{site})
  await app.addWatch(mx5)
  const prius=await app.addWatch({name:'Prius',filter:{make:'toyota',model:['prius']}})
  assert.match(await app.run('scraper',{watch:prius.id}),/^1 listings seen/)
  assert.ok(site.searches().every(url=>url.includes('/toyota/prius/')))
  assert.deepEqual((await app.get('dashboard')).checks.map(c=>c.watch),[prius.id])
 })

 test('S-06 a relisted vehicle links to the original and is not sent again',async t=>{
  const {app,site}=await start(t,{channels:['generic'],
   watch:{...mx5,alert:{mode:'deals',min_discount:10,channels:['generic']}}})
  await app.run('mailer')
  assert.equal(app.inbox.length,1)
  await nextSecond()
  // Trade Me gives a relisting a new number. Its photo stays the same.
  site.cars=site.cars.map(c=>c.id==='104'?{...c,id:'204',photo:'1041'}:c)
  assert.match(await app.run('scraper'),/^4 listings seen, 1 new, 1 closed/)
  assert.equal((await vehicle(app,'104')).relisted_as,'204')
  assert.match(await app.run('mailer'),/^0 digests sent/)
  assert.equal(app.inbox.length,1)
 })

 test('S-06 two possible relistings stay unlinked',async t=>{
  const {app,site}=await start(t)
  await nextSecond()
  const original=site.cars.at(-1)
  site.cars=[...site.cars.slice(0,3),...['204','205'].map(id=>({...original,id,photo:'1041'}))]
  await app.run('scraper')
  const closed=await vehicle(app,'104')
  assert.ok(closed.expired_at)
  assert.equal(closed.relisted_as??null,null)
 })

 test('S-22 a number plate links a vehicle that returns after its listing closed',async t=>{
  const plated=(plate,values)=>({...market()[3],specs:{Transmission:'Manual','Number plate':plate},...values})
  const {app,site}=await start(t,{channels:['generic'],cars:[...market().slice(0,3),plated('KLM204')],
   watch:{...mx5,alert:{mode:'deals',min_discount:10,channels:['generic']}}})
  await app.run('mailer')
  assert.equal(app.inbox.length,1)
  site.cars=market().slice(0,3)
  assert.match(await app.run('scraper'),/^3 listings seen, 0 new, 1 closed/)
  assert.equal((await vehicle(app,'104')).relisted_as??null,null)
  await nextSecond()
  // Another photo, place and mileage. Only the plate is the same.
  site.cars=[...site.cars,plated('klm 204',{id:'204',km:63400,location:'Nelson, Nelson Bays'})]
  assert.match(await app.run('scraper'),/^4 listings seen, 1 new, 0 closed/)
  assert.equal((await vehicle(app,'104')).relisted_as,'204')
  assert.deepEqual((await vehicle(app,'204')).related.map(r=>r.listing_id),['104'])
  // Nobody hears about the same vehicle at the same price twice.
  assert.match(await app.run('mailer'),/^0 digests sent/)
  assert.equal(app.inbox.length,1)
 })

 test('S-17 each kind of result card is read, and adverts are ignored',async t=>{
  const site=await fakeTradeMe(t,[car(101)]),app=await startApp(t,{site})
  const card=(id,lines,host='')=>`<li class="o-card"><a href="${host}/a/motors/cars/mazda/mx-5/listing/${id}"><div>${lines[0]}</div></a>
   <span class="tm-search-card-attributes__attribute-text">Nelson, Nelson Bays</span>${lines.slice(1).map(line=>`<div>${line}</div>`).join('')}</li>`
  const cards=[card(1,['2015 Mazda MX-5','70,000 km','Current bid $5,000','Reserve met']),
   card(2,['2015 Mazda MX-5','Finance from $99 per week','Asking price $18,500','or near offer']),
   card(3,['2015 Mazda MX-5','Finance from $99 weekly']),
   card(4,['Mazda parts, no year','$50']),
   card(5,['2015 Mazda MX-5','Asking price $1'],'https://ads.example.com')]
  site.answer=(url,reply)=>url.pathname.endsWith('/search')&&
   reply(`<tm-search-header-result-count>3 results</tm-search-header-result-count><ul>${cards.join('')}</ul>`)
  await app.addWatch(mx5)
  assert.match(await app.run('scraper'),/3 listings seen, 3 new/)
  const read=async id=>{const v=await vehicle(app,id);return ['price','kilometres','listed_as'].map(key=>v[key]??null)}
  assert.deepEqual(await Promise.all(['1','2','3'].map(read)),
   [[5000,70000,'auctions'],[18500,null,'classifieds'],[null,null,null]])
 })

 test('S-18 details come from labels and structured data, with at most 100 photos',async t=>{
  const site=await fakeTradeMe(t,market().slice(0,1)),app=await startApp(t,{site})
  const image=Array.from({length:130},(_,i)=>`https://trademe.tmcdn.co.nz/photoserver/full/${1000+i}.jpg`)
  const data={image,vehicleTransmission:'Automatic',bodyType:'Convertible',numberOfDoors:2}
  const label=(name,value)=>`<div class="tm-motors-vehicle-attributes__tag--content">
   <span class="tm-motors-vehicle-attributes__attribute-name">${name}</span>${value}</div>`
  site.answer=(url,reply)=>url.pathname.includes('/listing/')&&reply(label('Transmission','Manual')+label('Seats','Not specified')+
   `<tm-motors-listing-json-ld><script type="application/ld+json">${JSON.stringify(data)}</script></tm-motors-listing-json-ld>`)
  await app.addWatch(mx5)
  await app.run('scraper')
  const {specs,photos}=await vehicle(app,'101'),read=typeof specs==='string'?JSON.parse(specs):specs
  // What the page shows wins over the structured data.
  assert.deepEqual([read.Transmission,read['Body style'],read.Doors,read.Seats],['Manual','Convertible','2',undefined])
  assert.equal(photos.length,100)
 })
})
