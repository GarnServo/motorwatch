import { $, btn, comparison, content, drop, error, esc, icon, mark, modelLabel, money, num, placeBefore, setText, persist, photo, recent, submit, timestamp, held } from './view.js'
import { conditionField, describe, loadOptions, readAttributes, specText, vehicleFields } from './filters.js'
import { address, alertState, appState, listingState, pageSizes, saved, browseQuery, cancelBrowse, changeQuery } from './state.js'
import { applyBadges, review, reviewPager, syncAlertCount } from './alerts.js'
import { api } from './api.js'
import { market, marketPeek } from './markets.js'
import { openSheet } from './dialogs.js'

function listingSubtitle(last){
 if(!last)return 'Trade Me Motors · Prices in NZD'
 return (last.result.startsWith('Error')?'Last check failed · ':last.result.startsWith('Incomplete')?'Last check incomplete · ':last.result==='running'?'Checking now · started ':'Last checked · ')+recent(last.started)
}

const vehicleTypes={'':'All vehicles',car:'Cars',motorcycle:'Motorcycles'}
const lamsLabels={yes:'LAMS approved',no:'Not LAMS approved',unknown:'LAMS unknown'}
const ranges=[['engine_size','cc'],['engine_hours','hours']]
const sections={all:'All',deals:'Deals',saved:'Saved'}

// Every active filter, with the change that removes it.
function activeFilters(){
 const s=listingState,chips=[]
 const add=(label,patch)=>chips.push({label,patch})
 if(s.watch)add('Found by '+(appState.config.watches.find(w=>w.id===s.watch)?.name||'a deleted watch'),{watch:''})
 if(s.selectedModel)add(s.modelNames.get(s.selectedModel)||modelLabel({marketKey:s.selectedModel}),{selectedModel:''})
 if(s.selectedLocation)add(s.selectedLocation,{selectedLocation:''})
 if(s.low||s.high)add(!s.high?'From '+money(s.low):!s.low?'Up to '+money(s.high):money(s.low)+' to '+money(s.high),{low:'',high:''})
 for(const [key,value] of Object.entries(s.specFilter)){
  const {[key]:_,...specFilter}=s.specFilter
  add(specText(key,value),{specFilter})
 }
 const without=(...keys)=>({bikeFilters:Object.fromEntries(Object.entries(s.bikeFilters).filter(([k])=>!keys.includes(k)))})
 const b=s.bikeFilters
 if(b.style)add(b.style,without('style'))
 if(b.lams)add(lamsLabels[b.lams]||b.lams,without('lams'))
 for(const [key,unit] of ranges){
  const lo=b[key+'_min'],hi=b[key+'_max']
  if(lo!=null||hi!=null)add((lo==null?'Up to '+hi:hi==null?'From '+lo:lo+' to '+hi)+' '+unit,without(key+'_min',key+'_max'))
 }
 if(s.includeOutside)add('Including vehicles outside your watches',{includeOutside:false})
 return chips
}
// Watches that ask for details, such as a manual gearbox, narrow the default list.
const detailedWatches=()=>appState.config.watches.filter(w=>(!listingState.watch||w.id===listingState.watch)&&Object.keys(w.filter?.attributes||{}).length)

function chips(){
 const filters=activeFilters(),box=$('#chips')
 const detailed=!listingState.includeOutside&&listingState.section!=='saved'?detailedWatches():[]
 const markup=filters.map((f,i)=>`<button type="button" class="chip" data-chip="${i}" aria-label="Remove filter ${esc(f.label)}">${esc(f.label)}${icon('close')}</button>`).join('')+
  (filters.length>1?'<button type="button" class="chip clear" data-chip="all">Clear all</button>':'')+
  (detailed.length?`<button type="button" class="chip" data-chip="outside" title="${esc(detailed.map(w=>w.name+': '+describe(w.filter.attributes)).join('\n'))}" aria-label="Also show vehicles without the details your watches ask for">Only details from your watches${icon('close')}</button>`:'')
 if(box.markup!==markup){
  box.markup=markup
  box.innerHTML=markup
 }
 box.onclick=e=>{
  const key=e.target.closest('[data-chip]')?.dataset.chip
  if(!key)return
  changeQuery(key==='outside'?{includeOutside:true}:key==='all'?Object.assign({},...filters.map(f=>f.patch),{specFilter:{},bikeFilters:{}}):filters[key].patch)
  list()
  ;(box.querySelector('button')||$('.listing-tools [data-act="filter"]')).focus()
 }
 return filters.length
}

