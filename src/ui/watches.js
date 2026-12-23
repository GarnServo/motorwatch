import { alertState, appState, listingState } from './state.js'
import { $, ago, btn, clock, content, empty, error, esc, field, held, icon, modelLabel, money, num, submit } from './view.js'
import { channelNames } from './alerts.js'
import { conditionField, describe, loadOptions, readAttributes, vehicleFields } from './filters.js'
import { regions } from './places.js'
import { api } from './api.js'
import { openSheet } from './dialogs.js'

const examples={
 car:{mazda:['mx-5','axela'],toyota:['corolla','prius'],honda:['civic','fit'],bmw:['i8'],ford:['ranger']},
 motorcycle:{yamaha:['YZF R3','MT-07'],honda:['CBR500R'],kawasaki:['Ninja 400'],suzuki:['SV650'],triumph:['Street Triple']}
}
const styles={
 'classic-vintage':'Classic & vintage',cruiser:'Cruiser','dirt-bikes':'Dirt bikes',
 'dual-purpose':'Dual purpose','pocket-pit-bikes':'Pocket & pit bikes','quads-atvs':'Quads & ATVs',
 scooters:'Scooters',sports:'Sports',tourers:'Tourers',other:'Other'
}
const cadences=[[15,'Every 15 minutes'],[30,'Every 30 minutes'],[60,'Every hour'],...[2,4,6,12].map(h=>[h*60,'Every '+h+' hours']),[1440,'Once a day'],[0,'Only when I ask']]
const region=id=>regions.find(([n])=>n===Number(id))

// ---- Descriptions

// Makes and models are stored as Trade Me spells them in its addresses.
const titled=(...parts)=>modelLabel({marketKey:parts.filter(Boolean).join(' ').trim().toUpperCase()||' '}).trim()
function vehicleName({make,model}){
 const [first,...rest]=[].concat(model??[])
 return [titled(make?.replaceAll('-',' ').replace(/^cf moto$/,'cfmoto'),first),...rest.map(m=>titled(m))].filter(Boolean).join(', ')
}
const time12=w=>new Date(2000,0,1,w.hour??18,w.minute??0).toLocaleTimeString('en-NZ',{hour:'numeric',minute:'2-digit'})
const priceRange=({min_price:lo,max_price:hi})=>lo&&hi?money(lo)+' to '+money(hi):lo?'from '+money(lo):hi?'up to '+money(hi):''
function vehicleSummary({filter:f={},alert:a={}}){
 const between=(lo,hi,unit)=>lo&&hi?num(lo)+' to '+num(hi)+unit:lo?'from '+num(lo)+unit:hi?'up to '+num(hi)+unit:''
 const year=f.year_min&&f.year_max?f.year_min+' to '+f.year_max:f.year_min?f.year_min+' or newer':f.year_max?f.year_max+' or older':''
 return [f.vehicle_type==='motorcycle'?'Motorcycles':'Cars',styles[f.category]||f.category,vehicleName(f),
  (f.options?.vehicle_condition||[]).map(v=>conditionNames[v]||v).join(' or '),
  f.options?.keywords&&'“'+f.options.keywords+'”',year,between(f.options?.odometer_min,f.max_kms,' km'),
  between(f.engine_size_min,f.engine_size_max,' cc'),f.lams_approved&&'LAMS approved',region(f.region_id)?.[1],
  priceRange(f)||(a.mode&&a.mode!=='off'?priceRange(a):''),
  describe(f.attributes)].filter(Boolean).join(' · ')
}
function alertSummary({alert:a={}}){
 if(!a.mode||a.mode==='off')return 'Collects vehicles without alerts'
 const what=a.mode==='all'?'Every new listing':a.min_discount?'Good deals, '+a.min_discount+'% or more below their estimate':'Good deals'
 const where=(a.channels||[]).map(k=>channelNames[k]+(appState.channels[k]?.enabled?'':' (off)'))
 return what+' → '+(where.join(', ')||'shown under Deals')
}
function cadence(w){
 return w.interval===1440?'Every day at '+time12(w):cadences.find(([n])=>n===(w.interval||0))?.[1]||''
}
// Intervals count from midnight in Auckland, where Trade Me and the server are.
export function nextCheck(w,now=Temporal.Now.zonedDateTimeISO('Pacific/Auckland')){
 if(!w.interval||w.paused)return null
 const wall=now.hour*60+now.minute
 const target=w.interval===1440?(w.hour??18)*60+(w.minute??0):(Math.floor(wall/w.interval)+1)*w.interval
 const at=minutes=>now.toPlainDate().toZonedDateTime({timeZone:now.timeZoneId,plainTime:Temporal.PlainTime.from({hour:Math.floor(minutes/60),minute:minutes%60})})
 return target<=wall?at(target).add({days:1}):target>=1440?at(0).add({days:1}):at(target)
}
function timing(w){
 const next=nextCheck(w)
 if(!next)return w.paused?'Paused':''
 const today=Temporal.Now.plainDateISO('Pacific/Auckland').equals(next.toPlainDate())
 const time=next.toLocaleString('en-NZ',{hour:'numeric',minute:'2-digit'})
 return 'Next check '+(today?'today':'tomorrow')+' at '+time
}

