import { icon, photoURL } from './view.js'

const reduced=matchMedia('(prefers-reduced-motion: reduce)')
const control=(action,label)=>`<button type="button" data-photo="${action}" aria-label="${label}" title="${label}">${icon(action)}</button>`

// Two full-size CDN photos, or three smaller images. The displayed image
// and the requested replacement stay pinned through the transition.
const pixelBudget=2*1024*1024
function imagePool(title,files){
 const images=new Map()
 function discard(index,entry){
  images.delete(index)
  entry.img.removeAttribute('src')
 }
 function trim(visible,requested){
  let pixels=0
  for(const entry of images.values())pixels+=entry.pixels
  for(const [index,entry] of images){
   if(images.size<=3&&pixels<=pixelBudget)break
   if(entry.img===visible||entry.img===requested)continue
   pixels-=entry.pixels
   discard(index,entry)
  }
 }
 function get(index,visible,preload=false){
  let entry=images.get(index)
  if(entry)images.delete(index)
  else{
   const img=new Image()
   img.className='hero'
   img.alt=title+' · Photo '+(index+1)+' of '+files.length
   img.referrerPolicy='no-referrer'
   img.decoding='async'
   img.draggable=false
   img.fetchPriority=preload?'low':'high'
   // Start the request after setting priority, including for off-DOM images.
   img.src=photoURL(files[index],true)
   entry={img,ready:false,pixels:0}
   entry.decoded=img.decode().then(()=>{
    if(images.get(index)!==entry)return false
    entry.pixels=img.naturalWidth*img.naturalHeight
    return entry.ready=true
   },()=>{
    if(images.get(index)===entry)discard(index,entry)
    return false
   })
  }
  if(!preload)entry.img.fetchPriority='high'
  images.set(index,entry)
  trim(visible,entry.img)
  return entry
 }
 function clear(){
  for(const {img} of images.values())img.removeAttribute('src')
  images.clear()
 }
 return {get,trim,clear,has:index=>images.has(index)}
}

