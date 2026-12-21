// Require an affirmative status for the listing that was just opened. Never
// infer closure from missing markup, a redirect alone, errors or seller prose.
const id = arguments[0];
if (location.hostname !== 'www.trademe.co.nz') return 'unknown';
const texts = selector => [...document.querySelectorAll(selector)].map(e => e.innerText.trim());
const listing = location.pathname.split('/listing/')[1]?.split('/')[0];
if (listing === undefined) {
  // A withdrawn listing redirects to its category with a short-lived message.
  return location.pathname.startsWith('/a/motors/') && texts('[role="alert"]').some(text =>
    /^unable to get listing details\. this (?:listing|auction) has (?:been withdrawn|expired|closed|ended)\b/i.test(text))
    ? 'closed' : 'unknown';
}
if (listing !== id || document.readyState !== 'complete') return 'unknown';
return texts('h1,h2,h3,[role="alert"],tm-alert,.tm-listing-closed').some(text =>
  /^(?:this )?(?:listing|auction) (?:has |is )?(?:closed|expired|ended|withdrawn)\b|^this (?:vehicle|item) has been sold\b/i.test(text))
  ? 'closed'
  // An error heading fills the page just before a withdrawn listing redirects.
  : texts('h1').some(text => text && !/^oops/i.test(text)) ? 'open' : 'unknown';
