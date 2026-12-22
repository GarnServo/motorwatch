// Opens the real dashboard in a browser. Any console error fails the test.
import assert from 'node:assert/strict'
import {mkdirSync,writeFileSync} from 'node:fs'
import {randomUUID} from 'node:crypto'
import * as playwright from 'playwright-core'

const firefox=process.env.TEST_BROWSER==='firefox'
const pixel=Buffer.from('R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7','base64')
let browser
const launch=()=>browser??=firefox?playwright.firefox.launch():playwright.chromium.launch({
 executablePath:'/usr/lib/chromium/chromium-headless-shell',args:['--no-sandbox']})
export const closeBrowser=async()=>(await browser)?.close()

// `allow` matches console errors that the test causes on purpose.
export async function openPage(t,app,path='/',{allow,...options}={}){
 const context=await (await launch()).newContext({viewport:{width:1280,height:900},...options})
 context.setDefaultTimeout(15000)
 await context.route('https://trademe.tmcdn.co.nz/**',route=>route.fulfill({contentType:'image/gif',body:pixel}))
 const actions=new Set()
 await context.exposeFunction('sawAction',action=>{actions.add(action)})
 await context.addInitScript(()=>addEventListener('click',e=>{
  const action=e.target.closest?.('[data-act]')?.dataset.act
  if(action)sawAction(action.split(':')[0])
 },true))
 const page=await context.newPage(),errors=[]
 const note=text=>{if(!allow?.test(text))errors.push(text)}
 page.on('pageerror',e=>note(e.stack))
 page.on('console',m=>{if(m.type()==='error')note(m.text())})
 const covering=process.env.COVERAGE_DIR&&!firefox
 if(covering)await page.coverage.startJSCoverage({resetOnNavigation:false})
 app.beforeStop.push(async()=>{
  writeFileSync(`${process.env.SEEN_DIR}/${randomUUID()}.json`,JSON.stringify([...actions]))
  if(covering){
   mkdirSync(process.env.COVERAGE_DIR+'/js',{recursive:true})
   writeFileSync(`${process.env.COVERAGE_DIR}/js/${randomUUID()}.json`,JSON.stringify(await page.coverage.stopJSCoverage()))
  }
  if(!t.passed)console.log(`--- ${t.name}\nPage ${page.url()}\n${await page.locator('body').innerText().catch(e=>e.message)}`)
  await context.close()
  assert.deepEqual(errors,[],'Console errors')
 })
 await page.goto(app.base+path)
 // The page is ready once the server's state has arrived.
 await page.locator('#health',{hasText:/Server online|Job running/}).waitFor()
 return page
}
export const see=(scope,text)=>scope.getByText(text).first().waitFor()
export const button=(scope,name)=>scope.getByRole('button',{name})
