import { appState } from './state.js'
import { $, btn, content, empty, esc, num, held } from './view.js'
import { api } from './api.js'

let older=[]
const clockNZ=new Intl.DateTimeFormat('en-NZ',{hour:'numeric',minute:'2-digit'})
const dayNZ=new Intl.DateTimeFormat('en-NZ',{weekday:'long',day:'numeric',month:'long'})
const dayYearNZ=new Intl.DateTimeFormat('en-NZ',{day:'numeric',month:'long',year:'numeric'})
const time=value=>{const at=new Date(value);return `<time datetime="${at.toISOString()}">${clockNZ.format(at)}</time>`}
function dayName(value){
 const at=new Date(value),now=new Date(),before=new Date(now)
 before.setDate(now.getDate()-1)
 const same=other=>at.toDateString()===other.toDateString()
 return same(now)?'Today':same(before)?'Yesterday':(at.getFullYear()===now.getFullYear()?dayNZ:dayYearNZ).format(at)
}
function duration(run){
 const seconds=Math.max(0,Math.round((Date.parse(run.finished)-Date.parse(run.started))/1000))
 return seconds<60?seconds+'s':Math.floor(seconds/60)+'m '+seconds%60+'s'
}
const count=(n,one,many=one+'s')=>num(n)+' '+(n===1?one:many)
const failed=run=>/^(Error|Incomplete|Worker|interrupted)/.test(run.result)

// The counts in the result of a check, or null when it has none.
function counts(run){
 const found=run.job==='scraper'&&/^(?:Incomplete: )?(\d+) listings seen, (\d+) new, (\d+) closed .*?(\d+) unavailable(?: · Failed: (.*))?$/s.exec(run.result)
 if(!found)return null
 const [read,added,closed,unread]=found.slice(1,5).map(Number)
 return {read,added,closed,unread,problem:found[5]}
}
// Nothing in it is worth a line of its own.
function quiet(run){
 if(run.job==='mailer')return /^0 digests sent · /.test(run.result)
 const c=counts(run)
 return !!c&&!failed(run)&&!c.added&&!c.closed&&!c.unread&&!perWatch(run).some(r=>r.problems.size)
}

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
function checked(rows){
 return rows.length===1?'Checked '+rows[0].name:rows.length?'Checked '+rows.length+' watches':'Checked Trade Me'
}
// What happened comes first, then what was done.
function describe(run,rows){
 if(run.job==='mailer'){
  const sent=/^(\d+) digests sent · (\d+) vehicles$/.exec(run.result)
  if(!sent)return ['Notifications',run.result]
  return +sent[1]?['Sent '+count(+sent[2],'vehicle')+' in '+count(+sent[1],'message'),'']:['Nothing new to send','']
 }
 if(run.job!=='scraper')return ['Notification test',run.result]
 const c=counts(run)
 if(!c)return [checked(rows),run.result]
 return [c.added?count(c.added,'new vehicle'):'Nothing new',
  [checked(rows),count(c.read,'vehicle')+' seen',c.closed&&count(c.closed,'vehicle')+' no longer listed',
   c.unread&&'Details of '+count(c.unread,'vehicle')+' could not be read',
   !rows.some(r=>r.problems.size)&&c.problem].filter(Boolean).join(' · ')]
}
function entry(run){
 const rows=perWatch(run)
 const [title,detail]=run.result==='running'?[run.job==='scraper'?checked(rows).replace('Checked','Checking'):'Sending','Running now…']:describe(run,rows)
 return `<div class="block run"><div class="line"><h3>${esc(title)} ${failed(run)?'<span class="tag good">Needs attention</span>':''}</h3><small>${time(run.started)}${run.finished?' · '+duration(run):''}${run.slot?'':' · started by hand'}</small></div>
 ${detail?`<p>${esc(detail)}</p>`:''}${rows.length?'<ul>'+rows.map(r=>{
  const exists=r.id&&appState.config.watches.some(w=>w.id===r.id)
  return `<li><span>${exists?`<a class="link" href="${r.vehicles?'/?watch=':'/watches/'}${encodeURIComponent(r.id)}">${esc(r.name)}</a>`:esc(r.name)}</span><b>${num(r.vehicles)}</b>${r.problems.size?`<small class="saving">${esc([...r.problems].join('. '))}</small>`:''}</li>`
 }).join('')+'</ul>':''}</div>`
}
function folded(group,open){
 const id=String(group.at(-1).id),checks=group.filter(run=>run.job==='scraper').length
 const from=time(group.at(-1).started),to=time(group[0].started),span=from.replace(/<[^>]*>/g,'')===to.replace(/<[^>]*>/g,'')?to:from+' to '+to
 const label=checks?count(checks,'check')+' found nothing new':count(group.length,'notification check')+' with nothing new to send'
 return `<details class="block quiet" data-run="${id}" ${open.has(id)?'open':''}><summary>${label}<small>${span}</small></summary>${
  group.map(run=>`<p>${time(run.started)} · ${esc(run.job==='scraper'?checked(perWatch(run)):'Nothing new to send')}</p>`).join('')}</details>`
}
export function activity(){
 const seen=new Set(appState.runs.map(r=>r.id))
 const runs=[...appState.runs,...older.filter(r=>!seen.has(r.id))]
 const days=[]
 for(const run of runs){
  const name=dayName(run.started)
  if(days.at(-1)?.name!==name)days.push({name,groups:[]})
  const {groups}=days.at(-1),last=groups.at(-1)
  if(quiet(run)&&last&&quiet(last[0]))last.push(run)
  else groups.push([run])
 }
 const open=new Set([...content.querySelectorAll('details[open][data-run]')].map(d=>d.dataset.run))
 const markup=(days.map(({name,groups})=>`<section class="day"><h2>${esc(name)}</h2><div class="panel">${
  groups.map(group=>group.length===1?entry(group[0]):folded(group,open)).join('')}</div></section>`).join('')
  ||'<div class="panel">'+empty('<h2>Nothing has run yet</h2><p>Checks and notifications appear here.</p>')+'</div>')+
 (runs.length&&runs.at(-1).id>1?'<div class="bar">'+btn('earlier','Show earlier')+'</div>':'')
 if(content.activityMarkup===markup&&$('.run,.quiet'))return
 if(held()&&$('.run,.quiet')){held().then(()=>{if(appState.view==='activity')activity()});return}
 content.innerHTML=content.activityMarkup=markup
}
export async function showEarlier(){
 const loaded=new Set([...appState.runs,...older].map(r=>r.id)).size
 older=[...older,...await api('runs?offset='+loaded)]
 activity()
}
