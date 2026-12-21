import { alertState, appState, listingState } from './state.js'
import { $, btn, clock, content, dialog, empty, error, esc, field, money, num, submit } from './view.js'
import { channelNames, deliveryNames, loadDeals, review, reviewPager } from './alerts.js'
import { describe, loadOptions, readAttributes, vehicleFields } from './filters.js'
import { api } from './api.js'
import { openSheet } from './dialogs.js'

// Trade Me Motors region/district directory from https://api.trademe.co.nz/v1/tmareas.json.
// Property localities use different IDs. Preserve older IDs when editing a rule.
const regions=[
 [70,"New Zealand",[]],
 [50,"North Island",[]],
 [1,"Northland",[[4,"Dargaville"],[2,"Kaikohe"],[1,"Kaitaia"],[3,"Kawakawa"],[120,"Kerikeri"],[173,"Mangawhai"],[6,"Maungaturoto"],[121,"Paihia"],[5,"Whangarei"]]],
 [2,"Auckland",[[160,"Albany"],[13,"Auckland City"],[161,"Botany Downs"],[162,"Clevedon"],[18,"Franklin"],[8,"Great Barrier Island"],[9,"Helensville"],[163,"Henderson"],[10,"Hibiscus Coast"],[164,"Kumeu"],[165,"Mangere"],[15,"Manukau"],[166,"New Lynn"],[12,"North Shore"],[167,"Onehunga"],[17,"Papakura"],[168,"Pukekohe"],[169,"Remuera"],[14,"Waiheke Island"],[11,"Waitakere"],[170,"Waiuku"],[7,"Warkworth"],[142,"Wellsford"]]],
 [3,"Waikato",[[130,"Cambridge"],[19,"Coromandel"],[25,"Hamilton"],[23,"Huntly"],[26,"Matamata"],[24,"Morrinsville"],[172,"Ngaruawahia"],[176,"Ngatea"],[28,"Otorohanga"],[21,"Paeroa"],[140,"Raglan"],[31,"Taumarunui"],[38,"Taupo"],[27,"Te Awamutu"],[30,"Te Kuiti"],[20,"Thames"],[29,"Tokoroa/Putaruru"],[39,"Turangi"],[22,"Waihi"],[125,"Whangamata"],[155,"Whitianga"]]],
 [4,"Bay of Plenty",[[32,"Katikati"],[174,"Kawerau"],[139,"Mt. Maunganui"],[36,"Opotiki"],[171,"Papamoa"],[37,"Rotorua"],[33,"Tauranga"],[34,"Te Puke"],[141,"Waihi Beach"],[35,"Whakatane"]]],
 [5,"Gisborne",[[40,"Gisborne"],[41,"Ruatoria"]]],
 [6,"Hawke's Bay",[[44,"Hastings"],[43,"Napier"],[132,"Waipukurau"],[42,"Wairoa"]]],
 [7,"Taranaki",[[50,"Hawera"],[46,"Mokau"],[47,"New Plymouth"],[48,"Opunake"],[49,"Stratford"]]],
 [8,"Whanganui",[[51,"Ohakune"],[54,"Taihape"],[52,"Waiouru"],[53,"Whanganui"]]],
 [9,"Manawatu",[[56,"Bulls"],[45,"Dannevirke"],[138,"Feilding"],[58,"Levin"],[129,"Manawatu"],[55,"Marton"],[59,"Pahiatua"],[57,"Palmerston North"],[128,"Woodville"]]],
 [11,"Wairarapa",[[131,"Carterton"],[61,"Featherston"],[126,"Greytown"],[62,"Martinborough"],[60,"Masterton"]]],
 [12,"Wellington",[[63,"Kapiti"],[65,"Lower Hutt City"],[64,"Porirua"],[66,"Upper Hutt City"],[67,"Wellington City"]]],
 [60,"South Island",[]],
 [13,"Nelson Bays",[[70,"Golden Bay"],[71,"Motueka"],[73,"Murchison"],[72,"Nelson"]]],
 [14,"Marlborough",[[75,"Blenheim"],[76,"Marlborough Sounds"],[74,"Picton"]]],
 [15,"West Coast",[[78,"Greymouth"],[79,"Hokitika"],[77,"Westport"]]],
 [16,"Canterbury",[[87,"Akaroa"],[83,"Amberley"],[88,"Ashburton"],[178,"Belfast"],[81,"Cheviot"],[86,"Christchurch City"],[85,"Darfield"],[90,"Fairlie"],[179,"Ferrymead"],[89,"Geraldine"],[180,"Halswell"],[82,"Hanmer Springs"],[143,"Kaiapoi"],[80,"Kaikoura"],[181,"Lyttelton"],[91,"Mt Cook"],[84,"Rangiora"],[177,"Rolleston"],[182,"Selwyn"]]],
 [17,"Timaru - Oamaru",[[95,"Kurow"],[96,"Oamaru"],[93,"Timaru"],[92,"Twizel"],[94,"Waimate"]]],
 [18,"Otago",[[100,"Alexandra"],[106,"Balclutha"],[98,"Cromwell"],[104,"Dunedin"],[105,"Lawrence"],[107,"Milton"],[102,"Palmerston"],[99,"Queenstown"],[101,"Ranfurly"],[103,"Roxburgh"],[175,"Tapanui"],[97,"Wanaka"]]],
 [19,"Southland",[[127,"Bluff"],[115,"Edendale"],[111,"Gore"],[113,"Invercargill"],[110,"Lumsden"],[109,"Otautau"],[114,"Riverton"],[117,"Stewart Island"],[108,"Te Anau"],[116,"Tokanui"],[112,"Winton"]]],
 [21,"International",[[148,"Canada"],[146,"China"],[152,"France"],[153,"Germany"],[145,"Hong Kong"],[151,"India"],[156,"Ireland"],[158,"Israel"],[147,"Japan"],[157,"Lithuania"],[123,"Overseas -- Other"],[159,"Poland"],[154,"Singapore"],[183,"Spain"],[150,"Taiwan"],[144,"United Kingdom"],[124,"United States"],[149,"Vietnam"]]]
]
function locationSelect(label,key,current,choices,any){
 const known=choices.some(([id])=>id===Number(current))
 const entries=current&&!known?[...choices,[current,'Saved ID '+current]]:choices
 return `<label>${label}<select name="${key}" ${entries.length?'':'disabled'}>
  <option value="">${any}</option>${entries.map(([id,name])=>`<option value="${esc(id)}" ${id===Number(current)?'selected':''}>${esc(name)}</option>`).join('')}
 </select></label>`
}
function districtSelect(region,district){
 const choices=regions.find(([id])=>id===Number(region))?.[2]||[]
 return locationSelect('District','district_id',district,choices,region?'All districts':'Choose a region first')
}

