import { alertState, appState, listingState } from './state.js'
import { api } from './api.js'
import { $, ago, btn, error, esc, icon, mark, money, num, photo } from './view.js'
import { describe } from './filters.js'

const channelNames={email:'Email',discord:'Discord',generic:'Webhook'}

let expiryTimer, redrawAlerts
const expiresAt=preview=>Number.isFinite(preview.expires)?preview.expires*1000:Infinity
const reviewing=()=>location.pathname==='/'&&listingState.section==='deals'

export function watchAlertExpiry(redraw){
 redrawAlerts=redraw
}

function scheduleExpiry(preview){
 clearTimeout(expiryTimer)
 const remaining=expiresAt(preview)-Date.now()
 if(!Number.isFinite(remaining))return
 expiryTimer=setTimeout(async()=>{
  if(alertState.deals!==preview)return
  if(Date.now()<expiresAt(preview)){scheduleExpiry(preview);return}
  alertState.badges?.controller.abort()
  alertState.badges=null
  for(const badge of document.querySelectorAll('#results .match'))badge.remove()
  try{
   if(await loadDeals(alertState.reviewStart))await redrawAlerts?.()
  }catch(e){error(e)}
 },Math.min(2147483647,remaining>0?remaining:250))
}

async function loadDeals(start=0,signal,accept=()=>true){
 const summary=!reviewing()
 const generation=++alertState.previewGeneration
 try{
  const next=await api('deals',summary?{summary:true}:{start},signal)
  if(generation===alertState.previewGeneration&&!signal?.aborted&&accept()){
   alertState.deals=next
   alertState.reviewReady=!summary&&reviewing()
   alertState.reviewStart=next.start
   syncAlertCount()
   scheduleExpiry(next)
   return next
  }
 }catch(e){if(generation===alertState.previewGeneration&&accept())throw e}
}

async function applyBadges(){
 const snapshot=alertState.deals
 const rows=Array.from(document.querySelectorAll('#results tr[data-id]'))
 const visible=rows.map(r=>r.dataset.id).sort()
 const key=JSON.stringify([snapshot.revision,visible])
 let badges=alertState.badges
 if(badges?.key!==key||Date.now()>=badges.expires){
  badges?.controller.abort()
  const controller=new AbortController()
  badges=alertState.badges={key,controller,expires:Math.min(Date.now()+60000,expiresAt(snapshot)),ready:findBadges(controller.signal)}
 }
 const ids=await badges.ready
 if(alertState.badges!==badges)return
 if(!ids||snapshot.revision!==alertState.deals.revision||Date.now()>=expiresAt(alertState.deals)){
  alertState.badges=null
  return
 }
 for(const tr of rows){
  const match=tr.querySelector('.match')
  if(!ids.has(tr.dataset.id))match?.remove()
  else if(!match)tr.querySelector('.title').parentElement.insertAdjacentHTML('beforeend',badge(tr.dataset.id))
 }

 async function findBadges(signal){
  if(!visible.length||!snapshot.revision||snapshot.total===snapshot.items.length){
   return new Set(snapshot.items.map(item=>item.listing_id))
  }
  try{
   const data=await api('deals',{visible},signal)
   if(signal.aborted||snapshot.revision!==alertState.deals.revision)return
   if(data.revision!==snapshot.revision){
    if(!reviewing()&&await loadDeals(0,signal))await applyBadges()
    return
   }
   return new Set(data.matches)
  }catch(e){
   if(!signal.aborted)error(e)
  }
 }
}
const badge=id=>btn('evidence:'+esc(id),'Matches a watch '+icon('open'),'','match')

function deliveryNames(){
 return Object.keys(channelNames).filter(k=>appState.channels[k]?.enabled&&(!alertState.deals.waiting||alertState.deals.channels.includes(k))).map(k=>channelNames[k])
}
function ruleEvidence(d){
 const rule=d.comparisonRule||d.filter
 const evidence=Number.isFinite(d.median)&&d.comparisons>=2&&Number.isFinite(d.discount)
 const attributes=appState.config.watches.find(w=>w.name===rule)?.filter?.attributes
 return `<div class="deal-evidence"><b>${money(d.price)}</b>${evidence?`<span class="saving">${money(d.median-d.price)} below (${d.discount.toFixed(1)}%)</span><span>${money(d.median)} median</span>`:''}</div>
 <small>${evidence?'Compared with '+num(d.comparisons)+' other vehicles · '+esc([rule,describe(attributes)].filter(Boolean).join(' · ')) :d.comparisons===0?'Every new listing · '+esc(rule):'Comparison unavailable'}</small>`
}
// Why a vehicle that is cheaper than similar ones is still not a deal.
function shortfall(d){
 const {name,alert:a={}}=appState.config.watches.find(w=>w.name===d.comparisonRule)||{}
 return a.min_discount>d.discount?name+' asks for '+a.min_discount+'%':'Found more than '+(a.days_back||3)+' days ago'
}
function review(d){
 const id=esc(d.listing_id)
 const channels=(d.channels||[]).map(k=>channelNames[k]||k).join(' + ')
 const facts=[d.kilometres!=null&&num(d.kilometres)+' km',d.location,d.date_scraped&&'found '+ago(d.date_scraped),d.filter!==d.comparisonRule&&d.filter].filter(Boolean).join(' · ')
 return `<div class="deal" data-id="${id}"><div class="picture">${photo(d)||'<span>No photo</span>'}</div>
 <div><a class="title" href="/?tab=deals&amp;vehicle=${id}" data-act="evidence:${id}">${esc(d.title||d.listing_id)}</a>${facts?`<small>${esc(facts)}</small>`:''}${ruleEvidence(d)}</div>
 ${alertState.deals.total?`<span class="tag ${channels?'good':''}">${channels?'To send · '+esc(channels):d.sent?'Sent':'Not sent'}</span>`:`<span class="missed">${esc(shortfall(d))}</span>`}${mark(d.listing_id)}</div>`
}
function reviewPager(){
 const {reviewStart,deals}=alertState
 const nav=(n,label)=>btn('review:'+n,label)
 return '<div class="pager"><span>'+(reviewStart+1)+'–'+(reviewStart+deals.items.length)+' of '+deals.total+'</span>'+(reviewStart?nav(reviewStart-50,'Previous'):'')+(reviewStart+50<deals.total?nav(reviewStart+50,'Next'):'')+'</div>'
}

export { applyBadges, channelNames, deliveryNames, loadDeals, review, reviewPager, reviewing, ruleEvidence }

function count(element,value,label){
 let badge=element.querySelector('b')
 if(!value){badge?.remove();return}
 if(!badge){
  badge=document.createElement('b')
  element.append(badge)
 }
 if(badge.textContent!==String(value))badge.textContent=value
 if(label)badge.title=label
}
export function syncAlertCount(){
 const {total,waiting}=alertState.deals
 const link=$('nav a[href="/"]')
 if(link)count(link,waiting,'Matches waiting to be sent')
 const tab=$('.tabs [data-section=deals]')
 if(tab)count(tab,total)
}
