'use strict';
/* Silver Palace GM console — sidebar pages, zh/en, wiki catalog, no login. */
const L={
  zh:{
    subtitle:'GM 管理面板',
    nav_overview:'概览',nav_characters:'角色',nav_motives:'心相',nav_epiphanies:'启示',
    nav_implements:'器物',nav_items:'道具',nav_commands:'指令',
    target:'目标账号',online:'游戏内在线',offline:'未检测到在线会话',
    langBtn:'EN',
    ov_wallet:'货币',ov_chars:'拥有角色',ov_inventory:'背包物品',ov_stats:'档案统计',
    level:'等级',world:'世界等级',exp:'经验',owned:'已拥有',notOwned:'未拥有',
    charsCount:'角色',equipCount:'装备实例',motiveCount:'心相实例',gachaReserve:'抽卡积压',
    refresh:'刷新',
    searchPh:'搜索名称或 ID…',more:'加载更多',count_:'项',
    grantChar:'发放角色',setLevel:'设置等级',maxTalents:'天赋拉满',maxConstellation:'命座拉满',
    needOwned:'该操作需要角色已拥有（先发放角色）',grantNeedTarget:'请先选择目标账号',
    busy:'正在执行上一条指令…',done:'执行完成',
    lv:'等级',break_:'突破',refine:'精炼',
    grant:'发放',grantMotive:'发放心相',grantEpiphany:'发放启示',grantImplement:'发放器物',
    refineLevel:'精炼等级',endingEffects:'结局效果（最多 4 条，可留空）',
    endingEmpty:'不设置',effectLevel:'等级',
    suitPieces:'套装部件',grantSuitMax:'整套发放（每槽最高档）',grantSuitAll:'整套发放（全部档位）',
    slot:'槽位',pieces:'件',
    itemType:'全部类型',
    quickTitle:'快捷指令',customTitle:'自定义指令',commandPh:'输入以 / 开头的指令，如 /give 2 99',sendBtn:'执 行',
    hintHelp:'/help 全部指令',hintCharset:'/charset 1001 level 80',hintMotive:'/motive 12051001 60 0 5',
    hintEpiphany:'/epiphany 72805175 refine 3',hintSuit:'/suit 1',hintQuestStart:'/quest start <ID>',
    logTitle:'执行记录',clearLog:'清空',
    empty:'（暂无数据）',noIcon:'图标目录未找到：可用 --icons-dir 指定 wiki icons 目录',
    target:'目标',granted:'已发放',
    a_giveAll:'一键全部发放',d_giveAll:'角色/武器/时装/货币/材料',
    a_giveChars:'全部角色',d_giveChars:'/give all characters',
    a_giveWeapons:'全部武器·心相',d_giveWeapons:'/give all weapons',
    a_giveCostumes:'全部时装',d_giveCostumes:'/give all costumes',
    a_levelMax:'等级·世界等级',d_levelMax:'/level max',
    a_charMax:'全角色满级',d_charMax:'/character max',
    a_talentMax:'全天赋拉满',d_talentMax:'/talent max',
    a_constMax:'全命座拉满',d_constMax:'/constellation max',
    a_unlockAll:'解锁·传送点',d_unlockAll:'/unlock all',
    a_staminaMax:'体力拉满',d_staminaMax:'/stamina max',
    a_gachaClaim:'补发抽卡',d_gachaClaim:'/gacha claim',
    a_wallet:'查询钱包',d_wallet:'/wallet',
    a_inventory:'查询背包',d_inventory:'/inventory',
    a_questList:'任务列表',d_questList:'/quest list',
    recommended:'推荐心相',
    el:'属性',idn:'职业',rare:'稀有度',
    copyOk:'已执行',fail:'失败',
    loaded:'目录已加载',progress:'进度'
  },
  en:{
    subtitle:'GM CONSOLE',
    nav_overview:'Overview',nav_characters:'Characters',nav_motives:'Motives',nav_epiphanies:'Epiphanies',
    nav_implements:'Implements',nav_items:'Items',nav_commands:'Commands',
    target:'Target account',online:'In-game online',offline:'No live session detected',
    langBtn:'中文',
    ov_wallet:'Wallet',ov_chars:'Owned characters',ov_inventory:'Inventory',ov_stats:'Profile stats',
    level:'Level',world:'World level',exp:'EXP',owned:'Owned',notOwned:'Not owned',
    charsCount:'Characters',equipCount:'Equipment instances',motiveCount:'Motive instances',gachaReserve:'Gacha reserve',
    refresh:'Refresh',
    searchPh:'Search name or ID…',more:'Load more',count_:'items',
    grantChar:'Grant character',setLevel:'Set level',maxTalents:'Max talents',maxConstellation:'Max constellation',
    needOwned:'This action requires owning the character (grant it first)',grantNeedTarget:'Select a target account first',
    busy:'Still running the previous command…',done:'Done',
    lv:'Level',break_:'Break',refine:'Refine',
    grant:'Grant',grantMotive:'Grant motive',grantEpiphany:'Grant epiphany',grantImplement:'Grant implement',
    refineLevel:'Refine level',endingEffects:'Ending effects (up to 4, optional)',
    endingEmpty:'None',effectLevel:'Level',
    suitPieces:'Suit pieces',grantSuitMax:'Grant set (best piece per slot)',grantSuitAll:'Grant set (all variants)',
    slot:'Slot',pieces:'pieces',
    itemType:'All types',
    quickTitle:'Quick commands',customTitle:'Custom command',commandPh:'Type a command starting with /, e.g. /give 2 99',sendBtn:'Run',
    hintHelp:'/help all commands',hintCharset:'/charset 1001 level 80',hintMotive:'/motive 12051001 60 0 5',
    hintEpiphany:'/epiphany 72805175 refine 3',hintSuit:'/suit 1',hintQuestStart:'/quest start <ID>',
    logTitle:'Command log',clearLog:'Clear',
    empty:'(no data yet)',noIcon:'Icon directory missing: configure --icons-dir to the wiki icons folder',
    target:'Target',granted:'Granted',
    a_giveAll:'Grant everything',d_giveAll:'Characters, weapons, costumes, currency, materials',
    a_giveChars:'All characters',d_giveChars:'/give all characters',
    a_giveWeapons:'All weapons·motives',d_giveWeapons:'/give all weapons',
    a_giveCostumes:'All costumes',d_giveCostumes:'/give all costumes',
    a_levelMax:'Level·world level',d_levelMax:'/level max',
    a_charMax:'Max all characters',d_charMax:'/character max',
    a_talentMax:'Max all talents',d_talentMax:'/talent max',
    a_constMax:'Max all constellations',d_constMax:'/constellation max',
    a_unlockAll:'Unlock·teleports',d_unlockAll:'/unlock all',
    a_staminaMax:'Full stamina',d_staminaMax:'/stamina max',
    a_gachaClaim:'Deliver gacha reserve',d_gachaClaim:'/gacha claim',
    a_wallet:'Query wallet',d_wallet:'/wallet',
    a_inventory:'Query inventory',d_inventory:'/inventory',
    a_questList:'Quest list',d_questList:'/quest list',
    recommended:'Recommended motives',
    el:'Element',idn:'Identity',rare:'Rarity',
    copyOk:'Executed',fail:'Failed',
    loaded:'Catalog loaded',progress:'Progress'
  }
};
const ACTIONS=[
  {cmd:'/give all',l:'a_giveAll',d:'d_giveAll',warn:true},
  {cmd:'/give all characters',l:'a_giveChars',d:'d_giveChars'},
  {cmd:'/give all weapons',l:'a_giveWeapons',d:'d_giveWeapons'},
  {cmd:'/give all costumes',l:'a_giveCostumes',d:'d_giveCostumes'},
  {cmd:'/level max',l:'a_levelMax',d:'d_levelMax'},
  {cmd:'/character max',l:'a_charMax',d:'d_charMax'},
  {cmd:'/talent max',l:'a_talentMax',d:'d_talentMax'},
  {cmd:'/constellation max',l:'a_constMax',d:'d_constMax'},
  {cmd:'/unlock all',l:'a_unlockAll',d:'d_unlockAll'},
  {cmd:'/stamina max',l:'a_staminaMax',d:'d_staminaMax'},
  {cmd:'/gacha claim',l:'a_gachaClaim',d:'d_gachaClaim'},
  {cmd:'/wallet',l:'a_wallet',d:'d_wallet'},
  {cmd:'/inventory',l:'a_inventory',d:'d_inventory'},
  {cmd:'/quest list',l:'a_questList',d:'d_questList'}
];
const HINTS=['/help','/charset 1001 level 80','/motive 12051001 60 0 5','/epiphany 72805175 refine 3','/suit 1','/quest start '];
let lang=localStorage.getItem('qy-gm-lang')||((navigator.language||'').toLowerCase().startsWith('zh')?'zh':'en');
let CAT=null,STATE=null,OVER=null,target=null,page='overview',busy=false;
const charMap=new Map(),motiveMap=new Map(),epiMap=new Map(),implMap=new Map(),suitMap=new Map(),itemMap=new Map();
const $=s=>document.querySelector(s);
const $$=s=>document.querySelectorAll(s);
function t(k){return (L[lang]&&L[lang][k])||(L.en&&L.en[k])||k;}
function esc(s){return String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));}
function name2(o){return lang==='zh'?(o.zh||o.en||''):(o.en||o.zh||'');}
function fmt(n){return Number(n||0).toLocaleString(lang==='zh'?'zh-CN':'en');}
function toast(msg,err){
  const el=document.createElement('div');el.className='toast'+(err?' err':'');el.textContent=msg;
  $('#toasts').appendChild(el);setTimeout(()=>{el.style.opacity='0';el.style.transition='opacity .3s';setTimeout(()=>el.remove(),320);},3400);
}
function buildMaps(){
  charMap.clear();motiveMap.clear();epiMap.clear();implMap.clear();suitMap.clear();itemMap.clear();
  CAT.characters.forEach(c=>charMap.set(c.char_id,c));
  CAT.motives.forEach(m=>motiveMap.set(m.id,m));
  CAT.epiphanies.forEach(m=>epiMap.set(m.id,m));
  CAT.implements.forEach(m=>implMap.set(m.id,m));
  CAT.suits.forEach(m=>suitMap.set(m.id,m));
  CAT.items.forEach(r=>itemMap.set(r[0],r));
}
const itemRow=id=>itemMap.get(Number(id));
const itemName=id=>{const r=itemRow(id);return r?(lang==='zh'?(r[1]||r[2]):(r[2]||r[1])):String(id);};
const itemIcon=id=>{const r=itemRow(id);return r?r[3]:null;};
const charById=id=>charMap.get(Number(id));
function icon(img,cls,alt){
  if(img)return `<img class="${cls||''}" src="${esc(img)}" alt="${esc(alt||'')}" loading="lazy">`;
  return `<div class="${cls||''}" style="display:flex;align-items:center;justify-content:center;color:var(--ink3);font-weight:700">${esc((alt||'?').slice(0,1))}</div>`;
}
function rareCls(r){return 'r'+(r>=1&&r<=5?r:1);}
function rareTag(r){return `<span class="tag ${rareCls(r)}">${'★'.repeat(Math.min(r||1,5))}</span>`;}
function logPush(kind,cmd,text){
  logEntries.push({time:new Date().toTimeString().slice(0,8),kind,cmd,text});
  const box=$('#log');
  if(!box)return;
  const el=document.createElement('div');el.className='entry '+kind;
  el.innerHTML=`<div class="meta"><span class="t">${new Date().toTimeString().slice(0,8)}</span> ${esc(cmd||'')}</div><pre></pre>`;
  el.querySelector('pre').textContent=text||'';
  box.appendChild(el);
  while(box.children.length>200)box.removeChild(box.firstChild);
  box.scrollTop=box.scrollHeight;
}
const logEntries=[];
function setBusy(v){
  busy=v;
  $$('#main button, #drawer button').forEach(b=>{b.disabled=v;});
}
async function api(path,opts){const r=await fetch(path,opts);const d=await r.json().catch(()=>({}));if(!r.ok)throw new Error(d.error||('HTTP '+r.status));return d;}
async function send(command){
  if(busy){toast(t('busy'),1);return;}
  if(!target){toast(t('grantNeedTarget'),1);return;}
  setBusy(true);
  logPush('cmd',command,`${t('target')}: ${target}`);
  try{
    const data=await api('/api/gm/command',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({username:target,command})});
    logPush('ok',command,data.reply);
    toast(data.reply||t('done'));
  }catch(e){logPush('err',command,e.message);toast(e.message,1);}
  finally{setBusy(false);}
}
function setPage(name){
  page=name;
  $$('#nav button').forEach(b=>b.classList.toggle('on',b.dataset.page===name));
  $$('.page').forEach(p=>p.hidden=p.dataset.page!==name);
  $('#page-title').textContent=t('nav_'+name);
  if(name==='overview')loadOverview();
  if(name==='characters')renderChars();
  if(name==='motives')renderMotives();
  if(name==='epiphanies')renderEpi();
  if(name==='implements')renderSuits();
  if(name==='items')renderItems(true);
  if(name==='commands')renderCommands();
}
/* ---------- topbar / state ---------- */
function renderTopbar(){
  const sel=$('#target');
  const prev=target;
  sel.innerHTML=STATE.accounts.map(a=>`<option value="${esc(a.username)}">${esc(a.username)} · ${a.role_id}</option>`).join('');
  target=prev&&STATE.accounts.some(a=>a.username===prev)?prev
    :(STATE.online[0]?STATE.online[0].username:(STATE.accounts[0]&&STATE.accounts[0].username));
  if(target)sel.value=target;
  const onlineIds=new Set(STATE.online.map(o=>o.username));
  const dot=$('#online-dot');
  dot.classList.toggle('on',onlineIds.has(target));
  dot.title=onlineIds.has(target)?t('online'):t('offline');
  $('#state-note').textContent=STATE.icons?'':t('noIcon');
}
async function refreshState(){
  try{STATE=await api('/api/gm/state');renderTopbar();}catch(_){}
}
function onTargetChange(){
  target=$('#target').value||null;
  const onlineIds=new Set(STATE.online.map(o=>o.username));
  $('#online-dot').classList.toggle('on',onlineIds.has(target));
  if(page==='overview')loadOverview();
  if(page==='characters')renderChars();
}
/* ---------- overview ---------- */
async function loadOverview(){
  if(!STATE||!CAT)return;
  try{
    const q=target?`?username=${encodeURIComponent(target)}`:'';
    OVER=await api('/api/gm/overview'+q);
    renderOverview();
  }catch(e){$('#ov-progress').innerHTML=`<div class="empty">${esc(e.message)}</div>`;$('#ov-wallet').innerHTML='';$('#ov-chars').innerHTML='';$('#ov-inv').innerHTML='';$('#ov-stats').innerHTML='';}
}
function renderOverview(){
  if(!OVER)return;
  const p=OVER.progress||{};
  $('#ov-progress').innerHTML=
    `<div class="stat"><div class="k">${t('target')}</div><div class="v">${esc(OVER.username||target||'—')}</div></div>`
    +`<div class="stat"><div class="k">${t('level')}</div><div class="v">${fmt(p.level)}</div></div>`
    +`<div class="stat"><div class="k">${t('world')}</div><div class="v">${fmt(p.world)}</div></div>`
    +`<div class="stat"><div class="k">${t('refresh')}</div><div class="v"><button type="button" class="ghost" id="ov-reload">⟳</button></div></div>`;
  $('#ov-reload').addEventListener('click',loadOverview);
  $('#ov-wallet').innerHTML=(OVER.wallet||[]).map(w=>{
    const cur=(CAT.currencies||[]).find(c=>c.type===w.type);
    const nm=cur?name2(cur):('type '+w.type);
    return `<span class="chip">${cur&&cur.icon?`<img src="${esc(cur.icon)}" alt="">`:'<i class="ic"></i>'}<b>${fmt(w.amount)}</b><span class="n">${esc(nm)}</span></span>`;
  }).join('')||`<span class="empty">${t('empty')}</span>`;
  const owned=new Set((OVER.characters||[]).map(c=>c.id));
  $('#ov-chars').innerHTML=(OVER.characters||[]).map(c=>{
    const ch=charById(c.id);
    const nm=ch?name2(ch):('#'+c.id);
    return `<div class="person" data-char="${c.id}" title="${esc(nm)} Lv.${c.level}">${ch&&ch.head?`<img src="${esc(ch.head)}" alt="">`:'<div class="ph"></div>'}<div class="nm">${esc(nm)}</div><div class="sub">Lv.${c.level}${c.break?' · B'+c.break:''}</div></div>`;
  }).join('')||`<span class="empty">${t('empty')}</span>`;
  $$('#ov-chars .person').forEach(el=>el.addEventListener('click',()=>{setPage('characters');openChar(Number(el.dataset.char));}));
  $('#ov-inv').innerHTML=(OVER.inventory||[]).slice(0,120).map(row=>{
    const icon=itemIcon(row.item);
    return `<div class="thing" title="${esc(itemName(row.item))} x${row.count}">${icon?`<img src="${esc(icon)}" alt="">`:`<div class="ph">${'?'}</div>`}<div class="nm">${esc(itemName(row.item))}</div><div class="sub">×${fmt(row.count)}</div></div>`;
  }).join('')||`<span class="empty">${t('empty')}</span>`;
  $('#ov-stats').innerHTML=
    `<div class="stat"><div class="k">${t('charsCount')}</div><div class="v">${fmt((OVER.characters||[]).length)}</div></div>`
    +`<div class="stat"><div class="k">${t('equipCount')}</div><div class="v">${fmt(OVER.equipment_instances)}</div></div>`
    +`<div class="stat"><div class="k">${t('motiveCount')}</div><div class="v">${fmt(OVER.motive_instances)}</div></div>`
    +`<div class="stat"><div class="k">${t('gachaReserve')}</div><div class="v">${fmt(OVER.gacha_reserve)}</div></div>`;
}
/* ---------- characters ---------- */
function renderChars(){
  const q=($('#q-chars').value||'').trim().toLowerCase();
  const list=CAT.characters.filter(c=>!q||String(c.id).includes(q)||(c.zh||'').toLowerCase().includes(q)||(c.en||'').toLowerCase().includes(q)||(c.title_zh||'').includes(q)||(c.title_en||'').toLowerCase().includes(q));
  const owned=new Set((OVER&&OVER.characters||[]).map(c=>c.id));
  $('#c-count').textContent=list.length+' '+t('count_');
  $('#char-grid').innerHTML=list.map(c=>`
    <div class="person${owned.has(c.char_id)?' owned':''}" data-char="${c.char_id}">
      ${rareTag(c.rare)}
      ${c.head?`<img src="${esc(c.head)}" alt="">`:'<div class="ph">?</div>'}
      <div class="nm">${esc(name2(c))}</div>
      <div class="sub">${esc((lang==='zh'?c.title_zh:c.title_en)||'')}</div>
    </div>`).join('');
  $$('#char-grid .person').forEach(el=>el.addEventListener('click',()=>openChar(Number(el.dataset.char))));
}
function ownedInstance(charId){return (OVER&&OVER.characters||[]).find(c=>c.id===charId);}
function openChar(id){
  const c=charById(id);if(!c)return;
  const owned=ownedInstance(id);
  const el=(CAT.elements||[]).find(e=>e.id===c.element),idn=(CAT.identities||[]).find(e=>e.id===c.identity);
  const maxLv=Math.min(c.max_level||80,80);
  $('#drawer').innerHTML=`
    <button type="button" class="d-close" data-close>×</button>
    <div class="d-head">${c.head?`<img src="${esc(c.head)}" alt="">`:''}
      <div><h3>${esc(name2(c))}</h3><div class="d-sub">${esc((lang==='zh'?c.title_zh:c.title_en)||'')} · #${c.id}</div>
      <div>${rareTag(c.rare)}<span class="tag">${t('el')}: ${el?name2(el):c.element}</span><span class="tag">${t('idn')}: ${idn?name2(idn):c.identity}</span></div></div>
    </div>
    <div>${t('owned')}: ${owned?`<b style="color:var(--ok)">Lv.${owned.level}</b>`:`<b style="color:var(--warn)">${t('notOwned')}</b>`}</div>
    <div class="d-actions">
      ${c.item_id&&!owned?`<button type="button" class="primary" id="d-grant" data-cmd="/give ${c.item_id} 1">${t('grantChar')}</button>`:''}
      <div class="field"><span>${t('setLevel')} (1–${maxLv})</span>
        <div class="slider"><input type="range" id="d-lv" min="1" max="${maxLv}" value="${owned?Math.max(1,owned.level):maxLv}"><output id="d-lv-o">${owned?owned.level:maxLv}</output></div>
      </div>
      <button type="button" class="go-big" id="d-setlv">${t('setLevel')}</button>
      <div class="row">
        <button type="button" class="go-big" style="flex:1" id="d-tal">${t('maxTalents')}</button>
        <button type="button" class="go-big" style="flex:1" id="d-con">${t('maxConstellation')}</button>
      </div>
      ${c.motives&&c.motives.length?`<div class="field"><span>${t('recommended')}</span><div class="chips">${c.motives.map(mid=>{const m=motiveMap.get(mid);return m?`<button type="button" class="hint-cmd" data-motive="${mid}">${esc(name2(m))}</button>`:'';}).join('')}</div></div>`:''}
    </div>
    <p class="warn-note">${t('needOwned')}</p>`;
  openDrawer();
  const grant=$('#d-grant');if(grant)grant.addEventListener('click',()=>send(grant.dataset.cmd));
  const slider=$('#d-lv');
  slider.addEventListener('input',()=>{$('#d-lv-o').textContent=slider.value;});
  $('#d-setlv').addEventListener('click',()=>send(`/charset ${id} level ${slider.value}`));
  $('#d-tal').addEventListener('click',()=>send(`/charset ${id} talents`));
  $('#d-con').addEventListener('click',()=>send(`/charset ${id} constellation`));
  $$('#drawer [data-motive]').forEach(b=>b.addEventListener('click',()=>{setPage('motives');openMotive(Number(b.dataset.motive));}));
}
/* ---------- motives ---------- */
function renderMotives(){
  const q=($('#q-motives').value||'').trim().toLowerCase();
  const list=CAT.motives.filter(m=>!q||String(m.id).includes(q)||(m.zh||'').toLowerCase().includes(q)||(m.en||'').toLowerCase().includes(q));
  $('#m-count').textContent=list.length+' '+t('count_');
  $('#motive-grid').innerHTML=list.map(m=>`
    <div class="mcard ${rareCls(m.rare)}" data-m="${m.id}">
      ${rareTag(m.rare)}
      ${m.icon?`<img src="${esc(m.icon)}" alt="">`:'<div class="ph">?</div>'}
      <div class="nm">${esc(name2(m))}</div>
      <div class="sub">#${m.id}</div>
    </div>`).join('');
  $$('#motive-grid .mcard').forEach(el=>el.addEventListener('click',()=>openMotive(Number(el.dataset.m))));
}
function openMotive(id){
  const m=motiveMap.get(id);if(!m)return;
  const maxB=m.max_break!=null?m.max_break:7,maxR=m.max_refine!=null?m.max_refine:5;
  const opts=(from,to,sel)=>Array.from({length:to-from+1},(_,i)=>`<option value="${from+i}"${from+i===sel?' selected':''}>${from+i}</option>`).join('');
  $('#drawer').innerHTML=`
    <button type="button" class="d-close" data-close>×</button>
    <div class="d-head">${m.icon?`<img src="${esc(m.icon)}" alt="">`:''}
      <div><h3>${esc(name2(m))}</h3><div class="d-sub">#${m.id}</div><div>${rareTag(m.rare)}</div></div>
    </div>
    <div class="d-actions">
      <div class="field"><span>${t('lv')} (1–80)</span><div class="slider"><input type="range" id="m-lv" min="1" max="80" value="80"><output id="m-lv-o">80</output></div></div>
      <div class="field"><span>${t('break_')} (0–${maxB})</span><select class="sel" id="m-br">${opts(0,maxB,0)}</select></div>
      <div class="field"><span>${t('refine')} (1–${maxR})</span><select class="sel" id="m-rf">${opts(1,maxR,maxR)}</select></div>
      <button type="button" class="primary" id="m-go">${t('grantMotive')}</button>
      <p class="note">/motive ${m.id} &lt;level&gt; &lt;break&gt; &lt;refine&gt;</p>
    </div>`;
  openDrawer();
  $('#m-lv').addEventListener('input',()=>{$('#m-lv-o').textContent=$('#m-lv').value;});
  $('#m-go').addEventListener('click',()=>send(`/motive ${id} ${$('#m-lv').value} ${$('#m-br').value} ${$('#m-rf').value}`));
}
/* ---------- epiphanies ---------- */
function renderEpi(){
  const q=($('#q-epi').value||'').trim().toLowerCase();
  const list=CAT.epiphanies.filter(m=>!q||String(m.id).includes(q)||(m.zh||'').toLowerCase().includes(q)||(m.en||'').toLowerCase().includes(q));
  $('#e-count').textContent=list.length+' '+t('count_');
  $('#epi-grid').innerHTML=list.map(m=>`
    <div class="mcard" data-e="${m.id}">
      ${m.level?`<span class="badge">Lv.${m.level}</span>`:''}
      ${m.icon?`<img src="${esc(m.icon)}" alt="">`:'<div class="ph">?</div>'}
      <div class="nm">${esc(name2(m))}</div>
      <div class="sub">#${m.id}</div>
    </div>`).join('');
  $$('#epi-grid .mcard').forEach(el=>el.addEventListener('click',()=>openEpi(Number(el.dataset.e))));
}
function openEpi(id){
  const m=epiMap.get(id);if(!m)return;
  const entries=[];
  (m.pools||[]).forEach(pid=>{(CAT.enchants[String(pid)]||[]).forEach(e=>entries.push(e));});
  const seen=new Set(),unique=entries.filter(e=>!seen.has(e.id)&&seen.add(e.id));
  const options=`<option value="">${t('endingEmpty')}</option>`+unique.map(e=>`<option value="${e.id}">[${e.id}] ${esc(name2(e))} +${e.v}${e.up&&e.up.length?` (×${e.up.map(f=>(f/10000).toFixed(2)).join('→')})`:''}</option>`).join('');
  const rows=Array.from({length:4},(_,i)=>`
    <div class="row nowrap" style="margin-bottom:8px">
      <select class="sel grow" data-eff="${i}">${options}</select>
      <select class="sel" data-lvl="${i}"><option value="0">0</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option></select>
    </div>`).join('');
  $('#drawer').innerHTML=`
    <button type="button" class="d-close" data-close>×</button>
    <div class="d-head">${m.icon?`<img src="${esc(m.icon)}" alt="">`:''}
      <div><h3>${esc(name2(m))}</h3><div class="d-sub">#${m.id}${m.level?' · Lv.'+m.level:''}</div></div>
    </div>
    <div class="d-actions">
      <div class="field"><span>${t('refineLevel')} (0–5)</span><select class="sel" id="e-rf"><option value="0">0</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option><option value="5" selected>5</option></select></div>
      <div class="field"><span>${t('endingEffects')}</span>${rows}</div>
      <button type="button" class="primary" id="e-go">${t('grantEpiphany')}</button>
      <p class="warn-note">/epiphany ${m.id} refine N enchant EID LVL …</p>
    </div>`;
  openDrawer();
  $('#e-go').addEventListener('click',()=>{
    let cmd=`/epiphany ${id} refine ${$('#e-rf').value}`;
    for(let i=0;i<4;i++){
      const eid=$(`#drawer [data-eff="${i}"]`).value;
      const lvl=$(`#drawer [data-lvl="${i}"]`).value;
      if(eid)cmd+=` enchant ${eid} ${lvl}`;
    }
    send(cmd);
  });
}
/* ---------- implements ---------- */
function renderSuits(){
  const q=($('#q-imp').value||'').trim().toLowerCase();
  const list=CAT.suits.filter(s=>!q||String(s.id).includes(q)||(s.zh||'').toLowerCase().includes(q)||(s.en||'').toLowerCase().includes(q));
  $('#s-count').textContent=list.length+' '+t('count_');
  $('#suit-grid').innerHTML=list.map(s=>`
    <div class="mcard" data-s="${s.id}">
      ${s.icon?`<img src="${esc(s.icon)}" alt="">`:'<div class="ph">?</div>'}
      <div class="nm">${esc(name2(s))}</div>
      <div class="sub">#${s.id} · ${CAT.implements.filter(i2=>i2.suit===s.id).length} ${t('pieces')}</div>
    </div>`).join('');
  $$('#suit-grid .mcard').forEach(el=>el.addEventListener('click',()=>openSuit(Number(el.dataset.s))));
}
function openSuit(id){
  const s=suitMap.get(id);if(!s)return;
  const pieces=CAT.implements.filter(i2=>i2.suit===id);
  const bySlot=new Map();
  pieces.forEach(p=>{if(!bySlot.has(p.slot))bySlot.set(p.slot,[]);bySlot.get(p.slot).push(p);});
  const groups=[...bySlot.entries()].sort((a,b)=>a[0]-b[0]).map(([slot,rows])=>{
    rows.sort((a,b)=>b.id-a.id);
    return `<div class="field"><span>${t('slot')} ${slot} · ${esc((lang==='zh'?rows[0].slot_zh:rows[0].slot_en)||'')} (${rows.length})</span>
      <div>${rows.map(p=>`<div class="irow">${p.icon?`<img src="${esc(p.icon)}" alt="">`:''}<span class="id">#${p.id}</span><span class="nm">${esc(name2(p))}<small>Lv.${p.level}</small></span><button type="button" class="go" data-imp="${p.id}">${t('grant')}</button></div>`).join('')}</div></div>`;
  }).join('');
  $('#drawer').innerHTML=`
    <button type="button" class="d-close" data-close>×</button>
    <div class="d-head">${s.icon?`<img src="${esc(s.icon)}" alt="">`:''}
      <div><h3>${esc(name2(s))}</h3><div class="d-sub">#${s.id}</div></div>
    </div>
    <p class="note">${esc(lang==='zh'?s.desc_zh:s.desc_en)}</p>
    <div class="d-actions">
      <button type="button" class="primary" id="s-max">${t('grantSuitMax')}</button>
      <button type="button" class="go-big" id="s-all">${t('grantSuitAll')}</button>
    </div>
    <div style="margin-top:16px"><h2 style="font-size:12px;color:var(--ink2);text-transform:uppercase;letter-spacing:.06em">${t('suitPieces')} (${pieces.length})</h2>${groups}</div>`;
  openDrawer();
  $('#s-max').addEventListener('click',()=>send(`/suit ${id}`));
  $('#s-all').addEventListener('click',()=>send(`/suit ${id} all`));
  $$('#drawer [data-imp]').forEach(b=>b.addEventListener('click',()=>send(`/implement ${b.dataset.imp}`)));
}
/* ---------- items ---------- */
let itemOffset=0;
function renderItems(reset){
  const q=($('#q-items').value||'').trim().toLowerCase();
  const typeSel=$('#item-type').value;
  const rows=CAT.items.filter(r=>{
    if(typeSel&&CAT.item_types[r[5]]&&String(CAT.item_types[r[5]].item_type)!==typeSel)return false;
    return !q||String(r[0]).includes(q)||(r[1]||'').toLowerCase().includes(q)||(r[2]||'').toLowerCase().includes(q);
  });
  if(reset)itemOffset=0;
  const slice=rows.slice(0,itemOffset+120);
  itemOffset=slice.length;
  $('#i-count').textContent=rows.length+' '+t('count_');
  $('#item-list').innerHTML=slice.map(r=>`
    <div class="irow">
      <img src="${r[3]||''}" alt="" ${r[3]?'':'hidden'}>
      <span class="id">#${r[0]}</span>
      <span class="nm">${esc(lang==='zh'?(r[1]||r[2]):(r[2]||r[1]))}<small>${esc(CAT.item_types[r[5]]?name2(CAT.item_types[r[5]]):'')}</small></span>
      <input type="number" min="1" max="1000000" value="1" data-qty="${r[0]}">
      <button type="button" class="go" data-give="${r[0]}">${t('grant')}</button>
    </div>`).join('')||`<div class="empty">${t('empty')}</div>`;
  $('#more-items').hidden=slice.length>=rows.length;
  $$('#item-list [data-give]').forEach(b=>b.addEventListener('click',()=>{
    const qty=$(`#item-list [data-qty="${b.dataset.give}"]`).value||'1';
    send(`/give ${b.dataset.give} ${qty}`);
  }));
}
/* ---------- commands ---------- */
function renderCommands(){
  $('#quick').innerHTML=ACTIONS.map(a=>`<button type="button" class="${a.warn?'warn':''}" data-cmd="${esc(a.cmd)}" title="${esc(a.cmd)}"><b>${t(a.l)}</b><small>${t(a.d)}</small></button>`).join('');
  $('#hints').innerHTML=HINTS.map(h=>`<button type="button" class="hint-cmd" data-fill="${esc(h)}">${esc(h)}</button>`).join('');
  $$('#quick [data-cmd]').forEach(b=>b.addEventListener('click',()=>send(b.dataset.cmd)));
  $$('#hints [data-fill]').forEach(b=>b.addEventListener('click',()=>{$('#command').value=b.dataset.fill;$('#command').focus();}));
  const box=$('#log');box.innerHTML='';
  logEntries.slice(-200).forEach(e=>{const el=document.createElement('div');el.className='entry '+e.kind;el.innerHTML=`<div class="meta"><span class="t">${e.time}</span> ${esc(e.cmd)}</div><pre></pre>`;el.querySelector('pre').textContent=e.text||'';box.appendChild(el);});
  box.scrollTop=box.scrollHeight;
}
/* ---------- drawer ---------- */
function openDrawer(){
  $('#drawer').hidden=false;$('#drawer-mask').hidden=false;
  $('#drawer [data-close]').addEventListener('click',closeDrawer);
}
function closeDrawer(){$('#drawer').hidden=true;$('#drawer-mask').hidden=true;}
/* ---------- i18n + boot ---------- */
function applyI18n(){
  document.documentElement.lang=lang==='zh'?'zh-CN':'en';
  document.title=lang==='zh'?'Silver Palace GM 控制台':'Silver Palace GM Console';
  $$('[data-i18n]').forEach(el=>{el.textContent=t(el.dataset.i18n);});
  $('#lang').textContent=t('langBtn');
  $('#q-chars').placeholder=t('searchPh');
  $('#q-motives').placeholder=t('searchPh');
  $('#q-epi').placeholder=t('searchPh');
  $('#q-imp').placeholder=t('searchPh');
  $('#q-items').placeholder=t('searchPh');
  $('#command').placeholder=t('commandPh');
  $('#page-title').textContent=t('nav_'+page);
  const sel=$('#item-type');
  const prev=sel.value;
  sel.innerHTML=`<option value="">${t('itemType')}</option>`+CAT.item_types.map((tt,i)=>`<option value="${tt.item_type}">${esc(name2(tt))}</option>`).join('');
  if(prev)sel.value=prev;
  renderTopbar();
  if(OVER)renderOverview();
  if(page==='characters')renderChars();
  if(page==='motives')renderMotives();
  if(page==='epiphanies')renderEpi();
  if(page==='implements')renderSuits();
  if(page==='items')renderItems(true);
  if(page==='commands')renderCommands();
}
$$('#nav button').forEach(b=>b.addEventListener('click',()=>setPage(b.dataset.page)));
$('#lang').addEventListener('click',()=>{lang=lang==='zh'?'en':'zh';localStorage.setItem('qy-gm-lang',lang);applyI18n();});
$('#target').addEventListener('change',onTargetChange);
$('#q-chars').addEventListener('input',renderChars);
$('#q-motives').addEventListener('input',renderMotives);
$('#q-epi').addEventListener('input',renderEpi);
$('#q-imp').addEventListener('input',renderSuits);
$('#q-items').addEventListener('input',()=>renderItems(true));
$('#item-type').addEventListener('change',()=>renderItems(true));
$('#more-items').addEventListener('click',()=>renderItems(false));
$('#custom').addEventListener('submit',e=>{e.preventDefault();const c=$('#command').value.trim();if(c)send(c);});
$('#clear-log').addEventListener('click',()=>{$('#log').innerHTML='';logEntries.length=0;});
$('#drawer-mask').addEventListener('click',closeDrawer);
setInterval(refreshState,25000);
(async()=>{
  try{
    const [st,cat]=await Promise.all([api('/api/gm/state'),fetch('/assets/gm_catalog.json').then(r=>r.json())]);
    STATE=st;CAT=cat;buildMaps();applyI18n();setPage('overview');refreshState();
  }catch(e){
    document.getElementById('main').innerHTML=`<div class="card"><h2>Silver Palace GM</h2><p class="empty">${esc(e.message)}</p></div>`;
  }
})();