// ---- The list

const fresh=new Map()
export function noteFound(name,count){fresh.set(name,count)}

function card(w){
 const check=appState.checks.find(c=>c.watch===w.id)
 const running=appState.busy&&appState.checking===w.id
 const found='/?watch='+encodeURIComponent(w.id)
 const deals=alertState.deals.watches?.[w.name]||0
 const count=check?`${check.vehicles?`<a class="link" href="${found}">`:''}<b>${num(check.vehicles)}</b> vehicle${check.vehicles===1?'':'s'}${check.vehicles?'</a>':''} found ${esc(ago(check.checked))}`:
  (fresh.has(w.name)?`<b>${num(fresh.get(w.name))}</b> on Trade Me`:'')+(running?' Checking now…':fresh.has(w.name)?'':'Not checked yet')
 return `<article class="panel watch${w.paused?' paused':''}" data-watch="${esc(w.id)}">
 <div class="line"><div><h2>${check?`<a href="${found}">${esc(w.name)}</a>`:esc(w.name)}</h2><p>${esc(vehicleSummary(w))}</p></div>
 ${w.paused?'<span class="tag">Paused</span>':''}</div>
 ${check?.problem?`<div class="problem"><p>${esc(check.problem)}.</p><a class="btn" href="/watches/${encodeURIComponent(w.id)}">Fix</a></div>`:''}
 <dl><div><dt>Last check</dt><dd>${count}</dd></div>
 <div><dt>Schedule</dt><dd>${esc(cadence(w))}${timing(w)?`<small>${esc(timing(w))}</small>`:''}</dd></div>
 <div><dt>Tells you about</dt><dd>${esc(alertSummary(w))}${deals?`<small><a class="link" href="/?tab=deals">${deals} matching now</a></small>`:''}</dd></div></dl>
 <div class="line actions"><a class="btn" href="/watches/${encodeURIComponent(w.id)}">Edit<span class="sr"> ${esc(w.name)}</span></a>
 ${btn('check:'+esc(w.id),'Check now<span class="sr"> '+esc(w.name)+'</span>')}
 ${w.interval?btn('pause:'+esc(w.id),(w.paused?'Resume':'Pause')+'<span class="sr"> '+esc(w.name)+'</span>'):''}</div></article>`
}
export function watchList(){
 const {watches}=appState.config
 const markup=watches.length?'<div class="watches">'+watches.map(card).join('')+'</div>'
  :'<div class="panel">'+empty('<h2>Nothing to watch yet</h2><p>Pick a make and model. Motorwatch checks Trade Me for you and tells you when a good one turns up.</p><a class="btn primary" href="/watches/new">Create your first watch</a>')+'</div>'
 // An unchanged list keeps its focus and hover state.
 if(content.watchMarkup===markup&&$('.watches'))return
 if(held()&&$('.watches')){held().then(()=>{if(appState.view==='watches')watchList()});return}
 const action=content.contains(document.activeElement)&&document.activeElement.dataset.act
 content.innerHTML=content.watchMarkup=markup
 if(action)content.querySelector('[data-act="'+CSS.escape(action)+'"]')?.focus({preventScroll:true})
}

// ---- One editor

