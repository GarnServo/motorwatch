// Watches, conversion of old files, request rules and damaged storage.
import {suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {existsSync,mkdirSync,readFileSync,rmdirSync,rmSync,writeFileSync} from 'node:fs'
import {request} from 'node:http'
import {connect} from 'node:net'
import {join} from 'node:path'
import {DatabaseSync} from 'node:sqlite'
import {setTimeout as sleep} from 'node:timers/promises'
import {startApp} from '../world/app.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

const mx5={name:'MX-5',filter:{make:'mazda',model:['mx-5']}}

suite('watches',{concurrency:2},()=>{
 test('C-02 a rename keeps results and sent history, and deleting keeps the vehicles',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,channels:['generic']})
  const before=await app.addWatch({...mx5,alert:{mode:'deals',min_discount:10,channels:['generic']}})
  await app.run('scraper')
  await app.run('mailer')
  assert.equal(app.inbox.length,1)
  await app.saveWatch(before,{...before,name:'Roadsters'})
  const [renamed]=await app.watches()
  assert.deepEqual(renamed,{...before,name:'Roadsters'})
  assert.equal((await app.get('dashboard')).checks[0].watch,renamed.id)
  assert.match(await app.run('mailer'),/^0 digests sent/)
  await app.saveWatch(renamed,null)
  assert.deepEqual(await app.watches(),[])
  assert.equal((await app.listings()).size,4)
 })

 test('C-16 vehicles from before an update can be deleted with their watch',async t=>{
  const site=await fakeTradeMe(t,[...market(),car(301,{make:'toyota',model:'prius'})]),app=await startApp(t,{site,channels:['generic']})
  const all=await app.addWatch(mx5),some=await app.addWatch({name:'Low km',filter:{make:'mazda',model:'mx-5',max_kms:60000}})
  await app.addWatch({name:'Prius',filter:{make:'toyota',model:'prius'}})
  await app.run('scraper')
  await app.stop()
  // The version before this one did not note which watch found a vehicle.
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  db.exec('DELETE FROM watch_vehicles;PRAGMA user_version=1')
  db.close()
  await app.launch()
  assert.deepEqual(await app.post('watch-vehicles',{watch:all.id}),{only:3})
  assert.deepEqual(await app.post('watch-vehicles',{watch:some.id}),{only:0})
  const remove={key:'watch',previous:all,value:null,vehicles:true}
  assert.match(await app.refused('settings',{...remove,previous:{...all,interval:15}}),/This watch changed/)
  app.reply.generic=null
  await app.post('test-generic')
  assert.match(await app.refused('settings',remove),/Wait for the current check/)
  assert.equal((await app.listings()).size,5)
  await app.idle()
  await app.post('settings',remove)
  assert.deepEqual([...(await app.listings()).keys()].sort(),['101','301'])
  // A later check does not bring them back.
  await app.run('scraper')
  assert.deepEqual([...(await app.listings()).keys()].sort(),['101','301'])
 })

 test('S-20 vehicles from before an update get their description once',async t=>{
  const site=await fakeTradeMe(t,[car(101,{about:'<p>One owner</p>'}),car(102)]),app=await startApp(t,{site})
  await app.addWatch(mx5)
  await app.run('scraper')
  await app.stop()
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  db.exec('UPDATE listings SET description=NULL')
  db.close()
  await app.launch()
  const about=async id=>(await app.post('vehicle',{id,scope:{}})).description
  assert.equal(await about('101'),null)
  const before=site.details().length
  await app.run('scraper')
  assert.deepEqual([await about('101'),await about('102')],['<p>One owner</p>',''])
  await app.run('scraper')
  // Both pages were read again once, also the one without a description.
  assert.equal(site.details().length,before+2)
 })

 test('C-05 invalid watches are refused with the reason',async t=>{
  const app=await startApp(t)
  await app.addWatch(mx5)
  const save=value=>app.refused('settings',{key:'watch',previous:null,value:{name:'New',interval:0,...value}})
  assert.match(await save({name:'mx-5'}),/already called/)
  assert.match(await save({name:' '}),/name/i)
  assert.match(await save({filter:{model:'mx-5'}}),/Enter a make/)
  assert.match(await save({filter:{make:'mazda',year_min:2020,year_max:2010}}),/Earliest year exceeds/)
  assert.match(await save({alert:{min_price:2,max_price:1}}),/Minimum price exceeds/)
  assert.match(await save({filter:{min_price:2,max_price:1}}),/Minimum price exceeds/)
  assert.match(await save({filter:{max_price:9},alert:{max_price:8}}),/not on both/)
  assert.match(await save({alert:{channels:['fax']}}),/Invalid schedule or channel/)
  assert.match(await save({interval:7}),/Invalid schedule or channel/)
  assert.equal((await app.watches()).length,1)
 })

 test('C-06 the second of two edits to one watch is refused',async t=>{
  const app=await startApp(t),before=await app.addWatch(mx5)
  await app.saveWatch(before,{...before,interval:60})
  assert.match(await app.refused('settings',{key:'watch',previous:before,value:{...before,interval:30}}),/This watch changed/)
  assert.equal((await app.watches())[0].interval,60)
 })

 test('C-13 a save that cannot be written keeps the old settings, also after a restart',async t=>{
  const app=await startApp(t),before=await app.addWatch(mx5),blocked=join(app.data,'watches.json.tmp')
  mkdirSync(blocked)
  await app.refused('settings',{key:'watch',previous:before,value:{...before,interval:60}})
  await app.stop('SIGKILL')
  rmdirSync(blocked)
  await app.launch()
  assert.deepEqual(await app.watches(),[before])
 })

 test('C-03 C-04 a misspelt model gets a suggestion and its search link',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site})
  const wrong={make:'mazda',model:'mx5'}
  assert.deepEqual(await app.post('search-check',wrong),{problems:['Trade Me has no mazda model called “mx5”. Try “mx-5”.']})
  assert.deepEqual(await app.post('search-check',{make:'mazda',model:'mx-5'}),{problems:[],found:4})
  const {urls}=await app.post('search-preview',{make:'mazda',model:'mx-5'})
  site.requests.length=0
  await app.addWatch(mx5)
  await app.run('scraper')
  assert.equal(site.requests[0],urls[0])
 })

 test('S-16 every search option reaches the Trade Me address',async t=>{
  const app=await startApp(t),params=async filter=>{
   const {urls:[url]}=await app.post('search-preview',filter)
   return Object.fromEntries([...new URL(url).searchParams.keys()].map(k=>[k,new URL(url).searchParams.getAll(k).join()]))
  }
  const base={auto_category_jump:'false',page:'1'}
  assert.deepEqual(await params({make:'mazda',year_min:2010,year_max:2020,max_kms:90000,region_id:2,district_id:13,min_price:500,max_price:20000,
   engine_size_min:1500,engine_size_max:2000,classifieds:true,options:{keywords:'red leather',odometer_min:1000,seats_min:2,
   seats_max:5,doors_min:2,doors_max:4,safety_rating:8,transmission:'1',import_history:'nznew',four_wheel_drive:true,
   background_check:true,special_offer:true,vehicle_condition:['used','classic'],vehicle_availability:['instock'],
   body_style:['suv'],colour:['red'],fuel_type:['petrol']}}),
  {...base,price_min:'500',price_max:'20000',year_min:'2010',year_max:'2020',odometer_max:'90000',user_region:'2',user_district:'13',engine_size_min:'1500',
   engine_size_max:'2000',listed_as:'classifieds',search_string:'red leather',odometer_min:'1000',seats_min:'2',seats_max:'5',
   doors_min:'2',doors_max:'4',safety_rating:'8',transmission:'1',import_history:'nznew','4wd':'true',background_check:'true',
   special_offer:'true',vehicle_condition:'used,classic',vehicle_availability:'instock',body_style:'suv',colour:'red',fuel_type:'petrol'})
  const {urls:[sports]}=await app.post('search-preview',{vehicle_type:'motorcycle',category:'sports',make:'yamaha'})
  assert.ok(sports.includes('/motorbikes/motorbikes/sports/yamaha/search?'))
  assert.deepEqual(await params({vehicle_type:'motorcycle',make:'yamaha',model:'r3',lams_approved:true,
   options:{engine_hours_min:5,engine_hours_max:500}}),
  {...base,make:'yamaha',search_string:'r3',lams_approved:'true',engine_hours_min:'5',engine_hours_max:'500'})
 })
})

