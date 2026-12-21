// Node 24 + Docker. Run from the repository root with two local image tags.
import { DatabaseSync } from 'node:sqlite'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import assert from 'node:assert/strict'

const images=process.argv.slice(2)
assert.ok(images.length===1||images.length===2,'Pass one current image or the legacy and current tags')
const dir=mkdtempSync(join(tmpdir(),'motorwatch-bench-'))
const docker=(...args)=>execFileSync('docker',args,{encoding:'utf8'}).trim()
const median=values=>values.toSorted((a,b)=>a-b)[Math.floor(values.length/2)]
const p95=values=>values.toSorted((a,b)=>a-b)[Math.ceil(values.length*.95)-1]
function seed(){
 const db=new DatabaseSync(join(dir,'sample.db'))
 try{db.exec(`CREATE TABLE listings(listing_id TEXT PRIMARY KEY,title TEXT,price INTEGER,kilometres INTEGER,year INTEGER,make TEXT,model TEXT,url TEXT,date_scraped TEXT,is_new INTEGER DEFAULT 1,location TEXT,specs TEXT,listed_as TEXT);
WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<100000)
INSERT INTO listings(listing_id,title,price,kilometres,year,make,model,url,date_scraped,location,specs,listed_as)
SELECT i,'Example '||i,2000+((i*7919)%20001),10000+i,2019,case when i%5=0 then 'Yamaha' else 'Mazda' end,'Model'||(i%500),
'https://www.trademe.co.nz/a/motors/'||case when i%5=0 then 'motorbikes/motorbikes/sports/yamaha' else 'cars/mazda/example' end||'/listing/'||i,datetime('now'),'Auckland',json_object('Transmission','Manual','Fuel type','Petrol','Engine size',case when i%5=0 then '321cc' else '1998cc' end),'classifieds' FROM ids;`)}finally{db.close()}
}

// Exercise the UI shipped in each image. Time from opening Filters or clicking
// a type to the second animation frame after both rows and markets arrive.
async function switches(){
 const frame=()=>new Promise(resolve=>requestAnimationFrame(resolve))
 const $=s=>document.querySelector(s)
 async function until(ready){
  const end=performance.now()+8000
  while(!ready()){
   if(performance.now()>end)throw Error('Timed out at '+$('#count')?.textContent)
   await frame()
  }
 }
 await until(()=>$('tbody tr')&&$('#summary article'))
 const samples={}
 performance.setResourceTimingBufferSize(3000)
 for(let i=0;i<10;i++){
  for(const [type,total,markets] of [['motorcycle',20000,100],['car',80000,400],['',100000,500]]){
   const button=$('.vehicle-types [data-type="'+type+'"]')
   const start=performance.now()
   let dom=0,mutations=0
   const observer=new MutationObserver(records=>{
    mutations+=records.length
    if(!dom&&$('#count')?.textContent.startsWith(total+' ')&&$('#summary').childElementCount===markets)dom=performance.now()
   })
   observer.observe(document.body,{subtree:true,childList:true})
   if(button)button.click()
   else{
    $('[data-act="filter"]').click()
    await until(()=>$('dialog[open] [name=vehicle_type]'))
    const select=$('dialog [name=vehicle_type]')
    select.value=type
    select.dispatchEvent(new Event('change'))
    $('dialog form').requestSubmit()
   }
   await until(()=>!$('dialog[open]')&&$('#count')?.textContent.startsWith(total+' ')&&
    $('tbody tr')&&$('#summary').childElementCount===markets)
   await frame()
   await frame()
   const end=performance.now()
   observer.disconnect()
   const browse=performance.getEntriesByType('resource').findLast(r=>r.startTime>=start&&r.name.endsWith('/api/browse'))
   if(!browse||!dom)throw Error('Missing timing sample for '+type)
   const worker=browse.serverTiming.find(t=>t.name==='worker')?.duration
   if(i)for(const [stage,value] of Object.entries({total:end-start,dispatch:browse.startTime-start,
    request:browse.responseEnd-browse.startTime,worker,commit:dom-browse.responseEnd,
    frames:end-dom,mutations,bytes:browse.encodedBodySize})){
    if(!Number.isFinite(value))throw Error('Missing '+stage)
    ;(samples[(type||'all')+' '+stage]??=[]).push(value)
   }
  }
 }
 return samples
}

