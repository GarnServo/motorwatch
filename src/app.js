import { alertState, appState, listingState, saved, changeQuery, clearFilters, cancelBrowse } from './ui/state.js'
import { api } from './ui/api.js'
import { applyBadges, deliveryNames, loadDeals, reviewing, syncAlertCount, watchAlertExpiry } from './ui/alerts.js'
import { setText, $, btn, content, dialog, error, esc, icon, listingFocus, pages, persist, submit } from './ui/view.js'
import { progress, status, toastTimer } from './ui/jobs.js'
import { marketPeek } from './ui/markets.js'
import { list, listingFilters, results } from './ui/listings.js'
import { createSettings } from './ui/settings.js'
import { closeEditor, editor, onWatchChange, pause, removeWatch, unsaved, watchList } from './ui/watches.js'
import { activity, showEarlier } from './ui/activity.js'
import { closeMenu, currentView, installNavigation, openVehicleId, pushVehicle, settled } from './ui/navigation.js'
import { foldDescription, openSheet, stepVehicle, vehicle } from './ui/dialogs.js'
import { installShortcuts } from './ui/shortcuts.js'
import { announce, listen } from './ui/live.js'

const {channelEdit,settings}=createSettings({render})
installNavigation({render,openVehicle:id=>vehicle(id,listingState.section==='deals'),unsaved})
watchAlertExpiry(()=>appState.view==='listings'?(reviewing()?render():applyBadges()):undefined)
onWatchChange(({created})=>{
 listingState.includeOutside=false
 appState.loading?.abort()
 appState.loading=null
 refresh().then(()=>{if(created&&!appState.busy)return run('scraper',{watch:created})}).catch(error)
})
// Going back to the list may still be under way. Wait, or it would close this one.
function showVehicle(id,evidence){
 const open=()=>{pushVehicle(id);vehicle(id,evidence)}
 const pending=settled()
 if(pending)pending.then(open)
 else open()
}

installShortcuts(id=>toggleSaved(id,true).catch(error))
async function toggleSaved(id,keepTitle){
 const action='save:'+id,find=()=>[...(dialog.open?dialog:content).querySelectorAll('[data-act^="save:"]')].find(b=>b.dataset.act===action)
 const rowIndex=find()?.closest('tr')?.sectionRowIndex
 saved.has(id)?saved.delete(id):saved.add(id)
 persist('motorwatch.saved',[...saved])
 for(const b of document.querySelectorAll('[data-act^="save:"]')){
  if(b.dataset.act!==action)continue
  b.classList.toggle('on',saved.has(id))
  b.setAttribute('aria-pressed',String(saved.has(id)))
 }
 if($('#results')&&!reviewing())await results()
 const button=find(),title=keepTitle&&button?.closest('tr,.deal')?.querySelector('.title')
 if(button)(title||button).focus({preventScroll:true})
 else listingFocus(rowIndex,keepTitle?'.title':'.bookmark button').focus()
}

function refresh(){
 if(appState.loading)return appState.loading.promise
 const controller=new AbortController()
 appState.loading=controller
 controller.promise=loadDashboard(controller.signal).catch(e=>{
  controller.abort()
  if(e.name!=='AbortError')throw e
 }).finally(()=>{if(appState.loading===controller)appState.loading=null})
 return controller.promise
}
async function loadDashboard(signal){
 const start=performance.now()
 // Read the run marker before pagination, so a scrape finishing during the
 // load cannot appear completed alongside an older set of vehicles.
 const bootstrap=await api('dashboard'+(appState.config&&appState.settingsRevision?'?known='+appState.settingsRevision:''),undefined,signal)
 const preview=loadDeals(0,signal).then(value=>({value}),failure=>({failure}))
 signal.throwIfAborted()
 appState.runs=bootstrap.runs
 appState.checks=bootstrap.checks||[]
 appState.inventory=bootstrap.inventory
 if(bootstrap.settings){
  appState.config=bootstrap.settings
  appState.channels=bootstrap.channels
  appState.settingsRevision=bootstrap.revision
 }
 marketPeek.reset()
 listingState.filterChoices=null
 $('#notice').textContent=''
 const waitForReview=reviewing()
 const ready=waitForReview?null:render()
 const {value,failure}=await preview
 signal.throwIfAborted()
 if(waitForReview||value&&reviewing())await render()
 else if(value&&appState.view==='listings')await applyBadges()
 else if(value&&appState.view==='watches')render()
 await ready
 if(failure)throw failure
 performance.clearMeasures('dashboard')
 performance.measure('dashboard',{start})
 await progress()
}
// A missed run or a completed scrape can change listings. Mail and tests cannot.
async function refreshJobs(){
 if(appState.loading)await appState.loading.promise
 const latest=await api('runs')
 const previous=appState.runs[0]
 const ended=new Set(appState.runs.filter(r=>r.result!=='running').map(r=>r.id))
 // Messages go out during a check, so an older run can end after a newer one.
 const changed=latest.filter(r=>!ended.has(r.id))
 if(previous&&!latest.some(r=>r.id===previous.id)||(!previous&&latest.length===20)||changed.some(r=>r.job==='scraper'&&r.result!=='running'))return refresh()
 if(changed.some(r=>r.job==='mailer')){
  await loadDeals()
 }
 appState.runs=latest
 if(appState.view==='listings'&&$('#results')&&!reviewing()){
  renderHeader()
  status()
  if(changed.some(r=>r.job==='mailer'))await applyBadges()
 }else await render()
 await progress()
}

