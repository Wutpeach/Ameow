// Run from the repository root with a fresh evidence directory and an owned MP4.
import {chromium} from 'playwright-core';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {randomUUID} from 'node:crypto';
import assert from 'node:assert/strict';
import {prepareIsolatedExtension} from './isolation.mjs';
import {openActionPopup} from './action-popup.mjs';
const dir=resolve(process.argv[2]), bytes=await readFile(resolve(process.argv[3]));
await mkdir(dir);
const host='org.ameow.browser_sessions.fixture.pin_'+randomUUID().replaceAll('-','');
const ext=join(dir,'extension'), fixture=await prepareIsolatedExtension(resolve('browser-extension/dist'),ext,host);
function fakeNative(allowed) {
  const submits=globalThis.submits=[], polls=globalThis.polls=[];
  const tasks=new Map();
  chrome.runtime.connectNative=name=>{
    let receive;
    return {onMessage:{addListener(fn){receive=fn}},onDisconnect:{addListener(){}},disconnect(){},
      postMessage(frame){chrome.runtime.sendNativeMessage(name,frame).then(receive)}};
  };
  chrome.cookies.getAll=async()=>[];
  chrome.runtime.sendNativeMessage=async(name,{operation:o,request_id})=>{
    if(name!==allowed) throw Error('Unexpected native host');
    const reply={version:1,ok:true,request_id,sites:[]};
    if(o.operation==='appearance')return {...reply,appearance:{theme:'light',cat_appearance:'classic'}};
    if(o.operation==='ping' && globalThis.blockNextPing) {
      globalThis.blockNextPing=false;
      await new Promise(resolve=>{globalThis.resumePing=resolve;});
    }
    if(o.operation==='ping')return {...reply,bridge:{capabilities:['page_submit_v1','quality_submit_v1','cover_submit_v1','audio_submit_v1','task_status_v1']}};
    if(o.operation.startsWith('submit')) {
      const task_id='test:'+submits.push(o);
      tasks.set(task_id,o.operation);
      if(o.operation==='submit')return {...reply,accepted:{task_id,job_id:submits.length}};
      if(o.operation==='submit_audio')return {...reply,accepted:{task_id,artifact:'audio'}};
      throw Error('Unexpected submit variant: '+o.operation);
    }
    if(o.operation==='task_status') {
      polls.push(o.task_id);
      if(tasks.get(o.task_id)!=='submit_audio')throw Error('Unexpected video status read');
      return {...reply,task:{task_id:o.task_id,phase:'Failure',resources_released:true,failure:{code:'E_AUDIO_MISSING'}}};
    }
    return reply;
  };
}
const bg=join(ext,'background.js');
await writeFile(bg,'('+fakeNative.toString()+')('+JSON.stringify(host)+');'+await readFile(bg,'utf8'));
const ctx=await chromium.launchPersistentContext(join(dir,'profile'),{channel:'msedge',headless:true,locale:'zh-CN',viewport:{width:1080,height:760},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--mute-audio','--no-proxy-server','--host-resolver-rules=MAP * ~NOTFOUND','--disable-sync','--disable-background-networking','--disable-component-update','--load-extension='+ext,'--disable-extensions-except='+ext]});
try {
  const worker=ctx.serviceWorkers()[0]||await ctx.waitForEvent('serviceworker');
  const cdp=await ctx.browser().newBrowserCDPSession();
  const origin='https://www.pinterest.com';
  const pin=id=>'<div data-test-id="pin-closeup" data-pin-id="'+id+'"><div style="position:relative;width:640px"><video width="640" height="360" muted loop autoplay src="/sample.mp4?'+id+'"></video></div></div>';
  await ctx.route('**/*',route=>{
    const u=new URL(route.request().url());
    if(u.origin!==origin)return route.abort();
    if(u.pathname==='/sample.mp4')return route.fulfill({contentType:'video/mp4',body:bytes});
    return route.fulfill({contentType:'text/html',body:'<!doctype html><main>'+pin(123)+'</main>'});
  });
  const page=await ctx.newPage();page.setDefaultTimeout(12000);
  await page.goto(origin+'/pin/123/?tracking=discard');
  const cat=page.locator('ameow-page-tools .download');
  const calls=()=>worker.evaluate(()=>globalThis.submits);
  const polls=()=>worker.evaluate(()=>globalThis.polls);
  const cases=[], expected=[];
  const video=id=>({operation:'submit',url:origin+'/pin/'+id+'/',clip:null});
  const wait=async (test,label)=>{
    for(let i=0;i<100;i++) {
      if(await test())return;
      await page.waitForTimeout(60);
    }
    throw Error(label+': '+JSON.stringify(await calls()));
  };
  const submitted=async (operation,label)=>{
    expected.push(operation);
    await wait(async()=>(await calls()).length>=expected.length,label);
    assert.deepEqual(await calls(),expected);
    cases.push(label);
  };
  const change=async(path,html)=>{
    await page.mouse.move(950,650);
    await page.evaluate(([path,html])=>{
      history.pushState(null,'',path);
      document.querySelector('main').innerHTML=html;
    },[path,html]);
  };
  const detail=id=>change('/pin/'+id+'/?tracking=discard',pin(id));
  const card=id=>'<div data-test-id="pin"><a href="/pin/'+id+'/?ref=discard">Pin</a>'+
    pin(id).replace('pin-closeup','video').replace(' data-pin-id="'+id+'"','')+'</div>';
  let popup;
  const open=async()=>{popup=await openActionPopup(worker,cdp,dir);};
  const ready=expression=>wait(()=>popup.evaluate(expression),expression);
  const toggle=async enabled=>{
    await open();
    await ready('!document.querySelector("#toggle-tools").hidden');
    await popup.click('#toggle-tools');
    await ready('document.querySelector("#toggle-tools").getAttribute("aria-pressed")==="'+enabled+'"');
    await popup.close();
  };

  await cat.hover();await cat.click();
  await submitted(video(123),'detail cat');
  await page.locator('ameow-page-tools [data-status="accepted"]').waitFor();
  await toggle(false);
  await cat.waitFor({state:'detached'});
  await detail(234);
  await page.waitForFunction(()=>document.querySelector('video')?.readyState>=2);
  await open();
  await ready('!document.querySelector("#download").disabled');
  assert.equal(await cat.count(),0);
  await popup.click('#download');
  await submitted(video(234),'disabled capsule, action Popup primary');
  await ready('/已加入队列|Added to queue/i.test(document.querySelector("#download").textContent)');
  await popup.close();
  await toggle(true);
  await cat.waitFor();

  await change('/?tracking=discard',card(345));
  await cat.hover();await cat.click();
  await submitted(video(345),'unique feed permalink');
  await detail(456);
  await cat.hover();
  await worker.evaluate(()=>{globalThis.blockNextPing=true;});
  await cat.click();
  await wait(()=>worker.evaluate(()=>!!globalThis.resumePing),'held capability check');
  await detail(567);
  await cat.waitFor();
  await worker.evaluate(()=>{globalThis.resumePing();delete globalThis.resumePing;});
  await open();
  await ready('!document.querySelector("#download").disabled');
  // Keep the Popup open while the page changes underneath its bound action.
  await detail(568);
  await cat.waitFor();
  await popup.click('#download');
  await ready('/视频已切换|Video changed/i.test(document.querySelector("#download-status").textContent)');
  await popup.close();
  assert.deepEqual(await calls(),expected);
  cases.push('navigation during ping and stale Popup rejected');
  await change('/search/pins/?q=discard',card(601)+card(602));
  await page.waitForFunction(()=>[...document.querySelectorAll('video')].every(v=>v.readyState>=2));
  await cat.waitFor({state:'detached'});
  await open();
  await ready('/未识别到视频|No video found/i.test(document.querySelector("#download").textContent)');
  await ready('document.querySelector("#download-split").hidden && document.querySelector("#download").disabled');
  await popup.close();
  await change('/pin/678/','<img alt="image only">');
  await open();
  await ready('/未识别到视频|No video found/i.test(document.querySelector("#download").textContent)');
  assert.equal(await popup.evaluate('document.querySelector("#download-split").hidden'),true);
  await popup.close();
  assert.equal(await cat.count(),0);
  assert.deepEqual(await calls(),expected);
  assert.deepEqual(await polls(),[]);
  cases.push('ambiguous feed and image hidden, no video polls');

  await detail(701);
  await cat.hover();await page.locator('ameow-page-tools .quality').click();
  await page.locator('ameow-page-tools [data-audio]').click();
  await page.locator('ameow-page-tools .quality-menu p').filter({hasText:/没有可用音轨|no available audio/i}).waitFor();
  await submitted({operation:'submit_audio',url:origin+'/pin/701/'},'capsule missing audio');
  await detail(789);await cat.waitFor();
  await open();
  await ready('!document.querySelector("#download-options").disabled');
  await popup.click('#download-options');
  await ready('!!document.querySelector("[data-choice=audio]")');
  await popup.click('[data-choice="audio"]');
  await ready('/没有可用音轨|no available audio/i.test(document.querySelector("#download-status").textContent)');
  await submitted({operation:'submit_audio',url:origin+'/pin/789/'},'Popup missing audio');
  assert.match(await popup.evaluate('document.querySelector("#download-status").textContent'),/没有可用音轨|no available audio/i);
  await popup.close();
  await change('/pin/901/',pin(901)+pin(901));
  await page.waitForFunction(()=>[...document.querySelectorAll('video')].every(v=>v.readyState>=2));
  await cat.waitFor({state:'detached'});
  assert.deepEqual(await polls(),['test:4','test:5']);
  assert.deepEqual(await calls(),expected);
  await writeFile(join(dir,'report.json'),JSON.stringify({hash:fixture.originalBuild.sourceSha256,browser:ctx.browser().version(),cases,submissions:await calls(),statusReads:await polls(),scope:'Isolated headless Edge, owned media, intercepted pages and Native replies'},null,2));
} finally {await ctx.close();}
