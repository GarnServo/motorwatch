# PowerShell 7, Node 20+ and Docker Desktop. Run in the Motorwatch root.
# No host ports or host volumes. The runtime is disconnected from external networks.
param([ValidateRange(1000,250000)][int]$Rows=250000,[ValidateRange(1,480)][int]$Minutes=60,[switch]$Benchmark,[switch]$Profile,[switch]$Server,[switch]$Changes,[switch]$History,[switch]$Photos,[ValidateRange(1,250)][int]$PhotoBatches=4,[switch]$Charts,[switch]$Replay,[switch]$Quick,[switch]$Production)
$ErrorActionPreference='Stop'
if ($Production -and ($Quick -or $Profile -or $Charts -or $Replay -or $Server -or $Changes -or $Photos -or $Benchmark)){throw 'Run -Production separately'}
if ($PSBoundParameters.ContainsKey('PhotoBatches') -and !$Photos){throw 'Use -PhotoBatches with -Photos'}
if ($Photos -and ($Quick -or $Benchmark -or $Server -or $Charts -or $Changes -or $Replay -or $Profile -or $Rows -ne 250000)){throw 'Run -Photos separately at 250000 rows'}
if ($History -and !$Changes){throw 'Use -History with -Changes'}
if ($Quick -and !$PSBoundParameters.ContainsKey('Rows')){$Rows=25000}
if ($Quick -and ($Replay -or $Profile -or $Charts -or $Server -or $Changes -or $Benchmark)){throw 'Run -Quick separately'}
if (($Benchmark -or $Profile -or $Charts -or $Replay) -and $Rows -ne 250000){throw 'Benchmark expects 250000 rows'}
$tag="mw-soak-"+[guid]::NewGuid().ToString('N')
$df=Get-Content Dockerfile -Raw
if (!$Replay -and !$Changes -and !$Server -and !$Production){
 $hooks=node "$PSScriptRoot/ui-fixture.mjs"
 if($LASTEXITCODE -or !$hooks){throw 'Browser fixture setup failed'}
 $df=$df.Replace('COPY src src',"COPY src src"+[char]10+($hooks -join [char]10))
}
if ($Replay){
 # Reconstruct only the old embedded UI inside the disposable image.
 foreach($asset in 'app.js','app.css','index.html'){
  $original=git show "bdfa92a:src/$asset"
  if($LASTEXITCODE){throw 'Historical UI unavailable'}
  $df=$df.Replace("COPY src src","COPY src src`nCOPY <<'END_ASSET' src/$asset`n"+($original -join "`n")+"`nEND_ASSET")
 }
}
$helper=Get-Content "$PSScriptRoot/profiling/SqlProbe.rs" -Raw
$df=$df.Replace('FROM debian:',"COPY <<'RUST_PROBE' src/bin/sql.rs`n$helper`nRUST_PROBE`nRUN --mount=type=cache,target=/work/target,sharing=locked --mount=type=cache,target=/usr/local/cargo/registry cargo build --locked --release --bin sql -j 3 && cp target/release/sql /sql`nFROM debian:").Replace('ENTRYPOINT','COPY --from=build /sql /usr/local/bin/'+[char]10+'ENTRYPOINT')

