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
 const fixtures={listings,settings:{attribute_fields:[],alerts:[{name:'Test alert'},{name:'Daily'}],schedule:{mailer:{rows:[{name:'Daily',interval:1440,channels:[]}]}},searches:{filter_sets:[]}},channels:{},deals:{total:0,items:[],channels:[]},options:{models:['BMW I8','YAMAHA R3'],motorcycle_models:['YAMAHA R3'],locations:[],attributes:{},top:20000},runs:[]}
 fixtures.options.makes={car:{bmw:['i8'],subaru:['legacy']},motorcycle:{yamaha:['YZF-R3'],bmw:['S 1000 RR']}}
 const reply=value=>({ok:true,json:async()=>structuredClone(value)})
 window.fetch=async (url,options)=>{
  const args=JSON.parse(options?.body||'{}')
  if(url.startsWith('/api/dashboard'))return reply({runs:[],settings:fixtures.settings,channels:{},revision:'1'})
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
 clearTimeout(timer)
 window.fetch=async()=>{throw new TypeError('Failed to fetch')}
 config=null
 await refresh().catch(error)
 check($('#notice [data-act="retry"]')&&$('#health').textContent==='Disconnected','startup error')
 window.fetch=fetchDashboard
 $('#notice button').click()
 await refresh()
 check(!$('#notice').textContent&&$('tbody'),'retry')
 window.fetch=async(url,options)=>url==='/api/health'?Response.json({busy:false,last:runs[0]?.id||0,inventory}):fetchDashboard(url,options)
 for(const [message,cleared] of [['Request timed out',true],['Failed to fetch',true],['Request timed out. It may have completed.',false],['Invalid search',false]]){
  error(Error(message))
  await poll()
  clearTimeout(timer)
  check(!$('#notice').textContent===cleared,'recovery notice: '+message)
 }
 $('#notice').textContent=''
 window.fetch=fetchDashboard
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
 check(dialog.closedBy==='any'&&typeof dialog.requestClose==='function','native dialog dismissal')
 check(size===10&&!saved.size&&ids().length===10,'invalid preferences')
 check($('.cost b').textContent==='$10,000'&&$('tbody .cost').textContent.includes('Median $10,059.5')&&$('tbody .name').textContent.includes('120 priced'),'inline price evidence')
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
 check($('tbody tr')&&!$('#subtitle').textContent.includes('Last search'),'hold completed run marker')
 follow=1
 await progress()
 check(!$('#job').textContent.includes('complete'),'hold completion notification')
 releaseRows()
 await pendingRows
 check($('#subtitle').textContent.includes('Last search'),'publish completed run marker')
 check($('#job').textContent.includes('complete'),'publish completion notification')
 dismissToast()
 {
  // Rows saved by a running search appear without a page reload.
  let health={busy:true,last:2,inventory:7,progress:'bmw i8',done:1,total:4},browses=0
  let price
  window.fetch=async(url,options)=>{
   if(url.startsWith('/api/dashboard'))return Response.json({inventory:7,runs:[{id:2,job:'scraper',result:'running',started:'2025-04-01'}],settings:config,channels:{},revision:'1'})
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
  await poll()
  check(browses===0,'unchanged inventory keeps rows')
  const bar=$('#job progress')
  check(!bar.hidden&&bar.max===4&&bar.value===1,'search progress')
  price=9999
  health.inventory=8
  dialog.showModal()
  await poll()
  check(browses===0,'postpone rows under a dialog')
  dialog.close()
  $('#results [data-act="save:1"]').focus()
  const kept=$('#results tr[data-id="2"]')
  await poll()
  check(browses===1&&$('#results tr[data-id="1"] .cost b').textContent==='$9,999','show rows saved mid-search')
  check($('#results tr[data-id="2"]')===kept,'keep unchanged rows')
  check(document.activeElement===$('#results [data-act="save:1"]'),'keep focus on a replaced row')
  await poll()
  check(browses===1,'refresh once per save')
  window.fetch=async(url,options)=>url.startsWith('/api/dashboard')
   ?Response.json({runs:[{id:2,job:'scraper',result:'Incomplete: 4 listings seen',started:'2025-04-01'}]}):fetchDashboard(url,options)
  await refresh()
  check($('#job').textContent.includes('Search incomplete')&&$('#subtitle').textContent.includes('Search incomplete'),'incomplete search')
  dismissToast()
  clearTimeout(timer)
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
 const marketList=$('#summary'),filler=document.createElement('div')
 filler.style.height='900px'
 marketList.append(filler)
 const scrollList=async top=>{
  marketList.scrollTop=top
  await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
 }
 track.focus()
 const gap=()=>Math.round(track.getBoundingClientRect().top-peek.getBoundingClientRect().top)
 const attached=gap()
 await scrollList(8)
 check(!peek.hidden&&gap()===attached,'preview follows a focused chart')
 await scrollList(400)
 check(peek.hidden,'preview closes when its chart scrolls away')
 await scrollList(0)
 track.blur()
 keyPoint('End')
 await settle()
 check(!peek.hidden,'preview reopens')
 await scrollList(8)
 check(peek.hidden,'preview closes when an unfocused chart moves')
 await scrollList(0)
 filler.remove()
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
 const menu=$('nav summary')
 menu.focus()
 let churn=0
 const observer=new MutationObserver(records=>{churn+=records.length})
 for(const el of document.querySelectorAll('nav,#actions,tbody'))observer.observe(el,{childList:true,subtree:true})
 await refresh()
 observer.disconnect()
 check(!churn,'unchanged refresh mutated '+churn+' nodes')
 check(menu===$('nav summary')&&document.activeElement===menu,'keep focus on unchanged navigation')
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
 change('#statusFilter','Saved')
 await settle()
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
 const close=async()=>{
  const closed=new Promise(resolve=>dialog.addEventListener('close',resolve,{once:true}))
  dialog.close()
  await closed
 }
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
 change('#statusFilter','Active')
 await settle()
 check($('tbody time').dateTime==='2025-01-01T00:00:00.000Z','machine-readable date')
 // Browser history should restore the listing state captured when leaving it.
 change('.search input','car 1')
 await settle()
 const returnSearch=$('.search input')
 returnSearch.focus({preventScroll:true})
 const returnTop=Math.min(180,document.documentElement.scrollHeight-innerHeight)
 window.scrollTo(0,returnTop)
 const waitForHash=()=>new Promise(resolve=>window.addEventListener('hashchange',resolve,{once:true}))
 const alertsNavigation=waitForHash()
 location.hash='alerts'
 await alertsNavigation
 for(let i=0;i<40&&view!=='alerts';i++)await settle()
 await document.activeViewTransition?.finished
 check(view==='alerts','history test navigated to alerts')
 const listingsNavigation=waitForHash()
 history.back()
 await listingsNavigation
 // Route rendering and state restoration can finish after hashchange.
 for(let i=0;i<40&&(view!=='listings'||$('.search input')?.value!=='car 1'||document.activeElement!==$('.search input'));i++)await settle()
 await document.activeViewTransition?.finished
 check(view==='listings'&&$('.search input').value==='car 1','history restores filtered listing')
 check(Math.abs(scrollY-returnTop)<2,'history restores listing scroll')
 check(document.activeElement===$('.search input'),'history restores search focus')
 change('.search input','')
 await settle()
 window.scrollTo(0,0)
 document.activeElement?.blur?.()
 const metrics=measure?await benchmark():''
 const summary=$('#summary')
 const original=summary.innerHTML
 summary.innerHTML=original.repeat(30)
 check(getComputedStyle(summary.firstElementChild).contentVisibility==='visible','first market eager')
 if(CSS.supports('content-visibility:auto')&&CSS.supports('contain-intrinsic-block-size:auto 90px')){
  check(getComputedStyle(summary.lastElementChild).contentVisibility==='auto','offscreen market containment')
 }
 summary.scrollTop=summary.scrollHeight
 await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
 check(summary.lastElementChild.getBoundingClientRect().top<summary.getBoundingClientRect().bottom,'last market reachable')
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
   $('nav summary').click()
   check($('nav details').open,'nested menu')
   document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',cancelable:true}))
   check(!$('nav details').open&&nav.matches(':popover-open'),'nested escape')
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
  check(document.activeElement===$('dialog select[name=vehicle_type]'),'filter focus')
  check($('fieldset.price-range input')&&dialog.scrollWidth<=dialog.clientWidth,'price controls '+width)
  const columns=getComputedStyle($('dialog .grid')).gridTemplateColumns.split(' ').length
  check(columns===(width<=480?1:2),'filter columns '+width)
  if(width===320){
   const model=$('dialog select[name=model]')
   model.value='BMW I8'
   change('dialog select[name=vehicle_type]','motorcycle')
   check(!model.value&&model.options[1].disabled&&!model.options[2].disabled,'motorcycle models only')
   check(!$('dialog .bike-specs').disabled&&$('dialog .car-specs').disabled,'bike filters only')
   $('dialog [name=lams]').value='unknown'
   $('dialog [name=engine_hours_min]').value='0'
   const slider=$('#floor')
   const initial=slider.value
   slider.value=slider.step
   await close()
   filter.click()
   await settle()
   check(!$('dialog select[name=vehicle_type]').value&&!model.options[1].disabled,'discard unsaved vehicle type')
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
 $('dialog [name=lams]').value='unknown'
 $('dialog [name=engine_hours_min]').value='0'
 $('dialog form').requestSubmit()
 await settle()
 check(sentScope.lams==='unknown'&&sentScope.engine_hours_min===0,'LAMS unknown and zero engine hours')
 $('.vehicle-types [data-type=""]').click()
 await settle()
 check(!sentScope.lams&&$('#summary')===initialTree,'return to cached all vehicles chart')
 window.fetch=preSwitchFetch
 settings()
 check($('fieldset.routes legend').textContent.includes('Test alert'),'channel grouping')
 for(const width of [390,1280]){
  await resize(width)
  check(document.documentElement.scrollWidth<=width,'schedule overflow '+width)
  const columns=getComputedStyle($('#times .panel:last-of-type')).gridTemplateColumns.split(' ')
  check(columns.length===(width===390?1:2),'schedule columns '+columns)
  const [firstRow,secondRow]=document.querySelectorAll('.cadence')
  check(firstRow.getBoundingClientRect().left===secondRow.getBoundingClientRect().left,'aligned schedules')
  check(getComputedStyle($('.timing')).gridTemplateColumns.startsWith('subgrid'),'shared schedule tracks')
 }
 await resize(390)
 $('#menu').click()
 const nativeTransition=document.startViewTransition?.bind(document)
 let transition
 if(nativeTransition)document.startViewTransition=update=>transition=nativeTransition(update)
 const navigated=new Promise(resolve=>window.addEventListener('hashchange',resolve,{once:true}))
 $('nav a[href="#alerts"]').click()
 await navigated
 if(nativeTransition&&matchMedia('(prefers-reduced-motion:no-preference)').matches){
  check(transition,'route transition started')
  await transition.finished
 }else check(!transition,'instant navigation')
 check(view==='alerts'&&!shown('nav')&&document.activeElement===$('h1'),'route dismissal')
 const previous=config.alerts
 const writes=[]
 window.fetch=async(url,options)=>{
  writes.push(JSON.parse(options.body))
  return Response.json({error:'Test rejection'},{status:409})
 }
 await edit('0')
 $('dialog input[name=all_matches]').click()
 check($('dialog [name=min_comps]').matches(':disabled')&&!new FormData($('dialog form')).has('km_window'),'all matches ignores comparisons')
 $('dialog input[name=all_matches]').click()
 check(!$('dialog [name=min_comps]').matches(':disabled'),'comparison mode restored')
 $('dialog input[name=name]').value='Updated'
 const submitEdit=()=>$('dialog form').onsubmit({preventDefault(){},currentTarget:$('dialog form')})
 await submitEdit()
 check(writes[0].value[0].name==='Updated'&&previous[0].name==='Test alert'&&dialog.open,'immutable edit')
 window.confirm=()=>true
 await $('dialog [data-act=delete]').onclick()
 check(writes[1].value.length===1&&writes[1].value[0].name==='Daily'&&previous.length===2,'immutable delete')
 await close()
 await edit('new')
 $('dialog input[name=name]').value='New'
 await submitEdit()
 await submitEdit()
 check(writes[3].value.length===3&&previous.length===2,'retry without duplicate insert')
 await close()
 document.startViewTransition=undefined
 const searchesReady=new Promise(resolve=>window.addEventListener('hashchange',resolve,{once:true}))
 location.hash='searches'
 await searchesReady
 const oldSearches=config.searches
 let previewed
 const sampleLink='https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/sports/yamaha/search?search_string=R3'
 let updated
 window.fetch=async(url,options)=>{
  if(url==='/api/search-preview'){
   previewed=JSON.parse(options.body)
   return Response.json({urls:[sampleLink]})
  }
  if(url.startsWith('/api/dashboard'))return Response.json({runs:[],settings:updated,channels:{},revision:'2'})
  if(url!=='/api/settings')return fetchDashboard(url,options)
  if(options?.body){
   const payload=JSON.parse(options.body)
   check(payload.key==='searches'&&payload.previous.filter_sets.length===0,'previous searches')
   updated={...config,searches:payload.value}
  }
  return Response.json(updated)
 }
 await edit('new')
 check($('dialog input[name=make]').placeholder==='e.g. mazda'&&!$('dialog input[name=make]').value,'car example only')
 $('dialog [name=year_max]').value='2025'
 $('dialog [name=opt-keywords]').value='leather seats'
 $('dialog [name=opt-body_style][value=sedan]').checked=true
 $('dialog [name=opt-body_style][value=suv]').checked=true
 $('dialog input[name=name]').value='Hybrid'
 $('dialog input[name=model]').value='A, B'
 $('dialog [value=motorcycle]').click()
 check($('dialog select[name=category]').options.length===11&&$('dialog select[name=category]').value==='','motorcycle styles')
 check($('dialog [name=model]:enabled').placeholder==='e.g. R3'&&!$('dialog [name=model]:enabled').value,'bike example only')
 $('dialog [name=category]').value='sports'
 $('dialog [name=model]:enabled').value='R3'
 $('dialog [name=lams_approved]').value='true'
 const bikeMake=$('dialog [name=make]:enabled')
 check([...bikeMake.list.options].some(o=>o.value==='yamaha'),'motorcycle make suggestions')
 check(![...bikeMake.list.options].some(o=>o.value==='subaru'),'excludes car makes')
 bikeMake.value='bmw'
 bikeMake.dispatchEvent(new Event('input'))
 check([...$('dialog [name=model]:enabled').list.options].map(o=>o.value).join()==='S 1000 RR','same make, bike models only')
 bikeMake.value='yamaha'
 bikeMake.dispatchEvent(new Event('input'))
 check([...$('dialog [name=model]:enabled').list.options].some(o=>o.value==='YZF R3'),'model suggestions')
 change('dialog [name=region_id]','2')
 change('dialog [name=district_id]','13')
 check($('dialog [name=district_id]').selectedOptions[0].text==='Auckland City','Trade Me Motors districts')
 $('#search-preview').open=true
 for(let i=0;i<80&&!$('#search-preview a');i++)await settle()
 check(previewed?.district_id===13&&previewed.model==='R3'&&$('#search-preview a')?.href===sampleLink,'preview uses draft')
 $('#search-preview').open=false
 change('dialog [name=region_id]','3')
 check(!$('dialog [name=district_id]').value,'region clears district')
 const bikeForm=new FormData($('dialog form'))
 check(!bikeForm.has('opt-body_style')&&!bikeForm.has('opt-keywords')&&bikeForm.get('category')==='sports','bike excludes car filters')
 check(bikeForm.get('model')==='R3'&&bikeForm.get('lams_approved')==='true'&&bikeForm.get('name')==='Hybrid','motorcycle fields')
 $('dialog [value=car]').click()
 check(!new FormData($('dialog form')).has('category'),'car excludes bike fields')
 await submitEdit()
 check(!dialog.open&&oldSearches.filter_sets.length===0&&config.searches.filter_sets[0].model.join()==='a,b','save search and reload')
 const savedCar=config.searches.filter_sets[0]
 check(savedCar.year_max===2025&&savedCar.options.keywords==='leather seats'&&savedCar.options.body_style.join()==='sedan,suv','car options persist')
 await edit(0)
 check($('dialog [name=opt-keywords]').value==='leather seats'&&$('dialog [value=sedan]').checked,'reopen car filters')
 const brandNew=$('dialog [value=brandnew]'),inStock=$('dialog [value=instock]')
 check(inStock.disabled,'availability needs a new car')
 brandNew.click()
 check(!inStock.disabled,'brand new enables availability')
 dialog.close()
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
  if(url==='/api/settings')return Response.json({...config,mcp:args.value})
  throw Error('Unexpected AI request '+url)
 }
 const aiReady=waitForHash()
 location.hash='ai'
 await aiReady
 for(let i=0;i<100&&!$('#policy:enabled');i++)await new Promise(r=>setTimeout(r,20))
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
 if(req.url==='/'){
  res.writeHead(200,{'Content-Type':'text/html'})
  res.end('<iframe src="/dashboard" width="1280" height="800"></iframe>')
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
 }else if(req.url==='/dashboard'){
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
 const url='http://127.0.0.1:'+server.address().port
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
