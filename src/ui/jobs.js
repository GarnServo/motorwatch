import { appState } from './state.js'
import { $, clock, icon } from './view.js'
import { api } from './api.js'

function status(){
 appState.busy=appState.runs.some(r=>r.result==='running')
 $('#health').className=''
 $('#health').textContent=appState.busy?'Job running':'Server online'
 const s=appState.config.schedule.scraper
 $('#next').textContent=s?.rows?(s.rows.some(r=>r.interval)?'Scheduled searches · '+s.rows.filter(r=>r.interval).length:'Manual searches'):s?.enabled?'Daily search · '+clock(s):'Manual searches'
 document.querySelectorAll('[data-act="scraper"],[data-act="mailer"],[data-act^="test:"]').forEach(b=>b.disabled=appState.busy)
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
 const kind=run.job==='scraper'?'Search':run.job==='mailer'?'Notifications':'Test'
 const state=running?(current||await api('health')):null
 if(appState.follow!==run.id)return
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
 if(running)box.querySelector('span').textContent=' · '+Math.max(0,Math.round((Date.now()-Date.parse(run.started))/1000))+'s'
}

export { progress, status, toastTimer }
