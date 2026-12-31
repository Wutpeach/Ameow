// node browser-extension/tests/quality-hover.e2e.mjs <fresh directory> <owned mp4> [baseline dist]
import {chromium} from 'playwright-core';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {randomUUID} from 'node:crypto';
import assert from 'node:assert/strict';
import {prepareIsolatedExtension} from './isolation.mjs';
const dir=resolve(process.argv[2]), file=resolve(process.argv[3]), baseline=process.argv[4];
await mkdir(dir);
const host='org.ameow.browser_sessions.fixture.hover_'+randomUUID().replaceAll('-','');
const ext=join(dir,'extension'),fixture=await prepareIsolatedExtension(resolve(baseline || 'browser-extension/dist'),ext,host);
function mock(host) {
  globalThis.calls=[];
  chrome.runtime.sendNativeMessage=async(name,{request_id,operation:o})=>{
    if (name!==host) throw Error('unexpected host');
    const op=o.operation, reply={version:1,request_id,ok:true};
    calls.push({op,id:o.capture?.work_id || o.submission?.capture?.work_id,time:Date.now()});
    if(op==='ping') return {...reply,bridge:{capabilities:['page_submit_v1','current_page_video_v1','official_page_v1','audio_submit_v1','cover_submit_v1','subtitles_v1','quality_submit_v1','exact_quality_v1','quality_options_v1','quality_context_v1','quality_port_v1']}};
    if(op==='quality_options'){
      globalThis.frame={version:1,request_id,operation:o};
      const fail=globalThis.fail, edge=globalThis.edge || 720;
      await new Promise(r=>setTimeout(r,globalThis.warm?35:500));
      if(fail)return {...reply,ok:false};
      globalThis.warm=true;
      return {...reply,quality_options:{levels:[{short_edge:edge,width:edge,height:1920}],default_quality:'Balanced'}};
    }
    if(op==='submit_current_page')return {...reply,accepted:{task_id:'test:1'}};
    return {...reply,sites:[]};
  };
  chrome.runtime.connectNative=name=>{
    let receive,close;
    return {onMessage:{addListener(fn){receive=fn}},onDisconnect:{addListener(fn){close=fn;globalThis.expire=close}},
      postMessage(m){chrome.runtime.sendNativeMessage(name,m).then(receive)},disconnect(){}};
  };
}
const bg=join(ext,'background.js');await writeFile(bg,'('+mock.toString()+')('+JSON.stringify(host)+');'+await readFile(bg,'utf8'));
const ctx=await chromium.launchPersistentContext(join(dir,'profile'),{channel:'msedge',headless:true,locale:'zh-CN',viewport:{width:1100,height:760},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--disable-gpu','--no-proxy-server','--disable-background-networking','--disable-component-update','--disable-sync','--mute-audio','--load-extension='+ext,'--disable-extensions-except='+ext,'--no-first-run','--no-default-browser-check']});
const report={source:fixture.originalBuild.sourceSha256,scope:'Edge, synthetic foreground video, simulated native port 500ms cold / 35ms warm'};
try {
  const worker=ctx.serviceWorkers()[0]||await ctx.waitForEvent('serviceworker');
  await ctx.route('**/*',r=>{
    const url=new URL(r.request().url());if(url.hostname!=='www.douyin.com')return r.abort();
    if(url.pathname==='/media.mp4')return r.fulfill({path:file,contentType:'video/mp4'});
    if(url.pathname!=='/follow')return r.abort();
    return r.fulfill({contentType:'text/html',body:`<!doctype html><style>body{margin:60px}video{width:860px;height:484px;display:block}main{width:860px;position:relative}</style><main><video id="player" muted preload="auto"></video></main><script>
      window.swap=id=>{player.__reactFiber$test={stateNode:player,memoizedProps:{awemeInfo:{awemeId:id,video:{duration:12000,bitRateList:[1080,720,480].map(height=>({width:Math.round(height*16/9),height,format:'mp4',playAddr:[{src:'https://example.com/'+id+'/'+height+'.mp4'}]}))}}}};player.src='/media.mp4?id='+id};swap('7000000000000000001');</script>`});
  });
  const p=ctx.pages()[0]||await ctx.newPage();p.setDefaultTimeout(7000);
  const capsule=p.locator('ameow-page-tools'),cat=capsule.locator('.download'),quality=capsule.locator('.quality'),menu=capsule.locator('.quality-menu');
  const counts=()=>worker.evaluate(()=>calls.filter(x=>x.op==='quality_options'));
  const reset=async()=>{
    await p.mouse.move(5,5);await p.goto('https://www.douyin.com/follow');await cat.waitFor();
    await worker.evaluate(()=>{calls=[];globalThis.warm=false;globalThis.fail=false;globalThis.edge=720});
    await cat.evaluate(el=>el.addEventListener('pointermove',()=>{window.pointed=Date.now()},{once:true}));
    await quality.evaluate(el=>el.addEventListener('click',()=>{
      const root=el.getRootNode(),start=performance.now();window.sample={};
      requestAnimationFrame(()=>{sample.firstFrame=!!root.querySelector('.quality-menu:not([hidden]) [data-preset]')});
      const obs=new MutationObserver(()=>{
        const m=root.querySelector('.quality-menu:not([hidden])');if(!m)return;
        if(m.querySelector('[data-cover]:enabled'))sample.fixed??=performance.now()-start;
        if(m.innerText.includes('正在读取'))sample.loading=true;
        if(m.querySelector('[data-preset]')){sample.levels=performance.now()-start;obs.disconnect()}
      });obs.observe(root,{subtree:true,childList:true,characterData:true});
    },true));
  };
  const open=async()=>{
    await cat.focus();await quality.focus();await p.keyboard.press('Enter');await menu.locator('[data-preset]').first().waitFor();
    return {...await p.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>r(window.sample)))),queries:(await counts()).length};
  };
  await reset();await cat.focus();await p.waitForTimeout(350);await cat.hover();await p.waitForTimeout(80);await p.mouse.move(5,5);await p.waitForTimeout(350);
  report.sweep=(await counts()).length;assert.equal(report.sweep,0);
  for(const [name,delay] of [['cold',0],['inflight',410],['ready',1000]]){
    await reset();if(delay){await cat.hover();await p.waitForTimeout(delay)}
    assert(!await menu.isVisible());const before=(await counts()).length;
    report[name]={before,...await open()};assert.equal(report[name].queries,1);
    if(!baseline)assert.equal(before,delay?1:0);
    if(before) report[name].hoverToLookup=(await counts())[0].time-await p.evaluate(()=>pointed);
    if(name==='ready') await writeFile(join(dir,'lookup.json'),JSON.stringify(await worker.evaluate(()=>frame)));
  }
  await p.keyboard.press('Escape');report.reopen=await open();
  if(!baseline)for(const row of [report.ready,report.reopen]){assert(!row.loading);assert(row.firstFrame);assert.equal(row.queries,1)}
  for(const delay of [0,350]){
    await reset();await p.waitForTimeout(850);if(delay){await cat.hover();await p.waitForTimeout(delay)}await cat.click();
    await capsule.locator('[data-status=accepted]').waitFor();const ops=await worker.evaluate(()=>calls.map(x=>x.op));
    report['direct'+delay]=ops;assert.equal(ops.filter(x=>x==='submit_current_page').length,1);assert.equal((await counts()).length,delay&&!baseline?1:0);
  }
  if(!baseline){
    await reset();await cat.hover();await p.mouse.wheel(0,100);await p.waitForTimeout(380);
    report.scroll=(await counts()).length;assert.equal(report.scroll,0);
    await reset();await cat.hover();const other=await ctx.newPage();await p.waitForTimeout(400);
    report.hidden=(await counts()).length;assert.equal(report.hidden,0);await other.close();
    await reset();await worker.evaluate(()=>globalThis.fail=true);await cat.hover();await p.waitForTimeout(950);
    assert.equal(await capsule.locator('.feedback').textContent(),'');await worker.evaluate(()=>globalThis.fail=false);
    report.retry=await open();assert.equal(report.retry.queries,2);
    await p.keyboard.press('Escape');await worker.evaluate(()=>{globalThis.edge=480;expire()});await p.waitForTimeout(90);
    report.expired=await open();assert.equal(report.expired.queries,3);await menu.locator('[data-preset="480"]').waitFor();
    await p.keyboard.press('Escape');
    await worker.evaluate(async()=>{
      globalThis.edge=1080;
      const [tab]=await chrome.tabs.query({active:true,currentWindow:true});
      await chrome.tabs.sendMessage(tab.id,{action:'quality-invalidated',reason:'cookies'});
    });
    report.session=await open();assert.equal(report.session.queries,4);await menu.locator('[data-preset="1080"]').waitFor();
    await reset();await cat.hover();await p.waitForTimeout(370);await p.evaluate(()=>swap('7000000000000000002'));await p.waitForTimeout(1750);await cat.waitFor();
    assert.equal((await counts()).length,1);await worker.evaluate(()=>globalThis.edge=1080);
    report.swap=await open();await menu.locator('[data-preset="1080"]').waitFor();assert.deepEqual((await counts()).map(x=>x.id),['7000000000000000001','7000000000000000002']);
  }
  report.ok=true;
}finally{await writeFile(join(dir,'report.json'),JSON.stringify(report,null,2));await ctx.close()}
