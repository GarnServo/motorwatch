// Run against the Dockerfile's build stage with a fresh, disposable data directory.
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'

const docker=(...args)=>execFileSync('docker',args,{encoding:'utf8'}).trim()
const id=docker('run','-d','--rm','-p','127.0.0.1::5000','-e','BIND=0.0.0.0:5000',
 'motorwatch-mcp-check','/motors')
try {
 const base='http://'+docker('port',id,'5000/tcp')
 const post=(path,body,headers={})=>fetch(base+path,{method:'POST',headers:{
  'Content-Type':'application/json','X-Local-Run':'1',...headers},body:JSON.stringify(body)})
 const rpc=(method,params={})=>post('/mcp',{jsonrpc:'2.0',id:1,method,params}).then(r=>r.json())
 const call=async(name,args={})=>{
  const {result}=await rpc('tools/call',{name,arguments:args})
  assert.ok(!result.isError,result.content[0].text)
  return JSON.parse(result.content[0].text)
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
 assert.equal((await rpc('tools/list')).result.tools.length,7)
 const name='Manual Commodore'
 const filters={make:'holden',model:'commodore',max_price:4999,max_kms:249999,attributes:{Transmission:'Manual'}}
 await call('create_search',{name,...filters})
 const subscription={name,channel:'discord',interval:60}
 const failed=async(name,args)=>assert.equal((await rpc('tools/call',{name,arguments:args})).result.isError,true)
 await failed('create_search',{name,...filters})
 await failed('run_search',{name:'Missing'})
 await failed('create_notification',subscription)
 await failed('listings',{sql:'select 1'})
 const secret='https://discord.com/api/webhooks/fixture/never-send'
 assert.ok((await post('/api/channels',{channel:'discord',value:{enabled:true,secret}})).ok)
 await call('create_notification',subscription)
 const cfg=await call('configuration')
 assert.ok(!JSON.stringify(cfg).includes(secret))
 assert.deepEqual(cfg.channels,['discord'])
 assert.equal(cfg.alerts[0].all_matches,true)
 assert.equal(cfg.alerts[0].attributes.Transmission,'Manual')
 assert.equal(cfg.alerts[0].max_kms,249999)
 assert.deepEqual(cfg.schedule.mailer.rows[0].channels,['discord'])
 assert.equal(cfg.schedule.scraper.rows[0].interval,60)
 assert.deepEqual((await call('listings',filters)).items,[])
 assert.equal((await call('status')).busy,false)
 // The build stage has no Chromium. Verify dispatch without contacting Trade Me.
 const run=await call('run_search',{name})
 assert.ok(Number.isInteger(run.id))
 assert.equal((await call('status')).runs[0].id,run.id)
 assert.ok((await toggle(false)).ok)
 assert.equal((await post('/mcp',{})).status,404)
 console.log('MCP smoke test passed')
} finally {
 docker('stop','-t','1',id)
}