// Read a pasted Trade Me address into the fields it corresponds to.
const pages=new URLPattern({hostname:'{*.}?trademe.co.nz',pathname:'/a/motors/:kind(cars|motorbikes)/*'})
const numeric={year_min:'year_min',year_max:'year_max',odometer_max:'max_kms',user_region:'region_id',user_district:'district_id',engine_size_min:'engine_size_min',engine_size_max:'engine_size_max'}
const lists=['vehicle_condition','vehicle_availability','body_style','fuel_type','colour']
const counts=['odometer_min','seats_min','seats_max','doors_min','doors_max','engine_hours_min','engine_hours_max','safety_rating']
export function readLink(text){
 let url
 try{url=new URL(text.trim())}catch{return null}
 const match=pages.exec(url.href)
 if(!match)return null
 let parts=match.pathname.groups[0].split('/').filter(Boolean)
 const end=parts.findIndex(p=>p==='search'||p==='listing')
 if(end>=0)parts=parts.slice(0,end)
 const filter={options:{}},alert={},q=url.searchParams
 if(match.pathname.groups.kind==='cars'){
  filter.vehicle_type='car'
  ;[filter.make,filter.model]=parts
  if(q.get('search_string'))filter.options.keywords=q.get('search_string')
 }else{
  filter.vehicle_type='motorcycle'
  if(parts[0]==='motorbikes')parts.shift()
  if(Object.hasOwn(styles,parts[0]))filter.category=parts.shift()
  filter.make=parts[0]||q.get('make')||undefined
  filter.model=q.get('search_string')||undefined
  if(q.get('lams_approved')==='true')filter.lams_approved=true
 }
 for(const [key,name] of Object.entries(numeric))if(+q.get(key))filter[name]=+q.get(key)
 for(const key of counts)if(+q.get(key))filter.options[key]=+q.get(key)
 for(const key of lists)if(q.has(key))filter.options[key]=q.getAll(key)
 for(const key of ['transmission','import_history'])if(q.get(key))filter.options[key]=q.get(key)
 for(const [key,name] of [['background_check','background_check'],['4wd','four_wheel_drive'],['special_offer','special_offer']])if(q.get(key)==='true')filter.options[name]=true
 for(const [key,name] of [['price_min','min_price'],['price_max','max_price']])if(+q.get(key))alert[name]=+q.get(key)
 return {filter,alert}
}

function locationSelect(label,key,current,choices,any){
 const known=choices.some(([id])=>id===Number(current))
 const entries=current&&!known?[...choices,[current,'Saved ID '+current]]:choices
 return `<label>${label}<select name="${key}" ${entries.length?'':'disabled'}>
  <option value="">${any}</option>${entries.map(([id,name])=>`<option value="${esc(id)}" ${id===Number(current)?'selected':''}>${esc(name)}</option>`).join('')}
 </select></label>`
}
const districtSelect=(id,district)=>locationSelect('District','district_id',district,region(id)?.[2]||[],id?'All districts':'Choose a region first')
const example=(label,key,value,hint,type='number',attr='')=>field(label,key,value,type,`placeholder="e.g. ${hint}" ${attr}`)
function dropdown(label,key,current,choices,any='Any'){
 const entries=Object.entries(choices)
 if(current!=null&&current!==''&&!Object.hasOwn(choices,current))entries.push([current,current])
 return `<label>${label}<select name="${key}"><option value="">${any}</option>${entries.map(([v,name])=>
  `<option value="${esc(v)}" ${String(current)===v?'selected':''}>${esc(name)}</option>`).join('')}</select></label>`
}
const flag=(label,key,on)=>`<label class="search-check"><input type="checkbox" name="${key}" value="true" ${on?'checked':''}>${label}</label>`
const multiple=(label,key,choices,current=[])=>`<fieldset class="search-choices wide"><legend>${label}</legend>
 ${Object.entries(choices).map(([value,name])=>`<label class="search-check"><input type="checkbox" name="${key}" value="${value}" ${current.includes(value)?'checked':''}>${name}</label>`).join('')}</fieldset>`

// Details that also exist as attributes are offered only once, as attributes.
// Those already set on Trade Me's side stay, and can be removed.
const elsewhere={transmission:'Transmission',import_history:'Import history',body_style:'Body style',fuel_type:'Fuel type',colour:'Colour',seats_min:'Seats from',seats_max:'Seats up to',doors_min:'Doors from',doors_max:'Doors up to'}
const conditionNames={brandnew:'Brand new',used:'Used',exdemo:'Ex-demo',certifiedpreowned:'Certified pre-owned',classic:'Classic'}
const optionNames={'1':'manual','2|3':'automatic',nznew:'NZ new',stationwagon:'station wagon',suv:'SUV',lpg:'LPG'}
const sameElsewhere=(key,bike)=>Object.hasOwn(elsewhere,key)&&!(bike&&key==='fuel_type')

