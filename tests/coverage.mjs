// How much of each source file the scenarios ran, against tests/coverage.json.
import {execFileSync} from 'node:child_process'
import {globSync,readFileSync} from 'node:fs'

const NEW_FILE=90
const env={...process.env,LD_LIBRARY_PATH:'/llvm'}
function rust(dir){
 execFileSync('/llvm/llvm-profdata',['merge','-sparse',...globSync(dir+'/*.profraw'),'-o',dir+'/all.profdata'],{env})
 const report=execFileSync('/llvm/llvm-cov',['export','--summary-only','--instr-profile='+dir+'/all.profdata','/usr/local/bin/motors'],{env,maxBuffer:1e9})
 return JSON.parse(report).data[0].files.filter(f=>f.filename.startsWith('/work/src/'))
  .map(f=>[f.filename.slice(6),f.summary.lines.percent])
}
// Chromium reports nested ranges. An inner range overrides the one around it.
function javascript(dir){
 const files=new Map()
 for(const file of globSync(dir+'/js/*.json'))for(const {url,functions} of JSON.parse(readFileSync(file))){
  const name=url.match(/\/assets\/\w+\/(.*\.js)$/)?.[1]
  if(!name)continue
  // Chromium omits the source when the page moves on first. The server sends these files unchanged.
  const source=readFileSync('/work/src/'+name,'utf8'),ran=new Uint8Array(source.length)
  // Without block detail, a call says nothing about which lines ran.
  for(const {ranges,isBlockCoverage} of functions)for(const {startOffset,endOffset,count} of ranges)
   ran.fill(count&&isBlockCoverage?1:0,startOffset,endOffset)
  const all=files.get(name)??{source,ran:new Uint8Array(source.length)}
  for(let i=0;i<ran.length;i++)all.ran[i]|=ran[i]
  files.set(name,all)
 }
 return [...files].map(([name,{source,ran}])=>{
  let total=0,used=0
  for(let i=0;i<source.length;i++)if(source[i].trim()){total++;used+=ran[i]}
  return ['src/'+name,used*100/total]
 })
}
export function checkCoverage(dir){
 const floors=JSON.parse(readFileSync('/work/tests/coverage.json'))
 const measured=new Map([...rust(dir),...javascript(dir)].sort()),low=[]
 for(const file of Object.keys(floors))if(!measured.has(file))low.push(`${file} was never loaded. Remove it from tests/coverage.json if it is gone`)
 console.log('Coverage')
 for(const [file,percent] of measured){
  const floor=floors[file]??NEW_FILE
  console.log(`  ${percent.toFixed(1).padStart(5)}%  ${file}`)
  if(percent<floor)low.push(`${file} is at ${percent.toFixed(1)}%, below ${floor}%`)
 }
 for(const line of low)console.log('FAIL '+line)
 return !low.length
}