const examples={
 car:{mazda:['mx-5','axela'],toyota:['corolla','prius'],honda:['civic','fit'],bmw:['i8'],ford:['ranger']},
 motorcycle:{yamaha:['YZF R3','MT-07'],honda:['CBR500R'],kawasaki:['Ninja 400'],suzuki:['SV650'],triumph:['Street Triple']}
}
function suggestVehicles(form){
 for(const make of form.querySelectorAll('input[name=make]')){
  const group=make.closest('fieldset'),kind=group.dataset.vehicle,defaults=examples[kind]
  const inventory=listingState.filterChoices.makes?.[kind]||{}
  const model=group.querySelector('[name=model]')
  for(const input of [make,model]){
   const list=document.createElement('datalist')
   list.id=kind+'-'+input.name+'-choices'
   input.setAttribute('list',list.id)
   input.after(list)
  }
  const names=new Set([...Object.keys(defaults),...Object.keys(inventory)])
  make.list.replaceChildren(...[...names].sort().map(v=>new Option(v,v)))
  let previousBrand,previousPrefix
  function refresh(){
   const brand=make.value.trim().toLowerCase()
   const prefix=kind==='car'?model.value.slice(0,model.value.lastIndexOf(',')+1):''
   if(brand===previousBrand&&prefix===previousPrefix)return
   previousBrand=brand
   previousPrefix=prefix
   const models=new Set([...(Object.hasOwn(inventory,brand)?inventory[brand]:[]),...(Object.hasOwn(defaults,brand)?defaults[brand]:[])])
   model.list.replaceChildren(...[...models].sort().map(name=>{
    const value=prefix?prefix+' '+name:name
    return new Option(value,value)
   }))
  }
  make.addEventListener('input',refresh)
  if(kind==='car')model.addEventListener('input',refresh)
  refresh()
 }
}
function previewSearch(form,draft){
 const panel=form.querySelector('#search-preview'),out=panel.querySelector('div')
 let timer,request
 function update(){
  clearTimeout(timer)
  request?.abort()
  if(!panel.open)return
  out.textContent='Preparing search links…'
  const controller=request=new AbortController()
  timer=setTimeout(async()=>{
   try{
    const {urls}=await api('search-preview',draft(new FormData(form)),controller.signal)
    if(controller.signal.aborted)return
    out.replaceChildren(...urls.map(url=>{
     const link=document.createElement('a')
     link.href=url
     link.textContent=url
     link.target='_blank'
     link.rel='noopener noreferrer'
     return link
    }))
   }catch(e){
    if(!controller.signal.aborted)out.textContent=e.message
   }
  },250)
 }
 panel.ontoggle=update
 form.addEventListener('input',update)
 form.addEventListener('change',update)
}