// `known` holds the makes and details of stored vehicles from when the editor
// opened. A check that ends meanwhile clears the shared copy.
let draft,original,dirty=false,mounted,known
export const unsaved=()=>dirty&&!!$('#watch-form')
const blank=()=>({name:'',filter:{vehicle_type:listingState.vehicleType||'car'},interval:1440,hour:18,minute:0,
 alert:{mode:'deals',channels:Object.keys(channelNames).filter(k=>appState.channels[k]?.enabled)}})

export async function editor(id){
 if(mounted===id&&$('#watch-form')){routes();return}
 const w=id==='new'?null:appState.config.watches.find(w=>w.id===id)
 if(id!=='new'&&!w){
  content.innerHTML='<div class="panel">'+empty('<h2>This watch no longer exists</h2><a class="btn" href="/watches">All watches</a>')+'</div>'
  return
 }
 content.innerHTML='<p class="empty" role="status">Loading…</p>'
 mounted=id
 const options=await loadOptions().catch(e=>{error(e)})
 if(!options||mounted!==id||location.pathname!=='/watches/'+encodeURIComponent(id))return
 known=options
 asked=null
 original=w
 draft=w?structuredClone(w):blank()
 dirty=false
 mount()
}
export function closeEditor(){mounted=null;dirty=false}

function moreFilters(f,bike){
 const o=f.options||{}
 const kept=Object.entries(o).filter(([key,v])=>sameElsewhere(key,bike)&&(!Array.isArray(v)||v.length))
 return `${kept.length?`<div class="wide kept"><small>Also filtered by Trade Me</small>${kept.map(([key,v])=>`<button type="button" class="chip" data-forget="${key}">${esc(elsewhere[key])}: ${esc([].concat(v).map(x=>optionNames[x]||x).join(', '))}${icon('close')}</button>`).join('')}</div>`:''}
 ${bike?dropdown('LAMS approval','lams_approved',f.lams_approved||null,{true:'Approved only'})+dropdown('Fuel type','opt-fuel_type',o.fuel_type?.[0],{petrol:'Petrol',diesel:'Diesel',electric:'Electric'})
  :example('Keywords','opt-keywords',o.keywords,'leather seats','text')+dropdown('Safety rating','opt-safety_rating',o.safety_rating,{2:'1 star or above',4:'2 stars or above',6:'3 stars or above',8:'4 stars or above',10:'5 stars'})}
 ${example('Minimum engine size (cc)','engine_size_min',f.engine_size_min,bike?50:1500)}${example('Maximum engine size (cc)','engine_size_max',f.engine_size_max,bike?750:2500)}
 ${bike?example('Minimum engine hours','opt-engine_hours_min',o.engine_hours_min,10)+example('Maximum engine hours','opt-engine_hours_max',o.engine_hours_max,500):''}
 ${example('Minimum km','opt-odometer_min',o.odometer_min,1000)}
 <label>Sold as<select name="classifieds"><option value="">Classified or auction</option><option value="true" ${f.classifieds===true?'selected':''}>Classified only</option><option value="false" ${f.classifieds===false?'selected':''}>Auction only</option></select></label>
 <div id="district">${districtSelect(f.region_id,f.district_id)}</div>
 <div class="wide flags">${flag('Special offers only','opt-special_offer',o.special_offer)}${bike?'':flag('4WD only','opt-four_wheel_drive',o.four_wheel_drive)+flag('Has a background check','opt-background_check',o.background_check)}</div>
 ${bike?'':multiple('Availability of brand new cars','opt-vehicle_availability',{instock:'In stock',intransit:'In transit',availabletoorder:'Available to order'},o.vehicle_availability)+
  `<div class="wide details-note"><h3>Vehicle details</h3><p>Checked after each vehicle's page is read. Vehicles that do not list a chosen detail are left out.</p></div><div class="wide grid spec-form">${vehicleFields(known,f.attributes)}</div>`}`
}
function filterCount(){
 const form=$('#watch-form'),more=form.querySelector('.more')
 const set=new Set([...more.querySelectorAll('[name]:enabled')].filter(e=>e.type==='checkbox'?e.checked:e.value).map(e=>e.name))
 const n=set.size+more.querySelectorAll('[data-forget]').length
 more.querySelector('summary span').textContent=n?'More filters · '+n:'More filters'
}

