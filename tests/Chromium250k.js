console.log(js(`return [listingTotal,document.querySelector('#notice').textContent,performance.getEntriesByName('dashboard')[0]?.duration,performance.getEntriesByType("resource").filter(r=>r.name.includes('/api')).map(r=>[r.name.split('/').pop(),r.encodedBodySize,r.decodedBodySize,r.duration])]`))
const timings=req(path+'/execute/async',{args:[],script:`const done=arguments[0];(async()=>{
const out={}
async function test(k,f,n=5){const a=[];for(let i=0;i<n;i++){let t=performance.now();await f(i);document.body.offsetHeight;a.push(Math.round(performance.now()-t))}out[k]=a}
await test('page',i=>{page=i;return results()})
await test('broad',i=>{q='BMW Example'.slice(0,i+1);page=0;return results()})
await test('narrow',i=>{q='BMW Example 12345'.slice(0,13+i);return results()})
q='';await test('sort',i=>{sort=['price','year','kilometres','date_scraped','delta'][i];return results()})
await test('filters',async()=>{await listingFilters();dialog.close()})
await test('refresh',()=>refresh())
await test('details',async()=>{await vehicle('123');if(!dialog.open)throw Error('detail');dialog.close()})
done(out)})().catch(e=>done(String(e)))`})
if(!timings.refresh)throw Error(String(timings))
console.log(timings)
req(path+'/timeouts',{script:180000})
const result=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
;(async()=>{
 const ids=Array.from({length:250000},(_,i)=>String(i+1)).sort()
 const price=id=>10000+(+id*7919)%10001
 const prices=Array.from({length:20},()=>[])
 for(const id of ids)prices[id%20].push(price(id))
 const median=prices.map(p=>{p.sort((a,b)=>a-b);return (p[6249]+p[6250])/2})
 const fields={year:()=>2019,price,kilometres:id=>10000+(+id),date_scraped:()=>0,delta:id=>price(id)-median[id%20]}
 const base={scope:{outside:false,specs:{}},tab:'Active',size:100,saved:['1','123','250000']}
 let checked=0
 for(const [sort,key] of Object.entries(fields)){
  for(const dir of [-1,1]){
   const expected=ids.slice().sort((a,b)=>dir*(key(a)-key(b)))
   for(const page of [0,999,2499]){
    const data=await api('browse',{...base,sort,dir,page})
    if(data.total!==250000||data.groups.Saved!==3||data.rows.length!==100||data.markets.length!==20)throw Error('counts')
    for(const row of data.rows){
     const id=expected[page*100+data.rows.indexOf(row)]
     if(row.listing_id!==id||row.delta!==fields.delta(id)||row.median!==median[id%20])throw Error('mismatch '+sort+dir+' '+id+' '+row.listing_id)
     checked++
    }
   }
  }
 }
 const savedRows=await api('browse',{...base,tab:'Saved',sort:'kilometres',dir:1})
 if(savedRows.rows.map(r=>r.listing_id).join()!=='1,123,250000')throw Error('saved')
 const attr=await api('browse',{...base,scope:{specs:{Transmission:'automatic'}}})
 if(attr.total!==0)throw Error('specs')
 const narrowed=await api('browse',{...base,location:'Auckland',model:'BMW MODEL1',low:11000,high:13000,q:'example 1'})
 const count=ids.filter(id=>id%20===1&&id.startsWith('1')&&price(id)>=11000&&price(id)<=13000).length
 if(narrowed.total!==count)throw Error('filter count')
 q='BMW Example';const old=results();q='BMW Example 250000';await Promise.all([old,results()])
 if(listingTotal!==1||document.querySelector('tbody tr')?.dataset.id!=='250000')throw Error('search race')
 q='';await refresh()
 done({checked,count})
})().catch(e=>done(String(e)))`})
if(result.checked!==3000)throw Error(String(result))
console.log(result)
const experience=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
;(async()=>{
 const events=[],long=[]
 const observer=new PerformanceObserver(list=>long.push(...list.getEntries().map(e=>Math.round(e.duration))))
 observer.observe({type:'longtask'})
 const frame=()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
 const input=document.querySelector('.search input')
 for(const delay of [100,20,0]){
  const term='BMW Example 250000'
  let last
  performance.clearResourceTimings()
  for(let i=1;i<=term.length;i++){
   last=performance.now()
   input.value=term.slice(0,i)
   input.dispatchEvent(new Event('input'))
   if(i<term.length)await new Promise(resolve=>setTimeout(resolve,delay))
  }
  while(listingTotal!==1||document.querySelector('tbody tr')?.dataset.id!=='250000'){
   if(performance.now()-last>10000)throw Error('typing failed '+document.querySelector('#notice').textContent)
   await new Promise(resolve=>setTimeout(resolve,10))
  }
  await frame()
  const reads=performance.getEntriesByType('resource').filter(r=>r.name.endsWith('/browse'))
  const final=reads.at(-1)
  events.push([delay,Math.round(performance.now()-last),reads.length,{
   requestMs:Math.round(final.duration),transferMs:Math.round(final.responseEnd-final.responseStart),
   bytes:final.encodedBodySize,server:final.serverTiming.map(t=>[t.name,t.duration])
  }])
  input.value=q='';await results()
 }
 const sizes=[]
 for(const n of [10,50,100,10]){
  const t=performance.now()
  size=n;await results();await frame()
  sizes.push([n,Math.round(performance.now()-t),document.querySelectorAll('*').length])
 }
 observer.disconnect()
 done({events,sizes,long})
})().catch(e=>done(String(e)))`})
if(!experience.events)throw Error(String(experience))
console.log('INTERACTION',JSON.stringify(experience))
const stress=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
;(async()=>{
const results=[]
channels=await api('channels',{channel:'generic',value:{enabled:true,secret:'https://example.invalid/fixture'}})
for(const price of [10009,10099,10399]){
 const value=[{name:'testprice',max_price:price,min_discount:5}]
 config=await api('settings',{key:'alerts',previous:config.alerts,value})
 const start=performance.now();deals=await api('deals');const mid=performance.now()
 view='alerts';rules();document.body.offsetHeight
 results.push([deals.total,Math.round(mid-start),Math.round(performance.now()-mid),document.querySelectorAll('*').length,document.querySelectorAll('.review').length])
}
render()
const timings=[]
for(let i=0;i<10;i++){
 config=await api('settings',{key:'alerts',previous:config.alerts,value:[{name:'testprice',max_price:10399-i,min_discount:5}]})
 let t=performance.now()
 const jobs=Array.from({length:4},()=>api('deals?probe='+Math.random()).then(r=>[r.total,Math.round(performance.now()-t)]))
 await new Promise(r=>setTimeout(r,75))
 const h=performance.now();await api('health');timings.push([Math.round(performance.now()-h),await Promise.all(jobs)])
}
const previewPage=[]
for(const start of [0,50,9500]){
 performance.clearResourceTimings()
 const t=performance.now()
 const response=await api('deals',{start})
 const elapsed=Math.round(performance.now()-t)
 if(response.ids||response.items.length>50||JSON.stringify(response).length>40000)throw Error('unbounded preview')
 const badges=await api('deals',{visible:response.items.map(i=>i.listing_id)})
 if(badges.matches.length!==response.items.length||badges.revision!==response.revision)throw Error('badge mismatch')
 previewPage.push([response.items.length,response.total,elapsed,JSON.stringify(response).length])
}
const dashboard=[]
for(let i=0;i<2;i++){
 const t=performance.now()
 await refresh()
 dashboard.push(Math.round(performance.now()-t))
}
done({results,timings,previewPage,dashboard})
})().catch(e=>done(String(e)))`})
if(stress.results?.at(-1)[0]!==9999||stress.results.at(-1)[4]!==50||stress.timings.some(([_,jobs])=>new Set(jobs.map(x=>x[0])).size!==1))throw Error(JSON.stringify(stress))
console.log(JSON.stringify(stress))
console.log(req(path+'/execute/async',{args:[],script:"const done=arguments[0];refresh().then(()=>done(deals.total))"}))
const ui=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
;(async()=>{
 const until=async predicate=>{for(let i=0;i<300;i++){if(predicate())return;await new Promise(r=>setTimeout(r,30))}throw Error('timeout '+predicate)}
 location.hash='alerts'
 await until(()=>document.querySelectorAll('.review').length===50)
 document.querySelector('[data-act="review:50"]').click()
 await until(()=>reviewStart===50)
 document.querySelector('[data-act="review:0"]').click()
 await until(()=>reviewStart===0)
 location.hash='listings'
 await until(()=>document.querySelector('tbody tr'))
 const first=document.querySelector('tbody tr').dataset.id
 document.querySelector('tbody .title').click()
 await until(()=>dialog.open)
 dialog.querySelector('[data-act^="save:"]').click()
 await until(()=>document.querySelector('#statusFilter option[value="Saved"]').textContent.endsWith('1'))
 dialog.close()
 const picker=document.querySelector('#statusFilter')
 picker.value='Saved';picker.dispatchEvent(new Event('change'))
 await until(()=>document.querySelectorAll('tbody tr').length===1)
 if(document.querySelector('tbody tr').dataset.id!==first)throw Error('wrong saved listing')
 document.querySelector('tbody [data-act^="save:"]').click()
 await until(()=>document.querySelector('#results .empty'))
 document.querySelector('[data-act="tab:Active"]').click()
 await until(()=>document.querySelectorAll('tbody tr').length===10)
 document.querySelector('[data-act="filter"]').click()
 await until(()=>dialog.open)
 dialog.querySelector('[name="model"]').value='BMW MODEL1'
 dialog.querySelector('form').requestSubmit()
 await until(()=>listingTotal===12500)
 if(document.querySelector('#notice').textContent)throw Error(document.querySelector('#notice').textContent)
 done('passed')
})().catch(e=>done(String(e)))`})
if(ui!=='passed')throw Error(ui)
console.log('Review navigation, details, bookmarks, empty state and filter form passed')

