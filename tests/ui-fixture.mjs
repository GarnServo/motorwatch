// The browser tests drive the same module graph as the deployed application.
// Only fixture copies expose the state and commands used by WebDriver.
import {readFileSync} from 'node:fs'
import {pathToFileURL} from 'node:url'

const bindings={
 'app.js':'refresh receive render run activity',
 'ui/state.js':'scope saved preference',
 'ui/api.js':'api',
 'ui/view.js':'$ numericOrder dateOptions money date content dialog error comparison persist',
 'ui/alerts.js':'loadDeals applyBadges review',
 'ui/listings.js':'list results listingFilters',
 'ui/dialogs.js':'vehicle',
 'ui/jobs.js':'progress dismissToast',
 'ui/markets.js':'marketPeek',
 'ui/navigation.js':'settled',
 'ui/watches.js':'readLink nextCheck'
}

export function instrument(name,source){
 if(bindings[name])source+='\nObject.assign(window,{'+bindings[name].split(' ').join(',')+'})\n'
 if(name==='ui/state.js')source+=`
 for(const group of [appState,listingState,alertState]){
  for(const key of Object.keys(group))Object.defineProperty(window,key,{
   configurable:true,get:()=>group[key],set:value=>{group[key]=value}
  })
 }
 `
 // Deliberately replaceable only for the image and chart control experiments.
 const hook={'ui/view.js':'photo','ui/markets.js':'market'}[name]
 if(hook)source+='\nObject.defineProperty(window,"'+hook+'",{get:()=>'+hook+',set:value=>{'+hook+'=value}})\n'
 return source
}

if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
 for(const name of Object.keys(bindings)){
  const code=instrument(name,readFileSync(new URL('../src/'+name,import.meta.url),'utf8'))
  console.log("COPY <<'END_FIXTURE' src/"+name+'\n'+code+'\nEND_FIXTURE')
 }
}