function mount(open=false){
 const {filter:f={},alert:a={}}=draft
 const bike=f.vehicle_type==='motorcycle',mode=a.mode||'off'
 const o=f.options||{}
 const model=[].concat(f.model??[]).join(', ')
 const choice=(value,title,text)=>`<label class="choice"><input type="radio" name="mode" value="${value}" ${mode===value?'checked':''}><span><b>${title}</b><small>${text}</small></span></label>`
 content.innerHTML=`<form id="watch-form" novalidate>
 <section class="panel block"><h2>What are you looking for?</h2>
 <label class="paste">Paste a Trade Me link, if you have one<input type="url" id="paste" placeholder="https://www.trademe.co.nz/a/motors/cars/mazda/mx-5/search" autocomplete="off"></label>
 <div class="grid">
 <div class="wide vehicle-switch" role="radiogroup" aria-label="Vehicle type">
  <label><input class="sr" type="radio" name="vehicle_type" value="car" ${bike?'':'checked'}>Car</label>
  <label><input class="sr" type="radio" name="vehicle_type" value="motorcycle" ${bike?'checked':''}>Motorcycle</label></div>
 ${example('Make','make',f.make,bike?'yamaha':'mazda','text','list="makes" autocomplete="off"')}<datalist id="makes"></datalist>
 ${bike?example('Model or keywords','model',model,'R3','text','list="models" autocomplete="off"'):example('Models, separated by commas','model',model,'mx-5, axela','text','list="models" autocomplete="off"')}<datalist id="models"></datalist>
 ${bike?dropdown('Style','category',f.category,styles,'Any style'):''}
 ${example('Earliest year','year_min',f.year_min,1999)}${example('Latest year','year_max',f.year_max,2026)}
 ${example('Maximum km','max_kms',f.max_kms,80000)}${locationSelect('Region','region_id',f.region_id,regions,'All of New Zealand')}
 ${example('Minimum price','search_min_price',f.min_price,500)}${example('Maximum price','search_max_price',f.max_price,20000)}
 ${bike?conditionField(f.attributes?.Condition):multiple('Condition','opt-vehicle_condition',conditionNames,o.vehicle_condition)}
 <small class="wide" id="price-note">Vehicles outside this price range are not collected. Their prices are still read once a day, so estimates cover the whole market.</small>
 </div>
 <details class="preferences more" ${open?'open':''}><summary><span>More filters</span></summary><div class="grid">${moreFilters(f,bike)}</div></details>
 </section>

 <section class="panel block"><h2>When should we tell you?</h2>
 <div class="choices" role="radiogroup" aria-label="When to tell you">
 ${choice('deals','When one is a good deal','Cheaper than most similar vehicles')}${choice('all','For every new listing','Whatever the price')}${choice('off','Never','Just collect vehicles and prices')}</div>
 <fieldset class="alert-price grid">${example('Only tell me from','min_price',a.min_price,500)}${example('Only tell me up to','max_price',a.max_price,20000)}
 <small class="wide">Vehicles outside this range are still collected, and estimates cover the whole market.</small></fieldset>
 <fieldset class="tuning"><details class="preferences"><summary>How deals are judged</summary><p>Each vehicle gets an estimate from others of its generation, age, distance, gearbox, engine and trim. A good deal is cheaper than three in four of them.</p><div class="grid">
 ${example('Minimum discount %','min_discount',a.min_discount,10,'number','max="100" step="0.1"')}
 ${field('Similar vehicles needed','min_comps',a.min_comps??2,'number','min="2"')}</div></details></fieldset>
 <fieldset class="window"><label class="narrow">Listed in the last … days${`<input type="number" name="days_back" min="0" value="${esc(a.days_back??3)}">`}</label></fieldset>
 </section>

 <section class="panel block"><h2>How often should we check?</h2>
 <div class="line cadence"><label><span class="sr">How often</span><select name="interval">${cadences.map(([n,label])=>`<option value="${n}" ${(draft.interval||0)===n?'selected':''}>${label}</option>`).join('')}</select></label>
 <label id="time"><span class="sr">Time of day</span><input type="time" name="time" value="${clock(draft)}" required></label><small id="when"></small></div>
 </section>

 <section class="panel block" id="where"><h2>Where should we tell you?</h2><div class="routes" id="routes"></div></section>

 <section class="panel block"><label>Name<input type="text" name="name" maxlength="80" value="${esc(draft.name)}" autocomplete="off"></label></section>
 <div class="error" role="alert"></div>
 <div class="save">${original?btn('delete-watch','Delete','','danger'):''}<div class="try"><button type="button" id="try">See what this finds</button><div id="found" role="status"></div></div><a class="btn" href="/watches">Cancel</a>${submit(original?'Save changes':'Create watch')}</div>
 </form>`
 const form=$('#watch-form')
 routes(a.channels||[])
 suggest(form)
 refreshForm(form)
 form.addEventListener('input',e=>{
  if(e.target.id==='paste')return
  dirty=true
  // A result only describes the search it was made for.
  if($('#found').search!==searchOf(form))$('#found').textContent=''
  refreshForm(form)
 })
 form.addEventListener('change',e=>{
  if(e.target.name==='vehicle_type'){
   draft=read(form)
   // Fields that only suit the other kind of vehicle do not carry over.
   for(const key of ['category','lams_approved','attributes','options','model'])delete draft.filter[key]
   mount($('.more').open)
   $('#watch-form [name=vehicle_type]:checked').focus()
  }
  if(e.target.name==='region_id')$('#district').innerHTML=districtSelect(e.target.value)
 })
 $('#paste').oninput=e=>{
  const link=e.target.value&&readLink(e.target.value)
  e.target.setCustomValidity(e.target.value&&!link?'Paste the address of a car or motorcycle search on Trade Me.':'')
  if(!link){e.target.reportValidity();return}
  const current=read(form)
  draft={...current,filter:link.filter,alert:{...current.alert,...link.alert}}
  dirty=true
  mount(Object.keys(link.filter.options).length>0)
  $('#found').textContent='Filled in from the link.'
  $('#watch-form [name=make]').focus()
 }
 form.onclick=e=>{
  const key=e.target.closest('[data-forget]')?.dataset.forget
  if(!key)return
  delete draft.filter.options[key]
  e.target.closest('[data-forget]').remove()
  dirty=true
  filterCount()
 }
 $('#try').onclick=()=>tryIt(form)
 form.onsubmit=e=>{e.preventDefault();save(form)}
}

