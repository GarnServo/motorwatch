function preference(key){
 try{return JSON.parse(localStorage.getItem(key))}
 catch{return null}
}

const storedIds=preference('motorwatch.saved')
const saved=new Set(Array.isArray(storedIds)?storedIds.filter(id=>typeof id==='string'):[])
const pageSizes=[10,20,50,100]
const storedSize=preference('rowCount')
const storedType=preference('motorwatch.vehicleType')

// Store the last requested controls independently of the last successful response.
export function changeQuery(patch){
 if('vehicleType' in patch&&patch.vehicleType!==listingState.vehicleType){
  try{localStorage.setItem('motorwatch.vehicleType',JSON.stringify(patch.vehicleType))}catch{}
 }
 Object.assign(listingState,{page:0},patch)
}
export function clearFilters(showAll=false){
 changeQuery({
  specFilter:{},bikeFilters:{},includeOutside:showAll,vehicleType:'',selectedLocation:'',selectedModel:'',low:'',high:'',
  ...(showAll?{q:'',tab:'All'}:{})
 })
}
export function cancelBrowse(){
 cancelAnimationFrame(listingState.searchFrame)
 listingState.request?.abort()
}
export function browseQuery(known){
 const {q,selectedLocation,selectedModel,low,high,tab,sort,dir,page,size}=listingState
 return {known,scope:scope(),saved:[...saved],q:q.trim().toLowerCase(),
  location:selectedLocation,model:selectedModel,low:+low,high:+high,tab,sort,dir,page,size}
}
const scope=()=>({specs:listingState.specFilter,outside:listingState.includeOutside,vehicle_type:listingState.vehicleType||undefined,...listingState.bikeFilters})

const appState={
 channels: undefined,
 follow: undefined,
 detailToken: 0,
 runs: [],
 config: undefined,
 view: undefined,
 busy: false,
 loading: undefined,
 settingsRevision: undefined,
 timer: undefined,
 displayedSearch: undefined,
 inventory: undefined
}

const listingState={
 filterChoices: undefined,
 request: undefined,
 listingTotal: 0,
 searchFrame: undefined,
 tab: location.hash==='#saved'?'Saved':'Active',
 q: '',
 sort: 'delta',
 dir: 1,
 page: 0,
 low: '',
 high: '',
 specFilter: {},
 vehicleType: ['car','motorcycle'].includes(storedType)?storedType:'',
 bikeFilters: {},
 includeOutside: false,
 selectedLocation: '',
 selectedModel: '',
 size: pageSizes.includes(storedSize)?storedSize:10
}

const alertState={
 reviewStart: 0,
 reviewReady: false,
 previewGeneration: 0,
 badges: undefined,
 deals: {total:0,items:[],channels:[]}
}

export { alertState, appState, listingState, pageSizes, saved, scope }
