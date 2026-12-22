// Run with node tests/dashboard.mjs [path-to-Chromium-or-Edge]
// Optional flags: BENCHMARK=1, TEST_REDUCED=1, TEST_DARK=1, TEST_FALLBACK=1.
import {mkdirSync,readFileSync, mkdtempSync, rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {createServer} from 'node:http'
import {instrument} from './ui-fixture.mjs'
import {spawn} from 'node:child_process'

function setup(){
 const listings=Array.from({length:121},(_,i)=>({
  revision:String(i+1),listing_id:String(i+1),title:'Car '+(i+1),price:10000+i,
  make:'Test',model:'Model',date_scraped:'2025-01-01',expired_at:i===120?'yes':null,
  inScope:true,median:10059.5,priced:120,delta:i===120?null:i-59.5
 }))
 const fixtures={listings,settings:{mcp:false,max_pages:10,attribute_fields:[],watches:[
   {id:"a",name:"Test alert",filter:{vehicle_type:"car",make:"mazda",model:"mx-5"},alert:{mode:"deals",max_price:20000,min_discount:10,days_back:3,year_window:2,min_comps:2,channels:[]},interval:1440,hour:18,minute:0,paused:false},
   {id:"b",name:"Daily",filter:{vehicle_type:"motorcycle",make:"yamaha"},alert:{mode:"off"},interval:0,hour:18,minute:0}]},
  channels:{email:{},discord:{},generic:{}},
  checks:[{watch:"a",checked:Date.now()/1000-60,vehicles:120},{watch:"b",checked:Date.now()/1000-60,vehicles:0,problem:"Trade Me stopped answering"}],
  deals:{total:0,waiting:0,items:[],channels:[],watches:{}},options:{models:['BMW I8','YAMAHA R3'],motorcycle_models:['YAMAHA R3'],locations:[],attributes:{},top:20000},runs:[]}
 fixtures.options.makes={car:{bmw:['i8'],subaru:['legacy']},motorcycle:{yamaha:['YZF-R3'],bmw:['S 1000 RR']}}
 window.fixtures=fixtures
 window.EventSource=class{constructor(){window.events=this}}
 const reply=value=>({ok:true,json:async()=>structuredClone(value)})
 window.fetch=async (url,options)=>{
  const args=JSON.parse(options?.body||'{}')
  if(url.startsWith('/api/dashboard'))return reply({runs:fixtures.runs,settings:fixtures.settings,channels:fixtures.channels,checks:fixtures.checks,revision:'1'})
  if(url==='/api/point'){
   window.pointFetches=(window.pointFetches||0)+1
   return reply(listings.slice(0,120).map((car,rank)=>({...car,rank,total:120,bin:Math.round(rank*1024/119),delta:rank-59.5})))
  }
  if(url==='/api/vehicle')return reply({...listings.find(c=>c.listing_id===args.id),related:[]})
  if(url==='/api/deals'&&args.summary)return reply({...fixtures.deals,items:[]})
  if(url!=='/api/browse')return reply(fixtures[url.slice(5)])
  const {q,tab,dir,page,size,saved}=args
  const all=listings.filter(c=>c.title.toLowerCase().includes(q))
  const tabs={All:all,Active:all.filter(c=>!c.expired_at),Expired:all.filter(c=>c.expired_at),Saved:all.filter(c=>saved.includes(c.listing_id))}
  const matches=tabs[tab].sort((a,b)=>dir*(a.price-b.price))
  const start=Math.min(page,Math.max(0,Math.ceil(matches.length/size)-1))*size
  return reply({rows:matches.slice(start,start+size),total:matches.length,groups:Object.fromEntries(Object.entries(tabs).map(([k,v])=>[k,v.length])),markets:[{revision:'market1',key:'TEST MODEL',count:120,priced:120,min:10000,max:10119,median:10059.5,bins:Array.from({length:120},(_,rank)=>Math.round(rank*1024/119))}]})
 }
 Object.defineProperty(window,'localStorage',{configurable:true,value:{
  getItem:key=>key==='rowCount'?'-10':'{',
  setItem(){throw Error('Denied')}
 }})
}
function hydrationProbe(){
 // Apply the production extractor to inert source HTML, the hydrated DOM
 // and a control with complete structured data. No network or script execution.
 const parser=new DOMParser()
 const tag=(label,value)=>'<tm-vehicle-basic-detail><svg aria-label="'+label+'"></svg>'+value+'</tm-vehicle-basic-detail>'
 const initial=tag('Transmission','Manual')
 const seats=tag('Seats','5')
 const end='</scr'+'ipt>'
 const source=initial+'<script>setTimeout(()=>document.body.insertAdjacentHTML("beforeend",'+JSON.stringify(seats)+'),300)'+end
 const structured='<tm-motors-listing-json-ld><script type="application/ld+json">{"vehicleTransmission":"Manual","vehicleSeatingCapacity":5}'+end+'</tm-motors-listing-json-ld>'
 const samples=[]
 for(const [name,html] of [['initial',source],['rendered',initial+seats],['structured',structured]]){
  let fields
  const start=performance.now()
  for(let i=0;i<250;i++){
   // The inert document has no navigation lifecycle. Benchmark extraction
   // after parsing, independently of the live WebDriver readiness guard.
   const doc=parser.parseFromString(html,'text/html')
   fields=extractVehicle('1',{readyState:'complete',querySelector:doc.querySelector.bind(doc),querySelectorAll:doc.querySelectorAll.bind(doc)},{pathname:'/listing/1'})
  }
  samples.push([name,+(performance.now()-start).toFixed(2),fields])
  if(fields?.Transmission!=='Manual'||(name==='initial'?fields.Seats!==undefined:fields.Seats!=='5'))throw Error('Hydration control '+name+' '+JSON.stringify(fields))
 }
 return '250 inert parses ms '+JSON.stringify(samples)
}
async function benchmark(){
 const summary=$('#summary')
 const original=summary.innerHTML
 if(summary.children.length!==1)throw Error('Expected one market fixture')
 const html=original.repeat(100)
 const median=values=>values.toSorted((a,b)=>a-b)[Math.floor(values.length/2)].toFixed(1)
 const layout=[[],[]],images=[[],[]]
 for(let i=0;i<18;i++){
  const mode=i%2
  summary.replaceChildren()
  void summary.offsetHeight
  const start=performance.now()
  summary.innerHTML=html
  for(const card of summary.children)card.style.contentVisibility=mode?'':'visible'
  void summary.scrollHeight
  if(i>=2)layout[mode].push(performance.now()-start)
 }
 summary.innerHTML=original
 for(let i=0;i<16;i++){
  const mode=i%2
  const batch=Array.from({length:10},(_,j)=>{
   const img=new Image()
   img.fetchPriority=mode&&j===0?'high':'auto'
   img.src='/photo?batch='+i+'&id='+j
   return img
  })
  await Promise.all(batch.map(img=>img.decode()))
  const entry=performance.getEntriesByName(batch[0].src)[0]
  if(i>=2)images[mode].push(entry.responseEnd-entry.startTime)
 }
 return '100-card layout visible/auto ms '+layout.map(median).join('/')+'; first image auto/high ms '+images.map(median).join('/')
}
async function galleryProbe(check){
 const {mountGallery}=await import('/ui/gallery.js')
 const sheet=document.createElement('dialog')
 sheet.innerHTML='<div class="gallery"></div>'
 document.body.append(sheet)
 sheet.showModal()
 const root=sheet.firstChild
 const images=[]
 const NativeImage=window.Image
 window.Image=class extends NativeImage{
  constructor(){super();images.push(this)}
 }
 const tick=()=>new Promise(requestAnimationFrame)
 const waitFor=async(test,label)=>{
  for(let i=0;i<120&&!test();i++)await new Promise(r=>setTimeout(r,16))
  check(test(),label)
 }
 const dispose=mountGallery(root,{title:'Gallery probe',photos:Array.from({length:18},(_,i)=>(100+i)+'.jpg')})
 try{
  const frame=root.querySelector('.frame')
  await waitFor(()=>frame.firstChild?.naturalWidth,'initial decode')
  await tick()
  const counter=root.querySelector('[aria-live="polite"]')
  const counterWidth=counter.offsetWidth
  check(parseFloat(getComputedStyle(counter).paddingInlineStart)>0,'photo count has horizontal padding')
  frame.click()
  const viewer=sheet.querySelector('.viewer')
  const key=key=>viewer.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true}))
  const current=n=>frame.firstChild?.src.endsWith('/'+n+'.jpg')
  const label=viewer.querySelector('[data-photo=reset]')
  check(getComputedStyle(counter).fontWeight===getComputedStyle(label).fontWeight,'photo count matches zoom label')
  const pointer=(type,x,y,id=1,target=frame.firstChild)=>target.dispatchEvent(new PointerEvent('pointer'+type,{
   pointerType:'touch',pointerId:id,isPrimary:id===1,clientX:x,clientY:y,bubbles:true
  }))
  check(viewer.open&&frame.firstChild.offsetHeight>=viewer.clientHeight-1,'fit small image to viewer')
  const wheel=deltaY=>frame.dispatchEvent(new WheelEvent('wheel',{deltaY,cancelable:true}))
  for(let i=0;i<5;i++)key('-')
  await tick()
  check(label.textContent==='25%'&&frame.firstChild.getBoundingClientRect().height===200,'zoom out below fit')
  key('0')
  wheel(100)
  await tick()
  check(label.textContent==='82%','wheel shrinks photo')
  wheel(-90)
  await tick()
  check(label.textContent==='100%','snap near fit from below')
  key('+')
  wheel(300)
  await tick()
  check(label.textContent==='100%','crossing fit stops once')
  for(let i=0;i<6;i++)wheel(5)
  await tick()
  check(label.textContent==='94%','fine wheel input escapes snap')
  key('0')
  for(let i=0;i<2;i++){pointer('down',640,400);pointer('up',640,400)}
  await tick()
  check(label.textContent==='250%','double tap')
  key('0')
  pointer('down',500,400)
  pointer('down',700,400,2)
  pointer('move',900,400,2)
  pointer('up',900,400,2)
  pointer('move',580,400)
  pointer('up',580,400)
  await tick()
  check(label.textContent==='200%'&&current(100),'pinch then pan without navigation')
  for(let i=0;i<4;i++)key('+')
  await tick()
  let writes=0
  const observer=new MutationObserver(entries=>writes+=entries.length)
  observer.observe(label,{childList:true})
  for(let i=0;i<10;i++){key('+');await tick()}
  observer.disconnect()
  check(label.textContent==='600%'&&!writes,'no redundant zoom writes')
  key('0')
  pointer('down',640,400)
  pointer('move',420,400)
  pointer('cancel',420,400)
  await tick()
  check(current(100)&&!frame.style.translate,'cancel restores frame')
  pointer('down',640,400)
  pointer('move',420,400)
  pointer('up',420,400)
  await waitFor(()=>current(101),'touch swipe')
  const start=performance.now()
  key('Home')
  check(current(100)&&images.filter(img=>img.src.endsWith('/100.jpg')).length===1,'instant cached return')
  const cached=performance.now()-start
  const beforeBurst=images.length
  for(let i=0;i<14;i++)key('ArrowRight')
  key('End')
  check(current(101)&&frame.firstChild.naturalWidth,'keep last decoded photo during burst')
  await waitFor(()=>current(117),'latest navigation wins')
  check(counter.offsetWidth===counterWidth,'photo count stays stable across digit changes')
  check(images.length-beforeBurst===1,'one new image for a rapid navigation burst')
  const retained=()=>images.filter(img=>img.hasAttribute('src')).length
  check(retained()<=3,'bounded gallery pool')
  key('ArrowLeft')
  await waitFor(()=>viewer.querySelector('[data-photo=retry]'),'failed load offers retry')
  check(current(117),'failed load keeps previous image')
  viewer.querySelector('[data-photo=retry]').click()
  await waitFor(()=>current(116),'retry recovers')
  const held=retained()
  const initialWidth=frameElement.width
  frameElement.width=360
  await waitFor(()=>frame.firstChild.offsetWidth===360,'resize to phone portrait')
  check(viewer.scrollWidth===360&&viewer.querySelector('[data-photo=next]').getBoundingClientRect().right<=360,'mobile controls fit')
  frameElement.width=initialWidth
  await waitFor(()=>frame.firstChild.offsetHeight===800,'fit after orientation change')
  const closed=new Promise(resolve=>viewer.addEventListener('close',resolve,{once:true}))
  pointer('down',640,330)
  pointer('move',640,510)
  pointer('up',640,510)
  await closed
  check(sheet.open&&root.contains(frame)&&current(116),'swipe down keeps selection')
  frame.click()
  const dismissed=new Promise(resolve=>viewer.addEventListener('close',resolve,{once:true}))
  pointer('down',5,100,1,frame)
  pointer('up',5,100,1,frame)
  await dismissed
  dispose()
  check(!retained(),'released all pool sources')
  sheet.innerHTML='<div class="gallery"></div>'
  const budgetRoot=sheet.firstChild
  const releaseBudget=mountGallery(budgetRoot,{title:'Budget probe',photos:['200.jpg','201.jpg','202.jpg']})
  try{
   const displayed=()=>budgetRoot.querySelector('.frame img')
   await waitFor(()=>displayed()?.naturalWidth===1024,'full-size budget fixture')
   for(const id of [201,202]){
    budgetRoot.querySelector('[data-photo=next]').click()
    await waitFor(()=>displayed()?.src.endsWith('/'+id+'.jpg')&&displayed().naturalWidth,'full-size photo navigation')
   }
   check(retained()<=2&&!images.some(img=>img.getAttribute('src')?.endsWith('/200.jpg')),'decoded pixel budget evicts the oldest full-size photo')
  }finally{releaseBudget()}
  return 'Gallery cached swap '+cached.toFixed(2)+'ms, pool '+held+' before disposal, '+writes+' redundant zoom writes. '
 }finally{
  window.Image=NativeImage
  dispose()
  sheet.close()
  sheet.remove()
 }
}
async function verify(dark,measure,reduced,fallback){
 if(fallback)Object.defineProperty(Element.prototype,"moveBefore",{value:undefined})
 let lastCheck='starting dashboard'
 const check=(ok,label)=>{
  if(!ok)throw Error(label)
  lastCheck=label
 }
 const watchdog=setTimeout(()=>report('FAIL stalled after '+lastCheck),45000)
 if(reduced)check(matchMedia('(prefers-reduced-motion: reduce)').matches,'reduced motion')
 if(dark)check(matchMedia('(prefers-color-scheme: dark)').matches,'dark theme')
 const doc=new DOMParser().parseFromString('<a href="https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/sports/yamaha/listing/123">Yamaha R3 2018&#10;321cc 25,500km&#10;Asking price $4,900</a>','text/html')
 const [bike]=extractCards(true,doc).cards
 check(bike?.make==='yamaha'&&bike.model==='R3'&&bike.id==='123'&&bike.engine==='321cc'&&bike.km===25500&&bike.price===4900,'motorcycle card')
 check(!extractCards(false,doc).cards.length,'car search ignores motorcycle cards')
 doc.querySelector('a').textContent='Yamaha YZF R3 2020\n34,800 km\n321 cc\nOr near offer\n$4,650'
 const [offer]=extractCards(true,doc).cards
 check(offer.kind==='classifieds'&&offer.price===4650,'near offer classified')
 const details=new DOMParser().parseFromString('<div class="tm-motors-vehicle-attributes__tag--content"><span> LAMS approved </span></div><tm-listing-photos><img data-src="https://trademe.tmcdn.co.nz/photoserver/1024sq/71.jpg"></tm-listing-photos>','text/html')
 const specs=extractVehicle('123',{readyState:'complete',querySelector:details.querySelector.bind(details),querySelectorAll:details.querySelectorAll.bind(details)},new URL(offer.url))
 check(specs?._photos?.[0]==='71.jpg','lazy gallery extraction')
 const status=(html,path,readyState='complete',hostname='www.trademe.co.nz')=>{
  const page=new DOMParser().parseFromString(html,'text/html')
  return listingStatus('123',{readyState,querySelectorAll:page.querySelectorAll.bind(page)},{hostname,pathname:path})
 }
 const listingPath='/a/motors/cars/bmw/i8/listing/123',categoryPath='/a/motors/cars/bmw/i8'
 const gone='<div role="alert">Unable to get listing details. This listing has been withdrawn or has expired.</div>'
 check(status(gone,categoryPath,'interactive')==='closed','withdrawn listing redirect is closed')
 check(status('<h1>BMW i8 for sale</h1>',categoryPath)==='unknown','redirect without a message is not closed')
 check(status('<div role="alert">Unable to get listing details. Please try again.</div>',categoryPath)==='unknown','loading error is not closed')
 check(status(gone,categoryPath,'complete','example.com')==='unknown','message on another site is ignored')
 check(status('<h1>Oops!</h1>',listingPath)==='unknown','error heading before a redirect is not open')
 check(status('<h2>This listing has closed</h2>',listingPath)==='closed','closed listing page is closed')
 check(status('<h1>2017 BMW i8</h1><p>This listing has closed</p>',listingPath)==='open','seller text does not close a listing')
 check(status('<h2>This listing has closed</h2>','/a/motors/cars/bmw/i8/listing/999')==='unknown','another listing is ignored')
 const cdn='https://trademe.tmcdn.co.nz/photoserver/1024sq/'
 const structured=details.createElement('tm-motors-listing-json-ld')
 const data=details.createElement('script')
 data.type='application/ld+json'
 data.textContent=JSON.stringify({image:[cdn+'70.jpg',{contentUrl:cdn+'71.jpg'}]})
 structured.append(data)
 details.body.append(structured)
 details.querySelector('tm-listing-photos').insertAdjacentHTML('beforeend','<div class="photo-gallery__item"><source data-srcset="'+cdn+'72.jpg 1x, '+cdn+'73.jpg 2x"></div>')
 const extract=()=>extractVehicle('123',{readyState:'complete',querySelector:details.querySelector.bind(details),querySelectorAll:details.querySelectorAll.bind(details)},new URL(offer.url))
 check(extract()._photos.join()==='70.jpg,71.jpg,72.jpg,73.jpg','structured and nested sources in order')
 data.textContent=JSON.stringify({image:Array.from({length:110},(_,n)=>cdn+n+'.jpg')})
 check(extract()._photos.length===100,'bounded extraction')
 data.textContent=JSON.stringify({image:cdn+'70.jpg'})
 details.querySelector('tm-listing-photos').remove()
 const motors=details.createElement('tm-gallery-view')
 motors.innerHTML='<tm-gallery-carousel><img alt="Photo 1 of 4" data-src="'+cdn+'70.jpg"><img data-src="'+cdn+'73.jpg"></tm-gallery-carousel>'
 details.body.append(motors)
 check(!extract()._photos,'incomplete carousel does not cache a cover as the full gallery')
 const strip=details.createElement('tm-gallery-thumbnail-slider')
 strip.innerHTML=[70,71,72,73].map(id=>'<img class="tm-gallery-view__thumbnail" src="'+cdn.replace('1024sq','64x64m')+id+'.jpg">').join('')
 motors.append(strip)
 check(extract()._photos.join()==='70.jpg,71.jpg,72.jpg,73.jpg','Motors thumbnail order precedes wrapped slides')
 check(specs?.['LAMS approved']==='Yes','standalone LAMS badge')
 const approval=details.querySelector('.tm-motors-vehicle-attributes__tag--content')
 approval.textContent='Not LAMS approved'
 check(extract()['LAMS approved']==='No','explicit negative LAMS badge')
 approval.innerHTML='<span class="tm-motors-vehicle-attributes__attribute-name">Style:</span>Sports'
 check(extract()['LAMS approved']===null,'missing LAMS badge clears stale approval')
 const fetchDashboard=window.fetch
 await refresh()
 window.fetch=async()=>{throw new TypeError('Failed to fetch')}
 config=null
 await refresh().catch(error)
 check($('#notice [data-act="retry"]')&&$('#health').textContent==='Disconnected','startup error')
 window.fetch=fetchDashboard
 $('#notice button').click()
 await refresh()
 check(!$('#notice').textContent&&$('tbody'),'retry')
 for(const [message,cleared] of [['Request timed out',true],['Failed to fetch',true],['Request timed out. It may have completed.',false],['Invalid search',false]]){
  error(Error(message))
  await receive({busy:false,last:runs[0]?.id||0,inventory},true)
  check(!$('#notice').textContent===cleared,'recovery notice: '+message)
 }
 $('#notice').textContent=''
 // Successful and failed requests must release their deadline immediately.
 const schedule=window.setTimeout,cancel=window.clearTimeout,deadlines=new Set()
 window.setTimeout=(fn,ms,...args)=>{
  const handle=schedule(fn,ms,...args)
  if(ms===15000||ms===30000)deadlines.add(handle)
  return handle
 }
 window.clearTimeout=handle=>{deadlines.delete(handle);cancel(handle)}
 try{
  await api('dashboard')
  check(!deadlines.size,'completed request released deadline')
  window.fetch=async()=>{throw new TypeError('Failed to fetch')}
  await api('deals',{start:0}).catch(()=>{})
  check(!deadlines.size,'failed request released deadline')
 }finally{
  window.fetch=fetchDashboard
  window.setTimeout=schedule
  window.clearTimeout=cancel
 }
 const ids=()=>Array.from($('tbody').rows,tr=>Number(tr.dataset.id))
 const settle=()=>new Promise(resolve=>requestAnimationFrame(()=>setTimeout(resolve,0)))
 const change=(selector,value)=>{
  const el=$(selector)
  el.value=value
  el.dispatchEvent(new Event(el.type==='search'?'input':'change'))
 }
 const close=async()=>{
  const closed=new Promise(resolve=>dialog.addEventListener('close',resolve,{once:true}))
  dialog.close()
  await closed
  await settled()
 }
 const visit=async(go,test,label)=>{
  go()
  for(let i=0;i<120&&!test();i++)await settle()
  await document.activeViewTransition?.finished
  await settled()
  check(test(),label)
 }
 check(dialog.closedBy==='any'&&typeof dialog.requestClose==='function','native dialog dismissal')
 check(size===10&&!saved.size&&ids().length===10,'invalid preferences')
 check($('.cost b').textContent==='$10,000'&&$('tbody .cost').textContent.includes('Median $10,060')&&$('tbody .name').textContent.includes('120 priced'),'inline price evidence')
 check(!comparison({inScope:true,price:10,delta:null}).includes('below'),'missing reference')
 const evidence=review({title:'Car',price:50,median:100,discount:50,comparisons:4,filter:'A, B',comparisonRule:'A',channels:['email']})
 check(evidence.includes('4 other vehicles')&&evidence.includes('$50 below')&&evidence.includes('A, B'),'rule evidence')
 let releaseRows,blockRows
 const blocked=new Promise(resolve=>blockRows=resolve)
 window.fetch=async(url,options)=>{
  if(url.startsWith('/api/dashboard'))return Response.json({runs:[{id:1,job:'scraper',result:'done',started:'2025-04-01'}]})
  if(url==='/api/browse')await new Promise(resolve=>{releaseRows=resolve;blockRows()})
  return fetchDashboard(url,options)
 }
 const pendingRows=refresh()
 await blocked
 check($('tbody tr')&&!$('#subtitle').textContent.includes('Last checked'),'hold completed run marker')
 follow=1
 await progress()
 check(!$('#job').textContent.includes('complete'),'hold completion notification')
 releaseRows()
 await pendingRows
 check($('#subtitle').textContent.includes('Last checked'),'publish completed run marker')
 check($('#job').textContent.includes('complete'),'publish completion notification')
 dismissToast()
 {
  // Rows saved by a running search appear without a page reload.
  let health={busy:true,last:2,inventory:7,progress:'bmw i8',done:1,total:4},browses=0
  let price
  window.fetch=async(url,options)=>{
   if(url.startsWith('/api/dashboard'))return Response.json({inventory:7,runs:[{id:2,job:'scraper',result:'running',started:'2025-04-01'}],settings:config,channels,revision:'1'})
   if(url==='/api/health')return Response.json(health)
   const response=await fetchDashboard(url,options)
   if(url!=='/api/browse')return response
   browses++
   const data=await response.json()
   const first=data.rows.find(c=>c.listing_id==='1')
   if(price&&first)Object.assign(first,{price,revision:'saved'})
   return Response.json(data)
  }
  await refresh()
  browses=0
  await receive(health,true)
  check(browses===0,'unchanged inventory keeps rows')
  const bar=$('#job progress')
  check(!bar.hidden&&bar.max===4&&bar.value===1,'search progress')
  price=9999
  health.inventory=8
  dialog.showModal()
  await receive(health,true)
  check(browses===0,'postpone rows under a dialog')
  dialog.close()
  $('#results [data-act="save:1"]').focus()
  const kept=$('#results tr[data-id="2"]')
  await receive(health,true)
  check(browses===1&&$('#results tr[data-id="1"] .cost b').textContent==='$9,999','show rows saved mid-search')
  check($('#results tr[data-id="2"]')===kept,'keep unchanged rows')
  check(document.activeElement===$('#results [data-act="save:1"]'),'keep focus on a replaced row')
  await receive(health,true)
  check(browses===1,'refresh once per save')
  window.fetch=async(url,options)=>url.startsWith('/api/dashboard')
   ?Response.json({runs:[{id:2,job:'scraper',result:'Incomplete: 4 listings seen',started:'2025-04-01'}]}):fetchDashboard(url,options)
  await refresh()
  check($('#job').textContent.includes('Check incomplete')&&$('#subtitle').textContent.includes('Last check incomplete'),'incomplete search')
  dismissToast()
   window.fetch=fetchDashboard
  await refresh()
 }
 let releaseOlder
 window.fetch=()=>new Promise(resolve=>releaseOlder=resolve)
 const older=loadDeals()
 window.fetch=fetchDashboard
 await loadDeals()
 releaseOlder(Response.json({total:1,items:[],channels:[]}))
 check(await older===undefined,'superseded review page')
 await refresh()
 check(money(10500)==='$10,500'&&money(0)==='—','prices')
 check(date('2025-01-01')===new Date('2025-01-01').toLocaleString('en-NZ',dateOptions),'date')
 check(numericOrder.compare('2','10')<0,'numeric order')
 const originalStorage=localStorage
 const values=new Map()
 Object.defineProperty(window,'localStorage',{value:{
  getItem:key=>values.get(key),setItem:(key,value)=>values.set(key,value)
 }})
 persist('rowCount',50)
 persist('motorwatch.saved',['123'])
 check(preference('rowCount')===50&&preference('motorwatch.saved')[0]==='123','storage round trip')
 Object.defineProperty(window,'localStorage',{value:originalStorage})
 let finishPreview
 const delayed=new Promise(resolve=>finishPreview=resolve)
 window.fetch=(url,options)=>{
  if(url!=='/api/deals')return fetchDashboard(url,options)
  const args=JSON.parse(options.body)
  if(args.visible)return Response.json({total:1,matches:['1'],revision:'late'})
  check(args.summary,'listings request only the alert summary')
  return delayed
 }
 const waiting=refresh()
 await settle()
 check($('tbody')&&$('#summary article'),'listings visible during pending preview')
 finishPreview(Response.json({total:1,items:[],channels:[],revision:'late'}))
 await waiting
 check($('tbody tr .match'),'late alert badge')
 // A listing can change between the two independent worker snapshots.
 const openerBadge=$('tbody tr .match')
 const luminance=color=>{
  const rgb=color.match(/[\d.]+/g).slice(0,3).map(n=>Number(n)/255)
  const [r,g,b]=rgb.map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4)
  return .2126*r+.7152*g+.0722*b
 }
 const style=getComputedStyle(openerBadge)
 const tones=[luminance(style.color),luminance(style.backgroundColor)].sort((a,b)=>a-b)
 check((tones[1]+.05)/(tones[0]+.05)>=4.5,'alert badge contrast')
 check(openerBadge.getBoundingClientRect().height>=24,'alert badge hit area')
 let completeVehicle,vehicleSignal,alertSignal
 window.fetch=(url,options)=>{
  if(url==='/api/vehicle'){
   vehicleSignal=options.signal
   return new Promise(resolve=>{completeVehicle=resolve})
  }
  if(url==='/api/deals'){
   alertSignal=options.signal
   return new Promise((resolve,reject)=>alertSignal.addEventListener('abort',()=>reject(alertSignal.reason),{once:true}))
  }
  return fetchDashboard(url,options)
 }
 openerBadge.click()
 check(dialog.open&&dialog.textContent.includes('Loading vehicle details'),'immediate detail shell')
 const cancelled=new Promise(resolve=>dialog.addEventListener('close',resolve,{once:true}))
 dialog.requestClose()
 await cancelled
 await settled()
 check(vehicleSignal.aborted&&alertSignal.aborted,'closing detail cancels both requests')
 completeVehicle(Response.json({title:'Cancelled',related:[]}))
 await settle()
 check(!dialog.open&&!dialog.textContent.includes('Cancelled'),'late response cannot reopen detail')
 for(const inventory of ['old','current']){
  let finishEvidence
  const evidence=new Promise(resolve=>{finishEvidence=resolve})
  window.fetch=async(url,options)=>{
   if(url==='/api/deals'){
    check(JSON.parse(options.body).listing_id==='1','badge targets exact listing')
    return evidence
   }
   const response=await fetchDashboard(url,options)
   return url==='/api/vehicle'?Response.json({...await response.json(),inventory:'current',photo:'7.jpg',photos:['7.jpg','8.jpg','invalid']}):response
  }
  openerBadge.focus()
  openerBadge.click()
  for(let i=0;i<30&&!$('.detail-evidence');i++)await settle()
  check(dialog.open&&$('.detail-evidence')&&$('.alert-evidence [role=status]'),'vehicle details appear during pending alert evidence')
  for(let i=0;i<30&&!$('dialog img.hero');i++)await settle()
  const hero=$('dialog img.hero')
  check(hero&&new URL(hero.src).origin===location.origin,'isolated photo fixture')
  if(inventory==='old')check(!hero.complete,'comparison available before slow photo')
  else {
   await hero.decode()
   const gallery=$('dialog .gallery')
   check(!$('.viewer'),'lazy viewer')
   check(gallery.querySelector('span').textContent==='1 of 2','unique gallery')
   gallery.querySelector('[data-photo=next]').click()
   check(hero.isConnected,'previous photo retained until decode')
   gallery.querySelector('.frame').click()
   const viewer=$('.viewer')
   check(viewer.querySelector('img')===hero,'reuse visible photo')
   for(let i=0;i<100&&viewer.querySelector('img')===hero;i++)await new Promise(r=>setTimeout(r,10))
   check(viewer.open&&viewer.querySelector('img').src.endsWith('8.jpg'),'expanded photo')
   if(reduced)check(!viewer.querySelector('img').getAnimations().length,'reduced gallery motion')
   viewer.querySelector('[data-photo=plus]').click()
   await new Promise(requestAnimationFrame)
   check(viewer.querySelector('[data-photo=reset]').textContent==='150%','zoom')
   viewer.querySelector('[data-photo=next]').click()
   check(viewer.querySelector('span').textContent==='1 of 2','gallery wraps')
   viewer.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowLeft',bubbles:true}))
   check(viewer.querySelector('span').textContent==='2 of 2','keyboard previous')
   const frame=viewer.querySelector('.frame')
   frame.dispatchEvent(new WheelEvent('wheel',{deltaY:-100,cancelable:true}))
   await new Promise(requestAnimationFrame)
   check(viewer.querySelector('[data-photo=reset]').textContent==='122%','wheel zoom from reset')
   const returned=new Promise(resolve=>viewer.addEventListener('close',resolve,{once:true}))
   viewer.requestClose()
   await returned
   check(dialog.open&&document.activeElement===gallery.querySelector('.frame'),'return to preview')
  }
  finishEvidence(Response.json({inventory,item:{listing_id:'1',price:10000,median:12500,comparisons:9,discount:20,comparisonRule:'Daily'}}))
  await settle()
  check(Boolean($('.alert-evidence .saving'))===(inventory==='current'),'only show current alert evidence')
  if(inventory==='old')check($('.alert-evidence [data-act=retry]'),'stale alert recovery')
  else check($('.alert-evidence').textContent.includes('9 other vehicles'),'alert excludes listing')
  const closed=new Promise(resolve=>dialog.addEventListener('close',resolve,{once:true}))
  dialog.requestClose()
  await closed
  await settled()
  check(document.activeElement===openerBadge,'badge focus restored')
 }
 const galleryMetrics=await galleryProbe(check)
 // A membership request may finish after pagination or a new generation.
 const pending={total:101,items:[],channels:[],revision:'a'}
 deals=pending
 let obsolete,badgeRequests=0
 window.fetch=(url,options)=>{
  if(url!=='/api/deals')return fetchDashboard(url,options)
  const {visible}=JSON.parse(options.body)
  badgeRequests++
  check(visible.length===10,'visible badge bound')
  if(!obsolete)return new Promise(resolve=>{obsolete=resolve})
  return Response.json({matches:['2'],revision:'a2',total:101})
 }
 const oldBadges=Promise.all([applyBadges(),applyBadges()])
 check(badgeRequests===1,'coalesce pending badge lookups')
 deals={...pending,revision:'a2'}
 await applyBadges()
 obsolete(Response.json({matches:['1'],revision:'a',total:101}))
 await oldBadges
 check(!$('.match')?.closest('tr')?.matches('[data-id="1"]')&&$('tr[data-id="2"] .match'),'discard stale badges')
 window.fetch=(url,options)=>url==='/api/deals'?
  Response.json(JSON.parse(options.body).visible?{revision:'b',matches:[],total:0}:{revision:'b',total:0,channels:[],items:[]}):
  fetchDashboard(url,options)
 deals={...pending,revision:'a3'}
 await applyBadges()
 check(!$('.match')&&deals.total===0,'badge generation change')
 let expiryCalls=0
 window.fetch=(url,options)=>{
  if(url!=='/api/deals')return fetchDashboard(url,options)
  if(JSON.parse(options.body).visible)return Response.json({revision:'timed',matches:['1'],total:1})
  expiryCalls++
  return Response.json(expiryCalls===1?{revision:'timed',total:1,channels:[],items:[],expires:Date.now()/1000+.3}:
   {revision:'expired',total:0,channels:[],items:[]})
 }
 await loadDeals()
 await applyBadges()
 check($('tr[data-id="1"] .match'),'badge before expiry')
 for(let i=0;i<50&&expiryCalls<2;i++)await new Promise(resolve=>setTimeout(resolve,25))
 check(expiryCalls===2&&!$('.match')&&deals.total===0,'expire badges without a navigation')
 window.fetch=fetchDashboard
 const chart=$('#summary article')
 await refresh()
 check(chart===$('#summary article')&&!$('tbody tr .match'),'reuse market and remove obsolete badge')
 const track=chart.querySelector('.track'),peek=$('#market-peek')
 const keyPoint=key=>track.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true}))
 keyPoint('End')
 await settle()
 check(!peek.hidden&&peek.querySelector('strong').textContent==='Car 120','market keyboard preview')
 const dock=()=>JSON.stringify([...peek.querySelectorAll('button')].map(b=>b.getBoundingClientRect().toJSON()))
 const keyboardDock=dock()
 keyPoint('ArrowLeft')
 await settle()
 check(peek.querySelector('strong').textContent==='Car 119','market previous listing')
 check(dock()===keyboardDock,'fixed keyboard navigation controls')
 const marketList=$('#summary'),fillers=[300,3000].map(width=>{
  const filler=document.createElement('div')
  filler.style.flex='0 0 '+width+'px'
  return filler
 })
 marketList.prepend(fillers[0])
 marketList.append(fillers[1])
 marketList.style.scrollSnapType='none'
 const scrollList=async left=>{
  marketList.scrollLeft=left
  await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
 }
 keyPoint('Escape')
 track.focus()
 keyPoint('End')
 await settle()
 const gap=()=>Math.round(track.getBoundingClientRect().left-peek.getBoundingClientRect().left)
 const attached=gap()
 await scrollList(8)
 check(!peek.hidden&&gap()===attached,'preview follows a focused chart')
 await scrollList(1000)
 check(peek.hidden,'preview closes when its chart scrolls away')
 await scrollList(0)
 track.blur()
 keyPoint('End')
 await settle()
 check(!peek.hidden,'preview reopens')
 await scrollList(8)
 check(peek.hidden,'preview closes when an unfocused chart moves')
 await scrollList(0)
 for(const filler of fillers)filler.remove()
 marketList.style.scrollSnapType=''
 keyPoint('Escape')
 check(peek.hidden,'market escape')
 const bounds=track.getBoundingClientRect()
 track.dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse',clientX:bounds.left}))
 await new Promise(resolve=>setTimeout(resolve,85))
 check(peek.querySelector('strong').textContent==='Car 1'&&!peek.hidden,'hover market minimum')
 const docked=dock()
 const requests=window.pointFetches
 for(const index of [119,0,60,118,5,119,0]){
  track.dispatchEvent(new PointerEvent('pointermove',{pointerType:'mouse',clientX:bounds.left+bounds.width*index/119}))
  await settle()
  check(dock()===docked,'stable during sweep')
  check(peek.querySelector('strong').textContent==='Car '+(index+1),'scrub preview '+index)
 }
 for(let i=0;i<250;i++){
  track.dispatchEvent(new PointerEvent('pointermove',{pointerType:'mouse',clientX:i%2?bounds.right:bounds.left}))
 }
 await settle()
 check(peek.querySelector('strong').textContent==='Car 120','last pointer sample wins in a burst')
 keyPoint('Home')
 const control=peek.querySelector('[aria-label="Next listing"]')
 for(let i=0;i<40;i++)control.click()
 check(peek.querySelector('strong').textContent==='Car 41','rapid next actions')
 check(window.pointFetches===requests,'cached chart scrubbing')
 check(dock()===docked,'fixed market navigation controls')
 document.body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}))
 check(peek.hidden,'dismiss market outside')
 const first=$('tbody tr'),head=$('thead tr'),pager=$('#size')
 const menu=$("nav a")
 menu.focus()
 let churn=0
 const observer=new MutationObserver(records=>{churn+=records.length})
 for(const el of document.querySelectorAll('nav,#actions,tbody'))observer.observe(el,{childList:true,subtree:true})
 await refresh()
 observer.disconnect()
 check(!churn,'unchanged refresh mutated '+churn+' nodes')
 check(menu===$("nav a")&&document.activeElement===menu,'keep focus on unchanged navigation')
 check(first===$('tbody tr'),'reuse rows after refresh')
 change('.search input','car')
 await settle()
 check(first===$('tbody tr')&&head===$('thead tr')&&pager===$('#size'),'stable nodes')
 change('.search input','Car 12')
 await settle()
 check(ids().join()==='12,120','search')
 const sortedTitle=$('tbody tr:last-child .title')
 sortedTitle.focus()
 change('#sort','price:-1')
 await settle()
 check($('tbody tr:first-child .title')===sortedTitle,'sort reuses listing')
 if(Element.prototype.moveBefore)check(document.activeElement===sortedTitle,'atomic sort keeps focus')
 change('#sort','price:1')
 await settle()
 change('.search input','missing')
 await settle()
 check(!$('#size')&&$('#results .empty'),'empty')
 change('.search input','')
 await settle()
 for(const n of [20,50,100,10]){
  change('#size',n)
  await settle()
  check(ids().length===n&&document.activeElement===$('#size'),'page size '+n)
 }
 check($('#notice').textContent.includes('storage'),'blocked storage')
 change('#sort','price:-1')
 await settle()
 check(ids()[0]===120,'descending')
 $('[data-act="sort:price"]').click()
 await settle()
 check(ids()[0]===1&&$('th.cost').ariaSort==='ascending','ascending')
 change('#statusFilter','Expired')
 await settle()
 check(ids().join()==='121','expired')
 change('#statusFilter','Active')
 await settle()
 for(const button of document.querySelectorAll('tbody .bookmark button'))button.click()
 await settle()
 $('[data-act="page:1"]').click()
 await settle()
 $('tbody .bookmark button').click()
 await settle()
 await visit(()=>$('.tabs [data-section=saved]').click(),()=>location.search.includes('tab=saved')&&$('tbody').rows.length===10&&ids()[0]===1,'saved tab')
 check(saved.size===11&&ids().length===10,'saved')
 $('[data-act="page:1"]').click()
 await settle()
 $('tbody .bookmark button').click()
 await settle()
 check(ids().join()==='1,2,3,4,5,6,7,8,9,10','last page removal')
 const retained=$('tbody').rows[1]
 $('tbody .bookmark button').click()
 await settle()
 check($('tbody tr')===retained&&ids().length===9,'saved row reuse')
 check(document.activeElement===$('tbody .bookmark button'),'focus after removal')
 const opener=$('.title')
 opener.focus()
 opener.click()
 await settle()
 check(document.activeElement===$('#dialog-title')&&$('dialog time'),'vehicle focus and time')
 check($('.detail-evidence').textContent.includes('including this vehicle'),'model and rule distinction')
 $('dialog [data-act^="save:"]').click()
 await settle()
 await close()
 check(document.activeElement===$('.title'),'focus after dialog removal')
 await visit(()=>$('.tabs [data-section=all]').click(),()=>!location.search.includes('saved'),'all tab')
 await settle()
 check($('tbody time').dateTime==='2025-01-01T00:00:00.000Z','machine-readable date')
 // Browser history should restore the listing state captured when leaving it.
 // Browser history should restore the listing state captured when leaving it.
 change('.search input','car 1')
 await settle()
 $('.search input').focus({preventScroll:true})
 const returnTop=Math.min(180,document.documentElement.scrollHeight-innerHeight)
 window.scrollTo(0,returnTop)
 await visit(()=>$('nav a[href="/watches"]').click(),()=>view==='watches','leave the list')
 await visit(()=>history.back(),()=>view==='listings'&&$('.search input')?.value==='car 1'&&document.activeElement===$('.search input'),'history restores search and focus')
 check(Math.abs(scrollY-returnTop)<2,'history restores listing scroll')
 change('.search input','')
 await settle()
 window.scrollTo(0,0)
 document.activeElement?.blur?.()
 const metrics=measure?await benchmark():''
 const summary=$('#summary')
 const original=summary.innerHTML
 summary.innerHTML=original.repeat(30)
 check(getComputedStyle(summary.firstElementChild).contentVisibility==='visible','first market eager')
 if(CSS.supports('content-visibility:auto'))check(getComputedStyle(summary.lastElementChild).contentVisibility==='auto','offscreen market containment')
 check(summary.offsetHeight<260,'markets stay in one row')
 summary.scrollTo({left:summary.scrollWidth,behavior:'instant'})
 await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
 check(summary.lastElementChild.getBoundingClientRect().left<summary.getBoundingClientRect().right,'last market reachable')
 summary.innerHTML=original
 const resize=async width=>{
  frameElement.width=width
  await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
  check(innerWidth===width,'frame width '+width)
 }
 const shown=selector=>getComputedStyle($(selector)).display!=='none'
 // 640 CSS pixels also exercises the reflow width of a 1280px window at 200%.
 for(const width of [320,390,480,640,809,810,1280]){
  await resize(width)
  await document.fonts.ready
  const mobile=width<=809
  const nav=$('#navigation')
  if(mobile){
   check(nav.popover==='auto'&&!shown('nav'),'collapsed navigation '+width)
   $('#menu').click()
   check(nav.matches(':popover-open')&&shown('nav'),'popover '+width)
   if(fallback)check(nav.style.getPropertyValue('--menu-top'),'position fallback')
   const box=nav.getBoundingClientRect(),bar=$('aside').getBoundingClientRect()
   check(Math.abs(box.top-bar.bottom-5)<1&&Math.abs(box.width-bar.width+2)<1,'popover position '+width+' '+JSON.stringify(box))
   $('#menu').click()
   check(!shown('nav'),'native toggle')
   if(width===809)$('#menu').click()
  }else check(nav.popover===null&&shown('nav')&&!shown('#menu'),'desktop navigation '+width)
  check(shown('thead')&&document.querySelectorAll('th[scope=col]').length===6,'headers')
  check(shown('thead button')!==mobile&&shown('.mobile-heading')===mobile&&shown('.mobile-sort')===mobile,'sorting '+width)
  check(document.documentElement.scrollWidth<=width,'listing overflow '+width)
  const filter=$('[data-act="filter"]')
  filter.focus()
  filter.click()
  await settle()
  check(document.activeElement===$('dialog select[name=model]'),'filter focus')
  check($('fieldset.price-range input')&&dialog.scrollWidth<=dialog.clientWidth,'price controls '+width)
  const columns=getComputedStyle($('dialog .grid')).gridTemplateColumns.split(' ').length
  check(columns===(width<=480?1:2),'filter columns '+width)
  if(width===320){
   const slider=$('#floor')
   const initial=slider.value
   slider.value=slider.step
   await close()
   filter.click()
   await settle()
   check($('#floor')===slider&&slider.value===initial,'reuse filters without unsaved edits')
  }
  await close()
  check(document.activeElement===filter,'filter return focus')
 }
 const initialTree=$('#summary'),preSwitchFetch=window.fetch
 let sentScope
 window.fetch=async(url,opts)=>{
  if(url!=='/api/browse')return preSwitchFetch(url,opts)
  sentScope=JSON.parse(opts.body).scope
  const body=await (await preSwitchFetch(url,opts)).json()
  body.vehicle_counts={car:120,motorcycle:1}
  if(sentScope.vehicle_type==='motorcycle')Object.assign(body.rows[0],{vehicle_type:'motorcycle',style:'Sports',lams:'yes',engine_cc:321,engine_hours:0,revision:'bike'})
  return Response.json(body)
 }
 $('.vehicle-types [data-type=motorcycle]').click()
 await settle()
 check(sentScope.vehicle_type==='motorcycle'&&$('#summary')!==initialTree,'bike market switch')
 check($('tbody .name').textContent.includes('321 cc · Sports · LAMS approved · 0 h'),'bike information')
 check($('.vehicle-types [data-type=motorcycle] span').textContent==='1','vehicle count')
 await listingFilters()
 const bikeModels=$('dialog select[name=model]')
 check(bikeModels.querySelector('[value="BMW I8"]').disabled&&!bikeModels.querySelector('[value="YAMAHA R3"]').disabled,'motorcycle models only')
 check(!$('dialog .bike-specs').disabled&&$('dialog .car-specs').disabled,'bike filters only')
 $('dialog [name=lams]').value='unknown'
 $('dialog [name=engine_hours_min]').value='0'
 $('dialog form').requestSubmit()
 await settle()
 check(sentScope.lams==='unknown'&&sentScope.engine_hours_min===0,'LAMS unknown and zero engine hours')
 // Filters show as chips, live in the address and can be removed one by one.
 const chip=text=>[...document.querySelectorAll('#chips [data-chip]')].find(el=>el.textContent.includes(text))
 check(chip('LAMS unknown')&&chip('From 0 hours')&&chip('Clear all'),'filter chips')
 check(new URLSearchParams(location.search).get('type')==='motorcycle'&&location.search.includes('lams=unknown')&&location.search.includes('engine_hours_min=0'),'filters in the address')
 chip('LAMS unknown').click()
 await settle()
 check(!sentScope.lams&&sentScope.engine_hours_min===0&&!chip('LAMS unknown'),'remove one filter')
 await visit(()=>history.back(),()=>chip('LAMS unknown')&&sentScope.lams==='unknown','Back restores a removed filter')
 chip('LAMS unknown').click()
 await settle()
 chip('From 0 hours').click()
 await settle()
 $('.vehicle-types [data-type=""]').click()
 await settle()
 check(!sentScope.lams&&$('#summary')===initialTree,'return to cached all vehicles chart')
 window.fetch=preSwitchFetch
 // A market card narrows the list to its model.
 $('#summary h2 button').click()
 await settle()
 check(location.search.includes('model=TEST+MODEL')&&chip('Test Model'),'market opens its model')
 chip('Test Model').click()
 await settle()
 check(!location.search.includes('model='),'model chip clears')

 // Deals are a tab of the same page.
 const deal={listing_id:'1',title:'Car 1',price:10000,median:12500,discount:20,comparisons:9,filter:'Test alert',comparisonRule:'Test alert',channels:[],sent:false,kilometres:5000,location:'Nelson'}
 fixtures.deals={total:1,waiting:0,items:[deal],channels:[],revision:'d',start:0,watches:{'Test alert':1}}
 await visit(()=>$('.tabs [data-section=deals]').click(),()=>$('#deals .deal'),'deals tab')
 check(location.search==='?tab=deals'&&!shown('#listing-panel')&&shown('#deals')&&$('#deals .deal').textContent.includes('9 other vehicles')&&$('#deals .deal').textContent.includes('Nelson'),'deal evidence')
 check($('.tabs [data-section=deals] b').textContent==='1','deal count')
 for(const width of [320,390,1280]){
  await resize(width)
  check(document.documentElement.scrollWidth<=width,'deals overflow '+width)
 }
 await visit(()=>$('#deals .title').click(),()=>dialog.open&&location.search.includes('vehicle=1'),'a vehicle has an address')
 check(dialog.offsetWidth>900,'wide vehicle view')
 await visit(()=>history.back(),()=>!dialog.open&&location.search==='?tab=deals','Back closes the vehicle')
 await visit(()=>$('.tabs [data-section=all]').click(),()=>shown('#listing-panel')&&$('tbody tr'),'back to all vehicles')
 fixtures.deals={total:0,waiting:0,items:[],channels:[],watches:{}}
 // Updates arrive as events. Losing the stream says so, and it recovers.
 for(let i=0;i<40&&!window.events;i++)await settle()
 check(window.events,'open the event stream')
 window.events.onerror()
 check($('#health').textContent==='Disconnected','lost connection')
 window.events.onmessage({data:JSON.stringify({busy:false,last:0,inventory})})
 for(let i=0;i<40&&$('#health').textContent!=='Server online';i++)await settle()
 check($('#health').textContent==='Server online','connection recovers')
 {
  // Desktop alerts skip what was there when they were turned on, and never repeat.
  const live=await import('/ui/live.js'),shownNotices=[],store=new Map(),blockedStorage=localStorage
  const NativeNotification=window.Notification
  Object.defineProperty(window,'localStorage',{configurable:true,writable:true,value:{getItem:k=>store.get(k)??null,setItem:(k,v)=>store.set(k,v),removeItem:k=>store.delete(k)}})
  window.Notification=class{
   static permission='default'
   static async requestPermission(){return this.permission='granted'}
   constructor(title,options){shownNotices.push(title+' '+options.body)}
   close(){}
  }
  const match=(id,price)=>({listing_id:id,title:'Match '+id,price,filter:'Test alert'})
  fixtures.deals.items=[match('1',900)]
  await live.setDesktopAlerts(true)
  await live.announce()
  check(!shownNotices.length,'existing matches stay quiet')
  fixtures.deals.items=[match('1',900),match('2',800)]
  await live.announce()
  await live.announce()
  check(shownNotices.length===1&&shownNotices[0].includes('Match 2')&&shownNotices[0].includes('$800'),'announce a new match once')
  fixtures.deals.items=[match('1',700),match('2',800)]
  await live.announce()
  check(shownNotices.length===2&&shownNotices[1].includes('$700'),'announce a lower price')
  await live.setDesktopAlerts(false)
  fixtures.deals.items=[match('3',1)]
  await live.announce()
  check(shownNotices.length===2,'desktop alerts off')
  fixtures.deals.items=[]
  window.Notification=NativeNotification
  Object.defineProperty(window,'localStorage',{configurable:true,writable:true,value:blockedStorage})
 }
 // Every page has its own address, and moving between them keeps one document.
 await resize(390)
 $('#menu').click()
 const nativeTransition=document.startViewTransition?.bind(document)
 let transition
 if(nativeTransition)document.startViewTransition=update=>transition=nativeTransition(update)
 await visit(()=>$('nav a[href="/watches"]').click(),()=>view==='watches','watches page')
 if(nativeTransition&&matchMedia('(prefers-reduced-motion:no-preference)').matches){
  check(transition,'route transition started')
  await transition.finished
 }else check(!transition,'instant navigation')
 check(location.pathname==='/watches'&&!shown('nav')&&document.activeElement===$('h1'),'route dismissal')
 document.startViewTransition=undefined
 for(const width of [390,1280]){
  await resize(width)
  check(document.documentElement.scrollWidth<=width,'watches overflow '+width)
 }
 const card=name=>[...document.querySelectorAll('.watch')].find(el=>el.querySelector('h2').textContent===name)
 check(card('Test alert').textContent.includes('Mazda MX-5')&&card('Test alert').textContent.includes('120'),'watch card shows its vehicle and last count')
 check(card('Test alert').textContent.includes('Next check'),'watch card shows its next check')
 check(card('Daily').querySelector('.problem').textContent.includes('Trade Me stopped'),'watch card shows a problem')
 check(!card('Daily').querySelector('[data-act^="pause:"]')&&card('Daily').textContent.includes('only when you ask'),'manual watch cannot pause')

 // The schedule follows Auckland clocks, including the hour that is skipped.
 const at=text=>Temporal.ZonedDateTime.from(text+'[Pacific/Auckland]')
 const next=(w,now)=>nextCheck(w,at(now))?.toPlainDateTime().toString()
 check(next({interval:1440,hour:18,minute:0},'2026-06-01T17:59')==='2026-06-01T18:00:00','daily check today')
 check(next({interval:1440,hour:18,minute:0},'2026-06-01T18:00')==='2026-06-02T18:00:00','daily check tomorrow')
 check(next({interval:240},'2026-06-01T23:10')==='2026-06-02T00:00:00','interval restarts at midnight')
 check(next({interval:60},'2026-09-27T01:30')==='2026-09-27T03:00:00','clocks going forward')
 check(nextCheck({interval:60,paused:true})===null&&nextCheck({interval:0})===null,'paused and manual watches have no next check')

 // A Trade Me address fills in the fields it corresponds to.
 const link=readLink('https://www.trademe.co.nz/a/motors/cars/mazda/mx-5/search?year_min=1998&price_max=15000&odometer_max=150000&body_style=convertible&user_region=2')
 check(JSON.stringify(link)==='{"filter":{"options":{"body_style":["convertible"]},"vehicle_type":"car","make":"mazda","model":"mx-5","year_min":1998,"max_kms":150000,"region_id":2},"alert":{"max_price":15000}}','read car link')
 const bikeLink=readLink('https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/sports/yamaha/search?search_string=R3').filter
 check(bikeLink.category==='sports'&&bikeLink.make==='yamaha'&&bikeLink.model==='R3','read motorcycle link')
 check(!readLink('https://www.trademe.co.nz/a/marketplace/books')&&!readLink('https://example.com/a/motors/cars/mazda')&&!readLink('mazda'),'refuse other links')

 const writes=[],checks=[],started=[]
 let problems=['Trade Me has no mazda model called “mx5”. Try “mx-5”.'],reject=false,previewed
 const sampleLink='https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/sports/yamaha/search?search_string=R3'
 window.fetch=async(url,options)=>{
  const body=options?.body&&JSON.parse(options.body)
  if(url==='/api/search-preview'){previewed=body;return Response.json({urls:[sampleLink]})}
  if(url==='/api/search-check'){checks.push(body);return Response.json(problems.length?{problems}:{problems,found:8})}
  if(url==='/api/watch-vehicles')return Response.json({only:0})
  if(url==='/api/scraper'){started.push(body);return Response.json({id:0})}
  if(url==='/api/settings'&&body){
   writes.push(body)
   if(reject)return Response.json({error:'Settings changed elsewhere'},{status:409})
   const watches=[...config.watches],index=watches.findIndex(w=>w.id===body.previous?.id)
   if(body.value===null)watches.splice(index,1)
   else if(index<0)watches.push({...body.value,id:'new'})
   else watches[index]=body.value
   return Response.json(fixtures.settings={...config,watches})
  }
  return fetchDashboard(url,options)
 }
 const firstWatch=structuredClone(config.watches[0])
 $('[data-act="pause:a"]').click()
 for(let i=0;i<40&&!card('Test alert')?.classList.contains('paused');i++)await settle()
 check(writes[0].key==='watch'&&!writes[0].previous.paused&&writes[0].value.paused&&card('Test alert').textContent.includes('Paused'),'pause from the card')
 $('[data-act="pause:a"]').click()
 for(let i=0;i<40&&card('Test alert')?.classList.contains('paused');i++)await settle()
 check(!writes[1].value.paused,'resume from the card')
 await refresh()

 const form=()=>$('#watch-form')
 const input=(name,value)=>{
  const el=form().elements[name]
  el.value=value
  el.dispatchEvent(new Event('input',{bubbles:true}))
  el.dispatchEvent(new Event('change',{bubbles:true}))
 }
 const saveWatch=async done=>{
  form().requestSubmit()
  for(let i=0;i<120&&!done();i++)await settle()
 }
 await visit(()=>card('Test alert').querySelector('a[href="/watches/a"]').click(),()=>view==='editor'&&form(),'watch editor')
 check($('h1').textContent==='Test alert'&&form().elements.model.value==='mx-5'&&form().elements.max_price.value==='20000','editor shows the saved watch')
 for(const width of [320,390,1280]){
  await resize(width)
  check(document.documentElement.scrollWidth<=width,'editor overflow '+width)
 }
 form().querySelector('[name=mode][value=all]').click()
 check($('.tuning').matches(':disabled')&&!new FormData(form()).has('km_window')&&!$('#where').hidden,'every listing ignores comparisons')
 form().querySelector('[name=mode][value=off]').click()
 check($('#where').hidden&&!new FormData(form()).has('days_back'),'no alerts hides channels')
 form().querySelector('[name=mode][value=deals]').click()
 check(!$('.tuning').matches(':disabled'),'comparison mode restored')
 input('interval','60')
 check($('#time').hidden&&$('#when').textContent.includes('Next check'),'hourly check needs no time of day')
 input('interval','1440')
 input('name','Updated')
 reject=true
 await saveWatch(()=>$('.error').textContent)
 check(writes[2].value.name==='Updated'&&writes[2].previous.name==='Test alert'&&form()&&$('.error').textContent.includes('elsewhere'),'rejected edit keeps the form')
 check(!checks.length,'an unchanged vehicle is not checked again')
 check(JSON.stringify(writes[2].previous)===JSON.stringify({...firstWatch,paused:false}),'edit sends the watch it started from')
 // Leaving with unsaved changes asks first.
 let asked=0
 window.confirm=()=>{asked++;return false}
 $('nav a[href="/activity"]').click()
 for(let i=0;i<20&&!asked;i++)await settle()
 check(asked===1&&view==='editor'&&form().elements.name.value==='Updated','keep unsaved changes')
 reject=false
 await saveWatch(()=>view==='watches')
 check(view==='watches'&&card('Updated')&&location.pathname==='/watches','saved watch returns to the list')

 // A new watch, first with a name that Trade Me does not know.
 await visit(()=>$('#actions a[href="/watches/new"]').click(),()=>view==='editor'&&form(),'new watch')
 check(form().elements.make.placeholder==='e.g. mazda'&&!form().elements.make.value,'car example only')
 $('.more').open=true
 input('make','mazda')
 input('model','mx5, Axela')
 input('year_max','2025')
 input('opt-keywords','leather seats')
 check(form().elements.name.placeholder==='Mazda MX5'&&$('.more summary').textContent==='More filters · 1','suggested name and filter count')
 const inStock=form().querySelector('[value=instock]')
 check(inStock.disabled,'availability needs a new car')
 form().querySelector('[value=brandnew]').click()
 check(!inStock.disabled,'brand new enables availability')
 form().querySelector('[value=brandnew]').click()
 input('region_id','2')
 input('district_id','13')
 check(form().elements.district_id.selectedOptions[0].text==='Auckland City','Trade Me Motors districts')
 input('region_id','3')
 check(!form().elements.district_id.value,'region clears district')
 const before=writes.length
 await saveWatch(()=>$('.error').textContent)
 check(writes.length===before&&form()&&$('.error').textContent.includes('Try “mx-5”')&&!$('.save .primary').disabled,'unknown names are not saved')
 const errorBox=$('.error').getBoundingClientRect()
 check(errorBox.top>=0&&errorBox.bottom<=innerHeight,'name errors are visible')
 problems=[]
 input('model','mx-5, Axela')
 $('#try').click()
 for(let i=0;i<40&&!$('#found a');i++)await settle()
 check($('#found').textContent.includes('8 vehicles')&&$('#found a').href===sampleLink&&previewed.model.join()==='mx-5,axela','count uses the draft')
 await saveWatch(()=>started.length)
 const created=writes.at(-1)
 check(created.previous===null&&created.value.name==='Mazda MX-5'&&created.value.filter.model.join()==='mx-5,axela'&&created.value.filter.year_max===2025&&created.value.filter.options.keywords==='leather seats','new watch is saved whole')
 check(started.length===1&&started[0].watch==='new'&&card('Mazda MX-5'),'first check starts after saving')
 dismissToast()

 // Motorcycles have their own fields and suggestions.
 await visit(()=>$('#actions a[href="/watches/new"]').click(),()=>view==='editor'&&form(),'new motorcycle watch')
 input('make','mazda')
 form().querySelector('[value=motorcycle]').click()
 await settle()
 check(form().elements.category.options.length===11&&!form().elements['opt-keywords']&&form().elements.make.value==='mazda','motorcycle fields')
 check([...$('#makes').options].some(o=>o.value==='yamaha')&&![...$('#makes').options].some(o=>o.value==='subaru'),'motorcycle makes only')
 input('make','bmw')
 check([...$('#models').options].map(o=>o.value).join()==='S 1000 RR','same make, bike models only')
 $('#paste').value='https://example.com/'
 $('#paste').dispatchEvent(new Event('input',{bubbles:true}))
 check(!$('#paste').validity.valid&&form().elements.make.value==='bmw','other links leave the form alone')
 $('#paste').value=sampleLink+'&year_min=2018'
 $('#paste').dispatchEvent(new Event('input',{bubbles:true}))
 check(form().elements.make.value==='yamaha'&&form().elements.model.value==='R3'&&form().elements.category.value==='sports'&&form().elements.year_min.value==='2018','pasted link fills the form')
 window.confirm=()=>true
 await visit(()=>$('.save a[href="/watches"]').click(),()=>view==='watches','cancel leaves the editor')

 // Deleting asks first and can be cancelled.
 await visit(()=>navigation.navigate('/watches/a'),()=>view==='editor'&&form(),'open watch to delete')
 const ask=async()=>{$('[data-act="delete-watch"]').click();for(let i=0;i<40&&!dialog.open;i++)await settle()}
 await ask()
 check(dialog.open&&dialog.textContent.includes('stops checking'),'delete explains itself')
 await close()
 check(form()&&writes.at(-1).value!==null,'cancelled delete')
 await ask()
 $('dialog .danger').click()
 for(let i=0;i<60&&view!=='watches';i++)await settle()
 check(writes.at(-1).value===null&&writes.at(-1).previous.name==='Updated'&&!card('Updated')&&!dialog.open,'delete')
 window.fetch=fetchDashboard

 // Activity shows each watch, and folds checks that had nothing to say.
 const quietRun=id=>({id,job:'mailer',result:'0 digests sent · 0 vehicles',started:'2025-04-01T00:00:00Z',finished:'2025-04-01T00:00:01Z',slot:'1'})
 runs=[quietRun(9),quietRun(8),{id:7,job:'scraper',result:'Incomplete: 5 listings seen',started:'2025-04-01T00:00:00Z',finished:'2025-04-01T00:01:05Z',slot:null,
  searches:[{watch:'b',name:'Daily',vehicles:2},{watch:'b',name:'Daily',vehicles:3,problem:'Trade Me stopped answering'}]},{id:6,job:'mailer',result:'1 digests sent · 2 vehicles',started:'2025-04-01T00:00:00Z',slot:'1'}]
 await visit(()=>$('nav a[href="/activity"]').click(),()=>view==='activity','activity page')
 check(document.querySelectorAll('.quiet').length===1&&$('.quiet summary').textContent.includes('2 notification checks'),'fold empty digests')
 const entry=$('.run').textContent
 check(entry.includes('Checked Daily')&&entry.includes('1m 5s')&&entry.includes('Needs attention')&&$('.run li b').textContent==='5'&&$('.run li').textContent.includes('stopped answering'),'activity per watch')
 check($('.run a[href="/watches/b"]')&&document.querySelectorAll('.run')[1].textContent.includes('Sent 2 vehicles in 1 message'),'activity links and digests')
 $('.quiet').open=true
 activity()
 check($('.quiet').open,'keep an open group')
 for(const width of [390,1280]){
  await resize(width)
  check(document.documentElement.scrollWidth<=width,'activity overflow '+width)
 }
 runs=[]

 const car={photo:'123.jpg',title:'Test'}
 check(photo(car).includes('loading="lazy"')&&photo(car).includes('decoding="async"')
  &&photo(car,true).includes('loading="eager"')&&photo(car,false,true).includes('loading="eager"'),'images')
 let calls=0
 window.fetch=async (url,options)=>{
  calls++
  options.signal.throwIfAborted()
  check(options.method==='POST'&&options.body==='{}'&&options.headers['X-Local-Run']==='1','write')
  throw new DOMException('timeout','TimeoutError')
 }
 await api('runs',undefined,AbortSignal.abort()).then(()=>check(false,'cancel'),e=>check(e.name==='AbortError','abort'))
 await api('scraper',{}).then(()=>check(false,'timeout'),e=>check(e.message.includes('may have completed'),'write timeout'))
 check(calls===2,'no automatic retries')
 let permission={read_only:false,require_token:false,clients:[],last:0}
 window.fetch=async (url,options)=>{
  const args=JSON.parse(options.body)
  if(url==='/api/mcp-access'){
   if(args.action==='mode')permission={...permission,...args}
   if(args.action==='create')return Response.json({...permission,require_token:true,clients:[{name:args.name,read_only:args.read_only}],token:'a'.repeat(64)})
   return Response.json(permission)
  }
  if(url==='/api/settings')return Response.json({...config,...(args.key==='pages'?{max_pages:args.value}:{mcp:args.value})})
  throw Error('Unexpected settings request '+url)
 }
 await visit(()=>$('nav a[href="/settings"]').click(),()=>view==='settings','settings page')
 for(let i=0;i<100&&!$('#policy:enabled');i++)await new Promise(r=>setTimeout(r,20))
 check(document.querySelectorAll('#channels [data-act^="channel:"]').length===3&&$('#pages').value==='10','one settings page')
 $('#pages').value='50'
 await $('#pages').onchange({target:$('#pages')})
 check(config.max_pages===50&&$('#pages').value==='50','search depth')
 check($('#endpoint')?.textContent===location.origin+'/mcp','MCP endpoint')
 check(!$('#mcp').checked,'MCP off by default')
 for(const width of [390,1280]){
  await resize(width)
  check(document.documentElement.scrollWidth<=width,'AI integration overflow '+width)
 }
 $('#mcp').checked=true
 await $('#mcp').onchange()
 check(config.mcp&&$('#ready').textContent==='Enabled','Enable MCP')
 $('#readOnly').checked=true
 await $('#readOnly').onchange()
 check(permission.read_only,'MCP read-only mode')
 $('#addClient input[name=client]').value='Assistant'
 $('#addClient').requestSubmit()
 for(let i=0;i<50&&$('#policy').disabled;i++)await new Promise(r=>setTimeout(r,20))
 check(!$('#issued').hidden&&$('#requireToken').checked&&$('#token').textContent.length===64,'MCP token issued')
 await resize(390)
 check(document.documentElement.scrollWidth<=390,'MCP token overflow')
 $('#hideToken').click()
 check($('#issued').hidden&&!$('#token').textContent,'MCP token dismissed')
 clearTimeout(watchdog)
 return galleryMetrics+metrics+(measure?' / '+hydrationProbe()+' '+JSON.stringify({ua:navigator.userAgent,move:!!Element.prototype.moveBefore,anchor:CSS.supports('anchor-name: --a'),transition:!!nativeTransition,closedBy:'closedBy' in HTMLDialogElement.prototype,popover:!!HTMLElement.prototype.showPopover}):'')
}
const read=name=>{
 const source=readFileSync(new URL('../src/'+name,import.meta.url),'utf8')
 // Exercise both feature checks as if anchor syntax were unavailable.
 return process.env.TEST_FALLBACK?source.replaceAll('anchor(--menu-bar bottom)','unsupported-anchor()'):source
}
const dir=mkdtempSync(join(tmpdir(),'motorwatch-test-'))
const html=read('index.html').replace(/<link [^>]+>/g,'').replace('<script type="module" src="/app.js"></script>','')
const page=html.replace('</head>',()=>`<style>${read('app.css')}</style></head>`).replace('</body>',()=>`<script>
const report=message=>navigator.sendBeacon('/result',message)
window.onerror=message=>report('FAIL '+message);
function extractCards(bike,document){
${read("cards.js")}
}
function extractVehicle(id,document,location){
${read('details.js')}
}
function listingStatus(expected,document,location){
${read('closed.js')}
}
${hydrationProbe}
${galleryProbe}
${benchmark}
;(${setup})();
</script><script type="module">
import '/app.js'
(${verify})(${Boolean(process.env.TEST_DARK)},${Boolean(process.env.BENCHMARK)},${Boolean(process.env.TEST_REDUCED)},${Boolean(process.env.TEST_FALLBACK)}).then(metrics=>report('PASS '+metrics),e=>report('FAIL '+e.message+' '+e.stack))
</script></body>`)
const browser=process.argv[2]||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'
let finish,failedPhoto=false
const server=createServer(async(req,res)=>{
 if(req.url==='/frame'){
  res.writeHead(200,{'Content-Type':'text/html'})
  res.end('<iframe src="/" width="1280" height="800"></iframe>')
 }else if(req.url==='/inter.woff2'||req.url==='/geist.woff2'){
  const font=req.url==='/inter.woff2'?'inter':'geist-mono'
  res.writeHead(200,{'Content-Type':'font/woff2'})
  res.end(readFileSync(new URL(`../src/fonts/${font}/files/${font}-latin-wght-normal.woff2`,import.meta.url)))
 }else if(req.url.endsWith('/116.jpg')&&!failedPhoto){
  failedPhoto=true
  res.writeHead(503,{'Cache-Control':'no-store'}).end()
 }else if(req.url.startsWith('/photo?')){
  res.writeHead(200,{'Content-Type':'image/svg+xml','Cache-Control':'no-store'})
  const size=/\/20[0-2]\.jpg$/.test(req.url)?'width="1024" height="1024"':'width="352" height="264"'
  setTimeout(()=>res.end('<svg xmlns="http://www.w3.org/2000/svg" '+size+'><rect '+size+'/></svg>'),req.url.startsWith('/photo?slow=')?350:15)
 }else if(/^\/(app|ui\/[a-z]+)\.js$/.test(req.url)){
  const name=req.url.slice(1)
  res.writeHead(200,{'Content-Type':'text/javascript; charset=utf-8'})
  res.end(instrument(name,read(name)).replaceAll('https://trademe.tmcdn.co.nz/photoserver/','/photo?slow='))
 }else if(req.url==='/'){
  res.writeHead(200,{'Content-Type':'text/html; charset=utf-8'})
  res.end(page)
 }else if(req.url==='/result'&&req.method==='POST'){
  let result=''
  for await(const chunk of req)result+=chunk
  res.end()
  finish(result)
 }else res.writeHead(404).end()
})
server.listen(0,'127.0.0.1',()=>{
 const url='http://127.0.0.1:'+server.address().port+'/frame'
 const firefox=/firefox/i.test(browser)
 if(firefox)mkdirSync(join(dir,'profile'))
 const child=spawn(browser,firefox?['-headless','-no-remote','-profile',join(dir,'profile'),url]:['--headless=new',...(process.env.TEST_REDUCED?['--force-prefers-reduced-motion']:[]),...(process.env.TEST_DARK?['--force-dark-mode']:[]),'--disable-gpu','--no-first-run','--disable-background-timer-throttling','--disable-renderer-backgrounding','--disable-backgrounding-occluded-windows','--user-data-dir='+join(dir,'profile'),url],{windowsHide:true})
 // Drain Chrome's pipes so verbose startup diagnostics cannot block the renderer.
 let diagnostic=''
 child.stdout.resume()
 child.stderr.on('data',chunk=>{diagnostic=(diagnostic+chunk).slice(-2000)})
 const timeout=setTimeout(()=>finish('Browser test timed out'),60000)
 finish=result=>{
  if(!finish)return
  finish=null
  clearTimeout(timeout)
  server.close()
  server.closeAllConnections()
  child.kill()
  console.log(result)
  if(!result.startsWith('PASS ')){
   if(process.env.GITHUB_ACTIONS)console.error('::error::'+result.split('\n')[0])
   console.error(diagnostic)
  }
  process.exitCode=result.startsWith('PASS ')?0:1
 }
 child.on('error',e=>finish?.(e.message))
 child.on('close',code=>{
  finish?.('Browser exited before reporting results, code '+code)
  try{rmSync(dir,{recursive:true,force:true,maxRetries:4})}
  catch{console.warn('Temporary browser profile still in use:',dir)}
 })
})