function refreshForm(form){
 const mode=form.elements.mode.value,interval=+form.elements.interval.value
 form.querySelector('.tuning').disabled=mode!=='deals'
 form.querySelector('.window').disabled=mode==='off'
 // One price range is enough, so a limit on the search replaces this one.
 const limited=!!(form.elements.search_min_price.value||form.elements.search_max_price.value)
 $('#price-note').hidden=!limited
 form.querySelector('.alert-price').disabled=limited||mode==='off'
 $('#where').hidden=mode==='off'
 $('#time').hidden=interval!==1440
 const [hour,minute]=(form.elements.time.value||'18:00').split(':').map(Number)
 $('#when').textContent=interval?timing({interval,hour,minute})+', Auckland time':''
 form.elements.name.placeholder=suggestedName(form)||'e.g. Weekend cars'
 const cars=form.querySelector('[value=brandnew]')
 for(const input of form.querySelectorAll('[name="opt-vehicle_availability"]'))input.disabled=!cars?.checked
 filterCount()
}
function suggestedName(form){
 return vehicleName({make:form.elements.make.value.trim().toLowerCase(),model:form.elements.model.value.split(',')[0]})
}
function suggest(form){
 const {make,model}=form.elements,kind=form.elements.vehicle_type.value
 const inventory=known.makes?.[kind]||{},defaults=examples[kind]
 const options=(list,values)=>list.replaceChildren(...[...new Set(values)].sort().map(v=>new Option(v,v)))
 options($('#makes'),[...Object.keys(defaults),...Object.keys(inventory)])
 const own=(table,key)=>Object.hasOwn(table,key)?table[key]:[]
 function refresh(){
  const brand=make.value.trim().toLowerCase()
  const prefix=kind==='car'?model.value.slice(0,model.value.lastIndexOf(',')+1):''
  options($('#models'),[...own(inventory,brand),...own(defaults,brand)].map(name=>prefix?prefix+' '+name:name))
 }
 make.addEventListener('input',refresh)
 model.addEventListener('input',refresh)
 refresh()
}
// Called again after a channel is set up from here, without touching the form.
function routes(selected=[...document.querySelectorAll('#routes [name=channels]:checked')].map(i=>i.value)){
 const box=$('#routes'),known=box.known||new Set(Object.keys(channelNames).filter(k=>appState.channels[k]?.enabled))
 box.innerHTML=Object.entries(channelNames).map(([k,label])=>{
  const c=appState.channels[k]
  if(!c?.configured)return `<div class="route"><span>${label}</span>${btn('channel:'+k,'Set up')}</div>`
  // A channel set up a moment ago was meant for this watch.
  const on=selected.includes(k)||(c.enabled&&!known.has(k))
  return `<label><input type="checkbox" role="switch" name="channels" value="${k}" ${on?'checked':''}>${label}${c.enabled?'':' <small>Turned off in Settings</small>'}</label>`
 }).join('')
 box.known=new Set([...known,...Object.keys(channelNames).filter(k=>appState.channels[k]?.enabled)])
}