// A search saves vehicles while it runs. Show them without moving rows under
// an open dialog or chart preview. The next check picks up a postponed change.
async function showSaved(inventory){
 if(inventory===appState.inventory||dialog.open||marketPeek.visible())return
 appState.inventory=inventory
 listingState.filterChoices=null
 if(appState.view!=='listings'||!$('#results'))return
 await results()
}

// The server sends its state whenever something changes.
let handling,latest
async function receive(state,leading=false){
 latest=state
 appState.online=true
 // Motorwatch has just come back, or the first load has not finished.
 if(!appState.config)return refresh().catch(error)
 if(handling)return handling
 handling=(async()=>{
  try{
   while(latest){
    const state=latest
    latest=null
    await apply(state,leading)
   }
  }catch(e){error(e)}
  finally{handling=null}
 })()
 return handling
}
// A read that failed may have left old data on screen. A write that timed out
// keeps its warning, because it may have completed.
async function recover(){
 if(appState.config&&/Cannot reach|Request timed out(?!\.)/.test($('#notice').textContent))await refresh()
}
// Updates arrive only when something changes, so a failed read needs its own retry.
setInterval(()=>{if(!document.hidden)recover().catch(error)},5000)
async function apply(state,leading){
 const finished=appState.busy&&!state.busy
 if(state.busy!==appState.busy||state.last!==(appState.runs[0]?.id||0))await refreshJobs()
 else if(state.busy)await progress(state)
 else if($('#health').className==='off')status()
 await recover()
 await showSaved(state.inventory)
 if(finished&&leading)await announce()
}
function lost(){
 appState.online=false
 $('#health').className='off'
 $('#health').textContent='Disconnected'
}

function render(){
 if(!appState.config)return
 cancelBrowse()
 appState.detailToken++
 const previous=appState.view
 appState.view=currentView()||'listings'
 if(appState.view!==previous){
  if(previous==='editor')closeEditor()
  marketPeek.reset()
  if(previous==='listings'){
   alertState.badges?.controller.abort()
   alertState.badges=null
  }
 }
 renderHeader()
 if(!reviewing())alertState.reviewReady=false
 const ready=renderContent()
 if(!reviewing()||alertState.reviewReady)return ready
 return loadDeals().then(next=>{
  if(next&&reviewing()){
   renderHeader()
   return list()
  }
 }).catch(error)
}

