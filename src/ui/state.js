function preference(key){
 try{return JSON.parse(localStorage.getItem(key))}
 catch{return null}
}

const storedIds=preference('motorwatch.saved')
const saved=new Set(Array.isArray(storedIds)?storedIds.filter(id=>typeof id==='string'):[])
const pageSizes=[10,20,50,100]
const storedSize=preference('rowCount')
const storedType=preference('motorwatch.vehicleType')

const appState={
 channels: undefined,
 checks: [],
 checking: undefined,
 follow: undefined,
 detailToken: 0,
 // False while no updates arrive from the server.
 online: true,
 runs: [],
 config: undefined,
 view: undefined,
 busy: false,
 loading: undefined,
 settingsRevision: undefined,
 displayedSearch: undefined,
 inventory: undefined
}

const defaults={
 section: 'all',
 tab: 'Active',
 q: '',
 sort: 'delta',
 dir: 1,
 page: 0,
 low: '',
 high: '',
 vehicleType: '',
 includeOutside: false,
 selectedLocation: '',
 selectedModel: '',
 watch: ''
}
const listingState={
 filterChoices: undefined,
 modelNames: new Map(),
 request: undefined,
 listingTotal: 0,
 rows: [],
 searchFrame: undefined,
 ...defaults,
 specFilter: {},
 bikeFilters: {},
 size: pageSizes.includes(storedSize)?storedSize:10
}

const alertState={
 reviewStart: 0,
 reviewReady: false,
 previewGeneration: 0,
 badges: undefined,
 deals: {total:0,waiting:0,items:[],channels:[],watches:{}}
}

// The address holds everything that decides which vehicles are shown, so a
// view can be reloaded, bookmarked or reached with the Back button.
const names={q:'q',selectedModel:'model',selectedLocation:'location',low:'from',high:'to',watch:'watch'}
const bikeKeys={style:String,lams:String,engine_size_min:Number,engine_size_max:Number,engine_hours_min:Number,engine_hours_max:Number}
const sorts=['delta','year','price','kilometres','date_scraped']
const statuses={expired:'Expired',all:'All'}

export function readAddress(search){
 const params=new URLSearchParams(search)
 const next={...defaults,specFilter:{},bikeFilters:{}}
 for(const [key,name] of Object.entries(names))next[key]=params.get(name)||''
 for(const key of ['low','high'])next[key]=+next[key]||''
 if(['deals','saved'].includes(params.get('tab')))next.section=params.get('tab')
 next.tab=statuses[params.get('status')]||'Active'
 if(['car','motorcycle'].includes(params.get('type')))next.vehicleType=params.get('type')
 const [sort,dir]=(params.get('sort')||'').split('.')
 if(sorts.includes(sort)){next.sort=sort;next.dir=dir==='down'?-1:1}
 next.page=Math.max(0,Math.trunc(+params.get('page')||1)-1)
 next.includeOutside=params.has('outside')
 for(const [key,value] of params){
  if(key.startsWith('spec.')&&value)next.specFilter[key.slice(5)]=value
 }
 for(const [key,type] of Object.entries(bikeKeys)){
  const value=type(params.get(key)??'')
  if(params.get(key)&&!Number.isNaN(value))next.bikeFilters[key]=value
 }
 Object.assign(listingState,next)
}
export function address(patch={}){
 const s={...listingState,...patch},params=new URLSearchParams()
 const set=(key,value)=>{if(value!==''&&value!=null&&value!==false)params.set(key,value)}
 if(s.section!=='all')set('tab',s.section)
 if(s.section!=='deals'){
  set('type',s.vehicleType)
  for(const [key,name] of Object.entries(names))set(name,s[key])
  if(s.section!=='saved')set('status',s.tab==='Active'?'':s.tab.toLowerCase())
  for(const [key,value] of Object.entries(s.specFilter))set('spec.'+key,value)
  for(const [key,value] of Object.entries(s.bikeFilters))set(key,value)
  if(s.includeOutside)set('outside','1')
  if(s.sort!==defaults.sort||s.dir!==defaults.dir)set('sort',s.sort+(s.dir<0?'.down':'.up'))
 }
 if(s.page)set('page',s.page+1)
 return '/'+(params.size?'?'+params:'')
}
if(location.pathname==='/'){
 readAddress(location.search)
 if(!location.search&&['car','motorcycle'].includes(storedType))listingState.vehicleType=storedType
}

// Changing the address here must not count as a visit to another page.
let writing=false
export const isWriting=()=>writing
export function writeAddress(url,push=false,state=null){
 if(url===location.pathname+location.search)return
 writing=true
 try{history[push?'pushState':'replaceState'](state,'',url)}finally{writing=false}
}

// Store the last requested controls independently of the last successful response.
const quiet=new Set(['q','sort','dir','size'])
export function changeQuery(patch){
 if('vehicleType' in patch&&patch.vehicleType!==listingState.vehicleType){
  try{localStorage.setItem('motorwatch.vehicleType',JSON.stringify(patch.vehicleType))}catch{}
 }
 Object.assign(listingState,{page:0},patch)
 if(location.pathname==='/')writeAddress(address(),!Object.keys(patch).every(key=>quiet.has(key)))
}
export function clearFilters(showAll=false){
 changeQuery({
  specFilter:{},bikeFilters:{},includeOutside:showAll,selectedLocation:'',selectedModel:'',low:'',high:'',watch:'',
  ...(showAll?{q:'',tab:'All',vehicleType:''}:{})
 })
}
export function cancelBrowse(){
 cancelAnimationFrame(listingState.searchFrame)
 listingState.request?.abort()
}
export function browseQuery(known){
 const {q,selectedLocation,selectedModel,low,high,watch,section,tab,sort,dir,page,size}=listingState
 return {known,scope:scope(),saved:[...saved],q:q.trim().toLowerCase(),
  location:selectedLocation,model:selectedModel,low:+low,high:+high,watch,tab:section==='saved'?'Saved':tab,sort,dir,page,size}
}
const scope=()=>({specs:listingState.specFilter,outside:listingState.includeOutside,vehicle_type:listingState.vehicleType||undefined,...listingState.bikeFilters})

export { alertState, appState, listingState, pageSizes, saved, scope }