function read(form){
 const fd=new FormData(form),kind=fd.get('vehicle_type'),bike=kind==='motorcycle'
 const text=key=>String(fd.get(key)??'').trim()
 const number=key=>text(key)===''?undefined:+text(key)
 const before=draft.filter||{},options={}
 for(const [key,v] of Object.entries(before.options||{}))if(sameElsewhere(key,bike))options[key]=v
 for(const [name,raw] of fd){
  if(!name.startsWith('opt-')||!raw.trim())continue
  const key=name.slice(4)
  if(lists.includes(key))(options[key]??=[]).push(raw)
  else if(['background_check','four_wheel_drive','special_offer'].includes(key))options[key]=true
  else options[key]=key==='keywords'?raw.trim():Number(raw)
 }
 const models=text('model').split(',').map(m=>m.trim().toLowerCase()).filter(Boolean)
 const filter={vehicle_type:kind,make:text('make').toLowerCase()||undefined,
  model:bike?text('model')||undefined:models.length>1?models:models[0],
  classifieds:text('classifieds')===''?undefined:text('classifieds')==='true',options}
 for(const key of ['year_min','year_max','max_kms','region_id','district_id','engine_size_min','engine_size_max'])filter[key]=number(key)
 for(const key of ['min_price','max_price'])filter[key]=number('search_'+key)
 if(bike){
  filter.category=text('category')||undefined
  filter.lams_approved=text('lams_approved')==='true'||undefined
  const {Condition:_,...kept}=before.attributes||{},condition=text('spec-Condition')
  filter.attributes={...kept,...(condition&&{Condition:condition})}
 }else filter.attributes=readAttributes(fd)
 const mode=fd.get('mode'),alert={...draft.alert,mode,channels:fd.getAll('channels')}
 // The two price ranges exclude each other.
 if(filter.min_price!=null||filter.max_price!=null)alert.min_price=alert.max_price=undefined
 else if(mode!=='off')for(const key of ['min_price','max_price'])alert[key]=number(key)
 // Settings that are switched off keep their values for later.
 if(mode==='deals')for(const key of ['min_discount','min_comps'])alert[key]=number(key)
 if(mode!=='off')alert.days_back=number('days_back')
 const [hour,minute]=(text('time')||'18:00').split(':').map(Number)
 return {...draft,name:text('name'),filter,alert,interval:+fd.get('interval'),hour,minute}
}
// A name left blank follows the vehicle, with a number if it is taken.
function defaultName(form){
 const base=suggestedName(form)||'Everything'
 const taken=name=>appState.config.watches.some(w=>w.id!==original?.id&&w.name.toLowerCase()===name.toLowerCase())
 let name=base
 for(let n=2;taken(name);n++)name=base+' '+n
 return name
}

