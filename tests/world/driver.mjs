// Stands in for chromedriver on PATH. Passes everything to the real one and
// adds flags so that every hostname resolves to the fake Trade Me.
import {createServer,request} from 'node:http'
import {spawn} from 'node:child_process'

// Motorwatch asks for port 9515. app.mjs forwards that to this port instead, so
// that several apps can search at the same time.
const {DRIVER_PORT:port,REAL_DRIVER_PORT:real,FAKE_SITE_PORT}=process.env
const env={...process.env}
for(const name of ['HTTP_PROXY','LLVM_PROFILE_FILE'])delete env[name]
// Motorwatch kills this process outright. The closed pipe then stops the real driver.
spawn('/bin/sh',['-c',`/usr/local/bin/chromedriver --port=${real} >/dev/null 2>&1 & driver=$!; read -r _; kill $driver`],
 {env,stdio:['pipe','ignore','ignore']})
createServer(async(req,res)=>{
 let body=Buffer.concat(await req.toArray())
 if(req.method==='POST'&&req.url==='/session'){
  const session=JSON.parse(body)
  session.capabilities.alwaysMatch['goog:chromeOptions'].args.push('--ignore-certificate-errors',
   '--host-resolver-rules=MAP * 127.0.0.1:'+FAKE_SITE_PORT)
  body=Buffer.from(JSON.stringify(session))
 }
 const headers={...req.headers,host:'127.0.0.1:'+real,'content-length':body.length}
 delete headers['transfer-encoding']
 request({host:'127.0.0.1',port:real,method:req.method,path:req.url,headers},reply=>{
  res.writeHead(reply.statusCode,reply.headers)
  reply.pipe(res)
  // Motorwatch hides why a browser did not start. This goes to the server log.
  if(reply.statusCode>=400&&req.url==='/session')reply.on('data',data=>console.error('Browser start failed: '+data))
 }).on('error',()=>res.writeHead(502).end()).end(body)
}).listen(port,'127.0.0.1')
