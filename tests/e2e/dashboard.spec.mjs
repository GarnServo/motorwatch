// The real dashboard on the real server, used the way a person would.
import {after,suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {join} from 'node:path'
import {DatabaseSync} from 'node:sqlite'
import {createRequire} from 'node:module'
import {startApp} from '../world/app.mjs'
import {button,closeBrowser,openPage,see} from '../world/browser.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

after(closeBrowser)
const mx5={name:'MX-5',filter:{make:'mazda',model:['mx-5']}}
const deals={...mx5,alert:{mode:'deals',min_discount:10,channels:['generic']}}
// An app that has already collected these vehicles.
async function collected(t,{watch=mx5,cars=market(),asks=false,...options}={}){
 const site=await fakeTradeMe(t,cars)
 site.asks=asks
 const app=await startApp(t,{site,...options})
 const saved=await app.addWatch(watch)
 await app.run('scraper')
 return {app,site,watch:saved}
}
const ids=page=>page.locator('#results tbody tr').evaluateAll(rows=>rows.map(row=>row.dataset.id))
const shows=(app,page,expected)=>app.until('vehicles '+expected,10,async()=>String(await ids(page))===String(expected))

suite('dashboard',{concurrency:2},()=>{
 test('L-09 C-01 C-03 P-03 the first watch is created, checked and shows its vehicles',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,channels:['generic']})
  const page=await openPage(t,app)
  await page.getByRole('link',{name:'Create your first watch'}).click()
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx5')
  await button(page,'Create watch').click()
  await see(page,'Try “mx-5”.')
  assert.deepEqual(await app.watches(),[])
  await page.getByLabel('Models, separated by commas').fill('mx-5')
  await page.keyboard.press('Enter')
  // Saving starts the first check by itself.
  await page.locator('.watch dd b',{hasText:'4'}).waitFor()
  assert.deepEqual(new URL(page.url()).pathname,'/watches')
  const [watch]=await app.watches()
  assert.deepEqual([watch.name,watch.interval,watch.alert.mode,watch.alert.channels],['Mazda MX-5',1440,'deals',['generic']])
  await page.getByRole('link',{name:'Vehicles',exact:true}).click()
  await shows(app,page,['104','101','102','103'])
 })

 test('C-01 C-08 every field of a watch survives a reload',async t=>{
  const app=await startApp(t),page=await openPage(t,app,'/watches/new',{allow:/400/})
  const values={Make:'mazda','Models, separated by commas':'mx-5, axela','Earliest year':'2010','Latest year':'2020','Maximum km':'90000',
   Keywords:'leather','Minimum engine size (cc)':'1500','Maximum engine size (cc)':'2500','Minimum km':'1000',
   'Only tell me from':'500','Only tell me up to':'20000','Minimum discount %':'12.5',
   'Similar vehicles needed':'4','Listed in the last … days':'5','Time of day':'07:35',Name:'Everything'}
  const choices={Region:'2',District:'13','Safety rating':'8','Sold as':'true','How often':'1440',Transmission:'manual'}
  await page.locator('#watch-form').waitFor()
  await page.evaluate(()=>{for(const d of document.querySelectorAll('#watch-form details'))d.open=true})
  // A dropdown's label text also contains its options, so find those by role.
  const control=label=>choices[label]?page.getByRole('combobox',{name:label,exact:true}):page.getByLabel(label,{exact:true})
  for(const [label,value] of Object.entries(choices))await control(label).selectOption(value)
  for(const [label,value] of Object.entries(values))await page.getByLabel(label,{exact:true}).fill(value)
  for(const label of ['Special offers only','4WD only','Has a background check','Used','Ex-demo'])await page.getByLabel(label,{exact:true}).check()
  await button(page,'Create watch').click()
  await page.getByRole('link',{name:/^Edit/}).click()
  await page.reload()
  await page.locator('#watch-form').waitFor()
  await page.evaluate(()=>{for(const d of document.querySelectorAll('#watch-form details'))d.open=true})
  for(const [label,value] of Object.entries({...choices,...values}))
   assert.equal(await control(label).inputValue(),value,label)
  for(const label of ['Special offers only','4WD only','Has a background check','Used','Ex-demo'])
   assert.ok(await page.getByLabel(label,{exact:true}).isChecked(),label)
  // Leaving with an unsaved change asks first.
  await page.getByLabel('Name',{exact:true}).fill('Changed')
  page.once('dialog',dialog=>dialog.dismiss())
  await page.getByRole('link',{name:'Activity'}).click()
  assert.equal(await page.getByLabel('Name',{exact:true}).inputValue(),'Changed')
 })

 test('C-10 C-02 a watch is paused, resumed and deleted from its card',async t=>{
  const {app}=await collected(t,{watch:{...mx5,interval:60}}),page=await openPage(t,app,'/watches')
  await button(page,/^Pause/).click()
  await see(page,'Paused')
  assert.equal((await app.watches())[0].paused,true)
  await button(page,/^Resume/).click()
  await button(page,/^Pause/).waitFor()
  assert.equal((await app.watches())[0].paused,undefined)
  await page.getByRole('link',{name:/^Edit/}).click()
  await button(page,'Delete').click()
  await page.getByRole('button',{name:'Delete watch',exact:true}).click()
  await see(page,'Nothing to watch yet')
  await page.getByRole('link',{name:'Vehicles',exact:true}).click()
  await shows(app,page,['104','101','102','103'])
 })

 test('L-01 L-02 L-03 vehicles are searched, filtered, sorted and kept in the address',async t=>{
  const cars=[...market(),car(301,{make:'toyota',model:'prius',price:9000,specs:{Transmission:'Automatic'},location:'Nelson, Nelson Bays'})]
  const {app}=await collected(t,{cars,watch:{name:'Cars',filter:{}}}),page=await openPage(t,app)
  await page.getByLabel('Search vehicles').fill('prius')
  await shows(app,page,['301'])
  await page.getByLabel('Search vehicles').fill('')
  await button(page,/^Sort by Price/).click()
  await shows(app,page,['301','104','101','102','103'])
  await button(page,/^Sort by Price/).click()
  await shows(app,page,['103','102','101','104','301'])
  await button(page,/^Filters/).click()
  const dialog=page.getByRole('dialog')
  await dialog.getByLabel('Location').selectOption('Auckland City, Auckland')
  await dialog.locator('#ceiling').fill('20900')
  await button(dialog,'Apply filters').click()
  await shows(app,page,['101','104'])
  await page.reload()
  await shows(app,page,['101','104'])
  await button(page,'Clear all').click()
  await shows(app,page,['103','102','101','104','301'])
  await button(page,/^Filters/).click()
  await dialog.getByText('Vehicle details',{exact:true}).click()
  await dialog.locator('[name="spec-Transmission"]').selectOption('automatic')
  await button(dialog,'Apply filters').click()
  await shows(app,page,['301'])
 })

 test('L-03 L-01 pages, page size and listing status',async t=>{
  const cars=Array.from({length:12},(_,i)=>car(101+i,{price:20000+i*100,km:60000+i*1000}))
  const {app,site}=await collected(t,{cars}),page=await openPage(t,app,'/?sort=price.up')
  await shows(app,page,cars.slice(0,10).map(c=>c.id))
  await button(page,'Page 2').click()
  await shows(app,page,['111','112'])
  await page.getByLabel('Listings per page').selectOption('20')
  await shows(app,page,cars.map(c=>c.id))
  site.cars=cars.slice(1)
  await app.run('scraper')
  // The open page follows the search without a reload.
  await shows(app,page,cars.slice(1).map(c=>c.id))
  await page.getByLabel('Listing status').selectOption('Expired')
  await shows(app,page,['101'])
 })

 test('L-28 the listing status sits inside the search bar and filters with or without a search',async t=>{
  const cars=market(),{app,site}=await collected(t,{cars}),page=await openPage(t,app)
  site.cars=cars.filter(c=>!['101','102'].includes(String(c.id)))
  await app.run('scraper')
  const status=page.getByLabel('Listing status'),search=page.getByLabel('Search vehicles')
  await shows(app,page,['104','103'])
  for(const width of [1280,810,600,390,320]){
   await page.setViewportSize({width,height:844})
   const [bar,left,right]=await Promise.all([page.locator('.search'),status,search].map(part=>part.boundingBox()))
   assert.ok(left.x>=bar.x&&left.x-bar.x<3&&left.x+left.width<=right.x+1,'the status does not lead the search at '+width)
   assert.ok(left.y>=bar.y&&left.y+left.height<=bar.y+bar.height&&Math.abs(left.y-right.y)<2,'the status leaves the search bar at '+width)
   assert.ok(right.width>=150,'the search has '+right.width+' px at '+width)
   assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'the page scrolls sideways at '+width)
  }
  const expired=()=>app.until('expired vehicles',10,async()=>String((await ids(page)).sort())==='101,102')
  await status.selectOption('Expired')
  await expired()
  await search.fill('nothing like this')
  await see(page,'No matching vehicles')
  await search.fill('')
  await expired()
  assert.equal(await status.inputValue(),'Expired')
  // The icon belongs to the search, not to the status.
  await page.locator('.search svg').click()
  assert.ok(await search.evaluate(input=>input===document.activeElement),'the icon does not focus the search')
 })

 test('L-04 a bookmark survives a reload and leaves with a click',async t=>{
  const {app}=await collected(t),page=await openPage(t,app)
  await button(page,'Save listing 102').click()
  await page.reload()
  await page.getByRole('link',{name:/^Saved/}).click()
  await shows(app,page,['102'])
  await button(page,'Save listing 102').click()
  await see(page,'No saved vehicles')
 })

 test('L-05 L-06 P-03 a vehicle opens from the chart and the list, and Back closes it',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog')
  const chart=page.getByRole('slider').first()
  await chart.focus()
  await page.keyboard.press('Home')
  await page.locator('#market-peek b',{hasText:'$15,000'}).waitFor()
  await page.keyboard.press('ArrowRight')
  await page.locator('#market-peek b',{hasText:'$20,000'}).waitFor()
  await page.keyboard.press('Escape')
  await page.getByRole('link',{name:/listing 104$/}).first().click()
  await see(dialog,'Manual')
  await see(dialog,'$15,000')
  assert.equal(await dialog.getByRole('link',{name:/View on Trade Me/}).getAttribute('href'),
   'https://www.trademe.co.nz/a/motors/cars/mazda/mx-5/listing/104')
  assert.equal(new URL(page.url()).searchParams.get('vehicle'),'104')
  await page.goBack()
  await dialog.waitFor({state:'hidden'})
  await page.goto(app.base+'/?vehicle=103')
  await see(dialog,'$22,000')
  await page.keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  await page.waitForURL(app.base+'/')
 })

 test('L-08 seller text is shown as text and never runs',async t=>{
  const title='2016 mazda <img src=x onerror="window.hacked=1"> & friends'
  const {app}=await collected(t,{watch:{...deals,alert:{mode:'all'}},cars:[car(101,{title,location:'<b>Nelson</b>, Nelson Bays',
   specs:{Transmission:'<i>Manual</i>'}})].map(c=>({...c,location:'Nelson, Nelson Bays'}))})
  const page=await openPage(t,app)
  await see(page,title)
  await page.goto(app.base+'/?tab=deals&vehicle=101')
  await page.getByRole('dialog').getByRole('heading',{name:title}).waitFor()
  await page.goto(app.base+'/?tab=deals')
  await see(page.locator('#deals'),title)
  assert.equal(await page.evaluate(()=>window.hacked),undefined)
 })

 test('A-04 A-09 deals show their evidence and are sent after a confirmation',async t=>{
  const {app}=await collected(t,{watch:deals,channels:['generic']}),page=await openPage(t,app,'/?tab=deals')
  await see(page,/(Great|Good) price · \$[\d,]+ below \(2\d\.\d%\)/)
  await see(page,'To send · Webhook')
  await button(page,'Send 1 now').click()
  await see(page.getByRole('dialog'),'Send 1 matching vehicle via Webhook?')
  assert.deepEqual(app.inbox,[])
  await button(page.getByRole('dialog'),'Send').click()
  await see(page.locator('#deals'),'Sent')
  assert.deepEqual(app.inbox.map(m=>m.message.vehicle.price_nzd),[15000])
  await page.getByRole('link',{name:/^All/}).first().click()
  await page.locator('tr[data-id="104"] .match').waitFor()
  assert.equal(await page.locator('.match').count(),1)
 })

 test('N-05 N-09 each kind of channel is set up, tested, turned off and removed',async t=>{
  const app=await startApp(t,{channels:['generic']}),page=await openPage(t,app,'/settings')
  const dialog=page.getByRole('dialog')
  await button(page,'Set up Email').click()
  await dialog.getByLabel('Username').fill('me@example.com')
  await dialog.getByLabel('Recipient').fill('you@example.com')
  await dialog.getByLabel('App password').fill('app-password')
  await button(dialog,'Save channel').click()
  await see(page,'you@example.com')
  const {email}=await app.get('channels')
  assert.deepEqual([email.enabled,email.smtp_host,email.email_from],[true,'smtp.gmail.com','me@example.com'])
  await button(page,'Set up Discord').click()
  await dialog.getByLabel('Webhook URL').fill('https://discord.com/api/webhooks/1/token')
  await button(dialog,'Save channel').click()
  await button(page,'Edit Discord').waitFor()
  await page.locator('[data-act="test:generic"]').click()
  await button(dialog,'Send test').click()
  await see(page,'generic test accepted')
  assert.equal(app.inbox[0].message.event,'test')
  await button(page,'Edit Webhook').click()
  await dialog.getByLabel('Send notifications here').uncheck()
  // The saved address is local, which this form refuses.
  await dialog.getByLabel('Webhook URL').fill('https://example.com/hook')
  await button(dialog,'Save channel').click()
  await dialog.waitFor({state:'hidden'})
  assert.deepEqual([(await app.get('channels')).generic.enabled,(await app.get('channels')).generic.configured],[false,true])
  await button(page,'Edit Webhook').click()
  page.once('dialog',d=>d.accept())
  await button(dialog,'Remove').click()
  await button(page,'Set up Webhook').waitFor()
 })

 test('M-06 M-07 an assistant connects with a token and its watch appears',async t=>{
  const app=await startApp(t,{channels:['generic']}),page=await openPage(t,app,'/settings')
  await page.getByLabel('Enable MCP').check()
  await see(page,'MCP enabled.')
  await page.getByLabel('Client name').fill('Laptop')
  await page.locator('[name=limited]').uncheck()
  await button(page,'Create token').click()
  await page.locator('#token:not(:empty)').waitFor()
  const token=await page.locator('#token').textContent()
  const call=token=>app.send('/mcp',{jsonrpc:'2.0',id:1,method:'tools/call',params:{name:'watch_vehicle',
   arguments:{name:'From assistant',make:'mazda',interval:60,channel:'generic'}}},token?{Authorization:'Bearer '+token}:{})
  assert.equal((await call()).status,401)
  assert.equal((await (await call(token)).json()).result.structuredContent.saved,true)
  page.once('dialog',d=>d.accept())
  await button(page,'Revoke').click()
  await see(page,'Access updated.')
  assert.equal((await call(token)).status,401)
  await page.getByRole('link',{name:'Watches',exact:true}).first().click()
  await page.reload()
  await see(page,'From assistant')
  await see(page,'Every new listing → Webhook')
 })

 test('P-07 S-08 activity explains what each check found',async t=>{
  const {app}=await collected(t,{watch:deals,channels:['generic']})
  await app.addWatch({name:'Typo',filter:{make:'mazda',model:['mx5']}})
  await app.run('scraper')
  await app.run('mailer')
  await app.run('mailer')
  await app.run('mailer')
  const page=await openPage(t,app,'/activity')
  await see(page,'2 notification checks with nothing new to send')
  await see(page,'Checked 2 watches')
  await see(page,'Needs attention')
  await page.getByRole('link',{name:'Typo'}).click()
  await page.getByRole('heading',{name:'Typo'}).waitFor()
 })

 test('P-07 earlier runs load on request',async t=>{
  const app=await startApp(t)
  for(let i=0;i<23;i++)await app.run('test-generic')
  const page=await openPage(t,app,'/activity')
  assert.equal(await page.locator('.run').count(),20)
  await button(page,'Show earlier').click()
  await app.until('all runs',5,async()=>await page.locator('.run').count()===23)
 })

 test('L-11 the page says when the server is gone and recovers by itself',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/',{allow:/Failed to load|ERR_|fetch|NetworkError|connection/i})
  const port=new URL(app.base).port
  await app.stop()
  await page.locator('#health',{hasText:'Disconnected'}).waitFor()
  await app.launch(port)
  await page.locator('#health',{hasText:'Server online'}).waitFor()
  await page.getByLabel('Search vehicles').fill('mazda')
  await shows(app,page,['104','101','102','103'])
 })

 test('S-02 the search depth is saved from Settings',async t=>{
  const app=await startApp(t),page=await openPage(t,app,'/settings')
  await page.getByLabel('Pages to read').selectOption('3')
  await app.until('the setting',5,async()=>(await app.get('settings')).max_pages===3)
  await page.reload()
  await page.locator('#pages').waitFor()
  assert.equal(await page.getByLabel('Pages to read').inputValue(),'3')
 })

 test('P-19 a check that ends leaves the focus and an open choice in Settings alone',async t=>{
  const {app}=await collected(t,{channels:['generic']}),page=await openPage(t,app,'/settings')
  for(const control of [button(page,'Send test'),page.locator('#pages')]){
   await control.focus()
   const same=await control.evaluateHandle(node=>[node,node.firstElementChild])
   await app.run('scraper')
   await page.waitForTimeout(500)
   assert.deepEqual(await same.evaluate(([node,child])=>({focus:document.activeElement===node,shown:node.isConnected,choices:!child||child.isConnected})),
    {focus:true,shown:true,choices:true})
  }
 })

 test('P-20 a slow progress answer does not replace the result of a check that has ended',async t=>{
  const {app}=await collected(t,{watch:deals}),page=await openPage(t,app,'/watches'),note=page.locator('#job')
  const asked=Promise.withResolvers(),held=Promise.withResolvers()
  await page.route('**/api/health',async route=>{
   const response=await route.fetch()
   asked.resolve()
   await held.promise
   await route.fulfill({response})
  })
  await button(page,/^Check/).first().click()
  await asked.promise
  await see(note,'Check complete')
  const answered=page.waitForResponse('**/api/health')
  held.resolve()
  await (await answered).finished()
  await page.waitForTimeout(300)
  assert.match(await note.innerText(),/^Check complete/)
 })

 test('L-01 L-10 the buttons that narrow, reset, check and reload the list',async t=>{
  const cars=[...market(),car(301,{make:'toyota',model:'prius'}),car(302,{make:'toyota',model:'prius',price:21000})]
  const {app}=await collected(t,{cars,watch:{name:'Cars',filter:{}}})
  const page=await openPage(t,app,'/',{allow:/500/}),dialog=page.getByRole('dialog')
  const everything=()=>app.until('every vehicle',10,async()=>(await ids(page)).length===6)
  await everything()
  await page.getByRole('heading',{name:'Toyota Prius'}).getByRole('button').click()
  await app.until('one model',10,async()=>String((await ids(page)).sort())==='301,302')
  await button(page,/^Filters/).click()
  await button(dialog,'Reset filters').click()
  await everything()
  await page.getByLabel('Search vehicles').fill('nothing like this')
  await button(page,'Show all vehicles').click()
  await everything()
  await button(page,/^Filters/).click()
  await button(dialog,'Close').click()
  await dialog.waitFor({state:'hidden'})
  // A failed request keeps the page usable and offers another attempt.
  await page.route('**/api/browse',route=>route.fulfill({status:500,json:{error:'Database is busy'}}))
  await button(page,/^Sort by Price/).click()
  await see(page,'Database is busy')
  await page.unroute('**/api/browse')
  await button(page,'Reload data').click()
  await everything()
  await button(page,'Check now').click()
  await app.until('the second search',30,async()=>(await app.get('runs')).filter(run=>run.job==='scraper'&&run.result!=='running').length===2)
 })

 test('A-04 A-02 many matches are paged, and each opens its evidence',async t=>{
  const cars=Array.from({length:52},(_,i)=>car(101+i,{km:60000+i*100}))
  const site=await fakeTradeMe(t,cars),app=await startApp(t,{site,channels:['generic']})
  await app.post('settings',{key:'pages',previous:10,value:25})
  await app.addWatch({...mx5,alert:{mode:'all',channels:['generic']}})
  await app.run('scraper')
  const page=await openPage(t,app,'/?tab=deals')
  await see(page,'1–50 of 52')
  await button(page,'Next').click()
  await see(page,'51–52 of 52')
  await page.locator('.deal .title').first().click()
  await see(page.getByRole('dialog'),'Every new listing')
 })

 test('C-07 a card checks its own watch',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches')
  await button(page,/^Check now/).click()
  await app.until('the second search',30,async()=>(await app.get('runs')).filter(run=>run.result!=='running').length===2)
 })

 test('P-08 a click straight after another page opens is not lost',async t=>{
  const app=await startApp(t),page=await openPage(t,app)
  const at=async name=>{const b=await page.locator('nav').getByRole('link',{name}).boundingBox();return [b.x+b.width/2,b.y+b.height/2]}
  const [watches,activity]=[await at('Watches'),await at('Activity')]
  for(const pause of [40,90,150]){
   await page.goto(app.base+'/')
   await page.getByRole('heading',{name:'No vehicles yet'}).waitFor()
   await page.mouse.click(...watches)
   await page.waitForTimeout(pause)
   await page.mouse.click(...activity)
   await page.waitForURL('**/activity',{timeout:2000})
  }
 })

 test('L-12 a page keeps getting updates when many others are open',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site}),stop=new AbortController()
  await app.addWatch(mx5)
  // One at a time, so that the first is the oldest.
  const others=[]
  for(let i=0;i<16;i++)others.push(await fetch(app.base+'/api/events',{signal:stop.signal}))
  assert.ok(others.every(res=>res.ok))
  const page=await openPage(t,app,'/',{allow:/503/})
  await app.run('scraper')
  // Without a reload.
  await shows(app,page,['104','101','102','103'])
  // The page that waited longest made room, and would reconnect. These asked
  // together, so any of them can be that page.
  await Promise.any(others.map(res=>res.text()))
  stop.abort()
 })

 test('L-12 a refused update stream is shown and opened again',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site})
  await app.addWatch(mx5)
  const page=await openPage(t,app,'/',{allow:/503|events|connection/i})
  await page.route('**/api/events',route=>route.fulfill({status:503}))
  await page.reload()
  await page.locator('#health',{hasText:'Disconnected'}).waitFor()
  // Another page must not claim that updates arrive.
  await page.getByRole('link',{name:'Activity'}).click()
  await page.getByRole('heading',{name:'Activity',level:1}).waitFor()
  assert.equal(await page.locator('#health').textContent(),'Disconnected')
  await page.unroute('**/api/events')
  await page.locator('#health',{hasText:'Server online'}).waitFor()
  await page.getByRole('link',{name:'Vehicles',exact:true}).click()
  await app.run('scraper')
  await shows(app,page,['104','101','102','103'])
 })

 test('P-09 a reload shows the right heading before any data arrives',async t=>{
  const app=await startApp(t),watch=await app.addWatch({...mx5,name:'<b>Mine</b>'}),page=await openPage(t,app)
  await page.route('**/api/dashboard*',()=>{})
  for(const [path,heading] of [['/','Vehicles'],['/watches','Watches'],['/watches/new','New watch'],['/watches/'+watch.id,'<b>Mine</b>'],
   ['/activity','Activity'],['/settings','Settings']]){
   const html=await (await fetch(app.base+path)).text()
   assert.equal(html.includes('>Vehicles</h1>'),path==='/',path)
   await page.goto(app.base+path,{waitUntil:'domcontentloaded'})
   assert.equal(await page.locator('h1').textContent(),heading)
   assert.equal(await page.title(),heading+' · Motorwatch')
   assert.equal((await page.locator('main').innerText()).includes('Loading vehicles'),path==='/',path)
   await page.locator('nav').getByRole('link',{name:'Settings'}).waitFor()
  }
 })

 test('P-10 the vehicle type switch keeps each label on one line',async t=>{
  const {app}=await collected(t),page=await openPage(t,app)
  await page.route('**/api/browse',async route=>{
   const res=await route.fetch(),body=await res.json()
   await route.fulfill({json:{...body,vehicle_counts:{car:28170,motorcycle:12219}}})
  })
  for(const path of ['/','/?tab=saved'])for(const width of [360,521,1280]){
   await page.setViewportSize({width,height:900})
   await page.goto(app.base+path)
   await page.locator('.vehicle-types span',{hasText:'40,389'}).waitFor()
   // Too little room must never break a word.
   const broken=await page.evaluate(()=>{
    const types=document.querySelector('.vehicle-types'),found=[]
    for(const room of ['','250px']){
     types.style.maxWidth=room
     for(const node of [...types.children].flatMap(button=>[...button.childNodes])){
      const range=document.createRange()
      range.selectNodeContents(node)
      if(new Set([...range.getClientRects()].map(r=>Math.round(r.top))).size>1)found.push(node.textContent)
     }
    }
    return found
   })
   assert.deepEqual(broken,[],path+' at '+width)
  }
 })

 test('S-19 C-17 a price limit on the search replaces the one for messages',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,channels:['generic']}),page=await openPage(t,app,'/watches/new')
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx-5')
  await page.getByLabel('Only tell me up to',{exact:true}).fill('18000')
  await page.getByLabel('Maximum price',{exact:true}).fill('21000')
  await page.getByLabel('Only tell me up to',{exact:true}).waitFor({state:'hidden'})
  await see(page,/read once a day, so estimates cover the whole market/)
  await button(page,'Create watch').click()
  await app.until('the first check',30,async()=>(await app.get('dashboard')).checks[0]?.vehicles===3)
  await app.idle()
  await see(page,/up to \$21,000/)
  const [watch]=await app.watches()
  assert.deepEqual([watch.filter.max_price,watch.alert.max_price],[21000,undefined])
  assert.ok(site.searches().some(url=>url.includes('price_max=21000')))
  assert.deepEqual([...(await app.listings()).keys()].sort(),['101','102','104'])
  await page.getByRole('link',{name:/^Edit/}).click()
  await page.getByLabel('Maximum price',{exact:true}).fill('')
  await page.getByLabel('Only tell me up to',{exact:true}).waitFor()
 })

 test('C-16 a watch is deleted together with the vehicles only it found',async t=>{
  const {app}=await collected(t),kept=await app.addWatch({name:'Low km',filter:{make:'mazda',model:'mx-5',max_kms:60000}})
  await app.run('scraper')
  const page=await openPage(t,app,'/watches'),dialog=page.getByRole('dialog')
  await page.getByRole('link',{name:'Edit MX-5'}).click()
  await button(page,'Delete').click()
  await see(dialog,/another watch also found/)
  assert.ok((await dialog.boundingBox()).height<240,'the question is short')
  await button(dialog,'Cancel').click()
  await dialog.waitFor({state:'hidden'})
  assert.equal((await app.watches()).length,2)
  await button(page,'Delete').click()
  await button(dialog,'Delete watch and 3 vehicles').click()
  await page.getByRole('heading',{name:'Watches',level:1}).waitFor()
  assert.deepEqual((await app.watches()).map(w=>w.id),[kept.id])
  assert.deepEqual([...(await app.listings()).keys()],['101'])
  await page.getByRole('link',{name:'Vehicles',exact:true}).click()
  await shows(app,page,['101'])
 })

 test('M-08 every assistant has its own setup, with or without a token',async t=>{
  const app=await startApp(t),page=await openPage(t,app,'/settings'),setup=page.locator('#setup pre')
  await page.getByLabel('Enable MCP').check()
  const tools={'Claude Code':'claude mcp add','Codex':'codex mcp add','Cursor':'"mcpServers"','VS Code':'"type": "http"',
   'Gemini CLI':'gemini mcp add','Claude Desktop':'mcp-remote'}
  for(const [name,text] of Object.entries(tools)){
   await button(page,name).click()
   const plain=await setup.textContent()
   assert.ok(plain.includes(text)&&plain.includes(app.base+'/mcp')&&!/TOKEN/i.test(plain),name+': '+plain)
  }
  await page.getByLabel('Client name').fill('Laptop')
  await button(page,'Create token').click()
  await page.locator('#token:not(:empty)').waitFor()
  for(const name of Object.keys(tools)){
   await button(page,name).click()
   assert.match(await setup.textContent(),/TOKEN/,name)
  }
 })

 test('L-13 vehicles start near the top and nothing moves while they load',async t=>{
  const cars=['mx-5','axela','demio','cx-5','atenza'].flatMap((model,m)=>Array.from({length:4},(_,i)=>car(101+m*10+i,{model,price:15000+m*900+i*700,km:60000+i*1000})))
  const {app}=await collected(t,{cars,watch:{name:'Cars',filter:{}}}),page=await openPage(t,app)
  await page.addInitScript(()=>{
   window.shift=0
   if(PerformanceObserver.supportedEntryTypes.includes('layout-shift'))new PerformanceObserver(list=>{
    for(const entry of list.getEntries())if(!entry.hadRecentInput)window.shift+=entry.value
   }).observe({type:'layout-shift',buffered:true})
  })
  // Rows that fit completely in the first screen.
  const fits=()=>page.locator('#results tbody tr').evaluateAll(rows=>rows.filter(row=>row.getBoundingClientRect().bottom<=innerHeight).length)
  for(const [width,height,least] of [[1280,900,4],[390,844,2]]){
   await page.setViewportSize({width,height})
   await page.goto(app.base+'/')
   await page.locator('#results tbody tr').first().waitFor()
   assert.ok(await fits()>=least,`${await fits()} rows fit at ${width}`)
   await page.waitForTimeout(300)
   assert.ok(await page.evaluate(()=>window.shift)<.01,`moved ${await page.evaluate(()=>window.shift)} at ${width}`)
  }
  // The tools stay in view on a wide screen.
  await page.setViewportSize({width:1280,height:900})
  await page.evaluate(()=>scrollTo(0,500))
  const box=await page.getByLabel('Search vehicles').boundingBox()
  assert.ok(box.y>=0&&box.y<80,'search is at '+box.y)
 })

 test('L-19 the controls and price cards have room for their labels',async t=>{
  const {app}=await collected(t,{watch:{name:'Bikes',filter:{vehicle_type:'motorcycle'}},cars:Array.from({length:12},(_,i)=>
   car(401+i,{style:'sports',make:'cfmoto',model:'675 sr-r',price:i<10?11000+i*200:null,km:900*(i+1),specs:{Model:'675 SR-R','Engine size':'675 cc'}}))})
  const page=await openPage(t,app)
  for(const width of [820,1255]){
   await page.setViewportSize({width,height:900})
   await see(page.locator('.market').first(),'Motorcycle · 12 active · 10 priced')
   // Several cards share the row, so one card alone must not hide a cut label.
   assert.ok(await page.locator('.market').first().evaluate(card=>{
    card.after(...[1,2,3,4].map(()=>card.cloneNode(true)))
    const p=card.querySelector('p'),fits=p.scrollWidth<=p.clientWidth
    while(card.nextSibling)card.nextSibling.remove()
    return fits
   }),'the card cuts its label at '+width)
   const tabs=await page.locator('.tabs').boundingBox(),search=await page.getByLabel('Search vehicles').boundingBox()
   assert.ok(search.y>=tabs.y+tabs.height+8,'the search shares a row with the sections at '+width)
  }
 })

 test('L-14 a vehicle title is a link that can open another tab',async t=>{
  const {app}=await collected(t),page=await openPage(t,app)
  const link=page.getByRole('link',{name:/listing 104$/}).first()
  const [tab]=await Promise.all([page.context().waitForEvent('page'),link.click({modifiers:['ControlOrMeta']})])
  await tab.getByRole('dialog').getByRole('heading',{name:/mx-5/i}).waitFor()
  assert.equal(new URL(tab.url()).searchParams.get('vehicle'),'104')
  assert.equal(await page.getByRole('dialog').isVisible(),false)
  await link.click()
  await see(page.getByRole('dialog'),'Listing history')
 })

 test('P-11 each heading lines up with its column',async t=>{
  const {app}=await collected(t),page=await openPage(t,app)
  await page.locator('#results tbody tr').first().waitFor()
  const off=await page.evaluate(()=>{
   const left=cell=>{const range=document.createRange();range.selectNodeContents(cell);return Math.min(...[...range.getClientRects()].filter(r=>r.width).map(r=>r.left))}
   return ['place','seen'].map(name=>Math.abs(left(document.querySelector('th.'+name))-left(document.querySelector('td.'+name))))
  })
  assert.ok(off.every(px=>px<2),off.join())
 })

 test('L-15 a watch opens the vehicles it found, from its card and from activity',async t=>{
  const cars=[...market(),car(301,{make:'toyota',model:'prius'}),car(105,{specs:{Transmission:'Automatic'}})]
  const {app,watch}=await collected(t,{cars}),prius=await app.addWatch({name:'Prius',filter:{make:'toyota',model:'prius'}})
  await app.run('scraper',{watch:prius.id})
  const page=await openPage(t,app,'/watches')
  await page.getByRole('link',{name:'MX-5',exact:true}).click()
  const mine=['101','102','103','104','105'],shown=expected=>app.until('vehicles '+expected,10,async()=>String((await ids(page)).sort())===String(expected))
  await shown(mine)
  assert.equal(new URL(page.url()).searchParams.get('watch'),watch.id)
  // The address alone is enough, so it can be bookmarked.
  await page.reload()
  await shown(mine)
  await button(page,'Remove filter Found by MX-5').click()
  await shown([...mine,'301'])
  await page.goto(app.base+'/watches')
  await page.getByRole('link',{name:'1 vehicle',exact:true}).click()
  await shown(['301'])
  await page.goto(app.base+'/activity')
  await page.getByRole('link',{name:'MX-5'}).first().click()
  await shown(mine)
  await button(page,/^Filters/).click()
  await page.getByRole('dialog').getByRole('combobox',{name:'Found by'}).selectOption('Prius')
  await button(page,'Apply filters').click()
  await shown(['301'])
  // Details that a watch asks for narrow its own vehicles too.
  const manual=await app.addWatch({name:'Manual',filter:{make:'mazda',model:'mx-5',attributes:{Transmission:'Manual'}}})
  await app.run('scraper',{watch:manual.id})
  await page.goto(app.base+'/?watch='+manual.id)
  await shown(mine.slice(0,4))
  await page.goto(app.base+'/?watch='+watch.id)
  await shown(mine)
  await page.goto(app.base+'/?watch=gone')
  await see(page,'No matching vehicles')
  await button(page,'Remove filter Found by a deleted watch').click()
  await shown([...mine,'301'])
 })

 test('A-08 an empty Deals page says why and shows the closest vehicles',async t=>{
  const {app}=await collected(t,{watch:{...mx5,alert:{mode:'deals',min_discount:40,channels:[]}}})
  const page=await openPage(t,app,'/?tab=deals')
  await see(page,'No deals right now')
  await see(page,'found in the last 3 days')
  const near=page.locator('.near .deal')
  assert.deepEqual(await near.evaluateAll(rows=>rows.map(row=>row.dataset.id)),['104'])
  assert.match(await near.first().innerText(),/2\d\.\d%[^]*MX-5 asks for 40%/)
  await near.getByRole('link').first().click()
  await see(page.getByRole('dialog'),'Listing history')
 })

 test('A-08 a vehicle found too long ago for a deal says so',async t=>{
  const {app}=await collected(t,{watch:{...mx5,alert:{mode:'deals',min_discount:10,channels:[]}}})
  await app.stop()
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  db.exec("UPDATE listings SET date_scraped=datetime('now','-5 days')")
  db.close()
  await app.launch()
  const page=await openPage(t,app,'/?tab=deals')
  await see(page,'No deals right now')
  assert.match(await page.locator('.near .deal[data-id="104"]').innerText(),/Found more than 3 days ago/)
 })

 test('L-16 the seller’s description is shown with its formatting, and never runs',async t=>{
  const about=`<p>One owner.<br>Always garaged.</p><p><strong>Extras:</strong></p><ul class="o-list2"><li>Tow bar</li><li><a href="https://example.com">Roof rack</a></li></ul>
   <p>Recent work:\n- New tyres\n- Cam belt\nCall Sam.</p><h4>FINANCE</h4><p>Ask <em>us</em> &lt;b&gt;today&lt;/b&gt;</p>
   <img src=x onerror="window.hacked=1"><script>window.hacked=1</script>`
  const long=Array.from({length:60},(_,i)=>`<p>Paragraph ${i+1}</p>`).join('')
  const {app}=await collected(t,{cars:[car(101,{about}),car(102,{about:long}),car(103)]}),page=await openPage(t,app)
  const box=page.getByRole('region',{name:'Description'})
  // A long one is folded until asked for.
  await page.goto(app.base+'/?vehicle=102')
  const height=()=>box.boundingBox().then(b=>Math.round(b.height))
  await button(box,'Show more').waitFor()
  const folded=await height()
  await button(box,'Show more').click()
  assert.ok(await height()>folded*2)
  await button(box,'Show less').click()
  assert.equal(await height(),folded)
  await page.goto(app.base+'/?vehicle=103')
  await see(page.getByRole('dialog'),'Listing history')
  assert.equal(await box.count(),0)
  await page.goto(app.base+'/?vehicle=101')
  await see(box,'One owner.')
  assert.deepEqual(await box.getByRole('listitem').allInnerTexts(),['Tow bar','Roof rack','New tyres','Cam belt'])
  assert.equal(await box.locator('strong').innerText(),'Extras:')
  assert.equal(await box.locator('em').innerText(),'us')
  await see(box,'<b>today</b>')
  assert.equal(await box.locator('img,script,a,[class^="o-"]').count(),0)
  assert.equal(await page.evaluate(()=>window.hacked),undefined)
  assert.equal(await button(box,'Show more').count(),0)
 })

 test('L-16 the description keeps its formatting in a browser without setHTML',async t=>{
  const {app}=await collected(t,{cars:[car(101,{about:'<p>One <strong>careful</strong> owner</p><ul><li>Tow bar</li></ul>'})]}),page=await openPage(t,app)
  await page.addInitScript(()=>{delete Element.prototype.setHTML})
  // What an altered database could hold.
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  db.prepare("UPDATE listings SET description=description||?").run('<p onclick="hacked=1" class="x">End<img src=x onerror="hacked=1"><script>hacked=1</script><a href="javascript:1">link</a></p><style>*{display:none}</style>')
  db.close()
  await page.goto(app.base+'/?vehicle=101')
  const box=page.getByRole('region',{name:'Description'})
  await see(box,'careful')
  assert.equal(await box.locator('strong').innerText(),'careful')
  assert.deepEqual(await box.getByRole('listitem').allInnerTexts(),['Tow bar'])
  await see(box,'End')
  assert.equal(await box.locator('img,script,a,style,[onclick],.x').count(),0)
  assert.equal(await page.evaluate(()=>window.hacked),undefined)
 })

 test('L-17 the next and previous vehicles open from the vehicle itself',async t=>{
  const cars=Array.from({length:12},(_,i)=>car(101+i,{price:15000+i*500,km:60000+i}))
  const {app}=await collected(t,{cars}),page=await openPage(t,app,'/?sort=price.up'),dialog=page.getByRole('dialog')
  const at=async(id,position)=>{
   await see(dialog,position)
   await see(dialog,'Trade Me #'+id)
   assert.equal(new URL(page.url()).searchParams.get('vehicle'),String(id))
  }
  await page.getByRole('link',{name:/listing 109$/}).click()
  await at(109,'9 of 12')
  await button(dialog,'Next vehicle').click()
  await at(110,'10 of 12')
  // The list shows ten to a page. The next one comes from the second page.
  await page.keyboard.press('ArrowRight')
  await at(111,'11 of 12')
  await page.keyboard.press('ArrowRight')
  await at(112,'12 of 12')
  assert.ok(await button(dialog,'Next vehicle').isDisabled())
  await page.keyboard.press('ArrowLeft')
  await button(dialog,'Previous vehicle').click()
  await at(110,'10 of 12')
  await button(dialog,'Previous vehicle').click()
  await at(109,'9 of 12')
  // The photo gallery keeps the arrow keys for itself.
  await dialog.locator('.gallery .frame').focus()
  await page.keyboard.press('ArrowRight')
  await see(dialog,'2 of 2')
  await at(109,'9 of 12')
  // Stepping leaves one entry to go back over.
  await page.goBack()
  await dialog.waitFor({state:'hidden'})
  assert.equal(await page.evaluate(()=>location.search),'?sort=price.up')
 })

 test('L-18 a vehicle opens at full size with what the list already knows',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog')
  let answer
  const held=new Promise(done=>{answer=done})
  await page.route('**/api/vehicle',async route=>{await held;await route.continue()})
  await page.getByRole('link',{name:/listing 104$/}).first().click()
  await see(dialog,'$15,000')
  await see(dialog,'63,000 km')
  const before=await dialog.boundingBox()
  answer()
  await see(dialog,'Listing history')
  assert.deepEqual(await dialog.boundingBox(),before)
 })

 test('L-20 a price drop shows in the list, and the vehicle shows every price',async t=>{
  const {app,site}=await collected(t),price=(id,value)=>{site.cars=site.cars.map(c=>c.id===id?{...c,price:value}:c)}
  price('102',20000)
  await app.run('scraper')
  price('102',19500)
  price('103',23000)
  await app.run('scraper')
  const page=await openPage(t,app),dialog=page.getByRole('dialog'),row=id=>page.locator(`#results [data-id="${id}"]`)
  await see(row('102'),'Down $1,500')
  assert.equal(await page.getByText(/^Down/).count(),1)
  await row('102').getByRole('link').click()
  const history=dialog.getByRole('region',{name:'Price history'})
  await history.waitFor()
  assert.deepEqual((await history.getByRole('listitem').allInnerTexts()).map(text=>text.match(/\$[\d,]+|Down|Up/g).join(' ')),
   ['$19,500 Down $500','$20,000 Down $1,000','$21,000'])
  await see(dialog.locator('.overview .line'),'Down $1,500')
  // A vehicle with one price has no history to show.
  await page.goto(app.base+'/?vehicle=101')
  await see(dialog,'Listing history')
  assert.equal(await history.count(),0)
  await page.goto(app.base+'/?vehicle=103')
  await see(history,'Up $1,000')
  assert.equal(await dialog.locator('.dropped').count(),0)
 })

 test('L-23 the Trade Me number sits beside the title, or below a title that needs the room',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/?vehicle=101'),dialog=page.getByRole('dialog')
  const number=dialog.getByText('Trade Me #101',{exact:true}),title=dialog.getByRole('heading',{level:2})
  const boxes=()=>Promise.all([title,number].map(part=>part.boundingBox()))
  await see(dialog,'Vehicle details')
  await number.waitFor()
  let [name,id]=await boxes()
  assert.ok(id.x>=name.x+name.width&&id.y>=name.y&&id.y+id.height<=name.y+name.height)
  await dialog.evaluate(box=>box.scrollTo(0,box.scrollHeight))
  assert.equal((await number.boundingBox()).y,id.y)
  await page.setViewportSize({width:375,height:700})
  ;[name,id]=await boxes()
  assert.ok(id.x===name.x&&id.y>=name.y+name.height)
 })

 test('L-21 the focus ring on the vehicle arrows stays clear of the text between them',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog')
  await page.locator('#results .title').first().click()
  await see(dialog,'1 of 4')
  for(const [key,name,position] of [['ArrowRight','Next vehicle','2 of 4'],['ArrowRight','Next vehicle','3 of 4'],['ArrowLeft','Previous vehicle','2 of 4']]){
   await page.keyboard.press(key)
   await see(dialog,position)
   const gap=await button(dialog,name).evaluate(arrow=>{
    const style=getComputedStyle(arrow),ring=arrow.getBoundingClientRect(),text=arrow.parentElement.querySelector('span').getBoundingClientRect()
    if(document.activeElement!==arrow||style.outlineStyle==='none')return 'no ring'
    const reach=parseFloat(style.outlineWidth)+parseFloat(style.outlineOffset)
    return Math.max(ring.left-reach-text.right,text.left-ring.right-reach)
   })
   assert.ok(gap>=2,`${name}: ${gap}`)
  }
 })

 test('L-22 the first photos of the vehicles on both sides load before they are opened',async t=>{
  const cars=Array.from({length:12},(_,i)=>car(101+i,{price:15000+i*500,km:60000+i}))
  const {app}=await collected(t,{cars}),page=await openPage(t,app,'/?sort=price.up'),dialog=page.getByRole('dialog'),large=[]
  page.on('request',request=>{
   const [,file]=request.url().match(/photoserver\/1024sq\/(\d+)\.jpg/)||[]
   if(file)large.push(file)
  })
  const loaded=files=>app.until('photos '+files,10,async()=>files.every(file=>large.includes(file)))
  await page.getByRole('link',{name:/listing 105$/}).click()
  await loaded(['1051','1041','1061'])
  assert.equal(large[0],'1051')
  await page.keyboard.press('ArrowRight')
  await see(dialog,'6 of 12')
  await loaded(['1071'])
  // The step used the photo that was already there.
  assert.equal(large.filter(file=>file==='1061').length,1)
  // The list shows ten to a page. The neighbour comes from the next page.
  await page.keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  await page.getByRole('link',{name:/listing 110$/}).click()
  await loaded(['1101','1091','1111'])
  await page.keyboard.press('ArrowRight')
  await see(dialog,'11 of 12')
 })

 test('L-29 the large photo starts to load before the details arrive',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog'),large=[]
  page.on('request',request=>{if(request.url().includes('/1024sq/'))large.push(request.url().split('/').at(-1))})
  let answer
  const held=new Promise(done=>{answer=done})
  await page.route('**/api/vehicle',async route=>{await held;await route.continue()})
  await page.getByRole('link',{name:/listing 104$/}).first().click()
  await app.until('the large photo',5,async()=>large.includes('1041.jpg'))
  answer()
  await see(dialog,'Listing history')
  await dialog.locator('img.hero').waitFor()
  // The gallery shows the photo that was already there.
  assert.equal(large.filter(file=>file==='1041.jpg').length,1)
 })

 test('L-30 a vehicle under the pointer stays there when new ones arrive above it',async t=>{
  const cars=Array.from({length:24},(_,i)=>car(101+i,{price:15000+i*500,km:60000+i}))
  const {app,site}=await collected(t,{cars}),page=await openPage(t,app,'/?sort=price.up')
  const top=id=>page.locator(`#results tr[data-id="${id}"]`).evaluate(row=>Math.round(row.getBoundingClientRect().top))
  let next=201
  const arrive=async price=>{
   const id=next++
   site.cars=[...site.cars,car(id,{price,km:50000})]
   await app.run('scraper')
   await page.locator(`#results tr[data-id="${id}"]`).waitFor()
   await page.waitForTimeout(300)
  }
  // From the top of the page, and from further down.
  for(const [id,scroll] of [['102',0],['105',400]]){
   await page.evaluate(y=>scrollTo(0,y),scroll)
   await page.locator(`#results tr[data-id="${id}"] .place`).hover()
   const before=await top(id)
   await arrive(9000+next)
   assert.ok(Math.abs(await top(id)-before)<=1,`${id} moved from ${before} to ${await top(id)}`)
  }
  // Without a pointer on the list, new vehicles appear at the top as usual.
  await page.evaluate(()=>scrollTo(0,0))
  await page.mouse.move(5,5)
  await arrive(8000)
  assert.equal(await page.evaluate(()=>scrollY),0)
 })

 test('P-15 a dialog opened right after closing a vehicle stays open',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog')
  // Going back in the history can take a while on a busy computer.
  await page.evaluate(()=>{
   const go=navigation.traverseTo.bind(navigation)
   navigation.traverseTo=key=>({finished:new Promise(done=>setTimeout(done,500)).then(()=>go(key).finished).finally(()=>{window.returned=true})})
  })
  await page.locator('#results .title').first().click()
  await see(dialog,'1 of 4')
  await page.keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  await page.keyboard.press('?')
  await see(dialog,'Keyboard shortcuts')
  await page.waitForFunction(()=>window.returned)
  assert.equal(new URL(page.url()).searchParams.get('vehicle'),null)
  assert.ok(await dialog.isVisible())
  await page.keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  // The next key can arrive before the browser reports the closing.
  await page.locator('#results .title').first().click()
  await see(dialog,'1 of 4')
  await page.evaluate(()=>{
   window.returned=false
   document.querySelector('dialog[open]').close()
   document.body.dispatchEvent(new KeyboardEvent('keydown',{key:'?',bubbles:true}))
  })
  await page.waitForFunction(()=>window.returned)
  assert.equal(new URL(page.url()).searchParams.get('vehicle'),null)
  await see(dialog,'Keyboard shortcuts')
 })

 test('P-12 vehicles are searched, walked, saved and opened from the keyboard',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog'),{keyboard}=page
  await page.locator('#results tbody tr').first().waitFor()
  const row=()=>page.evaluate(()=>document.activeElement.matches('.title')?document.activeElement.closest('[data-id]').dataset.id:null)
  const ids=await page.locator('#results tbody tr').evaluateAll(rows=>rows.map(r=>r.dataset.id))
  await keyboard.press('/')
  await keyboard.type('jks')
  assert.equal(await page.getByLabel('Search vehicles').inputValue(),'jks')
  await page.getByLabel('Search vehicles').fill('')
  await shows(app,page,ids)
  await page.getByLabel('Search vehicles').blur()
  await keyboard.press('j')
  assert.equal(await row(),ids[0])
  await keyboard.press('j')
  await keyboard.press('j')
  await keyboard.press('k')
  assert.equal(await row(),ids[1])
  await keyboard.press('s')
  await button(page,'Save listing '+ids[1]).and(page.locator('[aria-pressed=true]')).waitFor()
  // Saving keeps the place in the list, so Enter still opens the vehicle.
  await page.waitForFunction(id=>document.activeElement.matches('.title')&&document.activeElement.closest('tr').dataset.id===id,ids[1])
  await keyboard.press('Enter')
  await see(dialog,'Trade Me #'+ids[1])
  await keyboard.press('s')
  await dialog.locator('[data-act^="save:"][aria-pressed=false]').waitFor()
  await keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  // A combination belongs to the browser.
  await page.getByLabel('Search vehicles').blur()
  await page.evaluate(()=>document.activeElement.blur())
  await keyboard.press('Alt+j')
  assert.equal(await row(),null)
  await keyboard.press('?')
  await see(dialog,'Keyboard shortcuts')
  await keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
 })

 test('P-13 the price cards take few presses of Tab, and arrow keys move between them',async t=>{
  const cars=['mx-5','axela','demio','cx-5','atenza'].flatMap((model,m)=>[1,2].map(i=>car(101+m*10+i,{model,price:15000+m*900+i*700})))
  const {app}=await collected(t,{cars,watch:{name:'Cars',filter:{}}}),page=await openPage(t,app)
  await page.locator('.market').nth(4).waitFor()
  const filters=button(page,/^Filters/),inTable=()=>page.evaluate(()=>!!document.activeElement.closest('#results'))
  await filters.focus()
  let presses=0
  while(!await inTable()&&presses<12){await page.keyboard.press('Tab');presses++}
  // The card, its price line and, in Firefox, the strip that scrolls.
  assert.ok(presses<=4,presses+' presses')
  const card=()=>page.evaluate(()=>[...document.querySelectorAll('.market')].indexOf(document.activeElement.closest('.market')))
  await page.locator('.market h2 button').first().focus()
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowRight')
  assert.equal(await card(),2)
  await page.keyboard.press('End')
  assert.equal(await card(),4)
  await page.keyboard.press('ArrowLeft')
  // Tab now reaches the price line of the same card.
  await page.keyboard.press('Tab')
  assert.equal(await card(),3)
  assert.equal(await page.evaluate(()=>document.activeElement.getAttribute('role')),'slider')
 })

 test('P-14 activity is grouped by day, leads with new vehicles and folds checks without any',async t=>{
  const {app,site}=await collected(t)
  await app.run('scraper')
  await app.run('scraper')
  await app.stop()
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  const day=86400000,first=db.prepare('SELECT id,started,finished FROM runs ORDER BY id').all()[0]
  const back=time=>new Date(Date.parse(time)-day).toISOString()
  db.prepare('UPDATE runs SET started=?,finished=? WHERE id=?').run(back(first.started),back(first.finished),first.id)
  db.close()
  await app.launch()
  const page=await openPage(t,app,'/activity')
  const days=page.getByRole('heading',{level:2})
  await days.first().waitFor()
  assert.deepEqual(await days.allInnerTexts(),['Today','Yesterday'])
  await page.getByRole('heading',{name:'4 new vehicles'}).waitFor()
  await see(page,'2 checks found nothing new')
  assert.doesNotMatch(await page.locator('#content').innerText(),/verified|details updated/)
  site.cars.push(car(105))
  await app.run('scraper')
  await page.getByRole('heading',{name:'1 new vehicle',exact:true}).waitFor()
  await see(page,'Checked MX-5')
 })

 test('C-18 what a watch finds stays in view beside the save button',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches/new')
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx-5')
  for(const [width,height] of [[1280,700],[360,700]]){
   await page.setViewportSize({width,height})
   await page.evaluate(()=>scrollTo(0,0))
   await button(page,'See what this finds').click()
   const found=page.locator('#found',{hasText:'on Trade Me now'})
   await found.waitFor()
   assert.equal(await page.evaluate(()=>scrollY),0)
   const box=await found.boundingBox()
   assert.ok(box.y+box.height<=height,'the result is out of view at '+width)
   assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'sideways scrolling at '+width)
  }
  // A result never describes another search.
  await page.getByLabel('Latest year').fill('2015')
  assert.equal(await page.locator('#found').innerText(),'')
 })

 test('C-21 a check that ends while a watch is being written leaves the form working',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches/new')
  await page.getByLabel('Make',{exact:true}).fill('yamaha')
  await app.run('scraper')
  await page.locator('#job',{hasText:'Check complete'}).waitFor()
  await page.getByText('Motorcycle',{exact:true}).click()
  await page.getByLabel('Style').waitFor()
  assert.equal(await page.getByLabel('Make',{exact:true}).inputValue(),'yamaha')
  // The form still saves, so its buttons are connected.
  await page.getByRole('radio',{name:/^Never/}).check()
  await page.getByLabel('Name',{exact:true}).fill('Bikes')
  await page.getByText('Car',{exact:true}).click()
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await button(page,'Create watch').click()
  await page.waitForURL('**/watches')
  assert.deepEqual((await app.watches()).map(w=>w.name),['MX-5','Bikes'])
 })

 test('C-22 a spelling that cannot be checked yet is not saved in silence',async t=>{
  const {app,site}=await collected(t),page=await openPage(t,app,'/watches/new')
  let held
  site.answer=(url,reply)=>{
   if(held)return false
   held=reply
   return true
  }
  await app.post('scraper')
  await app.until('the running check to ask Trade Me',20,()=>held)
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx5')
  await button(page,'See what this finds').click()
  await page.locator('#found',{hasText:'Another check is running'}).waitFor()
  await button(page,'Create watch').click()
  await page.getByRole('alert').filter({hasText:'cannot look up this make and model yet'}).waitFor()
  assert.equal((await app.watches()).length,1)
  // A changed name needs its own answer. The same one is saved on request.
  await page.getByLabel('Models, separated by commas').fill('mx55')
  await button(page,'Create watch').click()
  await page.getByRole('alert').filter({hasText:'cannot look up'}).waitFor()
  assert.equal((await app.watches()).length,1)
  await button(page,'Create watch').click()
  await page.waitForURL('**/watches')
  assert.equal((await app.watches())[1].filter.model,'mx55')
  held('')
 })

 test('C-23 creating a watch uses the answer that its preview already has',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches/new')
  let asked=0
  page.on('request',r=>{if(r.url().endsWith('/api/search-check'))asked++})
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx-5')
  await button(page,'See what this finds').click()
  await page.locator('#found',{hasText:'4 vehicles on Trade Me now'}).waitFor()
  // Limits do not change whether Trade Me knows the make and model.
  await page.getByLabel('Latest year').fill('2020')
  await button(page,'Create watch').click()
  await page.waitForURL('**/watches')
  assert.equal(asked,1)
  assert.equal((await app.watches()).length,2)
 })

 test('C-24 a misspelling found by the preview is not looked up again',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches/new')
  let asked=0
  page.on('request',r=>{if(r.url().endsWith('/api/search-check'))asked++})
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx5')
  await button(page,'See what this finds').click()
  await page.locator('#found',{hasText:'Try “mx-5”.'}).waitFor()
  await button(page,'Create watch').click()
  await page.getByRole('alert').filter({hasText:'Try “mx-5”.'}).waitFor()
  assert.equal(asked,1)
  assert.equal((await app.watches()).length,1)
 })

 test('C-25 a spelling corrected while its preview still runs is saved',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches/new')
  await page.getByLabel('Make',{exact:true}).fill('mazda')
  await page.getByLabel('Models, separated by commas').fill('mx5')
  await button(page,'See what this finds').click()
  await page.getByLabel('Models, separated by commas').fill('mx-5')
  await button(page,'Create watch').click()
  await page.waitForURL('**/watches')
  assert.equal((await app.watches())[1].filter.model,'mx-5')
 })

 test('C-19 a watch without a schedule says so once',async t=>{
  const {app}=await collected(t),page=await openPage(t,app,'/watches')
  await see(page,'Only when I ask')
  assert.equal(await page.locator('.watch dl div',{hasText:'Schedule'}).locator('dd').innerText(),'Only when I ask')
 })

 test('M-09 settings show one switch for assistants until it is on',async t=>{
  const app=await startApp(t),page=await openPage(t,app,'/settings')
  const mcp=page.getByLabel('Enable MCP'),readOnly=page.getByLabel('Read only for all clients')
  await mcp.waitFor()
  assert.equal(await readOnly.isVisible(),false)
  // Access can still be limited before it is given.
  await page.getByText('Permissions',{exact:true}).click()
  await readOnly.check()
  await page.getByText('Permissions',{exact:true}).click()
  await mcp.check()
  await readOnly.waitFor()
  assert.ok(await readOnly.isChecked())
  await mcp.uncheck()
  await readOnly.waitFor({state:'hidden'})
 })

 test('L-24 each vehicle is compared with others of its own kind',async t=>{
  // A manual NB costs more than an automatic one, and an older NA more than both.
  const kind=(id,year,price,gearbox,n)=>Array.from({length:n},(_,i)=>car(id+i,{year,price:price+i*200,km:150000+i*3000,specs:{Transmission:gearbox}}))
  const cars=[...kind(201,1991,21000,'Manual',5),...kind(301,2001,11000,'Manual',5),...kind(401,2001,7000,'Automatic',5),car(501,{price:4000,year:1970})]
  const {app}=await collected(t,{cars}),page=await openPage(t,app,'/?sort=year.up'),cost=id=>page.locator(`#results tr[data-id="${id}"] .cost`)
  await page.getByLabel('Listings per page').selectOption('20')
  await see(cost(501),'Too few similar to compare')
  // Among all of its model, 303 would look dear and 203 dearer still.
  await see(cost(303),/(Fair|Good) price/)
  await see(cost(203),/(Fair|Good) price/)
  await see(cost(403),/(Fair|Good) price/)
  await see(cost(303),/Usual \$[\d,]+–\$[\d,]+/)
  await page.locator('#results tr[data-id="303"] .title').click()
  const dialog=page.getByRole('dialog')
  // There are enough manuals, so the cheaper automatics do not count.
  await see(dialog,'From 4 similar vehicles (NB, manual, 2001)')
  await page.keyboard.press('Escape')
  await dialog.waitFor({state:'hidden'})
  // The chart gives the same answer as the list.
  await page.getByRole('slider').first().focus()
  await page.keyboard.press('Home')
  await see(page.locator('#market-peek'),'Too few similar to compare')
  await page.keyboard.press('ArrowRight')
  await see(page.locator('#market-peek'),/its estimate/)
 })

 test('E-01 a vehicle shows what similar ones ask, why, and the closest of them',async t=>{
  // These pages draw their cards from data they ask for.
  const cars=Array.from({length:12},(_,i)=>car(601+i,{year:2016+i%3,price:26000-i*500+(i%4?0:3500),km:30000+i*9000,trim:i%4?undefined:'Speedster'}))
  const {app}=await collected(t,{cars,asks:true}),page=await openPage(t,app,'/?vehicle=601'),dialog=page.getByRole('dialog')
  await see(dialog,/From \d+ similar vehicles \(ND, manual, 2016 to 2018\)/)
  await dialog.getByRole('img',{name:/^Similar vehicles ask .+ This one asks \$29,500\.$/}).waitFor()
  await dialog.getByText('What moves the estimate').click()
  await see(dialog,/Trim: Speedster\s*\+\$[\d,]+/i)
  await see(dialog,/30,000 km\s*\+\$[\d,]+/)
  await dialog.getByText('The closest vehicles').click()
  const closest=dialog.locator('.reasons li button').first(),name=await closest.innerText()
  await closest.click()
  await see(dialog.getByRole('heading',{level:2}),name)
  await page.waitForFunction(()=>!location.search.includes('601'))
 })

 test('E-02 a kit car has no estimate and an absurd price comes with a warning',async t=>{
  const cars=[...Array.from({length:8},(_,i)=>car(701+i,{price:20000+i*200})),car(710,{price:9000,title:'2016 Mazda MX-5 Exocet'}),car(711,{price:6000}),
   car(712,{price:20500,about:'Previously de-registered and re-certified in 2017.'})]
  const {app}=await collected(t,{cars}),page=await openPage(t,app,'/?vehicle=710'),dialog=page.getByRole('dialog')
  await see(dialog,'The advert describes a kit car')
  const absurd=(await openPage(t,app,'/?vehicle=711')).getByRole('dialog')
  await see(absurd,'Unusually cheap')
  await see(absurd,'Look for damage or a mistake')
  // A car that was put back on the road is an ordinary one.
  await see((await openPage(t,app,'/?vehicle=712')).getByRole('dialog'),'Fair price')
 })

 test('E-03 a price limit on the search still reads the whole market once a day',async t=>{
  const cars=Array.from({length:8},(_,i)=>car(801+i,{price:15000+i*1000,km:60000}))
  const {app,site}=await collected(t,{cars,watch:{...mx5,filter:{...mx5.filter,max_price:16000}}})
  const page=await openPage(t,app)
  await shows(app,page,['801','802'])
  await page.locator('#results tr[data-id="801"] .title').click()
  const dialog=page.getByRole('dialog')
  await see(dialog,'From 7 similar vehicles')
  await dialog.getByText('The closest vehicles').click()
  await see(dialog.locator('.reasons a[href*="/listing/80"]').first(),'2016 mazda mx-5')
  const whole=()=>site.searches().filter(url=>!url.includes('price_max')).length,read=whole()
  assert.ok(read>0)
  await app.run('scraper')
  assert.equal(whole(),read)
 })

 test('E-04 the seller’s words and the kind of engine decide what a vehicle is compared with',async t=>{
  // Both generations were sold in 2005, so only the advert can tell which it is.
  const mx=(id,title,year,price,values)=>car(id,{title:`${year} Mazda MX-5 ${title}`,year,price,km:150000,...values})
  // One seller typed 150 for 150,000 km.
  const cars=[mx(801,'NB8C',2005,9000),mx(802,'NB',2004,8800,{km:150}),mx(803,'NB 5MT',2003,8600,{specs:{}}),mx(804,'NB',2003,8700),
   mx(811,'NC1',2005,13000),mx(812,'NC',2006,13400),mx(813,'NC auto',2006,12800,{specs:{}}),mx(814,'NC',2007,13900)]
  const suv=(id,fuel,price,values)=>car(id,{make:'mitsubishi',model:'outlander',title:'2015 Mitsubishi Outlander 4WD',year:2015,price,km:90000,
   specs:{Transmission:'Automatic'},fuel,cc:2000,body:'SUV',origin:'NZ new',dealer:true,...values})
  cars.push(...[0,1,2].flatMap(i=>[suv(821+i,'Plug-in hybrid',25000+i*300),suv(831+i,'Petrol',15000+i*300),suv(841+i,'Diesel',17000+i*300)]),
   suv(851,'Hybrid',18000),suv(852,'Electric',30000,{cc:0}),
   suv(853,'Petrol',15900,{cc:0}))
  const {app}=await collected(t,{cars})
  await app.addWatch({name:'Outlander',filter:{make:'mitsubishi',model:'outlander'}})
  await app.run('scraper')
  const text=async id=>{
   const dialog=(await openPage(t,app,'/?vehicle='+id)).getByRole('dialog')
   await see(dialog,/similar vehicles? \(|needs at least two/)
   return dialog.innerText()
  }
  assert.match(await text(801),/From 3 similar vehicles \(NB, manual, 2003 to 2004\)/)
  assert.match(await text(811),/From 3 similar vehicles \(NC, 2006 to 2007\)/)
  // An advert without an engine size still gets an estimate.
  assert.match(await text(853),/From \d similar vehicles \(ZJ, automatic, 2015\)/)
  // A plug-in is another purchase altogether, and nothing else here runs on electricity alone.
  assert.match(await text(821),/From 2 similar vehicles \(ZJ, automatic, 2015\)/)
  assert.match(await text(852),/An estimate needs at least two similar vehicles/)
 })

 test('C-20 a watch for motorcycles can ask for new ones only',async t=>{
  const bike=(id,condition)=>car(id,{style:'sports',make:'yamaha',model:'yzf-r3',km:0,year:new Date().getFullYear(),specs:{Model:'YZF-R3'},condition})
  const site=await fakeTradeMe(t,[bike(951,'new'),bike(952)]),app=await startApp(t,{site}),page=await openPage(t,app,'/watches/new')
  await page.getByText('Motorcycle',{exact:true}).click()
  await page.getByLabel('Make',{exact:true}).fill('yamaha')
  const condition=page.getByRole('combobox',{name:'Condition',exact:true})
  await condition.selectOption('new')
  await button(page,'Create watch').click()
  // Saving starts the first check. One motorcycle does not say that it is new.
  await page.locator('.watch dd b',{hasText:'2'}).waitFor()
  await app.idle()
  await page.getByRole('link',{name:'Vehicles',exact:true}).click()
  await shows(app,page,['951'])
  await page.getByRole('link',{name:'Watches'}).click()
  await page.getByRole('link',{name:/^Edit/}).click()
  await page.reload()
  await condition.waitFor()
  assert.equal(await condition.inputValue(),'new')
  assert.deepEqual((await app.watches())[0].filter.attributes,{Condition:'new'})
  await condition.selectOption('')
  await button(page,'Save changes').click()
  await app.until('no condition',10,async()=>!Object.keys((await app.watches())[0].filter.attributes??{}).length)
 })

 // The second kind of page writes these names with capitals.
 for(const asks of [false,true])test(`E-05 L-27 new, ex-demo and used vehicles are shown, filtered and compared apart, from page data ${asks?'asked for':'inside'}`,async t=>{
  const line=(id,condition,price,km)=>[0,1,2,3].map(i=>car(id+i,{year:2025,price:price+i*300,km:km+i*10,condition,dealer:true}))
  const bike=(id,values)=>car(id,{style:'sports',make:'cfmoto',model:'675 sr-r',price:12000,km:0,year:new Date().getFullYear(),specs:{Model:'675 SR-R'},...values})
  const cars=[...line(901,'new',50000,20),...line(911,'demo',46000,2500),...line(921,undefined,40000,15000),
   car(931,{year:2025,price:41000,km:16000,condition:'certified'}),
   bike(941,{condition:'new'}),bike(942),bike(943,{year:2015,km:9000})]
  const {app}=await collected(t,{cars,asks,watch:{name:'Cars',filter:{}}})
  await app.addWatch({name:'Bikes',filter:{vehicle_type:'motorcycle'}})
  await app.run('scraper')
  const page=await openPage(t,app),dialog=page.getByRole('dialog')
  const listed=async()=>(await ids(page)).toSorted()
  const pick=async(kind,value,expected)=>{
   await button(page,/^Filters/).click()
   if(kind==='car')await dialog.locator('details').evaluate(d=>{d.open=true})
   await dialog.locator(`.${kind}-specs [name="spec-Condition"]`).selectOption(value)
   await button(dialog,'Apply filters').click()
   await app.until(value+' vehicles',10,async()=>String(await listed())===String(expected))
  }
  await page.locator('[data-type="car"]').click()
  await pick('car','new',['901','902','903','904'])
  await see(page.locator('#results tr[data-id="901"]'),/New/)
  await pick('car','ex-demo',['911','912','913','914'])
  await see(page.locator('#results tr[data-id="911"]'),/Ex-demo/)
  await pick('car','used',['921','922','923','924','931'])
  await page.reload()
  await app.until('the filter survives',10,async()=>String(await listed())==='921,922,923,924,931')
  await page.locator('[data-type="motorcycle"]').click()
  await pick('bike','new',['941'])
  // A recent motorcycle that is not marked could be either.
  await pick('bike','used',['943'])
  const text=async id=>{
   const dialog=(await openPage(t,app,'/?vehicle='+id)).getByRole('dialog')
   await see(dialog,/similar vehicles? \(/)
   return (await dialog.innerText()).replace(/\s+/g,' ')
  }
  const fresh=await text(901),used=await text(921)
  assert.match(fresh,/From 3 similar vehicles \(ND, manual, new, 2025\)/)
  assert.match(fresh,/Condition New/)
  assert.match(used,/From 4 similar vehicles \(ND, manual, 2025\)/)
  assert.match(used,/Condition Used/)
 })

 test('L-25 the page stays still behind an open dialog',async t=>{
  const {app}=await collected(t),page=await openPage(t,app),dialog=page.getByRole('dialog')
  await page.setViewportSize({width:1280,height:500})
  for(const open of [page.locator('#results .title').first(),button(page,'Filters')]){
   await open.click()
   await dialog.waitFor()
   const before=await page.evaluate(()=>scrollY),box=await dialog.boundingBox()
   // Over the backdrop, then past the end of the dialog itself.
   for(const [x,y] of [[20,250],[box.x+box.width/2,box.y+box.height/2]]){
    await page.mouse.move(x,y)
    for(let i=0;i<4;i++){await page.mouse.wheel(0,900);await page.waitForTimeout(100)}
   }
   assert.equal(await page.evaluate(()=>scrollY),before)
   await page.keyboard.press('Escape')
   await dialog.waitFor({state:'hidden'})
  }
 })

 test('P-16 pages change at once and keep their heading in one place',async t=>{
  const {app}=await collected(t),page=await openPage(t,app)
  for(const [width,height] of [[1280,900],[390,844]]){
   await page.setViewportSize({width,height})
   const tops={}
   for(const path of ['/','/watches','/watches/new','/activity','/settings']){
    await page.goto(app.base+path)
    await page.locator('#content :is(table,.watch,#watch-form,.run,#integration)').first().waitFor({state:'attached'})
    tops[path]=await page.locator('h1').evaluate(h=>{const r=document.createRange();r.selectNodeContents(h);const b=r.getBoundingClientRect();return Math.round(b.top+b.height/2)})
   }
   assert.ok(Object.values(tops).every(top=>Math.abs(top-tops['/'])<=2),width+' '+JSON.stringify(tops))
  }
  await page.setViewportSize({width:1280,height:900})
  const moving=await page.evaluate(async()=>{
   document.querySelector('nav a[href="/watches"]').click()
   while(!document.querySelector('.watch'))await new Promise(done=>setTimeout(done))
   return !!document.activeViewTransition||document.getAnimations().some(a=>a.effect.pseudoElement?.startsWith('::view-transition'))
  })
  assert.equal(moving,false)
 })

 test('P-17 hyphens in names keep their natural width and prices stay aligned',async t=>{
  const {app}=await collected(t),page=await openPage(t,app)
  await page.locator('#results .title').first().waitFor()
  const [title,narrow,wide]=await page.evaluate(async()=>{
   await document.fonts.ready
   const width=(host,text,numerals)=>{
    const span=document.createElement('span')
    span.textContent=text
    if(numerals)span.style.fontVariantNumeric=numerals
    host.append(span)
    const {width}=span.getBoundingClientRect()
    span.remove()
    return width
   }
   const name=document.querySelector('#results .title'),price=document.querySelector('#results .cost b')
   return [Math.abs(width(name,'-----')-width(name,'-----','normal')),width(price,'11111'),width(price,'88888')]
  })
  assert.ok(title<.1,'hyphens differ by '+title)
  assert.ok(Math.abs(narrow-wide)<.1,narrow+' '+wide)
 })

 test('L-26 a chart reached with the keyboard keeps its preview when the page scrolls to it',async t=>{
  // Start at this size. A resize closes the preview, and its event can arrive late.
  const {app}=await collected(t),page=await openPage(t,app,'/',{viewport:{width:1280,height:500}}),peek=page.locator('#market-peek'),chart=page.getByRole('slider').first()
  await chart.focus()
  await page.keyboard.press('Home')
  await peek.waitFor()
  await page.keyboard.press('Escape')
  await peek.waitFor({state:'hidden'})
  const frames=()=>page.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(done)))))
  await page.locator('#results .bookmark button').last().focus()
  await page.evaluate(()=>scrollTo(0,document.documentElement.scrollHeight))
  await frames()
  const before=await page.evaluate(()=>scrollY)
  await chart.focus()
  await frames()
  assert.ok(await page.evaluate(()=>scrollY)<before,'the page scrolled to the chart')
  assert.equal(await peek.isVisible(),true)
  const [near,at]=[await peek.boundingBox(),await chart.boundingBox()]
  assert.ok(near.y>=0&&near.y+near.height<=500&&Math.min(Math.abs(near.y-at.y-at.height),Math.abs(at.y-near.y-near.height))<30,JSON.stringify([near,at]))
  // Scrolling the chart out of sight closes the preview.
  await page.evaluate(()=>scrollTo(0,document.documentElement.scrollHeight))
  await peek.waitFor({state:'hidden'})
 })

 test('C-20 L-27 P-18 an update that arrives while the mouse is down does not lose the click',async t=>{
  const {app,site}=await collected(t),page=await openPage(t,app)
  // Press, let a check change what is under the pointer, then let go.
  const press=async(target,change)=>{
   await target.scrollIntoViewIfNeeded()
   const box=await target.boundingBox()
   await page.mouse.move(box.x+box.width/2,box.y+box.height/2)
   await page.mouse.down()
   await change()
   await page.waitForTimeout(1500)
   await page.mouse.up()
  }
  const reprice=price=>async()=>{
   site.cars=site.cars.map(c=>({...c,price:c.price+price}))
   await app.run('scraper')
  }
  await press(page.locator('#results tr[data-id="103"] .title'),reprice(100))
  await page.waitForURL('**/?vehicle=103')
  await page.keyboard.press('Escape')
  await page.getByRole('dialog').waitFor({state:'hidden'})
  // The list catches up afterwards.
  await see(page.locator('#results tr[data-id="103"]'),'$22,100')

  await page.goto(app.base+'/activity')
  await press(page.locator('.run a[href]').first(),reprice(100))
  await page.waitForURL(url=>url.pathname!=='/activity')

  await page.goto(app.base+'/watches')
  // A press on plain text still shows the new state.
  await press(page.locator('.watch dt').first(),async()=>{
   const [watch]=await app.watches()
   await app.saveWatch(watch,{...watch,name:'Renamed'})
   await app.run('scraper')
  })
  await page.getByRole('heading',{name:'Renamed'}).waitFor()
  await press(page.getByRole('link',{name:/^Edit/}),async()=>{
   const [watch]=await app.watches()
   await app.saveWatch(watch,{...watch,name:'Again'})
   await app.run('scraper')
  })
  await page.waitForURL('**/watches/*')
  await page.locator('#watch-form').waitFor()
 })

 const axe=readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'),'utf8')
 for(const colorScheme of ['light','dark'])test(`P-01 P-02 P-04 every page fits and is accessible, ${colorScheme}`,async t=>{
  const {app,watch}=await collected(t,{watch:deals,channels:['generic']})
  const page=await openPage(t,app,'/',{colorScheme}),problems=[]
  for(const path of ['/','/?tab=deals','/?tab=saved','/?vehicle=104','/watches','/watches/new','/watches/'+watch.id,'/activity','/settings']){
   await page.goto(app.base+path)
   await page.locator('#content :is(table,.deal,.empty h2,.watch,#watch-form,.run,#integration)').first().waitFor({state:'attached'})
   if(path.includes('vehicle='))await see(page.getByRole('dialog'),'Listing history')
   for(const width of [360,768,1280]){
    await page.setViewportSize({width,height:900})
    const wide=await page.evaluate(()=>document.documentElement.scrollWidth-innerWidth)
    if(wide>0)problems.push(`${path} is ${wide}px too wide at ${width}px`)
   }
   await page.evaluate(axe)
   const {violations}=await page.evaluate(()=>axe.run({runOnly:['wcag2a','wcag2aa','wcag21a','wcag21aa']}))
   for(const v of violations)problems.push(`${path} ${v.id}: ${v.nodes.map(n=>n.target.join(' ')).slice(0,3).join(', ')}`)
  }
  assert.deepEqual(problems,[])
 })
})
