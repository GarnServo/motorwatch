import { alertState, appState, listingState, saved, changeQuery, clearFilters, cancelBrowse } from './ui/state.js'
import { api } from './ui/api.js'
import { syncAlertCount, applyBadges, deliveryNames, loadDeals, watchAlertExpiry } from './ui/alerts.js'
import { setText, $, btn, content, dialog, empty, error, esc, field, icon, listingFocus, pages, persist, submit, timestamp } from './ui/view.js'
import { progress, status, toastTimer } from './ui/jobs.js'
import { marketPeek } from './ui/markets.js'
import { list, listingFilters, results } from './ui/listings.js'
import { createSettings } from './ui/settings.js'
import { closeMenu, closeSettings, installNavigation } from './ui/navigation.js'
import { openSheet, vehicle } from './ui/dialogs.js'

const {channelEdit,channelPage,edit,rules,settings,update}=createSettings({refresh,render})
installNavigation(render)
watchAlertExpiry(()=>appState.view==='listings'?applyBadges():appState.view==='alerts'?render():undefined)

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
 appState.inventory=bootstrap.inventory
 if(bootstrap.settings){
  appState.config=bootstrap.settings
  appState.channels=bootstrap.channels
  appState.settingsRevision=bootstrap.revision
 }
 marketPeek.reset()
 listingState.filterChoices=null
 $('#notice').textContent=''
 const waitForReview=location.hash==='#alerts'
 const ready=waitForReview?null:render()
 const {value,failure}=await preview
 signal.throwIfAborted()
 if(waitForReview||value&&appState.view==='alerts')await render()
 else if(value&&appState.view==='listings')await applyBadges()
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
 const index=previous?latest.findIndex(r=>r.id===previous.id):latest.length
 const changed=latest.slice(0,index+(previous?.result==='running'?1:0))
 if(index<0||(!previous&&latest.length===20)||changed.some(r=>r.job==='scraper'&&r.result!=='running'))return refresh()
 if(changed.some(r=>r.job==='mailer')){
  await loadDeals()
 }
 appState.runs=latest
 if(appState.view==='listings'&&$('#results')){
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

function checkSoon(ms){clearTimeout(appState.timer); appState.timer=setTimeout(poll,ms)}
async function poll(){
 try{
 if(!document.hidden&&appState.config){
 const state=await api('health')
 if(state.busy!==appState.busy||state.last!==(appState.runs[0]?.id||0))await refreshJobs()
 else if(appState.busy)await progress(state)
 else {
  if($('#health').className==='off')status()
  // A read that failed while the server was unreachable may have left old data.
  // A write that timed out keeps its warning, because it may have completed.
  if(/Cannot reach|Request timed out(?!\.)/.test($('#notice').textContent))await refresh()
 }
 await showSaved(state.inventory)
 }else if(!appState.config)await refresh()
 }catch(e){$('#health').className='off';$('#health').textContent='Disconnected';error(e)}
 finally{if(!document.hidden)checkSoon(appState.busy?1000:5000)}
}
document.addEventListener('visibilitychange',()=>{
 clearTimeout(appState.timer)
 if(!document.hidden)checkSoon(50)
})

function render(){
 if(!appState.config)return
 cancelBrowse()
 appState.detailToken++
 const previous=appState.view
 appState.view=Object.hasOwn(pages,location.hash.slice(1))?location.hash.slice(1):'listings'
 if(appState.view!==previous){
  marketPeek.reset()
  if(previous==='alerts')alertState.reviewReady=false
  if(previous==='listings'){
   alertState.badges?.controller.abort()
   alertState.badges=null
  }
 }
 renderHeader()
 const ready=renderContent()
 if(appState.view==='alerts'&&!alertState.reviewReady){
  return loadDeals().then(next=>{
   if(next&&appState.view==='alerts'&&location.hash==='#alerts'){
    renderHeader()
    rules()
   }
  }).catch(error)
 }
 return ready
}
function renderHeader(){
 const title=pages[appState.view]+' · Motorwatch'
 if(document.title!==title)document.title=title
 const navLink=k=>`<a href="#${k}" ${k===appState.view?'class="active" aria-current="page"':''}>${icon(k==='channels'?'mail':k)}${pages[k]}</a>`

 const nav=$('nav')
 const navKey=appState.view
 if(nav.dataset.key!==navKey){
  nav.dataset.key=navKey
  nav.innerHTML=['listings','alerts','searches','activity'].map(navLink).join('')+`<details><summary>${icon('settings')}Settings</summary>${navLink('settings')}${navLink('channels')}${navLink('ai')}</details>`
 }
 syncAlertCount()
 if(document.body.dataset.view!==appState.view)document.body.dataset.view=appState.view
 setText($('#eyebrow'),['settings','channels','ai'].includes(appState.view)?'Settings':appState.view==='listings'?'Trade Me Motors':'Motorwatch')
 appState.busy=appState.runs.some(r=>r.result==='running')
 setText($('h1'),pages[appState.view])
 if(appState.view!=='listings'||!$('#results'))$('#subtitle').innerHTML={
 listings:$('#results')?'Updating listings…':'Loading listings…',
 alerts:'Review matching deals before sending notifications.',
 searches:'Choose which vehicles to collect from Trade Me.',activity:'The last 20 search and notification runs.',settings:'Pacific/Auckland · Search and digest schedules.',ai:'Connect a local assistant to Motorwatch using MCP.',channels:'Manage delivery channels and test each connection.'}[appState.view]
 const actions=$('#actions')
 const markup={
 listings:btn('scraper',appState.busy?'Running…':'Run search','run','primary'),
 searches:btn('edit:new','New search','plus','primary'),
 alerts:btn('edit:new','New rule','plus')+(alertState.reviewReady&&alertState.deals.total&&deliveryNames().length?btn('mailer','Send alerts','mail','primary'):'')
 }[appState.view]||''
 if(actions.rendered!==markup){
  actions.innerHTML=markup
  actions.rendered=markup
 }
}
function duration(run){
 const seconds=Math.max(0,Math.round((Date.parse(run.finished)-Date.parse(run.started))/1000))
 return seconds<60?seconds+'s':Math.floor(seconds/60)+'m '+seconds%60+'s'
}
function renderContent(){
 const ready=appState.view==='listings'?list():null
 if(['alerts','searches'].includes(appState.view))rules()
 if(appState.view==='settings')settings()
 if(appState.view==='channels')channelPage()
 if(appState.view==='ai')return import('./ui/ai.js').then(({integration})=>{
  if(appState.view==='ai')return integration()
 }).catch(error)
 status()
 if(appState.view==='activity')content.innerHTML='<div class="panel">'+(appState.runs.map(r=>`<div class="block"><div class="line"><h3>${r.job==='scraper'?'Vehicle search':r.job==='mailer'?'Deal notifications':esc(r.job)}</h3><small>${timestamp(r.started,true)}${r.finished?' · '+duration(r):''}</small></div><p>${esc(r.result)}</p></div>`).join('')||empty('No jobs yet.'))+'</div>'
 return ready
}

async function run(job){
 clearTimeout(toastTimer)
 $('#job').className='working'
 $('#job').textContent='Starting…'
 try{appState.follow=(await api(job,{})).id}catch(e){$('#job').textContent='';throw e}
 await refreshJobs()
 checkSoon(1400)
}
document.addEventListener('click',async e=>{
 if(e.target.closest('.skip')){e.preventDefault();$('#main').focus();return}
 if(e.target.closest('a[href^="#"]:not([data-act])'))closeMenu()
 else if(!e.target.closest('nav details'))closeSettings()
 const action=e.target.closest('[data-act]')?.dataset.act
 if(!action){
 const tr=e.target.closest('tr[data-id]')
 if(tr&&!e.target.closest('a,button'))vehicle(tr.dataset.id)
 return
 }
 e.preventDefault()
 const [k,v]=action.split(':')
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
 case 'evidence':vehicle(v,true);break
 case 'car':vehicle(v,appState.view==='alerts');break
 case 'save':
 const rowIndex=e.target.closest('tr')?.sectionRowIndex
 saved.has(v)?saved.delete(v):saved.add(v)
 persist('motorwatch.saved',[...saved])
 for(const b of document.querySelectorAll('[data-act^="save:"]')){
  if(b.dataset.act!==action)continue
  b.classList.toggle('on',saved.has(v))
  b.setAttribute('aria-pressed',String(saved.has(v)))
 }
 if($('#results'))await results()
 const focusTarget=[...(dialog.open?dialog:content).querySelectorAll('[data-act^="save:"]')].find(b=>b.dataset.act===action)
 if(focusTarget)focusTarget.focus({preventScroll:true})
 else listingFocus(rowIndex,'.bookmark button').focus()
 break
 case 'tab':changeQuery({tab:v});results();$('#statusFilter').focus({preventScroll:true});break
 case 'page':listingState.page=+v;await results();$('.title')?.focus();break
 case 'channel':channelEdit(v);break
 case 'test':openSheet('Send a test?',`Use the saved ${esc(v)} connection to send a simulated 2014 BMW i8 deal. This will not mark any real alerts as sent.`,btn('close','Cancel')+submit('Send test'),()=>run('test-'+v));break

 case 'scraper':run(k).catch(error);break
 case 'mailer':openSheet('Send deal notifications?', 'Send '+alertState.deals.total+' matching vehicle'+(alertState.deals.total===1?'':'s')+' in batches of up to 500 per channel via '+deliveryNames().join(', ')+'?',btn('close','Cancel')+submit('Send alerts'),()=>run(k));break
 case 'edit':edit(v);break
 case 'pages':{
 const prev=appState.config.searches
 openSheet('Search depth',field('Pages per search','pages',prev.max_pages,'number','required max="100"'),submit('Save'),fd=>update('searches',{...prev,max_pages:+fd.get('pages')},prev))
 break}
 case 'filter':listingFilters();break
 case 'clear':clearFilters();dialog.close();list();break
 }
})

content.innerHTML='<p class="empty" role="status">Loading vehicles…</p>'
refresh().catch(error).finally(()=>checkSoon(3000))
