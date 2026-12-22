import { address, appState, isWriting, listingState, readAddress, writeAddress } from './state.js'
import { $, dialog } from './view.js'

const views={'/':'listings','/watches':'watches','/activity':'activity','/settings':'settings'}
export function currentView(path=location.pathname){
 return path.startsWith('/watches/')?'editor':views[path]
}
export const openVehicleId=()=>location.pathname==='/'?new URLSearchParams(location.search).get('vehicle'):null

function withoutVehicle(url){
 const next=new URL(url)
 next.searchParams.delete('vehicle')
 return next.pathname+next.search
}

// A vehicle has its own address on top of the list it was opened from.
// Closing it returns to that list instead of adding another entry.
let returning
export function pushVehicle(id){
 const url=new URL(location.href)
 url.searchParams.set('vehicle',id)
 const base=navigation.currentEntry?.getState()?.base??(openVehicleId()?undefined:navigation.currentEntry?.key)
 writeAddress(url.pathname+url.search,true)
 navigation.updateCurrentEntry({state:{base}})
}
// The next vehicle takes the place of the open one, so Back still closes it.
export function replaceVehicle(id){
 const url=new URL(location.href),state=navigation.currentEntry?.getState()
 url.searchParams.set('vehicle',id)
 writeAddress(url.pathname+url.search)
 navigation.updateCurrentEntry({state})
}
export const settled=()=>returning
function leaveVehicle(){
 if((dialog.open&&dialog.classList.contains('wide-view'))||!openVehicleId())return
 const base=navigation.currentEntry?.getState()?.base
 if(base&&navigation.entries().some(entry=>entry.key===base)){
  const clear=()=>{returning=null}
  returning=navigation.traverseTo(base).finished.then(clear,clear)
 }else writeAddress(withoutVehicle(location.href))
}

export function installNavigation({render,openVehicle,unsaved}){
 // Where each visited page was left, by history entry.
 const left=new Map()
 dialog.addEventListener('close',leaveVehicle)
 navigation.addEventListener('navigate',e=>{
  if(isWriting()||!e.canIntercept||e.hashChange||e.formData||e.downloadRequest!=null||e.navigationType==='reload')return
  const to=new URL(e.destination.url),from=new URL(location.href)
  if(!currentView(to.pathname))return
  if(to.pathname!==from.pathname&&unsaved()){
   if(!confirm('Leave without saving this watch?')&&e.cancelable){e.preventDefault();return}
  }
  const samePage=withoutVehicle(to)===withoutVehicle(from)
  const focused=document.activeElement
  if(!samePage)left.set(navigation.currentEntry.key,{
   top:scrollY,summary:$('#summary')?.scrollLeft,
   action:focused.dataset?.act,search:focused.matches?.('.search input')
  })
  const visit=e.navigationType==='traverse'?left.get(e.destination.key):null
  e.intercept({focusReset:'manual',scroll:'manual',async handler(){
   closeMenu()
   const id=openVehicleId()
   // Another dialog may have opened since the vehicle closed. It stays.
   if(!id&&dialog.open&&(!samePage||dialog.classList.contains('wide-view')))dialog.close()
   if(!samePage){
    if(to.pathname==='/')readAddress(to.search)
    const show=()=>arrive(to.pathname===from.pathname,visit)
    // A section of the same page changes at once.
    if(to.pathname!==from.pathname&&document.startViewTransition&&!document.hidden&&matchMedia('(prefers-reduced-motion:no-preference)').matches){
     const transition=document.startViewTransition(show)
     // Another visit can replace this one before it has been drawn.
     transition.ready.catch(()=>{})
     await transition.updateCallbackDone
    }else await show()
   }
   if(id)openVehicle(id)
  }})
 })
 async function arrive(sameView,visit){
  const pressed=sameView&&document.activeElement.closest?.('a[href]')?.getAttribute('href')
  const ready=render()
  if(!pressed||visit)$('h1').focus({preventScroll:true})
  if(!sameView)window.scrollTo(0,0)
  if(!visit||appState.view!=='listings')return
  const pending=listingState.request
  // Do not hold the transition while rows load.
  Promise.resolve(ready).then(()=>{
   if(appState.view!=='listings'||listingState.request!==pending||document.activeElement!==$('h1'))return
   if($('#summary'))$('#summary').scrollLeft=visit.summary||0
   const target=visit.search?$('.search input'):visit.action?$('#content [data-act="'+CSS.escape(visit.action)+'"]'):null
   target?.focus({preventScroll:true})
   window.scrollTo(0,visit.top)
  })
 }
 window.addEventListener('beforeunload',e=>{if(unsaved())e.preventDefault()})
 // Record a remembered vehicle type in the address of a bare visit.
 if(location.pathname==='/'&&!location.search)writeAddress(address())
}

const mainNav=$('#navigation')
const mobileNav=matchMedia('(max-width:809px)')
export function closeMenu(){
 if(mainNav.matches(':popover-open'))mainNav.hidePopover()
}
function syncNavigation(){
 closeMenu()
 mainNav.popover=mobileNav.matches?'auto':null
}
mainNav.addEventListener('beforetoggle',e=>{
 if(e.newState!=='open'||CSS.supports('top:anchor(--menu-bar bottom)'))return
 // Without CSS anchors the top layer needs a document-relative offset.
 const bottom=mainNav.parentElement.getBoundingClientRect().bottom+scrollY
 mainNav.style.setProperty('--menu-top',bottom+5+'px')
})
mobileNav.addEventListener('change',syncNavigation)
syncNavigation()
document.addEventListener('error',e=>{
 if(e.target.matches?.('img.thumb'))e.target.parentElement.textContent='No photo'
},true)
