'use strict'
let D,aliases={},miNames={},signed=false,view='home',filter='all',node='all',sort='recent',range='total',search='',kind='all',only='',metric='speed',busy=false,rev=0
const units=['B','KB','MB','GB','TB']
function bytes(n){
 if(n==null||n<0||!Number.isFinite(n))return '—'
 let i=0;while(n>=1024&&i<4){n/=1024;i++}
 return (+n.toFixed(n<10&&i?2:i?1:0))+' '+units[i]
}
const rate=v=>v<0?'—':bytes(v)+'/s'
const now=()=>Math.floor(Date.now()/1000)
const dt=(t,full=false)=>t>0?localTime(t*1000).slice(full?0:5,full?19:16):'—'
function duration(sec){
 if(sec<0||!Number.isFinite(sec))return '—'
 return sec>=86400?`${Math.floor(sec/86400)} 天 ${Math.floor(sec%86400/3600)} 小时`:sec>=3600?`${Math.floor(sec/3600)} 小时 ${Math.floor(sec%3600/60)} 分`:sec>=60?`${Math.floor(sec/60)} 分钟`:'不到 1 分钟'
}
const devices=()=>D.Devices||[]
const online=d=>d.Online&&!d.Miss
const seen=()=>devices().filter(online)
const stale=()=>!!D.Error||!D.Last||now()-D.Last>D.Interval+65
const cls=d=>{
 const test=[d.Name,d.Host,d.Original,miNames[d.ID]].join(' ')
 const matches=[
 [/vacuum|扫地|robot/i,'扫地机器人','bot'],[/camera|摄像|双摄/i,'摄像机','cctv'],[/soundbox|speaker|音箱/i,'小爱音箱','speaker'],[/dishwasher|洗碗/i,'洗碗机','utensils'],[/washer|洗衣/i,'洗衣机','washing-machine'],[/aircondition|airc-|空调/i,'空调','air-vent'],[/switch|开关/i,'智能开关','toggle-right'],[/light|ledbulb|灯/i,'灯具','lightbulb'],[/sensor_gas|燃气/i,'燃气传感器','radio'],[/bedstand/i,'床头设备','house'],[/hood|油烟/i,'油烟机','air-vent'],[/waterheater|热水器/i,'热水器','house'],[/airer|晾衣/i,'晾衣机','house'],[/microwave|微波/i,'微波炉','utensils'],[/ysj-|饮水/i,'饮水机','house'],[/风扇|净化/i,'空气设备','air-vent'],[/^MiWiFi|router|路由/i,'路由器','router'],[/desktop|laptop|macbook|computer/i,'电脑','monitor'],[/ipad|xiaomi-pad/i,'平板','tablet'],[/redmi|iphone|xiaomi-\d/i,'手机','smartphone']]
 const i=matches.findIndex(([re])=>re.test(test))
 return i<0?['其他设备','network',false]:[matches[i][1],matches[i][2],!['router','monitor','tablet','smartphone'].includes(matches[i][2])]
}
function display(d){
 if(aliases[d.ID])return aliases[d.ID]
 if(miNames[d.ID])return miNames[d.ID]
 const [category,,iot]=cls(d)
 return iot&&/^[\w.-]+$/.test(d.Name)?category+(devices().filter(e=>cls(e)[0]===category).length>1?' · '+(d.Tail||d.ID.slice(-4)).toUpperCase():''):d.Name
}
const find=id=>devices().find(d=>d.ID===id)
const deviceIcon=d=>icon(cls(d)[1],cls(d)[2]?'blue':'violet')
function amount(d,r=range){
 if(r==='total')return {up:d.Up,down:d.Down,seconds:0,total:d.Up>=0&&d.Down>=0?d.Up+d.Down:-1}
 const min=Math.floor(now()/3600)-(r==='day'?23:167)
 const rows=(d.Hours||[]).filter(b=>b.Hour>=min)
 if(!rows.length)return {up:-1,down:-1,total:-1,seconds:0}
 return rows.reduce((a,b)=>({up:a.up+b.Up,down:a.down+b.Down,total:a.total+b.Up+b.Down,seconds:a.seconds+b.Seconds}),{up:0,down:0,total:0,seconds:0})
}
async function api(path,body){
 const resp=await fetch('/api/'+path,{cache:'no-store',...(body!==undefined?{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}:{})})
 const result=await resp.json()
 if(!resp.ok){if(resp.status===401&&path!=='login')login(false);throw Error(result.error||'请稍后再试')}
 return result
}
function login(setup){
 clearPrivateViews();signed=false;rev++;D=null;aliases={};miNames={};modal.close();modal.innerHTML=''
 $('#notice').className='';$('#notice').textContent='';history.replaceState(null,'','#'+(nav.some(n=>n[0]===location.hash.slice(1))?location.hash.slice(1):'home'));document.title='登录 · 轻屿'
 document.body.classList.add('guest')
 $('#app').innerHTML=`<main class="landing"><div class="loginArt"></div>
 <div class="brandLine">${brand}<span>家庭 NAS</span></div>
 <form id="entry" class="loginForm">
 <h1>${setup?'设置轻屿密码':'欢迎回来'}</h1>
 <p>${setup?'首次使用，请为本机管理员创建独立密码。':'登录轻屿，管理你的家庭设备。'}</p>
 <label>账号<div class="entryInput">${sm('user-round',19)}<input readonly value="admin" autocomplete="username" aria-label="账号"></div></label>
 <label>登录密码<div class="entryInput">${sm('lock-keyhole',19)}<input id="pw" type="password" autocomplete="${setup?'new-password':'current-password'}" placeholder="${setup?'至少 10 个字符，请勿复用路由器密码':'请输入轻屿密码'}" required maxlength="128"><button type="button" id="eye" title="显示密码">${sm('scan-line',19)}</button></div></label>
 ${setup?`<label>确认密码<div class="entryInput">${sm('shield-check',19)}<input id="pw2" type="password" autocomplete="new-password" placeholder="再输入一次密码" required maxlength="128"></div></label>`:''}
 <div id="authError" role="alert"></div><button class="primary" id="submit">${setup?'创建并进入':'登录'}${sm('arrow-right',17)}</button>
 <div class="entryfoot">${sm('shield-check',16)}家庭局域网　·　12 小时后重新登录</div>
 </form><div class="credit">轻屿　/　家庭 NAS</div></main>`
 $('#eye').onclick=()=>{const el=$('#pw');el.type=el.type==='text'?'password':'text';$('#eye').title=el.type==='text'?'隐藏密码':'显示密码'}
 $('#entry').onsubmit=async e=>{
  e.preventDefault();const password=$('#pw').value
  if(setup&&password!==$('#pw2').value){$('#authError').textContent='两次输入的密码不同';return}
  $('#submit').disabled=true;$('#authError').textContent=''
  try{await api('login',{password,setup});await enter()}catch(e){if($('#submit')){$('#authError').textContent=e.message;$('#submit').disabled=false}else notify(e.message)}
 }
}
const nav=[['home','layout-grid','首页'],['jobs','square-terminal','脚本中心'],['backup','cloud-upload','文件备份'],['iot','radio','网络设备'],['resources','cpu','资源监控'],['logs','logs','日志中心']]
function gotoPage(name){
 view=nav.some(n=>n[0]===name)?name:'home'
 search='';filter='all';node='all';kind='all';only='';modal.close()
 if(location.hash!=='#'+view)history.pushState(null,'','#'+view)
 render();window.scrollTo(0,0)
}
async function enter(){
 const res=await api('data');applyExtras(res);D=res.data;aliases=res.aliases||{};miNames=res.miNames||{};signed=true;rev++
 document.body.classList.remove('guest')
 gotoPage(location.hash.slice(1))
 if(view!=='backup')transfers.all().then(rows=>{if(signed&&rows.length&&!folderData)loadFolder(true).catch(()=>{})}).catch(()=>{})
}
async function refresh(manual=false){
 if(!signed||busy||(!manual&&view==='backup'))return
 busy=true;const version=rev
 try{
  const res=await api('data')
  if(!signed||version!==rev)return
  applyExtras(res);D=res.data;aliases=res.aliases||{};miNames=res.miNames||{}
  if(!modal.open&&document.activeElement?.tagName!=='INPUT'&&view!=='backup')render()
  if(manual)notify('已读取最近一次采样，不增加路由器请求')
 }catch(e){notify(e.message)}finally{busy=false}
}
const collecting=()=>Boolean(D.Main.Name)
const mesh=()=>Boolean(D.Leaf.Name)
const noRouter=()=>msg('路由器采集未启用。请按部署指南中的「更改路由器」配置。文件和脚本功能可独立使用。')
const graphOptions=[['speed','网络速率'],['mem','内存'],['cpu','CPU']]
function chart(mode=metric){
 const vals=mode==='speed'?['Down','Up']:mode==='mem'?(mesh()?['LeafMem','MainMem']:['MainMem']):['CPU']
 const names=mode==='speed'?['下行','上行']:mode==='mem'?(mesh()?[esc(D.Leaf.Name),esc(D.Main.Name)]:[esc(D.Main.Name)]):[esc(D.Leaf.Name||D.Main.Name)]
 const points=(D.Trend||[]).filter(p=>p.T>now()-3600)
 const data=points.flatMap(p=>vals.map(k=>p[k])).filter(n=>n>=0)
 if(!data.length)return empty('等候本轮有效采样')
 const unit=n=>mode==='speed'?rate(n):n+(mode==='mem'?' MB':'%')
 const max=mode==='speed'?Math.max(1024,Math.ceil(Math.max(...data)*1.12)):mode==='mem'?1024:100
 const last=points.at(-1),end=last.T,begin=Math.min(end-600,points[0].T),colors=['#386ff0','#16b99d']
 const xy=(p,k)=>[(p.T-begin)*900/(end-begin),144-140*p[k]/max]
 const round=x=>Math.round(100*x)/100
 const lines=vals.map((k,j)=>{
  const parts=[];let current=[],prev=0
  for(const p of points){if(p[k]<0||p.T-prev>D.Interval+60){if(current.length)parts.push(current);current=[]}
   if(p[k]>=0)current.push(xy(p,k));prev=p.T}
  if(current.length)parts.push(current)
  return parts.map(seg=>{
    const d='M'+seg.map(pair=>pair.map(round).join(' ')).join(' L')
    return `<path d="${d} L${seg.at(-1)[0]} 144 L${seg[0][0]} 144 Z" fill="url(#grad${j})"/><path d="${d}" stroke="${colors[j]}" fill="none" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>`+seg.map(([x,y])=>`<circle cx="${x}" cy="${y}" r="3.6" fill="${colors[j]}" stroke="white" stroke-width="1.3"/>`).join('')
  }).join('')
 }).join('')
 return `<div class="legend">${vals.map((k,i)=>`<span><i style="background:${colors[i]}"></i>${names[i]}　<strong>${last[k]>=0?unit(last[k]):'—'}</strong></span>`).join('')}<small>${points.length} 个采样点</small></div>
 <div class="graphs"><div class="ticks">${[1,.75,.5,.25,0].map(f=>`<span>${unit(Math.round(f*max))}</span>`).join('')}</div>
 <div class="plotter"><svg viewBox="0 0 900 150" preserveAspectRatio="none" role="img" aria-label="最近一小时采样"><defs>${colors.map((c,i)=>`<linearGradient id="grad${i}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${c}" stop-opacity=".2"/><stop offset="100%" stop-color="${c}" stop-opacity="0"/></linearGradient>`).join('')}</defs>${lines}</svg>
 ${points.map(p=>`<div class="hit" data-tooltip="${dt(p,true).slice(-8)}　${vals.map((k,i)=>names[i]+' '+(p[k]<0?'—':unit(p[k]))).join('　')}" style="left:${xy(p,vals[0])[0]/9}%;width:${Math.min(20,100*D.Interval/(end-begin))}%"></div>`).join('')}</div>
 <div class="axis">${[0,.25,.5,.75,1].map(k=>`<span>${dt(begin+(end-begin)*k).slice(-5)}</span>`).join('')}</div></div>`
}
function memCard(r){
 const valid=r.RAM>0&&r.Used>=0,ratio=valid?Math.round(100*r.Used/r.RAM):null
 return `<div class="ram"><div class="bar"><strong>${esc(r.Name)}</strong>${r.Err||now()-r.Last>200?tag('数据待更新','gold'):tag(r===D.Main?'主路由':'Mesh 子节点','green')}</div>
 <div class="ringRow"><div class="ring" style="--pc:${ratio||0}%;--accent2:${r===D.Leaf?'#356ff3':'#1cb99e'}"><b>${ratio===null?'—':ratio+'%'}</b></div>
 <div><small>已用内存 / 总量</small><strong>${valid?r.Used+' / '+r.RAM+' MB':'—'}</strong><small>${valid?'按标称容量剩余约 '+(r.RAM-r.Used)+' MB':'尚无数据'}</small></div></div>
 <div class="bar footstat"><span>CPU ${r.CPU>=0?r.CPU+'%':'—'}</span><span>运行 ${duration(r.Uptime)}</span></div></div>`
}
function trendCard(){return card('近一小时趋势',chart(),segments('metric',graphOptions,metric),'trendCard')}
function ranked(){
 const sum=d=>amount(d,'total').total
 const list=seen().filter(d=>sum(d)>=0&&cls(d)[1]!=='router').sort((a,b)=>sum(b)-sum(a)).slice(0,5)
 const peak=Math.max(1,...list.map(sum))
 return list.length?list.map(d=>btn('details:'+d.ID,deviceIcon(d)+`<div class="rankTxt"><div class="bar"><strong>${esc(display(d))}</strong><small>${bytes(sum(d))}</small></div>${track(sum(d)/peak*100)}</div>`,'rank')).join(''):empty('等待连续采样')
}
function diskCard(){
 const rows=D.Storage||[]
 if(!rows.length)return ''
 return card('外接 SSD',`<div class="storageGrid">${rows.map(d=>`<div><div class="bar"><strong>${esc(d.Label)}　${d.Drive}</strong><small>${d.Total?bytes(d.Total-d.Free)+' / '+bytes(d.Total):'未挂载'}</small></div>${track(d.Total?100*(1-d.Free/d.Total):0)}<small>${d.Total?'可用 '+bytes(d.Available):'等待连接网络驱动器'}</small></div>`).join('')}</div>`,'','diskcard')
}
const ramCards=()=>mesh()?`<div class="ramGrid">${memCard(D.Main)}${memCard(D.Leaf)}</div>`:memCard(D.Main)
function homePage(){
 if(!collecting())return `<section class="hero"><div><h2>轻屿 · 家庭 NAS</h2><p>照片、视频和资料，保存在家里的硬盘上</p><div class="ctas">${action('nav:backup','上传备份','cloud-upload')}${action('nav:jobs','脚本中心','square-terminal','secondary')}</div></div></section>${diskCard()}${wholeMemory()}`
 const on=seen(),leaf=on.filter(d=>d.Node==='BE7000')
 return `<section class="hero"><div><h2>${stale()?'上次在线':'当前在线'} <em>${D.Last?on.length:'—'}</em> 台设备</h2><p>${mesh()?'AX1500　'+(on.length-leaf.length)+' 台　 ·　 BE7000　'+leaf.length+' 台':esc(D.Main.Name)+'　主路由'}</p><div class="ctas">${action('nav:backup','上传备份','cloud-upload')}${action('nav:jobs','脚本中心','square-terminal','secondary')}</div></div></section>
 <div class="pairGrid">${trendCard()}${card('流量排行',ranked(),more('nav:iot','看全部'),'leader')}</div>
 ${ramCards()}${diskCard()}`
}
function resources(){
 if(!collecting())return wholeMemory()+diskCard()+noRouter()
 return `${wholeMemory()}${ramCards()}${trendCard()}${diskCard()}
 ${card('采集状态',pair('主路由 · '+esc(D.Main.Name),esc(D.Main.Err)||dt(D.Main.Last,true))+(mesh()?pair('子节点 · BE7000',esc(D.Leaf.Err)||dt(D.Leaf.Last,true)):'')+pair(D.Anon!=null?'Rust 进程 · 匿名内存':'轻屿进程 · Go 堆内存',bytes(D.Anon??D.Heap)+(onNAS?'　/　Linux 容器':'　/　电脑'))+(onNAS?pair('轻屿常驻内存 · RSS',bytes(D.RSS))+pair('系统可用内存',bytes(freeKB*1024)):'')+pair('采样间隔',D.Interval+' 秒')+msg('内存为路由器报告的使用比例换算值，可能包含缓存。网络图为主路由状态页的速率采样，不能用峰值推算累计用量。'))}`
}
function matches(d){
 return (filter==='all'||(filter==='up'?online(d):filter==='iot'?cls(d)[2]:filter==='off'?!d.Online:!!d.Miss&&d.Online))&&(node==='all'||d.Node===node)&&[display(d),miNames[d.ID],d.Name,d.Host,d.Original,d.Link,d.Tail,d.IP,cls(d)[0]].join(' ').toLowerCase().includes(search.toLowerCase().trim())
}
const statusTag=d=>!d.Online?tag('离线'):d.Miss?tag('待确认','gold'):stale()?tag('待更新','gold'):tag('在线','green')
function visibleList(){
 const list=devices().filter(matches).sort((a,b)=>sort==='recent'?(Number(b.Online)-Number(a.Online)||b.Since-a.Since):sort==='rate'?b.UpRate+b.DownRate-a.UpRate-a.DownRate:amount(b).total-amount(a).total)
 const max=Math.max(1,...list.map(d=>amount(d).total))
 const header=`<div class="netbar"><strong>${list.length} 台设备</strong><select id="sort" aria-label="排序">${[['recent','最近接入'],['total','流量从高到低'],['rate','速率从高到低']].map(([k,v])=>option(k,v,sort===k)).join('')}</select>
 <select id="range" aria-label="统计口径">${[['total','路由器累计'],['day','近 24 小时'],['week','近 7 天']].map(([k,v])=>option(k,v,range===k)).join('')}</select></div>`
 return header+(list.length?`<div class="drow labels"><span>设备名称</span><span>接入节点</span><span>状态</span><span>本次接入 / 离线</span><span>采样速率</span><span>下行 / 上行</span><span>总流量</span></div>`+list.map(d=>{
 const a=amount(d),live=online(d)&&!stale()
 return `<div class="drow data">
 <div class="devtitle">${btn('details:'+d.ID,deviceIcon(d)+`<div><strong>${esc(display(d))}</strong><small>${esc(d.IP||d.Name)} · ${esc(d.Tail||d.ID.slice(-4))}</small></div>`,'inline')}${tool('alias:'+d.ID,'pencil','设置别名',15)}</div>
 <div>${esc(d.Node)}<small>${esc(d.Link)}</small></div>${statusTag(d)}
 <div>${dt(d.Online?d.Since:d.Offline)}<small>${d.Online&&d.Since?'约 '+duration(d.Seen-d.Since):'最后观测 '+dt(d.Seen)}</small></div>
 <div class="bps">${sm('arrow-down',13)} ${live?rate(d.DownRate):'—'}<small>${sm('arrow-up',13)} ${live?rate(d.UpRate):'—'}</small></div>
 <div>${bytes(a.down)}<small>${bytes(a.up)}</small></div>
 ${btn('details:'+d.ID,`<div class="tot">${bytes(a.total)}${a.total>=0?track(Math.max(0,a.total/max*100)):''}</div>`+sm('chevron-right',15),'trafficBtn')}</div>`
 }).join(''):empty('当前没有匹配的设备'))
}
function networkPage(){
 if(!collecting())return noRouter()
 const n=devices()
 return `<div class="networkfilters bar">${segments('filter',[['all','全部'],['up','在线 '+seen().length],['off','离线 '+n.filter(d=>!d.Online).length],['iot','智能家居']],filter)}
 <select id="node" aria-label="路由节点">${['all',D.Main.Name,D.Leaf.Name].filter(Boolean).map(k=>option(k,k==='all'?'全部节点':k,k===node)).join('')}</select>${searchBar('名称、别名、IP 或尾号',search)}</div>
 <div class="bar infobar"><small>${Object.keys(miNames).length?btn('names',sm('radio',14)+'米家名称 '+n.filter(d=>miNames[d.ID]).length,'more nameslink'):''}<span>接入时间由在线时长推算　·　流量可能包含局域网传输</span></small>${btn('method','统计说明'+sm('info',14),'more')}</div>
 <section class="card flush" id="liveList">${visibleList()}</section>`
}
function showDetails(id){
 const d=find(id);if(!d)return
 const v=amount(d,'total'),w=amount(d,'day')
 const timeline=(D.Events||[]).filter(e=>e.Target===id).reverse().slice(0,4)
 pop(esc(display(d)),`<div class="bar">${statusTag(d)}${action('alias:'+d.ID,'设置别名','pencil','lightbtn')}</div>`+
 (miNames[d.ID]?pair('米家名称',esc(miNames[d.ID])):'')+pair('路由器名称',esc(d.Name))+pair('设备标识',esc(d.IP||'未提供 IP')+'　·　尾号 '+esc(d.Tail||d.ID.slice(-4)))+pair('连接方式',esc(d.Node+' · '+d.Link))+
 pair('推算接入',dt(d.Since,true))+pair('最后观测',dt(d.Seen,true))+(!d.Online?pair('离线区间',dt(d.Seen)+' 至 '+dt(d.Offline)):'')+
 pair('采样下行 / 上行',online(d)&&!stale()?rate(d.DownRate)+' / '+rate(d.UpRate):'—')+
 pair('累计下行 / 上行',bytes(v.down)+' / '+bytes(v.up))+pair('近 24 个小时段增量',bytes(w.total))+
 (w.seconds?`<small class="coverage">实际覆盖 ${duration(w.seconds)}</small>`:'')+hourBars(d)+
 `<div class="bar rec"><strong>连接记录</strong>${more('related:'+id,'相关日志')}</div>`+timeline.map(e=>pair(dt(e.T),esc(e.Label.split(' · ').at(-1)))).join('')+msg('离线以连续两轮未见为准。接入时间为采样时刻减去设备在线时长。'))
}
function showAlias(id){
 const d=find(id)
 if(!d)return
 pop('设置设备别名',`<div class="inline intro">${deviceIcon(d)}<div><strong>${esc(miNames[id]||d.Name)}</strong><small>${miNames[id]?'米家　·　':''}${esc(d.IP)}　·　${esc(d.Node)}　·　尾号 ${esc(d.Tail||d.ID.slice(-4))}</small></div></div>
 <label class="field">别名<input id="aliasText" maxlength="36" placeholder="例如 主卧小爱音箱" value="${esc(aliases[id]||'')}"></label>${aliases[id]?btn('resetAlias','恢复默认名称','more'):''}`+msg('按设备标识保存，不会修改路由器或米家。清空后恢复默认显示名。')+formActions('保存别名','save:'+id))
 $('#aliasText').focus()
}
const eventNames={system:'系统',network:'网络',scripts:'脚本',backup:'备份'}
function eventLabel(e){
 const d=find(e.Target)
 if(d&&e.Label.includes(' · '))return display(d)+' · '+e.Label.split(' · ').at(-1)
 return e.Label
}
function events(){
 return (D.Events||[]).filter(e=>(kind==='all'||e.Kind===kind)&&(!only||only===e.Target)&&[eventLabel(e),e.Label,e.Detail].join(' ').toLowerCase().includes(search.trim().toLowerCase())).reverse()
}
function eventRows(){
 const rows=events()
 return `<div class="logsummary"><small>${rows.length} 条记录　·　最新在前</small>${only?btn('clear','取消设备筛选'+sm('x',14),'lightbtn'):''}</div>`+(rows.length?rows.map(e=>btn('event:'+((D.Events||[]).indexOf(e)),`<time>${dt(e.T,true).slice(-8)}<small>${dt(e.T,true).slice(0,10)}</small></time><span class="inline">${icon(e.Kind==='network'?'radio':'cpu',e.Kind==='network'?'teal':'blue')}${eventNames[e.Kind]}</span>
 <div class="ell"><strong>${esc(eventLabel(e))}</strong><small>${esc(e.Detail)}</small></div>${tag(...(e.Level==='warn'?['提醒','gold']:e.Level==='ok'?['成功','green']:['信息','blue']))}${sm('chevron-right',16)}`,'lrow data')).join(''):empty('暂无对应记录'))
}
function logPage(){
 return `<section class="card flush logs"><div class="toolbar">${segments('kind',[['all','全部'],['network','网络'],['scripts','脚本'],['backup','备份'],['system','系统']],kind)}${searchBar('搜索设备名称或事件',search)}${action('export','导出','download','secondary')}</div><div id="liveList">${eventRows()}</div></section>`
}
function render(){
 if(!signed)return
 const title=nav.find(n=>n[0]===view)?.[2]||'首页'
 const pages={home:homePage,jobs:jobPage,backup:backupPage,iot:networkPage,resources,logs:logPage}
 const navBtn=([r,ic,name])=>btn('nav:'+r,sm(ic,20)+name,r===view?'active':'',name)
 $('#app').innerHTML=`<aside>${brand}<nav>${nav.map(navBtn).join('')}</nav><div class="bottom">${btn('method',sm('router',24)+`<div><strong>${mesh()?'小米 Mesh':collecting()?esc(D.Main.Name):'本地存储'}</strong><small>${collecting()?dot+' 路由器采集':'未启用采集'}</small></div>`,'device')}${btn('logout',sm('door-open',19)+'退出登录','pref')}</div></aside>
 <main><header><h1>${title}</h1><div class="utilities"><small>${D.Last?'更新于 '+dt(D.Last,true).slice(-8) :collecting()?'正在获取数据':'本地存储'}</small>${tool('refresh','refresh-cw',view==='backup'?'刷新映射盘':'刷新本地快照',17)}${btn('profile',`<span class="userpic blue">${sm('user-round',17)}</span>admin${sm('chevron-down',15)}`,'userButton')}</div></header>
 ${collecting()&&(stale()||D.Main.Err||D.Leaf.Err)?msg(esc(D.Error||D.Main.Err||D.Leaf.Err||'正在等待最新的路由器数据')+'，请留意最后观测时间。','circle-alert'):''}
 <div class="work">${pages[view]()}</div></main>
 <nav class="foot">${nav.map(([r,ic,name])=>navBtn([r,ic,({jobs:'脚本',backup:'备份',iot:'设备',resources:'资源',logs:'日志'})[r]||name])).join('')}</nav>`
 document.title=title+' · 轻屿';afterRender()
}
async function dispatch(key){
 const [a,id]=key.split(':')
 if(a==='close')return modal.close();if(a.startsWith('gal'))return galleryAction(a,id);if(a.startsWith('job')||a.startsWith('file'))return extraAction(a,id)
 if(a==='refresh')return view==='backup'?extraAction('fileRefresh'):refresh(true)
 if(a==='nav')return gotoPage(id)
 if(a==='profile')return pop('管理员',pair('登录账号','admin')+pair('访问范围',onNAS?'家庭局域网':'仅当前电脑')+pair('版本','轻屿 '+D.Version)+'<div class="actions">'+action('logout','退出登录','door-open')+'</div>')
 if(a==='logout'){pauseAll();await api('logout',{});return login(false)}
 if(a==='method'&&!collecting())return pop('本地存储',noRouter())
 if(a==='method')return pop('数据说明',pair('采样间隔',D.Interval+' 秒')+pair('首次采集',dt(D.First,true))+pair('最后更新',dt(D.Last,true))+msg('累计值来自主路由按设备返回的计数，可能包含局域网流量。子节点只用于确认接入位置，不重复累加。重启、重连或计数回退后会重建基线。')+msg('小时段统计包括当前未满一小时的区间。只加总连续有效样本之间的差值。缺失用 — 表示，不回填采集前的历史。')+msg('设备类型由名称推断。别名保存在本机，随机 MAC 地址变化时会被识别为新设备。'))
 if(a==='metric'){metric=id;render();return}
 if(a==='filter'){filter=id;render();return}
 if(a==='details')return showDetails(id)
 if(a==='names')return pop('米家设备名称',pair('已保存',Object.keys(miNames).length+' 条')+pair('列表已匹配',devices().filter(d=>miNames[d.ID]).length+' 台')+pair('手动设置别名',devices().filter(d=>aliases[d.ID]).length+' 台')+msg('名称来自米家设备管理的一次性导入，按设备 MAC 对应。已保存的离线设备再次接入时也能匹配。')+msg('手动别名优先。清空别名后会恢复米家名称。没有米家名称时，显示路由器名称或推测的类型。修改米家名称后需重新导入。'))
 if(a==='alias')return showAlias(id)
 if(a==='resetAlias'){
  $('#aliasText').value='';$('#aliasText').focus();return
 }
 if(a==='save'){
  const alias=$('#aliasText').value.trim()
  aliases=await api('alias',{ID:id,Alias:alias});rev++;modal.close();render();notify(alias?'别名已保存':'已恢复默认名称');return
 }
 if(a==='related'){gotoPage('logs');only=id;render();return}
 if(a==='kind'||a==='clear'){kind=id||'all';only='';render();return}
 if(a==='event'){
  const e=D.Events[+id];if(e)pop('日志详情',pair('观测时间',dt(e.T,true))+pair('事件',esc(eventLabel(e)))+msg(esc(e.Detail))+(find(e.Target)?action('details:'+e.Target,'查看设备','radio'):''))
  return
 }
 if(a==='export'){
  const text=events().map(e=>[dt(e.T,true),eventNames[e.Kind],eventLabel(e),e.Detail].join('　')).join('\r\n')
  if(!text)return notify('没有可导出的日志')
  const anchor=document.createElement('a');anchor.href=URL.createObjectURL(new Blob(['\ufeff'+text],{type:'text/plain;charset=utf-8'}));anchor.download='轻屿日志.txt';anchor.click();setTimeout(()=>URL.revokeObjectURL(anchor.href),1000)
 }
}
document.addEventListener('click',e=>{
 const b=e.target.closest('button[data-act]')
 if(b)dispatch(b.dataset.act).catch(e=>modal.open?fail(e.message):notify(e.message))
 if(e.target===modal){const r=modal.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)modal.close()}
})
document.addEventListener('change',e=>{
 if(e.target.id==='sort')sort=e.target.value
 else if(e.target.id==='range')range=e.target.value
 else if(e.target.id==='node')node=e.target.value
 else return
 render()
})
document.addEventListener('input',e=>{if(e.target.id==='searchBox'){search=e.target.value;$('#liveList').innerHTML=view==='logs'?eventRows():visibleList()}})
document.addEventListener('keydown',e=>{if(e.key==='Enter'&&e.target.id==='aliasText'&&!e.isComposing)modal.querySelector('[data-act^="save:"]').click()})
window.addEventListener('popstate',()=>{if(signed)gotoPage(location.hash.slice(1))})
setInterval(()=>{if(!document.hidden)refresh()},30000)
document.addEventListener('visibilitychange',()=>{if(!document.hidden)refresh()})
api('session').then(r=>r.authenticated?enter():login(r.setup)).catch(()=>{$('#app').textContent='轻屿服务暂时不可用，请检查后刷新页面。'})
function hourBars(d){
 const t=Math.floor(now()/3600),rows=Array.from({length:24},(_,i)=>(d.Hours||[]).find(h=>h.Hour===t-23+i))
 if(!rows.some(Boolean))return msg('尚未积累连续的有效采样。')
 const peak=Math.max(1,...rows.filter(Boolean).map(h=>h.Up+h.Down))
 return `<div class="bar rec"><strong>每小时流量</strong><small>下行 / 上行</small></div><div class="byhour">${rows.map((h,i)=>{
  const label=dt((t-23+i)*3600)
  return h?`<span title="${label}　下行 ${bytes(h.Down)}　上行 ${bytes(h.Up)}"><i style="height:${100*h.Down/peak}%"></i><i style="height:${100*h.Up/peak}%"></i></span>`:`<span class="missing" title="${label}　未采到数据"></span>`
 }).join('')}</div><div class="bar"><small>${dt((t-23)*3600)}</small><small>当前小时</small></div>`
}
