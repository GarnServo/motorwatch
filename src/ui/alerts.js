import { alertState, appState } from './state.js'
import { api } from './api.js'
import { $, btn, error, esc, icon, money, num } from './view.js'
import { describe } from './filters.js'

const channelNames={email:'Email',discord:'Discord',generic:'Generic webhook'}

let expiryTimer, redrawAlerts
const expiresAt=preview=>Number.isFinite(preview.expires)?preview.expires*1000:Infinity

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
 const summary=location.hash!=='#alerts'
 const generation=++alertState.previewGeneration
 try{
  const next=await api('deals',summary?{summary:true}:{start},signal)
  if(generation===alertState.previewGeneration&&!signal?.aborted&&accept()){
   alertState.deals=next
   alertState.reviewReady=!summary&&location.hash==='#alerts'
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
    if(location.hash!=='#alerts'&&await loadDeals(0,signal))await applyBadges()
    return
   }
   return new Set(data.matches)
  }catch(e){
   if(!signal.aborted)error(e)
  }
 }
}
const badge=id=>btn('evidence:'+esc(id),'Alert ready '+icon('open'),'','match')

function deliveryNames(){
 return Object.keys(channelNames).filter(k=>appState.channels[k]?.enabled&&(!alertState.deals.total||alertState.deals.channels.includes(k))).map(k=>channelNames[k])
}
function ruleEvidence(d){
 const rule=d.comparisonRule||d.filter
 const evidence=Number.isFinite(d.median)&&d.comparisons>=2&&Number.isFinite(d.discount)
 return `<div class="deal-evidence"><b>${money(d.price)} asking</b>${evidence?`<span>${money(d.median)} median</span><span class="saving">${money(d.median-d.price)} below (${d.discount.toFixed(1)}%)</span>`:''}</div>
 <small>${evidence?num(d.comparisons)+' other vehicles · '+esc([rule,describe(appState.config.alerts.find(f=>f.name===rule)?.attributes)].filter(Boolean).join(' · ')) :d.comparisons===0?'All matching listings':'Comparison unavailable'}</small>`
}
function review(d){
 const channels=d.channels.map(k=>channelNames[k]||k).join(' + ')
 return `<div class="block line review"><div><small>${esc([d.filter,channels].filter(Boolean).join(' · '))}</small>
 <h3>${esc(d.title||d.listing_id)}</h3>${ruleEvidence(d)}</div>
 ${btn('car:'+esc(d.listing_id),'Review')}</div>`
}
function reviewPager(){
 const nav=(n,label)=>btn('review:'+n,label)
 return '<div class="pager">'+(alertState.reviewStart?nav(alertState.reviewStart-50,'Previous'):'')+(alertState.reviewStart+1)+'–'+(alertState.reviewStart+alertState.deals.items.length)+' of '+alertState.deals.total+(alertState.reviewStart+50<alertState.deals.total?nav(alertState.reviewStart+50,'Next'):'')+'</div>'
}

export { applyBadges, channelNames, deliveryNames, loadDeals, review, reviewPager, ruleEvidence }

export function syncAlertCount(){
 const link=$('nav a[href="#alerts"]')
 if(link){
  const badge=link.querySelector('b')
  if(!alertState.deals.total)badge?.remove()
  else if(!badge)link.insertAdjacentHTML('beforeend','<b>'+alertState.deals.total+'</b>')
  else if(badge.textContent!==String(alertState.deals.total))badge.textContent=alertState.deals.total
 }
}
