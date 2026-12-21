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
 const fixtures={listings,settings:{attribute_fields:[],alerts:[{name:'Test alert'},{name:'Daily'}],schedule:{mailer:{rows:[{name:'Daily',interval:1440,channels:[]}]}},searches:{filter_sets:[]}},channels:{},deals:{total:0,items:[],channels:[]},options:{models:[],locations:[],attributes:{},top:20000},runs:[]}
 const reply=value=>({ok:true,json:async()=>structuredClone(value)})
 window.fetch=async (url,options)=>{
  const args=JSON.parse(options?.body||'{}')
  if(url.startsWith('/api/dashboard'))return reply({runs:[],settings:fixtures.settings,channels:{},revision:'1'})
  if(url==='/api/point'){
   window.pointFetches=(window.pointFetches||0)+1
   return reply(listings.slice(0,120).map((car,rank)=>({...car,rank,total:120,bin:Math.round(rank*1024/119),delta:rank-59.5})))
  }
  if(url==='/api/vehicle')return reply({...listings.find(c=>c.listing_id===args.id),related:[]})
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
 const details=new DOMParser().parseFromString('<div class="tm-motors-vehicle-attributes__tag--content"><span> LAMS approved </span></div>','text/html')
 const specs=extractVehicle('123',{readyState:'complete',querySelector:details.querySelector.bind(details),querySelectorAll:details.querySelectorAll.bind(details)},new URL(offer.url))
 check(specs?.['LAMS approved']==='Yes','standalone LAMS badge')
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
 window.fetch=(url,options)=>url==='/api/deals'?delayed:fetchDashboard(url,options)
 const waiting=refresh()
 await settle()
 check($('tbody')&&$('#summary article'),'listings visible during pending preview')
 finishPreview(Response.json({total:1,items:[{listing_id:'1'}],channels:[]}))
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
 for(const inventory of ['old','current']){
  window.fetch=async(url,options)=>{
   if(url==='/api/deals'){
    check(JSON.parse(options.body).listing_id==='1','badge targets exact listing')
    return Response.json({inventory,item:{listing_id:'1',price:10000,median:12500,comparisons:9,discount:20,comparisonRule:'Daily'}})
   }
   const response=await fetchDashboard(url,options)
   return url==='/api/vehicle'?Response.json({...await response.json(),inventory:'current',photo:'7.jpg'}):response
  }
  openerBadge.focus()
  openerBadge.click()
  for(let i=0;i<30&&!dialog.open;i++)await settle()
  check(dialog.open&&$('.detail-evidence'),'badge opens vehicle')
  const hero=$('dialog img.hero')
  check(hero&&new URL(hero.src).origin===location.origin,'isolated photo fixture')
  if(inventory==='old')check(!hero.complete,'comparison available before slow photo')
  else await hero.decode()
  check(Boolean($('.alert-evidence .saving'))===(inventory==='current'),'only show current alert evidence')
  if(inventory==='old')check($('.alert-evidence [data-act=retry]'),'stale alert recovery')
  else check($('.alert-evidence').textContent.includes('9 other vehicles'),'alert excludes listing')
  const closed=new Promise(resolve=>dialog.addEventListener('close',resolve,{once:true}))
  dialog.requestClose()
  await closed
  check(document.activeElement===openerBadge,'badge focus restored')
 }
 // A membership request may finish after pagination or a new generation.
 const pending={total:101,items:[],channels:[],revision:'a'}
 deals=pending
 let obsolete
 window.fetch=(url,options)=>{
  if(url!=='/api/deals')return fetchDashboard(url,options)
  const {visible}=JSON.parse(options.body)
  check(visible.length===10,'visible badge bound')
  if(!obsolete)return new Promise(resolve=>{obsolete=resolve})
  return Response.json({matches:['2'],revision:'a',total:101})
 }
 const oldBadges=applyBadges()
 await applyBadges()
 obsolete(Response.json({matches:['1'],revision:'a',total:101}))
 await oldBadges
 check(!$('.match')?.closest('tr')?.matches('[data-id="1"]')&&$('tr[data-id="2"] .match'),'discard stale badges')
 window.fetch=(url,options)=>url==='/api/deals'?
  Response.json(JSON.parse(options.body).visible?{revision:'b',matches:[],total:0}:{revision:'b',total:0,channels:[],items:[]}):
  fetchDashboard(url,options)
 await applyBadges()
 check(!$('.match')&&deals.total===0,'badge generation change')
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
 let updated
 window.fetch=async(url,options)=>{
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
 $('dialog input[name=name]').value='Hybrid'
 $('dialog input[name=model]').value='A, B'
 $('dialog [value=motorcycle]').click()
 $('dialog [name=category]').value='sports'
 $('dialog [name=model]:enabled').value='R3'
 $('dialog [name=lams_approved]').value='true'
 const bikeForm=new FormData($('dialog form'))
 check(bikeForm.get('model')==='R3'&&bikeForm.get('lams_approved')==='true'&&bikeForm.get('name')==='Hybrid','motorcycle fields')
 $('dialog [value=car]').click()
 check(!new FormData($('dialog form')).has('category'),'car excludes bike fields')
 await submitEdit()
 check(!dialog.open&&oldSearches.filter_sets.length===0&&config.searches.filter_sets[0].model.join()==='a,b','save search and reload')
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
 return metrics+(measure?' / '+hydrationProbe()+' '+JSON.stringify({ua:navigator.userAgent,move:!!Element.prototype.moveBefore,anchor:CSS.supports('anchor-name: --a'),transition:!!nativeTransition,closedBy:'closedBy' in HTMLDialogElement.prototype,popover:!!HTMLElement.prototype.showPopover}):'')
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
${hydrationProbe}
${benchmark}
;(${setup})();
</script><script type="module">
import '/app.js'
(${verify})(${Boolean(process.env.TEST_DARK)},${Boolean(process.env.BENCHMARK)},${Boolean(process.env.TEST_REDUCED)},${Boolean(process.env.TEST_FALLBACK)}).then(metrics=>report('PASS '+metrics),e=>report('FAIL '+e.message+' '+e.stack))
</script></body>`)
const browser=process.argv[2]||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'
let finish
const server=createServer(async(req,res)=>{
 if(req.url==='/'){
  res.writeHead(200,{'Content-Type':'text/html'})
  res.end('<iframe src="/dashboard" width="1280" height="800"></iframe>')
 }else if(req.url==='/inter.woff2'||req.url==='/geist.woff2'){
  const font=req.url==='/inter.woff2'?'inter':'geist-mono'
  res.writeHead(200,{'Content-Type':'font/woff2'})
  res.end(readFileSync(new URL(`../src/fonts/${font}/files/${font}-latin-wght-normal.woff2`,import.meta.url)))
 }else if(req.url.startsWith('/photo?')){
  res.writeHead(200,{'Content-Type':'image/svg+xml','Cache-Control':'no-store'})
  setTimeout(()=>res.end('<svg xmlns="http://www.w3.org/2000/svg" width="352" height="264"><rect width="352" height="264"/></svg>'),req.url.startsWith('/photo?slow=')?350:15)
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