export function mountGallery(root,car){
 const files=[...new Set([car.photo,...(Array.isArray(car.photos)?car.photos:[])].filter(f=>typeof f==='string'&&/^\d+\.jpg$/.test(f)))]
 if(!files.length)return root.remove()
 const sheet=root.closest('dialog')
 const life=new AbortController()
 const {signal}=life
 const pool=imagePool(car.title,files)
 const count=files.length
 const nav=count>1?control('previous','Previous photo')+control('next','Next photo')+'<span aria-live="polite"></span>':''
 root.innerHTML=`<div class="stage"><button type="button" class="frame" aria-label="Expand photo"></button>${nav}<i>${icon('expand')}</i>
 <div class="photo-status" role="status"></div></div>`
 const stage=root.firstChild
 const frame=stage.querySelector('.frame')
 const status=stage.querySelector('.photo-status')
 const counter=stage.querySelector('span')
 const wrap=n=>(n+count)%count
 let viewer,zoom,index=0,version=0,idle,loading,animation,pendingFrame,preload,requested
 function awake(e){
  clearTimeout(idle)
  if(stage.classList.contains('quiet'))stage.classList.remove('quiet')
  if(viewer?.open&&e?.pointerType==='mouse'&&!e.buttons)idle=setTimeout(()=>stage.classList.add('quiet'),2600)
 }
 function show(target,direction=1){
  index=target
  const request=++version
  cancelAnimationFrame(pendingFrame)
  clearTimeout(preload)
  clearTimeout(loading)
  status.replaceChildren()
  zoom?.reset()
  if(counter)counter.textContent=`${index+1} of ${count}`
  // Show warm photos immediately. Collapse bursts of uncached requests
  // to the last selection before the next paint.
  if(frame.firstChild&&!pool.has(index))pendingFrame=requestAnimationFrame(()=>load(request,direction))
  else load(request,direction)
 }
 function load(request,direction){
  const entry=pool.get(index,frame.firstChild)
  const {img}=entry
  requested=img
  if(!frame.firstChild)frame.append(img)
  function finish(ok){
   if(!signal.aborted)pool.trim(frame.firstChild,requested)
   if(request!==version||signal.aborted)return
   clearTimeout(loading)
   status.replaceChildren()
   if(!ok){
    if(img===frame.firstChild)img.remove()
    status.innerHTML='Photo unavailable <button type="button" data-photo="retry">Retry</button>'
    return
   }
   if(frame.firstChild!==img){
    animation?.cancel()
    zoom.reset()
    frame.firstChild?.removeAttribute('style')
    frame.replaceChildren(img)
    if(!reduced.matches)animation=img.animate([{translate:direction*14+'px 0',opacity:.82},{translate:'0 0',opacity:1}],{duration:160,easing:'ease-out'})
   }
   zoom?.fit()
   pool.trim(img)
   const network=navigator.connection
   // A slower connection gets more time to settle before low-priority work.
   if(count>1&&!network?.saveData&&!network?.effectiveType?.endsWith('2g')&&navigator.deviceMemory!==1){
    preload=setTimeout(()=>{
     if(document.hidden)return
     const next=wrap(index+direction)
     if(pool.has(next))return
     pool.get(next,frame.firstChild,true).decoded.then(()=>{
      if(!signal.aborted)pool.trim(frame.firstChild,requested)
     })
    },network?.effectiveType==='3g'?350:120)
   }
  }
  if(entry.ready)finish(true)
  else{
   loading=setTimeout(()=>{status.textContent='Loading photo…'},200)
   entry.decoded.then(finish)
  }
 }
 function step(delta){
  if(count>1)show(wrap(index+delta),delta)
 }
 function toggleScreen(){
  if(document.fullscreenElement===stage)document.exitFullscreen().catch(()=>{})
  else stage.requestFullscreen().catch(()=>{status.textContent='Fullscreen unavailable'})
 }
 function expand(){
  if(!viewer){
   viewer=document.createElement('dialog')
   viewer.className='gallery viewer'
   viewer.setAttribute('aria-label',car.title+' photos')
   root.after(viewer)
   stage.insertAdjacentHTML('beforeend',`${control('close','Close photo')}
    ${document.fullscreenEnabled?control('fullscreen','Toggle fullscreen'):''}
    <div class="zoom">${control('minus','Zoom out')}<button type="button" data-photo="reset" aria-label="Reset zoom">100%</button>${control('plus','Zoom in')}</div>`)
   stage.onfullscreenchange=()=>{
    const full=document.fullscreenElement===stage
    const button=stage.querySelector('[data-photo=fullscreen]')
    button.innerHTML=icon(full?'fit':'fullscreen')
    button.setAttribute('aria-pressed',String(full))
   }
   viewer.onclose=()=>{
    if(signal.aborted)return
    awake()
    zoom.stop()
    root.append(stage)
    frame.setAttribute('aria-label','Expand photo')
    if(sheet.open)frame.focus({preventScroll:true})
   }
  }
  viewer.append(stage)
  frame.setAttribute('aria-label','Toggle zoom')
  viewer.showModal()
  zoom.start()
 }
 function close(){
  if(document.fullscreenElement===stage)document.exitFullscreen().catch(()=>{})
  viewer.close()
 }
 zoom=gestures(frame,()=>viewer?.open,step,close,count>1)
 stage.onpointermove=awake
 stage.onpointerdown=awake
 stage.onclick=e=>{
  const button=e.target.closest('button')
  if(button===frame){
   if(viewer?.open){
    if(!e.detail)zoom.toggle()
   }else if(root.contains(stage)&&(!e.detail||!zoom.dragged()))expand()
   return
  }
  switch(button?.dataset.photo){
   case 'previous':step(-1);break
   case 'next':step(1);break
   case 'retry':show(index);frame.focus({preventScroll:true});break
   case 'close':close();break
   case 'fullscreen':toggleScreen();break
   case 'plus':zoom.by(1.5);break
   case 'minus':zoom.by(1/1.5);break
   case 'reset':zoom.reset();break
  }
 }
 sheet.addEventListener('keydown',e=>{
  if(e.altKey||e.ctrlKey||e.metaKey)return
  awake()
  if(e.key==='ArrowLeft')step(-1)
  else if(e.key==='ArrowRight')step(1)
  else if(e.key==='Home'&&count>1)show(0,-1)
  else if(e.key==='End'&&count>1)show(count-1)
  else if(viewer?.open&&document.fullscreenEnabled&&e.key.toLowerCase()==='f'&&!e.repeat)toggleScreen()
  else if(viewer?.open&&['+','=','-','0'].includes(e.key))zoom.by(e.key==='0'?0:e.key==='-'?1/1.5:1.5)
  else return
  e.preventDefault()
 },{signal})
 function dispose(){
  if(signal.aborted)return
  life.abort()
  clearTimeout(preload)
  cancelAnimationFrame(pendingFrame)
  clearTimeout(idle)
  clearTimeout(loading)
  animation?.cancel()
  zoom.stop()
  if(viewer?.open)close()
  viewer?.remove()
  pool.clear()
  root.remove()
 }
 sheet.addEventListener('close',()=>{if(!sheet.open)dispose()},{signal})
 show(0)
 return dispose
}