$df | docker build -t $tag -f - .
if ($LASTEXITCODE){throw 'Build failed'}
try{
 $id=docker run --rm --init --network none --shm-size=512m -d $tag
 if ($LASTEXITCODE){throw 'Container startup failed'}
 Start-Sleep -Seconds 1
 $sql=@'
WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<10000)
INSERT INTO listings(listing_id,title,price,kilometres,year,make,model,url,date_scraped,location,specs,listed_as)
SELECT i,'BMW Example '||i,10000+((i*7919)%10001),10000+i,2019,'BMW','Model'||(i%20),'https://www.trademe.co.nz/a/motors/cars/bmw/example/listing/'||i,datetime('now'),'Auckland',json_object('Transmission','Manual','Body style','Sedan','Fuel type','Petrol'),'classifieds' FROM ids;
'@
 $sql=$sql.Replace("i<10000","i<$Rows")
 # Exercise unique plates, mixed transmissions, multiple dates and expired inventory.
 if($History){
  $sql=$sql.Replace("location,specs,listed_as)","location,specs,listed_as,expired_at)").Replace("datetime('now'),'Auckland'","datetime('now',printf('-%d days',i%365)),'Auckland'").Replace("'Transmission','Manual'","'Number plate',printf('NZ%d',i),'Transmission',CASE WHEN i%2=0 THEN 'Manual' ELSE 'Automatic' END").Replace("'classifieds' FROM ids","'classifieds',CASE WHEN i%100<90 THEN datetime('now') END FROM ids")
  # Concentrate half of inventory in one model and omit specs on every seventh row.
  $sql=$sql.Replace("'Model'||(i%20)","'Model'||(CASE WHEN i%41<20 THEN 0 ELSE i%20 END)").Replace("json_object(","CASE WHEN i%7<>0 THEN json_object(").Replace("'Petrol'),","'Petrol') END,")
 }
 docker exec $id sql $sql
 if ($LASTEXITCODE){throw 'Seeding failed'}
 if ($Server -or $Changes){
  if($Changes){ $mode="changes" } else { $mode="idle" }
  Get-Content "$PSScriptRoot/ServerProfile.js" -Raw | node - $id $mode
  if($LASTEXITCODE){throw 'Server profile failed'}
  return
 }
 docker exec -d $id chromedriver --port=9515
 Start-Sleep -Seconds 1
 $probe=@'