// What the version before watches kept in its data folder.
const old={
 'searches.json':{max_pages:7,filter_sets:[{name:'Miata',make:'mazda',model:'mx-5',max_price:16000}]},
 'alerts.json':[{name:'MX-5 deals',make:'mazda',model:'mx-5',min_discount:10}],
 'schedule.json':{scraper:{rows:[{name:'Miata',interval:1440,hour:3,minute:0}]},
  mailer:{rows:[{name:'MX-5 deals',interval:1440,hour:3,minute:5,channels:['generic']}]}}
}
const converted={id:'MX-5 deals',name:'Miata',interval:1440,hour:3,minute:0,filter:{vehicle_type:'car',make:'mazda',model:'mx-5'},
 alert:{mode:'deals',min_discount:10,max_price:16000,channels:['generic']}}
suite('conversion',{concurrency:2},()=>{
 test('C-14 C-15 old searches, rules and schedules become one watch, and nothing is sent twice',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,files:old,channels:['generic']})
  assert.deepEqual(await app.watches(),[converted])
  assert.equal((await app.get('settings')).max_pages,7)
  for(const name of Object.keys(old)){
   assert.ok(!existsSync(join(app.data,name)))
   assert.deepEqual(JSON.parse(readFileSync(join(app.data,name+'.before-watches'))),old[name])
  }
  await app.run('scraper')
  await app.run('mailer')
  assert.equal(app.inbox.length,1)
  // The next start must not convert again.
  await app.saveWatch(converted,{...converted,name:'Renamed'})
  await app.stop()
  await app.launch()
  assert.equal((await app.watches())[0].name,'Renamed')
  assert.match(await app.run('mailer'),/^0 digests sent/)
 })

 test('C-14 an interrupted save by the old version is undone first',async t=>{
  const files={...old,'searches.json':{max_pages:1,filter_sets:[]},'watch-rollback.json':{'searches.json':old['searches.json']}}
  const app=await startApp(t,{files})
  assert.deepEqual(await app.watches(),[converted])
 })

 test('C-14 damaged old files stop the start and are left alone',async t=>{
  const app=await startApp(t)
  await app.stop()
  rmSync(join(app.data,'watches.json'),{force:true})
  writeFileSync(join(app.data,'alerts.json'),'[{"name":')
  await assert.rejects(app.launch(),/Server stopped/)
  assert.equal(readFileSync(join(app.data,'alerts.json'),'utf8'),'[{"name":')
 })
})

