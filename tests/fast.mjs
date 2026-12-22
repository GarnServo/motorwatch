// Checks that need no browser. Every check runs, so one failure hides no other.
import {spawn} from 'node:child_process'
import {globSync} from 'node:fs'

const scripts=globSync(['src/*.js','src/ui/*.js','tests/**/*.{js,mjs}'])
 // These are function bodies that the server sends to the browser.
 .filter(file=>!/^src[\\/](cards|closed|details)\.js$/.test(file))
const run=(name,command,...args)=>new Promise(done=>{
 const start=performance.now()
 let output=''
 const child=spawn(command,args,{env:{...process.env,CARGO_TERM_COLOR:'never'}})
 for(const pipe of [child.stdout,child.stderr])pipe.on('data',chunk=>{output+=chunk})
 child.on('error',e=>{output+=e})
 child.on('close',code=>{
  console.log(`${code===0?'PASS':'FAIL'} ${name} ${((performance.now()-start)/1000).toFixed(1)}s`)
  if(code!==0)console.log(output)
  done(code===0)
 })
})
const cargo=async()=>[
 await run('rust lint','cargo','clippy','--frozen','--all-targets','--','-D','warnings'),
 await run('rust tests','cargo','test','--frozen')
]
const syntax=async()=>{
 const results=[]
 for(const file of scripts)results.push(await new Promise(done=>{
  const child=spawn(process.execPath,['--check',file],{stdio:['ignore','ignore','inherit']})
  child.on('close',code=>done(code===0))
 }))
 console.log(`${results.every(Boolean)?'PASS':'FAIL'} JavaScript syntax, ${scripts.length} files`)
 return results
}
const results=(await Promise.all([
 run('rust format','cargo','fmt','--all','--check'),cargo(),syntax(),
 run('every feature has a scenario',process.execPath,'tests/inventory.mjs')
])).flat()
process.exitCode=results.every(Boolean)?0:1
