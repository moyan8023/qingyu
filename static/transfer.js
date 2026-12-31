'use strict'
// Shared by the foreground queue and opportunistic browser Background Sync.
const transfers=(()=>{
 let db
 function connect(){
  if(!db)db=new Promise((resolve,reject)=>{
   const r=indexedDB.open('qingyu-manual',1)
   r.onupgradeneeded=()=>r.result.createObjectStore('queue',{keyPath:'key'})
   r.onsuccess=()=>resolve(r.result)
   r.onerror=()=>reject(r.error)
  })
  return db
 }
 async function op(action,param){
  const conn=await connect()
  return new Promise((resolve,reject)=>{
   const tx=conn.transaction('queue',action==='getAll'?'readonly':'readwrite')
   const r=tx.objectStore('queue')[action](param)
   tx.oncomplete=()=>resolve(r.result)
   tx.onabort=()=>reject(tx.error)
  })
 }
 async function send(task,update,stopped){
  const f=task.file
  const run=async()=>{
   let pos=0,probe=true
   const origin=await fetch('/api/files',{cache:'no-store'})
   if(!origin.ok|| (await origin.json()).ID!==task.owner)throw Error('请在原设备重新登录后继续')
   while(pos<f.size){
    if(stopped())return false
    const params=new URLSearchParams({key:task.key,name:f.name,size:f.size,offset:pos,probe:probe?1:0,shared:task.shared?1:0})
    const controller=new AbortController()
    const timer=setTimeout(()=>controller.abort(),85000)
    let r
    try{r=await fetch('/api/upload?'+params,{method:'POST',body:probe?null:f.slice(pos,pos+2097152),signal:controller.signal})}
    finally{clearTimeout(timer)}
    if(r.status===429){await new Promise(ok=>setTimeout(ok,750));continue}
    const data=await r.json()
    if(!r.ok)throw Error(data.error||'写入失败')
    if(data.offset<0||data.offset>f.size||!Number.isSafeInteger(data.offset))throw Error('分块位置异常')
    pos=data.offset;probe=false;update(pos)
   }
   await op('delete',task.key).catch(()=>{})
   return true
  }
  return navigator.locks?navigator.locks.request('qingyu-write',run):run()
 }
 return {save:t=>op('put',t),all:()=>op('getAll'),remove:key=>op('delete',key),send}
})()
if(typeof ServiceWorkerGlobalScope!=='undefined'&&self instanceof ServiceWorkerGlobalScope){
 self.addEventListener('install',event=>event.waitUntil(self.skipWaiting()))
 self.addEventListener('activate',event=>event.waitUntil(self.clients.claim()))
 self.addEventListener('sync',event=>{
  if(event.tag!=='qingyu-manual')return
  event.waitUntil((async()=>{
   const tasks=await transfers.all()
   for(const task of tasks){
    if((await self.clients.matchAll({type:'window'})).some(c=>c.visibilityState==='visible'))return
    const still=(await transfers.all()).some(v=>v.key===task.key)
    if(still)await transfers.send(task,()=>{},()=>false)
   }
  })())
 })
}
