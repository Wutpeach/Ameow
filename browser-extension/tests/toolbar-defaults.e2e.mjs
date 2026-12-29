// Isolated Edge. Keep the packaged host permissions and scripts. All pages and Native replies are synthetic.
import assert from 'node:assert/strict';
import {readFile,writeFile,mkdir} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright-core';
import {prepareIsolatedExtension} from './isolation.mjs';
import {openActionPopup} from './action-popup.mjs';
import {PAGE_ORIGINS} from '../src/page-core.mjs';
const root=resolve(process.argv[2]),file=resolve(process.argv[3]);await mkdir(root);
const ext=join(root,'extension'),host='org.ameow.browser_sessions.fixture.default_'+randomUUID().replaceAll('-','');
const fixture=await prepareIsolatedExtension(resolve('browser-extension/dist'),ext,host);
const manifest=JSON.parse(await readFile(join(ext,'manifest.json'),'utf8'));
assert.deepEqual(manifest.host_permissions,['http://*/*','https://*/*']);assert(!manifest.optional_host_permissions);
function observe(allowed){
  const operations=[],reads=[],asks=[];globalThis.observed={operations,reads,asks};
  chrome.cookies.getAll=async ({domain})=>{reads.push(domain);return []};
  chrome.permissions.request=async()=>{asks.push('request');return false};
  chrome.permissions.remove=async()=>{asks.push('remove');return false};
  const result=({request_id,operation:o})=>{
    operations.push({op:o.operation,site:o.site});
    return {version:1,request_id,ok:true,sites:[],appearance:{cat_appearance:'soot',theme:'light'}};
  };
  chrome.runtime.sendNativeMessage=async(name,m)=>{if(name!==allowed)throw Error();return result(m)};
  chrome.runtime.connectNative=name=>{if(name!==allowed)throw Error();let receive;return {onMessage:{addListener:fn=>receive=fn},onDisconnect:{addListener(){}},postMessage:m=>queueMicrotask(()=>receive(result(m))),disconnect(){}}};
}
const bg=join(ext,'background.js');await writeFile(bg,'('+observe.toString()+')('+JSON.stringify(host)+');'+await readFile(bg,'utf8'));
const report={scope:'real Edge popup and content scripts, unchanged manifest, synthetic pages and Native; cookie reads replaced by site-only counters',source:fixture.originalBuild.sourceSha256,passed:[]};
const launch=()=>chromium.launchPersistentContext(join(root,'profile'),{channel:'msedge',headless:true,locale:'zh-CN',viewport:{width:1100,height:760},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--mute-audio','--load-extension='+ext,'--disable-extensions-except='+ext,'--no-first-run','--no-default-browser-check']});
let context,worker,page,cat,cdp;
async function start(){
  context=await launch();worker=context.serviceWorkers()[0]||await context.waitForEvent('serviceworker');cdp=await context.browser().newBrowserCDPSession();
  await context.route('**/*',async r=>{
    const u=new URL(r.request().url());if(!Object.hasOwn(PAGE_ORIGINS,u.hostname)&&u.hostname!=='third.example.com')return r.abort();
    if(u.pathname==='/fixture.mp4')return r.fulfill({path:file,contentType:'video/mp4'});
    await r.fulfill({contentType:'text/html',body:'<!DOCTYPE html><style>body{margin:40px}main,section,video{position:relative;width:800px;height:450px;display:block}</style><main id="noteContainer" role="dialog"><section class="player-el xhsplayer-skin-default"><video muted autoplay loop src="/fixture.mp4"></video></section></main>'});
  });
  page=await context.newPage();page.setDefaultTimeout(10000);cat=page.locator('ameow-page-tools .download');
}
const dy='www.douyin.com',xhs='www.xiaohongshu.com';
async function visit(host,n=1,spa=false){
  const id=host===xhs?'0123456789abcdef0123456'+n:'700000000000000000'+n;
  const path=host===dy?'/jingxuan?modal_id='+id:host===xhs?'/explore/'+id:'/1234567890/'+id;
  if(!spa)await page.goto('https://'+host+path);
  await page.evaluate(({host,id,path,spa})=>{
    if(spa)history.pushState(null,'',path);
    const v=document.querySelector('video');window.reads=0;
    if(host==='www.douyin.com')v.__reactFiber$fixture={stateNode:v,memoizedProps:{awemeInfo:{awemeId:id,video:{get playAddr(){window.reads++;return []}}}}};
    else if(host==='www.xiaohongshu.com')window.__INITIAL_STATE__={note:{currentNoteId:id,noteDetailMap:{[id]:{note:{noteId:id,type:'video',video:{media:{stream:{}}}}}}}};
    else v.parentElement.setAttribute('data-mid',id);
  },{host,id,path,spa});
  return id;
}
async function visible(id){
  await cat.waitFor();await worker.evaluate(async id=>{
    const [tab]=await chrome.tabs.query({active:true,lastFocusedWindow:true});
    for(let n=0;n<40;n++){
      const [v]=await chrome.scripting.executeScript({target:{tabId:tab.id},func:()=>globalThis.ameowPageTools?.binding?.key});
      if(v?.result?.endsWith(':'+id))return;
      await new Promise(r=>setTimeout(r,100));
    }throw Error('stale binding');
  },id);assert.equal(await cat.count(),1);assert.equal(await page.evaluate(()=>window.reads),0);
}
async function popup(){const p=await openActionPopup(worker,cdp,root);assert.equal((await p.metrics()).width,276);return p;}
async function toggle(on){const p=await popup();assert.equal(await p.evaluate('document.querySelector("#toggle-tools").ariaPressed'),String(!on));await p.click('#toggle-tools');for(let n=0;n<50;n++){if(await p.evaluate('document.querySelector("#toggle-tools").ariaPressed')===String(on))break;await page.waitForTimeout(80)}assert.equal(await p.evaluate('document.querySelector("#toggle-tools").ariaPressed'),String(on));await p.close();}
const audit=()=>worker.evaluate(()=>globalThis.observed);
try{
  await start();report.browser=context.browser().version();
  for(const h of [dy,xhs,'weibo.com','www.weibo.com']){
    console.log('check',h);await visible(await visit(h));await cat.screenshot({path:join(root,h+'.png')});await visible(await visit(h,2,true));report.passed.push(h+' default + switch');
  }
  const registered=await worker.evaluate(async()=> (await chrome.scripting.getRegisteredContentScripts()).flatMap(x=>x.matches).sort());assert.deepEqual(registered,Object.values(PAGE_ORIGINS).sort());
  await page.goto('https://third.example.com/');await page.waitForTimeout(1000);assert.equal(await cat.count(),0);assert.equal(await worker.evaluate(async()=>{const [tab]=await chrome.tabs.query({active:true,lastFocusedWindow:true});return (await chrome.scripting.executeScript({target:{tabId:tab.id},func:()=>!!globalThis.ameowPageTools}))[0].result}),false);
  await page.goto('https://www.douyin.com/');await page.waitForTimeout(1200);assert.equal(await cat.count(),0);
  const pristine=await audit();assert.deepEqual(pristine.reads,[]);assert.deepEqual(pristine.asks,[]);assert(!pristine.operations.some(x=>/submit|quality|sync|authorize/.test(x.op)));report.pristine=pristine;report.passed.push('third-party no injection, list no cat, no automatic sync or lookup');
  const first=await visit(dy);await visible(first);let p=await popup();await p.screenshot('popup.png');await p.close();
  await toggle(false);await cat.waitFor({state:'detached'});await toggle(true);await visible(first);report.passed.push('native popup off and back on in existing tab');
  p=await popup();await p.click('#authorize');await p.click('#confirm-authorize');await page.waitForTimeout(700);await p.close();let a=await audit();assert.deepEqual(a.reads,['douyin.com','douyin.com']);assert.equal(a.operations.filter(x=>x.op==='sync').length,1);
  const change=async (domain,value)=>{
    await context.addCookies([{name:'fixture',value,url:'https://'+domain+'/'}]);
    await page.waitForTimeout(900);
    return (await audit()).operations.filter(x=>x.op==='sync').length;
  };
  assert.equal(await change('third.example.com','1'),1);
  assert.equal(await change(xhs,'1'),1);
  assert.equal(await change(dy,'1'),2);
  report.passed.push('synthetic cookie changes only trigger sync for granted domain');
  await toggle(false);assert(await worker.evaluate(async()=>!!(await chrome.storage.local.get('grants')).grants['douyin.com']));await toggle(true);await visible(first);
  p=await popup();await p.click('#site-actions');await p.click('#revoke');await page.waitForTimeout(700);await p.close();await visible(first);
  assert.equal(await change(dy,'2'),2);
  a=await audit();assert.equal(a.operations.filter(x=>x.op==='revoke').length,1);assert(a.reads.every(h=>h==='douyin.com'));assert.deepEqual(a.asks,[]);assert.deepEqual(await worker.evaluate(async()=>(await chrome.storage.local.get('grants')).grants),{});report.after=a;report.passed.push('single grant, toggles independent, revoke keeps toolbar');
  await toggle(false);await context.close();
  // Upgrade only the isolated copy. Keep host permissions untouched.
  manifest.version+='.1';await writeFile(join(ext,'manifest.json'),JSON.stringify(manifest));
  await start();assert.equal(await worker.evaluate(()=>chrome.runtime.getManifest().version),manifest.version);await visit(dy);await page.waitForTimeout(1700);assert.equal(await cat.count(),0);await visible(await visit(xhs));report.passed.push('explicit off survives update and restart, other site still on');report.ok=true;
}finally{await context?.close();await writeFile(join(root,'report.json'),JSON.stringify(report,null,2))}
