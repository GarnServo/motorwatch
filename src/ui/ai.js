import { appState } from './state.js'
import { api } from './api.js'
import { $, esc } from './view.js'

const endpoint=location.origin+'/mcp'
const access=data=>api('mcp-access',data)
const json=value=>JSON.stringify({mcpServers:{motorwatch:value}},null,2)

// How each assistant connects. `variable` marks those that read the token from
// the environment. The others get it written in place of YOUR_TOKEN.
const tools={
 'Claude Code':{where:'Terminal',next:'Then type /mcp in Claude Code to check the connection.',
  code:token=>`claude mcp add --transport http --scope user motorwatch ${endpoint}`+(token?' --header "Authorization: Bearer YOUR_TOKEN"':'')},
 Codex:{where:'Terminal',variable:true,next:'Then start a new Codex session.',
  code:token=>`codex mcp add motorwatch --url ${endpoint}`+(token?' --bearer-token-env-var MOTORWATCH_TOKEN':'')},
 Cursor:{where:'~/.cursor/mcp.json',variable:true,next:'Then turn on Motorwatch in the MCP settings of Cursor.',
  code:token=>json({url:endpoint,...(token&&{headers:{Authorization:'Bearer ${env:MOTORWATCH_TOKEN}'}})})},
 'VS Code':{where:'~/.copilot/mcp-config.json',variable:true,next:'Or run “MCP: Add Server” from the Command Palette and choose HTTP.',
  code:token=>json({type:'http',url:endpoint,...(token&&{headers:{Authorization:'Bearer ${MOTORWATCH_TOKEN}'}})})},
 'Gemini CLI':{where:'Terminal',next:'Then type /mcp in Gemini CLI to check the connection.',
  code:token=>`gemini mcp add --transport http --scope user${token?' --header "Authorization: Bearer YOUR_TOKEN"':''} motorwatch ${endpoint}`},
 'Claude Desktop':{where:'claude_desktop_config.json',next:'Open this file from Settings → Developer → Edit Config, then restart Claude. It connects through a small helper that needs Node.js.',
  code:token=>json({command:'npx',args:['-y','mcp-remote',endpoint,'--transport','http-only',...(token?['--header','Authorization:${MOTORWATCH_AUTH}']:[])],
   ...(token&&{env:{MOTORWATCH_AUTH:'Bearer YOUR_TOKEN'}})})}
}

