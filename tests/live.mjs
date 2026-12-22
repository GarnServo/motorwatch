// Reads the real Trade Me once, to notice when its pages change. Run by hand only.
import test from 'node:test'
import assert from 'node:assert/strict'
import {startApp} from './world/app.mjs'

test('Trade Me still has the pages that Motorwatch reads',{timeout:180000},async t=>{
 const app=await startApp(t,{live:true})
 // A rare make on one page keeps this to a few requests.
 await app.post('settings',{key:'pages',previous:10,value:1})
 await app.addWatch({name:'Live',filter:{make:'lotus'}})
 await app.post('scraper')
 await app.until('the search to finish',150,async()=>!(await app.get('health')).busy)
 const [{result}]=await app.get('runs')
 console.log(result)
 assert.match(result,/^[1-9]\d* listings seen/)
 const rows=[...(await app.listings()).values()],have=key=>rows.filter(row=>row[key]!=null&&row[key]!=='').length
 const counts=Object.fromEntries(['title','location','price','kilometres','photo','transmission'].map(key=>[key,have(key)]))
 console.log(rows.length,'vehicles, with',counts)
 assert.deepEqual([counts.title,counts.location],[rows.length,rows.length])
 // Some sellers leave these out, but never most of them.
 for(const key of ['price','kilometres','photo','transmission'])assert.ok(counts[key]*2>=rows.length,'Most vehicles have no '+key)
})
