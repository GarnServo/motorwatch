// Alerts from a real search to a local receiver.
import {suite,test} from 'node:test'
import assert from 'node:assert/strict'
import {startApp} from '../world/app.mjs'
import {car,fakeTradeMe,market} from '../world/trademe.mjs'

const mx5={make:'mazda',model:['mx-5']}
const deal=(...channels)=>({name:'MX-5',filter:mx5,alert:{mode:'deals',min_discount:10,channels}})
async function start(t,watches,{cars=market(),...options}={}){
 const site=await fakeTradeMe(t,cars),app=await startApp(t,{site,...options})
 for(const watch of watches)await app.addWatch(watch)
 await app.run('scraper')
 return {app,site}
}
// All the text of a Discord message, in reading order.
const texts=part=>part.content??(part.components??[]).map(texts).join('\n')
const prices=(app,name)=>app.inbox.filter(m=>m.channel===name).map(m=>m.message.vehicle.price_nzd)

suite('alerts',{concurrency:2},()=>{
 test('A-01 A-05 N-01 a deal is sent once, and again only at a new price',async t=>{
  const {app,site}=await start(t,[deal('generic')],{channels:['generic']})
  assert.match(await app.run('mailer'),/^1 digests sent · 1 vehicles/)
  assert.equal(app.inbox.length,1)
  const {event,vehicle,estimate_nzd,low_nzd,high_nzd,rating,median_nzd,comparisons,discount_percent}=app.inbox[0].message
  assert.deepEqual({event,price:vehicle.price_nzd,url:vehicle.url,comparisons},{event:'deal',price:15000,
   url:'https://www.trademe.co.nz/a/motors/cars/mazda/mx-5/listing/104',comparisons:3})
  assert.ok(estimate_nzd>19500&&estimate_nzd<21500,`estimate ${estimate_nzd}`)
  assert.ok(low_nzd<estimate_nzd&&high_nzd>estimate_nzd)
  assert.match(rating,/^(great|good)$/)
  // Receivers written before the estimates keep working.
  assert.equal(median_nzd,estimate_nzd)
  assert.equal(discount_percent,Math.round(1000*(1-15000/estimate_nzd))/10)
  assert.match(await app.run('mailer'),/^0 digests sent/)
  assert.equal(app.inbox.length,1)
  site.cars=site.cars.map(c=>c.id==='104'?{...c,price:14000}:c)
  await app.run('scraper')
  await app.run('mailer')
  assert.deepEqual(prices(app,'generic'),[15000,14000])
 })

 test('A-02 N-01 every new listing arrives in one digest',async t=>{
  const {app}=await start(t,[{name:'All',filter:mx5,alert:{mode:'all',channels:['generic']}}],{channels:['generic']})
  assert.match(await app.run('mailer'),/^1 digests sent · 4 vehicles/)
  const [{message}]=app.inbox
  assert.equal(message.event,'digest')
  assert.deepEqual(message.deals.map(d=>d.vehicle.price_nzd).sort(),[15000,20000,21000,22000])
 })

 test('A-03 A-11 the least discount, the similar vehicles needed and the details choose the deals',async t=>{
  const {app}=await start(t,[deal('generic')],{channels:['generic']})
  const [watch]=await app.watches()
  const deals=async(alert,attributes)=>{
   const [before]=await app.watches()
   await app.saveWatch(before,{...watch,filter:{...watch.filter,...(attributes&&{attributes})},alert:{...watch.alert,days_back:1,...alert}})
   return (await app.get('deals')).items.map(d=>d.listing_id)
  }
  assert.deepEqual(await deals({}),['104'])
  assert.deepEqual(await deals({min_discount:40}),[])
  // A watch from before the estimates still carries its old limits.
  assert.deepEqual(await deals({year_window:1,km_window:2500}),['104'])
  assert.ok(!('year_window' in (await app.watches())[0].alert))
  assert.deepEqual(await deals({min_comps:4}),[])
  assert.deepEqual(await deals({},{Transmission:'manual'}),['104'])
  assert.deepEqual(await deals({},{Transmission:'automatic'}),[])
 })

 test('A-12 a watch for one condition never tells of another',async t=>{
  const cars=[...market(),...[0,1,2].map(i=>car(201+i,{price:50000+i*100,km:20,year:2025,condition:'new'}))]
  const {app,site}=await start(t,[{name:'Everything',filter:mx5,alert:{mode:'off'}},
   {name:'New',filter:{...mx5,options:{vehicle_condition:['brandnew']}},alert:{mode:'all',channels:['generic']}}],{channels:['generic'],cars})
  assert.ok(site.searches().some(url=>new URL(url).searchParams.get('vehicle_condition')==='brandnew'))
  assert.match(await app.run('mailer'),/^1 digests sent · 3 vehicles/)
  assert.deepEqual(app.inbox[0].message.deals.map(d=>d.vehicle.price_nzd).sort(),[50000,50100,50200])
 })

 test('A-06 N-04 only the channel that refused a message gets it again',async t=>{
  const {app}=await start(t,[deal('generic','discord')],{channels:['generic','discord']})
  app.reply.generic=500
  assert.match(await app.run('mailer'),/^Error: 1 digests sent\. generic: /)
  assert.deepEqual(app.inbox.map(m=>m.channel),['discord'])
  delete app.reply.generic
  assert.match(await app.run('mailer'),/^1 digests sent/)
  assert.deepEqual(app.inbox.map(m=>m.channel),['discord','generic'])
 })

 test('A-10 a keyword watch alerts only on what its own search returned',async t=>{
  const cars=market().map(c=>c.id==='102'?{...c,keywords:'leather'}:c)
  const {app}=await start(t,[{name:'Everything',filter:mx5},
   {name:'Leather',filter:{...mx5,options:{keywords:'leather'}},alert:{mode:'all',channels:['generic']}}],{cars,channels:['generic']})
  assert.equal((await app.listings()).size,4)
  await app.run('mailer')
  assert.deepEqual(prices(app,'generic'),[21000])
 })

 test('A-11 a price limit applies to the alert and not to the estimate',async t=>{
  const watch=deal('generic')
  watch.alert.max_price=16000
  const {app}=await start(t,[watch],{channels:['generic']})
  await app.run('mailer')
  assert.equal(app.inbox.length,1)
  assert.deepEqual([app.inbox[0].message.vehicle.price_nzd,app.inbox[0].message.comparisons],[15000,3])
 })

 test('N-02 Discord receives a linked card and cannot mention anyone',async t=>{
  const {app}=await start(t,[deal('discord')],{channels:['discord']})
  await app.run('mailer')
  const [{message,query}]=app.inbox,text=texts(message)
  assert.deepEqual([query,message.flags],['with_components=true',1<<15])
  assert.match(text,/\[.+\]\(https:\/\/www\.trademe\.co\.nz\/a\/motors\/cars\/mazda\/mx-5\/listing\/104\)/)
  assert.match(text,/\*\*\$15,000\*\*/)
  assert.match(text,/\$[\d,]+ below\*\* · estimate \$[\d,]+ from 3 similar\n-# Similar vehicles ask \$[\d,]+ to \$[\d,]+/)
  assert.match(text,/Found by MX-5/)
  assert.deepEqual(message.allowed_mentions,{parse:[]})
 })

 test('N-10 a Discord digest has a card for each vehicle and shows a price drop',async t=>{
  const {app,site}=await start(t,[{name:'All',filter:mx5,alert:{mode:'all',channels:['discord']}}],{channels:['discord']})
  await app.run('mailer')
  const [{message}]=app.inbox
  assert.match(texts(message),/^## 4 new vehicles\n-# Found by All/)
  for(const id of ['101','102','103','104'])assert.ok(texts(message).includes(`/listing/${id})`))
  site.cars=site.cars.map(c=>c.id==='104'?{...c,price:14000}:c)
  await app.run('scraper')
  await app.run('mailer')
  assert.match(texts(app.inbox[1].message),/\*\*\$14,000\*\* · down \$1,000/)
 })

 test('N-11 a large Discord digest keeps within its limits and attaches the full list',async t=>{
  const cars=Array.from({length:30},(_,i)=>car(201+i,{price:20000+i*100,
   title:'2016 Mazda MX-5 RF Limited, one owner, full service history'}))
  const {app}=await start(t,[{name:'All',filter:mx5,alert:{mode:'all',channels:['discord']}}],{cars,channels:['discord']})
  assert.match(await app.run('mailer'),/^1 digests sent · 30 vehicles/)
  const [{message:cards},{message:list}]=app.inbox,text=texts(cards)
  assert.equal(app.inbox.length,2)
  const all=part=>[part,...(part.components??[]).flatMap(all),...(part.accessory?[part.accessory]:[])]
  assert.ok(cards.components.flatMap(all).length<=40&&text.length<=4000)
  const shown=text.match(/\/listing\/\d+/g).length
  assert.ok(shown>8)
  assert.match(text,new RegExp(`-# ${30-shown} more in the list below$`))
  for(const {id} of cars)assert.ok(list.includes('/listing/'+id))
 })
})

const email={enabled:true,secret:'app-password',smtp_host:'127.0.0.1',smtp_port:9,starttls:false,
 smtp_user:'me@example.com',email_from:'me@example.com',email_to:'me@example.com'}
suite('channels',{concurrency:2},()=>{
 test('N-09 a test message is marked as a test on each webhook',async t=>{
  const app=await startApp(t,{channels:['generic','discord']})
  assert.equal(await app.run('test-generic'),'generic test accepted')
  assert.equal(await app.run('test-discord'),'discord test accepted')
  assert.equal(app.inbox[0].message.event,'test')
  assert.match(texts(app.inbox[1].message),/^-# Test\. This vehicle is made up\./)
 })

 test('N-04 N-09 an unreachable mail server is reported without the password',async t=>{
  const app=await startApp(t,{channels:[{email}]})
  assert.equal(await app.run('test-email'),'Error: SMTP failed. Check server, TLS mode and app password.')
  assert.ok(!app.log().includes('app-password'))
 })

 test('N-04 a redirect is refused and never followed',async t=>{
  const app=await startApp(t,{channels:['generic']})
  app.reply.generic=302
  assert.match(await app.run('test-generic'),/^Error: Webhook/)
  assert.deepEqual(app.inbox,[])
 })

 test('N-04 a receiver that never answers times out',async t=>{
  const app=await startApp(t,{channels:['generic']})
  app.reply.generic=null
  assert.match(await app.run('test-generic'),/^Error: Webhook failed/)
  assert.equal((await app.get('health')).busy,false)
 })

 test('N-06 a blank password keeps the saved one unless the mail server changes',async t=>{
  const app=await startApp(t,{channels:[{email}]})
  const save=value=>({channel:'email',value:{...email,secret:'',...value}})
  const {email:saved}=await app.post('channels',save({email_to:'you@example.com'}))
  assert.deepEqual([saved.configured,saved.email_to],[true,'you@example.com'])
  assert.match(await app.refused('channels',save({smtp_host:'mail.example.com'})),/Re-enter password/)
  assert.equal((await app.get('channels')).email.smtp_host,'127.0.0.1')
 })

 test('N-07 invalid addresses, ports and webhook links are refused',async t=>{
  const app=await startApp(t),save=(channel,value)=>app.refused('channels',{channel,value:{enabled:true,...value}})
  assert.match(await save('email',{...email,email_to:'nobody'}),/Check email addresses/)
  assert.match(await save('email',{...email,smtp_port:0}),/Check SMTP settings/)
  assert.match(await save('generic',{secret:'http://example.com/hook'}),/HTTPS/)
  assert.match(await save('discord',{secret:'https://example.com/api/webhooks/1'}),/Discord webhook URL/)
  const channels=await app.get('channels')
  assert.ok(Object.values(channels).every(c=>!c.configured))
 })

 test('N-08 saved passwords and links appear in no reply and no log',async t=>{
  const secrets=['hunter2-secret','https://discord.com/api/webhooks/1/token-secret','https://example.com/hook-secret']
  const app=await startApp(t)
  const replies=[
   await app.post('channels',{channel:'email',value:{...email,secret:secrets[0]}}),
   await app.post('channels',{channel:'discord',value:{enabled:true,secret:secrets[1]}}),
   await app.post('channels',{channel:'generic',value:{enabled:true,secret:secrets[2]}})]
  for(const route of ['channels','settings','dashboard','health','runs'])replies.push(await app.get(route))
  assert.ok(replies[2].generic.configured)
  for(const text of [JSON.stringify(replies),app.log()])assert.ok(!text.includes('secret'))
 })
})
