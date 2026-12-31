'use strict'
let layoutMode='tiles',galleryType='全部',picked=new Map(),displaying=24,choosing=false
let observer,thumbJobs=[],preparingCover=false,coverRev=0,activeVideo=null,activeController=null
const coverURLs=new Set()
const tileTypes=['全部','照片','视频','资料']
const mediaType=x=>x.Category==='照片'?'image':x.Category==='视频'?'film':'file-text'
const assetURL=(api,x)=>'/api/'+api+'?key='+encodeURIComponent(x.Key)+'&page='+(x.Page||0)
let libraryData=null,libraryBusy=false,libraryError='',libraryDirty=false,libraryRevision=0
const defaultFilter=()=>({scope:'all',folder:'',day:'',oldest:false})
let libraryFilter=defaultFilter()
function setFolderData(data){
 if(folderData&&folderData.ID!==data.ID)clearGallery()
 folderData=data
}
function galleryItems(){return libraryData?.Files||[]}
function locationText(x){
 return x.Drive+':\\Qingyu\\'+(x.Shared?'共享':folderData.ID)+(x.Directory?'\\'+x.Directory.replaceAll('/','\\'):'')+'\\'+x.File
}
async function refreshUploads(){
 libraryDirty=false
 if(view!=='backup'||!signed){libraryData=null;return}
 await readLibrary()
}
async function readLibrary(refresh=false,more=false){
 if(!signed||!folderData)return
 if(libraryBusy){if(refresh)notify('正在读取备份库，请稍候');return}
 const version=++libraryRevision
 libraryBusy=true;libraryError=''
 if(refresh){picked.clear();choosing=false}
 galleryRender()
 try{
  const data=await api('library',{...libraryFilter,category:galleryType==='全部'?'':galleryType,refresh,cursor:more?libraryData?.Cursor||'':''})
  if(!signed||version!==libraryRevision)return
  if(more){
   const seen=new Set(galleryItems().map(f=>f.Key))
   data.Files=[...galleryItems(),...data.Files.filter(f=>!seen.has(f.Key))]
   displaying+=24
  }else displaying=24
  libraryData=data
  if(refresh)notify('已更新映射盘索引，当前筛选共 '+data.Total+' 项')
 }catch(e){if(version===libraryRevision){libraryError=e.message;notify(e.message)}}
 finally{
  if(version===libraryRevision){
   libraryBusy=false;galleryRender()
   if(libraryDirty&&!inProgress)refreshUploads().catch(e=>notify(e.message))
  }
 }
}
function libraryTools(){
 const f=libraryFilter,data=libraryData
 const choice=(key,label)=>option(key,label,key===f.scope)
 const dirs=Object.entries(data?.Folders||{})
 const devices=data?.Devices||[]
 const active=f.scope!=='all'||f.day||f.folder||f.oldest||galleryType!=='全部'
 return `<div class="diskFilters">
  <label>设备与来源<select id="diskScope" aria-label="设备与来源">${choice('all','本机与共享')+choice('mine','本机 · '+folderData.Label)+choice('shared','家庭共享')+devices.map(k=>choice(k,(data.DeviceLabels?.[k]||'共享')+' · '+k.slice(-8))).join('')+(f.scope.startsWith('设备-')&&!devices.includes(f.scope)?choice(f.scope,'已移走的设备'): '')}</select></label>
  <label>文件夹<select id="diskFolder" aria-label="文件夹">${option('','全部文件夹',!f.folder)+dirs.map(([k,v])=>option(k,v,k===f.folder)).join('')+(f.folder&&!dirs.some(([k])=>k===f.folder)?option(f.folder,'原文件夹已移走',true):'')}</select></label>
  <label>修改日期<input type="date" id="diskDay" aria-label="修改日期" value="${esc(f.day)}"></label>
  <label>排列顺序<select id="diskOrder" aria-label="排列顺序">${option('new','最新优先',!f.oldest)+option('old','最早优先',f.oldest)}</select></label>
  </div>
  <div class="libraryFilter">${segments('galFilter',tileTypes.map(k=>[k,k]),galleryType)}${active?btn('galReset','清除筛选','more'):''}</div>`
}
function releaseMedia(){
 coverRev++;observer?.disconnect();thumbJobs=[];activeController?.abort()
 for(const url of coverURLs)URL.revokeObjectURL(url)
 coverURLs.clear()
}
function clearGallery(){releaseMedia();picked.clear();libraryRevision++;libraryData=null;libraryBusy=false;libraryError='';libraryDirty=false;libraryFilter=defaultFilter();choosing=false;galleryType='全部';displaying=24;stopPlayer()}
function galleryRender(){
 releaseMedia()
 if(view!=='backup'||!folderData)return
 const el=$('#library');if(!el)return
 const items=galleryItems(),visible=items.slice(0,displaying),more=items.length>displaying||libraryData?.Cursor
 const status=libraryBusy?'正在读取文件…':libraryData?'上次扫描 '+dt(libraryData.Scanned,true).slice(5,16):'正在打开…'
 el.innerHTML=`<div class="workTop libraryTop"><div><h2>备份库 <em>${libraryData?.Total??'—'}</em></h2><small>${status}</small></div>
 <div class="libraryControls">${action('fileRefresh','刷新映射盘','refresh-cw','secondary syncDisk')}${btn('galMode',sm(layoutMode==='tiles'?'logs':'layout-grid',17), 'tool',layoutMode==='tiles'?'列表浏览':'瀑布流浏览')}${btn('galChoose',choosing?'取消选择':'批量选择',choosing?'lightbtn':'secondary')}</div></div>
 ${libraryTools()}
 ${libraryError?msg(esc(libraryError),'circle-alert'):''}
 ${libraryData?.Skipped?msg('有 '+libraryData.Skipped+' 项因路径过深、过长或读取失败而跳过。'):''}
 ${libraryData?.Limited?msg('文件夹筛选列出前 256 项，完整内容仍可按日期和类型查看。'):''}
 <div id="selection"></div>
 ${!visible.length?empty(libraryBusy?'正在读取备份库…':libraryError?'请重新刷新映射盘':'暂无匹配文件，复制完成后请点「刷新映射盘」'):`<div class="mediaGrid ${layoutMode} ${visible.length<=4?'shortGrid':''}">${visible.map(mediaCard).join('')}</div>`}
 ${more?'<div class="loadMore">'+btn('galMore','加载更多'+sm('chevron-down',15),'secondary')+'</div>':''}`
 const change=(key,value)=>{
  if(libraryBusy)return
  libraryFilter[key]=value
  if(key==='scope')libraryFilter.folder=''
  readLibrary()
 }
 $('#diskScope').onchange=e=>change('scope',e.target.value)
 $('#diskFolder').onchange=e=>change('folder',e.target.value)
 $('#diskDay').onchange=e=>change('day',e.target.value)
 $('#diskOrder').onchange=e=>change('oldest',e.target.value==='old')
 if(libraryBusy){
  el.querySelectorAll('button,select,input').forEach(b=>b.disabled=true)
  return
 }
 paintSelection()
 observer=new IntersectionObserver(entries=>{
  for(const ent of entries){
   if(!ent.isIntersecting)continue
   const tile=ent.target;observer.unobserve(tile)
   const x=visible.find(i=>i.Key===tile.dataset.key)
   if(x&&x.Category!=='资料')thumbJobs.push({tile,x,rev:coverRev})
  }
  fillCovers()
 },{rootMargin:'160px 0px'})
 el.querySelectorAll('.tiles .mediaCard').forEach(v=>observer.observe(v))
}
function mediaCard(x){
 const checked=picked.has(x.Key)
 const main=btn('galOpen:'+x.Key,`<div class="tileImage">${icon(mediaType(x),'blue')}<small>${x.Category==='资料'?esc(x.Name.split('.').at(-1).toUpperCase().slice(0,9)):'预览'}</small>${x.Category==='视频'?'<i class="playChip">'+sm('play',13)+'<span>视频</span></i>':''}</div>
 <div class="tileText"><strong title="${esc(x.Name)}">${esc(x.Name)}</strong><small>${dt(x.Time).slice(0,5)} · ${bytes(x.Size)}</small><small class="itemSource" title="${esc(locationText(x))}">${x.Shared?'共享':'本机'} · ${x.Drive}:/${esc(x.Directory||'根目录')}</small></div>`,'tileOpen')
 return `<article class="mediaCard ${checked?'isPicked':''}" data-key="${x.Key}">
 ${main}${choosing?btn('galPick:'+x.Key,sm('check',15),'tilePick','选择文件'):`<a class="tileSave" href="${assetURL('download',x)}" download aria-label="下载原件" title="下载原件">${sm('download',16)}</a>`}
 </article>`
}
function paintSelection(){
 const target=$('#selection');if(!target)return
 const selected=[...picked.values()],total=selected.reduce((sum,x)=>sum+x.Size,0)
 const visible=galleryItems().slice(0,displaying)
 const every=visible.length&&visible.every(x=>picked.has(x.Key))
 target.innerHTML=choosing?`<div class="selectStrip">${btn('galAll',every?'取消本页':'全选本页','more')}<span>${selected.length} 项 · ${bytes(total)}</span><button class="primary" data-act="galZip" ${selected.length?'':'disabled'}>${sm('download',16)} 下载 ZIP</button></div>`:''
 document.querySelectorAll('.mediaCard').forEach(tile=>{
  const marked=picked.has(tile.dataset.key)
  tile.classList.toggle('isPicked',marked);tile.querySelector('.tilePick')?.setAttribute('aria-pressed',String(marked))
 })
}
function pickOne(x){
 if(picked.has(x.Key))picked.delete(x.Key)
 else if(picked.size<100)picked.set(x.Key,x)
 else notify('一次最多选择 100 项')
 paintSelection()
}
async function galleryAction(a,id){
 if(a==='galManage')return showManagement(id)
 if(a==='galConfirm')return pop('停止 Arcane？',msg('请先结束 Arcane 里的维护操作。停止管理界面可释放内存，轻屿、家庭网络与硬盘共享会继续运行。')+formActions('停止管理界面','galManage:stop','power',true))
 if(a==='galChoose'){choosing=!choosing;picked.clear();galleryRender();return}
 if(a==='galMode'){layoutMode=layoutMode==='tiles'?'rows':'tiles';galleryRender();return}
 if(a==='galFilter'){galleryType=id;return readLibrary()}
 if(a==='galReset'){galleryType='全部';libraryFilter=defaultFilter();return readLibrary()}
 const items=galleryItems(),x=items.find(v=>v.Key===id)
 if(a==='galMore'){
  if(items.length<=displaying&&libraryData?.Cursor)return readLibrary(false,true)
  displaying+=24;galleryRender();return
 }
 if(a==='galPick'||a==='galOpen'&&choosing){if(x)pickOne(x);return}
 if(a==='galOpen'&&x)return showMedia(x)
 if(a==='galAll'){
  const page=items.slice(0,displaying)
  if(page.every(v=>picked.has(v.Key)))page.forEach(v=>picked.delete(v.Key))
  else for(const v of page){if(picked.size>=100){notify('每批最多 100 项');break}picked.set(v.Key,v)}
  paintSelection();return
 }
 if(a==='galZip'&&picked.size){
  const address='/api/package?items='+[...picked.values()].map(v=>(v.Page||0)+'.'+v.Key).join(',')
  const check=await fetch(address,{method:'HEAD',cache:'no-store'})
  if(!check.ok){if(check.status===401)return login(false);throw Error(check.status===429?'已有批量下载，请稍候':'原件已移动或列表已变化，请刷新后重选')}
  const link=document.createElement('a');link.href=address;link.download='轻屿备份.zip'
  document.body.appendChild(link);link.click();link.remove();notify('已提交下载，可在浏览器下载记录查看')
 }
}
function stopPlayer(){
 if(activeVideo){activeVideo.pause();activeVideo.removeAttribute('src');activeVideo.load();activeVideo=null}
}
function showMedia(x){
 stopPlayer()
 const media=x.Category!=='资料'
 const list=galleryItems(),i=list.findIndex(v=>v.Key===x.Key)
 const move=(i,ic,label)=>list[i]?tool('galOpen:'+list[i].Key,ic,label):''
 pop(esc(x.Name),`<div class="pictureViewer">${!media?icon('file-text','blue'):x.Category==='照片'?'<img alt="照片预览">':'<video controls playsinline preload="metadata"></video>'}</div>
 <div class="viewerMeta"><small>${dt(x.Time,true)}　·　${bytes(x.Size)}</small><div>${move(i-1,'chevron-left','上一项')}${i+1} / ${list.length}${move(i+1,'chevron-right','下一项')}</div></div>
 <div class="itemPath">${esc(locationText(x))}</div>
 <div class="actions"><a href="${assetURL('download',x)}" class="primary" download>${sm('download',17)} 下载原件</a></div>`,'mediaDialog')
 const node=modal.querySelector('.pictureViewer img,.pictureViewer video')
 if(node){
  node.onerror=()=>{if(node.hasAttribute('src'))node.parentElement.innerHTML='<p>浏览器无法预览该格式或文件已移动，请尝试下载原件。</p>'}
  if(node.tagName==='VIDEO')activeVideo=node
  node.src=assetURL('preview',x)
 }
 modal.onclose=()=>{stopPlayer();modal.onclose=null}
}
async function fillCovers(){
 if(preparingCover)return
 preparingCover=true
 try{
  while(thumbJobs.length){
   const {x,tile,rev}=thumbJobs.shift()
   if(!tile.isConnected||rev!==coverRev)continue
   const frame=tile.querySelector('.tileImage')
   const ctrl=new AbortController()
   activeController=ctrl
   const timeout=setTimeout(()=>ctrl.abort(),15500)
   try{
    const url=assetURL('thumb',x)
    const cached=await fetch(url,{signal:ctrl.signal})
    if(!cached.ok)throw Error('cover')
    const fresh=cached.status===204
    const blob=fresh?await makeCover(x,ctrl.signal):await cached.blob()
    if(!tile.isConnected||rev!==coverRev||!blob)continue
    const img=new Image();img.alt='';img.src=URL.createObjectURL(blob);coverURLs.add(img.src);img.decoding='async'
    frame.prepend(img);frame.classList.add('hasThumb')
    if(fresh&&blob.size<=98304)await fetch(url,{method:'POST',body:blob,signal:ctrl.signal})
   }catch{if(tile.isConnected)frame.querySelector('small').textContent='查看原件'}
   finally{clearTimeout(timeout);activeController=null}
  }
 }finally{preparingCover=false}
}
async function makeCover(x,signal){
 if(signal.aborted)throw Error('stopped')
 const video=x.Category==='视频'
 const node=video?document.createElement('video'):new Image()
 if(video){node.playsInline=true;node.preload='auto';node.muted=true}
 try{
  await new Promise((resolve,reject)=>{
   signal.addEventListener('abort',()=>reject(Error('stopped')),{once:true})
   node.onerror=()=>reject(Error('unsupported'))
   if(video){
    node.onloadedmetadata=()=>{if(Number.isFinite(node.duration)&&node.duration>.2)node.currentTime=Math.min(.65,node.duration/5)}
    node.onloadeddata=()=>{if(!node.seeking)resolve()};node.onseeked=resolve
   }else node.onload=resolve
   node.src=assetURL('preview',x)
  })
  const w=video?node.videoWidth:node.naturalWidth,h=video?node.videoHeight:node.naturalHeight
  if(!w||!h)throw Error('format')
  const scale=Math.min(1,440/Math.max(w,h)),canvas=document.createElement('canvas')
  canvas.width=Math.max(1,Math.round(w*scale));canvas.height=Math.max(1,Math.round(h*scale))
  canvas.getContext('2d').drawImage(node,0,0,canvas.width,canvas.height)
  const blob=await new Promise(ok=>canvas.toBlob(ok,'image/jpeg',.76))
  canvas.width=canvas.height=1
  return blob
 }finally{
  node.onerror=node.onload=node.onloadeddata=node.onseeked=node.onloadedmetadata=null
  node.removeAttribute('src');if(video)node.load()
 }
}
function wholeMemory(){
 const m=D.SystemMemory;if(!m?.MemTotal)return ''
 const usable=m.MemAvailable,total=m.MemTotal,swap=m.SwapTotal-m.SwapFree,ratio=Math.round(100*usable/total)
 const mb=n=>Math.round(n/1048576)+' MiB'
 return card('宿主机内存',`<div class="ramSummary"><div><small>系统可用</small><strong>${mb(usable)}</strong></div>
 <div><small>系统可管理总量</small><strong>${mb(total)}</strong></div><div><small>轻屿进程 · RSS</small><strong>${bytes(D.RSS)}</strong></div></div>
 <div class="availBar"><div style="width:${ratio}%"></div></div><div class="bar"><small>可用 ${ratio}%</small><small>其余 ${mb(total-usable)}</small></div>
 <div class="ramDetails">${pair('文件缓存与缓冲',mb(m.Cached+m.Buffers))}${pair('不可回收内核缓存',mb(m.SUnreclaim))}${pair('交换空间已用 / 总量',mb(swap)+' / '+mb(m.SwapTotal))}</div>
 <small>可用量含部分可回收缓存，各项不能直接相加。下方圆环为固件按标称总量报告的比例。</small>`,action('galManage:status','Arcane 管理','boxes','lightbtn'),'wholeRAM')
}
let managerBusy=false
async function showManagement(mode){
 if(managerBusy)return
 managerBusy=true
 try{
  if(mode!=='status')pop('Arcane 管理',msg('正在'+(mode==='start'?'启动':'停止')+'管理界面，请稍候…'))
  const {state}=await api('maintenance',{Action:mode,Confirm:mode!=='status'})
  if(!signed)return
  const awake=state==='running',manual=state==='manual'
  const words=manual?'按需开关未运行':awake?'运行中':'已停止'
  pop('Arcane 管理',pair('Docker 管理界面',words)+msg(manual?'没有检测到可选的 Arcane 启停服务。文件备份和脚本中心仍可使用。':awake?'管理容器时使用，刚启动时请等几秒。维护结束后可以停止，节省路由器内存。':'轻屿、定时脚本和文件备份独立运行。需要维护 Docker 时再启动 Arcane。')+
   '<div class="actions">'+(awake?action('galConfirm','停止管理界面','power','secondary'):'')+
   (manual?'':awake?'<a rel="noopener noreferrer" target="_blank" href="http://'+location.hostname+':3552/" class="primary">打开 Arcane</a>':action('galManage:start','启动 Arcane','play'))+'</div>')
 }finally{managerBusy=false}
}
