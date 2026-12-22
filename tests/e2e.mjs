// Runs every end-to-end scenario, or those matching --grep S-04.
import {spawn} from 'node:child_process'
import {existsSync,globSync,mkdtempSync,readFileSync,writeFileSync} from 'node:fs'
import {checkCoverage} from './coverage.mjs'

const firefox=process.env.TEST_BROWSER==='firefox'
const at=process.argv.indexOf('--grep')
const pattern=at>0?process.argv[at+1]:null
if(at>0&&!pattern)throw Error('Use --grep with a scenario ID, such as S-04')
const env={...process.env,SEEN_DIR:mkdtempSync('/tmp/seen-')}
// Only the debug server records coverage.
const covering=!pattern&&!firefox&&existsSync('/llvm/llvm-cov')
if(covering)env.COVERAGE_DIR=mkdtempSync('/tmp/coverage-')
const run=(command,args,extra={})=>new Promise(done=>
 spawn(command,args,{stdio:'inherit',env:{...env,...extra}}).on('close',code=>done(code===0)))
let files=globSync(`/work/tests/e2e/${firefox?'dashboard':'*'}.spec.mjs`)
if(pattern){
 files=files.filter(file=>new RegExp(pattern).test(readFileSync(file,'utf8')))
 if(!files.length)throw Error('No scenario matches '+pattern)
}
// Each search needs its own Chromium, so few scenarios run at once.
const results=[await run(process.execPath,['--test','--test-reporter=spec','--test-concurrency=2','--test-timeout=120000',
 ...(pattern?['--test-name-pattern='+pattern]:[]),...files])]
if(!pattern){
 const clicked=new Set(globSync(env.SEEN_DIR+'/*').flatMap(file=>JSON.parse(readFileSync(file))))
 const actions=globSync(['/work/src/app.js','/work/src/ui/*.js']).flatMap(file=>
  [...readFileSync(file,'utf8').matchAll(/(?:data-act="|btn\(')([a-z-]+)/g)].map(match=>match[1]))
 const missing=[...new Set(actions)].filter(action=>!clicked.has(action))
 if(missing.length)console.log('FAIL No scenario clicks these actions: '+missing.join(', '))
 results.push(!missing.length)
}
if(!pattern&&!firefox){
 // The page with controlled replies, for races that a real server cannot time.
 for(const dark of ['','1']){
  const browser='/tmp/browser'+dark
  // This Chromium ignores --force-dark-mode, so set the colour scheme directly.
  writeFileSync(browser,`#!/bin/sh\nexec /usr/lib/chromium/chromium-headless-shell --no-sandbox ${dark?'--blink-settings=preferredColorScheme=0':''} "$@"\n`,{mode:0o755})
  results.push(await run(process.execPath,['/work/tests/dashboard.mjs',browser],{TEST_DARK:dark}))
 }
}
if(covering)results.push(checkCoverage(env.COVERAGE_DIR))
process.exitCode=results.every(Boolean)?0:1
