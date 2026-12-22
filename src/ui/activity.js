import { appState } from './state.js'
import { $, btn, content, empty, esc, num, timestamp } from './view.js'
import { api } from './api.js'

let older=[]
function duration(run){
 const seconds=Math.max(0,Math.round((Date.parse(run.finished)-Date.parse(run.started))/1000))
 return seconds<60?seconds+'s':Math.floor(seconds/60)+'m '+seconds%60+'s'
}
const failed=run=>/^(Error|Incomplete|Worker|interrupted)/.test(run.result)
const quiet=run=>run.job==='mailer'&&/^0 digests sent · /.test(run.result)

// One line per watch, whatever number of models it searched for.
function perWatch(run){
 const found=new Map()
 for(const s of Array.isArray(run.searches)?run.searches:[]){
  const key=s.watch??s.name
  const row=found.get(key)||{id:s.watch,name:s.name,vehicles:0,problems:new Set()}
  row.vehicles+=s.vehicles||0
  if(s.problem)row.problems.add(s.problem)
  found.set(key,row)
 }
 return [...found.values()]
}
function outcome(run){
 if(run.result==='running')return 'Running now…'
 if(run.job==='mailer'){
  const sent=/^(\d+) digests sent · (\d+) vehicles$/.exec(run.result)
  if(sent)return +sent[1]?'Sent '+num(+sent[2])+(sent[2]==='1'?' vehicle':' vehicles')+' in '+sent[1]+(sent[1]==='1'?' message':' messages'):'Nothing new to send'
 }
 return run.result
}
function entry(run){
 const rows=perWatch(run)
 const title=run.job==='scraper'?(rows.length===1?'Checked '+rows[0].name:rows.length?'Checked '+rows.length+' watches':'Checked Trade Me'):run.job==='mailer'?'Notifications':'Notification test'
 return `<div class="block run"><div class="line"><h3>${esc(title)} ${failed(run)?'<span class="tag good">Needs attention</span>':''}</h3><small>${timestamp(run.started,true)}${run.finished?' · '+duration(run):''}${run.slot?'':' · started by hand'}</small></div>
 ${rows.length?'<ul>'+rows.map(r=>{
  const exists=r.id&&appState.config.watches.some(w=>w.id===r.id)
  return `<li><span>${exists?`<a class="link" href="${r.vehicles?'/?watch=':'/watches/'}${encodeURIComponent(r.id)}">${esc(r.name)}</a>`:esc(r.name)}</span><b>${num(r.vehicles)}</b>${r.problems.size?`<small class="saving">${esc([...r.problems].join('. '))}</small>`:''}</li>`
 }).join('')+'</ul>':''}<p>${esc(outcome(run))}</p></div>`
}
export function activity(){
 const seen=new Set(appState.runs.map(r=>r.id))
 const runs=[...appState.runs,...older.filter(r=>!seen.has(r.id))]
 const groups=[]
 for(const run of runs){
  const last=groups.at(-1)
  if(quiet(run)&&last&&quiet(last[0]))last.push(run)
  else groups.push([run])
 }
 const open=new Set([...content.querySelectorAll('details[open][data-run]')].map(d=>d.dataset.run))
 const markup='<div class="panel">'+(groups.map(group=>{
  if(group.length===1)return entry(group[0])
  const id=String(group.at(-1).id)
  return `<details class="block quiet" data-run="${id}" ${open.has(id)?'open':''}><summary>${group.length} notification checks with nothing new to send<small>${timestamp(group.at(-1).started,true)} to ${timestamp(group[0].started,true)}</small></summary>${group.map(r=>`<p>${timestamp(r.started,true)}</p>`).join('')}</details>`
 }).join('')||empty('<h2>Nothing has run yet</h2><p>Checks and notifications appear here.</p>'))+
 (runs.length&&runs.at(-1).id>1?'<div class="bar">'+btn('earlier','Show earlier')+'</div>':'')+'</div>'
 if(content.activityMarkup===markup&&$('.run,.quiet'))return
 content.innerHTML=content.activityMarkup=markup
}
export async function showEarlier(){
 const loaded=new Set([...appState.runs,...older].map(r=>r.id)).size
 older=[...older,...await api('runs?offset='+loaded)]
 activity()
}