const run=require("child_process").execFileSync
function req(path,data,method=data?'POST':'GET'){
const body=data?JSON.stringify(data):''
const raw=run('docker',['exec','-i','mw-active-stress3','bash','-c','exec 3<>/dev/tcp/127.0.0.1/9515; cat >&3; while IFS= read -r line <&3; do if [[ $line == Content-Length:* ]]; then len=${line//[^0-9]/}; fi; if (( ${#line} <= 1 )); then break; fi; done; head -c "$len" <&3'],{input:method+' /session'+path+' HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: '+Buffer.byteLength(body)+'\r\n\r\n'+body}).toString()
const val=JSON.parse(raw).value
if(val?.error)throw Error(val.message)
return val}
const s=req('',{capabilities:{alwaysMatch:{browserName:"chrome","goog:chromeOptions":{binary:"/usr/lib/chromium/chromium-headless-shell",args:["--no-sandbox","--disable-dev-shm-usage","--disable-background-networking","--enable-precise-memory-info"]}}}})
console.log(s.sessionId)
const path='/'+s.sessionId
if(process.env.MW_RENDER_PROBE){
 req(path+'/goog/cdp/execute',{cmd:'Page.addScriptToEvaluateOnNewDocument',params:{source:`
  new MutationObserver((_,observer)=>{
   if(!document.querySelector('#results tbody tr'))return
   observer.disconnect()
   window.firstRows=performance.now()
   requestAnimationFrame(()=>requestAnimationFrame(()=>window.rowsFrames=performance.now()))
  }).observe(document,{subtree:true,childList:true})
 `}})
}
req(path+'/url',{url:"http://127.0.0.1:5000/"})
Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,12000)
const js=script=>req(path+'/execute/sync',{script,args:[]})
if(typeof js("return typeof listingTotal==='number'?listingTotal:null")!=='number'){
 throw Error('Missing browser fixture bindings '+JSON.stringify(js("return [document.readyState,document.querySelector('#notice')?.textContent,document.querySelectorAll('tbody tr').length,performance.getEntriesByType('resource').map(r=>[r.name,r.responseStatus])]")))
}
if(process.env.MW_RENDER_PROBE)console.log('Navigation to first rows and two frames ms',js('return [window.firstRows,window.rowsFrames]'))
console.log(js(`if(listingTotal!==DATA_ROWS)throw Error('not ready '+listingTotal)
performance.setResourceTimingBufferSize(300)
window.soak={t:performance.now(),n:0,errors:[],times:[],events:[],peak:0}
const a=window.soak;addEventListener("unhandledrejection",e=>a.errors.push(String(e.reason)));addEventListener('error',e=>a.errors.push(e.message))
async function cycle(){
 try{
 const t=performance.now()
 await refresh()
 if(listingTotal!==DATA_ROWS||new Set([...document.querySelectorAll('tbody tr')].map(r=>r.dataset.id)).size!==size)throw Error('incomplete')
 a.times.push(Math.round(performance.now()-t))
 const x=performance.now()
 q='BMW Example 1';page=0;await results();document.body.offsetHeight
 q='';page=a.n%Math.ceil(DATA_ROWS/size);await results();document.body.offsetHeight
 await listingFilters();if(!dialog.open)throw Error('filter failed');dialog.close();
 if(document.querySelector('#notice').textContent)throw Error(document.querySelector('#notice').textContent)
 a.events.push(Math.round(performance.now()-x))
 a.n++
 a.peak=Math.max(a.peak,performance.memory.usedJSHeapSize)
 performance.clearResourceTimings()
 }catch(e){a.errors.push(String(e))}
 if(performance.now()-a.t<720000)setTimeout(cycle,2500)
 else a.done=true
}
setTimeout(cycle,1000)
return [listingTotal,performance.getEntriesByName('dashboard')[0].duration,document.querySelectorAll('*').length]`))
req(path+'/goog/cdp/execute',{cmd:'HeapProfiler.collectGarbage',params:{}})
console.log('seconds, cycles, errors, JS bytes, elements, done / process high-water KiB, RSS KiB, threads, file descriptors, cgroup bytes')
const start=Date.now()
for(let i=0;i<Math.ceil(720000/30000)*2+10;i++){
const wait=start+i*30000-Date.now()
if(wait>0)Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,wait)
if(i%10===0||js('return !!soak.done'))req(path+'/goog/cdp/execute',{cmd:'HeapProfiler.collectGarbage',params:{}})
const m=js("const a=window.soak;return [Math.round((performance.now()-a.t)/1000),a.n,a.errors.length,performance.memory.usedJSHeapSize,document.querySelectorAll('*').length,a.done]")
const p=run("docker",["exec","mw-active-stress3","bash","-c","for t in /proc/[0-9]*;do if grep -qx motors $t/comm;then grep -E 'VmRSS|VmHWM|Threads' $t/status;ls $t/fd | wc -l;fi;done;cat /sys/fs/cgroup/memory.current"]).toString().match(/[0-9]+/g)
console.log('sample',JSON.stringify([m,p]))
if(m[5])break
}
console.log(js("const a=soak;return [a.peak,a.errors.slice(0,4),...[a.times,a.events].map(v=>{v.sort((a,b)=>a-b);return [v.length,v[0],v[Math.floor(v.length/2)],v[Math.floor(v.length*.95)],v.at(-1)]})]"))
if(!js("return !!soak.done && soak.errors.length===0 && soak.n>0"))throw Error("Soak failed or timed out")
'@
 if ($Production){
  $probe=$probe.Substring(0,$probe.IndexOf("req(path+'/url'"))+(Get-Content "$PSScriptRoot/ProductionDashboard.js" -Raw)
 }elseif ($Photos -or $Profile -or $Charts -or $Replay -or $Quick){
  $probe=$probe.Substring(0,$probe.IndexOf('console.log(js('))+(Get-Content "$PSScriptRoot/MemoryProfile.js" -Raw)
  if ($Photos){$probe="process.argv.push('--photos','$PhotoBatches')"+[char]10+$probe}
  if ($Replay){$probe="process.argv.push('--replay')"+[char]10+$probe}
  if ($Quick){$probe="process.argv.push('--quick')"+[char]10+$probe.Replace("250000",[string]$Rows).Replace("12345",$(if($Rows -eq 25000){'12345'}else{[string]$Rows}))}
  if ($Charts){$probe="process.argv.push('--charts')"+[char]10+$probe}
 }elseif ($Benchmark){
  $probe=$probe.Substring(0,$probe.IndexOf('console.log(js('))+(Get-Content "$PSScriptRoot/Chromium250k.js" -Raw)
 }
 $probe.Replace('mw-active-stress3',$id).Replace('DATA_ROWS',[string]$Rows).Replace('720000',[string]($Minutes*60000)) | node
 if ($LASTEXITCODE){throw 'Browser checks failed'}
} finally {
 if ($id){
  docker stop -t 2 $id
  # Docker may return from stop before --rm finishes releasing the image.
  for ($i=0; $i -lt 40; $i++){
   if (!(docker container ls -aq --filter "id=$id")){break}
   Start-Sleep -Milliseconds 250
  }
 }
 docker image rm $tag
 if ($LASTEXITCODE){throw "Could not remove temporary image $tag"}
}
