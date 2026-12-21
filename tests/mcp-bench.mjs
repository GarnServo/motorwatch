// Node 22.13+ and two local Docker build-stage images. No live listings.
import {DatabaseSync} from 'node:sqlite'
import {execFileSync} from 'node:child_process'
import {mkdtempSync,rmSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {setTimeout as sleep} from 'node:timers/promises'
import assert from 'node:assert/strict'

const docker=(...args)=>execFileSync('docker',args,{encoding:'utf8'}).trim()
const dir=mkdtempSync(join(tmpdir(),'mw-bench-'))
const file=join(dir,'motorwatch.db')
const db=new DatabaseSync(file)
db.exec(`CREATE TABLE listings(listing_id TEXT PRIMARY KEY,title TEXT,price INTEGER,kilometres INTEGER,year INTEGER,make TEXT,model TEXT,url TEXT,date_scraped TEXT,is_new INTEGER DEFAULT 1,specs TEXT);
WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100000)
INSERT INTO listings SELECT printf('%09d',i),'Fixture '||i,15000,120000,2007,
CASE WHEN i%5000=0 THEN 'nissan' ELSE 'toyota' END,
CASE WHEN i%5000=0 THEN '350z' ELSE 'corolla' END,
'https://www.trademe.co.nz/a/motors/cars/'||i,datetime('now'),0,'{"Transmission":"Manual"}' FROM n;`)
db.close()
const running=[]
async function instance(image){
 const id=docker('create','-p','127.0.0.1::5000','-e','BIND=0.0.0.0:5000','-e','DATA_DIR=/tmp',image,'/motors')
 running.push(id)
 docker('cp',file,id+':/tmp/motorwatch.db')
 docker('start',id)
 const url='http://'+docker('port',id,'5000/tcp')
 const post=async(path,body)=>{
  const res=await fetch(url+path,{method:'POST',headers:{'Content-Type':'application/json','X-Local-Run':'1'},body:JSON.stringify(body)})
  const data=await res.json()
  assert.equal(res.status,200,JSON.stringify(data.error))
  return data
 }
 for(let i=0;i<100;i++){
  if(await fetch(url+'/api/health').then(r=>r.ok).catch(()=>false))break
  await sleep(100)
 }
 const start=performance.now()
 await post('/api/settings',{key:'mcp',previous:false,value:true})
 console.log(image,'enable ms',Math.round(performance.now()-start),'binary bytes',docker('exec',id,'stat','-c','%s','/motors'))
 return async(name,args)=>{
  const data=await post('/mcp',{id:1,jsonrpc:'2.0',method:'tools/call',params:{name,arguments:args}})
  assert.ok(!data.result.isError,data.result.content[0].text)
  return JSON.parse(data.result.content[0].text)
 }
}
try{
 const servers=[]
 const images=process.argv.slice(2)
 assert.ok(!images.length||images.length===2)
 for(const image of images.length?images:['motorwatch-mcp-baseline','motorwatch-mcp-check'])servers.push(await instance(image))
 const rare={make:'nissan',model:'350z',max_price:19999,attributes:{Transmission:'Manual'}}
 for(const [label,tool,args] of [['rare','listings',rare],['empty','listings',{...rare,model:'missing'}],['common','listings',{make:'toyota',model:'corolla'}],['projected','listings',{make:'toyota',fields:['price']}],['summary','market_summary',{make:'toyota'}],['status','status',{}]]){
  const times=[[],[]]
  const results=await Promise.all(servers.map(fn=>fn(tool,args)))
  assert.deepEqual(...results)
  if(tool==='listings')assert.equal(results[0].items.length,{rare:20,empty:0,common:25,projected:25}[label])
  for(let i=0;i<46;i++)for(const j of [i%2,1-i%2]){
   const t=performance.now()
   const value=await servers[j](tool,args)
   const ms=performance.now()-t
   assert.deepEqual(value,results[j])
   if(i>=5)times[j].push(ms)
  }
  console.log(label,'baseline / candidate median and p95 ms',times.map(a=>{
   a.sort((x,y)=>x-y)
   return [a[20],a[38]].map(v=>+v.toFixed(3))
  }))
  // Only the original pre-index baseline is expected to lose every selective comparison.
  if(!images.length&&(label==='rare'||label==='empty'))assert.ok(times[1][20]<times[0][20],'Selective query regression')
 }
 const read=servers[1]
 const first=await read('listings',{make:'toyota',fields:['price']})
 assert.deepEqual(Object.keys(first.items[0]).sort(),['id','price'])
 assert.equal((await read('listings',{make:'toyota',after:first.next})).items[0].id,'000000026')
 assert.equal((await read('market_summary',rare)).count,20)
 assert.equal((await read('vehicle',{id:'000005000'})).model,'350z')
}finally{
 for(const id of running)docker('rm','-f',id)
 rmSync(dir,{recursive:true,force:true})
}
