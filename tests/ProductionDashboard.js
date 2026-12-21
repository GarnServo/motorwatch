// WebDriver smoke test for the shipped assets. No fixture globals or API mocks.
req(path+'/timeouts',{pageLoad:20000,script:15000})
for(const cold of [true,false,true,false]){
 if(cold)req(path+'/goog/cdp/execute',{cmd:'Network.clearBrowserCache',params:{}})
 req(path+'/url',{url:'http://127.0.0.1:5000/'})
 const result=req(path+'/execute/async',{args:[],script:`
 const done=arguments[0]
 const check=()=>{
  const rows=document.querySelectorAll('tbody tr[data-id]')
  if(!rows.length)return setTimeout(check,25)
  const modules=performance.getEntriesByType('resource').filter(r=>r.name.endsWith('.js'))
  done({rows:rows.length,ready:Math.round(performance.now()),
   hooks:'listingState' in window||'results' in window&&typeof window.results==='function'||'listingTotal' in window,
   optional:modules.some(r=>/\\/(ai|gallery)\\.js$/.test(r.name)),
   complete:[...document.querySelectorAll('link[rel=modulepreload],script[type=module][src]')].every(el=>modules.some(r=>r.name===(el.href||el.src))),
   modules:new Set(modules.map(r=>r.name)).size,
   transferred:modules.reduce((n,r)=>n+r.transferSize,0)})
 }
 check()`})
 console.log(cold?'cold':'warm',result)
 if(result.hooks||result.rows!==10||!result.complete||result.optional||result.modules<1||(!cold&&result.transferred))throw Error('Production dashboard failed')
}
// The isolated container has no external network. The viewer must still mount
// on demand with a real listing, even when the photo cannot be downloaded.
const first=req(path+'/execute/sync',{args:[],script:"return document.querySelector('tbody tr').dataset.id"})
if(!/^\d+$/.test(first))throw Error('Unexpected fixture ID')
run('docker',['exec','mw-active-stress3','sql',"UPDATE listings SET photo='123.jpg' WHERE listing_id='"+first+"'"])
const gallery=req(path+'/execute/async',{args:[],script:`
 const done=arguments[0]
 document.querySelector('tbody .title').click()
 const check=()=>{
  if(!document.querySelector('dialog[open] .gallery .frame'))return setTimeout(check,25)
  done(performance.getEntriesByType('resource').filter(r=>r.name.endsWith('/ui/gallery.js')).length)
 }
 check()`})
if(gallery!==1)throw Error('Gallery module requests: '+gallery)
console.log('On-demand gallery passed')
req(path,null,'DELETE')
