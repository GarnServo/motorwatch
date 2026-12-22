// Uses the real clock, so it waits for the next minute to begin.
import {suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {setTimeout as sleep} from 'node:timers/promises'
import {startApp} from '../world/app.mjs'

// A daily watch that is due when the next Auckland minute begins.
async function dueNext(app){
 // Leave time to save the watch before its minute begins.
 const seconds=new Date().getSeconds()
 if(seconds>45)await sleep((61-seconds)*1000)
 const next=new Date(Date.now()+60000)
 const part=Object.fromEntries(new Intl.DateTimeFormat('en-NZ',{timeZone:'Pacific/Auckland',year:'numeric',month:'2-digit',
  day:'2-digit',hour:'2-digit',minute:'2-digit',hourCycle:'h23'}).formatToParts(next).map(p=>[p.type,p.value]))
 await app.addWatch({name:'Daily',filter:{make:'mazda'},alert:{mode:'all',channels:['generic']},
  interval:1440,hour:Number(part.hour),minute:Number(part.minute)})
 return `${part.year}-${part.month}-${part.day}-${part.hour}${part.minute}`
}
// The slots of all runs, oldest first, once they have ended.
const finished=(app,count)=>app.until('the scheduled jobs',90,async()=>{
 const runs=await app.get('runs')
 return runs.length>=count&&runs.every(run=>run.result!=='running')&&runs.map(run=>run.slot).reverse()
})

suite('schedule',{concurrency:2},()=>{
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
  await app.until('the waiting jobs',15,async()=>(await app.get('health')).queue.count===2)
  assert.deepEqual((await finished(app,3)).slice(1),[stamp+'-scraper',stamp+'-mailer'])
  await app.until('an empty queue',10,async()=>(await app.get('health')).queue.count===0)
 })
})
