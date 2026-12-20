import { alertState, appState, listingState } from './state.js'
import { $, btn, clock, content, dialog, empty, error, esc, field, money, num, submit } from './view.js'
import { channelNames, deliveryNames, loadDeals, review, reviewPager } from './alerts.js'
import { describe, loadOptions, readAttributes, vehicleFields } from './filters.js'
import { api } from './api.js'
import { openSheet } from './dialogs.js'

function vehicleSummary(f){
 const bike=f.vehicle_type==='motorcycle'
 return [bike?'Motorcycle':'Car',f.category,f.make,f.model,
  f.engine_size_min&&'From '+f.engine_size_min+' cc',f.engine_size_max&&'Up to '+f.engine_size_max+' cc',
  f.lams_approved&&'LAMS approved',f.year_min&&f.year_min+'+',f.year_max&&'Through '+f.year_max].filter(Boolean).join(' · ')
}

export function createSettings({refresh,render}){
 function rules(){
  const alerts=appState.view==='alerts'
  const items=alerts?appState.config.alerts:appState.config.searches.filter_sets
  content.innerHTML=(alerts?`<div class="panel"><div class="block"><h2>Ready to send · ${alertState.deals.total}</h2><p>Choose all matching listings or only deals below the median for similar vehicles.</p>${deliveryNames().length?'<p>Up to 500 vehicles per digest · '+deliveryNames().join(', ')+'</p>':'<p><a class="btn" href="#channels">Set up notifications</a></p>'}</div>${alertState.deals.items.map(review).join('')||empty('No pending deals for the enabled channels.')}${alertState.deals.total>50?reviewPager():''}</div>`:'')+
  `<div class="panel"><div class="block line"><h2>${alerts?'Alert rules':'Vehicle searches'}</h2>${alerts?'':btn('pages',appState.config.searches.max_pages+' pages per search','settings')}</div>
  ${items.map((f,i)=>`<div class="line block"><div><h3>${esc(f.name)}</h3><p>${esc([vehicleSummary(f),describe(f.attributes),f.max_price&&'Up to '+money(f.max_price),f.max_kms&&num(f.max_kms)+' km max',alerts&&f.all_matches&&'All matches',alerts&&'Last '+(f.days_back??3)+' days'].filter(Boolean).join(' · ')||'All vehicles')}</p></div>${btn('edit:'+i,'Edit<span class="sr"> '+esc(f.name)+'</span>')}</div>`).join('')||empty('Create your first rule to get started.')}</div>`
 }
 async function update(key,value,previous){
  appState.config=await api('settings',{key,value,previous})
  if(key==='searches'){listingState.includeOutside=false;appState.loading?.abort();appState.loading=null;await refresh();return}
  const next=await loadDeals()
  if(!next)return
  alertState.deals=next
  await render()
 }
 async function edit(index){
  const token=++appState.detailToken
  if(!await loadOptions().catch(error)||token!==appState.detailToken)return
  const alerts=appState.view==='alerts',key=appState.view,prev=appState.config[key]
  const items=alerts?prev:prev.filter_sets,adding=index==='new'
  const f=adding?{}:items[index]
  const save=next=>update(key,alerts?next:{...prev,filter_sets:next},prev)

  const schedule=appState.config.schedule[alerts?'mailer':'scraper']
  const linked=schedule?.filter_names?.includes(f.name)||schedule?.rows?.some(r=>r.name===f.name&&(r.interval||alerts&&Object.keys(channelNames).some(k=>appState.channels[k]?.enabled&&!r.channels.includes(k))))
  const bike=f.vehicle_type==='motorcycle'
  openSheet((adding?'New ':'Edit ')+(alerts?'alert rule':'search'),`<div class="grid">
  <div class="wide vehicle-switch" role="radiogroup" aria-label="Vehicle type">
   <label><input class="sr" type="radio" name="vehicle_type" value="car" ${bike?'':'checked'}>Car</label>
   <label><input class="sr" type="radio" name="vehicle_type" value="motorcycle" ${bike?'checked':''}>Motorcycle</label>
  </div>
  ${field('Name','name',f.name,'text','required maxlength="80"'+(linked?' readonly':''))}
  <label>Listing type<select name="classifieds"><option value="">Any</option><option value="true" ${f.classifieds===true?'selected':''}>Classified</option><option value="false" ${f.classifieds===false?'selected':''}>Auction</option></select></label>
  <fieldset class="vehicle-fields" data-vehicle="car" ${bike?'disabled':''}>
  ${field('Make','make',bike?'':f.make,'text')}${field('Models, comma separated','model',bike?'':f.model,'text')}
  </fieldset>
  <fieldset class="vehicle-fields" data-vehicle="motorcycle" ${bike?'':'disabled'}>
  ${alerts?'':field('Category','category',f.category,'text','placeholder="sports"')}
  ${field('Make','make',bike?f.make:'','text','placeholder="yamaha"')}
  ${field(alerts?'Exact model':'Search keywords','model',bike?f.model:'','text','placeholder="R3"')}
  ${field('Latest year','year_max',f.year_max)}
  ${field('Minimum engine size (cc)','engine_size_min',f.engine_size_min)}
  ${field('Maximum engine size (cc)','engine_size_max',f.engine_size_max)}
  ${alerts?'':field('Trade Me district ID','district_id',f.district_id)+`<label>LAMS approval<select name="lams_approved"><option value="">Any</option><option value="true" ${f.lams_approved?'selected':''}>Approved only</option></select></label>`}
  </fieldset>
  ${field('Minimum price','min_price',f.min_price)}${field('Maximum price','max_price',f.max_price)}
  ${field('Earliest year','year_min',f.year_min)}${field('Maximum km','max_kms',f.max_kms)}
  ${field('Trade Me region ID','region_id',f.region_id)}
  ${alerts?'<label class="wide"><input type="checkbox" name="all_matches" value="1" '+(f.all_matches?'checked':'')+'> All matching listings (ignore comparison and discount limits)</label>':''}
  ${alerts?field('Lookback in days','days_back',f.days_back??3)+field('Year difference ±','year_window',f.year_window??2)+field('Mileage difference ± km','km_window',f.km_window)+field('Minimum discount %','min_discount',f.min_discount??0,'number','max="100" step="0.1"')+field('Minimum comparisons','min_comps',f.min_comps??2,'number','required') :''}
  <fieldset class="vehicle-fields" data-vehicle="car" ${bike?'disabled':''}>
  <details class="wide preferences" ${Object.keys(f.attributes||{}).length?'open':''}><summary>Vehicle specifications</summary>
  <p>${alerts?'Only vehicles meeting these specifications qualify, both as deals and as price comparisons.':'Apply after fetching details. Unmatched vehicles stay in history and outside the default market.'} Each selected field must match. Use exact values and enter engine size in cc.</p>
  <div class="grid spec-form">${vehicleFields(f.attributes)}</div></details>
  </fieldset>
  <small class="wide">Use Trade Me URL names for makes and categories. Leave optional limits blank for any value.${linked?' To rename or delete, first save this row as Manual only with all available channels selected in Schedule.':''}</small></div>`,
  (adding||linked?'':btn('delete','Delete','','danger'))+btn('close','Cancel')+submit('Save changes'),async fd=>{
  const draft={...f,attributes:readAttributes(fd),vehicle_type:fd.get('vehicle_type')}
  if(draft.vehicle_type==='car'){
   for(const key of ['category','year_max','engine_size_min','engine_size_max','district_id','lams_approved'])delete draft[key]
  }
  for(const [k,v] of fd){
  if(k.startsWith('spec-')||k==='vehicle_type')continue
  if(k==='name')draft.name=v.trim()
  else if(k==='make'||k==='category')draft[k]=v.trim().toLowerCase()||null
  else if(k==='model'&&draft.vehicle_type==='motorcycle')draft.model=v.trim()||null
  else if(k==='model'){
  const a=v.toLowerCase().split(',').map(x=>x.trim()).filter(Boolean)
  draft.model=a.length>1?a:a[0]||null
  }else if(k==='classifieds'||k==='lams_approved')draft[k]=v===''?null:v==='true'
  else draft[k]=v===''?null:+v
  }
  if(alerts)draft.all_matches=fd.has('all_matches')
  if(alerts&&draft.min_comps<2)throw Error('Choose at least two comparisons.')
  await save(adding?[...items,draft]:items.with(index,draft))
  })
  $('.vehicle-switch').onchange=e=>{
   for(const group of dialog.querySelectorAll('[data-vehicle]'))group.disabled=group.dataset.vehicle!==e.target.value
  }
  const del=$('[data-act="delete"]')
  if(del)del.onclick=async()=>{
  if(!confirm('Delete '+f.name+'? Existing listings will be kept.'))return
  try{await save(items.toSpliced(index,1));dialog.close()}catch(e){error(e)}
  }
 }
 function scheduleRow(job,name){
  const s=appState.config.schedule[job]
  const row=s?.rows?.find(r=>r.name===name)
  if(row)return row
  const daily=!s?.rows&&s?.enabled&&(!s.filter_names?.length||s.filter_names.includes(name))
  return {name,interval:daily?1440:0,hour:s?.hour??18,minute:s?.minute??0,channels:Object.keys(channelNames)}
 }
 function settings(){
  if($('#times')?.dataset.dirty)return
  const prev=appState.config.schedule,rows=[]
  const options=[[0,'Manual only'],[1440,'Daily'],[15,'Every 15 minutes'],[30,'Every 30 minutes'],[60,'Hourly'],...[2,4,6,12].map(h=>[h*60,'Every '+h+' hours'])]
  function section(job,title,hint,items){
  return `<section class="panel"><div class="block"><h2>${title}</h2><p>${hint}</p></div>${items.map(f=>{
  const r=scheduleRow(job,f.name),i=rows.length
  rows.push({job,r})
  return `<div class="block timing" role="group" aria-labelledby="rule${i}">
  <div class="timing-name"><h3 id="rule${i}">${esc(f.name)}</h3><small>${esc([vehicleSummary(f),describe(f.attributes),f.max_price&&'Up to '+money(f.max_price)].filter(Boolean).join(' · ')||'All vehicles')}</small></div>
  <div class="cadence"><label><span class="sr">Frequency for ${esc(f.name)}</span><select name="freq${i}">${options.map(([n,label])=>`<option value="${n}" ${r.interval===n?'selected':''}>${label}</option>`).join('')}</select></label>
  <input type="time" name="time${i}" aria-label="Daily time for ${esc(f.name)}" value="${clock(r)}" required ${r.interval===1440?'':'disabled hidden'}></div>
  ${job==='mailer'?`<fieldset class="routes"><legend class="sr">Delivery channels for ${esc(f.name)}</legend>${Object.entries(channelNames).map(([k,label])=>{
  const active=appState.channels[k]?.configured&&appState.channels[k].enabled
  return `<label><input type="checkbox" role="switch" name="via${i}" value="${k}" ${active?(r.channels.includes(k)?'checked':''):'disabled'}>${label}${active?'':' <small>Inactive</small>'}</label>`
  }).join('')}</fieldset>`:''}</div>`
  }).join('')||`<div class="block"><a class="btn" href="#${job==='scraper'?'searches':'alerts'}">${job==='scraper'?'Manage searches':'Manage alert rules'}</a></div>`}</section>`
  }
  content.innerHTML='<form id="times">'+
  section('scraper','Vehicle searches','Choose when to check Trade Me for each search.',appState.config.searches.filter_sets)+
  section('mailer','Deal digests','One digest per channel for all rules due together. Choose delivery channels for each alert rule. Manual sends use the same switches.',appState.config.alerts)+
  '<p>Intervals start at midnight Auckland time. Searches run before digests due at the same time. Inactive channels stay silent until enabled in <a href="#channels">Notifications</a>.</p><div class="line schedule-save"><span id="feedback" role="status"></span>'+submit('Save schedule')+'</div></form>'
  const form=$('#times')
  form.oninput=e=>{
  form.dataset.dirty='1'
  $('#feedback').textContent='Unsaved changes'
  const t=e.target
  if(t.tagName==='SELECT'){
  const time=t.closest('.cadence').querySelector('input')
  time.hidden=time.disabled=t.value!=='1440'
  }
  }
  form.onsubmit=async e=>{
  e.preventDefault()
  const fd=new FormData(form),value={scraper:{rows:[]},mailer:{rows:[]}}
  rows.forEach(({job,r},i)=>{
  const [hour,minute]=(fd.get('time'+i)||clock(r)).split(':').map(Number)
  value[job].rows.push({name:r.name,hour,minute,interval:+fd.get('freq'+i),...(job==='mailer'?{channels:fd.getAll('via'+i)}:{})})
  })
  form.inert=true
  try{
  await update('schedule',value,prev)
  if(appState.view==='settings'){delete form.dataset.dirty;settings();$('#feedback').textContent='Schedule saved'}
  }catch(e){form.inert=false;error(e)}
  }
 }

 const providers={
  Gmail:['smtp.gmail.com',465,'Enable two-step verification and create a Google app password.','https://support.google.com/accounts/answer/185833'],
  'iCloud Mail':['smtp.mail.me.com',587,'Use your full iCloud email address and an app-specific password.','https://support.apple.com/en-us/102525'],
  'Yahoo Mail':['smtp.mail.yahoo.com',465,'Generate an app password under Account Security.','https://help.yahoo.com/kb/SLN4724.html'],
  Fastmail:['smtp.fastmail.com',465,'Create an app password with Mail access.','https://www.fastmail.help/hc/en-us/articles/1500000278342-Server-names-and-ports'],
  'Zoho Mail':['smtp.zoho.com',465,'For personal accounts. Check your data centre and generate an app password if MFA is enabled.','https://www.zoho.com/mail/help/zoho-smtp.html'],
  Custom:['',465,'Use the SMTP host and encrypted port from your provider. Password authentication only. OAuth-only servers are unsupported.']
 }

 function channelPage(){
  const enabled=appState.config.mcp??false
  content.innerHTML=`<div class="panel line block"><div><h2>AI access (MCP)</h2><p>Allow local AI clients to read listings, create and run searches, and schedule alerts on enabled channels. Only enable on a trusted localhost installation.</p><code>${location.origin}/mcp</code></div><label><input type="checkbox" role="switch" id="mcp" aria-label="Enable AI access (MCP)" ${enabled?'checked':''}> Enabled</label></div>`+'<div class="panel">'+Object.entries(channelNames).map(([k,label])=>{
  const v=appState.channels[k]
  return `<div class="line block"><div><h2>${label} <span class="tag ${v.enabled?'good':''}">${v.enabled?'Enabled':v.configured?'Off':'Not set up'}</span></h2><p>${k==='email'?esc(v.email_to||'Send through your email provider'):k==='discord'?'Post to a Discord channel':'Deliver a JSON payload over HTTPS'}</p></div><div class="line">${v.configured?btn('test:'+k,'Send test'):''}${btn('channel:'+k,v.configured?'Edit':'Set up','',v.configured?'':'primary')}</div></div>`
  }).join('')+'</div><p>Passwords and webhook URLs are encrypted on the server. Tests use the saved connection, even if automatic delivery is off.</p>'
  $('#mcp').onchange=async ({target})=>{
   target.disabled=true
   try{appState.config=await api('settings',{key:'mcp',previous:enabled,value:target.checked});if(target.isConnected)channelPage()}
   catch(e){target.disabled=false;target.checked=enabled;error(e)}
  }
 }
 function channelEdit(k){
  const v=appState.channels[k],email=k==='email'
  const selected=Object.keys(providers).find(p=>providers[p][0]===v.smtp_host)||(v.configured?'Custom':'Gmail')
  const smtp=`<label class="wide">Provider<select name="provider">${Object.keys(providers).map(p=>`<option ${p===selected?'selected':''}>${p}</option>`).join('')}</select></label><p id="hint" class="wide"></p>
  ${field('SMTP server','smtp_host',v.smtp_host,'text','required')}${field('Port','smtp_port',v.smtp_port,'number','required max="65535"')}
  <label>Transport<select name="transport"><option value="tls">Implicit TLS</option><option value="start">STARTTLS</option></select></label>
  ${field('Username','smtp_user',v.smtp_user,'text','required autocomplete="username"')}
  ${field('Sender address','email_from',v.email_from,'email','required')}${field('Recipient','email_to',v.email_to,'email','required')}`
  const hook=k==='discord'?'In Discord, open Server Settings → Integrations → Webhooks. Create a webhook and copy its URL.':'Receives an HTTPS POST with JSON fields event (test or deal), title and message.'
  openSheet(channelNames[k],`<div class="grid">${email?smtp:'<p class="wide">'+hook+'</p>'}
  <label class="wide">${email?'App password':'Webhook URL'}<input type="password" name="secret" autocomplete="new-password" ${v.configured?'placeholder="Leave blank to keep saved value"':'required'}></label>
  <label class="wide"><span><input type="checkbox" name="enabled" ${!v.configured||v.enabled?'checked':''}> Enable deal notifications</span></label></div>`,
  (v.configured?btn('remove','Remove','','danger'):'')+btn('close','Cancel')+submit('Save channel'),async fd=>{
  const value=Object.fromEntries(fd)
  value.enabled=fd.has('enabled')
  if(email){value.smtp_port=+value.smtp_port;value.starttls=value.transport==='start';delete value.transport}
  appState.channels=await api('channels',{channel:k,value})
  const next=await loadDeals()
  if(!next)return
  alertState.deals=next
  await render()
  })
  if(email){
  const form=$('dialog form').elements
  function preset(initial){
  const [host,port,hint,url]=providers[form.provider.value]
  $('#hint').innerHTML=hint+(url?' <a target="_blank" rel="noopener noreferrer" href="'+url+'">Provider guide</a>':'')
  if(initial&&v.configured){form.transport.value=v.starttls?'start':'tls';return}
  form.smtp_host.value=host;form.smtp_port.value=port;form.transport.value=port===587?'start':'tls'
  }
  form.provider.onchange=()=>preset(false)
  form.smtp_user.onchange=()=>{if(!form.email_from.value&&form.smtp_user.value.includes('@'))form.email_from.value=form.smtp_user.value}
  preset(true)
  }
  const remove=$('[data-act="remove"]')
  if(remove)remove.onclick=async()=>{
  if(!confirm('Remove this connection and its saved secret?'))return
  try{
   appState.channels=await api('channels',{channel:k,value:null})
   dialog.close()
   const next=await loadDeals()
   if(next){alertState.deals=next;render()}
  }catch(e){error(e)}
  }
 }
 return { channelEdit, channelPage, edit, rules, settings, update }
}
