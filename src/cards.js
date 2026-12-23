const cards = [];
// The page's own data says more than its cards show, such as the gearbox and
// the seller. The names start with a capital in one of its two forms.
const records = new Map();
const record = item => {
  const r = Object.fromEntries(Object.entries(item).map(([k, v]) => [k[0].toLowerCase() + k.slice(1), v]));
  records.set(String(r.listingId), r);
};
try {
  const state = JSON.parse(document.getElementById('frend-state')?.textContent || '{}').NGRX_STATE;
  Object.values(state?.listing?.cachedSearchResults?.entities ?? {}).forEach(e => e.item && record(e.item));
} catch { /* The script is still arriving. */ }
(window.__motorwatch ?? []).forEach(record);
const describe = r => {
  if (!r) return null;
  // Cars carry a code, and none when used. A certified used car has code 4.
  // Motorcycles only have a flag, which sellers often leave out.
  const code = r.newCarInformation?.condition ?? r.newCarInformation?.Condition;
  const facts = {
    detail: r.modelDetail, gearbox: r.transmission, body: r.bodyStyle, fuel: r.fuel,
    cc: r.engineSize > 0 ? r.engineSize : null, awd: r.is4WD || null,
    origin: {0: 'Imported', 1: 'NZ new'}[r.importHistory],
    condition: {1: 'new', 2: 'demo'}[code] ?? (r.isNew ? 'new' : null),
    dealer: r.isDealer, plate: r.numberPlate,
  };
  return Object.fromEntries(Object.entries(facts).filter(([, v]) => v != null && v !== ''));
};
for (const a of document.querySelectorAll('a[href*="/listing/"]')) {
  const url = new URL(a.href);
  const bike = url.pathname.match(/^\/a\/motors\/motorbikes\/motorbikes\/([^/]+)\/([^/]+)\/listing\/(\d+)/);
  if (Boolean(bike) !== Boolean(arguments[0])) continue;
  const path = bike || url.pathname.match(/^\/a\/motors\/cars\/([^/]+)\/([^/]+)\/listing\/(\d+)/);
  if (url.hostname !== 'www.trademe.co.nz' || !path) continue;
  const root = a.closest('[data-testid="listing-card"],.tm-motors-search-card,tm-motors-search-card,li.o-card') || a;
  const text = root.innerText.trim();
  if (!text) continue;
  const title = text.split('\n').find(l => /\b(19|20)\d\d\b/.test(l) && /[a-z]/i.test(l));
  if (!title) continue;
  // Motorcycle URLs contain category and make. Prefer the detail page's
  // Model field when available, with the title as a fallback.
  const make = bike ? bike[2] : path[1];
  let model = path[2];
  if (bike) {
    const name = title.replace(/\b(?:19|20)\d{2}\b/, '').trim();
    const brand = make.replaceAll('-', ' ');
    model = name.toLowerCase().startsWith(brand) ? name.slice(brand.length).trim() : name;
  }
  const amounts = [...text.matchAll(/\$\s*([\d,]+)(?![\d,])(?!\s*(?:\/|per |weekly|p\.?w))/gi)];
  const amount = text.match(/asking price\s*\$\s*([\d,]+)/i)?.[1] || amounts.at(-1)?.[1];
  const km = text.match(/([\d,]+)\s*km\b/i)?.[1];
  const number = s => s ? Number(s.replaceAll(',', '')) : null;
  const kind = /reserve|\bbids?\b|closes /i.test(text) ? 'auctions' :
    /asking price|buy now|make offer|or near offer/i.test(text) ? 'classifieds' : null;
  const attrs=[...root.querySelectorAll('.tm-search-card-attributes__attribute-text')].map(e=>e.textContent.trim());
  const photo=root.innerHTML.match(/https:\/\/trademe\.tmcdn\.co\.nz\/photoserver\/[\w-]+\/(\d+\.jpg)/i)?.[1];
  const location=attrs.find(t=>t.includes(', ')&&!/\b(km|cc)\b/i.test(t))||attrs.find(t=>!/\d|petrol|diesel|electric|hybrid|automatic|manual/i.test(t));
  const fuel=attrs.find(t=>/petrol|diesel|electric|hybrid|hydrogen/i.test(t));
  const engine=attrs.find(t=>/\d\s*cc\b/i.test(t)) || text.match(/[\d,]+\s*cc\b/i)?.[0];
  const known = records.get(path[3]);
  cards.push({id:path[3],facts:describe(known),url:url.origin+url.pathname,title:title.trim(),make,model,
    year:Number(title.match(/\b(19|20)\d\d\b/)[0]),price:number(amount),km:number(km)??(known?.odometer||null),kind,photo,location,fuel,engine});
}
const heading=document.querySelector('tm-search-header-result-count')?.innerText||'';
const total=heading.match(/([\d,]+)\s+results?\b/i)?.[1];
const loading=document.readyState!=='complete'||!!document.querySelector('main [aria-busy="true"],tm-search-results[aria-busy="true"]');
// The page can arrive with status 200 and only then say that it does not exist.
const missing=[...document.querySelectorAll('h1,h2')].some(e=>/page you requested was not found/i.test(e.innerText));
return {cards,loading,missing,total:total?Number(total.replaceAll(',','')):null,next:!!document.querySelector('a[rel="next"],a[aria-label*="next" i],button[aria-label*="next" i]:enabled,.o-pagination__nav--next:not(.is-disabled)')};
