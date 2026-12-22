// A seller's description, as the small set of tags that details.js keeps.
const sanitizer={elements:['p','ul','ol','li','h4','strong','em'],attributes:[]}
// Sellers also type their own bullets, one to a line.
const bullet=/^\s*(?:[•·●▪■◦‣✓✔➤►]|[-–—*](?=\s))\s*/
const label=text=>text.length<=60&&(/:$/.test(text)||(/[A-Z]{4}/.test(text)&&text===text.toUpperCase()))

export function prose(html){
 const box=document.createElement('div')
 box.className='prose'
 box.setHTML(html,{sanitizer})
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
