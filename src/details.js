// Both versions of Trade Me's vehicle attributes use either a named icon or a label.
if (location.pathname.split('/listing/')[1]?.split('/')[0] !== arguments[0]) return null;
if(document.readyState!=='complete'||document.querySelector('tm-motors-vehicle-attributes[aria-busy="true"]'))return null;
const attributes = new Map();
function add(key, value) {
  if (!key || value == null) return;
  const name = key.replace(/\s+/g,' ').trim().replace(/:$/, '').trim();
  const text = String(value).replace(/\s+/g,' ').trim();
  if (name && text && text !== name && name.length <= 64 && text.length <= 160 &&
      !/^(unknown|not provided|not specified|n\/a|[-–—])$/i.test(text) && attributes.size < 48) {
    attributes.set(name, text);
  }
}
for (const node of document.querySelectorAll('.tm-motors-vehicle-attributes__tag--content,tm-vehicle-basic-detail')) {
  const label = node.querySelector('.tm-motors-vehicle-attributes__attribute-name');
  const key = label?.textContent || node.querySelector('[alt]')?.getAttribute('alt') ||
    node.querySelector('svg[aria-label]')?.getAttribute('aria-label');
  // Trade Me renders LAMS as a standalone badge without an icon or label.
  if (/^lams approved$/i.test(node.textContent.trim())) {
    add('LAMS approved', 'Yes');
    continue;
  }
  if (/^(?:not lams approved|lams not approved)$/i.test(node.textContent.trim())) {
    add('LAMS approved', 'No');
    continue;
  }
  if (!key) continue;
  const clone = node.cloneNode(true);
  clone.querySelectorAll('tg-icon,svg,.tm-motors-vehicle-attributes__attribute-name').forEach(el=>el.remove());
  let text = clone.textContent.trim();
  if (text.toLowerCase().startsWith(key.trim().toLowerCase())) text = text.slice(key.trim().length).replace(/^[:\s]+/,'');
  add(key, text);
}
if (location.pathname.startsWith('/a/motors/motorbikes/motorbikes/')) {
  for (const term of document.querySelectorAll('dt,th')) {
    const key = term.textContent.trim().replace(/:$/, '');
    if (['Model','Engine size','Engine hours','LAMS approved','Style','Type'].includes(key)) {
      add(key, term.nextElementSibling?.textContent);
    }
  }
  // A fresh, populated detail page can lose a previously displayed badge.
  // JSON Merge Patch removes that stale value, leaving approval unknown.
  if (attributes.size && !attributes.has('LAMS approved')) attributes.set('LAMS approved',null);
}
const photos = new Set();
function collect(source) {
  if (photos.size >= 100 || typeof source !== 'string') return;
  for (const match of source.matchAll(/https:\/\/trademe\.tmcdn\.co\.nz\/photoserver\/[\w-]+\/(\d+\.jpg)\b/g)) {
    photos.add(match[1]);
    if (photos.size === 100) break;
  }
}
// Motors renders only the current and adjacent slides (including the last
// slide at the start). The thumbnail strip carries the full listing order.
for (const thumbnail of document.querySelectorAll('tm-gallery-view tm-gallery-thumbnail-slider img.tm-gallery-view__thumbnail')) {
  collect(thumbnail.getAttribute('src'));
  collect(thumbnail.getAttribute('data-src'));
  if (photos.size === 100) break;
}
// Some pages publish more vehicle fields in their structured data.
for (const script of document.querySelectorAll('tm-motors-listing-json-ld script[type="application/ld+json"]')) {
  let car;
  try { car=JSON.parse(script.textContent); } catch { continue; }
  if (!car) continue;
  for (const item of Array.isArray(car.image) ? car.image : [car.image]) {
    collect(item?.contentUrl || item?.url || item);
    if (photos.size === 100) break;
  }
  for (const [label,value] of Object.entries({
    'Transmission':car.vehicleTransmission,'Body style':car.bodyType,'Seats':car.vehicleSeatingCapacity,
    'Exterior colour':car.color,'Fuel type':car.fuelType,'Doors':car.numberOfDoors,
    'Year':car.vehicleModelDate,'Drive type':car.driveWheelConfiguration
  })) if (!attributes.has(label) && ['number','string'].includes(typeof value)) add(label,value);
}
// Images are disabled in WebDriver. Read lazy sources and thumbnails from markup.
const scope = 'tm-gallery-view,tm-listing-photos,tm-listing-photo-gallery,tm-motors-listing-photos,tm-photo-gallery,tm-image-gallery,[class*="listing-photos__"],[class*="photo-gallery__"]';
const sources = ['src','srcset','data-src','data-srcset','data-lazy-src','href','style'];
const selector = sources.map(key=>'['+key+']').join(',');
for (const gallery of document.querySelectorAll(scope)) {
  if (photos.size === 100) break;
  if (gallery.parentElement?.closest(scope)) continue;
  const before = photos.size;
  for (const node of [gallery,...gallery.querySelectorAll(selector)]) {
    for (const key of sources) collect(node.getAttribute(key));
    if (photos.size === 100) break;
  }
  // Custom elements can carry an entire gallery in a binding attribute.
  if (photos.size === before && photos.size < 2) collect(gallery.outerHTML);
}
// Keep the seller's paragraphs, lists and emphasis, and only the text of
// anything else. An empty description differs from one that was never read.
const kept = {P:'p',UL:'ul',OL:'ol',LI:'li',STRONG:'strong',B:'strong',EM:'em',I:'em',H1:'h4',H2:'h4',H3:'h4',H4:'h4',H5:'h4',H6:'h4'};
let room = 20000;
function markup(node) {
  if (node.nodeType === 3) {
    const text = node.data.slice(0, Math.max(0, room));
    room -= text.length;
    return text.replace(/[&<>]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;'})[c]);
  }
  if (node.nodeType !== 1 || /^(script|style|svg|button|template)$/i.test(node.localName)) return '';
  if (node.localName === 'br') return '\n';
  const inner = [...node.childNodes].map(markup).join(''), tag = kept[node.localName.toUpperCase()];
  return !tag ? inner : inner.trim() ? `<${tag}>${inner}</${tag}>` : '';
}
const about = document.querySelector('tm-motors-listing-description .tm-markdown,tm-motors-listing-description tm-markdown');
if (attributes.size) attributes.set('_description', about ? [...about.childNodes].map(markup).join('').trim() : '');
// During hydration the cover can arrive before the thumbnails. Let the
// existing missing-gallery retry handle incomplete results.
const caption = document.querySelector('tm-gallery-view img[alt^="Photo "]')?.getAttribute('alt');
const expected = Math.min(100, Number(caption?.match(/ of (\d+)/)?.[1] || 1));
if (attributes.size && photos.size >= expected) attributes.set('_photos', [...photos]);
return attributes.size ? Object.fromEntries(attributes) : null;