// All gesture coordinates are relative to the fitted image centre. Only
// resize and image changes measure layout. Pointer events update the model.
function gestures(frame,expanded,step,close,multiple){
 const stage=frame.parentElement
 const points=new Map()
 const clamp=(v,bound)=>Math.max(-bound,Math.min(bound,v))
 const distance=(a,b)=>Math.hypot(a.x-b.x,a.y-b.y)
 const midpoint=(a,b)=>({x:(a.x+b.x)/2,y:(a.y+b.y)/2})
 let width=0,height=0,w=0,h=0,x=0,y=0,scale=1,requested=1,raf=0
 let origin,drag=false,pinched=false,tap,label,observer,offsetX=0,offsetY=0
 function paint(){
  raf=0
  const img=frame.firstChild
  if(!img)return
  const transform=scale===1?'':`translate3d(${x}px,${y}px,0) scale(${scale})`
  if(img.style.transform!==transform)img.style.transform=transform
  frame.classList.toggle('magnified',scale>1)
  const translate=offsetX||offsetY?`${offsetX}px ${offsetY}px`:''
  if(frame.style.translate!==translate)frame.style.translate=translate
  const percent=Math.round(scale*100)+'%'
  if(label&&label.textContent!==percent)label.textContent=percent
 }
 function schedule(){
  if(!raf)raf=requestAnimationFrame(paint)
 }
 function by(factor,at={x:0,y:0},to=at){
  // Keep small wheel and pinch deltas accumulating inside the snap zone.
  // A large step across fit stops there once before continuing past it.
  requested=factor===0?1:Math.max(.25,Math.min(6,requested*factor))
  if(scale!==1&&(Math.abs(requested-1)<.04||(scale-1)*(requested-1)<0))requested=1
  const next=Math.abs(requested-1)<.04?1:requested
  const dx=clamp(to.x-(at.x-x)*next/scale,Math.max(0,(w*next-width)/2))
  const dy=clamp(to.y-(at.y-y)*next/scale,Math.max(0,(h*next-height)/2))
  if(scale===next&&dx===x&&dy===y)return
  scale=next
  x=dx
  y=dy
  schedule()
 }
 function fit(){
  const img=frame.firstChild
  if(!expanded()||!img?.naturalWidth)return
  const ratio=Math.min(width/img.naturalWidth,height/img.naturalHeight)
  w=img.naturalWidth*ratio
  h=img.naturalHeight*ratio
  img.style.width=w+'px'
  img.style.height=h+'px'
  by(1)
 }
 function resize(){
  width=frame.clientWidth
  height=frame.clientHeight
  fit()
 }
 function reset(){
  points.clear()
  tap=null
  offsetX=offsetY=0
  by(0)
  schedule()
 }
 function start(){
  label=stage.querySelector('[data-photo=reset]')
  observer??=new ResizeObserver(resize)
  observer.observe(frame)
  resize()
  reset()
 }
 function stop(){
  observer?.disconnect()
  reset()
  cancelAnimationFrame(raf)
  paint()
  frame.firstChild?.removeAttribute('style')
 }
 const toggle=p=>by(scale===1?2.5:0,p)
 const point=e=>({x:e.clientX-width/2,y:e.clientY-height/2})
 frame.addEventListener('wheel',e=>{
  if(!expanded())return
  e.preventDefault()
  by(Math.exp(-e.deltaY*(e.deltaMode ? .05 : .002)),point(e))
 },{passive:false})
 frame.onpointerdown=e=>{
  if(e.button||points.size>=2||(!expanded()&&!e.isPrimary))return
  if(e.isTrusted)frame.setPointerCapture(e.pointerId)
  const p=point(e)
  if(!points.size){
   origin=p
   drag=pinched=false
   origin.outside=e.target===frame
  }else{
   pinched=drag=true
   offsetX=offsetY=0
   schedule()
  }
  points.set(e.pointerId,p)
 }
 frame.onpointermove=e=>{
  const prev=points.get(e.pointerId)
  if(!prev)return
  const p=point(e)
  points.set(e.pointerId,p)
  if(points.size===2){
   const [a,b]=points.values()
   const other=a===p?b:a
   by(distance(p,other)/Math.max(1,distance(prev,other)),midpoint(prev,other),midpoint(p,other))
   return
  }
  drag||=distance(origin,p)>6
  if(!drag)return
  if(scale>1)by(1,prev,p)
  else if(!pinched&&!reduced.matches){
   const dx=p.x-origin.x,dy=p.y-origin.y
   const horizontal=Math.abs(dx)>Math.abs(dy)
   offsetX=multiple&&horizontal?clamp(dx*.45,110):0
   offsetY=expanded()&&!horizontal?Math.min(120,Math.max(0,dy*.55)):0
   schedule()
  }
 }
 frame.onpointercancel=frame.onlostpointercapture=e=>{
  if(points.has(e.pointerId)){
   drag=true
   reset()
  }
 }
 frame.onpointerup=e=>{
  if(!points.delete(e.pointerId)||points.size)return
  const p=point(e)
  offsetX=offsetY=0
  schedule()
  drag||=distance(origin,p)>6
  if(drag){
   tap=null
   if(scale>1||pinched)return
   const dx=p.x-origin.x,dy=p.y-origin.y
   if(Math.abs(dx)>Math.max(40,Math.abs(dy)))step(dx<0?1:-1)
   else if(expanded()&&dy>Math.max(85,Math.abs(dx)))close()
   return
  }
  if(!expanded())return
  if(origin.outside)return close()
  if(e.pointerType==='touch'){
   if(!tap||e.timeStamp-tap.time>320||distance(tap,p)>32){
    tap={...p,time:e.timeStamp}
    return
   }
   tap=null
  }
  toggle(p)
 }
 return {by,reset,fit,start,stop,toggle,dragged:()=>drag}
}
