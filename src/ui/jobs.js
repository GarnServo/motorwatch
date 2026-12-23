import { appState } from './state.js'
import { $, icon } from './view.js'
import { api } from './api.js'

// A disabled button loses the focus. Give it back when the job ends, unless it went elsewhere.
let waiting
function status(){
 appState.busy=appState.runs.some(r=>r.result==='running')
 $('#health').className=appState.online?'':'off'
 $('#health').textContent=!appState.online?'Disconnected':appState.busy?'Job running':'Server online'
 const active=appState.config.watches.filter(w=>w.interval&&!w.paused).length
 $('#next').textContent=active?active+(active===1?' watch':' watches')+' on schedule':'Nothing scheduled'
 document.querySelectorAll('[data-act="scraper"],[data-act^="check:"],[data-act="mailer"],[data-act^="test:"]').forEach(b=>{
  if(appState.busy&&b===document.activeElement)waiting=b
  b.disabled=appState.busy
 })
 if(appState.busy)return
 if(waiting?.isConnected&&document.activeElement===document.body)waiting.focus({preventScroll:true})
 waiting=null
}

let toastTimer,hiddenRun
function dismissToast(){
 clearTimeout(toastTimer)
 hiddenRun=appState.follow
 appState.follow=null
 $('#job').replaceChildren()
}
async function progress(current){
 const run=appState.runs.find(r=>r.result==='running')||appState.runs.find(r=>r.id===appState.follow)
 const box=$('#job')
 if(!run||hiddenRun===run.id)return
 appState.follow=run.id
 const running=run.result==='running'
 // A failed or superseded browse must not announce a completed search over old rows.
 if(appState.view==='listings'&&run.job==='scraper'&&!running&&run!==appState.displayedSearch){
  box.replaceChildren()
  return
 }
 const incomplete=run.result.startsWith('Incomplete')
 const failed=incomplete||run.result.startsWith('Error')||run.result==='interrupted'
 const kind=run.job==='scraper'?'Check':run.job==='mailer'?'Notifications':'Test'
 const state=running?(current||await api('health')):null
 // The run may have ended while the answer was on its way.
 if(appState.follow!==run.id||!appState.runs.includes(run))return
 const mode=running?'working':failed?'failed':'done'
 if(box.dataset.run!==String(run.id)||box.className!==mode||!box.querySelector('button')){
  clearTimeout(toastTimer)
  box.dataset.run=run.id
  box.className=mode
  box.innerHTML='<div><b>'+kind+(running?' in progress':incomplete?' incomplete':failed?' failed':' complete')+'</b><span aria-hidden="true"></span><p></p><progress aria-label="'+kind+' progress" hidden></progress></div><button type="button" class="icon" aria-label="Dismiss notification">'+icon('close')+'</button>'
  box.querySelector('button').onclick=dismissToast
  if(mode==='done')toastTimer=setTimeout(()=>{
   if(!box.matches(':hover,:focus-within'))dismissToast()
  },9000)
 }
 const message=state?.progress||run.result
 if(box.querySelector('p').textContent!==message)box.querySelector('p').textContent=message
 const bar=box.querySelector('progress')
 bar.hidden=!state?.total
 if(state?.total){bar.max=state.total;bar.value=state.done}
 box.started=running?Date.parse(run.started):null
 tick()
}
// Updates arrive only when something changes, so the clock runs by itself.
function tick(){
 const box=$('#job'),label=box.querySelector('span')
 if(box.started&&label)label.textContent=' · '+Math.max(0,Math.round((Date.now()-box.started)/1000))+'s'
}
setInterval(()=>{if(!document.hidden)tick()},1000)

export { progress, status, toastTimer }
