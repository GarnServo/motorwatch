import { appState, saved } from './state.js'

export function setText(element,value){
 if(element.textContent!==value)element.textContent=value
}

// Newly created nodes need insertion. Move connected rows without losing focus.
export function placeBefore(parent,child,before){
 if(child.parentNode===parent&&parent.moveBefore)parent.moveBefore(child,before)
 else {
  const focused=child.contains(document.activeElement)?document.activeElement:null
  parent.insertBefore(child,before)
  focused?.focus({preventScroll:true})
 }
}

const $=s=>document.querySelector(s)
const esc=v=>String(v??'').replace(/[&<>"']/g,c=>'&#'+c.charCodeAt(0)+';')
const numbersNZ=new Intl.NumberFormat('en-NZ')
const numericOrder=new Intl.Collator('en',{numeric:true})
const dateOptions={day:'numeric',month:'short',year:'numeric'}
const dateNZ=new Intl.DateTimeFormat('en-NZ',dateOptions)
const dateTimeNZ=new Intl.DateTimeFormat('en-NZ',{...dateOptions,hour:'2-digit',minute:'2-digit'})
const num=n=>n==null?'—':numbersNZ.format(n)
const money=n=>n?'$'+num(Math.round(n)):'—'
function date(v,time=false,markup=false){
 if(!v)return '—'
 const value=new Date(v)
 if(Number.isNaN(value.getTime()))return 'Invalid Date'
 const label=(time?dateTimeNZ:dateNZ).format(value)
 return markup?`<time datetime="${value.toISOString()}">${esc(label)}</time>`:label
}
const timestamp=(value,time)=>date(value,time,true)
const shortNZ=new Intl.DateTimeFormat('en-NZ',{day:'numeric',month:'short',hour:'numeric',minute:'2-digit'})
// A recent time without its year.
function recent(value){
 const at=new Date(value)
 return at.getFullYear()===new Date().getFullYear()?`<time datetime="${at.toISOString()}">${shortNZ.format(at)}</time>`:timestamp(value,true)
}
const paths={
 ai:'M4 7h6v10H4zM10 10h5m-5 4h5m0-9v14m0-7h6',
 listings:'M3 6h18M3 12h18M3 18h18',watches:'M2 12q10-14 20 0-10 14-20 0M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
 saved:'M6 3h12v18l-6-4-6 4z',
 alerts:'M18 9a6 6 0 1 0-12 0q0 6-3 8h18q-3-2-3-8M10 20q2 3 4 0',
 searches:'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6',
 activity:'M2 12h5l3-9 4 18 3-9h5',
 settings:'M3 7h4m4 0h10M3 17h10m4 0h4M11 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M17 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0',
 run:'M20 10a8 8 0 1 0-2 8M20 4v6h-6',
 fullscreen:'M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6',fit:'M9 3v6H3m18 0h-6V3m0 18v-6h6M3 15h6v6',
 previous:'M15 5l-7 7 7 7',next:'M9 5l7 7-7 7',minus:'M5 12h14',
 expand:'M4 10V4h6m4 0h6v6m0 4v6h-6m-4 0H4v-6',
 plus:'M5 12h14M12 5v14',close:'M6 6l12 12M6 18 18 6',
 mail:'M3 5h18v14H3zM3 6l9 7 9-7',open:'M6 18 19 5M7 5h12v12'
}
const icon=k=>`<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><path d="${paths[k]}"/></svg>`
const pages={listings:'Vehicles',watches:'Watches',activity:'Activity',settings:'Settings'}
const btn=(id,text,i='',cls='')=>`<button type="button" class="${cls}" data-act="${id}">${i?icon(i):''}${text}</button>`
const content=$('#content'),dialog=$('dialog')

function persist(key,value){
 try{localStorage.setItem(key,JSON.stringify(value))}
 catch{
  const warning='Browser storage unavailable. Changes may be lost on reload.'
  $(dialog.open?'dialog .error':'#notice').textContent=warning
 }
}

const mark=id=>`<button class="icon ${saved.has(id)?'on':''}" aria-label="Save listing ${esc(id)}" aria-pressed="${saved.has(id)}" data-act="save:${esc(id)}">${icon('saved')}</button>`

function listingFocus(index,selector){
 const rows=document.querySelectorAll('#results tbody tr')
 return rows[Math.min(index,rows.length-1)]?.querySelector(selector)||$('.tabs [aria-current]')||$('h1')
}

function error(e){
 if(dialog.open){$('dialog .error').textContent=e.message;$('dialog .error').scrollIntoView({block:'nearest'});return}
 $('#notice').innerHTML='<span>'+esc(e.message==='Failed to fetch'?'Cannot reach Motorwatch. Check the local service.':e.message)+'</span>'+btn('retry','Reload data')
 if(!appState.config){content.textContent='';$('#health').textContent='Disconnected'}
}

const clock=s=>[s?.hour??18,s?.minute??0].map(n=>String(n).padStart(2,'0')).join(':')
const relative=new Intl.RelativeTimeFormat('en-NZ',{numeric:'auto',style:'short'})
function ago(value){
 const seconds=(new Date(value)-Date.now())/1000
 const [unit,size]=[['day',86400],['hour',3600],['minute',60]].find(([,n])=>Math.abs(seconds)>=n)||['minute',60]
 return relative.format(Math.round(seconds/size),unit)
}

const empty=t=>'<div class="empty">'+t+'</div>'


const modelKey=c=>c.marketKey??=([c.make,c.model].map(s=>(s||'').toUpperCase()).join(' ').trim()||'Unknown model')
// Market names are stored in capitals. Codes such as BMW, GT-R and MX-5 stay so.
const shortNames=new Set(['KIA','RAM','FIT','KEI','ACE','VAN','BEE','AIR','ONE'])
const readable=part=>/\d/.test(part)||part==='CFMOTO'||(part.length<4&&!shortNames.has(part))?part:part.charAt(0)+part.slice(1).toLowerCase()
const modelLabel=c=>modelKey(c).replace(/^BMW I(\d)/,'BMW i$1').split(' ').map(word=>/[a-z]/.test(word)?word:word.split('-').map(readable).join('-')).join(' ')
// A browser drops a click when its target is replaced between press and release.
// Updates wait for this promise, which is missing while nothing is pressed.
let press
export const held=()=>press?.promise
document.addEventListener('pointerdown',e=>{if(e.button===0)press??=Promise.withResolvers()},true)
// The click follows the release directly, so let it go first.
function release(){
 const ended=press
 setTimeout(()=>{
  ended?.resolve()
  if(press===ended)press=null
 })
}
document.addEventListener('pointerup',release,true)
document.addEventListener('pointercancel',release,true)
// Elements lose focus too, but those events do not reach the window.
window.addEventListener('blur',release)
export const photoURL=(file,large)=>`https://trademe.tmcdn.co.nz/photoserver/${large?'1024sq':'352x264c'}/${file}`
function photo(c,large=false,first=false){
 return /^\d+\.jpg$/.test(c.photo)?`<img class="${large?'hero':'thumb'}" alt="${large?esc(c.title):''}" loading="${large||first?'eager':'lazy'}" decoding="async" ${large?'':'width="352" height="264"'} referrerpolicy="no-referrer" src="${photoURL(c.photo,large)}">`:''
}

// How long to wait before loading a photo that may be next. Null means never.
export function preloadDelay(){
 const network=navigator.connection
 if(network?.saveData||network?.effectiveType?.endsWith('2g')||navigator.deviceMemory===1)return null
 // A slower connection gets more time to settle before low-priority work.
 return network?.effectiveType==='3g'?350:120
}

export const ratings={check:'Unusually cheap',great:'Great price',good:'Good price',fair:'Fair price',above:'Above usual',high:'High price'}
export const isDeal=c=>['check','great','good'].includes(c.rating)
export const usual=c=>Number.isFinite(c.estimate)?`Usual ${money(c.low)}–${money(c.high)}`:''
export function gap(c){
 const delta=c.price-c.estimate
 return delta?money(Math.abs(delta))+(delta<0?' below':' above'):'at its estimate'
}
function comparison(c){
 const range=usual(c)?`<small>${usual(c)}</small>`:''
 if(c.expired_at)return '<small>'+(c.relisted_as?'Likely relisted':'Expired')+'</small>'+range
 if(c.listed_as==='auctions')return '<small>Auction</small>'+range
 if(!c.price)return '<small>Unpriced</small>'+range
 if(!range)return '<small>Too few similar to compare</small>'
 return `<small class="${isDeal(c)?'saving':''}">${ratings[c.rating]} · ${gap(c)}</small>${range}`
}

const drop=c=>c.dropped&&!c.expired_at&&c.listed_as!=='auctions'?`<span class="dropped">Down ${money(c.dropped)}</span>`:''

const submit=text=>'<button class="primary">'+text+'</button>'
function field(label,key,value='',type='number',attr=''){
 return `<label>${label}<input type="${type}" name="${key}" value="${esc(value)}" ${type==='number'&&!attr.includes('min=')?'min="0"':''} ${attr}></label>`
}

function historyLinks(c){
 const related=c.related
 if(!related.length)return ''
 return '<div class="history"><h3>Likely relistings</h3><p>Matched by number plate, photo, or similar mileage and price. Identity is estimated.</p>'+related.map(r=>btn('car:'+esc(r.listing_id),esc('#'+r.listing_id)+' · '+money(r.price)+' · '+timestamp(r.date_scraped))).join('')+'</div>'
}

export { $, ago, btn, clock, comparison, content, dialog, drop, empty, error, esc, field, historyLinks, icon, listingFocus, mark, modelLabel, money, num, numericOrder, pages, persist, photo, recent, submit, timestamp }
