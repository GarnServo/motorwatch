import { marketPeek } from './markets.js'
import { $, btn, comparison, dialog, drop, error, esc, gap, historyLinks, icon, listingFocus, mark, money, num, photoURL, preloadDelay, ratings, timestamp, usual } from './view.js'
import { alertState, appState, browseQuery, listingState, scope } from './state.js'
import { prose } from './description.js'
import { openVehicleId, replaceVehicle } from './navigation.js'
import { api } from './api.js'
import { reviewing, ruleEvidence } from './alerts.js'

let disposeGallery,detailRequest,closing
// Only the last vehicle shown decides where closing returns to.
function left(){
 closing?.abort()
 closing=new AbortController()
 return closing.signal
}
// `look` is 'compact' for a short question.
function openSheet(title,body,actions='',submit,look=''){
 detailRequest?.abort()
 detailRequest=null
 closing?.abort()
 disposeGallery?.()
 disposeGallery=null
 marketPeek.hide()
 const sheet=$('#sheet')
 dialog.className=look
 const reuse=title==='Listing filters'&&sheet.filterBody===body
 sheet.filterBody=title==='Listing filters'?body:null
 if(reuse){
  sheet.querySelector('form').reset()
  sheet.querySelector('.error').textContent=''
 }else sheet.innerHTML=`<div class="block line"><hgroup><h2 id="dialog-title" tabindex="-1">${esc(title)}</h2></hgroup><button class="icon" aria-label="Close" data-act="close">${icon('close')}</button></div>
 <form><div class="block">${body}</div><div class="error" role="alert"></div><div class="bar">${actions}</div></form>`
 let formBusy=false
 $('dialog form').onsubmit=async e=>{
 e.preventDefault()
 if(!submit||formBusy)return
 const form=e.currentTarget
 formBusy=true
 try{await submit(new FormData(form,e.submitter));if(form.isConnected)dialog.close()}catch(err){error(err);form.querySelector('.error')?.scrollIntoView({block:'nearest'})}finally{formBusy=false}
 }
 const initial=[...dialog.querySelectorAll('form .block :is(input:not([type=hidden]),select,textarea):enabled')]
  .find(field=>!field.hidden&&!field.closest('details:not([open]),[hidden]'))||
  (look?$('#sheet .bar button'):submit?$('#sheet .icon'):$('#dialog-title'))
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

// Trade Me writes "37,465km" and "1499cc".
const measured=value=>String(value).replace(/^([\d,]+)\s*(km|cc)$/i,(_,n,unit)=>num(+n.replaceAll(',',''))+' '+unit.toLowerCase())
// `partial` holds what a list row knows, until the details arrive.
function vehicleDetails(c,partial){
 const specs=c.specs||{}
 const bike=c.vehicle_type==='motorcycle'||(!c.vehicle_type&&c.url?.startsWith('https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/'))
 const fields=new Map([
  ['Kilometres',c.kilometres==null?null:num(c.kilometres)+' km'],['Condition',null],
  ...(bike?[['Style',c.style],['LAMS approved',({yes:'Yes',no:'No'})[c.lams]||'Unknown'],['Engine hours',c.engine_hours==null?null:num(c.engine_hours)]]
   :[['Transmission',null],['Body style',null],['Seats',null],['Doors',null]]),
  ['Fuel type',c.fuel],['Engine size',c.engine],['Number plate',null],['Year',c.year],
  ['Exterior colour',null],['Cylinders',null],['Import history',null],
  ['Registration expires',null],['WoF expires',null]
 ])
 for(const [key,value] of Object.entries(specs))fields.set(key,value)
 if(bike&&c.canonical_model&&c.canonical_model!==c.model)fields.set('Model used for comparisons',c.canonical_model)
 const cells=items=>[...items].map(([label,value,isTime])=>`<div><dt>${esc(label)}</dt><dd>${isTime?timestamp(value,true):value?esc(measured(value)):`<span>${partial?'…':'Not listed'}</span>`}</dd></div>`).join('')
 const listing=[['Location',c.location],['Type',c.listed_as==='auctions'?'Auction':c.listed_as==='classifieds'?'Classified':null],['Status',c.expired_at?'Expired':'Active'],['First seen',c.date_scraped,true],['Last seen',c.last_seen||c.date_scraped,true]]
 const details=`<h3>Vehicle details</h3><dl class="specifications">${cells(fields)}</dl>`
 return partial?details:details+priceHistory(c)+`<h3>Listing history</h3><dl class="specifications">${cells(listing)}</dl>`
}
// Newest first. Each change compares with the last price before it.
function priceHistory(c){
 let before
 const lines=(c.prices||[]).map(({price,since})=>{
  const change=price&&before?price-before:0
  if(price)before=price
  return `<li><b>${price?money(price):'No price'}</b>${change?`<span class="${change<0?'saving':''}">${change<0?'Down':'Up'} ${money(Math.abs(change))}</span>`:''}${timestamp(since)}</li>`
 })
 return lines.length?`<section class="prices" aria-label="Price history"><h3>Price history</h3><ol>${lines.reverse().join('')}</ol></section>`:''
}
// The list that a vehicle was opened from, for its neighbours.
let around
function currentList(){
 if(reviewing()){
  const {items,near=[]}=alertState.deals,rows=items.length?items:near
  return {rows,start:0,total:rows.length}
 }
 const {rows,page,size,listingTotal}=listingState
 return {rows,start:page*size,total:listingTotal,query:browseQuery()}
}
const position=id=>around.start+around.rows.findIndex(r=>r.listing_id===id)
// The vehicle at this place in the list, from the server when no page holds it.
async function reach(list,target){
 const here=()=>list.rows[target-list.start]
 if(here()||!list.query)return here()
 const {size}=list.query,page=Math.floor(target/size),pages=list.pages??=new Map()
 if(!pages.has(page))pages.set(page,api('browse',{...list.query,page}).finally(()=>pages.delete(page)))
 const {rows,total}=await pages.get(page)
 if(!here()){
  const start=page*size
  if(start===list.start+list.rows.length)list.rows=[...list.rows,...rows]
  else if(start+rows.length===list.start)Object.assign(list,{rows:[...rows,...list.rows],start})
  else Object.assign(list,{rows,start})
  list.total=total
 }
 return here()
}
function largePhoto(file,priority){
 const img=new Image()
 img.referrerPolicy='no-referrer'
 img.decoding='async'
 img.fetchPriority=priority
 img.src=photoURL(file,true)
 return img
}
const hasPhoto=row=>/^\d+\.jpg$/.test(row?.photo)
// The first photos of the vehicles on both sides. Holding the images keeps
// them in memory, so a step shows its photo at once.
let ahead=[]
async function loadAhead(id,active){
 const list=around,delay=preloadDelay()
 if(delay==null||!list.rows.some(r=>r.listing_id===id))return
 await new Promise(done=>setTimeout(done,delay))
 if(!active()||document.hidden)return
 const at=position(id)
 const rows=await Promise.all([at+1,at-1].filter(n=>n>=0&&n<list.total).map(n=>reach(list,n)))
 if(!active())return
 ahead=rows.filter(hasPhoto).map(row=>largePhoto(row.photo,'low'))
}
export async function stepVehicle(delta){
 const id=openVehicleId(),list=around
 if(!dialog.classList.contains('wide-view')||!list?.rows.some(r=>r.listing_id===id))return
 const target=position(id)+delta
 if(target<0||target>=list.total)return
 const next=await reach(list,target)
 // Another step or a closed dialog makes this answer useless.
 if(!next||around!==list||openVehicleId()!==id)return
 replaceVehicle(next.listing_id)
 return vehicle(next.listing_id,reviewing(),delta)
}
dialog.addEventListener('keydown',e=>{
 if(!['ArrowLeft','ArrowRight'].includes(e.key)||e.altKey||e.ctrlKey||e.metaKey||e.shiftKey||e.target.closest('.gallery,input,select,textarea'))return
 if(!dialog.classList.contains('wide-view'))return
 e.preventDefault()
 stepVehicle(e.key==='ArrowRight'?1:-1).catch(error)
})
function neighbours(id){
 const at=around.rows.some(r=>r.listing_id===id)?position(id):-1
 if(at<0||around.total<2)return ''
 const step=(delta,label,name)=>`<button type="button" class="icon" data-act="step:${delta}" aria-label="${label} vehicle" title="${label} vehicle" ${at+delta<0||at+delta>=around.total?'disabled':''}>${icon(name)}</button>`
 return `<div class="steps">${step(-1,'Previous','previous')}<span>${num(at+1)} of ${num(around.total)}</span>${step(1,'Next','next')}</div>`
}

function describeSeller(c){
 const box=$('#sheet .description')
 if(c.description){
  const text=prose(c.description)
  box.innerHTML='<h3>Description</h3>'
  box.append(text)
  box.hidden=false
  text.classList.add('folded')
  if(text.scrollHeight>text.clientHeight+60)box.insertAdjacentHTML('beforeend','<button type="button" data-act="more" aria-expanded="false">Show more</button>')
  else text.classList.remove('folded')
 }else if(c.description==null&&!c.expired_at){
  box.innerHTML='<h3>Description</h3><p>The next check of this vehicle collects it.</p>'
  box.hidden=false
 }
}
export function foldDescription(){
 const folded=$('#sheet .prose').classList.toggle('folded'),button=$('#sheet [data-act=more]')
 button.textContent=folded?'Show more':'Show less'
 button.setAttribute('aria-expanded',String(!folded))
 if(folded)button.scrollIntoView({block:'nearest'})
}

// `stepped` is the direction when another vehicle was already open.

const amount=n=>(n<0?'−':'+')+money(Math.abs(n))
// Where the price sits within what similar vehicles ask.
function priceRange(c){
 const shown=c.price&&c.rating?[c.price]:[]
 const least=Math.min(c.low,...shown),most=Math.max(c.high,...shown),pad=(most-least)*.08
 const at=n=>(100*(n-least+pad)/(most-least+2*pad)).toFixed(1)+'%'
 const text=`Similar vehicles ask ${money(c.low)} to ${money(c.high)}. The estimate is ${money(c.estimate)}.`+(shown.length?` This one asks ${money(c.price)}.`:'')
 return `<div class="value-range" role="img" aria-label="${esc(text)}"><i class="band" style="left:${at(c.low)};right:calc(100% - ${at(c.high)})"></i><i class="middle" style="left:${at(c.estimate)}"></i>${shown.length?`<i class="pin" style="left:${at(c.price)}"></i>`:''}</div>
 <div class="value-scale"><span>${money(c.low)}</span><span>Estimate ${money(c.estimate)}</span><span>${money(c.high)}</span></div>`
}
function peer(p){
 const facts=[p.kilometres!=null&&num(p.kilometres)+' km','asks '+money(p.price),p.closed&&'no longer listed'].filter(Boolean).join(' · ')
 const name=esc(p.title||'#'+p.listing_id)
 const link=p.listed?btn('car:'+esc(p.listing_id),name,'','link')
  :/^https:\/\/www\.trademe\.co\.nz\//.test(p.url)?`<a href="${esc(p.url)}" target="_blank" rel="noopener noreferrer">${name}</a>`:name
 return `<li><span>${link}<small>${esc(facts)}</small></span><b>${money(p.adjusted)}</b></li>`
}
function market(c){
 const why=c.why
 if(why?.odd)return '<b>No estimate</b><p>The advert describes a kit car, a damaged vehicle or one for parts. Those have no usual price.</p>'
 if(!Number.isFinite(c.estimate))return '<b>Similar vehicles</b>'+comparison(c)+'<p>An estimate needs at least two similar vehicles whose prices agree.</p>'
 const warning=c.rating==='check'?'<p>This is far below the usual price. Look for damage or a mistake in the advert.</p>':''
 return `<b>${c.rating?ratings[c.rating]+' · '+gap(c):'What similar vehicles ask'}</b>${priceRange(c)}${warning}
 <p>From ${num(c.similar)} similar vehicles${why?.scope?' ('+esc(why.scope)+')':''}. Four in five are priced inside the range.</p>
 ${why?.factors.length?`<details class="reasons"><summary>What moves the estimate</summary><p>Compared with the average of those vehicles.</p><ul>${why.factors.map(f=>`<li><span>${esc(f.label)}</span><b>${amount(f.dollars)}</b></li>`).join('')}</ul></details>`:''}
 ${why?.peers.length?`<details class="reasons"><summary>The closest vehicles</summary><p>The amount on the right is what each would ask with this vehicle's age, distance and trim.</p><ul>${why.peers.map(peer).join('')}</ul></details>`:''}`
}
const asking=c=>`<b class="price">${money(c.price)}</b>${drop(c)}`
function overview(c,partial,withAlert){
 const id=c.listing_id,thumb=hasPhoto(c)?` style="--thumb:url(${photoURL(c.photo)})"`:''
 const evidence=partial?'<b>Similar vehicles</b>'+comparison(c):market(c)
 return `<div class="vehicle-view"><div class="overview"><div class="gallery"${thumb}></div><div class="line"><div class="asking">${asking(c)}</div>${mark(id)}</div>
 ${withAlert?'<div class="alert-evidence"><b>Your watch</b><div role="status">Loading the comparison…</div></div>':''}
 <div class="detail-evidence">${evidence}</div><section class="description" aria-label="Description" hidden></section><div class="history">${partial?'':historyLinks(c)}</div></div>
 <div class="facts">${vehicleDetails(partial?{...c,specs:{...(c.transmission&&{Transmission:c.transmission}),...(c.condition&&{Condition:c.condition})}}:c,partial)}</div></div>`
}
async function vehicle(id,withAlert=false,stepped=0){
 if(!stepped)around=currentList()
 // The closest vehicles on an empty Deals page match no watch.
 if(alertState.deals.near?.some(d=>d.listing_id===id))withAlert=false
 const row=around.rows.find(r=>r.listing_id===id)
 openSheet(row?.title||'Vehicle details',row?overview(row,true,withAlert):'<p role="status">Loading vehicle details…</p>')
 dialog.classList.add('wide-view')
 $('#dialog-title').insertAdjacentHTML('afterend',`<p>Trade Me #${esc(id)}</p>`)
 $('#sheet .icon').insertAdjacentHTML('beforebegin',neighbours(id))
 if(stepped){
  const button=$(`#sheet [data-act="step:${stepped}"]:enabled`)
  button?.focus({preventScroll:true})
  // Closing returns to the vehicle last shown, when the list shows it.
  dialog.addEventListener('close',()=>{
   if(!dialog.open)$('#content [data-id="'+CSS.escape(id)+'"] .title')?.focus({preventScroll:true})
  },{once:true,signal:left()})
 }
 ++appState.detailToken
 const request=new AbortController()
 detailRequest=request
 const {signal}=request
 const sheet=$('#sheet')
 // A dashboard refresh can advance detailToken while this sheet remains open.
 const active=()=>dialog.open&&!signal.aborted&&detailRequest===request
 dialog.addEventListener('close',()=>{if(!dialog.open)request.abort()},{signal})
 // The list already names the first photo, so load it beside the details.
 const mounting=import('./gallery.js')
 mounting.catch(()=>{})
 if(hasPhoto(row)){
  const early=largePhoto(row.photo,'high')
  signal.addEventListener('abort',()=>early.removeAttribute('src'))
 }
 const preview=withAlert?api('deals',{listing_id:id},signal).catch(()=>null):null
 let c
 try{
  c=await api('vehicle',{id,scope:scope()},signal)
 }catch(e){
  if(active()){
   sheet.querySelector('form .block').replaceChildren()
   error(e)
  }
  request.abort()
  return
 }
 if(!active()){request.abort();return}
 const link=/^https:\/\/www\.trademe\.co\.nz\//.test(c.url)?c.url:'https://www.trademe.co.nz/a/motors/cars/listing/'+encodeURIComponent(id)
 sheet.querySelector('h2').textContent=c.title
 if(row){
  // Replace only what the row could not know, so nothing blinks.
  sheet.querySelector('.asking').innerHTML=asking(c)
  sheet.querySelector('.detail-evidence').innerHTML=market(c)
  sheet.querySelector('.history').innerHTML=historyLinks(c)
  sheet.querySelector('.facts').innerHTML=vehicleDetails(c)
 }else sheet.querySelector('form .block').innerHTML=overview(c,false,withAlert)
 describeSeller(c)
 sheet.querySelector('form .bar').innerHTML=`<a class="btn primary" target="_blank" rel="noopener noreferrer" href="${esc(link)}">View on Trade Me ${icon('open')}</a>`
 const root=sheet.querySelector('.gallery')
 // The small photo from the list stays until the large one has arrived.
 root.addEventListener('load',()=>{
  root.style.removeProperty('--thumb')
  loadAhead(id,active).catch(()=>{})
 },{capture:true,once:true})
 mounting.then(({mountGallery})=>{
  if(!active())return
  disposeGallery=mountGallery(root,c)
  // Without photos nothing loads first.
  if(!root.isConnected)loadAhead(id,active).catch(()=>{})
 }).catch(()=>{if(active())root.textContent='Photos unavailable'})
 if(preview)preview.then(result=>{
  if(!active())return
  const alert=result?.item
  const current=alert&&alert.listing_id===id&&alert.price===c.price&&result.inventory===c.inventory
  const evidence=sheet.querySelector('.alert-evidence')
  evidence.innerHTML='<b>Your watch</b>'+(current?ruleEvidence(alert):'<p>'+
   (result?'This vehicle has changed and no longer matches.':'Could not load the comparison.')+'</p>'+btn('retry','Reload data'))
 })
}

export { openSheet, vehicle }
