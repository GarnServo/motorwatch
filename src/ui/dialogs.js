import { marketPeek } from './markets.js'
import { $, btn, comparison, dialog, error, esc, historyLinks, icon, listingFocus, mark, modelLabel, money, num, timestamp } from './view.js'
import { alertState, appState, scope } from './state.js'
import { api } from './api.js'
import { ruleEvidence } from './alerts.js'

let disposeGallery,detailRequest
// `look` is 'compact' for a short question.
function openSheet(title,body,actions='',submit,look=''){
 detailRequest?.abort()
 detailRequest=null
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
 }else sheet.innerHTML=`<div class="block line"><h2 id="dialog-title" tabindex="-1">${esc(title)}</h2><button class="icon" aria-label="Close" data-act="close">${icon('close')}</button></div>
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

function vehicleDetails(c){
 const specs=c.specs||{}
 const bike=c.vehicle_type==='motorcycle'||(!c.vehicle_type&&c.url?.startsWith('https://www.trademe.co.nz/a/motors/motorbikes/motorbikes/'))
 const fields=new Map([
  ['Kilometres',c.kilometres==null?null:num(c.kilometres)+' km'],
  ...(bike?[['Style',c.style],['LAMS approved',({yes:'Yes',no:'No'})[c.lams]||'Unknown'],['Engine hours',c.engine_hours==null?null:num(c.engine_hours)]]
   :[['Transmission',null],['Body style',null],['Seats',null],['Doors',null]]),
  ['Fuel type',c.fuel],['Engine size',c.engine],['Number plate',null],['Year',c.year],
  ['Exterior colour',null],['Cylinders',null],['Import history',null],
  ['Registration expires',null],['WoF expires',null]
 ])
 for(const [key,value] of Object.entries(specs))fields.set(key,value)
 if(bike&&c.canonical_model&&c.canonical_model!==c.model)fields.set('Model used for comparisons',c.canonical_model)
 const cells=items=>[...items].map(([label,value,isTime])=>`<div><dt>${esc(label)}</dt><dd>${isTime?timestamp(value,true):value?esc(value):'<span>Not listed</span>'}</dd></div>`).join('')
 const listing=[['Location',c.location],['Type',c.listed_as==='auctions'?'Auction':c.listed_as==='classifieds'?'Classified':null],['Status',c.expired_at?'Expired':'Active'],['First seen',c.date_scraped,true],['Last seen',c.last_seen||c.date_scraped,true]]
 return `<h3>Vehicle details</h3><dl class="specifications">${cells(fields)}</dl>
 <h3>Listing history</h3><dl class="specifications">${cells(listing)}</dl>`
}
async function vehicle(id,withAlert=false){
 // The closest vehicles on an empty Deals page match no watch.
 if(alertState.deals.near?.some(d=>d.listing_id===id))withAlert=false
 openSheet('Vehicle details','<p role="status">Loading vehicle details…</p>')
 dialog.classList.add('wide-view')
 ++appState.detailToken
 const request=new AbortController()
 detailRequest=request
 const {signal}=request
 const sheet=$('#sheet')
 // A dashboard refresh can advance detailToken while this sheet remains open.
 const active=()=>dialog.open&&!signal.aborted&&detailRequest===request
 dialog.addEventListener('close',()=>{if(!dialog.open)request.abort()},{signal})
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
 const explanation=withAlert?'<div class="alert-evidence"><b>Your watch</b><div role="status">Loading the comparison…</div></div>':''
 const link=/^https:\/\/www\.trademe\.co\.nz\//.test(c.url)?c.url:'https://www.trademe.co.nz/a/motors/cars/listing/'+encodeURIComponent(id)
 const gallery=[c.photo,...(Array.isArray(c.photos)?c.photos:[])].some(f=>typeof f==='string'&&/^\d+\.jpg$/.test(f))
 sheet.querySelector('h2').textContent=c.title
 sheet.querySelector('form .block').innerHTML=`<div class="vehicle-view"><div class="overview">${gallery?'<div class="gallery"></div>':''}<div class="line"><b class="price">${money(c.price)}</b>${mark(id)}</div>
 ${explanation}
 <div class="detail-evidence"><b>Active ${esc(modelLabel(c))} market</b>${comparison(c)}
 ${Number.isFinite(c.delta)&&c.priced?`<p>${num(c.priced)} priced listings, including this vehicle. Watches exclude it and may use a different group.</p>`:''}</div><p>Trade Me #${esc(id)}</p>${historyLinks(c)}</div>
 <div class="facts">${vehicleDetails(c)}</div></div>`
 sheet.querySelector('form .bar').innerHTML=`<a class="btn primary" target="_blank" rel="noopener noreferrer" href="${esc(link)}">View on Trade Me ${icon('open')}</a>`
 const root=sheet.querySelector('.gallery')
 if(root)import('./gallery.js').then(({mountGallery})=>{
  if(active())disposeGallery=mountGallery(root,c)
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