function title(){
 if(appState.view!=='editor')return pages[appState.view]
 const id=decodeURIComponent(location.pathname.split('/')[2]||'')
 return id==='new'?'New watch':appState.config.watches.find(w=>w.id===id)?.name||'Watch'
}
const about={
 watches:'What to look for, how often to check and where to tell you.',
 editor:'',
 activity:'What each check found and what was sent.',
 settings:'Notifications, search depth and AI access.'
}
// The parts of the header that need no data. The server sends the heading.
function renderNav(view){
 const paths={listings:'/',watches:'/watches',activity:'/activity',settings:'/settings'}
 const current=view==='editor'?'watches':view
 const nav=$('nav')
 if(nav.dataset.key!==view){
  nav.dataset.key=view
  nav.innerHTML=Object.entries(paths).map(([k,path])=>`<a href="${path}" ${k===current?'class="active" aria-current="'+(k===view?'page':'true')+'"':''}>${icon(k)}${pages[k]}</a>`).join('')
 }
 if(document.body.dataset.view!==view)document.body.dataset.view=view
 const subtitle=about[view]??($('#results')?null:'Loading vehicles…')
 if(subtitle!=null)setText($('#subtitle'),subtitle)
}
function renderHeader(){
 const {view}=appState,heading=title()
 if(document.title!==heading+' · Motorwatch')document.title=heading+' · Motorwatch'
 renderNav(view)
 syncAlertCount()
 appState.busy=appState.runs.some(r=>r.result==='running')
 setText($('h1'),heading)
 const actions=$('#actions'),{waiting}=alertState.deals
 const markup={
 listings:(reviewing()&&waiting&&deliveryNames().length?btn('mailer','Send '+waiting+' now','mail','primary'):'')+
  (appState.config.watches.length?btn('scraper',appState.busy?'Checking…':'Check now','run',reviewing()&&waiting?'':'primary'):''),
 watches:(appState.config.watches.length>1?btn('scraper',appState.busy?'Checking…':'Check all','run'):'')+`<a class="btn primary" href="/watches/new">${icon('plus')}New watch</a>`
 }[view]||''
 if(actions.rendered!==markup){
  actions.innerHTML=markup
  actions.rendered=markup
 }
}
function renderContent(){
 let ready=null
 if(appState.view==='listings')ready=list()
 if(appState.view==='watches')watchList()
 if(appState.view==='editor')ready=editor(decodeURIComponent(location.pathname.split('/')[2]||''))
 if(appState.view==='settings')settings()
 if(appState.view==='activity')activity()
 status()
 return ready
}

async function run(job,data={}){
 clearTimeout(toastTimer)
 $('#job').className='working'
 $('#job').textContent='Starting…'
 appState.checking=data.watch
 try{appState.follow=(await api(job,data)).id}catch(e){$('#job').textContent='';throw e}
 await refreshJobs()
}
document.addEventListener('click',async e=>{
 if(e.target.closest('.skip')){e.preventDefault();$('#main').focus();return}
 const action=e.target.closest('[data-act]')?.dataset.act
 if(!action){
 const tr=e.target.closest('tr[data-id],.deal[data-id]')
 if(tr&&!e.target.closest('a,button'))showVehicle(tr.dataset.id,reviewing())
 return
 }
 // Let the browser open a link in another tab or window.
 if((e.ctrlKey||e.metaKey||e.shiftKey)&&e.target.closest('a[href]'))return
 e.preventDefault()
 const split=action.indexOf(':'),k=split<0?action:action.slice(0,split),v=split<0?'':action.slice(split+1)
 switch(k){
 case 'review':{
 const token=++appState.detailToken
 const next=await loadDeals(+v,undefined,()=>token===appState.detailToken).catch(error)
 if(next&&token===appState.detailToken){
  render();$('h1').focus()
 }
 break
 }
 case 'sort':
 changeQuery({sort:v,dir:listingState.sort===v?-listingState.dir:1});await results()
 $('[data-act="sort:'+v+'"]')?.focus({preventScroll:true});break
 case 'reset':clearFilters(true);list();$('.search input').focus();break
 case 'retry':if(dialog.open)dialog.close();refresh().catch(error);break
 case 'close':dialog.requestClose();break
 case 'step':stepVehicle(+v).catch(error);break
 case 'more':foldDescription();break
 case 'evidence':showVehicle(v,true);break
 case 'car':showVehicle(v,reviewing());break
 case 'save':await toggleSaved(v);break
 case 'model':changeQuery({selectedModel:v});list();break
 case 'check':run('scraper',{watch:v}).catch(error);break
 case 'pause':pause(v).catch(error);break
 case 'delete-watch':removeWatch().catch(error);break
 case 'earlier':showEarlier().catch(error);break
 case 'page':changeQuery({page:+v});await results();$('.title')?.focus();break
 case 'channel':channelEdit(v);break
 case 'test':openSheet('Send a test?',`Use the saved ${esc(v)} connection to send a simulated 2014 BMW i8 deal. This will not mark any real vehicle as sent.`,btn('close','Cancel')+submit('Send test'),()=>run('test-'+v),'compact');break

 case 'scraper':run(k).catch(error);break
 case 'mailer':openSheet('Send these now?', 'Send '+alertState.deals.waiting+' matching vehicle'+(alertState.deals.waiting===1?'':'s')+' via '+deliveryNames().join(', ')+'?',btn('close','Cancel')+submit('Send'),()=>run(k),'compact');break
 case 'filter':listingFilters();break
 case 'clear':clearFilters();dialog.close();list();break
 }
})

renderNav(currentView()||'listings')
content.innerHTML='<p class="empty" role="status">Loading…</p>'
refresh().catch(error).then(()=>{
 const id=openVehicleId()
 if(id&&!dialog.open)vehicle(id,reviewing())
})
listen(receive,lost)
