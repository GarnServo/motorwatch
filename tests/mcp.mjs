// Run against the Dockerfile's build stage with a fresh, disposable data directory.
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'

const docker=(...args)=>execFileSync('docker',args,{encoding:'utf8'}).trim()
const id=docker('run','-d','--rm','-p','127.0.0.1::5000','-e','BIND=0.0.0.0:5000',
 process.argv[2]||'motorwatch-mcp-check','/motors')
try {
 const base='http://'+docker('port',id,'5000/tcp')
 const post=(path,body,headers={})=>fetch(base+path,{method:'POST',headers:{
  'Content-Type':'application/json','X-Local-Run':'1',...headers},body:JSON.stringify(body)})
 let token
 const rpc=(method,params={})=>post('/mcp',{jsonrpc:'2.0',id:1,method,params},token?{Authorization:'Bearer '+token}:{}).then(r=>r.json())
 const call=async(name,args={})=>{
  const {result}=await rpc('tools/call',{name,arguments:args})
  assert.ok(!result.isError,result.content[0].text)
  assert.deepEqual(result.structuredContent,JSON.parse(result.content[0].text))
  return result.structuredContent
 }
 for(let i=0;i<40;i++){
  if(await fetch(base+'/api/health').then(r=>r.ok).catch(()=>false))break
  await sleep(100)
 }
 assert.equal((await post('/mcp',{})).status,404)
 const toggle=value=>post('/api/settings',{key:'mcp',value,previous:!value})
 assert.ok((await toggle(true)).ok)
 assert.equal((await post('/mcp',{},{Origin:'https://example.org'})).status,403)
 assert.equal((await fetch(base+'/mcp')).status,405)
 assert.equal((await rpc('initialize',{protocolVersion:'2025-06-18'})).result.serverInfo.name,'Motorwatch')
 assert.equal((await post('/mcp',{jsonrpc:'2.0',method:'notifications/initialized'})).status,202)
 const tools=(await rpc('tools/list')).result.tools
 assert.equal(tools.length,12)
 assert.ok(tools.every(t=>t.outputSchema&&t.annotations))
 for(const protocolVersion of ['2025-06-18','2025-11-25']){
  assert.equal((await rpc('initialize',{protocolVersion})).result.protocolVersion,protocolVersion)
 }
 assert.equal((await post('/mcp',{},{'MCP-Protocol-Version':'bad'})).status,400)
 const name='Manual Commodore'
 const filters={make:'holden',model:'commodore',max_price:4999,max_kms:249999,attributes:{Transmission:'Manual'}}
 // Without a channel the watch only collects.
 const quiet=await call('watch_vehicle',{name,...filters,interval:1440})
 assert.equal(quiet.watch.alert.mode??'off','off')
 const subscription={name,channel:'discord',interval:60}
 const failed=async(name,args)=>assert.equal((await rpc('tools/call',{name,arguments:args})).result.isError,true)
 await failed('watch_vehicle',{name,...filters,interval:15})
 await failed('run_search',{name:'Missing'})
 await failed('update_watch',subscription)
 await failed('listings',{sql:'select 1'})
 const secret='https://discord.com/api/webhooks/fixture/never-send'
 assert.ok((await post('/api/channels',{channel:'discord',value:{enabled:true,secret}})).ok)
 assert.equal((await call('update_watch',subscription)).changed,true)
 const cfg=await call('configuration')
 assert.ok(!JSON.stringify(cfg).includes(secret))
 assert.deepEqual(cfg.channels,['discord'])
 assert.equal(cfg.watches[0].id,quiet.watch.id)
 assert.deepEqual(cfg.watches[0].alert,{mode:'all',max_price:4999,channels:['discord']})
 assert.equal(cfg.watches[0].filter.attributes.Transmission,'Manual')
 assert.equal(cfg.watches[0].filter.max_kms,249999)
 assert.equal(cfg.watches[0].filter.max_price,undefined)
 assert.equal(cfg.watches[0].interval,60)
 assert.deepEqual((await call('listings',filters)).items,[])
 assert.equal((await call('status')).busy,false)
 const watch={...filters,...subscription,name:'Watch',min_discount:10}
 assert.equal((await call('preview_watch',watch)).saved,false)
 assert.equal((await call('configuration')).watches.length,1)
 // Block the staging file. A failed save must leave the watches as they were.
 docker('exec',id,'mkdir','/work/data/watches.json.tmp')
 await failed('watch_vehicle',watch)
 assert.deepEqual(await call('configuration'),cfg)
 docker('exec',id,'rmdir','/work/data/watches.json.tmp')
 assert.equal((await call('watch_vehicle',watch)).changed,true)
 assert.equal((await call('watch_vehicle',watch)).changed,false)
 await failed('watch_vehicle',{...watch,interval:15})
 assert.equal((await call('configuration')).watches.length,2)
 const target={name:watch.name}
 assert.deepEqual((await call('search_listings',target)).items,[])
 assert.equal((await call('market_summary',filters)).count,0)
 const update=await call('update_watch',{...target,max_price:5999,min_discount:null,interval:120})
 assert.equal(update.watch.alert.mode,'all')
 assert.equal(update.watch.alert.max_price,5999)
 assert.equal((await call('pause_watch',target)).watch.paused,true)
 assert.equal((await call('pause_watch',target)).changed,false)
 const resumed=(await call('resume_watch',target)).watch
 assert.equal(resumed.paused,undefined)
 assert.equal(resumed.interval,120)
 const admin=async data=>{
  const res=await post('/api/mcp-access',data)
  assert.ok(res.ok)
  return res.json()
 }
 assert.ok((await admin({action:'status'})).last)
 await admin({action:'mode',read_only:true,require_token:false})
 assert.ok((await rpc('tools/list')).result.tools.every(t=>t.annotations.readOnlyHint))
 assert.equal((await rpc('tools/call',{name:'run_search',arguments:{name}})).error.code,-32003)
 await admin({action:'mode',read_only:false,require_token:false})
 const created=await admin({action:'create',name:'Assistant',read_only:true})
 assert.equal((await post('/mcp',{})).status,401)
 token=created.token
 assert.equal(token.length,64)
 assert.equal((await rpc('tools/call',{name:'pause_watch',arguments:target})).error.code,-32003)
 assert.ok(!JSON.stringify(await call('configuration')).includes(token))
 assert.ok(!JSON.stringify(await admin({action:'status'})).includes(token))
 await admin({action:'revoke',name:'Assistant'})
 assert.equal((await post('/mcp',{},{Authorization:'Bearer '+token})).status,401)
 assert.equal((await post('/mcp',{})).status,401)
 token=(await admin({action:'create',name:'Writer',read_only:false})).token
 // The build stage has no Chromium. Verify dispatch without contacting Trade Me.
 const run=await call('run_search',{name})
 assert.ok(Number.isInteger(run.id))
 assert.equal((await call('status')).runs[0].id,run.id)
 assert.equal((await call('status',{id:run.id})).id,run.id)
 const instant={...watch,name:'Initial run',run_now:true}
 for(let i=0;i<50&&(await call('status')).busy;i++)await sleep(50)
 const started=await call('watch_vehicle',instant)
 assert.ok(Number.isInteger(started.run?.id))
 assert.equal((await call('watch_vehicle',instant)).changed,false)
 assert.equal((await call('status')).runs.length,2)
 assert.ok((await toggle(false)).ok)
 assert.equal((await post('/mcp',{})).status,404)
 console.log('MCP smoke test passed')
} finally {
 docker('stop','-t','1',id)
}