const asSearch=w=>({...w.filter,name:w.name})
const searchOf=form=>JSON.stringify(read(form).filter)
const place=w=>JSON.stringify([w?.filter?.vehicle_type||'car',w?.filter?.category||null,w?.filter?.make||null,w?.filter?.model||null])
// What Trade Me last said about a search, or is about to say.
let asked
function ask(form,value){
 return asked={search:searchOf(form),place:place(value),reply:api('search-check',asSearch(value))}
}
// Limits do not change whether Trade Me knows a make and model, so an answer
// that found no problem also holds for the same vehicle with other limits.
async function checkPlace(form,value){
 const last=asked,search=searchOf(form)
 // Only one search runs at a time, so a preview must end before another starts.
 const reply=await last?.reply.catch(()=>null)
 if(last?.place===place(value)){
  // A second press looks again, in case Trade Me was wrong.
  if(reply?.problems?.length){asked=null;return reply}
  if(reply?.found!=null)return last.search===search?reply:{problems:[]}
 }
 return ask(form,value).reply.catch(()=>({problems:[]}))
}
async function tryIt(form){
 const box=$('#found'),button=$('#try'),value=read(form)
 const search=box.search=searchOf(form)
 button.disabled=true
 box.textContent='Asking Trade Me…'
 try{
  const [{urls},{problems=[],found,busy}]=await Promise.all([api('search-preview',asSearch(value)),ask(form,value).reply])
  if(!form.isConnected||search!==searchOf(form))return
  const links=urls.map((url,i)=>`<a class="link" target="_blank" rel="noopener noreferrer" href="${esc(url)}">${urls.length>1?'Open search '+(i+1):'Open on Trade Me'}</a>`).join(' ')
  box.innerHTML=(problems.length?`<span class="saving">${esc(problems.join(' '))}</span>`:busy?'Another check is running. Try again when it ends.':found==null?'Trade Me did not answer. Try again shortly.':`<b>${num(found)}</b> ${found===1?'vehicle':'vehicles'} on Trade Me now`)+' '+links
 }catch(e){box.textContent=e.message}
 finally{button.disabled=false}
}
async function save(form){
 const output=form.querySelector('.error'),button=form.querySelector('.save .primary')
 const fail=message=>{output.textContent=message;output.scrollIntoView({block:'nearest'})}
 output.textContent=''
 for(const input of form.elements)if(input.willValidate&&input.id!=='paste'&&!input.checkValidity()){
  const hidden=input.closest('details:not([open])')
  if(hidden)hidden.open=true
  input.reportValidity()
  return
 }
 const value=read(form),label=button.textContent
 value.name||=defaultName(form)
 button.disabled=true
 try{
  let found
  // A make or model that Trade Me does not know would find nothing, forever.
  // When Trade Me cannot be reached, the watch is saved unchecked.
  if(place(value)!==place(original)&&form.unchecked!==place(value)){
   button.textContent='Checking Trade Me…'
   const result=await checkPlace(form,value)
   if(result.busy){
    form.unchecked=place(value)
    throw Error('Another check is running, so Motorwatch cannot look up this make and model yet. Wait for it to end, or press '+label+' again to save without looking.')
   }
   if(result.problems.length)throw Error(result.problems.join(' '))
   found=result.found
  }
  if(!form.isConnected)return
  const config=await api('settings',{key:'watch',previous:original??null,value})
  appState.config=config
  dirty=false
  const created=!original&&config.watches.find(w=>w.name===value.name)
  if(created&&found!=null)noteFound(created.name,found)
  mounted=null
  await navigation.navigate('/watches').finished.catch(()=>{})
  changed({created:created?.id})
 }catch(e){if(form.isConnected)fail(e.message);else error(e)}
 finally{button.disabled=false;button.textContent=label}
}

let changed=()=>{}
export function onWatchChange(fn){changed=fn}
async function replace(w,value,vehicles){
 appState.config=await api('settings',{key:'watch',previous:w,value,vehicles})
 changed({})
}
export function pause(id){
 const w=appState.config.watches.find(w=>w.id===id)
 return replace(w,{...w,paused:!w.paused})
}
export async function removeWatch(){
 const w=original,{only}=await api('watch-vehicles',{watch:w.id})
 if(original!==w||!$('#watch-form'))return
 const vehicles=num(only)+(only===1?' vehicle':' vehicles')
 openSheet('Delete '+w.name+'?',only?`<p>Only this watch found ${vehicles}. Keep or delete them. Vehicles that another watch also found always stay.</p>`:'<p>It stops checking and telling you about vehicles.</p>',
  (only?`<button class="danger" name="vehicles" value="1">Delete watch and ${vehicles}</button>`:'')+btn('close','Cancel')+`<button class="${only?'':'danger'}">Delete watch</button>`,async fd=>{
  await replace(w,null,fd.has('vehicles'))
  dirty=false
  mounted=null
  navigation.navigate('/watches')
 },'compact')
}
