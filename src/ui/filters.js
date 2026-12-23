import { appState, listingState } from './state.js'
import { api } from './api.js'
import { esc, modelLabel, numericOrder } from './view.js'

async function loadOptions(){
 if(listingState.filterChoices)return listingState.filterChoices
 const data=await api('options')
 data.locations.sort()
 data.models=data.models.map(key=>[key,modelLabel({marketKey:data.market_labels?.[key]??key})])
 return listingState.filterChoices=data
}

const conditions=['new','ex-demo','used']
const suggestions={
 Condition:conditions,
 Transmission:['manual','automatic','cvt','tiptronic'],
 'Body style':['convertible','coupe','hatchback','sedan','station wagon','suv','ute'],
 'Fuel type':['petrol','diesel','electric','hybrid','plug-in hybrid'],
 'Import history':['nz new','imported']
}
const names=new Map([['nz new','NZ New'],['cvt','CVT'],['suv','SUV']])
const pretty=v=>names.get(v)||v.charAt(0).toUpperCase()+v.slice(1)
const specLabel=k=>k==='Engine size'?'Engine size (cc)':k
const specText=(k,v)=>['Seats','Doors','Cylinders','Number of owners','Engine size'].includes(k)?specLabel(k)+' '+v:pretty(v)
function describe(attrs={}){
 return Object.entries(attrs).map(([k,v])=>specText(k,v)).join(' · ')
}
const specExamples={'Body style':'sedan','Fuel type':'petrol','Exterior colour':'blue',Seats:5,Doors:4,Cylinders:4,'Engine size':1998,'Number of owners':2}
function vehicleFields(attrs={},local=false){
 // A watch asks Trade Me for a condition instead, unless an assistant set this one.
 return appState.config.attribute_fields.filter(key=>local||key!=='Condition'||attrs[key]).map((key,i)=>{
  const current=attrs[key]||''
  const choices=new Set([...(listingState.filterChoices.attributes[key]||[]),...(suggestions[key]||[]),current].filter(Boolean))
  const options=[...choices].sort(numericOrder.compare).map(v=>`<option value="${esc(v)}" ${v===current?'selected':''}>${esc(pretty(v))}</option>`).join('')
  const name='spec-'+key
  const control=local||key==='Condition'||key==='Transmission'||key==='Import history'?
   `<select name="${name}"><option value="">Any</option>${options}</select>`:
   `<input name="${name}" list="suggest-${i}" value="${esc(current)}" placeholder="${specExamples[key]?'e.g. '+specExamples[key]:'Any'}" maxlength="80"><datalist id="suggest-${i}">${options}</datalist>`
  return `<label>${specLabel(key)}${control}</label>`
 }).join('')
}
// Trade Me's results say whether a motorcycle is new, but cannot be searched by it.
const conditionField=(value='')=>`<label>Condition<select name="spec-Condition"><option value="">Any</option>${conditions.map(v=>`<option value="${v}" ${v===value?'selected':''}>${pretty(v)}</option>`).join('')}</select></label>`
function readAttributes(fd){
 const attrs={}
 for(const key of appState.config.attribute_fields){
  const raw=String(fd.get('spec-'+key)||'').trim().toLowerCase()
  if(raw)attrs[key]=raw
 }
 return attrs
}

export { conditionField, describe, loadOptions, readAttributes, specText, vehicleFields }
