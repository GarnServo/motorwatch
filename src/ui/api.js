import { appState } from './state.js'

async function api(route,data,signal){
 const writing=data!==undefined
 const deadline=new AbortController()
 const options={signal:signal?AbortSignal.any([signal,deadline.signal]):deadline.signal}
 if(writing){
  if(route==='settings'||route==='channels')appState.settingsRevision=null
  options.method='POST'
  options.headers={'X-Local-Run':'1','Content-Type':'application/json'}
  if(route==='browse'&&signal)options.headers['X-Browse-Sequence']=clientId+':'+(++sequence)
  options.body=JSON.stringify(data)
 }
 // Release the deadline as soon as the response body has been consumed.
 const timeout=setTimeout(()=>deadline.abort(new DOMException('Request timed out','TimeoutError')),writing?30000:15000)
 try{
  const res=await fetch('/api/'+route,options)
  if(res.status===204&&route==='browse')throw new DOMException('Superseded','AbortError')
  const value=await res.json()
  if(!res.ok)throw Error(value.error)
  return value
 }catch(e){
  if(writing&&e.name==='TimeoutError')throw Error('Request timed out. It may have completed. Reload to check before retrying.')
  throw e
 }finally{clearTimeout(timeout)}
}

const clientId=crypto.randomUUID()
let sequence=0

export { api }
