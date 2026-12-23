// What happens when Trade Me, the browser or the server itself fails.
import {suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {readdirSync,readFileSync,readlinkSync} from 'node:fs'
import {join} from 'node:path'
import {startApp} from '../world/app.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

const watch=(name,make,model)=>({name,filter:{make,model:[model]}})
const mx5=watch('MX-5','mazda','mx-5')
async function start(t,watches,cars=market()){
 const site=await fakeTradeMe(t,cars),app=await startApp(t,{site})
 for(const w of watches)await app.addWatch(w)
 return {app,site}
}

suite('failures',{concurrency:2},()=>{
 test('S-08 an unknown model is explained and the other watches still run',async t=>{
  const {app}=await start(t,[watch('Typo','mazda','mx5'),mx5])
  const result=await app.run('scraper')
  assert.match(result,/^Incomplete: 4 listings seen, 4 new/)
  assert.match(result,/Trade Me has no page for this make and model/)
  const {checks}=await app.get('dashboard'),[typo,good]=await app.watches()
  assert.match(checks.find(c=>c.watch===typo.id).problem,/no page for this make/)
  assert.equal(checks.find(c=>c.watch===good.id).problem,null)
 })

 test('S-09 two failures in a row stop the run and close nothing it could not read',async t=>{
  const others=['a','b','c'].map(model=>car(model.charCodeAt(0),{model}))
  const {app,site}=await start(t,[mx5,...others.map(({model})=>watch('Watch '+model,'mazda',model))],[...market(),...others])
  await app.run('scraper')
  site.requests.length=0
  // The first search works and then the site goes blank.
  site.answer=(url,reply)=>!url.pathname.includes('/mx-5/')&&reply('')
  const result=await app.run('scraper')
  assert.match(result,/^Incomplete: /)
  assert.match(result,/1 more not tried/)
  assert.ok(site.requests.every(url=>!url.includes('/mazda/c/')))
  const listings=await app.listings()
  assert.deepEqual(others.map(c=>listings.get(c.id).expired_at),[null,null,null])
 })

 test('S-11 four failed detail pages stop the detail reading, and the listings are kept',async t=>{
  const {app,site}=await start(t,[mx5],Array.from({length:9},(_,i)=>car(101+i,{km:60000+i*1000})))
  site.answer=(url,reply)=>url.pathname.includes('/listing/')&&reply('<h1>Something went wrong</h1>')
  assert.match(await app.run('scraper'),/^9 listings seen, 9 new, .* 0 details updated, 9 unavailable$/)
  assert.equal(site.details().length,6)
  assert.equal((await app.listings()).size,9)
 })

 test('S-12 a server killed during a search recovers on the next run',async t=>{
  const {app,site}=await start(t,[mx5])
  site.answer=url=>url.pathname.includes('/listing/')
  await app.post('scraper')
  await app.until('the first vehicles',20,async()=>(await app.listings()).size===4)
  await app.stop('SIGKILL')
  await app.launch()
  assert.equal((await app.get('runs'))[0].result,'interrupted')
  site.answer=()=>false
  assert.match(await app.run('scraper'),/^4 listings seen, 0 new, 0 closed .* 4 details updated/)
 })

 // Programs that still run with this app's temporary folder.
 const running=dir=>readdirSync('/proc').filter(pid=>/^\d+$/.test(pid)&&Number(pid)!==process.pid).filter(pid=>{
  try{
   return !readlinkSync(`/proc/${pid}/exe`).endsWith('/motors')&&readFileSync(`/proc/${pid}/environ`,'utf8').includes(dir+'/tmp')
  }catch{return false}
 })
 // Without coverage, the server's own profile lands in the same folder.
 const leftBehind=app=>readdirSync(join(app.dir,'tmp')).filter(name=>!name.endsWith('.profraw'))
 test('S-13 a browser that does not start is reported, and the next run works',async t=>{
  const {app}=await start(t,[mx5])
  app.driver('exit 1\n')
  assert.match(await app.run('scraper'),/^Error: ChromeDriver exited/)
  app.workingDriver()
  assert.match(await app.run('scraper'),/^4 listings seen/)
  await app.until('the browser to close',10,()=>running(app.dir).length===0)
  assert.deepEqual(leftBehind(app),[])
 })

 test('S-23 a browser process that closes late leaves no files behind',async t=>{
  const {app}=await start(t,[mx5])
  // This one outlives the driver, then writes to the browser's temporary folder.
  app.driver(`(while kill -0 $$ 2>/dev/null; do /bin/sleep .05; done; /bin/sleep .5; /bin/mkdir -p "$TMPDIR/late") &
exec ${process.execPath} ${join(import.meta.dirname,'../world/driver.mjs')} "$@"\n`)
  assert.match(await app.run('scraper'),/^4 listings seen/)
  await app.until('the browser to close',10,()=>running(app.dir).length===0)
  assert.deepEqual(leftBehind(app),[])
 })

 test('S-13 without a browser the search fails with a reason',async t=>{
  const app=await startApp(t)
  await app.addWatch(mx5)
  assert.match(await app.run('scraper'),/^Error: No such file/)
 })
})
