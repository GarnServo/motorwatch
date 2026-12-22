// Fails when the app gains a route, page, assistant tool, channel or search
// option that no scenario names. Button actions are checked by e2e.mjs.
import {globSync,readFileSync} from 'node:fs'

const read=file=>readFileSync(file,'utf8').split('#[cfg(test)]\nmod ')[0]
const found=(text,pattern)=>[...text.matchAll(pattern)].map(match=>match[1])
// `id` and `all_matches` are set by the server, not by the user.
const struct=(text,name)=>found(text.split(`struct ${name} {`)[1].split('\n}')[0],/^ {4}(?!id:|all_matches:)(\w+): /gm)
const main=read('src/main.rs')
const features={
 route:['src/main.rs','src/browse.rs','src/settings.rs'].flatMap(file=>found(read(file),/"\/api\/([a-z-]+)"/g)),
 page:found(main.split('matches!(path, ')[1].split('\n')[0],/"(\/\w*)\/?"/g),
 tool:found(read('src/mcp.rs'),/^ *tool\(\n *"(\w+)"/gm),
 channel:found(read('src/notify.rs').split('enum Channel {')[1].split('}')[0],/(\w+),/g).map(name=>name.toLowerCase()),
 option:[...struct(main,'SearchOptions'),...struct(main,'Filter')]
}
const scenarios=globSync('tests/e2e/*.spec.mjs').map(file=>readFileSync(file,'utf8')).join('\n')
const named={
 route:name=>new RegExp(`['/]${name}['?]`),page:name=>new RegExp(`'${name}'`),tool:name=>new RegExp(`'${name}'`),
 channel:name=>new RegExp(`\\b${name}\\b`),option:name=>new RegExp(`\\b${name}\\b`)
}
let missing=0
for(const [kind,names] of Object.entries(features)){
 // An empty list means the source changed shape and this file no longer reads it.
 if(!names.length)throw Error(`Found no ${kind} in the source. Update tests/inventory.mjs`)
 for(const name of new Set(names))if(!named[kind](name).test(scenarios)){missing++;console.log(`No scenario covers the ${kind} ${name}`)}
}
process.exitCode=missing?1:0
