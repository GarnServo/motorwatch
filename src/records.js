// Runs before each results page. Trade Me sends either a finished page with its
// data inside, or a page that asks for the same data. Keep the second kind, so
// that cards.js can read what the page itself received. This sends no requests.
(() => {
  const kept = window.__motorwatch = [];
  const keep = (url, text) => {
    if (!/\/v1\/search\/\w+\.json/i.test(url)) return;
    try { kept.push(...JSON.parse(text).List); } catch { /* Not a list of results. */ }
  };
  const send = window.fetch;
  window.fetch = async (...args) => {
    const reply = await send(...args);
    if (/\/v1\/search\//i.test(reply.url)) await reply.clone().text().then(text => keep(reply.url, text), () => {});
    return reply;
  };
  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    this.addEventListener('load', () => {
      if (/^(text)?$/.test(this.responseType)) keep(String(url), this.responseText);
    });
    return open.call(this, method, url, ...rest);
  };
})();
