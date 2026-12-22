import { $, btn, content, dialog } from './view.js'
import { openSheet } from './dialogs.js'

const keys=[['/','Search vehicles'],['J','Next vehicle in the list'],['K','Previous vehicle in the list'],['Enter','Open the vehicle'],
 ['S','Save or unsave the vehicle'],['← →','Next or previous vehicle while one is open'],['?','Show this list']]
function help(){
 openSheet('Keyboard shortcuts','<dl class="keys">'+keys.map(([key,label])=>`<div><dt>${key.split(' ').map(k=>`<kbd>${k}</kbd>`).join(' ')}</dt><dd>${label}</dd></div>`).join('')+'</dl>',btn('close','Close'),undefined,'compact')
}
function walk(delta){
 const rows=[...content.querySelectorAll('#results tbody tr,#deals .deal')].filter(row=>row.checkVisibility())
 const at=rows.indexOf(document.activeElement.closest('tr,.deal'))
 const row=rows[at<0?0:Math.min(rows.length-1,Math.max(0,at+delta))]
 if(!row)return
 row.querySelector('.title').focus({preventScroll:true})
 row.scrollIntoView({block:'nearest'})
}
// `save(id)` keeps the focus on the vehicle's title.
export function installShortcuts(save){
 document.addEventListener('keydown',e=>{
  if(e.defaultPrevented||e.ctrlKey||e.metaKey||e.altKey||e.isComposing||e.target.closest('input,select,textarea,.viewer'))return
  const key=e.key.toLowerCase()
  if(dialog.open){
   if(key==='s'&&!e.repeat&&dialog.classList.contains('wide-view'))$('#sheet [data-act^="save:"]')?.click()
   return
  }
  if(key==='?')help()
  else if(key==='/'&&$('.search input')?.checkVisibility())$('.search input').select()
  else if(key==='j'||key==='k')walk(key==='j'?1:-1)
  else if(key==='s'&&!e.repeat){
   const id=document.activeElement.closest('tr[data-id],.deal[data-id]')?.dataset.id
   if(id)save(id)
  }else return
  e.preventDefault()
 })
}