async function browserCheck(id){
 const driver='http://'+docker('port',id,'9515/tcp')
 docker('exec','-d',id,'chromedriver','--port=9515','--allowed-ips=')
 for(let i=0;i<50;i++){
  if(await fetch(driver+'/status').then(r=>r.ok).catch(()=>false))break
  await wait(100)
 }
 async function post(route,body){
  const res=await fetch(driver+route,{method:'POST',body:JSON.stringify(body)})
  const {value}=await res.json()
  if(!res.ok||value?.error)throw Error(JSON.stringify(value))
  return value
 }
 const session=await post('/session',{capabilities:{alwaysMatch:{browserName:'chrome',timeouts:{script:90000},
  'goog:chromeOptions':{binary:'/usr/lib/chromium/chromium-headless-shell',args:['--no-sandbox','--window-size=1280,900']}}}})
 const path='/session/'+session.sessionId
 try{
  await post(path+'/url',{url:'http://127.0.0.1:5000/'})
  const samples=await post(path+'/execute/async',{script:`const done=arguments[0];(${switches})().then(done,e=>done({error:e.message}))`,args:[]})
  assert.ok(!samples.error,samples.error)
  for(const [name,v] of Object.entries(samples))console.log('browser',name,median(v).toFixed(2),'p95',p95(v).toFixed(2))
 }finally{await fetch(driver+path,{method:'DELETE'})}
}

async function benchmark(image,cacheTypes){
 const id=docker('run','--rm','-d','-p','127.0.0.1::5000','-p','127.0.0.1::9515','--shm-size=512m','--mount','type=bind,source='+dir+',target=/fixture,readonly',
  '--entrypoint','bash',image,'-c','cp /fixture/sample.db /data/motorwatch.db && exec motors')
 try{
  const base='http://'+docker('port',id,'5000/tcp')+'/api/'
  for(let i=0;i<120;i++){
   if(await fetch(base+'health').then(async r=>{await r.text();return r.ok}).catch(()=>false))break
   await wait(250)
  }
  const revisions=new Map(),times={}
  async function browse(label,vehicle_type,page=0,specs={}){
   const known=cacheTypes||page?revisions.get(vehicle_type):undefined
   const start=performance.now()
   const r=await fetch(base+'browse',{method:'POST',headers:{'X-Local-Run':'1'},body:JSON.stringify({
    known,scope:{vehicle_type,specs},tab:'All',sort:'delta',dir:1,size:20,page
   })})
   const body=await r.text(),elapsed=performance.now()-start
   assert.ok(r.ok,body.slice(0,120))
   const data=JSON.parse(body)
   assert.equal(data.total,vehicle_type==='car'?80000:vehicle_type?20000:100000)
   assert.equal(data.rows.length,20)
   revisions.set(vehicle_type,data.revision)
   const sample=times[label]??={ms:[],bytes:[],worker:[]}
   sample.ms.push(elapsed)
   sample.bytes.push(Buffer.byteLength(body))
   sample.worker.push(Number(r.headers.get('Server-Timing')?.match(/worker;dur=([\d.]+)/)?.[1]))
  }
  await browse('cold',null)
  for(let i=0;i<15;i++){
   await browse('bike','motorcycle')
   await browse('bikePage','motorcycle',1)
   await browse('car','car')
   await browse('all',null)
   await browse('bike321','motorcycle',0,{'Engine size':'321'})
   await browse('bike321Page','motorcycle',1,{'Engine size':'321'})
   await browse('reset',null)
  }
  console.log(image)
  for(const [key,{ms,bytes,worker}] of Object.entries(times)){
   console.log(key,median(ms).toFixed(2)+' ms','p95',p95(ms).toFixed(2),median(worker)+' worker ms',median(bytes)+' decoded bytes')
  }
  await browserCheck(id)
 }finally{docker('stop','-t','2',id)}
}
try{
 seed()
 if(images.length===2)await benchmark(images[0],false)
 await benchmark(images.at(-1),true)
}finally{rmSync(dir,{recursive:true,force:true})}
