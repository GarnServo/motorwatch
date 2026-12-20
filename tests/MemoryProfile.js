// Run via Measure-MotorwatchSoak.ps1 -Profile. All probes share the same isolated container.
const id='mw-active-stress3'
const cdp=(cmd,params={})=>req(path+'/goog/cdp/execute',{cmd,params})
const sleep=ms=>Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,ms)
function snapshot(label,browser=true){
 const script=`cd /sys/fs/cgroup
 cat memory.current
 grep -E '^(anon|file|kernel|shmem|slab|sock|pagetables) ' memory.stat
 grep '^usage_usec' cpu.stat
 for p in /proc/[0-9]*;do
  read -r name < "$p/comm" || continue
  case "$name" in motors|chromedriver|chromium*|chrome*) ;; *) continue;; esac
  type=$(grep -aoE -- '--type=[a-z-]+' "$p/cmdline" | head -1)
  echo "$name$type" $(awk '/^RssAnon:/{print $2}' "$p/status") $(awk '{print $14+$15}' "$p/stat")
 done`
 const [bytes,...pairs]=run('docker',['exec',id,'bash','-c',script]).toString().trim().split('\n')
 const stat={total:Math.round(+bytes/1048576)}
 for(const line of pairs){
  const [name,value,cpu]=line.split(' ')
  const key=name==='usage_usec'?'cpuMs':name.replace('chromium-headle--type=','')
  stat[key]=(stat[key]||0)+Math.round(+value/(cpu?1024:key==='cpuMs'?1000:1048576))
  if(cpu)stat[key+'Ticks']=(stat[key+'Ticks']||0)+Number(cpu)
 }
 if(browser){
  const {nodes,documents,jsEventListeners}=cdp('Memory.getDOMCounters')
  const {usedSize,embedderHeapUsedSize}=cdp('Runtime.getHeapUsage')
  Object.assign(stat,{nodes,documents,jsEventListeners,heap:Math.round(usedSize/1024),native:Math.round(embedderHeapUsedSize/1024)})
 }
 console.log('PROFILE',label,JSON.stringify(stat))
}
req(path+'/timeouts',{script:180000})
for(let i=0;i<20&&js('return listingTotal')===0;i++)sleep(1000)
if(js('return listingTotal')!==250000)throw Error('seed '+js("return [listingTotal,document.querySelector('#notice').textContent]"))
js(`clearTimeout(timer);window.cycle=async(mode,n)=>{
 const t=performance.now()
 for(let i=0;i<n;i++){
  if(mode==='network'){
   for(const term of ['','bmw example 1',''])await api('browse',{scope:scope(),saved:[],q:term,location:'',model:'',low:0,high:0,tab,sort,dir,page:i,size})
  }else if(mode==='dialog'){
   await listingFilters();dialog.close()
  }else{
   if(mode!=='search')await refresh()
   if(mode!=='refresh'){
    q='BMW Example 1';page=0;await results();document.body.offsetHeight
    q='';page=window.replay?.n??i;await results();document.body.offsetHeight
    if(mode==='full'){await listingFilters();dialog.close()}
   }
  }
  performance.clearResourceTimings()
  if(listingTotal!==250000||document.querySelector('#notice').textContent)throw Error('bad results')
 }
 return Math.round(performance.now()-t)
}`)
function batch(mode,n){
 const elapsed=req(path+'/execute/async',{args:[mode,n],script:'const done=arguments[2];cycle(arguments[0],arguments[1]).then(done).catch(e=>done(String(e)))'})
 if(typeof elapsed!=='number')throw Error(elapsed)
 console.log('PROFILE elapsed',mode,n,elapsed)
 snapshot(mode+n)
 cdp('HeapProfiler.collectGarbage')
 snapshot(mode+'GC')
}
cdp('HeapProfiler.collectGarbage')
snapshot('baseline')
if(process.argv.includes('--photos')){
 // Distinct URLs exercise decode and release without contacting a photo CDN.
 // Generate deterministic textured JPEGs at the production thumbnail dimensions.
 const init=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
 ;(async()=>{
  const canvas=document.createElement('canvas')
  canvas.width=352;canvas.height=264
  const ctx=canvas.getContext('2d'),pixels=ctx.createImageData(352,264)
  let seed=72
  window.blobs=[]
  for(let j=0;j<10;j++){
   for(let i=0;i<pixels.data.length;i+=4){
    seed=(Math.imul(1664525,seed)+1013904223)>>>0
    const y=(i/1408)|0,v=(seed>>>25)+y/3
    pixels.data.set([v,v+j*4,v+40,255],i)
   }
   ctx.putImageData(pixels,0,0)
   blobs.push(await new Promise(resolve=>canvas.toBlob(resolve,'image/jpeg',0.76)))
  }
  window.urls=[]
  const original=photo
  photo=(c,large,first)=>{
   const url=URL.createObjectURL(blobs[Number(c.listing_id)%10])
   urls.push(url)
   return original({...c,photo:'1.jpg'},large,first).replace(/src="[^"]+"/,'src="'+url+'"')
  }
  window.photoBatch=async start=>{
   const timings=[]
   for(let i=start;i<start+40;i++){
    const old=urls.splice(0),t=performance.now()
    page=i;await results()
    const images=Array.from(document.querySelectorAll('tbody img.thumb'))
    if(images.length!==10)throw Error('thumbnail count '+images.length)
    await Promise.all(images.map(img=>img.decode()))
    if(images.some(img=>img.naturalWidth!==352))throw Error('decode')
    old.forEach(url=>URL.revokeObjectURL(url))
    timings.push(performance.now()-t)
    performance.clearResourceTimings()
    await new Promise(resolve=>setTimeout(resolve,180))
   }
   return timings
  }
  done(blobs.map(b=>b.size))
 })().catch(e=>done(String(e)))`})
 if(!Array.isArray(init))throw Error(init)
 console.log('JPEG bytes',init.join(','))
 const times=[]
 const batches=Number(process.argv[process.argv.indexOf('--photos')+1])
 for(let start=1;start<=batches*40;start+=40){
  const result=req(path+'/execute/async',{args:[start],script:'const done=arguments[1];photoBatch(arguments[0]).then(done).catch(e=>done(String(e)))'})
  if(!Array.isArray(result))throw Error(result)
  times.push(...result)
  cdp('HeapProfiler.collectGarbage')
  snapshot('photos'+(start+39))
 }
 times.sort((a,b)=>a-b)
 console.log('JPEG pages',times.length,'p50',times[Math.ceil(times.length*.50)-1],'p95',times[Math.ceil(times.length*.95)-1])
 sleep(15000)
 snapshot('settled')
}else if(process.argv.includes('--quick')){
 console.log('PROFILE initial',js("return performance.getEntriesByName('dashboard')[0].duration"))
 batch('full',40)
 batch('dialog',40)
 const outcome=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
 ;(async()=>{
  const input=document.querySelector('.search input')
  performance.clearResourceTimings()
  const start=performance.now()
  for(const char of 'BMW Example 12345'){
   input.value+=char
   input.dispatchEvent(new Event('input'))
  }
  while(document.querySelector('tbody tr')?.dataset.id!=='12345'){
   if(performance.now()-start>4000)throw Error('search failed')
   await new Promise(resolve=>setTimeout(resolve,5))
  }
  const burst=[performance.getEntriesByType('resource').filter(r=>r.name.endsWith('/browse')).length,Math.round(performance.now()-start)]
  q='';await results()
  const id=document.querySelector('tbody tr').dataset.id
  await vehicle(id)
  if(!dialog.open)throw Error('details')
  dialog.close()
  const args={scope:scope(),tab:'Active',sort:'price',dir:1,size:10}
  const initial=await api('browse',args)
  const reverse=await api('browse',{...args,dir:-1,known:initial.revision})
  const reference=await api('browse',{...args,dir:-1})
  if(reverse.markets||JSON.stringify(reverse.marketOrder)!==JSON.stringify(reference.markets.map(m=>m.key)))throw Error('chart order')
  const current=await api('deals')
  const next=await api('deals',{start:50})
  if(next.ids||!next.revision||next.revision!==current.revision||next.total!==current.total)throw Error('preview revision')
  const timing=performance.getEntriesByType('resource').filter(e=>e.name.endsWith('/browse')).at(-1).serverTiming
  const durations=Object.fromEntries(timing.map(t=>[t.name,t.duration]))
  for(const phase of ['queue','worker'])if(!(durations[phase]>=0))throw Error('missing timing '+phase)
  done({burst,durations})
 })().catch(e=>done(String(e)))`})
 if(!outcome.burst)throw Error(String(outcome))
 console.log('PROFILE burst',outcome.burst,'Server-Timing',outcome.durations)
 // Open two independent browse streams over the same worker. A newer
 // sequence on one stream must never cancel the other stream.
 const concurrent=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
 ;(async()=>{
  const stream=async(term,base)=>{
   const client=crypto.randomUUID()
   const samples=[]
   for(let i=0;i<12;i++){
    const q=term.slice(0,term.length-2+i%3)
    const started=performance.now()
    const response=await fetch('/api/browse',{method:'POST',
     headers:{'X-Local-Run':'1','Content-Type':'application/json','X-Browse-Sequence':client+':'+(base+i)},
     body:JSON.stringify({scope:scope(),q,tab:'Active',sort:'date_scraped',dir:-1,size:10})})
    if(response.status!==200)throw Error('independent client '+response.status)
    const page=await response.json()
    if(!page.rows.length||page.rows.some(row=>!row.title.toLowerCase().includes(q)))throw Error('wrong client result')
    samples.push(performance.now()-started)
    await new Promise(resolve=>setTimeout(resolve,Math.max(0,20-samples.at(-1))))
   }
   return samples
  }
  const results=await Promise.all([stream('bmw example 123',100),stream('bmw example 987',1)])
  const times=results.flat().sort((a,b)=>a-b)
  done({requests:times.length,p50:times[11],p95:times[22]})
 })().catch(e=>done(String(e)))`})
 if(concurrent.requests!==24)throw Error(String(concurrent))
 console.log('PROFILE clients',concurrent)
 const stages=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
 ;(async()=>{
 const times=[]
 for(let i=0;i<5;i++){
  performance.clearResourceTimings()
  const start=performance.now()
  await refresh()
  const ready=performance.now()
  q='BMW Example 1';await results();document.body.offsetHeight
  const search=performance.now()
  q='';await results();document.body.offsetHeight
  times.push([ready-start,search-ready,performance.now()-search,...performance.getEntriesByType('resource').filter(e=>e.name.endsWith('/browse')).map(e=>e.duration)].map(Math.round))
 }
 done(times)
 })().catch(e=>done(String(e)))`})
 console.log('PROFILE stages',JSON.stringify(stages))
}else if(process.argv.includes('--replay')){
 js(`checkSoon(3000)
 window.replay={n:0,t:performance.now()}
 async function step(){
  try{
   page=replay.n
   await cycle('full',1)
   replay.n++
   if(replay.n<1352)setTimeout(step,2500)
  }catch(e){replay.error=String(e)}
 }
 setTimeout(step,1000)`)
 for(let i=0;i<160;i++){
  sleep(30000)
  const {n,error}=js("return replay")
  if(error)throw Error(error)
  if(i%10===9||n===1352){
   snapshot('paced'+n)
   cdp('HeapProfiler.collectGarbage')
   snapshot('pacedGC'+n)
  }
  if(n===1352)break
 }
 if(js('return replay.n')!==1352)throw Error('incomplete')
 sleep(15000)
 snapshot('rest')
}else if(process.argv.includes('--charts')){
 js('window.drawMarket=market')
 for(const mode of ['normal','noDots','noCharts','normal','noCharts','noDots']){
  js("document.querySelector('#summary').replaceChildren();delete document.querySelector('#summary').revision;market="+({normal:'window.drawMarket',noDots:'(rows,order)=>window.drawMarket(rows?.map(r=>({...r,bins:[]})),order)',noCharts:'()=>{}'})[mode])
  console.log('PROFILE mode',mode)
  batch('full',100)
 }
}else{
for(const n of [150,300,450,452])batch('full',n)
sleep(15000)
snapshot('settled')
for(const mode of ['network','refresh','search','dialog'])batch(mode,200)
}
cdp('Memory.simulatePressureNotification',{level:'critical'})
sleep(3000)
snapshot('pressure')
req(path+'/url',{url:'about:blank'})
sleep(4000)
snapshot('blank')
req(path,null,'DELETE')
sleep(5000)
snapshot('closed',false)
if(execRunning())throw Error('Chromium did not exit')
function execRunning(){return run('docker',['exec',id,'bash','-c',"grep -hl '^chromium-headle' /proc/[0-9]*/comm || true"]).length>0}
