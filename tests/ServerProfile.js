// Exercise the application container with no client browser in its cgroup.
const id=process.argv[2],exec=(...args)=>require('child_process').execFileSync('docker',['exec',id,...args],{encoding:'utf8'})
const sleep=ms=>Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,ms)
const snapshot=label=>{
 const metrics=exec('bash','-c',`p=$(grep -l '^motors$' /proc/[0-9]*/comm | head -1); p=\${p%/*}
 cat /sys/fs/cgroup/memory.current
 grep -E '^(file|anon|kernel) ' /sys/fs/cgroup/memory.stat
 grep -E '^(VmRSS|VmHWM|Threads|RssAnon)' "$p/status"
 cat "$p/io"
 awk '{s+=$1} END {printf "%.0f\\n",s}' "$p"/task/*/schedstat`)
 console.log('SERVER',label,metrics.trim().replace(/\s+/g,' '))
}
const request=(route,body='',count=1)=>{
 const data=body?JSON.stringify(body):''
 const cmd=`set -e
 for ((i=0;i<${count};i++));do
 exec 3<>/dev/tcp/127.0.0.1/5000
 printf '%s' "$1" >&3
 read -r status <&3
 [[ "$status" == *" 200 "* ]] || { cat <&3;exit 1; }
 cat <&3 > /dev/null
 exec 3>&-
 done`
 const now=Date.now()
 exec('bash','-c',cmd,'bash',(data?'POST':'GET')+' /api/'+route+' HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nX-Local-Run: 1\r\nContent-Type: application/json\r\nContent-Length: '+data.length+'\r\n\r\n'+data)
 console.log('SERVER',route,count,Date.now()-now)
}
const args={scope:{outside:false,specs:{}},tab:'Active',sort:'delta',dir:1,size:10,page:0}
if(process.argv[3]==='changes'){
 snapshot('seed')
 request('browse',args)
 snapshot('cold')
 for(const [name,sql] of [
  ['heartbeat',"UPDATE listings SET last_seen=datetime('now') WHERE listing_id='42'"],
  ['price',"UPDATE listings SET price=12345 WHERE listing_id='42'"],
  ['edit',"UPDATE listings SET title='Renamed',model='Changed',specs=json_object('Transmission','Auto') WHERE listing_id='42'"],
  ['insert',"INSERT INTO listings(listing_id,make,model,price,date_scraped) VALUES('new','BMW','Model1',12000,'2099-01-01')"],
  ['delete',"DELETE FROM listings WHERE listing_id='new'"],
  ['batch',"UPDATE listings SET price=price+1 WHERE rowid<=100"],
  ['overflow',"UPDATE listings SET price=price+1 WHERE rowid<=5000"]
 ]){
  exec('sql',sql)
  request('browse',args)
  snapshot(name)
 }
 // Measure server thread CPU independently of Docker exec, bash and TCP setup.
 const cpu=()=>Number(exec('bash','-c',`p=$(grep -l '^motors$' /proc/[0-9]*/comm | head -1)
 awk '{s+=$1} END {printf "%.0f",s}' "\${p%/*}"/task/*/schedstat`))
 for(const [route,body] of [
  ['vehicle',{scope:args.scope,id:'999'}],
  ['browse',{...args,size:100}]
 ]){
  request(route,body)
  const samples=[]
  for(let i=0;i<3;i++){
   const before=cpu()
   request(route,body,100)
   samples.push(Math.round((cpu()-before)/1e5)/10)
  }
  console.log('SERVER cpu-ms-per-100',route,samples)
 }
 process.exit(0)
}
snapshot('seed')
sleep(65000)
snapshot('idle')
request('browse',args)
snapshot('cold')
request('browse',args,100)
snapshot('same')
for(let i=0;i<3;i++){
 exec('sql',"INSERT INTO runs(job,started,result) VALUES('test-email',datetime('now'),'fixture')")
 request('browse',args)
 snapshot('run-only'+i)
}
sleep(130000)
snapshot('evicted')