const styles={
 'classic-vintage':'Classic & vintage',cruiser:'Cruiser','dirt-bikes':'Dirt bikes',
 'dual-purpose':'Dual purpose','pocket-pit-bikes':'Pocket & pit bikes','quads-atvs':'Quads & ATVs',
 scooters:'Scooters',sports:'Sports',tourers:'Tourers',other:'Other'
}
const fuels={petrol:'Petrol',diesel:'Diesel',electric:'Electric'}
const example=(label,key,value,hint,type='number',attr='')=>
 field(label,key,value,type,`placeholder="e.g. ${hint}" ${attr}`)
function dropdown(label,key,current,choices,any='Any'){
 const entries=Object.entries(choices)
 if(current&&!Object.hasOwn(choices,current))entries.push([current,current])
 return `<label>${label}<select name="${key}"><option value="">${any}</option>${entries.map(([v,name])=>
  `<option value="${esc(v)}" ${String(current)===v?'selected':''}>${esc(name)}</option>`).join('')}</select></label>`
}
function tradeMeOptions(vehicle,o){
 const flag=(label,key)=>`<label class="search-check"><input type="checkbox" name="opt-${key}" value="true" ${o[key]?'checked':''}>${label}</label>`
 const multiple=(label,key,choices)=>`<fieldset class="search-choices wide"><legend>${label}</legend>
  ${Object.entries(choices).map(([value,name])=>`<label class="search-check"><input type="checkbox" name="opt-${key}" value="${value}" ${o[key]?.includes(value)?'checked':''}>${name}</label>`).join('')}</fieldset>`
 const range=(label,key,min,max)=>example('Minimum '+label,'opt-'+key+'_min',o[key+'_min'],min)+example('Maximum '+label,'opt-'+key+'_max',o[key+'_max'],max)
 if(vehicle==='motorcycle')return range('engine hours','engine_hours',10,500)+dropdown('Fuel type','opt-fuel_type',o.fuel_type?.[0],fuels)
 const active=Object.entries(o).some(([key,v])=>!['keywords','odometer_min','special_offer'].includes(key)&&(Array.isArray(v)?v.length:v!=null&&v!==false))
 return `<details class="wide preferences" ${active?'open':''}><summary>More car filters</summary><div class="grid spec-form">
  ${dropdown('Transmission','opt-transmission',o.transmission,{'1':'Manual','2|3':'Automatic'})}
  ${dropdown('Import history','opt-import_history',o.import_history,{nznew:'NZ New',imported:'Imported'})}
  ${range('seats','seats',4,7)}${range('doors','doors',2,5)}
  ${dropdown('Safety rating','opt-safety_rating',o.safety_rating,{2:'1 star or above',4:'2 stars or above',6:'3 stars or above',8:'4 stars or above',10:'5 stars'})}
  ${flag('4WD only','four_wheel_drive')}${flag('Background check','background_check')}
  ${multiple('Condition','vehicle_condition',{brandnew:'Brand new',used:'Used',classic:'Classic',exdemo:'Ex-demo',certifiedpreowned:'Certified pre-owned'})}
  ${multiple('Availability for brand new cars','vehicle_availability',{instock:'In stock',intransit:'In transit',availabletoorder:'Available to order'})}
  ${multiple('Body style','body_style',{convertible:'Convertible',coupe:'Coupe',hatchback:'Hatchback',sedan:'Sedan',stationwagon:'Station wagon',suv:'RV/SUV',ute:'Ute',van:'Van',other:'Other'})}
  ${multiple('Fuel type','fuel_type',{...fuels,hybrid:'Hybrid','plug-in hybrid':'Plug-in hybrid',lpg:'LPG',alternative:'Alternative'})}
  ${multiple('Colour','colour',Object.fromEntries('White Silver Black Grey Blue Red Green Orange Brown Gold Yellow Purple Beige Pink Other'.split(' ').map(c=>[c.toLowerCase(),c])))}
 </div></details>`
}
// Name problems come back before anything is saved. When Trade Me cannot be
// reached or a job is using the browser, the search is saved unchecked.
async function checkNames(draft){
 const result=await api('search-check',draft).catch(()=>null)
 if(result?.problems?.length)throw Error(result.problems.join(' '))
}
const cadences=[[0,'Manual only'],[1440,'Daily'],[15,'Every 15 minutes'],[30,'Every 30 minutes'],[60,'Hourly'],...[2,4,6,12].map(h=>[h*60,'Every '+h+' hours'])]
function cadence(row){
 if(!row.interval)return (row.resume_interval?'Paused':'Manual only, never runs by itself')+' · <a class="link" href="#settings">Set a schedule</a>'
 return row.interval===1440?'Daily at '+clock(row):cadences.find(([n])=>n===row.interval)?.[1]||''
}
function readOptions(fd){
 const options={}
 for(const [name,raw] of fd){
  if(!name.startsWith('opt-')||!raw.trim())continue
  const key=name.slice(4)
  if(['vehicle_condition','vehicle_availability','body_style','fuel_type','colour'].includes(key)){
   (options[key]??=[]).push(raw)
  }else if(['background_check','four_wheel_drive','special_offer'].includes(key))options[key]=true
  else if(['keywords','import_history','transmission'].includes(key))options[key]=raw.trim()
  else options[key]=Number(raw)
 }
 return options
}
function vehicleSummary(f){
 const bike=f.vehicle_type==='motorcycle'
 return [bike?'Motorcycle':'Car',styles[f.category]||f.category,f.make,f.model,f.options?.keywords,
  f.engine_size_min&&'From '+f.engine_size_min+' cc',f.engine_size_max&&'Up to '+f.engine_size_max+' cc',
  f.lams_approved&&'LAMS approved',f.year_min&&f.year_min+'+',f.year_max&&'Through '+f.year_max].filter(Boolean).join(' · ')
}