// Reopen a consistent copy with a fresh process (no shared in-memory cache).
// Use only synthetic fixture data. The original server stays up for the UI checks.
const fixture=(...args)=>run('docker',['exec','mw-active-stress3',...args]).toString()
fixture('bash','-ec','mkdir /tmp/reopen; cp /data/alerts.json /data/notifications.enc /tmp/reopen/')
fixture('sql',"VACUUM INTO '/tmp/reopen/motorwatch.db'")
const reopen=fixture('bash','-ec',String.raw`
 export DATA_DIR=/tmp/reopen BIND=127.0.0.1:5011
 motors >&2 &
 pid=$!
 trap 'kill "$pid" 2>/dev/null || true' EXIT
 for i in {1..100}; do
  if (echo >/dev/tcp/127.0.0.1/5011) 2>/dev/null; then break; fi
  sleep 0.05
 done
 for i in 1 2; do
  start=$(date +%s%N)
  exec 3<>/dev/tcp/127.0.0.1/5011
  printf 'GET /api/deals HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n' >&3
  cat <&3 > /tmp/reopen/response
  exec 3>&-
  echo $(( ($(date +%s%N) - start)/1000000 ))
  grep -q '"total":9774' /tmp/reopen/response
 done
`)
console.log('Reopened preview, first and warm ms',reopen.trim().split('\n'))

