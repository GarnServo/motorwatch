'use strict'
const $=s=>document.querySelector(s)
const esc=v=>String(v??'').replace(/[&<>"']/g,c=>'&#'+c.charCodeAt(0)+';')
const numbersNZ=new Intl.NumberFormat('en-NZ')
const numericOrder=new Intl.Collator('en',{numeric:true})
const dateOptions={day:'numeric',month:'short',year:'numeric'}
const dateNZ=new Intl.DateTimeFormat('en-NZ',dateOptions)
const dateTimeNZ=new Intl.DateTimeFormat('en-NZ',{...dateOptions,hour:'2-digit',minute:'2-digit'})
const num=n=>n==null?'—':numbersNZ.format(n)
const money=n=>n?'$'+num(n):'—'
function date(v,time=false,markup=false){
 if(!v)return '—'
 const value=new Date(v)
 if(Number.isNaN(value.getTime()))return 'Invalid Date'
 const label=(time?dateTimeNZ:dateNZ).format(value)
 return markup?`<time datetime="${value.toISOString()}">${esc(label)}</time>`:label
}
const timestamp=(value,time)=>date(value,time,true)
const paths={
 listings:'M3 6h18M3 12h18M3 18h18',
 saved:'M6 3h12v18l-6-4-6 4z',
 alerts:'M18 9a6 6 0 1 0-12 0q0 6-3 8h18q-3-2-3-8M10 20q2 3 4 0',
 searches:'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6',
 activity:'M2 12h5l3-9 4 18 3-9h5',
 settings:'M3 7h4m4 0h10M3 17h10m4 0h4M11 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M17 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0',
 run:'M20 10a8 8 0 1 0-2 8M20 4v6h-6',
 plus:'M5 12h14M12 5v14',close:'M6 6l12 12M6 18 18 6',
 mail:'M3 5h18v14H3zM3 6l9 7 9-7',open:'M6 18 19 5M7 5h12v12'
}
const icon=k=>`<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><path d="${paths[k]}"/></svg>`
const pages={listings:'Listings',alerts:'Deal alerts',searches:'Searches',activity:'Activity',settings:'Schedule',channels:'Notifications'}
const btn=(id,text,i='',cls='')=>`<button type="button" class="${cls}" data-act="${id}">${i?icon(i):''}${text}</button>`
const content=$('#content'),dialog=$('dialog')
let channels,follow
let filterChoices,request,listingTotal=0,reviewStart=0,detailToken=0
let dealIds=new Set(),previewGeneration=0,searchFrame
async function loadDeals(start=0,signal){
 ++previewGeneration
 return api('deals',{start},signal)
}
let badgeRequest
async function applyBadges(){
 badgeRequest?.abort()
 const controller=badgeRequest=new AbortController()
 const snapshot=deals
 const rows=document.querySelectorAll('#results tr[data-id]')
 let ids
 if(rows.length&&snapshot.total>snapshot.items.length){
  try{
   const data=await api('deals',{visible:Array.from(rows,r=>r.dataset.id)},controller.signal)
   if(controller.signal.aborted||snapshot!==deals)return
   if(data.revision!==snapshot.revision){
    const next=await api('deals',{start:0},controller.signal)
    if(controller.signal.aborted||snapshot!==deals)return
    deals=next
    return applyBadges()
   }
   ids=data.matches
  }catch(e){if(!controller.signal.aborted)error(e);return}
 }
 dealIds.clear()
 if(ids)for(const id of ids)dealIds.add(id)
 else for(const item of snapshot.items)dealIds.add(item.listing_id)
 const link=$('nav a[href="#alerts"]')
 if(link){
  const count=link.querySelector('b')
  if(!deals.total)count?.remove()
  else if(!count)link.insertAdjacentHTML('beforeend','<b>'+deals.total+'</b>')
  else if(count.textContent!==String(deals.total))count.textContent=deals.total
 }
 for(const tr of rows){
  const match=tr.querySelector('.match')
  if(!dealIds.has(tr.dataset.id))match?.remove()
  else if(!match)tr.querySelector('.title').parentElement.insertAdjacentHTML('beforeend',badge())
 }
}
const badge=()=>'<a class="match" href="#alerts">Alert ready '+icon('open')+'</a>'
async function loadOptions(){
 if(filterChoices)return filterChoices
 const data=await api('options')
 data.locations.sort()
 data.models=data.models.map(key=>[key,modelLabel({marketKey:key})])
 return filterChoices=data
}
let runs=[],deals={total:0,items:[],channels:[]},config,view,tab=location.hash==='#saved'?'Saved':'Active',q='',sort='delta',dir=1,page=0,low='',high='',busy=false
function preference(key){
 try{return JSON.parse(localStorage.getItem(key))}
 catch{return null}
}
function persist(key,value){
 try{localStorage.setItem(key,JSON.stringify(value))}
 catch{
  const warning='Browser storage unavailable. Changes may be lost on reload.'
  $(dialog.open?'dialog .error':'#notice').textContent=warning
 }
}
const storedIds=preference('motorwatch.saved')
const saved=new Set(Array.isArray(storedIds)?storedIds.filter(id=>typeof id==='string'):[])
const pageSizes=[10,20,50,100]
const storedSize=preference('rowCount')
const mark=id=>`<button class="icon ${saved.has(id)?'on':''}" aria-label="Save listing ${esc(id)}" aria-pressed="${saved.has(id)}" data-act="save:${esc(id)}">${icon('saved')}</button>`
async function api(route,data,signal){
 const writing=data!==undefined
 const deadline=AbortSignal.timeout(writing?30000:15000)
 const options={signal:signal?AbortSignal.any([signal,deadline]):deadline}
 if(writing){
  if(route==='settings'||route==='channels')settingsRevision=null
  options.method='POST'
  options.headers={'X-Local-Run':'1','Content-Type':'application/json'}
  if(route==='browse'&&signal)options.headers['X-Browse-Sequence']=clientId+':'+(++sequence)
  options.body=JSON.stringify(data)
 }
 try{
  const res=await fetch('/api/'+route,options)
  if(res.status===204&&route==='browse')throw new DOMException('Superseded','AbortError')
  const value=await res.json()
  if(!res.ok)throw Error(value.error)
  return value
 }catch(e){
  if(writing&&e.name==='TimeoutError')throw Error('Request timed out. It may have completed. Reload to check before retrying.')
  throw e
 }
}
function error(e){
 if(dialog.open){$('.error').textContent=e.message;$('.error').scrollIntoView({block:'nearest'});return}
 $('#notice').innerHTML='<span>'+esc(e.message==='Failed to fetch'?'Cannot reach Motorwatch. Check the local service.':e.message)+'</span>'+btn('retry','Reload data')
 if(!config){content.textContent='';$('#health').textContent='Disconnected'}
}
let loading,settingsRevision
function refresh(){
 if(loading)return loading.promise
 const controller=new AbortController()
 loading=controller
 controller.promise=loadDashboard(controller.signal).catch(e=>{
  controller.abort()
  if(e.name!=='AbortError')throw e
 }).finally(()=>{if(loading===controller)loading=null})
 return controller.promise
}
async function loadDashboard(signal){
 const start=performance.now()
 // Read the run marker before pagination, so a scrape finishing during the
 // load cannot appear completed alongside an older set of vehicles.
 const bootstrap=await api('dashboard'+(config&&settingsRevision?'?known='+settingsRevision:''),undefined,signal)
 const preview=loadDeals(0,signal).then(value=>({value}),failure=>({failure}))
 const generation=previewGeneration
 signal.throwIfAborted()
 runs=bootstrap.runs
 if(bootstrap.settings){
  config=bootstrap.settings
  channels=bootstrap.channels
  settingsRevision=bootstrap.revision
 }
 filterChoices=null
 $('#notice').textContent=''
 const waitForReview=location.hash==='#alerts'
 const ready=waitForReview?null:render()
 const {value,failure}=await preview
 signal.throwIfAborted()
 if(generation===previewGeneration&&value){
  deals=value
  reviewStart=0
  if(!waitForReview&&view!=='alerts')await applyBadges()
 }
 if(waitForReview||view==='alerts')await render()
 await ready
 if(failure)throw failure
 performance.clearMeasures('dashboard')
 performance.measure('dashboard',{start})
 await progress()
}
// A missed run or a completed scrape can change listings. Mail and tests cannot.
async function refreshJobs(){
 if(loading)await loading.promise
 const latest=await api('runs')
 const previous=runs[0]
 const index=previous?latest.findIndex(r=>r.id===previous.id):latest.length
 const changed=latest.slice(0,index+(previous?.result==='running'?1:0))
 if(index<0||(!previous&&latest.length===20)||changed.some(r=>r.job==='scraper'&&r.result!=='running'))return refresh()
 if(changed.some(r=>r.job==='mailer'))deals=await loadDeals()
 runs=latest
 await render()
 await progress()
}
function status(){
 busy=runs.some(r=>r.result==='running')
 $('#health').className=''
 $('#health').textContent=busy?'Job running':'Server online'
 const s=config.schedule.scraper
 $('#next').textContent=s?.rows?(s.rows.some(r=>r.interval)?'Scheduled searches · '+s.rows.filter(r=>r.interval).length:'Manual searches'):s?.enabled?'Daily search · '+clock(s):'Manual searches'
 document.querySelectorAll('[data-act="scraper"],[data-act="mailer"],[data-act^="test:"]').forEach(b=>b.disabled=busy)
}
let timer
function checkSoon(ms){clearTimeout(timer); timer=setTimeout(poll,ms)}
async function poll(){
 try{
 if(!document.hidden&&config){
 const state=await api('health')
 if(state.busy!==busy||state.last!==(runs[0]?.id||0))await refreshJobs()
 else if(busy)await progress(state)
 else {if($('#health').className==='off')status();if($('#notice').textContent.includes('Cannot reach'))$('#notice').textContent=''}
 }else if(!config)await refresh()
 }catch(e){$('#health').className='off';$('#health').textContent='Disconnected';error(e)}
 finally{if(!document.hidden)checkSoon(busy?1000:60000)}
}
document.addEventListener('visibilitychange',()=>{
 clearTimeout(timer)
 if(!document.hidden)checkSoon(50)
})
const clock=s=>[s?.hour??18,s?.minute??0].map(n=>String(n).padStart(2,'0')).join(':')
function render(){
 badgeRequest?.abort()
 marketPeek.reset()
 if(!config)return
 cancelAnimationFrame(searchFrame)
 request?.abort()
 detailToken++
 if(!reviewStart||deals.start!==reviewStart)reviewStart=0
 view=Object.hasOwn(pages,location.hash.slice(1))?location.hash.slice(1):'listings'
 document.title=pages[view]+' · Motorwatch'
 const navLink=k=>`<a href="#${k}" ${k===view?'class="active" aria-current="page"':''}>${icon(k==='channels'?'mail':k)}${pages[k]}${k==='alerts'&&deals.total?'<b>'+deals.total+'</b>':''}</a>`

 $('nav').innerHTML=['listings','alerts','searches','activity'].map(navLink).join('')+`<details><summary>${icon('settings')}Settings</summary>${navLink('settings')}${navLink('channels')}</details>`
 document.body.dataset.view=view
 $('#eyebrow').textContent=['settings','channels'].includes(view)?'Settings':view==='listings'?'Trade Me Motors':'Motorwatch'
 busy=runs.some(r=>r.result==='running')
 $('h1').textContent=pages[view]
 const last=runs.find(r=>r.job==='scraper')
 $('#subtitle').innerHTML={
 listings:last?(last.result.startsWith('Error')?'Search failed · ':last.result==='running'?'Searching · ':'Last search · ')+timestamp(last.started,true):'Trade Me Motors · Prices in NZD',
 alerts:'Review matching deals before sending notifications.',
 searches:'Choose which vehicles to collect from Trade Me.',activity:'The last 20 search and notification runs.',settings:'Pacific/Auckland · Search and digest schedules.',channels:'Manage delivery channels and test each connection.'}[view]
 $('#actions').innerHTML={
 listings:btn('scraper',busy?'Running…':'Run search','run','primary'),
 searches:btn('edit:new','New search','plus','primary'),
 alerts:btn('edit:new','New rule','plus')+(deals.total&&deliveryNames().length?btn('mailer','Send alerts','mail','primary'):'')
 }[view]||''
 const ready=view==='listings'?list():null
 if(['alerts','searches'].includes(view))rules()
 if(view==='settings')settings()
 if(view==='channels')channelPage()
 status()
 if(view==='activity')content.innerHTML='<div class="panel">'+(runs.map(r=>`<div class="block"><div class="line"><h3>${r.job==='scraper'?'Vehicle search':r.job==='mailer'?'Deal notifications':esc(r.job)}</h3><small>${timestamp(r.started,true)}</small></div><p>${esc(r.result)}</p></div>`).join('')||empty('No jobs yet.'))+'</div>'
 return ready
}
const empty=t=>'<div class="empty">'+t+'</div>'
let specFilter={},includeOutside=false
const suggestions={
 Transmission:['manual','automatic','cvt','tiptronic'],
 'Body style':['convertible','coupe','hatchback','sedan','station wagon','suv','ute'],
 'Fuel type':['petrol','diesel','electric','hybrid','plug-in hybrid'],
 'Import history':['nz new','imported']
}
const names=new Map([['nz new','NZ New'],['cvt','CVT'],['suv','SUV']])
const pretty=v=>names.get(v)||v.charAt(0).toUpperCase()+v.slice(1)
const specLabel=k=>k==='Engine size'?'Engine size (cc)':k
function describe(attrs={}){
 return Object.entries(attrs).map(([k,v])=>['Seats','Doors','Cylinders','Number of owners','Engine size'].includes(k)?specLabel(k)+' '+v:pretty(v)).join(' · ')
}
function vehicleFields(attrs={},local=false){
 return config.attribute_fields.map((key,i)=>{
  const current=attrs[key]||''
  const choices=new Set([...(filterChoices.attributes[key]||[]),...(suggestions[key]||[]),current].filter(Boolean))
  const options=[...choices].sort(numericOrder.compare).map(v=>`<option value="${esc(v)}" ${v===current?'selected':''}>${esc(pretty(v))}</option>`).join('')
  const name='spec-'+key
  const control=local||key==='Transmission'||key==='Import history'?
   `<select name="${name}"><option value="">Any</option>${options}</select>`:
   `<input name="${name}" list="suggest-${i}" value="${esc(current)}" placeholder="Any" maxlength="80"><datalist id="suggest-${i}">${options}</datalist>`
  return `<label>${specLabel(key)}${control}</label>`
 }).join('')
}
function readAttributes(fd){
 const attrs={}
 for(const key of config.attribute_fields){
  const raw=String(fd.get('spec-'+key)||'').trim().toLowerCase()
  if(raw)attrs[key]=raw
 }
 return attrs
}
function inMarket(c){
 return c.inScope
}
let selectedLocation='',selectedModel='',size=pageSizes.includes(storedSize)?storedSize:10
const modelKey=c=>c.marketKey??=([c.make,c.model].map(s=>(s||'').toUpperCase()).join(' ').trim()||'Unknown model')
const modelLabel=c=>modelKey(c).replace(/^BMW I(\d)/,'BMW i$1').replace(/^MAZDA /,'Mazda ')
function photo(c,large=false,first=false){
 return /^\d+\.jpg$/.test(c.photo)?`<img class="${large?'hero':'thumb'}" alt="${large?esc(c.title):''}" loading="${large||first?'eager':'lazy'}" decoding="async" ${large?'':'width="352" height="264"'} referrerpolicy="no-referrer" src="https://trademe.tmcdn.co.nz/photoserver/${large?'1024sq':'352x264c'}/${c.photo}">`:''
}
function list(){
 const previousSummary=$('#summary')
 const specText=describe(specFilter)
 const savedSpecs=config.searches.filter_sets.filter(f=>Object.keys(f.attributes||{}).length).map(f=>f.name+' · '+describe(f.attributes))
 const constrained=savedSpecs.length>0
 const scope=[specText,constrained?(includeOutside?'Including vehicles outside searches':savedSpecs.join(' / ')):''].filter(Boolean).join(' · ')
 const n=[selectedModel,selectedLocation,low||high,includeOutside,...Object.keys(specFilter)].filter(Boolean).length
 const panelKey=JSON.stringify([scope,n])
 if(previousSummary?.panelKey===panelKey&&$('#results')){
  const input=$('.search input')
  if(input.value!==q)input.value=q
  return results()
 }
 const keys=[['delta','vs median'],['year','Year'],['price','Price'],['kilometres','Odometer'],['date_scraped','First seen']]
 content.innerHTML=`${scope?'<div class="scope line"><span>'+esc(scope)+'</span>'+btn('filter','Adjust')+'</div>':''}<div id="summary"></div><div class="list-panel">
 <div class="listing-tools">
 <select id="statusFilter" aria-label="Listing status"></select>
 <label class="search">${icon('searches')}<input type="search" aria-label="Search vehicles" placeholder="Search vehicles" value="${esc(q)}"></label>
 ${btn('filter',n?'Filters · '+n:'Filters','settings')}
 <label class="mobile-sort">Sort<select id="sort" aria-label="Sort listings">${keys.flatMap(([k,v])=>[1,-1].map(d=>`<option value="${k}:${d}" ${sort===k&&dir===d?'selected':''}>${v} ${d===1?'↑':'↓'}</option>`)).join('')}</select></label>
 </div><div id="results"></div></div>`
 if(previousSummary)$('#summary').replaceWith(previousSummary)
 $('#summary').panelKey=panelKey
 $('#statusFilter').onchange=e=>{tab=e.target.value;page=0;results()}
 $('.search input').oninput=e=>{
  q=e.target.value;page=0
  request?.abort()
  cancelAnimationFrame(searchFrame)
  searchFrame=requestAnimationFrame(()=>results())
 }
 $('#sort').onchange=e=>{const [k,d]=e.target.value.split(':');sort=k;dir=+d;page=0;results()}
 return results()
}
function difference(c){return c.delta}
function comparison(c){
 const delta=difference(c)
 if(c.expired_at)return '<small>'+ (c.relisted_as?'Likely relisted':'Expired')+'</small>'
 if(!inMarket(c))return '<small>Outside current market</small>'
 if(c.listed_as==='auctions')return '<small>Auction</small>'
 const evidence=Number.isFinite(c.priced)?`<span class="evidence-count">${num(c.priced)} priced</span>`:''
 if(delta===null)return `<small class="comparison-evidence"><span>${c.price?'No comparison':'Unpriced'}</span>${evidence}</small>`
 if(delta===0)return `<small class="comparison-evidence"><span>At median</span>${evidence}</small>`
 return `<small class="comparison-evidence"><span class="${delta<0?'saving':''}">${money(Math.abs(delta))}${delta<0?' below':' above'}<span class="sr"> model median</span></span>${evidence}</small>`
}
// One docked card. Pointer movement selects the nearest price on the client.
const marketPeek=(()=>{
 const pop=document.createElement('div')
 pop.id='market-peek'
 pop.setAttribute('role','group')
 pop.setAttribute('aria-label','Listing preview')
 pop.hidden=true
 pop.innerHTML=`<div class="peek-info"></div><div class="peek-actions">
 <button type="button" aria-label="Previous listing">←</button><small></small>
 <button type="button" aria-label="Next listing">→</button>
 <button type="button" class="peek-open">View listing</button></div>`
 document.body.append(pop)
 const info=pop.firstElementChild
 info.innerHTML='<div class="peek-photo"></div><div><strong></strong><p></p><b></b> <small></small></div>'
 const thumb=info.firstElementChild
 const [name,specs,price,discount]=info.lastElementChild.children
 const counter=pop.querySelector('.peek-actions small')
 const [prev,next,open]=pop.querySelectorAll('button')
 let active,point,leaveTimer,photoTimer,frame,locked=false,drag=null,rect,target
 let cache,latestX
 function cancelMove(){
  cancelAnimationFrame(frame)
  frame=null
 }
 function hide(){
  clearTimeout(leaveTimer)
  clearTimeout(photoTimer)
  cancelMove()
  active?.classList.remove('exploring')
  active=point=drag=target=null
  locked=false
  pop.hidden=true
 }
 function reset(){
  hide()
  cache?.controller.abort()
  cache=null
 }
 function dock(){
  const width=pop.offsetWidth,height=pop.offsetHeight
  const left=Math.max(8,Math.min(rect.left+(rect.width-width)/2,document.documentElement.clientWidth-width-8))
  const above=rect.top>height+20||rect.top>innerHeight-rect.bottom
  const y=above?rect.top-height-18:rect.bottom+18
  pop.style.left=left+'px'
  pop.style.top=Math.max(8,Math.min(y,innerHeight-height-8))+'px'
 }
 function highlight(bin){
  active.style.setProperty('--point',bin*100/1024+'%')
  active.classList.add('exploring')
 }
 function paint(c){
  if(point===c)return
  point=c
  const details=[c.kilometres!=null?num(c.kilometres)+' km':'',c.transmission,c.location].filter(Boolean).join(' · ')
  const delta=c.delta===0?'At median':money(Math.abs(c.delta))+(c.delta<0?' below':' above')+' median'
  name.textContent=c.title||'Listing #'+c.listing_id
  specs.textContent=details
  price.textContent=money(c.price)
  discount.textContent=delta
  discount.classList.toggle('saving',c.delta<0)
  counter.textContent=(c.rank+1)+' / '+c.total
  prev.disabled=!c.rank
  next.disabled=c.rank===c.total-1
  active.setAttribute('aria-valuenow',c.rank+1)
  active.setAttribute('aria-valuetext',[name.textContent,price.textContent,details,delta].join(', '))
  // Skip remote image requests for points crossed during a fast sweep.
  clearTimeout(photoTimer)
  thumb.replaceChildren()
  if(c.photo)photoTimer=setTimeout(()=>{thumb.innerHTML=photo(c,false,true)},75)
  if(target.rank!=null)highlight(c.bin)
  if(pop.hidden){
   pop.hidden=false
   dock()
  }
 }
 // Retain only the current chart and one extra window for dense clusters.
 async function fetchPoints(state,rank){
  state.loading=true
  try{
   const query=rank==null?{overview:true}:{window:true,rank}
   const rows=await api('point',{key:state.track.closest('.market').marketKey,scope:scope(),...query},state.controller.signal)
   if(cache!==state)return
   if(rank==null){
    for(const row of rows){
     if(!state.bins.has(row.bin))state.bins.set(row.bin,row)
     state.ranks.set(row.rank,row)
    }
    state.ready=true
   }else{
    state.extra=new Map(rows.map(row=>[row.rank,row]))
    if(!state.extra.has(rank))throw Error('Market changed. Reload listings.')
   }
   state.loading=false
   if(active===state.track)resolve()
  }catch(e){
   if(cache!==state)return
   reset()
   if(e.name!=='AbortError')error(e)
  }
 }
 function resolve(){
  if(!cache.ready)return
  if(target.bin!=null){
   const c=cache.bins.get(target.bin)
   if(c)paint(c)
   else reset()
   return
  }
  const c=cache.ranks.get(target.rank)||cache.extra.get(target.rank)
  if(c)paint(c)
  else if(!cache.loading)fetchPoints(cache,target.rank)
 }
 function select(track,value){
  if(active!==track){
   hide()
   active=track
   rect=track.getBoundingClientRect()
  }
  clearTimeout(leaveTimer)
  if(target&&value.bin===target.bin&&value.rank===target.rank)return
  target=value
  if(value.bin!=null)highlight(value.bin)
  if(cache?.track!==track){
   cache?.controller.abort()
   cache={track,controller:new AbortController(),bins:new Map(),ranks:new Map(),extra:new Map()}
   fetchPoints(cache)
  }else resolve()
 }
 function step(d){
  if(point)select(active,{rank:Math.max(0,Math.min(point.total-1,(target.rank??point.rank)+d))})
 }
 function inspect(track,x){
  const r=track===active?rect:track.getBoundingClientRect()
  const value=1024*(x-r.left)/r.width
  const bins=track.bins
  let lo=0,hi=bins.length-1
  while(lo<hi){
   const mid=(lo+hi)>>1
   if(value>(bins[mid]+bins[mid+1])/2)lo=mid+1
   else hi=mid
  }
  select(track,{bin:bins[lo]})
 }
 function leave(){
  if(!locked&&active)leaveTimer=setTimeout(hide,220)
 }
 function bind(track,bins){
  track.bins=bins
  track.onpointerdown=e=>{
   if(e.button!==0)return
   cancelMove()
   inspect(track,e.clientX)
   locked=true
   drag=e.pointerId
   track.setPointerCapture(drag)
  }
  track.onpointermove=e=>{
   if(e.pointerId!==drag&&(e.pointerType!=='mouse'||locked))return
   latestX=e.clientX
   if(frame==null)frame=requestAnimationFrame(()=>{
    frame=null
    inspect(track,latestX)
   })
  }
  track.onlostpointercapture=()=>{drag=null}
  track.onpointerup=e=>{
   if(drag!==e.pointerId)return
   cancelMove()
   inspect(track,e.clientX)
   drag=null
  }
  track.onpointercancel=hide
  track.onpointerleave=()=>{
   if(drag==null){cancelMove();leave()}
  }
  track.onpointerenter=e=>{
   if(e.pointerType==='mouse'&&!locked)inspect(track,e.clientX)
  }
  track.onfocus=()=>{
   if(track.matches(':focus-visible')&&active!==track)select(track,{rank:+track.getAttribute('aria-valuenow')-1})
  }
  track.onkeydown=e=>{
   const k=e.key
   if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','Enter',' '].includes(k))return
   e.preventDefault()
   const max=+track.getAttribute('aria-valuemax')-1
   const rank=(active===track?target?.rank:null)??(+track.getAttribute('aria-valuenow')-1)
   if(k==='Enter'||k===' '){
    if(active===track&&point)open.click()
    else select(track,{rank})
    return
   }
   const d=k==='ArrowRight'||k==='ArrowUp'?1:-1
   select(track,{rank:k==='Home'?0:k==='End'?max:Math.max(0,Math.min(max,rank+d))})
   locked=true
  }
 }
 prev.onclick=()=>step(-1)
 next.onclick=()=>step(1)
 open.onclick=()=>{if(point){const id=point.listing_id;hide();vehicle(id)}}
 pop.onpointerenter=()=>clearTimeout(leaveTimer)
 pop.onkeydown=e=>{
  if(e.key==='ArrowLeft'||e.key==='ArrowRight'){
   e.preventDefault()
   step(e.key==='ArrowRight'?1:-1)
  }
 }
 pop.onpointerleave=leave
 function outside(e){
  if(active&&!active.contains(e.target)&&!pop.contains(e.target))hide()
 }
 document.addEventListener('pointerdown',outside,true)
 document.addEventListener('focusin',outside)
 document.addEventListener('keydown',e=>{if(active&&e.key==='Escape')hide()})
 window.addEventListener('scroll',hide,{passive:true})
 window.addEventListener('resize',hide)
 return {bind,hide,reset}
})()
// Atomic moves keep focus and image state when sorting existing nodes.
function placeNode(parent,node,cursor){
 if(node.parentNode===parent&&parent.moveBefore)parent.moveBefore(node,cursor)
 else parent.insertBefore(node,cursor)
}
function market(markets,order){
 if(markets)marketPeek.reset()
 else marketPeek.hide()
 const summary=$('#summary')
 if(order&&order.length===summary.childElementCount&&order.every((key,i)=>summary.children[i].marketKey===key))return
 const cards=new Map()
 for(const el of summary.children)cards.set(el.marketKey,el)
 const next=order?order.map(key=>cards.get(key)):markets.map(data=>{
  const signature=data.revision
  if(cards.get(data.key)?.signature===signature&&signature)return cards.get(data.key)
  if(data.ranges&&!data.bins){
   data.bins=[]
   for(let i=0;i<data.ranges.length;i+=2)for(let b=data.ranges[i];b<=data.ranges[i+1];b++)data.bins.push(b)
  }
  const {key,bins,count,priced,median,min,max}=data
  const card=document.createElement('article')
  card.className='market'
  card.marketKey=key
  card.signature=signature
  const label=modelLabel({marketKey:key})
  const position=price=>max===min?50:100*(price-min)/(max-min)
  const dots=bins.map(bin=>'M'+(bin*100/1024)+' 5h0').join('')
  card.innerHTML=`
   <div><small>Active market</small><h2>${esc(label)}</h2><p>${count} active${count===priced?'':' · '+priced+' priced, excluding auctions'}</p></div>
   <div class="median"><small>Model median</small><strong>${money(median)}</strong></div>
   <div class="range">${median?`<div class="scale"><span>Low <b>${money(min)}</b></span><span>High <b>${money(max)}</b></span></div>
   <div class="track" tabindex="0" role="slider" aria-label="${esc(label)} listings by price" aria-valuemin="1" aria-valuemax="${priced}" aria-valuenow="1" aria-description="Use arrow keys to browse, Enter to open a listing and Escape to dismiss."><svg aria-hidden="true" viewBox="0 0 100 10" preserveAspectRatio="none"><path d="${dots}" vector-effect="non-scaling-stroke"/></svg><i class="pin" style="left:${position(median)}%"></i></div>`:'<p>At least two priced listings needed for a median.</p>'}</div>
  `
  if(median)marketPeek.bind(card.querySelector(".track"),bins)
  return card
 })
 const keep=new Set(next)
 for(const old of cards.values())if(!keep.has(old))old.remove()
 let cursor=summary.firstElementChild
 for(const card of next){
  if(card===cursor)cursor=cursor.nextElementSibling
  else placeNode(summary,card,cursor)
 }
}
function row(c,first){
 const id=esc(c.listing_id),deal=dealIds.has(c.listing_id)
 const specs=[c.transmission,c.fuel,c.engine].filter(Boolean).join(' · ')
 return `<tr role="row" data-id="${id}">
 <td role="cell" class="name"><div class="vehicle"><div class="picture">${photo(c,false,first)||'<span>No photo</span>'}</div>
 <div><button class="title" type="button" data-act="car:${id}" aria-label="View ${esc(c.title)}, listing ${id}">${esc(c.title||'Untitled listing')}</button>
 <small>${esc(specs||'#'+c.listing_id)}</small>${Number.isFinite(c.median)?`<small class="row-evidence">${money(c.price)} asking · ${money(c.median)} median · ${Number.isFinite(c.priced)?num(c.priced)+' priced':''}</small>`:''}${deal?badge():''}</div></div></td>
 <td role="cell" class="cost"><b>${c.price?money(c.price):'—'}</b>${comparison(c)}</td>
 <td role="cell" class="distance"><span class="mobile" aria-hidden="true">Odometer</span>${c.kilometres==null?'—':num(c.kilometres)+' km'}</td>
 <td role="cell" class="place"><span class="mobile" aria-hidden="true">Location</span>${esc(c.location||'—')}</td>
 <td role="cell" class="seen"><span class="mobile" aria-hidden="true">First seen</span>${timestamp(c.date_scraped)}</td>
 <td role="cell" class="bookmark">${mark(c.listing_id)}</td></tr>`
}
const scope=()=>({specs:specFilter,outside:includeOutside})
const clientId=crypto.randomUUID()
let sequence=0
async function results(){
 cancelAnimationFrame(searchFrame)
 request?.abort()
 const controller=request=new AbortController()
 let data
 try{
  data=await api('browse',{known:$('#summary')?.revision,scope:scope(),saved:[...saved],q:q.trim().toLowerCase(),location:selectedLocation,model:selectedModel,low:+low,high:+high,tab,sort,dir,page,size},controller.signal)
 }catch(e){if(!controller.signal.aborted&&e.name!=='AbortError')error(e);return}
 if(controller.signal.aborted||!$('#results'))return
 const {rows,groups,total,markets}=data
 listingTotal=total
 const filter=$('#statusFilter')
 if(!filter.options.length){
  for(const key of ['Active','Expired','All','Saved'])filter.add(new Option(key,key))
 }
 for(const option of filter.options){
  const label=option.value+' · '+groups[option.value]
  if(option.text!==label)option.text=label
 }
 filter.value=tab
 $('#sort').value=sort+':'+dir
 if(markets||data.marketOrder)market(markets,data.marketOrder)
 $('#summary').revision=data.revision
 const count=Math.ceil(total/size)
 page=Math.max(0,Math.min(page,count-1))
 const start=page*size
 const numbers=[...new Set([0,page-1,page,page+1,count-1])].filter(i=>i>=0&&i<count)
 $('#count').textContent=total+' '+tab.toLowerCase()+' listings'+(count?', page '+(page+1)+' of '+count:'')
 const output=$('#results')
 if(!rows.length){
  const fresh=data.empty,unmarked=tab==='Saved'&&!saved.size
  output.innerHTML='<div class="empty">'+(unmarked?'<h2>No saved vehicles</h2><p>Use the bookmark beside a vehicle to save it here.</p><button data-act="tab:Active">Browse listings</button>':fresh?'<h2>No listings yet</h2><p>Set up a search, then run it to see vehicles here.</p><a class="btn" href="#searches">Manage searches</a>':'<h2>No matching listings</h2><p>Try another model, price range or listing status.</p>'+btn('reset','Show all listings'))+'</div>'
  return
 }
 function heading(cls,key,label,secondary,caption){
 const active=[key,secondary].includes(sort)
 const control=(k,text)=>`<button type="button" data-act="sort:${k}" aria-label="Sort by ${text} ${sort===k&&dir===1?'descending':'ascending'}">${text}<span aria-hidden="true">${sort===k?(dir===1?'↑':'↓'):'↕'}</span></button>`
 return `<th role="columnheader" scope="col" class="${cls}" ${active?'aria-sort="'+(dir===1?'ascending':'descending')+'"':''}><span class="mobile-heading">${label}${secondary?` · ${caption}`:''}</span>${control(key,label)}${secondary?control(secondary,caption):''}</th>`
 }
 if(!output.querySelector('table')){
  output.innerHTML='<table role="table"><caption class="sr">Vehicle prices in NZ dollars compared to each active model median</caption><thead role="rowgroup"></thead><tbody role="rowgroup"></tbody></table><div class="pager"></div>'
 }
 const head=output.querySelector('thead')
 const order=sort+':'+dir
 if(head.dataset.order!==order){
  head.innerHTML=`<tr role="row">${heading('','year','Vehicle · Year')}${heading('cost','price','Price · NZD','delta','vs median')}${heading('distance','kilometres','Odometer')}<th role="columnheader" scope="col" class="place">Location</th>${heading('seen','date_scraped','First seen')}<th role="columnheader" scope="col" class="bookmark"><span class="sr">Save</span></th></tr>`
  head.dataset.order=order
 }
 updateRows(output.querySelector('tbody'),rows)
 updatePager(output.querySelector('.pager'),start,total,count,numbers)
 await applyBadges()
}
// A listing can keep its ID across price, detail and eligibility changes.
function updateRows(body,visible){
 const previous=body.records
 if(previous&&body.rows.length===visible.length&&visible.every((c,i)=>
  body.rows[i].dataset.id===c.listing_id&&previous.get(c.listing_id)===c.revision))return
 body.records=new Map()
 for(const c of visible)body.records.set(c.listing_id,c.revision)
 const existing=new Map()
 for(let tr=body.firstElementChild,next;tr;tr=next){
  next=tr.nextElementSibling
  const id=tr.dataset.id
  if(previous?.get(id)===body.records.get(id))existing.set(id,tr)
  else tr.remove()
 }
 // Parse a fresh page in one batch when there are no nodes to retain.
 if(!existing.size){
  body.innerHTML=visible.map((c,i)=>row(c,i===0)).join('')
  return
 }
 let cursor=body.firstElementChild
 for(const c of visible){
  const tr=existing.get(c.listing_id)
  const first=c===visible[0]
  if(tr){
   existing.delete(c.listing_id)
   if(tr===cursor)cursor=tr.nextElementSibling
   else placeNode(body,tr,cursor)
   if(first){
    const image=tr.querySelector('img')
    if(image)image.loading='eager'
   }
  }else if(cursor)cursor.insertAdjacentHTML('beforebegin',row(c,first))
  else body.insertAdjacentHTML('beforeend',row(c,first))
 }
 for(const tr of existing.values())tr.remove()
}
function updatePager(pager,start,total,count,numbers){
 const key=[start,total,size].join(':')
 if(pager.dataset.key===key)return
 pager.dataset.key=key
 pager.innerHTML=`<span>${start+1}–${Math.min(total,start+size)} of ${total} vehicles</span>
 <select id="size" aria-label="Listings per page">${pageSizes.map(n=>`<option value="${n}" ${size===n?'selected':''}>${n} per page</option>`).join('')}</select>
 ${count>1?numbers.map((n,i)=>(i&&n>numbers[i-1]+1?'…':'')+`<button aria-label="Page ${n+1}" ${page===n?'aria-current="page"':''} data-act="page:${n}">${n+1}</button>`).join(''):''}`
 $('#size').onchange=async e=>{size=+e.target.value;persist('rowCount',size);page=0;await results();$('#size')?.focus()}
}
function listingFocus(index,selector){
 const rows=document.querySelectorAll('#results tbody tr')
 return rows[Math.min(index,rows.length-1)]?.querySelector(selector)||$('#statusFilter')||$('h1')
}
function openSheet(title,body,actions='',submit){
 marketPeek.hide()
 const sheet=$('#sheet')
 const reuse=title==='Listing filters'&&sheet.filterBody===body
 sheet.filterBody=title==='Listing filters'?body:null
 if(reuse){
  sheet.querySelector('form').reset()
  sheet.querySelector('details').open=!!(Object.keys(specFilter).length||includeOutside)
  sheet.querySelector('.error').textContent=''
 }else sheet.innerHTML=`<div class="block line"><h2 id="dialog-title" tabindex="-1">${esc(title)}</h2><button class="icon" aria-label="Close" data-act="close">${icon('close')}</button></div>
 <form><div class="block">${body}</div><div class="error" role="alert"></div><div class="bar">${actions}</div></form>`
 let formBusy=false
 $('dialog form').onsubmit=async e=>{
 e.preventDefault()
 if(!submit||formBusy)return
 const form=e.currentTarget
 formBusy=true
 try{await submit(new FormData(form));dialog.close()}catch(err){error(err)}finally{formBusy=false}
 }
 const initial=[...dialog.querySelectorAll('form .block :is(input:not([type=hidden]),select,textarea):enabled')]
  .find(field=>!field.hidden&&!field.closest('details:not([open]),[hidden]'))||
  (submit?$('#sheet .icon'):$('#dialog-title'))
 initial.autofocus=true
 if(!dialog.open){
  const trigger=document.activeElement
  const index=trigger.closest('tr')?.sectionRowIndex
  const action=trigger.dataset.act
  dialog.addEventListener('close',()=>{
   // A removed opener can leave focus inside the closed dialog.
   if(dialog.open||trigger.isConnected||(document.activeElement!==document.body&&!dialog.contains(document.activeElement)))return
   const replacement=action&&$('main').querySelector('[data-act="'+CSS.escape(action)+'"]')
   const fallback=index==null?$('h1'):listingFocus(index,'.title')
   ;(replacement||fallback).focus()
  },{once:true})
  dialog.showModal()
 }
 dialog.scrollTop=0
 initial.focus({preventScroll:true})
}
async function listingFilters(){
 const token=++detailToken
 const data=await loadOptions().catch(error)
 if(!data||token!==detailToken)return
 // Leave the final tick for an open upper bound, even for a very expensive listing.
 const options=data
 const top=Math.max(options.top,+low,+high)
 const step=top<=50000?100:top<=250000?500:1000
 const last=Math.ceil(top/(step*10))*step*10+step
 const outside=config.searches.filter_sets.some(f=>Object.keys(f.attributes||{}).length)
 const {models,locations}=options
 openSheet('Listing filters',`<div class="grid">
 <label>Model<select name="model"><option value="">All models</option>${[...models].sort().map(([v,label])=>`<option value="${esc(v)}" ${v===selectedModel?'selected':''}>${esc(label)}</option>`).join('')}</select></label>
 <label>Location<select name="location"><option value="">All locations</option>${locations.map(v=>`<option ${v===selectedLocation?'selected':''}>${esc(v)}</option>`).join('')}</select></label></div>
 <h3 class="filter-section" id="price-range">Price range</h3>
 <fieldset class="price-range" aria-labelledby="price-range"><div class="bounds">
 <label for="floor">Minimum · NZD<strong id="lower"></strong></label>
 <label for="ceiling">Maximum · NZD<strong id="upper"></strong></label></div>
 <div class="sliders">
 <div class="rail"><div></div></div>
 <input type="range" min="0" max="${last}" step="${step}" id="floor" value="${+low}">
 <input type="range" min="0" max="${last}" step="${step}" id="ceiling" value="${+high||last}">
 </div><div class="scale"><small>$0</small><small>Unlimited</small></div></fieldset>
 <details class="preferences filter-section" ${Object.keys(specFilter).length||includeOutside?'open':''}><summary>Vehicle specifications</summary>
 <p>Specifications also filter market medians. Vehicles missing a required detail are excluded.</p>
 <div class="grid spec-form">${vehicleFields(specFilter,true)}</div>
 ${outside?`<label class="line scope"><input type="checkbox" name="outside" ${includeOutside?'checked':''}> Include vehicles outside my saved specifications</label>`:''}</details>`,
 btn('clear','Reset filters')+submit('Apply filters'),fd=>{
 selectedModel=fd.get('model')
 selectedLocation=fd.get('location')
 specFilter=readAttributes(fd)
 includeOutside=fd.has('outside')
 low=+floor.value||''
 high=+ceiling.value===last?'':+ceiling.value
 page=0;list()
 })
 const floor=$('#floor'),ceiling=$('#ceiling'),sliders=$('.sliders')
 function paint(handle){
  if(handle===floor)floor.value=Math.min(+floor.value,+ceiling.value-step)
  else ceiling.value=Math.max(+floor.value+step,+ceiling.value)
  const lower=+floor.value?money(+floor.value):'$0'
  const upper=+ceiling.value===last?'Unlimited':money(+ceiling.value)
  $('#lower').textContent=lower
  $('#upper').textContent=upper
  floor.setAttribute('aria-valuetext',lower)
  ceiling.setAttribute('aria-valuetext',upper)
  sliders.style.setProperty('--lo',100*floor.value/last+'%')
  sliders.style.setProperty('--hi',100*ceiling.value/last+'%')
 }
 for(const input of [floor,ceiling])input.oninput=()=>paint(input)
 sliders.onpointerdown=e=>{
  if(e.target!==sliders)return
  const rail=$('.rail').getBoundingClientRect()
  const value=last*(e.clientX-rail.left)/rail.width
  const input=value<(+floor.value + +ceiling.value)/2?floor:ceiling
  input.value=value;input.focus();paint(input)
 }
 paint(floor)
}

function vehicleDetails(c){
 const specs=c.specs||{}
 const fields=new Map([
  ['Kilometres',c.kilometres==null?null:num(c.kilometres)+' km'],
  ['Transmission',null],['Body style',null],['Seats',null],
  ['Fuel type',c.fuel],['Engine size',c.engine],['Number plate',null],['Year',c.year],
  ['Exterior colour',null],['Doors',null],['Cylinders',null],['Import history',null],
  ['Registration expires',null],['WoF expires',null]
 ])
 for(const [key,value] of Object.entries(specs))fields.set(key,value)
 const cells=items=>[...items].map(([label,value,isTime])=>`<div><dt>${esc(label)}</dt><dd>${isTime?timestamp(value,true):value?esc(value):'<span>Not listed</span>'}</dd></div>`).join('')
 const listing=[['Location',c.location],['Type',c.listed_as==='auctions'?'Auction':c.listed_as==='classifieds'?'Classified':null],['Status',c.expired_at?'Expired':'Active'],['First seen',c.date_scraped,true],['Last seen',c.last_seen||c.date_scraped,true]]
 return `<h3>Vehicle details</h3><dl class="specifications">${cells(fields)}</dl>
 <h3>Listing history</h3><dl class="specifications">${cells(listing)}</dl>`
}
async function vehicle(id){
 const token=++detailToken
 const c=await api('vehicle',{id,scope:scope()}).catch(error)
 if(!c||token!==detailToken)return
 const link=/^https:\/\/www\.trademe\.co\.nz\//.test(c.url)?c.url:'https://www.trademe.co.nz/a/motors/cars/listing/'+encodeURIComponent(id)
 openSheet(c.title,`${photo(c,true)}<div class="line"><b class="price">${money(c.price)}</b>${mark(id)}</div>
 <div class="detail-evidence"><b>Price comparison</b><p>${esc(c.title||'This listing')} asking ${money(c.price)} · active ${esc(modelLabel(c))} median ${money(c.median)}</p><p>${comparison(c)}${Number.isFinite(c.priced)?` · ${num(c.priced)} priced listings, including this listing when eligible`:''}</p></div><p>Trade Me #${esc(id)}</p><hr style="border:0;border-bottom:1px solid var(--line);margin:20px 0">
 ${vehicleDetails(c)}${historyLinks(c)}`,
 `<a class="btn primary" target="_blank" rel="noopener noreferrer" href="${esc(link)}">View on Trade Me ${icon('open')}</a>`)
}
const submit=text=>'<button class="primary">'+text+'</button>'
function field(label,key,value='',type='number',attr=''){
 return `<label>${label}<input type="${type}" name="${key}" value="${esc(value)}" ${type==='number'?'min="0"':''} ${attr}></label>`
}
function deliveryNames(){
 return Object.keys(channelNames).filter(k=>channels[k]?.enabled&&(!deals.total||deals.channels.includes(k))).map(k=>channelNames[k])
}
function review(d){
 const rule=d.comparisonRule||d.filter
 const channels=Array.isArray(d.channels)?d.channels.map(k=>channelNames[k]||k).join(' + '):''
 return `<div class="block line review"><div><small>${esc([rule,channels,describe(config.alerts.find(f=>f.name===rule)?.attributes)].filter(Boolean).join(' · '))}</small>
 <h3>${esc(d.title||d.listing_id)} · ${money(d.price)}</h3>
 <div class="deal-evidence"><b>${money(d.price)} asking</b><span>${money(d.median)} median</span><span>${num(d.comparisons)} comparisons</span><span>${Number.isFinite(d.discount)?d.discount.toFixed(1)+'% below':''}</span><small>Excludes this vehicle · rule: ${esc(rule||'—')}</small></div>
 <p>${esc(d.message.split('\n')[1]?.replace(/NZ\$(\d+)/g,(_,n)=>'NZ'+money(Number(n))))}</p></div>
 ${btn('car:'+esc(d.listing_id),'Review')}</div>`
}
function reviewPager(){
 const nav=(n,label)=>btn('review:'+n,label)
 return '<div class="pager">'+(reviewStart?nav(reviewStart-50,'Previous'):'')+(reviewStart+1)+'–'+(reviewStart+deals.items.length)+' of '+deals.total+(reviewStart+50<deals.total?nav(reviewStart+50,'Next'):'')+'</div>'
}
function rules(){
 const alerts=view==='alerts'
 const items=alerts?config.alerts:config.searches.filter_sets
 content.innerHTML=(alerts?`<div class="panel"><div class="block"><h2>Ready to send · ${deals.total}</h2><p>Alert rules compare each vehicle with similar cars, excluding the vehicle itself.</p>${deliveryNames().length?'<p>Up to 500 vehicles per digest · '+deliveryNames().join(', ')+'</p>':'<p><a class="btn" href="#channels">Set up notifications</a></p>'}</div>${deals.items.map(review).join('')||empty('No pending deals for the enabled channels.')}${deals.total>50?reviewPager():''}</div>`:'')+
 `<div class="panel"><div class="block line"><h2>${alerts?'Alert rules':'Vehicle searches'}</h2>${alerts?'':btn('pages',config.searches.max_pages+' pages per search','settings')}</div>
 ${items.map((f,i)=>`<div class="line block"><div><h3>${esc(f.name)}</h3><p>${esc([f.make,f.model,describe(f.attributes),f.year_min&&f.year_min+'+',f.max_price&&'Up to '+money(f.max_price),f.max_kms&&num(f.max_kms)+' km max',alerts&&'Last '+(f.days_back??3)+' days'].filter(Boolean).join(' · ')||'All vehicles')}</p></div>${btn('edit:'+i,'Edit<span class="sr"> '+esc(f.name)+'</span>')}</div>`).join('')||empty('Create your first rule to get started.')}</div>`
}
async function update(key,value,previous){
 config=await api('settings',{key,value,previous})
 if(key==='searches'){includeOutside=false;loading?.abort();loading=null;await refresh();return}
 deals=await loadDeals()
 await render()
}
async function edit(index){
 const token=++detailToken
 if(!await loadOptions().catch(error)||token!==detailToken)return
 const alerts=view==='alerts',key=view,prev=config[key]
 const items=alerts?prev:prev.filter_sets,adding=index==='new'
 const f=adding?{}:items[index]
 const save=next=>update(key,alerts?next:{...prev,filter_sets:next},prev)

 const schedule=config.schedule[alerts?'mailer':'scraper']
 const linked=schedule?.filter_names?.includes(f.name)||schedule?.rows?.some(r=>r.name===f.name&&(r.interval||alerts&&Object.keys(channelNames).some(k=>channels[k]?.enabled&&!r.channels.includes(k))))
 openSheet((adding?'New ':'Edit ')+(alerts?'alert rule':'search'),`<div class="grid">
 ${field('Name','name',f.name,'text','required maxlength="80"'+(linked?' readonly':''))}
 <label>Listing type<select name="classifieds"><option value="">Any</option><option value="true" ${f.classifieds===true?'selected':''}>Classified</option><option value="false" ${f.classifieds===false?'selected':''}>Auction</option></select></label>
 ${field('Make','make',f.make,'text')}${field('Models, comma separated','model',f.model,'text')}
 ${field('Minimum price','min_price',f.min_price)}${field('Maximum price','max_price',f.max_price)}
 ${field('Earliest year','year_min',f.year_min)}${field('Maximum km','max_kms',f.max_kms)}
 ${field('Trade Me region ID','region_id',f.region_id)}
 ${alerts?field('Lookback in days','days_back',f.days_back??3)+field('Year difference ±','year_window',f.year_window??2)+field('Mileage difference ± km','km_window',f.km_window)+field('Minimum discount %','min_discount',f.min_discount??0,'number','max="100" step="0.1"')+field('Minimum comparisons','min_comps',f.min_comps??2,'number','required') :''}
 <details class="wide preferences" ${Object.keys(f.attributes||{}).length?'open':''}><summary>Vehicle specifications</summary>
 <p>${alerts?'Only vehicles meeting these specifications qualify, both as deals and as price comparisons.':'Apply after fetching details. Unmatched vehicles stay in history and outside the default market.'} Each selected field must match. Use exact values and enter engine size in cc.</p>
 <div class="grid spec-form">${vehicleFields(f.attributes)}</div></details>
 <small class="wide">Use Trade Me URL names, e.g. bmw and i8. Leave optional limits blank for any value.${linked?' To rename or delete, first save this row as Manual only with all available channels selected in Schedule.':''}</small></div>`,
 (adding||linked?'':btn('delete','Delete','','danger'))+btn('close','Cancel')+submit('Save changes'),async fd=>{
 const draft={...f,attributes:readAttributes(fd)}
 for(const [k,v] of fd){
 if(k.startsWith('spec-'))continue
 if(k==='name')draft.name=v.trim()
 else if(k==='make')draft.make=v.trim().toLowerCase()||null
 else if(k==='model'){
 const a=v.toLowerCase().split(',').map(x=>x.trim()).filter(Boolean)
 draft.model=a.length>1?a:a[0]||null
 }else if(k==='classifieds')draft[k]=v===''?null:v==='true'
 else draft[k]=v===''?null:+v
 }
 if(alerts&&draft.min_comps<2)throw Error('Choose at least two comparisons.')
 await save(adding?[...items,draft]:items.with(index,draft))
 })
 const del=$('[data-act="delete"]')
 if(del)del.onclick=async()=>{
 if(!confirm('Delete '+f.name+'? Existing listings will be kept.'))return
 try{await save(items.toSpliced(index,1));dialog.close()}catch(e){error(e)}
 }
}
function scheduleRow(job,name){
 const s=config.schedule[job]
 const row=s?.rows?.find(r=>r.name===name)
 if(row)return row
 const daily=!s?.rows&&s?.enabled&&(!s.filter_names?.length||s.filter_names.includes(name))
 return {name,interval:daily?1440:0,hour:s?.hour??18,minute:s?.minute??0,channels:Object.keys(channelNames)}
}
function settings(){
 if($('#times')?.dataset.dirty)return
 const prev=config.schedule,rows=[]
 const options=[[0,'Manual only'],[1440,'Daily'],[15,'Every 15 minutes'],[30,'Every 30 minutes'],[60,'Hourly'],...[2,4,6,12].map(h=>[h*60,'Every '+h+' hours'])]
 function section(job,title,hint,items){
 return `<section class="panel"><div class="block"><h2>${title}</h2><p>${hint}</p></div>${items.map(f=>{
 const r=scheduleRow(job,f.name),i=rows.length
 rows.push({job,r})
 return `<div class="block timing" role="group" aria-labelledby="rule${i}">
 <div class="timing-name"><h3 id="rule${i}">${esc(f.name)}</h3><small>${esc([f.make,f.model,describe(f.attributes),f.max_price&&'Up to '+money(f.max_price)].filter(Boolean).join(' · ')||'All vehicles')}</small></div>
 <div class="cadence"><label><span class="sr">Frequency for ${esc(f.name)}</span><select name="freq${i}">${options.map(([n,label])=>`<option value="${n}" ${r.interval===n?'selected':''}>${label}</option>`).join('')}</select></label>
 <input type="time" name="time${i}" aria-label="Daily time for ${esc(f.name)}" value="${clock(r)}" required ${r.interval===1440?'':'disabled hidden'}></div>
 ${job==='mailer'?`<fieldset class="routes"><legend class="sr">Delivery channels for ${esc(f.name)}</legend>${Object.entries(channelNames).map(([k,label])=>{
 const active=channels[k]?.configured&&channels[k].enabled
 return `<label><input type="checkbox" role="switch" name="via${i}" value="${k}" ${active?(r.channels.includes(k)?'checked':''):'disabled'}>${label}${active?'':' <small>Inactive</small>'}</label>`
 }).join('')}</fieldset>`:''}</div>`
 }).join('')||`<div class="block"><a class="btn" href="#${job==='scraper'?'searches':'alerts'}">${job==='scraper'?'Manage searches':'Manage alert rules'}</a></div>`}</section>`
 }
 content.innerHTML='<form id="times">'+
 section('scraper','Vehicle searches','Choose when to check Trade Me for each search.',config.searches.filter_sets)+
 section('mailer','Deal digests','One digest per channel for all rules due together. Choose delivery channels for each alert rule. Manual sends use the same switches.',config.alerts)+
 '<p>Intervals start at midnight Auckland time. Searches run before digests due at the same time. Inactive channels stay silent until enabled in <a href="#channels">Notifications</a>.</p><div class="line schedule-save"><span id="feedback" role="status"></span>'+submit('Save schedule')+'</div></form>'
 const form=$('#times')
 form.oninput=e=>{
 form.dataset.dirty='1'
 $('#feedback').textContent='Unsaved changes'
 const t=e.target
 if(t.tagName==='SELECT'){
 const time=t.closest('.cadence').querySelector('input')
 time.hidden=time.disabled=t.value!=='1440'
 }
 }
 form.onsubmit=async e=>{
 e.preventDefault()
 const fd=new FormData(form),value={scraper:{rows:[]},mailer:{rows:[]}}
 rows.forEach(({job,r},i)=>{
 const [hour,minute]=(fd.get('time'+i)||clock(r)).split(':').map(Number)
 value[job].rows.push({name:r.name,hour,minute,interval:+fd.get('freq'+i),...(job==='mailer'?{channels:fd.getAll('via'+i)}:{})})
 })
 form.inert=true
 try{
 await update('schedule',value,prev)
 if(view==='settings'){delete form.dataset.dirty;settings();$('#feedback').textContent='Schedule saved'}
 }catch(e){form.inert=false;error(e)}
 }
}
async function run(job){
 clearTimeout(toastTimer)
 $('#job').className='working'
 $('#job').textContent='Starting…'
 try{follow=(await api(job,{})).id}catch(e){$('#job').textContent='';throw e}
 await refreshJobs()
 checkSoon(1400)
}
document.addEventListener('click',async e=>{
 if(e.target.closest('.skip')){e.preventDefault();$('#main').focus();return}
 if(e.target.closest('a[href^="#"]:not([data-act])'))closeMenu()
 else if(!e.target.closest('nav details'))closeSettings()
 const action=e.target.closest('[data-act]')?.dataset.act
 if(!action){
 const tr=e.target.closest('tr[data-id]')
 if(tr&&!e.target.closest('a,button'))vehicle(tr.dataset.id)
 return
 }
 e.preventDefault()
 const [k,v]=action.split(':')
 switch(k){
 case 'review':{
 const token=++detailToken
 const next=await loadDeals(+v).catch(error)
 if(next&&token===detailToken){
  deals=next;reviewStart=next.start;render();$('h1').focus()
 }
 break
 }
 case 'sort':
 dir=sort===v?-dir:1;sort=v;page=0;await results()
 $('[data-act="sort:'+v+'"]')?.focus({preventScroll:true});break
 case 'reset':specFilter={};includeOutside=true;selectedLocation=selectedModel=q=low=high='';tab='All';page=0;list();$('.search input').focus();break
 case 'retry':refresh().catch(error);break
 case 'close':dialog.requestClose();break
 case 'car':vehicle(v);break
 case 'save':
 const rowIndex=e.target.closest('tr')?.sectionRowIndex
 saved.has(v)?saved.delete(v):saved.add(v)
 persist('motorwatch.saved',[...saved])
 for(const b of document.querySelectorAll('[data-act^="save:"]')){
  if(b.dataset.act!==action)continue
  b.classList.toggle('on',saved.has(v))
  b.setAttribute('aria-pressed',String(saved.has(v)))
 }
 if($('#results'))await results()
 const focusTarget=[...(dialog.open?dialog:content).querySelectorAll('[data-act^="save:"]')].find(b=>b.dataset.act===action)
 if(focusTarget)focusTarget.focus({preventScroll:true})
 else listingFocus(rowIndex,'.bookmark button').focus()
 break
 case 'tab':tab=v;page=0;results();$('#statusFilter').focus({preventScroll:true});break
 case 'page':page=+v;await results();$('.title')?.focus();break
 case 'channel':channelEdit(v);break
 case 'test':openSheet('Send a test?',`Use the saved ${esc(v)} connection to send a simulated 2014 BMW i8 deal. This will not mark any real alerts as sent.`,btn('close','Cancel')+submit('Send test'),()=>run('test-'+v));break

 case 'scraper':run(k).catch(error);break
 case 'mailer':openSheet('Send deal notifications?', 'Send '+deals.total+' matching vehicle'+(deals.total===1?'':'s')+' in batches of up to 500 per channel via '+deliveryNames().join(', ')+'?',btn('close','Cancel')+submit('Send alerts'),()=>run(k));break
 case 'edit':edit(v);break
 case 'pages':{
 const prev=config.searches
 openSheet('Search depth',field('Pages per search','pages',prev.max_pages,'number','required max="100"'),submit('Save'),fd=>update('searches',{...prev,max_pages:+fd.get('pages')},prev))
 break}
 case 'filter':listingFilters();break
 case 'clear':selectedLocation=selectedModel=low=high='';specFilter={};includeOutside=false;page=0;dialog.close();list();break
 }
})
function renderRoute(){
 selectedLocation=selectedModel=q=low=high=''
 page=0
 tab=location.hash==='#saved'?'Saved':'Active'
 render()
 $('h1').focus()
 window.scrollTo(0,0)
}
window.onhashchange=()=>{
 closeMenu()
 dialog.close()
 if(document.startViewTransition&&matchMedia('(prefers-reduced-motion:no-preference)').matches){
  document.startViewTransition(renderRoute)
 }else renderRoute()
}
const mainNav=$('#navigation')
const mobileNav=matchMedia('(max-width:809px)')
function closeMenu(){
 if(mainNav.matches(':popover-open'))mainNav.hidePopover()
 else closeSettings()
}
function closeSettings(){
 const details=mainNav.querySelector('details')
 if(details)details.open=false
}
function syncNavigation(){
 closeMenu()
 mainNav.popover=mobileNav.matches?'auto':null
}
mainNav.addEventListener('beforetoggle',e=>{
 if(e.newState==='open'){
  if(CSS.supports('top:anchor(--menu-bar bottom)'))return
  // Without CSS anchors the top layer needs a document-relative offset.
  const bottom=mainNav.parentElement.getBoundingClientRect().bottom+scrollY
  mainNav.style.setProperty('--menu-top',bottom+5+'px')
 }else closeSettings()
})
mobileNav.addEventListener('change',syncNavigation)
syncNavigation()
document.addEventListener('keydown',e=>{
 if(e.key!=='Escape'||dialog.open||!$('nav details[open]'))return
 e.preventDefault()
 $('nav details').open=false
 $('nav summary').focus()
})
document.addEventListener('error',e=>{
 if(e.target.matches?.('img.thumb'))e.target.parentElement.textContent='No photo'
 if(e.target.matches?.('img.hero'))e.target.remove()
},true)
function historyLinks(c){
 const related=c.related
 if(!related.length)return ''
 return '<div class="history"><h3>Likely relistings</h3><p>Matched by photo or similar mileage and price. Identity is estimated.</p>'+related.map(r=>btn('car:'+esc(r.listing_id),esc('#'+r.listing_id)+' · '+money(r.price)+' · '+timestamp(r.date_scraped))).join('')+'</div>'
}
let toastTimer,hiddenRun
function dismissToast(){
 clearTimeout(toastTimer)
 hiddenRun=follow
 follow=null
 $('#job').replaceChildren()
}
async function progress(current){
 const run=runs.find(r=>r.result==='running')||runs.find(r=>r.id===follow)
 const box=$('#job')
 if(!run||hiddenRun===run.id)return
 follow=run.id
 const running=run.result==='running'
 const failed=run.result.startsWith('Error')||run.result==='interrupted'
 const kind=run.job==='scraper'?'Search':run.job==='mailer'?'Notifications':'Test'
 const state=running?(current||await api('health')):null
 if(follow!==run.id)return
 const mode=running?'working':failed?'failed':'done'
 if(box.dataset.run!==String(run.id)||box.className!==mode||!box.querySelector('button')){
  clearTimeout(toastTimer)
  box.dataset.run=run.id
  box.className=mode
  box.innerHTML='<div><b>'+kind+(running?' in progress':failed?' failed':' complete')+'</b><span aria-hidden="true"></span><p></p></div><button type="button" class="icon" aria-label="Dismiss notification">'+icon('close')+'</button>'
  box.querySelector('button').onclick=dismissToast
  if(mode==='done')toastTimer=setTimeout(()=>{
   if(!box.matches(':hover,:focus-within'))dismissToast()
  },9000)
 }
 const message=state?.progress||run.result
 if(box.querySelector('p').textContent!==message)box.querySelector('p').textContent=message
 if(running)box.querySelector('span').textContent=' · '+Math.max(0,Math.round((Date.now()-Date.parse(run.started))/1000))+'s'
}
const providers={
 Gmail:['smtp.gmail.com',465,'Enable two-step verification and create a Google app password.','https://support.google.com/accounts/answer/185833'],
 'iCloud Mail':['smtp.mail.me.com',587,'Use your full iCloud email address and an app-specific password.','https://support.apple.com/en-us/102525'],
 'Yahoo Mail':['smtp.mail.yahoo.com',465,'Generate an app password under Account Security.','https://help.yahoo.com/kb/SLN4724.html'],
 Fastmail:['smtp.fastmail.com',465,'Create an app password with Mail access.','https://www.fastmail.help/hc/en-us/articles/1500000278342-Server-names-and-ports'],
 'Zoho Mail':['smtp.zoho.com',465,'For personal accounts. Check your data centre and generate an app password if MFA is enabled.','https://www.zoho.com/mail/help/zoho-smtp.html'],
 Custom:['',465,'Use the SMTP host and encrypted port from your provider. Password authentication only. OAuth-only servers are unsupported.']
}
const channelNames={email:'Email',discord:'Discord',generic:'Generic webhook'}
function channelPage(){
 content.innerHTML='<div class="panel">'+Object.entries(channelNames).map(([k,label])=>{
 const v=channels[k]
 return `<div class="line block"><div><h2>${label} <span class="tag ${v.enabled?'good':''}">${v.enabled?'Enabled':v.configured?'Off':'Not set up'}</span></h2><p>${k==='email'?esc(v.email_to||'Send through your email provider'):k==='discord'?'Post to a Discord channel':'Deliver a JSON payload over HTTPS'}</p></div><div class="line">${v.configured?btn('test:'+k,'Send test'):''}${btn('channel:'+k,v.configured?'Edit':'Set up','',v.configured?'':'primary')}</div></div>`
 }).join('')+'</div><p>Passwords and webhook URLs are encrypted on the server. Tests use the saved connection, even if automatic delivery is off.</p>'
}
function channelEdit(k){
 const v=channels[k],email=k==='email'
 const selected=Object.keys(providers).find(p=>providers[p][0]===v.smtp_host)||(v.configured?'Custom':'Gmail')
 const smtp=`<label class="wide">Provider<select name="provider">${Object.keys(providers).map(p=>`<option ${p===selected?'selected':''}>${p}</option>`).join('')}</select></label><p id="hint" class="wide"></p>
 ${field('SMTP server','smtp_host',v.smtp_host,'text','required')}${field('Port','smtp_port',v.smtp_port,'number','required max="65535"')}
 <label>Transport<select name="transport"><option value="tls">Implicit TLS</option><option value="start">STARTTLS</option></select></label>
 ${field('Username','smtp_user',v.smtp_user,'text','required autocomplete="username"')}
 ${field('Sender address','email_from',v.email_from,'email','required')}${field('Recipient','email_to',v.email_to,'email','required')}`
 const hook=k==='discord'?'In Discord, open Server Settings → Integrations → Webhooks. Create a webhook and copy its URL.':'Receives an HTTPS POST with JSON fields event (test or deal), title and message.'
 openSheet(channelNames[k],`<div class="grid">${email?smtp:'<p class="wide">'+hook+'</p>'}
 <label class="wide">${email?'App password':'Webhook URL'}<input type="password" name="secret" autocomplete="new-password" ${v.configured?'placeholder="Leave blank to keep saved value"':'required'}></label>
 <label class="wide"><span><input type="checkbox" name="enabled" ${!v.configured||v.enabled?'checked':''}> Enable deal notifications</span></label></div>`,
 (v.configured?btn('remove','Remove','','danger'):'')+btn('close','Cancel')+submit('Save channel'),async fd=>{
 const value=Object.fromEntries(fd)
 value.enabled=fd.has('enabled')
 if(email){value.smtp_port=+value.smtp_port;value.starttls=value.transport==='start';delete value.transport}
 channels=await api('channels',{channel:k,value})
 deals=await loadDeals()
 await render()
 })
 if(email){
 const form=$('dialog form').elements
 function preset(initial){
 const [host,port,hint,url]=providers[form.provider.value]
 $('#hint').innerHTML=hint+(url?' <a target="_blank" rel="noopener noreferrer" href="'+url+'">Provider guide</a>':'')
 if(initial&&v.configured){form.transport.value=v.starttls?'start':'tls';return}
 form.smtp_host.value=host;form.smtp_port.value=port;form.transport.value=port===587?'start':'tls'
 }
 form.provider.onchange=()=>preset(false)
 form.smtp_user.onchange=()=>{if(!form.email_from.value&&form.smtp_user.value.includes('@'))form.email_from.value=form.smtp_user.value}
 preset(true)
 }
 const remove=$('[data-act="remove"]')
 if(remove)remove.onclick=async()=>{
 if(!confirm('Remove this connection and its saved secret?'))return
 try{channels=await api('channels',{channel:k,value:null});dialog.close();deals=await loadDeals();render()}catch(e){error(e)}
 }
}

content.innerHTML='<p class="empty" role="status">Loading vehicles…</p>'
refresh().catch(error).finally(()=>checkSoon(3000))