export async function integration(container){
 if($('#integration'))return
 container.innerHTML=`<section class="panel" id="integration">
  <div class="block">
   <div class="line"><h2>AI assistants <span class="tag" id="ready"></span></h2>
    <label class="line"><input type="checkbox" role="switch" id="mcp"> Enable MCP</label></div>
   <p>Let an assistant on this computer look up vehicles and manage your <a class="link" href="/watches">watches</a>. Turning this off leaves your watches running.</p>
   <p role="status" id="aiFeedback"></p>
  </div>
  <details class="block preferences" id="permissions">
   <summary>Permissions</summary>
   <fieldset id="policy" disabled>
    <label class="line"><input type="checkbox" id="readOnly" role="switch"> Read only for all clients</label>
    <p>Read listings, view settings and preview watches. With write access, clients can also run searches and schedule deliveries to enabled notification channels.</p>
    <label class="line"><input type="checkbox" id="requireToken" role="switch"> Require a client token</label>
    <p>Creating a token requires one for every client. Revoke all tokens before switching back to anonymous access. Tokens protect MCP only, so keep Motorwatch on localhost.</p>
    <div id="clients"></div>
    <form class="line" id="addClient">
     <label>Client name <input type="text" required maxlength="64" name="client" placeholder="My laptop"></label>
     <label class="line"><input type="checkbox" name="limited" checked> Read only</label>
     <button type="submit">Create token</button>
    </form>
   </fieldset>
   <div id="issued" hidden><p>Save this token now. Motorwatch only shows it once.</p>
    <pre id="token"></pre><div class="line"><button type="button" data-copy="token">Copy token</button><button type="button" id="hideToken">Dismiss</button></div></div>
   <p role="status" id="policyFeedback"></p>
  </details>
  <div class="block" id="connect">
   <h3>Connect a client</h3>
   <div class="setup"><div class="tools" role="group" aria-label="Assistant">${Object.keys(tools).map(name=>`<button type="button" data-tool="${name}">${name}</button>`).join('')}</div>
    <div id="setup"><p></p><div class="snippet"><div class="line"><small></small><button type="button" data-copy="snippet">Copy</button></div><pre id="snippet"></pre></div></div></div>
   <p>Any other client works with the address <code id="endpoint">${esc(endpoint)}</code> as a Streamable HTTP server. Send a token as a Bearer token.</p>
   <div class="line"><small id="last">Checking access…</small><button type="button" id="checkAccess">Refresh status</button></div>
   <details class="preferences"><summary>Example prompts</summary>
    <p>Which manual Nissan 350Zs under $20,000 have you collected? Include listing links.</p>
    <p>Preview an hourly Discord watch for manual Holden Commodores under $5,000 with fewer than 250,000 km. Ask before saving.</p>
   </details>
  </div>
 </section>`
 const root=$('#integration')
 const enabled=$('#mcp'),mode=$('#readOnly'),required=$('#requireToken')
 const feedback=$('#aiFeedback'),notice=$('#policyFeedback')
 let tool='Claude Code'
 function guide(){
  const {where,code,variable,next}=tools[tool],token=required.checked
  for(const button of root.querySelectorAll('[data-tool]'))button.setAttribute('aria-pressed',String(button.dataset.tool===tool))
  $('#setup p').textContent=(where==='Terminal'?'Run this once in a terminal. ':'Add this to the file below. ')+
   (!token?'':variable?`Set MOTORWATCH_TOKEN to your token before you start ${tool}. `:'Replace YOUR_TOKEN with your token. ')+next
  $('#setup small').textContent=where
  $('#snippet').textContent=code(token)
 }
 root.querySelector('.tools').onclick=e=>{
  const name=e.target.closest('[data-tool]')?.dataset.tool
  if(name){tool=name;guide()}
 }
 function refresh(){
  enabled.checked=!!appState.config.mcp
  $('#ready').textContent=enabled.checked?'Enabled':'Off'
  $('#ready').classList.toggle('good',enabled.checked)
  $('#connect').hidden=!enabled.checked
  $('#permissions').open=enabled.checked
 }
 refresh()
 guide()
 enabled.onchange=async()=>{
  enabled.disabled=true
  try{
   appState.config=await api('settings',{key:'mcp',previous:appState.config.mcp??false,value:enabled.checked})
   feedback.textContent=enabled.checked?'MCP enabled.':'MCP disabled.'
  }catch(e){feedback.textContent=e.message}
  finally{enabled.disabled=false;if(root.isConnected)refresh()}
 }
 const hide=()=>{$('#token').textContent='';$('#issued').hidden=true}
 $('#hideToken').onclick=hide
 for(const button of root.querySelectorAll('[data-copy]'))button.onclick=async()=>{
  const label=button.textContent
  try{await navigator.clipboard.writeText($('#'+button.dataset.copy).textContent);button.textContent='Copied'}
  catch{button.textContent='Select the text to copy it'}
  setTimeout(()=>{button.textContent=label},2000)
 }
 let previous
 async function manage(data){
  const panel=$('#policy'),check=$('#checkAccess')
  panel.disabled=check.disabled=true
  notice.textContent=''
  try{
   const state=await access(data)
   if(!root.isConnected)return
   mode.checked=state.read_only
   required.checked=state.require_token
   required.disabled=state.clients.length>0
   previous=[mode.checked,required.checked]
   guide()
   $('#last').textContent=state.last?'Last successful request · '+new Date(state.last*1000).toLocaleString():'No successful requests since startup'
   $('#clients').innerHTML=state.clients.map(c=>`<div class="line"><span>${esc(c.name)} · ${c.read_only||state.read_only?'Read only':'Read and write'}</span><button type="button" data-revoke="${esc(c.name)}">Revoke</button></div>`).join('')
   if(data.action!=='status')hide()
   if(state.token){
    $('#token').textContent=state.token
    $('#issued').hidden=false
    $('#addClient').reset()
   }
   if(data.action!=='status')notice.textContent='Access updated. Reconnect clients to refresh available tools.'
  }catch(e){
   if(previous)[mode.checked,required.checked]=previous
   notice.textContent=e.message
  }finally{panel.disabled=!previous;check.disabled=false}
 }
 $('#checkAccess').onclick=()=>manage({action:'status'})
 mode.onchange=required.onchange=()=>manage({action:'mode',read_only:mode.checked,require_token:required.checked})
 $('#addClient').onsubmit=e=>{
  e.preventDefault()
  const fd=new FormData(e.currentTarget)
  manage({action:'create',name:fd.get('client'),read_only:fd.has('limited')})
 }
 $('#clients').onclick=e=>{
  const name=e.target.dataset.revoke
  if(name&&confirm('Revoke access for '+name+'?'))manage({action:'revoke',name})
 }
 await manage({action:'status'})
}