function list(){
 if(!$('#results')){
  const keys=[['delta','vs similar'],['year','Year'],['price','Price'],['kilometres','Odometer'],['date_scraped','First seen']]
  content.innerHTML=`<div class="view-bar"><div class="tabs" role="group" aria-label="Show">${Object.entries(sections).map(([key,label])=>`<a data-section="${key}">${label}</a>`).join('')}</div>
  <div class="vehicle-types" role="group" aria-label="Vehicle type">${Object.entries(vehicleTypes).map(([key,label])=>`<button type="button" data-type="${key}">${label}<span></span></button>`).join('')}</div>
  <div class="listing-tools">
  <div class="search"><select id="statusFilter" aria-label="Listing status"></select><label>${icon('searches')}<input type="search" aria-label="Search vehicles" placeholder="Search vehicles" value="${esc(listingState.q)}"><kbd aria-hidden="true" title="Press ? for all shortcuts">/</kbd></label></div>
  ${btn('filter','Filters','settings')}
  <label class="mobile-sort">Sort<select id="sort" aria-label="Sort listings">${keys.flatMap(([k,v])=>[1,-1].map(d=>`<option value="${k}:${d}">${v} ${d===1?'↑':'↓'}</option>`)).join('')}</select></label>
  </div></div><div id="chips"></div>
  <div id="deals" class="list-panel" hidden></div>
  <div id="summary" role="region" aria-label="Market prices by model"></div>
  <div class="list-panel" id="listing-panel"><div id="results"></div></div>`
  $('.vehicle-types').onclick=e=>{
   const button=e.target.closest('[data-type]')
   if(!button||button.getAttribute('aria-pressed')==='true')return
   changeQuery({vehicleType:button.dataset.type,selectedModel:'',specFilter:{},bikeFilters:{}})
   list()
  }
  $('#statusFilter').onchange=e=>{changeQuery({tab:e.target.value});results()}
  $('.search input').oninput=e=>{
   changeQuery({q:e.target.value})
   cancelBrowse()
   listingState.searchFrame=requestAnimationFrame(()=>results())
  }
  $('#sort').onchange=e=>{const [k,d]=e.target.value.split(':');changeQuery({sort:k,dir:+d});results()}
 }
 const {section}=listingState
 content.dataset.section=section
 for(const link of document.querySelectorAll('.tabs a')){
  link.href=address({section:link.dataset.section,page:0})
  if(link.dataset.section===section)link.setAttribute('aria-current','page')
  else link.removeAttribute('aria-current')
 }
 for(const button of document.querySelectorAll('.vehicle-types button')){
  const pressed=String(button.dataset.type===listingState.vehicleType)
  if(button.getAttribute('aria-pressed')!==pressed)button.setAttribute('aria-pressed',pressed)
 }
 syncAlertCount()
 $('#deals').hidden=section!=='deals'
 for(const part of ['.vehicle-types','.listing-tools','#chips','#summary','#listing-panel'])$(part).hidden=section==='deals'
 content.toggleAttribute('data-model',!!(listingState.selectedModel||listingState.watch))
 if(section==='deals')return dealList()
 const n=chips()
 setText($('.listing-tools [data-act="filter"]').lastChild,n?'Filters · '+n:'Filters')
 const input=$('.search input')
 if(input.value!==listingState.q)input.value=listingState.q
 return results()
}

function dealRule(){
 const days=[...new Set(appState.config.watches.filter(w=>w.alert?.mode&&w.alert.mode!=='off').map(w=>w.alert.days_back||3))]
 return 'Deals are vehicles found in the last '+(days.length===1?days[0]===1?'day':days[0]+' days':'few days')+' that are cheaper than most similar vehicles. The All list also has older finds.'
}
function closest(near){
 return near.length?'<div class="near"><h3>Closest to a deal</h3>'+near.map(review).join('')+'</div>':''
}