// fetch does not allow a different Host.
const status=(app,path,headers,method='GET')=>new Promise((done,fail)=>
 request(app.base+path,{method,headers},res=>{res.resume();done(res.statusCode)}).on('error',fail).end(method==='POST'?'{}':undefined))
suite('server',{concurrency:2},()=>{
 test('V-01 changes need the local header, a local host and a sensible size',async t=>{
  const app=await startApp(t)
  for(const route of ['settings','channels','mcp-access','search-preview','search-check','browse','vehicle','point','deals','watch-vehicles',
   'scraper','mailer','test-email','test-discord','test-generic']){
   assert.equal(await status(app,'/api/'+route,{'Content-Type':'application/json'},'POST'),400,route)
  }
  for(const route of ['dashboard','settings','channels','options'])
   assert.equal(await status(app,'/api/'+route,{Host:'motorwatch.example.com'}),400,route)
  assert.equal(await status(app,'/api/events',{Host:'motorwatch.example.com'}),403)
  assert.match(await app.refused('settings',{key:'watch',value:{name:'x'.repeat(70000)}}),/too large/)
  assert.deepEqual(await app.get('runs'),[])
 })

 test('V-03 a second job is refused while one runs',async t=>{
  const app=await startApp(t,{channels:['generic']})
  app.reply.generic=null
  await app.post('test-generic')
  assert.match(await app.refused('mailer',{}),/Another job is running/)
  assert.equal((await app.get('runs')).length,1)
 })

 test('V-02 open pages hear about a job through the event stream',async t=>{
  const app=await startApp(t),stop=new AbortController(),states=[]
  const res=await fetch(app.base+'/api/events',{signal:stop.signal})
  assert.match(res.headers.get('content-type'),/^text\/event-stream/)
  const reading=(async()=>{
   for await(const chunk of res.body)for(const [,json] of Buffer.from(chunk).toString().matchAll(/^data: (.*)$/gm))states.push(JSON.parse(json))
  })().catch(()=>{})
  await app.until('the first state',5,()=>states.length)
  assert.deepEqual([states[0].busy,states[0].last],[false,0])
  await app.run('mailer')
  await app.until('the finished job',5,()=>states.at(-1).last===1&&!states.at(-1).busy)
  stop.abort()
  await reading
 })

 // The released tiny_http can give two new connections to one thread, and the second
 // then waits until another connection closes. Cargo.toml pins a commit with the fix.
 test('V-11 a new server answers every connection of a page load',async t=>{
  let unanswered=0
  for(let round=0;round<5;round++)await Promise.all(Array.from({length:6},async()=>{
   const app=await startApp(t),answered=new Set()
   const sockets=Array.from({length:6},(_,i)=>{
    const socket=connect(new URL(app.base).port,'127.0.0.1',()=>socket.write('GET /app.js HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n'))
    return socket.on('data',()=>answered.add(i)).on('error',()=>{})
   })
   await sleep(1000)
   if(answered.size<6)unanswered++
   for(const socket of sockets)socket.destroy()
   await app.stop()
  }))
  assert.equal(unanswered,0,unanswered+' of 30 servers left a connection unanswered')
 })

 test('V-04 an older list request from the same page is dropped, never the newest',async t=>{
  const app=await startApp(t)
  let sequence=0
  const browse=async()=>{
   const res=await app.send('/api/browse',{scope:{},tab:'All'},{'X-Browse-Sequence':'page:'+ ++sequence})
   await res.text()
   return res.status
  }
  // Requests are only dropped while others wait, so send groups until that happens.
  await app.until('a dropped request',20,async()=>{
   const statuses=await Promise.all(Array.from({length:15},browse))
   assert.ok(statuses.every(status=>[200,204].includes(status)))
   assert.equal(statuses.at(-1),200)
   return statuses.includes(204)
  })
 })

 test('V-07 damaged settings are reported and never replaced',async t=>{
  const app=await startApp(t),file=join(app.data,'watches.json')
  await app.addWatch(mx5)
  await app.stop()
  writeFileSync(file,'{"watches":[')
  await app.launch()
  assert.ok((await app.get('settings')).error)
  await app.refused('settings',{key:'watch',previous:null,value:{name:'New',interval:0}})
  assert.equal(readFileSync(file,'utf8'),'{"watches":[')
 })

 test('V-07 a damaged database stops the start and is left alone',async t=>{
  const app=await startApp(t)
  await app.stop()
  const file=join(app.data,'motorwatch.db')
  assert.ok(existsSync(file))
  for(const suffix of ['-wal','-shm'])rmSync(file+suffix,{force:true})
  writeFileSync(file,'not a database '.repeat(1000))
  await assert.rejects(app.launch(),/Server stopped/)
  assert.match(readFileSync(file,'utf8'),/^not a database/)
 })

 test('V-08 a missing key stops the start and keeps the saved channels',async t=>{
  const app=await startApp(t,{channels:['generic']}),file=join(app.data,'notifications.enc'),before=readFileSync(file)
  await app.stop()
  rmSync(join(app.keys,'master.key'))
  await assert.rejects(app.launch(),/Restore the Motorwatch key volume/)
  assert.deepEqual(readFileSync(file),before)
  assert.ok(!existsSync(join(app.keys,'master.key')))
 })
})
