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
   modules:new Set(modules.map(r=>r.name)).size,
   transferred:modules.reduce((n,r)=>n+r.transferSize,0)})
 }
 check()`})
 console.log(cold?'cold':'warm',result)
 if(result.hooks||result.rows!==10||result.modules!==12||(!cold&&result.transferred))throw Error('Production dashboard failed')
}
req(path,null,'DELETE')
