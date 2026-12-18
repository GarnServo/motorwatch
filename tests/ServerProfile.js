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
