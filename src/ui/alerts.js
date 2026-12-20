import { alertState, appState } from './state.js'
import { api } from './api.js'
import { $, btn, error, esc, icon, money, num } from './view.js'
import { describe } from './filters.js'

const channelNames={email:'Email',discord:'Discord',generic:'Generic webhook'}

async function loadDeals(start=0,signal){
 const generation=++alertState.previewGeneration
 alertState.badgeRequest?.abort()
 try{
  const next=await api('deals',{start},signal)
  if(generation===alertState.previewGeneration&&!signal?.aborted)return next
 }catch(e){if(generation===alertState.previewGeneration)throw e}
}

async function applyBadges(){
 alertState.badgeRequest?.abort()
 const controller=alertState.badgeRequest=new AbortController()
 const snapshot=alertState.deals
 const rows=Array.from(document.querySelectorAll('#results tr[data-id]'))
 let ids=snapshot.items.map(item=>item.listing_id)
 if(rows.length&&snapshot.total>ids.length){
  try{
   const data=await api('deals',{visible:rows.map(r=>r.dataset.id)},controller.signal)
   if(controller.signal.aborted||snapshot!==alertState.deals)return
   if(data.revision!==snapshot.revision){
    const next=await api('deals',{start:0},controller.signal)
    if(controller.signal.aborted||snapshot!==alertState.deals)return
    alertState.deals=next
    return applyBadges()
   }
   ids=data.matches
  }catch(e){if(!controller.signal.aborted)error(e);return}
 }
 alertState.dealIds=new Set(ids)
 syncAlertCount()
 for(const tr of rows){
  const match=tr.querySelector('.match')
  if(!alertState.dealIds.has(tr.dataset.id))match?.remove()
  else if(!match)tr.querySelector('.title').parentElement.insertAdjacentHTML('beforeend',badge(tr.dataset.id))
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

export { applyBadges, badge, channelNames, deliveryNames, loadDeals, review, reviewPager, ruleEvidence }

export function syncAlertCount(){
 const link=$('nav a[href="#alerts"]')
 if(link){
  const badge=link.querySelector('b')
  if(!alertState.deals.total)badge?.remove()
  else if(!badge)link.insertAdjacentHTML('beforeend','<b>'+alertState.deals.total+'</b>')
  else if(badge.textContent!==String(alertState.deals.total))badge.textContent=alertState.deals.total
 }
}
