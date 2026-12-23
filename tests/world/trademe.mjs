// A small Trade Me whose vehicles each test can change through `site.cars`.
import {createServer} from 'node:https'
import {execFileSync} from 'node:child_process'
import {mkdtempSync,readFileSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'

const PER_PAGE=3
const BIKES='/a/motors/motorbikes/motorbikes'
const number=n=>n.toLocaleString('en-NZ')
const path=car=>car.style?`${BIKES}/${car.style}/${car.make}`:`/a/motors/cars/${car.make}/${car.model}`
const escape=text=>text.replace(/[&<]/g,c=>'&#'+c.charCodeAt(0)+';')
const title=car=>car.title?escape(car.title):`${car.year} ${car.make} ${car.model}`
const card=car=>`<li class="o-card"><a href="${path(car)}/listing/${car.id}"><div>${title(car)}</div></a>
 <span class="tm-search-card-attributes__attribute-text">${car.location}</span>
 <img src="https://trademe.tmcdn.co.nz/photoserver/tq/${car.photo??car.id+'1'}.jpg">
 <div>${number(car.km)} km</div><div>${car.price==null?"Price by negotiation":"Asking price $"+number(car.price)}</div></li>`
const detail=car=>`<h1>${title(car)}</h1>
 ${Object.entries(car.specs).map(([k,v])=>`<tm-vehicle-basic-detail><svg aria-label="${k}"></svg>${v}</tm-vehicle-basic-detail>`).join('')}
 ${car.lams?'<tm-vehicle-basic-detail>LAMS approved</tm-vehicle-basic-detail>':''}
 <tm-motors-listing-description><h2>Description</h2><tm-markdown><div class="tm-markdown">${car.about??''}</div></tm-markdown></tm-motors-listing-description>
 <tm-listing-photos>${[car.photo??car.id+'1',car.id+'2'].map(photo=>`<img data-src="https://trademe.tmcdn.co.nz/photoserver/full/${photo}.jpg">`).join('')}</tm-listing-photos>`

const codes={new:1,demo:2,certified:4}
const searched={brandnew:'new',exdemo:'demo',certifiedpreowned:'certified',used:undefined}
// What the page's own data says about a car. Trade Me knows more than a card shows.
const record=car=>({listingId:+car.id,title:car.title??title(car),modelDetail:car.trim,transmission:car.specs.Transmission,
 fuel:car.fuel,engineSize:car.cc??0,odometer:car.km,year:car.year,isDealer:car.dealer??false,importHistory:car.origin,numberPlate:car.plate,bodyStyle:car.body,
 // Used cars carry no code. A new motorcycle only has a flag, and not always.
 ...(car.style?{isNew:car.condition==='new'||null}:codes[car.condition]&&{newCarInformation:{condition:codes[car.condition]}})})
// Trade Me sends some pages finished, with this data inside. Other pages ask
// for it and then draw their cards. Set `site.asks` for the second kind.
const finished=cars=>`<script id="frend-state" type="application/json">${JSON.stringify({NGRX_STATE:{listing:{cachedSearchResults:{
 entities:Object.fromEntries(cars.map(car=>[car.id,{item:record(car)}]))}}}}).replaceAll('<','\\u003c')}</script>`
const asking=(cars,html)=>`<script type="module">
 await (await fetch('https://api.trademe.co.nz/v1/search/general.json?ids=${cars.map(car=>car.id)}')).json()
 document.querySelector('main').innerHTML=${JSON.stringify(html).replaceAll('<','\\u003c')}
</script>`
const capitals=item=>Object.fromEntries(Object.entries(item).map(([key,value])=>[key[0].toUpperCase()+key.slice(1),value]))

export const car=(id,values={})=>({id:String(id),make:'mazda',model:'mx-5',year:2016,price:20000,km:60000,
 location:'Auckland City, Auckland',specs:{Transmission:'Manual'},...values})
// Four similar cars on two result pages. Number 104 costs about 29% less than the others.
export const market=()=>[car(101),car(102,{price:21000,km:61000}),car(103,{price:22000,km:62000}),car(104,{price:15000,km:63000})]

function matching(site,url,place){
 const q=url.searchParams,bike=place.startsWith(BIKES)
 return site.cars.filter(car=>{
  const words=[car.make,car.model,title(car),car.keywords].join(' ').toLowerCase()
  return Boolean(car.style)===bike&&(path(car)+'/').startsWith(place+'/')
   &&(!q.has('make')||car.make===q.get('make'))
   &&(q.get('search_string')??'').toLowerCase().split(' ').every(word=>words.includes(word))
   &&(!q.has('vehicle_condition')||q.getAll('vehicle_condition').some(name=>car.condition===searched[name]))
   &&(!q.has('odometer_max')||car.km<=+q.get('odometer_max'))
   &&(!q.has('price_min')||car.price>=+q.get('price_min'))&&(!q.has('price_max')||car.price<=+q.get('price_max'))
 })
}

// `t` is the running test. Set `site.answer(url,reply)` to replace a page. It
// returns true when it has taken the request, even if it never replies.
export async function fakeTradeMe(t,cars=[]){
 const dir=mkdtempSync(join(tmpdir(),'trademe-')),key=join(dir,'key.pem'),cert=join(dir,'cert.pem')
 execFileSync('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-days','2',
  '-subj','/CN=www.trademe.co.nz','-keyout',key,'-out',cert],{stdio:'ignore'})
 const known=new Set(['/a/motors/cars',BIKES,...cars.flatMap(car=>[path(car),path(car).replace(/\/[^/]+$/,'')])])
 const site={cars,requests:[],asks:false,answer:()=>false}
 site.searches=()=>site.requests.filter(url=>url.includes('/search?'))
 site.details=()=>site.requests.flatMap(url=>url.split('/listing/')[1]??[])
 const server=createServer({key:readFileSync(key),cert:readFileSync(cert)},(req,res)=>{
  const url=new URL(req.url,'https://'+req.headers.host)
  if(url.hostname==='api.trademe.co.nz'){
   const ids=url.searchParams.get('ids').split(',')
   res.writeHead(200,{'Content-Type':'application/json','Access-Control-Allow-Origin':'*'})
   return res.end(JSON.stringify({List:site.cars.filter(car=>ids.includes(car.id)).map(car=>capitals(record(car)))}))
  }
  if(url.hostname!=='www.trademe.co.nz'||url.pathname==='/favicon.ico')return res.writeHead(404).end()
  site.requests.push(url.href)
  const reply=body=>{
   res.writeHead(200,{'Content-Type':'text/html; charset=utf-8'})
   res.end(`<!doctype html><html><body><main>${body}</main></body></html>`)
   return true
  }
  if(site.answer(url,reply))return
  const [place,id]=url.pathname.split('/listing/')
  if(id){
   const found=site.cars.find(car=>car.id===id&&path(car)===place)
   // A withdrawn listing redirects to its category, which shows a message.
   return found?reply(detail(found)):res.writeHead(302,{Location:place+'?withdrawn'}).end()
  }
  if(url.search==='?withdrawn')return reply('<div role="alert">Unable to get listing details. This listing has been withdrawn.</div>')
  const market=place.replace(/\/search$/,'')
  if(market!==place&&known.has(market)){
   const matches=matching(site,url,market),page=Number(url.searchParams.get('page'))
   const shown=matches.slice((page-1)*PER_PAGE,page*PER_PAGE)
   const html=`<tm-search-header-result-count>${matches.length} results</tm-search-header-result-count>
    <ul>${shown.map(card).join('')}</ul>
    ${page*PER_PAGE<matches.length?'<a rel="next" href="#">Next</a>':''}`
   return reply(site.asks?asking(shown,html):finished(shown)+html)
  }
  reply('<h1>The page you requested was not found</h1>')
 })
 await new Promise(done=>server.listen(0,'127.0.0.1',done))
 site.port=server.address().port
 t.after(()=>{server.close();server.closeAllConnections()})
 return site
}