function dealList(){
 cancelBrowse()
 const {deals,reviewReady}=alertState,box=$('#deals')
 $('#subtitle').textContent='Vehicles that match your watches.'
 if(!reviewReady){
  if(!box.childElementCount)box.innerHTML='<p class="empty" role="status">Loading deals…</p>'
  return
 }
 const silent=deals.total&&!Object.values(appState.channels).some(c=>c.enabled)
 box.innerHTML=(silent?'<p class="hint">These are only shown here. <a href="/settings">Set up notifications</a> to get them by email or Discord.</p>':'')+
  (deals.items.map(review).join('')||(appState.config.watches.some(w=>w.alert?.mode)
   ?'<div class="empty"><h2>No deals right now</h2><p>'+dealRule()+'</p><a class="btn" href="/watches">Review your watches</a></div>'+closest(deals.near||[])
   :'<div class="empty"><h2>No watch is looking for deals</h2><p>Choose when a watch should tell you about a vehicle.</p><a class="btn" href="/watches">Open watches</a></div>'))+
  (deals.total>50?reviewPager():'')
}

function row(c,first){
 const id=esc(c.listing_id)
 const specs=(c.vehicle_type==='motorcycle'
  ?[c.engine_cc!=null?num(c.engine_cc)+' cc':c.engine,c.style,lamsLabels[c.lams],c.engine_hours!=null?num(c.engine_hours)+' h':'',c.fuel]
  :[c.transmission,c.fuel,c.engine]).concat(c.condition==='Used'?null:c.condition).filter(Boolean).join(' · ')
 return `<tr role="row" data-id="${id}">
 <td role="cell" class="name"><div class="vehicle"><div class="picture">${photo(c,false,first)||'<span>No photo</span>'}</div>
 <div><a class="title" href="/?vehicle=${id}" data-act="car:${id}" aria-label="View ${esc(c.title)}, listing ${id}">${esc(c.title||'Untitled listing')}</a>
 <small>${esc(specs||'#'+c.listing_id)}</small></div></div></td>
 <td role="cell" class="cost"><div class="asking">${drop(c)}<b>${c.price?money(c.price):'—'}</b></div>${comparison(c)}</td>
 <td role="cell" class="distance"><span class="mobile" aria-hidden="true">Odometer</span>${c.kilometres==null?'—':num(c.kilometres)+' km'}</td>
 <td role="cell" class="place"><span class="mobile" aria-hidden="true">Location</span>${esc(c.location||'—')}</td>
 <td role="cell" class="seen"><span class="mobile" aria-hidden="true">First seen</span>${timestamp(c.date_scraped)}</td>
 <td role="cell" class="bookmark">${mark(c.listing_id)}</td></tr>`
}

// An update in the background must not slide another vehicle under the pointer.
// Scroll by as much as the row moved. The browser's own correction would add to it.
function steady(){
 const row=$('#results tbody tr:hover'),root=document.documentElement
 if(!row)return ()=>{}
 const before=row.getBoundingClientRect().top
 root.style.overflowAnchor='none'
 return ()=>{
  // A changed vehicle has a new row.
  const now=$('#results tr[data-id="'+CSS.escape(row.dataset.id)+'"]')
  const moved=now?now.getBoundingClientRect().top-before:0
  // Do not follow a vehicle that went far away in the list.
  if(moved&&Math.abs(moved)<innerHeight)scrollBy({top:moved,behavior:'instant'})
  requestAnimationFrame(()=>root.style.removeProperty('overflow-anchor'))
 }
}

