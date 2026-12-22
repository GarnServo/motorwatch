// The real dashboard on the real server, used the way a person would.
import {after,suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {createRequire} from 'node:module'
import {startApp} from '../world/app.mjs'
import {button,closeBrowser,openPage,see} from '../world/browser.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

after(closeBrowser)
const mx5={name:'MX-5',filter:{make:'mazda',model:['mx-5']}}
const deals={...mx5,alert:{mode:'deals',min_discount:10,channels:['generic']}}
// An app that has already collected these vehicles.
async function collected(t,{watch=mx5,cars=market(),...options}={}){
 const site=await fakeTradeMe(t,cars),app=await startApp(t,{site,...options})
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
  await page.getByRole('link',{name:'Vehicles'}).click()
  await shows(app,page,['104','101','102','103'])
 })

 test('C-01 C-08 every field of a watch survives a reload',async t=>{
  const app=await startApp(t),page=await openPage(t,app,'/watches/new',{allow:/400/})
  const values={Make:'mazda','Models, separated by commas':'mx-5, axela','Earliest year':'2010','Latest year':'2020','Maximum km':'90000',
   Keywords:'leather','Minimum engine size (cc)':'1500','Maximum engine size (cc)':'2500','Minimum km':'1000',
   'Minimum price':'500','Maximum price':'20000','Minimum discount %':'12.5','Year difference ±':'3','Odometer difference ± km':'9000',
   'Similar vehicles needed':'4','Listed in the last … days':'5','Time of day':'07:35',Name:'Everything'}
  const choices={Region:'2',District:'13','Safety rating':'8','Sold as':'true','How often':'1440',Transmission:'manual'}
  await page.locator('#watch-form').waitFor()
  await page.evaluate(()=>{for(const d of document.querySelectorAll('#watch-form details'))d.open=true})
  // A dropdown's label text also contains its options, so find those by role.
  const control=label=>choices[label]?page.getByRole('combobox',{name:label,exact:true}):page.getByLabel(label,{exact:true})
  for(const [label,value] of Object.entries(choices))await control(label).selectOption(value)
  for(const [label,value] of Object.entries(values))await page.getByLabel(label,{exact:true}).fill(value)
  for(const label of ['Special offers only','4WD only','Has a background check','Used'])await page.getByLabel(label,{exact:true}).check()
  await button(page,'Create watch').click()
  await page.getByRole('link',{name:/^Edit/}).click()
  await page.reload()
  await page.locator('#watch-form').waitFor()
  await page.evaluate(()=>{for(const d of document.querySelectorAll('#watch-form details'))d.open=true})
  for(const [label,value] of Object.entries({...choices,...values}))
   assert.equal(await control(label).inputValue(),value,label)
  for(const label of ['Special offers only','4WD only','Has a background check','Used'])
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
  await button(page,'Delete watch').click()
  await see(page,'Nothing to watch yet')
  await page.getByRole('link',{name:'Vehicles'}).click()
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
  await button(page,/listing 104$/).first().click()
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
  await see(page,'$6,000 below (28.6%)')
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
