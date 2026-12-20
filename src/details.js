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
    if (['Model','Engine size','LAMS approved','Type'].includes(key)) {
      add(key, term.nextElementSibling?.textContent);
    }
  }
}
// Some pages publish more vehicle fields in their structured data.
for (const script of document.querySelectorAll('tm-motors-listing-json-ld script[type="application/ld+json"]')) {
  let car;
  try { car=JSON.parse(script.textContent); } catch { continue; }
  for (const [label,value] of Object.entries({
    'Transmission':car.vehicleTransmission,'Body style':car.bodyType,'Seats':car.vehicleSeatingCapacity,
    'Exterior colour':car.color,'Fuel type':car.fuelType,'Doors':car.numberOfDoors,
    'Year':car.vehicleModelDate,'Drive type':car.driveWheelConfiguration
  })) if (!attributes.has(label) && ['number','string'].includes(typeof value)) add(label,value);
}
return attributes.size ? Object.fromEntries(attributes) : null;
