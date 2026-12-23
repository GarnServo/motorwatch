import { appState } from './state.js'
import { $, btn, content, dialog, error, esc, field, submit } from './view.js'
import { channelNames, loadDeals } from './alerts.js'
import { desktopAlerts, setDesktopAlerts } from './live.js'
import { api } from './api.js'
import { openSheet } from './dialogs.js'

const depths=[[1,'First page only'],[3,'Up to 3 pages'],[5,'Up to 5 pages'],[10,'Up to 10 pages'],[25,'Up to 25 pages'],[50,'Up to 50 pages'],[100,'Up to 100 pages']]

// Drawing the same thing again would close an open choice and lose the focus.
function draw(box,markup){
 if(box.markup===markup)return
 box.markup=markup
 box.innerHTML=markup
}

export function createSettings({render}){
 function settings(){
  if(!$('#settings')){
   content.innerHTML=`<div id="settings"><section class="panel"><div class="block"><h2>Notifications</h2><p>Choose which of these each watch uses on the watch itself. Passwords and webhook addresses are encrypted.</p></div>
   <div id="channels"></div>
   <div class="block"><div class="line"><div><h3>This browser</h3><p>Shows a desktop notification when a watch finds something, while Motorwatch is open in a tab.</p></div>
   <label class="line switch"><input type="checkbox" role="switch" id="desktop"> Desktop notifications</label></div><p id="desktop-note" role="status"></p></div></section>
   <section class="panel block"><div class="line"><div><h2>Search depth</h2><p>How far each check reads through long results. Reading everything lets Motorwatch notice sold vehicles.</p></div>
   <label><span class="sr">Pages to read</span><select id="pages"></select></label></div></section>
   <div id="ai"></div></div>`
   const desktop=$('#desktop'),note=$('#desktop-note')
   desktop.checked=desktopAlerts()
   desktop.onchange=async()=>{
    note.textContent=''
    try{desktop.checked=await setDesktopAlerts(desktop.checked)}
    catch(e){desktop.checked=false;note.textContent=e.message}
   }
   $('#pages').onchange=async e=>{
    try{appState.config=await api('settings',{key:'pages',previous:appState.config.max_pages,value:+e.target.value})}
    catch(e){error(e)}
    settings()
    e.target.value=appState.config.max_pages
   }
   import('./ai.js').then(({integration})=>{
    const root=$('#ai')
    if(root)return integration(root)
   }).catch(error)
  }
  const pages=appState.config.max_pages
  const choices=depths.some(([n])=>n===pages)?depths:[...depths,[pages,'Up to '+pages+' pages']].sort((a,b)=>a[0]-b[0])
  draw($('#pages'),choices.map(([n,label])=>`<option value="${n}" ${n===pages?'selected':''}>${label}</option>`).join(''))
  draw($('#channels'),Object.entries(channelNames).map(([k,label])=>{
   const v=appState.channels[k]
   return `<div class="line block"><div><h3>${label} <span class="tag ${v.enabled?'good':''}">${v.enabled?'On':v.configured?'Off':'Not set up'}</span></h3><p>${k==='email'?esc(v.email_to||'Send through your email provider'):k==='discord'?'Post to a Discord channel':'Send JSON to an address over HTTPS'}</p></div><div class="line">${v.configured?btn('test:'+k,'Send test'):''}${btn('channel:'+k,(v.configured?'Edit':'Set up')+'<span class="sr"> '+label+'</span>','',v.configured?'':'primary')}</div></div>`
  }).join(''))
 }

 const providers={
  Gmail:['smtp.gmail.com',465,'Enable two-step verification and create a Google app password.','https://support.google.com/accounts/answer/185833'],
  'iCloud Mail':['smtp.mail.me.com',587,'Use your full iCloud email address and an app-specific password.','https://support.apple.com/en-us/102525'],
  'Yahoo Mail':['smtp.mail.yahoo.com',465,'Generate an app password under Account Security.','https://help.yahoo.com/kb/SLN4724.html'],
  Fastmail:['smtp.fastmail.com',465,'Create an app password with Mail access.','https://www.fastmail.help/hc/en-us/articles/1500000278342-Server-names-and-ports'],
  'Zoho Mail':['smtp.zoho.com',465,'For personal accounts. Check your data centre and generate an app password if MFA is enabled.','https://www.zoho.com/mail/help/zoho-smtp.html'],
  Custom:['',465,'Use the SMTP host and encrypted port from your provider. Password authentication only. OAuth-only servers are unsupported.']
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
  <label class="wide search-check"><input type="checkbox" name="enabled" ${!v.configured||v.enabled?'checked':''}>Send notifications here</label></div>`,
  (v.configured?btn('remove','Remove','','danger'):'')+btn('close','Cancel')+submit('Save channel'),async fd=>{
  const value=Object.fromEntries(fd)
  value.enabled=fd.has('enabled')
  if(email){value.smtp_port=+value.smtp_port;value.starttls=value.transport==='start';delete value.transport}
  appState.channels=await api('channels',{channel:k,value})
  const next=await loadDeals()
  if(!next)return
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
   if(next)await render()
  }catch(e){error(e)}
  }
 }
 return { channelEdit, settings }
}
