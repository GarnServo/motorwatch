// Uses the real clock, so it waits for the next minute to begin.
import {after,suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {setTimeout as sleep} from 'node:timers/promises'
import {join} from 'node:path'
import {DatabaseSync} from 'node:sqlite'
import {startApp} from '../world/app.mjs'
import {closeBrowser,openPage} from '../world/browser.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

after(closeBrowser)

// A daily watch that is due when the next Auckland minute begins.
const auckland=date=>Object.fromEntries(new Intl.DateTimeFormat('en-NZ',{timeZone:'Pacific/Auckland',year:'numeric',month:'2-digit',
 day:'2-digit',hour:'2-digit',minute:'2-digit',hourCycle:'h23'}).formatToParts(date).map(p=>[p.type,p.value]))
const stampOf=part=>`${part.year}-${part.month}-${part.day}-${part.hour}${part.minute}`
const daily=(part,filter)=>({name:'Daily',filter,alert:{mode:'all',channels:['generic']},interval:1440,hour:Number(part.hour),minute:Number(part.minute)})
async function dueNext(app,filter={make:'mazda'}){
 // Leave time to save the watch before its minute begins.
 const seconds=new Date().getSeconds()
 if(seconds>45)await sleep((61-seconds)*1000)
 const part=auckland(new Date(Date.now()+60000))
 await app.addWatch(daily(part,filter))
 return stampOf(part)
}
// The slots of all runs, oldest first, once they have ended.
const finished=(app,count)=>app.until('the scheduled jobs',90,async()=>{
 const runs=await app.get('runs')
 return runs.length>=count&&runs.every(run=>run.result!=='running')&&runs.map(run=>run.slot).reverse()
})

const mx5={make:'mazda',model:['mx-5']}
const told=(app,id)=>app.until('the message about '+id,90,()=>JSON.stringify(app.inbox).includes('/listing/'+id))

suite('schedule',{concurrency:3},()=>{
 test('C-26 messages go out before known vehicles are read again',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,channels:['generic']})
  await app.addWatch({name:'First',filter:mx5})
  await app.run('scraper')
  site.cars=[...site.cars.map(c=>c.id==='101'?{...c,km:60500}:c),car(105)]
  // The page of a known vehicle answers only when the test says so.
  let release
  site.answer=(url,reply)=>{
   if(!url.pathname.endsWith('/listing/101'))return false
   release=()=>reply('')
   return true
  }
  const page=await openPage(t,app)
  await dueNext(app,mx5)
  await told(app,'105')
  assert.equal((await app.get('health')).busy,true)
  // The messages are a newer run than the check, which an open page still sees end.
  await page.locator('#job',{hasText:'Check in progress'}).waitFor()
  await app.until('the known vehicle',20,()=>release)
  release()
  await page.locator('#job',{hasText:'Check complete'}).waitFor()
 })

 test('C-26 messages go out before the rest of the market is read',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,channels:['generic']})
  site.answer=url=>url.pathname.endsWith('/search')&&!url.searchParams.has('price_max')
  await dueNext(app,{...mx5,max_price:21500})
  await told(app,'104')
  assert.equal((await app.get('health')).busy,true)
 })

 test('C-27 a daily check that was missed runs after the start, once',async t=>{
  const site=await fakeTradeMe(t,market()),app=await startApp(t,{site,channels:['generic']})
  const missed=auckland(new Date(Date.now()-180000))
  await app.addWatch(daily(missed,mx5))
  await app.run('scraper')
  await app.stop()
  const db=new DatabaseSync(join(app.data,'motorwatch.db'))
  db.exec("UPDATE watch_checks SET checked='2020-01-01T18:00:00'")
  db.close()
  await app.launch()
  assert.deepEqual(await finished(app,3),[null,stampOf(missed)+'-scraper',stampOf(missed)+'-mailer'])
  await told(app,'104')
 })

 test('C-09 a daily watch searches and then sends, once, at its Auckland minute',async t=>{
  // Without a browser the search fails at once.
  const app=await startApp(t,{channels:['generic']}),stamp=await dueNext(app)
  assert.deepEqual(await app.get('runs'),[])
  assert.deepEqual(await finished(app,2),[stamp+'-scraper',stamp+'-mailer'])
 })

 test('C-11 jobs that fall due during another job wait and then run',async t=>{
  const app=await startApp(t,{channels:['generic']}),stamp=await dueNext(app)
  // This message goes unanswered for 20 seconds, across the start of the minute.
  app.reply.generic=null
  const seconds=new Date().getSeconds()
  if(seconds<50)await sleep((50-seconds)*1000)
  await app.post('test-generic')
  await app.until('the waiting check',15,async()=>(await app.get('health')).queue.count===1)
  assert.deepEqual((await finished(app,3)).slice(1),[stamp+'-scraper',stamp+'-mailer'])
  await app.until('an empty queue',10,async()=>(await app.get('health')).queue.count===0)
 })
})
