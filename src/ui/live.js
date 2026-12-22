import { api } from './api.js'
import { money } from './view.js'

// One tab holds the event stream and passes updates to the others. Browsers
// allow six connections per site, so a stream per tab would soon block them all.
export function listen(receive,lost){
 const channel=new BroadcastChannel('motorwatch')
 channel.onmessage=({data})=>data.lost?lost():receive(data.state,false)
 navigator.locks.request('motorwatch-events',()=>new Promise(()=>{
  function open(){
   const source=new EventSource('/api/events')
   source.onmessage=e=>{
    const state=JSON.parse(e.data)
    channel.postMessage({state})
    receive(state,true)
   }
   source.onerror=()=>{
    channel.postMessage({lost:true})
    lost()
    // The browser reconnects by itself, except after a refusal.
    if(source.readyState===2)setTimeout(open,3000)
   }
  }
  open()
 }))
}

const key='motorwatch.desktop'
function stored(){
 try{return JSON.parse(localStorage.getItem(key))}catch{return null}
}
export const desktopAlerts=()=>globalThis.Notification?.permission==='granted'&&!!stored()
const mark=item=>item.listing_id+':'+item.price

// Start from what is already there, so turning this on does not announce it.
export async function setDesktopAlerts(on){
 if(!on){localStorage.removeItem(key);return false}
 if(await Notification.requestPermission()!=='granted')
  throw Error('This browser blocks notifications from Motorwatch. Allow them in the site settings.')
 const {items}=await api('deals',{start:0})
 localStorage.setItem(key,JSON.stringify(items.map(mark)))
 return true
}
export async function announce(){
 if(!desktopAlerts())return
 const seen=new Set(stored())
 const {items}=await api('deals',{start:0})
 const fresh=items.filter(item=>!seen.has(mark(item)))
 if(!fresh.length)return
 localStorage.setItem(key,JSON.stringify([...items.map(mark),...seen].slice(0,1000)))
 const [first]=fresh
 const notice=new Notification(fresh.length===1?first.title:fresh.length+' new matches',{
  tag:'motorwatch-deals',
  body:fresh.length===1?[money(first.price),first.comparisons>=2&&first.discount>0&&first.discount.toFixed(0)+'% below similar vehicles',first.filter].filter(Boolean).join(' · ')
   :fresh.slice(0,3).map(item=>item.title+' · '+money(item.price)).join('\n')
 })
 notice.onclick=()=>{
  window.focus()
  navigation.navigate(fresh.length===1?'/?tab=deals&vehicle='+encodeURIComponent(first.listing_id):'/?tab=deals')
  notice.close()
 }
}