async function results(){
 cancelBrowse()
 const controller=listingState.request=new AbortController()
 // One chart tree per vehicle type. Revalidate its revision before reattaching.
 const current=$('#summary'),type=listingState.vehicleType
 for(const link of document.querySelectorAll('.tabs a'))link.href=address({section:link.dataset.section,page:0})
 const query=browseQuery()
 const marketScope=JSON.stringify(query.scope)
 if(current.marketScope!==marketScope){
  marketPeek.reset()
  current.inert=true
 }
 const trees=current.trees??=new Map()
 const target=trees.get(type)??(trees.size?document.createElement('div'):current)
 let data
 try{
  data=await api('browse',{...query,known:target.revision},controller.signal)
 }catch(e){
  if(!controller.signal.aborted&&e.name!=='AbortError'){
   current.inert=false
   $('#subtitle').textContent=$('tbody tr')?'Showing previous results':'Listings unavailable'
   error(e)
  }
  return
 }
 await held()
 if(controller.signal.aborted||!$('#results'))return
 const asked=JSON.stringify(query),settle=$('#results').asked===asked?steady():()=>{}
 $('#results').asked=asked
 // Publish the completed scrape marker in the same DOM update as its rows.
 appState.displayedSearch=appState.runs.find(r=>r.job==='scraper')
 const subtitle=$('#subtitle'),label=listingSubtitle(appState.displayedSearch)
 if(subtitle.innerHTML!==label)subtitle.innerHTML=label
 const {rows,groups,total,markets}=data
 const counts=data.vehicle_counts
 if(counts)for(const button of document.querySelectorAll('.vehicle-types button')){
  setText(button.querySelector('span'),num(button.dataset.type?counts[button.dataset.type]:counts.car+counts.motorcycle))
 }
 listingState.listingTotal=total
 listingState.rows=rows
 const filter=$('#statusFilter')
 if(!filter.options.length){
  for(const key of ['Active','Expired','All'])filter.add(new Option(key,key))
 }
 for(const option of filter.options){
  const label=option.value+' · '+groups[option.value]
  if(option.text!==label)option.text=label
 }
 filter.value=listingState.tab
 const savedTab=$('.tabs [data-section=saved]')
 savedTab.innerHTML='Saved'+(groups.Saved?' <b>'+groups.Saved+'</b>':'')
 $('#sort').value=listingState.sort+':'+listingState.dir
 if(target!==current){
  current.removeAttribute('id')
  current.hidden=true
  target.id='summary'
  target.trees=trees
  if(!target.isConnected)current.after(target)
  target.hidden=false
 }
 target.marketScope=marketScope
 target.inert=false
 trees.set(type,target)
 if(markets||data.marketOrder)market(markets,data.marketOrder)
 $('#summary').revision=data.revision
 const count=Math.ceil(total/listingState.size)
 listingState.page=Math.max(0,Math.min(listingState.page,count-1))
 const start=listingState.page*listingState.size
 const numbers=[...new Set([0,listingState.page-1,listingState.page,listingState.page+1,count-1])].filter(i=>i>=0&&i<count)
 setText($('#count'),total+' '+query.tab.toLowerCase()+' listings'+(count?', page '+(listingState.page+1)+' of '+count:''))
 const output=$('#results')
 if(!rows.length){
  const fresh=data.empty,unmarked=listingState.section==='saved'&&!saved.size
  output.innerHTML='<div class="empty">'+(unmarked?'<h2>No saved vehicles</h2><p>Use the bookmark beside a vehicle to save it here.</p><a class="btn" href="/">Browse vehicles</a>':fresh?'<h2>No vehicles yet</h2><p>Tell Motorwatch what to look for, and it will collect matching vehicles from Trade Me.</p><a class="btn primary" href="/watches/new">Create your first watch</a>':'<h2>No matching vehicles</h2><p>Remove a filter or try another listing status.</p>'+btn('reset','Show all vehicles'))+'</div>'
  settle()
  return applyBadges()
 }
 function heading(cls,key,label,secondary,caption){
 const active=[key,secondary].includes(listingState.sort)
 const control=(k,text)=>`<button type="button" data-act="sort:${k}" aria-label="Sort by ${text} ${listingState.sort===k&&listingState.dir===1?'descending':'ascending'}">${text}<span aria-hidden="true">${listingState.sort===k?(listingState.dir===1?'↑':'↓'):'↕'}</span></button>`
 return `<th role="columnheader" scope="col" class="${cls}" ${active?'aria-sort="'+(listingState.dir===1?'ascending':'descending')+'"':''}><span class="mobile-heading">${label}${secondary?` · ${caption}`:''}</span>${control(key,label)}${secondary?control(secondary,caption):''}</th>`
 }
 if(!output.querySelector('table')){
  output.innerHTML='<table role="table"><caption class="sr">Vehicle prices in NZ dollars beside what similar vehicles ask</caption><thead role="rowgroup"></thead><tbody role="rowgroup"></tbody></table><div class="pager"></div>'
 }
 const head=output.querySelector('thead')
 const order=listingState.sort+':'+listingState.dir
 if(head.dataset.order!==order){
  head.innerHTML=`<tr role="row">${heading('','year','Vehicle · Year')}${heading('cost','price','Price · NZD','delta','vs similar')}${heading('distance','kilometres','Odometer')}<th role="columnheader" scope="col" class="place">Location</th>${heading('seen','date_scraped','First seen')}<th role="columnheader" scope="col" class="bookmark"><span class="sr">Save</span></th></tr>`
  head.dataset.order=order
 }
 const body=output.querySelector('tbody')
 const focused=body.contains(document.activeElement)&&document.activeElement.dataset.act
 updateRows(body,rows)
 if(focused&&!body.contains(document.activeElement))body.querySelector('[data-act="'+focused+'"]')?.focus({preventScroll:true})
 updatePager(output.querySelector('.pager'),start,total,count,numbers)
 settle()
 // The market names arrive with the rows, after an opened link names a model.
 if(markets&&listingState.selectedModel)chips()
 await applyBadges()
}
// A listing can keep its ID across price, detail and eligibility changes.
function updateRows(body,visible){
 const previous=body.records
 if(previous?.size===visible.length&&body.rows.length===visible.length&&visible.every((c,i)=>
  body.rows[i].dataset.id===c.listing_id&&previous.get(c.listing_id)===c.revision))return
 body.records=new Map(visible.map(c=>[c.listing_id,c.revision]))
 const existing=new Map()
 for(const tr of Array.from(body.rows)){
  const id=tr.dataset.id
  if(previous?.get(id)===body.records.get(id))existing.set(id,tr)
  else {
   tr.querySelector('img.thumb')?.removeAttribute('src')
   tr.remove()
  }
 }
 // Parse a fresh page in one batch when there are no nodes to retain.
 if(!visible.some(c=>existing.has(c.listing_id))){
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
   else placeBefore(body,tr,cursor)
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
 const key=[start,total,listingState.size].join(':')
 if(pager.dataset.key===key)return
 pager.dataset.key=key
 pager.innerHTML=`<span>${start+1}–${Math.min(total,start+listingState.size)} of ${total} vehicles</span>
 <select id="size" aria-label="Listings per page">${pageSizes.map(n=>`<option value="${n}" ${listingState.size===n?'selected':''}>${n} per page</option>`).join('')}</select>
 ${count>1?numbers.map((n,i)=>(i&&n>numbers[i-1]+1?'…':'')+`<button aria-label="Page ${n+1}" ${listingState.page===n?'aria-current="page"':''} data-act="page:${n}">${n+1}</button>`).join(''):''}`
 $('#size').onchange=async e=>{listingState.size=+e.target.value;persist('rowCount',listingState.size);listingState.page=0;await results();$('#size')?.focus()}
}

function bikeFields(styles){
 const selected=listingState.bikeFilters
 const select=(key,label,values,value=selected[key])=>`<label>${label}<select name="${key}"><option value="">Any</option>${Object.entries(values).map(([id,name])=>`<option value="${esc(id)}" ${value===id?'selected':''}>${esc(name)}</option>`).join('')}</select></label>`
 const choices=[...new Set([...styles,selected.style].filter(Boolean))].sort()
 const limits=ranges.map(([key,unit])=>['min','max'].map(bound=>{
  const name=key+'_'+bound
  return `<label>${bound==='min'?'Minimum':'Maximum'} engine ${unit==='cc'?'size (cc)':'hours'}<input type="number" min="0" name="${name}" placeholder="Any" value="${selected[name]??''}"></label>`
 }).join('')).join('')
 return `<fieldset class="bike-specs grid wide"><legend>Motorcycle filters</legend>
 ${select('style','Style',Object.fromEntries(choices.map(v=>[v,v])))}
 ${select('lams','LAMS status',lamsLabels)}
 ${limits}
 ${select('spec-Fuel type','Fuel type',{petrol:'Petrol',diesel:'Diesel',electric:'Electric'},listingState.specFilter['Fuel type'])}
 ${conditionField(listingState.specFilter.Condition)}</fieldset>`
}
function readBikeFilters(fd){
 const filters={}
 for(const key of ['style','lams'])if(fd.get(key))filters[key]=fd.get(key)
 for(const [key,unit] of ranges){
  const lo=key+'_min',hi=key+'_max'
  for(const name of [lo,hi])if(fd.get(name))filters[name]=Number(fd.get(name))
  if(filters[lo]>filters[hi])throw Error('Minimum '+unit+' exceeds maximum.')
 }
 return filters
}
async function listingFilters(){
 const token=++appState.detailToken
 const data=await loadOptions().catch(error)
 if(!data||token!==appState.detailToken)return
 // Leave the final tick for an open upper bound, even for a very expensive listing.
 const options=data
 const top=Math.max(options.top,+listingState.low,+listingState.high)
 const step=top<=50000?100:top<=250000?500:1000
 const last=Math.ceil(top/(step*10))*step*10+step
 const outside=detailedWatches().length>0,{watches}=appState.config
 const {models,locations}=options
 const bikes=new Set(options.motorcycle_models)
 openSheet('Listing filters',`<div class="grid">
 <label>Model<select name="model"><option value="">All models</option>${[...models].sort().map(([v,label])=>`<option value="${esc(v)}" ${v===listingState.selectedModel?'selected':''}>${esc(label)}</option>`).join('')}</select></label>
 <label>Location<select name="location"><option value="">All locations</option>${locations.map(v=>`<option ${v===listingState.selectedLocation?'selected':''}>${esc(v)}</option>`).join('')}</select></label>
 ${watches.length?`<label>Found by<select name="watch"><option value="">Any watch</option>${watches.map(w=>`<option value="${esc(w.id)}" ${w.id===listingState.watch?'selected':''}>${esc(w.name)}</option>`).join('')}</select></label>`:''}
 ${bikeFields(options.styles||[])}</div>
 <h3 class="filter-section" id="price-range">Price range</h3>
 <fieldset class="price-range" aria-labelledby="price-range"><div class="bounds">
 <label for="floor">Minimum · NZD<strong id="lower"></strong></label>
 <label for="ceiling">Maximum · NZD<strong id="upper"></strong></label></div>
 <div class="sliders">
 <div class="rail"><div></div></div>
 <input type="range" min="0" max="${last}" step="${step}" id="floor" value="${+listingState.low}">
 <input type="range" min="0" max="${last}" step="${step}" id="ceiling" value="${+listingState.high||last}">
 </div><div class="scale"><small>$0</small><small>Unlimited</small></div></fieldset>
 <details class="preferences filter-section" ${Object.keys(listingState.specFilter).length||listingState.includeOutside?'open':''}><summary>Vehicle details</summary>
 <p>Vehicles that do not list a chosen detail are left out.</p>
 <fieldset class="grid spec-form car-specs">${vehicleFields(options,listingState.specFilter,true)}</fieldset>
 ${outside?`<label class="line scope"><input type="checkbox" name="outside" ${listingState.includeOutside?'checked':''}> Include vehicles without the details my watches ask for</label>`:''}</details>`,
 btn('clear','Reset filters')+submit('Apply filters'),fd=>{
 changeQuery({
  selectedModel:fd.get('model'),selectedLocation:fd.get('location'),watch:fd.get('watch')||'',
  specFilter:readAttributes(fd),bikeFilters:readBikeFilters(fd),includeOutside:fd.has('outside'),
  low:+floor.value||'',high:+ceiling.value===last?'':+ceiling.value
 })
 list()
 })
 const type=listingState.vehicleType,bike=type==='motorcycle'
 for(const [selector,disabled] of [['.bike-specs',!bike],['.car-specs',bike]]){
  const group=$('dialog '+selector)
  group.hidden=group.disabled=disabled
 }
 $('dialog details').hidden=bike&&!outside
 for(const option of $('dialog select[name=model]').options){
  option.hidden=option.disabled=!!(type&&option.value&&bikes.has(option.value)!==bike)
 }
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

export { list, listingFilters, results }
