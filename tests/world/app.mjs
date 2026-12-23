// Starts the real Motorwatch server with its own data, key and message receiver.
import assert from 'node:assert/strict'
import {spawn} from 'node:child_process'
import {createCipheriv,randomBytes} from 'node:crypto'
import {createServer} from 'node:http'
import {connect} from 'node:net'
import {mkdirSync,mkdtempSync,writeFileSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {setTimeout as sleep} from 'node:timers/promises'

export async function until(label,seconds,check){
 const end=Date.now()+seconds*1000
 for(;;){
  const value=await check()
  if(value)return value
  if(Date.now()>end)throw Error('Timed out waiting for '+label)
  await sleep(50)
 }
}
// A port that no other test gets, even if it is first used much later. Linux
// gives out ports from 32768 by itself, so stay below those. Browsers refuse a few below 20000.
function freePort(){
 for(let port=20000;port<30000;port++){
  try{mkdirSync(join(tmpdir(),'port-'+port));return port}catch(e){if(e.code!=='EEXIST')throw e}
 }
}

// The saved channels are encrypted. Writing them here allows a local address,
// which the settings page refuses.
function saveChannels(data,keys,channels){
 const key=randomBytes(32),iv=randomBytes(12),cipher=createCipheriv('aes-256-gcm',key,iv)
 const body=Buffer.concat([cipher.update(JSON.stringify(channels)),cipher.final()])
 writeFileSync(join(keys,'master.key'),key,{mode:0o600})
 writeFileSync(join(data,'notifications.enc'),Buffer.concat([iv,body,cipher.getAuthTag()]))
}

// `t` is the running test. Options:
//   site      the fake Trade Me. Without it, searches fail because there is no browser.
//   live      use the real Trade Me instead.
//   channels  names that deliver to `app.inbox`, or full settings for one channel.
//   files     documents to place in the data folder before the first start.
export async function startApp(t,{site,live,channels=[],files={}}={}){
 const dir=mkdtempSync(join(tmpdir(),'app-')),[data,keys,bin,tmp]=['data','keys','bin','tmp'].map(name=>join(dir,name))
 for(const path of [data,keys,bin,tmp])mkdirSync(path)
 // Status for each channel's next replies. `null` never answers.
 const inbox=[],reply={}
 const receiver=createServer(async(req,res)=>{
  const [channel,query='']=req.url.slice(1).split('?'),text=String(Buffer.concat(await req.toArray()))
  if(reply[channel]===null)return
  const status=reply[channel]??204
  if(status<300)inbox.push({channel,query,message:req.headers['content-type'].startsWith('application/json')?JSON.parse(text):text})
  res.writeHead(status,status===302?{Location:'/elsewhere'}:{}).end()
 })
 await new Promise(done=>receiver.listen(0,'127.0.0.1',done))
 const settings={email:{},discord:{},generic:{}}
 for(const entry of channels){
  if(typeof entry==='string')settings[entry]={enabled:true,secret:`http://127.0.0.1:${receiver.address().port}/${entry}`}
  else Object.assign(settings,entry)
 }
 if(channels.length)saveChannels(data,keys,settings)
 for(const [name,value] of Object.entries(files))writeFileSync(join(data,name),typeof value==='string'?value:JSON.stringify(value))
 const driver=script=>writeFileSync(join(bin,'chromedriver'),'#!/bin/sh\n'+script,{mode:0o755})
 const workingDriver=()=>driver(`exec ${process.execPath} ${import.meta.dirname}/driver.mjs "$@"\n`)
 if(site)workingDriver()
 if(live)driver('unset HTTP_PROXY\nexec /usr/local/bin/chromedriver "$@"\n')

 // Motorwatch reaches its browser driver through this proxy.
 let driverPort
 const proxy=createServer()
 proxy.on('connect',(req,client)=>{
  const [host,port]=req.url.split(':')
  const server=connect(port==='9515'?driverPort:port,host,()=>{
   client.write('HTTP/1.1 200 OK\r\n\r\n')
   client.pipe(server).pipe(client)
  })
  server.on('error',()=>client.destroy())
  client.on('error',()=>server.destroy())
 })
 await new Promise(done=>proxy.listen(0,'127.0.0.1',done))

 let log='',child,exited
 // `beforeStop` holds what must end while the server still answers, such as open pages.
 const app={data,keys,dir,inbox,reply,until,beforeStop:[]}
 async function launch(port){
  port??=freePort()
  driverPort=live?9515:freePort()
  app.base='http://127.0.0.1:'+port
  child=spawn('/usr/local/bin/motors',{env:{...process.env,DATA_DIR:data,KEY_DIR:keys,TMPDIR:tmp,BIND:'127.0.0.1:'+port,
   PATH:bin,HTTP_PROXY:'http://127.0.0.1:'+proxy.address().port,
   // %c keeps the counts of a server that is killed.
   LLVM_PROFILE_FILE:(process.env.COVERAGE_DIR??tmp)+'/%p%c.profraw',
   DRIVER_PORT:driverPort,REAL_DRIVER_PORT:freePort(),FAKE_SITE_PORT:site?.port}})
  for(const pipe of [child.stdout,child.stderr])pipe.on('data',chunk=>{log+=chunk})
  // A killed server can leave its driver holding the pipes, so do not wait for them.
  exited=new Promise(done=>child.on('exit',done))
  await until('the server to start',10,()=>{
   assert.ok(child.exitCode===null&&child.signalCode===null,'Server stopped: '+log)
   return fetch(app.base+'/api/health').then(r=>r.ok).catch(()=>false)
  })
 }
 async function stop(signal){
  child.kill(signal)
  await exited
  for(const pipe of [child.stdout,child.stderr])pipe.destroy()
 }
 t.after(async()=>{
  try{for(const end of app.beforeStop)await end()}
  finally{
   await stop()
   // An open server would keep the whole run waiting.
   for(const server of [receiver,proxy]){server.close();server.closeAllConnections()}
  }
  if(!t.passed)console.log(`--- ${t.name}\nServer log:\n${log}Trade Me requests:\n${site?.requests.join('\n')??'none'}\nMessages received: ${JSON.stringify(inbox)}`)
 })
 const get=route=>fetch(app.base+'/api/'+route).then(r=>r.json())
 const send=(path,body,headers={})=>fetch(app.base+path,{method:'POST',
  headers:{'Content-Type':'application/json','X-Local-Run':'1',...headers},body:JSON.stringify(body)})
 const post=async(route,body={})=>{
  const res=await send('/api/'+route,body),value=await res.json()
  assert.ok(res.ok,`${route}: ${value.error}`)
  return value
 }
 Object.assign(app,{
  get,send,post,launch,stop,driver,workingDriver,
  log:()=>log,
  // The message of a request that must be refused.
  async refused(route,body){
   const res=await send('/api/'+route,body)
   assert.equal(res.status,400,route+' was accepted')
   return (await res.json()).error
  },
  watches:async()=>(await get('settings')).watches,
  saveWatch:(previous,value)=>post('settings',{key:'watch',previous,value}),
  async addWatch(value){
   const {watches}=await app.saveWatch(null,{interval:0,...value})
   return watches.at(-1)
  },
  idle:()=>until('the job to finish',60,async()=>!(await get('health')).busy),
  // Start a job, wait for it to end and return its result text.
  async run(job,body){
   const {id}=await post(job,body)
   await app.idle()
   return (await get('runs')).find(run=>run.id===id).result
  },
  async listings(){
   const {rows}=await post('browse',{q:'',location:'',model:'',tab:'All',sort:'price',dir:1,saved:[],
    low:0,high:1e7,page:0,size:100,scope:{outside:true,specs:{}}})
   return new Map(rows.map(row=>[row.listing_id,row]))
  }
 })
 await launch()
 return app
}
