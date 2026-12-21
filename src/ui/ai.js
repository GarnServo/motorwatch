import { appState } from './state.js'
import { api } from './api.js'
import { $, content, esc } from './view.js'

const endpoint=location.origin+'/mcp'
const access=data=>api('mcp-access',data)

export async function integration(){
 if($('#integration'))return
 content.innerHTML=`<div id="integration">
  <section class="panel block">
   <div class="line"><h2>Local AI access <span class="tag" id="ready"></span></h2>
    <label class="line"><input type="checkbox" role="switch" id="mcp"> Enable MCP</label></div>
   <p>Keep Motorwatch on localhost. Client tokens protect MCP only. The dashboard and settings API have no login. Turning access off leaves existing <a href="#settings">schedules</a> running.</p>
   <div class="line"><code id="endpoint">${esc(endpoint)}</code><button type="button" data-copy="endpoint">Copy URL</button></div>
   <div class="line"><small id="last">Checking access…</small><button type="button" id="checkAccess">Refresh status</button></div>
   <p role="status" id="aiFeedback"></p>
  </section>
  <section class="panel block">
   <h2>Permissions</h2>
   <fieldset id="policy" class="vehicle-fields" disabled>
    <label class="line"><input type="checkbox" id="readOnly" role="switch"> Read only for all clients</label>
    <p>Read listings, view settings and preview watches. With write access, clients can also run searches and schedule deliveries to <a href="#channels">enabled channels</a>.</p>
    <label class="line"><input type="checkbox" id="requireToken" role="switch"> Require a client token</label>
    <p>Creating a token requires one for every client. Revoke all tokens before switching back to anonymous access.</p>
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
  </section>
  <section class="panel block">
   <h2>Connect a client</h2>
   <p>Enable MCP and add the URL above as a Streamable HTTP server in a local client. If required, send the client token as a Bearer token. Review approvals before allowing changes.</p>
   <details><summary>Codex setup</summary><p>Add this block to your Codex config.toml. For token access, set MOTORWATCH_TOKEN in the client environment and uncomment the last line.</p>
    <pre>[mcp_servers.motorwatch]
url = "${esc(endpoint)}"
# bearer_token_env_var = "MOTORWATCH_TOKEN"</pre></details>
   <details><summary>Example prompts</summary>
    <p>Which manual Nissan 350Zs under $20,000 have you collected? Include listing links.</p>
    <p>Preview an hourly Discord watch for manual Holden Commodores under $5,000 with fewer than 250,000 km. Ask before saving.</p>
   </details>
  </section>
 </div>`
 const root=$('#integration')
 const enabled=$('#mcp'),mode=$('#readOnly'),required=$('#requireToken')
 const feedback=$('#aiFeedback'),notice=$('#policyFeedback')
 function refresh(){
  enabled.checked=!!appState.config.mcp
  $('#ready').textContent=enabled.checked?'Enabled':'Off'
  $('#ready').classList.toggle('good',enabled.checked)
 }
 refresh()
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
  const dest=button.dataset.copy==='token'?notice:feedback
  try{await navigator.clipboard.writeText($('#'+button.dataset.copy).textContent);dest.textContent='Copied.'}
  catch{dest.textContent='Select and copy the text manually.'}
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
