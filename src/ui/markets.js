import { $, error, esc, modelLabel, money, num, photo, placeBefore } from './view.js'
import { api } from './api.js'
import { listingState, scope } from './state.js'

// One docked card. Pointer movement selects the nearest price on the client.
const marketPeek=(()=>{
 const pop=document.createElement('div')
 pop.id='market-peek'
 pop.setAttribute('role','group')
 pop.setAttribute('aria-label','Listing preview')
 pop.hidden=true
 pop.innerHTML=`<div class="peek-info"></div><div class="peek-actions">
 <button type="button" aria-label="Previous listing">←</button><small></small>
 <button type="button" aria-label="Next listing">→</button>
 <button type="button" class="peek-open">View listing</button></div>`
 document.body.append(pop)
 const info=pop.firstElementChild
 info.innerHTML='<div class="peek-photo"></div><div><strong></strong><p></p><b></b> <small></small></div>'
 const thumb=info.firstElementChild
 const [name,specs,price,discount]=info.lastElementChild.children
 const counter=pop.querySelector('.peek-actions small')
 const [prev,next,open]=pop.querySelectorAll('button')
 let active,point,leaveTimer,photoTimer,frame,locked=false,drag=null,rect,target
 let cache,latestX
 function cancelMove(){
  cancelAnimationFrame(frame)
  frame=null
 }
 function hide(){
  clearTimeout(leaveTimer)
  clearTimeout(photoTimer)
  cancelMove()
  active?.classList.remove('exploring')
  active=point=drag=target=null
  locked=false
  pop.hidden=true
 }
 function reset(){
  hide()
  cache?.controller.abort()
  cache=null
 }
 function dock(){
  const width=pop.offsetWidth,height=pop.offsetHeight
  const left=Math.max(8,Math.min(rect.left+(rect.width-width)/2,document.documentElement.clientWidth-width-8))
  const above=rect.top>height+20||rect.top>innerHeight-rect.bottom
  const y=above?rect.top-height-18:rect.bottom+18
  pop.style.left=left+'px'
  pop.style.top=Math.max(8,Math.min(y,innerHeight-height-8))+'px'
 }
 function highlight(bin){
  active.style.setProperty('--point',bin*100/1024+'%')
  active.classList.add('exploring')
 }
 function paint(c){
  if(point===c)return
  point=c
  open.dataset.act='car:'+c.listing_id
  const details=[c.kilometres!=null?num(c.kilometres)+' km':'',c.transmission,c.location].filter(Boolean).join(' · ')
  const delta=!Number.isFinite(c.delta)?'Too few similar to compare':c.delta===0?'At its estimate':money(Math.abs(c.delta))+(c.delta<0?' below':' above')+' its estimate'
  name.textContent=c.title||'Listing #'+c.listing_id
  specs.textContent=details
  price.textContent=money(c.price)
  discount.textContent=delta
  discount.classList.toggle('saving',c.delta<0)
  counter.textContent=(c.rank+1)+' / '+c.total
  prev.disabled=!c.rank
  next.disabled=c.rank===c.total-1
  active.setAttribute('aria-valuenow',c.rank+1)
  active.setAttribute('aria-valuetext',[name.textContent,price.textContent,details,delta].join(', '))
  // Skip remote image requests for points crossed during a fast sweep.
  clearTimeout(photoTimer)
  thumb.replaceChildren()
  if(c.photo)photoTimer=setTimeout(()=>{thumb.innerHTML=photo(c,false,true)},75)
  if(target.rank!=null)highlight(c.bin)
  if(pop.hidden){
   pop.hidden=false
   dock()
  }
 }
 // Retain only the current chart and one extra window for dense clusters.
 async function fetchPoints(state,rank){
  state.loading=true
  try{
   const query=rank==null?{overview:true}:{window:true,rank}
   const rows=await api('point',{key:state.track.closest('.market').marketKey,scope:scope(),...query},state.controller.signal)
   if(cache!==state)return
   if(rank==null){
    for(const row of rows){
     if(!state.bins.has(row.bin))state.bins.set(row.bin,row)
     state.ranks.set(row.rank,row)
    }
    state.ready=true
   }else{
    state.extra=new Map(rows.map(row=>[row.rank,row]))
    if(!state.extra.has(rank))throw Error('Market changed. Reload listings.')
   }
   state.loading=false
   if(active===state.track)resolve()
  }catch(e){
   if(cache!==state)return
   reset()
   if(e.name!=='AbortError')error(e)
  }
 }
 function resolve(){
  if(!cache.ready)return
  if(target.bin!=null){
   const c=cache.bins.get(target.bin)
   if(c)paint(c)
   else reset()
   return
  }
  const c=cache.ranks.get(target.rank)||cache.extra.get(target.rank)
  if(c)paint(c)
  else if(!cache.loading)fetchPoints(cache,target.rank)
 }
 function select(track,value){
  if(active!==track){
   hide()
   active=track
   rect=track.getBoundingClientRect()
  }
  clearTimeout(leaveTimer)
  if(target&&value.bin===target.bin&&value.rank===target.rank)return
  target=value
  if(value.bin!=null)highlight(value.bin)
  if(cache?.track!==track){
   cache?.controller.abort()
   cache={track,controller:new AbortController(),bins:new Map(),ranks:new Map(),extra:new Map()}
   fetchPoints(cache)
  }else resolve()
 }
 function step(d){
  if(point)select(active,{rank:Math.max(0,Math.min(point.total-1,(target.rank??point.rank)+d))})
 }
 function inspect(track,x){
  const r=track===active?rect:track.getBoundingClientRect()
  const value=1024*(x-r.left)/r.width
  const bins=track.bins
  let lo=0,hi=bins.length-1
  while(lo<hi){
   const mid=(lo+hi)>>1
   if(value>(bins[mid]+bins[mid+1])/2)lo=mid+1
   else hi=mid
  }
  select(track,{bin:bins[lo]})
 }
 function leave(){
  if(!locked&&active)leaveTimer=setTimeout(hide,220)
 }
 function bind(track,bins){
  track.bins=bins
  track.onpointerdown=e=>{
   if(e.button!==0)return
   cancelMove()
   inspect(track,e.clientX)
   locked=true
   drag=e.pointerId
   track.setPointerCapture(drag)
  }
  track.onpointermove=e=>{
   if(e.pointerId!==drag&&(e.pointerType!=='mouse'||locked))return
   latestX=e.clientX
   if(frame==null)frame=requestAnimationFrame(()=>{
    frame=null
    inspect(track,latestX)
   })
  }
  track.onlostpointercapture=()=>{drag=null}
  track.onpointerup=e=>{
   if(drag!==e.pointerId)return
   cancelMove()
   inspect(track,e.clientX)
   drag=null
  }
  track.onpointercancel=hide
  track.onpointerleave=()=>{
   if(drag==null){cancelMove();leave()}
  }
  track.onpointerenter=e=>{
   if(e.pointerType==='mouse'&&!locked)inspect(track,e.clientX)
  }
  track.onfocus=()=>{
   if(track.matches(':focus-visible')&&active!==track)select(track,{rank:+track.getAttribute('aria-valuenow')-1})
  }
  track.onkeydown=e=>{
   const k=e.key
   if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','Enter',' '].includes(k))return
   e.preventDefault()
   const max=+track.getAttribute('aria-valuemax')-1
   const rank=(active===track?target?.rank:null)??(+track.getAttribute('aria-valuenow')-1)
   if(k==='Enter'||k===' '){
    if(active===track&&point)open.click()
    else select(track,{rank})
    return
   }
   const d=k==='ArrowRight'||k==='ArrowUp'?1:-1
   select(track,{rank:k==='Home'?0:k==='End'?max:Math.max(0,Math.min(max,rank+d))})
   locked=true
  }
 }
 prev.onclick=()=>step(-1)
 next.onclick=()=>step(1)
 open.onclick=hide
 pop.onpointerenter=()=>clearTimeout(leaveTimer)
 pop.onkeydown=e=>{
  if(e.key==='ArrowLeft'||e.key==='ArrowRight'){
   e.preventDefault()
   step(e.key==='ArrowRight'?1:-1)
  }
 }
 pop.onpointerleave=leave
 function outside(e){
  if(active&&!active.contains(e.target)&&!pop.contains(e.target))hide()
 }
 document.addEventListener('pointerdown',outside,true)
 document.addEventListener('focusin',outside)
 document.addEventListener('keydown',e=>{if(active&&e.key==='Escape')hide()})
 // The page and the market list both scroll by themselves to show a chart that the
 // keyboard moves to. Follow it while it stays in sight.
 document.addEventListener('scroll',e=>{
  const page=e.target===document
  if(!active||!page&&e.target.id!=='summary')return
  const list=active.closest('#summary').getBoundingClientRect(),next=active.getBoundingClientRect()
  // Keys choose a rank and the pointer a place on the chart.
  const focused=document.activeElement===active&&(!page||target?.rank!=null)
  if(!focused||next.right>list.right+1||next.left<list.left-1||next.bottom<0||next.top>innerHeight)return hide()
  rect=next
  if(!pop.hidden)dock()
 },{passive:true,capture:true})
 window.addEventListener('resize',hide)
 return {bind,hide,reset,visible:()=>!pop.hidden}
})()
// The strip is one stop for Tab. Arrow keys move between its cards.
function current(card){
 const strip=card.parentElement
 for(const part of strip.querySelectorAll('h2 button,.track'))part.tabIndex=card.contains(part)?0:-1
 strip.currentCard=card
}
document.addEventListener('focusin',e=>{
 const card=e.target.closest('.market')
 if(card&&card.parentElement.currentCard!==card)current(card)
})
document.addEventListener('keydown',e=>{
 const card=e.target.closest('.market h2 button')?.closest('.market')
 if(!card||e.ctrlKey||e.metaKey||e.altKey||e.shiftKey)return
 const strip=card.parentElement
 const next={ArrowLeft:card.previousElementSibling,ArrowRight:card.nextElementSibling,Home:strip.firstElementChild,End:strip.lastElementChild}[e.key]
 if(next===undefined)return
 e.preventDefault()
 next?.querySelector('h2 button').focus()
})
function market(markets,order){
 const summary=$('#summary')
 if(order&&order.length===summary.childElementCount&&order.every((key,i)=>summary.children[i].marketKey===key))return
 if(markets)marketPeek.reset()
 else marketPeek.hide()
 const cards=new Map(Array.from(summary.children,el=>[el.marketKey,el]))
 const next=order?order.map(key=>cards.get(key)):markets.map(data=>{
  const signature=data.revision
  if(cards.get(data.key)?.signature===signature&&signature)return cards.get(data.key)
  if(data.ranges&&!data.bins){
   data.bins=[]
   for(let i=0;i<data.ranges.length;i+=2)for(let b=data.ranges[i];b<=data.ranges[i+1];b++)data.bins.push(b)
  }
  const {key,bins,count,priced,median,min,max}=data
  const card=document.createElement('article')
  card.className='market'
  card.marketKey=key
  card.signature=signature
  const [label,kind]=modelLabel({marketKey:data.label??key}).split(' · ')
  listingState.modelNames.set(key,label)
  const position=price=>max===min?50:100*(price-min)/(max-min)
  const dots=bins.map(bin=>'M'+(bin*100/1024)+' 5h0').join('')
  card.innerHTML=`
   <h2><button type="button" data-act="model:${esc(key)}" title="Show only ${esc(label)}">${esc(label)}</button></h2><strong>${money(median)}</strong>
   <p>${kind?esc(kind)+' · ':''}${count} active${count===priced?'':' · '+priced+' priced'}</p><small>Median</small>
   <div class="range">${median?`<small>${money(min)}</small><div class="track" tabindex="0" role="slider" aria-label="${esc(label)} listings by price" aria-valuemin="1" aria-valuemax="${priced}" aria-valuenow="1" aria-description="Use arrow keys to browse, Enter to open a listing and Escape to dismiss."><svg aria-hidden="true" viewBox="0 0 100 10" preserveAspectRatio="none"><path d="${dots}" vector-effect="non-scaling-stroke"/></svg><i class="pin" style="left:${position(median)}%"></i></div><small>${money(max)}</small>`:'<p>Needs two priced listings for a median.</p>'}</div>
  `
  if(median)marketPeek.bind(card.querySelector(".track"),bins)
  return card
 })
 const keep=new Set(next)
 for(const old of cards.values())if(!keep.has(old))old.remove()
 let cursor=summary.firstElementChild
 for(const card of next){
  if(card===cursor)cursor=cursor.nextElementSibling
  else placeBefore(summary,card,cursor)
 }
 const card=summary.contains(summary.currentCard)?summary.currentCard:summary.firstElementChild
 if(card)current(card)
}

export { market, marketPeek }
