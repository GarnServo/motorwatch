// A seller's description, as the small set of tags that details.js keeps.
const allowed=new Set(['p','ul','ol','li','h4','strong','em'])
// Sellers also type their own bullets, one to a line.
const bullet=/^\s*(?:[•·●▪■◦‣✓✔➤►]|[-–—*](?=\s))\s*/
const label=text=>text.length<=60&&(/:$/.test(text)||(/[A-Z]{4}/.test(text)&&text===text.toUpperCase()))

// Not every browser has setHTML. Nothing runs or loads in a parsed document, and
// only new elements without attributes leave it.
function copy(from,to){
 for(const node of from.childNodes){
  if(node.nodeType===Node.TEXT_NODE)to.append(node.data)
  else if(allowed.has(node.localName)){
   const element=document.createElement(node.localName)
   copy(node,element)
   to.append(element)
  }
 }
}

export function prose(html){
 const box=document.createElement('div')
 box.className='prose'
 copy(new DOMParser().parseFromString(html,'text/html').body,box)
 for(const p of [...box.querySelectorAll('p')])arrange(p)
 return box
}
// Turn typed bullets into lists, and split a paragraph at its empty lines.
function arrange(p){
 const lines=[[]],parts=[]
 for(const node of [...p.childNodes]){
  if(node.nodeType!==Node.TEXT_NODE)lines.at(-1).push(node)
  else node.data.split('\n').forEach((text,i)=>{
   if(i)lines.push([])
   if(text)lines.at(-1).push(text)
  })
 }
 let list,text
 for(const line of lines){
  const words=line.map(part=>part.textContent??part).join('')
  if(!words.trim()){list=text=null;continue}
  if(typeof line[0]==='string'&&bullet.test(line[0])){
   if(!list){
    const last=parts.at(-1)??p.previousElementSibling
    list=last?.localName==='ul'?last:document.createElement('ul')
    if(list!==last)parts.push(list)
   }
   const item=document.createElement('li')
   item.append(line[0].replace(bullet,''),...line.slice(1))
   list.append(item)
   text=null
   continue
  }
  if(text)text.append('\n')
  else{
   text=document.createElement('p')
   parts.push(text)
  }
  text.append(...line)
  list=null
 }
 for(const part of parts)if(part.localName==='p'&&label(part.textContent.trim()))part.className='label'
 p.replaceWith(...parts)
}
