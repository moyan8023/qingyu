'use strict'
let taskList=[],onNAS=false,freeKB=0,folderData=null,uploadQueue=[],inProgress=false,watchTimer=0,uploadWorker=null
let shareUpload=false
function applyExtras(r){taskList=r.jobs||[];onNAS=r.lan;freeKB=r.available}
function clearPrivateViews(){
 shareUpload=false;clearGallery()
 clearTimeout(watchTimer)
 uploadQueue.forEach(t=>t.paused=true);uploadQueue=[];folderData=null;taskList=[]
 document.querySelector('#floatingUpload')?.remove()
}
function afterRender(){
 galleryRender()
 if(view==='backup'){
  if(!folderData)loadFolder(true).catch(e=>notify(e.message))
  else if(!libraryData&&!libraryBusy&&!libraryError)readLibrary().catch(e=>notify(e.message))
  paintQueue()
 }
 if(view==='jobs'&&taskList.some(j=>j.Status==='运行中')){
  clearTimeout(watchTimer);watchTimer=setTimeout(()=>{if(signed&&view==='jobs')refresh()},1300)
 }
}
const jobSymbol=t=>icon(t==='py'?'file-code':'braces',t==='py'?'blue':'gold')
function jobPage(){
 const active=taskList.filter(j=>j.Enabled).length
 const scheduled=taskList.filter(j=>j.Enabled&&j.Cron).length
 const row=j=>{
  const busy=j.Status==='运行中'
  const id=j.ID
  const status=!j.Enabled?'已禁用':j.Status
  const tone=!j.Enabled?'muted':status==='成功'?'green':busy?'blue':status==='未运行'?'muted':'gold'
  return `<div class="jobLine">
  ${btn('jobInfo:'+id,jobSymbol(j.Lang)+'<span><strong>'+esc(j.Name)+'</strong><small>'+(j.Lang==='py'?'Python 3.12':'Node.js 22')+'</small></span>','jobName inline')}
  <div>${tag(status,tone)}<small>${j.Last?dt(j.Last):'尚未执行'}</small></div>
  ${btn('jobTime:'+id,'<span>'+esc(explain(j.Cron))+'<small>'+esc(j.Cron||'未设置 Cron')+'</small></span>'+sm('pencil',14),'jobTime inline')}
  <div class="jobTools">${btn('jobToggle:'+id,'<i></i>',j.Enabled?'jobToggle enabled':'jobToggle',j.Enabled?'禁用脚本':'启用脚本')}<button data-act="jobRun:${id}" class="runJob" ${!j.Enabled||busy?'disabled':''}>${sm('play',15)}运行</button>${tool('jobInfo:'+id,'logs','运行记录')}${tool('jobDelete:'+id,'trash-2','删除脚本')}</div></div>`
 }
 return `<section class="card flush jobCard"><div class="workTop"><div><h2>我的脚本 <em>${taskList.length}</em></h2><small>启用 ${active} 项　·　定时 ${scheduled} 项　·　北京时间</small></div>
 ${action('jobImport','导入脚本','plus')}</div>
 <div class="jobLine jobHead"><span>脚本 / 类型</span><span>状态 / 上次执行</span><span>执行计划</span><span>操作</span></div>
 ${taskList.map(row).join('')||empty('选择本机的 .py 或 .js 文件开始')}</section>
 <div class="workNote">${sm('shield-check',18)}<span>仅导入自己信任的脚本。导入后默认禁用，启用后可手动运行或设置五段 Cron。一次只运行一个脚本，最长 120 秒。</span></div>`
}
function showSchedule(j){
 pop('设置执行计划',`<div class="inline intro">${jobSymbol(j.Lang)}<strong>${esc(j.Name)}</strong></div>
 <label class="field">常用时间<select id="planSelect">${[...presets,['自定义计划','custom']].map(([title,k])=>option(k,title,k===j.Cron||k==='custom'&&!presets.some(v=>v[1]===j.Cron))).join('')}</select></label>
 <label class="field">Cron 表达式<input id="cronText" maxlength="100" placeholder="留空为仅手动" value="${esc(j.Cron)}"></label><small>分　时　日　月　星期　·　北京时间</small><div id="upcoming"></div>`+formActions('保存计划','jobSave:'+j.ID))
 const preview=()=>{
  const exp=$('#cronText').value.trim()
  try{$('#upcoming').innerHTML=exp?'<strong>接下来三次执行</strong>'+nextRuns(exp).map(t=>'<small>'+dt(t/1000,true)+'</small>').join(''):msg('只在点击运行时执行。')}
  catch(e){$('#upcoming').textContent=e.message}
 }
 $('#planSelect').onchange=e=>{const k=e.target.value;if(k!=='custom')$('#cronText').value=k;preview()}
 $('#cronText').oninput=()=>{$('#planSelect').value='custom';preview()}
 preview()
}
async function editJob(actionName,ID,more={}){
 taskList=await api('jobs',{Action:actionName,ID,...more});rev++
 modal.close();render()
}
async function extraAction(a,id){
 const j=taskList.find(v=>v.ID===id)
 if(a==='jobImport'){
  const input=document.createElement('input');input.type='file';input.accept='.py,.js'
  input.onchange=async()=>{
   const f=input.files[0];if(!f)return
   try{
    if(!/\.(py|js)$/i.test(f.name)||!f.size||f.size>262144)throw Error('请选择 256 KB 以内的 Python 或 JavaScript 脚本')
    const source=new TextDecoder('utf-8',{fatal:true}).decode(await f.arrayBuffer())
    await editJob('import','',{Name:f.name,Source:source});notify('已导入，确认脚本来源后再启用')
   }catch(e){notify(e.message)}
  };input.click();return
 }
 if(a==='jobToggle')return editJob('enable',id,{Enabled:!j.Enabled})
 if(a==='jobRun'){await editJob('run',id);notify('已提交到服务器执行');return}
 if(a==='jobDelete')return pop('删除脚本？',msg('将删除面板内的「'+esc(j.Name)+'」及其计划。电脑上的原文件保留。')+formActions('确认删除','jobRemove:'+id,'trash-2',true))
 if(a==='jobRemove')return editJob('delete',id)
 if(a==='jobTime')return showSchedule(j)
 if(a==='jobSave'){
  const Cron=$('#cronText').value.trim();if(Cron)nextRuns(Cron)
  return editJob('schedule',id,{Cron})
 }
 if(a==='jobInfo'){
  const info=await api('jobs',{Action:'info',ID:id})
  const v=info.item
  return pop(esc(v.Name),pair('当前状态',esc(v.Status))+pair('上次运行',dt(v.Last,true))+pair('耗时',v.Last?v.Duration+' ms':'—')+pair('定时计划',esc(v.Cron||'仅手动'))+'<h3>最近输出</h3><pre class="jobLog">'+esc(v.Output||'暂无输出')+'</pre><details class="jobCode"><summary>查看源文件</summary><pre class="jobLog">'+esc(info.source)+'</pre></details>')
 }
 if(a==='fileTarget'){
  shareUpload=id==='shared'
  render();return
 }
 if(a==='filePaths'){
  if(!folderData)return
  const dirs=(part)=>['Z','Y'].map(d=>'<code>'+esc(d+':\\Qingyu\\'+part)+'</code>').join('')
  return pop('映射盘目录','<div class="mappingGuide"><strong>家庭共享</strong><p>将文件或整个文件夹复制到任一目录，所有已登录设备都可以浏览。网页共享上传的照片存入 Z 盘，视频和资料存入 Y 盘。</p>'+dirs('共享')+
   '<strong>本机专属</strong><p>只有当前浏览器能在网页中查看此目录。已有的映射盘访问权限保持不变。</p>'+dirs(folderData.ID)+
   '<p>复制完成或移动文件后，点「刷新映射盘」。网页只更新索引，不会移动、删除或重复复制文件。</p></div>'+action('fileRefresh','刷新映射盘','refresh-cw'))
 }
 if(a==='filePick'){
  const el=document.createElement('input');el.type='file';el.multiple=true
  if(id==='media')el.accept='image/*,video/*,.heic,.mov,.mkv'
  el.onchange=()=>enqueue(Array.from(el.files)).catch(e=>notify(e.message))
  el.click();return
 }
 if(a==='fileRetry'){
  const t=uploadQueue.find(t=>t.key===id)
  if(t){t.paused=false;t.err='';await persistTask(t);pump();paintQueue()}return
 }
 if(a==='filePause'){
  const t=uploadQueue.find(t=>t.key===id)
  if(t){t.paused=true;await transfers.remove(t.key).catch(()=>{});paintQueue()}return
 }
 if(a==='fileClear'){uploadQueue=uploadQueue.filter(v=>!v.done);paintQueue();return}
 if(a==='fileLabel'){
  pop('当前设备',pair('专属目录',esc(folderData.ID))+'<label class="field">设备名称<input id="deviceLabel" maxlength="24" value="'+esc(folderData.Label)+'"></label>'+msg('名称仅用于标记这台设备，不会改动已上传文件的路径。')+formActions('保存','fileRename'));return
 }
 if(a==='fileRename'){folderData=await api('files',{Label:$('#deviceLabel').value});modal.close();render();return}
 if(a==='fileRefresh'){if(modal.open)modal.close();if(!folderData)await loadFolder(true);return readLibrary(true)}
}
function backupPage(){
 const f=folderData
 return `<section class="card sendCard">
 <div class="sendHero">${icon('cloud-upload','blue')}<h2>把文件备份到家里</h2>
 <p>手机多选照片和视频，电脑也可以直接拖入文件</p>
 <div class="sendButtons">${action('filePick:media','照片和视频','images')}${action('filePick:any','选择文件','file-up','secondary')}</div></div>
 <div class="sendWhere">${f?btn('fileLabel',sm('smartphone',17)+esc(f.Label)+' · '+esc(f.ID.slice(-8))+sm('pencil',14),'inline'):'正在读取设备…'}
 <div class="uploadTarget">保存到 ${segments('fileTarget',[['mine','本机专属'],['shared','家庭共享']],shareUpload?'shared':'mine')}</div></div>
 ${shareUpload?'<div class="sharedHint">本次选择的文件将保存到「共享」下的设备目录，其他已登录设备也能查看。</div>':''}</section>
 <div class="diskGuide">${sm('folder-open',17)}<span>电脑复制到 <b>Y:\\Qingyu\\共享</b> 或 <b>Z:\\Qingyu\\共享</b> 后，点「刷新映射盘」。</span>${btn('filePaths','查看路径','more')}</div>
 <div id="queue"></div>
 <section class="card flush backupLibrary" id="library"></section>
 <div class="workNote">${sm('shield-check',18)}<span>网页按浏览器区分专属目录。映射盘沿用原有共享权限。</span></div>`
}
let folderLoading=false
async function loadFolder(restore=false){
 if(folderLoading||!signed)return
 folderLoading=true
 try{
  const res=await api('files')
  if(!signed)return
  setFolderData(res)
  if(restore){
   const records=await transfers.all().catch(()=>[])
   if(!signed)return
   for(const r of records)if(r.owner===res.ID&&!uploadQueue.some(v=>v.key===r.key))uploadQueue.push({...r,pos:0,stored:true})
   if('serviceWorker' in navigator&&window.isSecureContext)navigator.serviceWorker.register('/transfer.js').then(reg=>{uploadWorker=reg}).catch(()=>{})
  }
  if(!restore)libraryData=null
  if(view==='backup'&&!modal.open)render()
  if(restore)pump()
 }finally{folderLoading=false}
}
async function persistTask(t){
 try{
  const {file,key,owner,shared}=t
  await transfers.save({file,key,owner,shared});t.stored=true
  if(uploadWorker?.sync)uploadWorker.sync.register('qingyu-manual').catch(()=>{})
 }catch{t.stored=false}
}
function randomKey(){return Array.from(crypto.getRandomValues(new Uint8Array(16)),x=>x.toString(16).padStart(2,'0')).join('')}
async function enqueue(files){
 const shared=shareUpload
 if(!folderData)await loadFolder(true)
 if(!folderData)throw Error('请等待读取设备目录后再试')
 for(const file of files){
  if(!signed)return
  if(!file.size){notify('已跳过空文件');continue}
  let mapkey=''
  if(crypto.subtle){
   const text=[folderData.ID,file.name,file.size,file.lastModified].join('|')+(shared?'|shared':'')
   const sample=new Blob([text,file.slice(0,65536),file.slice(Math.max(file.size-65536,0))])
   mapkey='qy-pending-'+Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',await sample.arrayBuffer())),v=>v.toString(16).padStart(2,'0')).join('')
  }
  const key=mapkey&&localStorage.getItem(mapkey)||randomKey()
  const old=uploadQueue.find(v=>v.key===key)
  if(old){old.paused=false;old.err='';old.file=file;await persistTask(old);continue}
  if(mapkey)localStorage.setItem(mapkey,key)
  const t={key,owner:folderData.ID,file,shared,pos:0,mapkey,preparing:true}
  uploadQueue.push(t);paintQueue()
  await persistTask(t);t.preparing=false;pump()
 }
 pump()
}
function pauseAll(){
 for(const t of uploadQueue)if(!t.done){t.paused=true;transfers.remove(t.key).catch(()=>{})}
}
async function pump(){
 if(inProgress||!signed)return
 inProgress=true
 try{
  while(signed){
   const t=uploadQueue.find(t=>!t.done&&!t.paused&&!t.preparing&&!t.err)
   if(!t)break
   t.active=true;paintQueue()
   try{
    t.done=await transfers.send(t,pos=>{t.pos=pos;paintQueue()},()=>!signed||t.paused)
    if(t.done){
     if(t.mapkey)localStorage.removeItem(t.mapkey)
     else for(const key of Object.keys(localStorage))if(key.startsWith('qy-pending-')&&localStorage.getItem(key)===t.key)localStorage.removeItem(key)
     t.title=t.file.name;t.total=t.file.size;t.file=null
     if(signed)libraryDirty=true
    }
   }catch(e){t.err=e.message==='Failed to fetch'?'网络中断，可继续':e.message}
   finally{t.active=false;paintQueue()}
  }
 }finally{inProgress=false;paintQueue();if(libraryDirty&&signed&&!libraryBusy)refreshUploads().catch(e=>notify(e.message))}
}
function paintQueue(){
 const pending=uploadQueue.filter(v=>!v.done)
 const wrap=document.querySelector('#queue')
 if(wrap){
  const rows=[...pending,...uploadQueue.filter(v=>v.done).slice(-3)]
  wrap.innerHTML=rows.length?`<section class="card flush queueCard"><div class="workTop"><h2>上传队列 · ${pending.length} 项待完成</h2>${btn('fileClear','清除已完成','more')}</div>
  <small>切换面板页面可以继续上传。系统暂停浏览器后，返回本页可续传。请勿清除浏览器数据。</small>`+rows.map(t=>{
   const pct=Math.floor(100*t.pos/(t.file?.size||t.total))
   const note=t.done?'已完成':t.err|| (t.paused?'已暂停':t.preparing?'准备中':t.active?'上传中':'等待上传')
   return `<div class="uploadRow">${icon(t.done?'check':'file-up',t.done?'teal':'blue')}<div><strong>${esc(t.title||t.file.name)}</strong>${track(pct)}<small>${t.shared?'家庭共享':'本机专属'} · ${esc(note)}　${pct}% · ${bytes(t.pos)} / ${bytes(t.total||t.file.size)}${!t.stored&&!t.done?' · 请保留标签页':''}</small></div>${t.done?'':t.paused||t.err?tool('fileRetry:'+t.key,'play','继续'):tool('filePause:'+t.key,'pause','暂停')}</div>`
  }).join('')+'</section>':''
 }
 document.querySelector('#floatingUpload')?.remove()
 if(signed&&pending.length&&view!=='backup')document.body.insertAdjacentHTML('beforeend','<div id="floatingUpload">'+btn('nav:backup',sm('cloud-upload')+'上传队列 · '+pending.length,'primary')+'</div>')
}
document.addEventListener('dragover',e=>{if(signed&&view==='backup')e.preventDefault()})
document.addEventListener('drop',e=>{if(signed&&view==='backup'){e.preventDefault();enqueue(Array.from(e.dataTransfer.files)).catch(e=>notify(e.message))}})
function resumeQueue(){
 if(!signed)return
  for(const t of uploadQueue)if(!t.paused&&!t.done)t.err=''
 pump()
}
window.addEventListener('online',resumeQueue)
document.addEventListener('visibilitychange',()=>{if(!document.hidden)resumeQueue()})