// Use a second browsing context so each dashboard has its own sequence.
const twoTabs=req(path+'/execute/async',{args:[],script:`const done=arguments[0]
;(async()=>{
 selectedModel=''
 await list()
 const peer=window.open('/','_blank')
 const wait=()=>new Promise(r=>setTimeout(r,20))
 try{
  if(!peer)throw Error('popup blocked')
  for(let i=0;!peer.document.querySelector('tbody tr');i++){if(i>500)throw Error('peer load');await wait()}
  for(const suffix of ['2','25','250','2500','25000','250000']){
   for(const [w,n] of [[window,suffix],[peer,'1'+suffix.slice(1)]]){
    const input=w.document.querySelector('.search input')
    input.value='BMW Example '+n
    input.dispatchEvent(new Event('input'))
    if(w.document.hidden)w.results() // background tabs suspend animation frames
   }
   await wait()
  }
  for(let i=0;i<500;i++){
   const found=[window,peer].map(w=>Array.from(w.document.querySelectorAll('tbody tr'),r=>r.dataset.id).join())
   if(found.join('/')==='250000/150000'){
    q='';await list()
    return done(found)
   }
   await wait()
  }
  throw Error('stale tab')
 }finally{peer?.close()}
})().catch(e=>done(String(e)))`})
if(!Array.isArray(twoTabs))throw Error(twoTabs)
console.log('Concurrent dashboards',twoTabs)
if(process.env.MW_CAPTURE){
 const cdp=(cmd,params)=>req(path+'/goog/cdp/execute',{cmd,params})
 const save=(width,view)=>{
  const png=cdp('Page.captureScreenshot',{format:'png'}).data
  require('fs').writeFileSync(process.env.MW_CAPTURE+'-'+view+'-'+width+'.png',Buffer.from(png,'base64'))
 }
 for(const width of [1280,390]){
  cdp('Emulation.setDeviceMetricsOverride',{width,height:900,deviceScaleFactor:1,mobile:width<500})
  for(const view of ['listings','alerts']){
   js("location.hash='"+view+"'")
   Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,800)
   if(!js("return !!document.querySelector('"+(view==='alerts'?'.review':'tbody tr')+"') && document.documentElement.scrollWidth<=innerWidth"))throw Error('capture '+view)
   save(width,view)
  }
 }
}
