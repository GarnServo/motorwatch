import { appState, listingState } from './state.js'
import { $, dialog } from './view.js'

export function installNavigation(render){
 let listingReturn
 async function renderRoute(){
  if(appState.view==='listings'){
   const focused=document.activeElement
   listingReturn={top:scrollY,summary:$('#summary')?.scrollTop,action:focused.dataset.act,search:focused.matches('.search input')}
  }
  if(location.hash==='#saved'){listingState.tab='Saved';listingState.page=0}
  const ready=render()
  $('h1').focus()
  window.scrollTo(0,0)
  if(appState.view!=='listings'||!listingReturn||location.hash==='#saved')return
  const {top,summary,action,search}=listingReturn
  const pending=listingState.request
  await ready
  if(appState.view!=='listings'||listingState.request!==pending||document.activeElement!==$('h1'))return
  $('#summary').scrollTop=summary||0
  const target=search?$('.search input'):action?$('#content [data-act="'+CSS.escape(action)+'"]'):null
  target?.focus({preventScroll:true})
  window.scrollTo(0,top)
 }
 window.onhashchange=()=>{
  closeMenu()
  dialog.close()
  if(document.startViewTransition&&matchMedia('(prefers-reduced-motion:no-preference)').matches){
   // A hidden page skips the animation but still renders.
   document.startViewTransition(renderRoute)?.ready.catch(()=>{})
  }else renderRoute()
 }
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
},true)

export { closeMenu, closeSettings }