export function createSettings({refresh,render}){
 function rules(){
  const alerts=appState.view==='alerts'
  const items=alerts?appState.config.alerts:appState.config.searches.filter_sets
  content.innerHTML=(alerts?`<div class="panel"><div class="block"><h2>Ready to send · ${alertState.deals.total}</h2><p>Choose all matching listings or only deals below the median for similar vehicles.</p>${deliveryNames().length?'<p>Up to 500 vehicles per digest · '+deliveryNames().join(', ')+'</p>':'<p><a class="btn" href="#channels">Set up notifications</a></p>'}</div>${alertState.reviewReady?(alertState.deals.items.map(review).join('')||empty('No pending deals for the enabled channels.'))+(alertState.deals.total>50?reviewPager():''):'<p class="empty" role="status">Loading deals…</p>'}</div>`:'')+
  `<div class="panel"><div class="block line"><h2>${alerts?'Alert rules':'Vehicle searches'}</h2>${alerts?'':btn('pages',appState.config.searches.max_pages+' pages per search','settings')}</div>
  ${items.map((f,i)=>`<div class="line block"><div><h3>${esc(f.name)}</h3><p>${esc([vehicleSummary(f),describe(f.attributes),f.max_price&&'Up to '+money(f.max_price),f.max_kms&&num(f.max_kms)+' km max',alerts&&f.all_matches&&'All matches',alerts&&'Last '+(f.days_back??3)+' days'].filter(Boolean).join(' · ')||'All vehicles')}</p><small>${cadence(scheduleRow(alerts?'mailer':'scraper',f.name))}</small></div>${btn('edit:'+i,'Edit<span class="sr"> '+esc(f.name)+'</span>')}</div>`).join('')||empty('Create your first rule to get started.')}</div>`
 }
 async function update(key,value,previous){
  appState.config=await api('settings',{key,value,previous})
  if(key==='searches'){listingState.includeOutside=false;appState.loading?.abort();appState.loading=null;await refresh();return}
  const next=await loadDeals()
  if(!next)return
  await render()
 }
 async function edit(index){
  const token=++appState.detailToken
  if(!await loadOptions().catch(error)||token!==appState.detailToken)return
  const alerts=appState.view==='alerts',key=appState.view,prev=appState.config[key]
  const items=alerts?prev:prev.filter_sets,adding=index==='new'
  const f=adding?{}:items[index]
  const save=next=>update(key,alerts?next:{...prev,filter_sets:next},prev)

  const bike=f.vehicle_type==='motorcycle'
  const o=f.options||{}
  openSheet((adding?'New ':'Edit ')+(alerts?'alert rule':'search'),`<div class="grid">
  <div class="wide vehicle-switch" role="radiogroup" aria-label="Vehicle type">
   <label><input class="sr" type="radio" name="vehicle_type" value="car" ${bike?'':'checked'}>Car</label>
   <label><input class="sr" type="radio" name="vehicle_type" value="motorcycle" ${bike?'checked':''}>Motorcycle</label>
  </div>
  ${example('Name','name',f.name,bike?'Weekend rides':'Weekend cars','text','required maxlength="80"')}
  <label>Listing type<select name="classifieds"><option value="">Any</option><option value="true" ${f.classifieds===true?'selected':''}>Classified</option><option value="false" ${f.classifieds===false?'selected':''}>Auction</option></select></label>
  <fieldset class="vehicle-fields" data-vehicle="car" ${bike?'disabled':''}>
  ${example('Make','make',bike?'':f.make,'mazda','text')}${example('Models, comma separated','model',bike?'':f.model,'mx-5, axela','text')}
  ${alerts?'':example('Search keywords','opt-keywords',o.keywords,'leather seats','text')}
  </fieldset>
  <fieldset class="vehicle-fields" data-vehicle="motorcycle" ${bike?'':'disabled'}>
  ${alerts?'':dropdown('Motorcycle style','category',f.category,styles,'Any style')}
  ${example('Make','make',bike?f.make:'','yamaha','text')}
  ${example(alerts?'Exact model':'Search keywords','model',bike?f.model:'',alerts?'YZF R3':'R3','text')}
  ${alerts?'':dropdown('LAMS approval','lams_approved',f.lams_approved||null,{true:'Approved only'})}
  </fieldset>
  ${example('Minimum price','min_price',f.min_price,500)}${example('Maximum price','max_price',f.max_price,20000)}
  ${alerts?'':`<small class="wide" id="ceiling-note" ${f.max_price?'':'hidden'}>Medians will only include vehicles up to this price, so good deals can look expensive. To compare with the whole market, leave this blank and set your budget on an alert rule.</small>`}
  ${example('Earliest year','year_min',f.year_min,1999)}${example('Latest year','year_max',f.year_max,2026)}
  ${example('Minimum engine size (cc)','engine_size_min',f.engine_size_min,bike?50:1500)}
  ${example('Maximum engine size (cc)','engine_size_max',f.engine_size_max,bike?750:2500)}
  ${alerts?'':example('Minimum km','opt-odometer_min',o.odometer_min,1000)}${example('Maximum km','max_kms',f.max_kms,80000)}
  ${locationSelect('Region','region_id',f.region_id,regions,'All regions')}
  ${alerts?'':districtSelect(f.region_id,f.district_id)+`
  <label class="search-check wide"><input type="checkbox" name="opt-special_offer" value="true" ${o.special_offer?'checked':''}>Special offers only</label>
  <fieldset class="vehicle-fields" data-vehicle="motorcycle" ${bike?'':'disabled'}>${tradeMeOptions('motorcycle',bike?o:{})}</fieldset>
  <fieldset class="vehicle-fields" data-vehicle="car" ${bike?'disabled':''}>${tradeMeOptions('car',bike?{}:o)}</fieldset>`}
  ${alerts?'<label class="wide"><input type="checkbox" name="all_matches" value="1" '+(f.all_matches?'checked':'')+'> All matching listings (ignore comparison and discount limits)</label>':''}
  ${alerts?field('Lookback in days','days_back',f.days_back??3)+'<fieldset class="vehicle-fields" id="comparisons" '+(f.all_matches?'disabled':'')+'>'+field('Year difference ±','year_window',f.year_window??2)+example('Mileage difference ± km','km_window',f.km_window,10000)+field('Minimum discount %','min_discount',f.min_discount??0,'number','max="100" step="0.1"')+field('Minimum comparisons','min_comps',f.min_comps??2,'number','required')+'</fieldset>' :''}
  <fieldset class="vehicle-fields" data-vehicle="car" ${bike?'disabled':''}>
  <details class="wide preferences" ${Object.keys(f.attributes||{}).length?'open':''}><summary>Vehicle specifications</summary>
  <p>${alerts?'Only vehicles meeting these specifications qualify, both as deals and as price comparisons.':'Apply after fetching details. Unmatched vehicles stay in history and outside the default market.'} Each selected field must match. Use exact values and enter engine size in cc.</p>
  <div class="grid spec-form">${vehicleFields(f.attributes)}</div></details>
  </fieldset>
  ${alerts?'':'<details class="wide preferences" id="search-preview"><summary>Preview Trade Me search</summary><p>Open the first page for each model. Vehicle specifications apply after scraping.</p><div aria-live="polite"></div></details>'}
  <small class="wide">Choose a suggestion or enter a custom value. Leave optional fields blank for any value.${adding?alerts?' New rules send at 6 pm each day to every enabled channel. Change this in Schedule.':' New searches run at 6 pm each day. Change this in Schedule.':''}</small></div>`,
  (adding?'':btn('delete','Delete','','danger'))+btn('close','Cancel')+submit('Save changes'),async fd=>{
  const draft=readDraft(fd)
  if(alerts&&!draft.all_matches&&draft.min_comps<2)throw Error('Choose at least two comparisons.')
  const named=v=>JSON.stringify([v.vehicle_type||'car',v.category||null,v.make||null,v.model||null])
  if(!alerts&&named(draft)!==named(f)){
   const button=form.querySelector('.bar .primary'),label=button.textContent
   button.disabled=true
   button.textContent='Checking Trade Me…'
   try{await checkNames(draft)}finally{button.disabled=false;button.textContent=label}
   if(!dialog.open||!form.isConnected)return
  }
  await save(adding?[...items,draft]:items.with(index,draft))
  })
  function readDraft(fd){
  const draft={...f,attributes:readAttributes(fd),vehicle_type:fd.get('vehicle_type')}
  if(!fd.has('district_id'))delete draft.district_id
  if(!alerts)draft.options=readOptions(fd)
  if(draft.vehicle_type==='car')for(const key of ['category','lams_approved'])delete draft[key]
  for(const [k,v] of fd){
  if(k.startsWith('spec-')||k.startsWith('opt-')||k==='vehicle_type')continue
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
  return draft
  }
  const form=$('dialog form')
  suggestVehicles(form)
  if(!alerts){
   form.elements.region_id.onchange=e=>{
    form.elements.district_id.closest('label').outerHTML=districtSelect(e.target.value)
   }
   form.elements.max_price.addEventListener('input',e=>{$('#ceiling-note').hidden=!e.target.value})
   previewSearch(form,readDraft)
  }
  if(alerts)dialog.querySelector('[name=all_matches]').onchange=e=>$('#comparisons').disabled=e.target.checked
  $('.vehicle-switch').onchange=e=>{
   for(const group of dialog.querySelectorAll('[data-vehicle]'))group.disabled=group.dataset.vehicle!==e.target.value
   const motorcycle=e.target.value==='motorcycle'
   for(const [key,hint] of Object.entries(motorcycle?{name:'Weekend rides',engine_size_min:50,engine_size_max:750}:{name:'Weekend cars',engine_size_min:1500,engine_size_max:2500})){
    dialog.querySelector('[name="'+key+'"]').placeholder='e.g. '+hint
   }
  }
  const availability=()=>{
   const enabled=dialog.querySelector('[name="opt-vehicle_condition"][value="brandnew"]')?.checked
   for(const input of dialog.querySelectorAll('[name="opt-vehicle_availability"]'))input.disabled=!enabled
  }
  dialog.querySelector('[name="opt-vehicle_condition"][value="brandnew"]')?.addEventListener('change',availability)
  availability()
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
  function section(job,title,hint,items){
  return `<section class="panel"><div class="block"><h2>${title}</h2><p>${hint}</p></div>${items.map(f=>{
  const r=scheduleRow(job,f.name),i=rows.length
  rows.push({job,r})
  return `<div class="block timing" role="group" aria-labelledby="rule${i}">
  <div class="timing-name"><h3 id="rule${i}">${esc(f.name)}</h3><small>${esc([vehicleSummary(f),describe(f.attributes),f.max_price&&'Up to '+money(f.max_price)].filter(Boolean).join(' · ')||'All vehicles')}</small></div>
  <div class="cadence"><label><span class="sr">Frequency for ${esc(f.name)}</span><select name="freq${i}">${cadences.map(([n,label])=>`<option value="${n}" ${r.interval===n?'selected':''}>${!n&&r.resume_interval?'Paused':label}</option>`).join('')}</select></label>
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
  const interval=+fd.get('freq'+i)
  value[job].rows.push({name:r.name,hour,minute,interval,...(!interval&&r.resume_interval?{resume_interval:r.resume_interval}:{}),...(job==='mailer'?{channels:fd.getAll('via'+i)}:{})})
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
  content.innerHTML='<div class="panel">'+Object.entries(channelNames).map(([k,label])=>{
  const v=appState.channels[k]
  return `<div class="line block"><div><h2>${label} <span class="tag ${v.enabled?'good':''}">${v.enabled?'Enabled':v.configured?'Off':'Not set up'}</span></h2><p>${k==='email'?esc(v.email_to||'Send through your email provider'):k==='discord'?'Post to a Discord channel':'Deliver a JSON payload over HTTPS'}</p></div><div class="line">${v.configured?btn('test:'+k,'Send test'):''}${btn('channel:'+k,v.configured?'Edit':'Set up','',v.configured?'':'primary')}</div></div>`
  }).join('')+'</div><p>Passwords and webhook URLs are encrypted on the server. Tests use the saved connection, even if automatic delivery is off.</p>'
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
 return { channelEdit, channelPage, edit, rules, settings, update }
}
