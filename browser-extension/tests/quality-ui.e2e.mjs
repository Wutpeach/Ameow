// Run with: node browser-extension/tests/quality-ui.e2e.mjs <fresh directory> <owned mp4>
// Real isolated extension. Native responses and intercepted pages are fixtures, never user data.
import {chromium} from 'playwright-core';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {randomUUID} from 'node:crypto';
import assert from 'node:assert/strict';
import {prepareIsolatedExtension} from './isolation.mjs';
const dir=resolve(process.argv[2]), file=resolve(process.argv[3]);await mkdir(dir);
const host='org.ameow.browser_sessions.fixture.quality_'+randomUUID().replaceAll('-','');
const ext=join(dir,'extension'),fixture=await prepareIsolatedExtension(resolve('browser-extension/dist'),ext,host);
const manifest=JSON.parse(await readFile(join(ext,'manifest.json'),'utf8'));
assert.deepEqual(manifest.host_permissions,['http://*/*','https://*/*']);
function fakeNative(allowed){
  globalThis.calls=[];globalThis.scene='normal';
  chrome.runtime.sendNativeMessage=async(target,{operation:o,request_id})=>{
    if (target!==allowed) throw Error('unexpected native host');
    const s=globalThis.scene,op=o.operation;
    globalThis.calls.push({op,id:o.submission?.capture.work_id,exact:o.submission?.exact_short_edge,policy:o.submission?.quality});
    const reply={version:1,request_id,ok:true};
    if(op==='appearance')return {...reply,appearance:{cat_appearance:'soot',theme:'light'}};
    if(op==='ping')return {...reply,bridge:{capabilities:['page_submit_v1','task_status_v1','clip_v1','precise_clip_v1','current_page_video_v1','current_page_ready_v1',...(s==='legacy'?[]:['cover_submit_v1','quality_submit_v1']),...(['legacy','policy'].includes(s)?[]:['exact_quality_v1','quality_options_v1','quality_context_v1'])]}};
    if(op==='current_page_ready')return {...reply,current_page:{ready:true}};
    if(op==='quality_options'){
      if(s==='late')await new Promise(r=>setTimeout(r,1800));
      if(s==='fail')throw Error('synthetic unavailable');
      const pairs=({more:[[3840,2160],[2560,1440],[1920,1080],[1280,720],[960,540],[854,480],[640,360]],portrait:[[1080,1920],[720,1280],[480,854]],single:[[1280,720]],mixed:[[3840,2160],[1280,720]],narrow:[[2880,2160],[1280,720]],unknown:[]})[s]||[[3840,2160],[1920,1080],[1280,720],[854,480]];
      const levels=pairs.map(([width,height],i)=>({short_edge:Math.min(width,height),width,height,...(s==='more'&&i<5?{size_bytes:126500000/(i+1)|0,size_estimated:i===2}:{}),audio:['mixed','narrow','more'].includes(s)&&!i?'unknown':'aac'}));
      return {...reply,quality_options:{levels,default_quality:'Balanced',reason:s==='unknown'?'unknown':null}};
    }
    if(op==='submit_current_page')return {...reply,accepted:{task_id:'test:1'}};
    if(op==='task_status')return {...reply,task:{task_id:'test:1',phase:'Failure',resources_released:true,failure:{code:'E_QUALITY_MISMATCH'}}};
    return {...reply,sites:[]};
  };
}
const bg=join(ext,'background.js');await writeFile(bg,'('+fakeNative.toString()+')('+JSON.stringify(host)+');'+await readFile(bg,'utf8'));
const context=await chromium.launchPersistentContext(join(dir,'profile'),{timeout:120000,channel:'msedge',headless:true,locale:'zh-CN',viewport:{width:1100,height:760},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--disable-gpu','--no-proxy-server','--disable-background-networking','--disable-component-update','--disable-sync','--mute-audio','--load-extension='+ext,'--disable-extensions-except='+ext,'--no-first-run','--no-default-browser-check']});
const report={source:fixture.originalBuild.sourceSha256,scope:'synthetic pages and Native replies, real isolated Edge and extension',checks:[]};
try{
 const worker=context.serviceWorkers()[0]||await context.waitForEvent('serviceworker',{timeout:90000});
 await context.route('**/*',async r=>{
  const url=new URL(r.request().url());if(url.hostname!=='www.douyin.com')return r.abort();
  if(url.pathname==='/media.mp4')return r.fulfill({path:file,contentType:'video/mp4'});
  if(url.pathname!=='/jingxuan')return r.abort();
  await r.fulfill({contentType:'text/html',body:'<!DOCTYPE html><style>body{margin:60px;background:#eee}video{width:860px;height:484px;display:block}main{width:860px;position:relative}</style><video style="position:fixed;top:-800px"></video><main role="dialog"><video id="player" src="/media.mp4" muted autoplay loop></video></main><script>window.switchWork=id=>{history.replaceState(null,"","/jingxuan?modal_id="+id);player.__reactFiber$test={stateNode:player,memoizedProps:{awemeInfo:{awemeId:id,video:{playAddr:[{src:"https://media.example.com/file.mp4"}]}}}}};switchWork(new URL(location.href).searchParams.get("modal_id"))</script>'});
 });
 const p=context.pages()[0] || await context.newPage();p.setDefaultTimeout(15000);await p.goto('https://www.douyin.com/jingxuan?modal_id=7000000000000000001',{waitUntil:'domcontentloaded',timeout:90000});
 const capsule=p.locator('ameow-page-tools'),cat=capsule.locator('.download'),quality=capsule.locator('.quality'),menu=capsule.locator('.quality-menu');
 const calls=()=>worker.evaluate(()=>globalThis.calls),scene=s=>worker.evaluate(s=>{globalThis.scene=s;globalThis.calls=[]},s);
 const open=async()=>{await cat.hover();await quality.click();await menu.waitFor()};
 const check=async s=>{await scene(s);await open();await menu.locator('.quality-heading').waitFor();await p.mouse.move(0,0);let text=await menu.innerText();const rows=await menu.locator('[data-preset]').evaluateAll(buttons=>buttons.map(b=>b.dataset.preset));report.checks.push({s,text,rows});await menu.screenshot({path:join(dir,s+'.png')});return rows};
 await cat.waitFor();await scene('normal');await cat.click();await p.waitForTimeout(400);
 report.direct=await calls();assert.equal(report.direct.filter(x=>x.op==='quality_options').length,0);assert.equal(report.direct.filter(x=>x.op==='submit_current_page').length,1);
 await p.reload();await cat.waitFor();
 for(const [s,expected] of Object.entries({normal:['2160','1080','720','480'],portrait:['1080','720','480'],single:['720'],fail:['Highest','Balanced','Saver'],unknown:['Highest','Balanced','Saver'],policy:['Highest','Balanced','Saver'],legacy:[],mixed:['2160','720'],narrow:['2160','720']})){
  const rows=await check(s);assert.deepEqual(rows,expected);
  assert.equal(await menu.locator('.quality-more').count(),0);
  if(s==='narrow')assert(!(await menu.innerText()).includes('4K'));
  if(s==='mixed')assert((await menu.innerText()).includes('4K'));
  await p.keyboard.press('Escape');
 }
 assert.deepEqual(await check('more'),['2160','1080','720','480']);
 assert.match(await menu.innerText(),/≈42.2 MB/);
 await menu.locator('.quality-more').click();await p.mouse.move(0,0);
 assert.deepEqual(await menu.locator('[data-preset]').evaluateAll(b=>b.map(v=>v.dataset.preset)),['2160','1440','1080','720','540','480','360']);
 assert.equal(await menu.locator('[data-cover]').count(),1);
 assert.equal((await calls()).filter(x=>x.op==='quality_options').length,1);
 await menu.screenshot({path:join(dir,'expanded.png')});await p.keyboard.press('Escape');
 await scene('late');await cat.hover();await quality.focus();await p.keyboard.press('Enter');
 const first=menu.locator('button').first(),cover=menu.locator('[data-cover]');
 const focused=button=>button.evaluate(el=>el===el.getRootNode().activeElement);
 assert(await focused(first));assert(await first.isEnabled());assert(await cover.isEnabled());
 await p.keyboard.press('ArrowDown');assert(await focused(cover));
 const before=await cover.boundingBox();await menu.locator('.quality-heading').waitFor();
 assert(await focused(cover));assert.deepEqual(await cover.boundingBox(),before);
 await p.keyboard.press('Escape');assert(await focused(quality));report.keyboard=true;
 await scene('late');await open();await p.waitForTimeout(100);await menu.locator('button').first().click();await p.waitForTimeout(500);report.whileReading=await calls();assert.equal(report.whileReading.filter(x=>x.op==='submit_current_page').length,1);
 await p.evaluate(()=>switchWork('7000000000000000002'));await p.waitForTimeout(1100);await cat.waitFor();await scene('late');await open();await p.waitForTimeout(150);await p.evaluate(()=>switchWork('7000000000000000003'));await p.waitForTimeout(2100);assert.equal(await menu.isVisible(),false);
 await check('normal');await menu.locator('[data-preset="1080"]').click();
 await capsule.locator('.toolbar[data-status=accepted]').waitFor();
 await capsule.locator('.toolbar:not([data-status]) .download:enabled').waitFor();
 await p.waitForTimeout(700); // Cross the previous 1.2s first status check.
 assert.equal(await capsule.locator('.feedback').textContent(),'');
 report.exact=await calls();assert.equal(report.exact.filter(x=>x.op==='task_status').length,0);
 assert.deepEqual(report.exact.filter(x=>x.op==='submit_current_page'),[{op:'submit_current_page',id:'7000000000000000003',exact:1080,policy:null}]);
 report.ok=true;
}finally{await writeFile(join(dir,'report.json'),JSON.stringify(report,null,2));await context.close()}
