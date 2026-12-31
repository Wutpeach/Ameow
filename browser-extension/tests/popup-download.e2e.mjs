// From repository root: node browser-extension/tests/popup-download.e2e.mjs <fresh-dir> <12s mp4> [isolated-host-directory] [versioned-bin-directory]
import {chromium} from 'playwright-core';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {randomUUID,createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {prepareIsolatedExtension} from './isolation.mjs';
import {openActionPopup} from './action-popup.mjs';
const dir=resolve(process.argv[2]), file=resolve(process.argv[3]), cold=process.argv[4];
await mkdir(dir);
const env=Object.fromEntries(Object.entries(process.env).filter(([key])=>!/^AMEOW_/i.test(key)));
const ext=join(dir,'extension'),host='org.ameow.browser_sessions.fixture.popup_'+randomUUID().replaceAll('-','');
const fixture=await prepareIsolatedExtension(resolve('browser-extension/dist'),ext,host);
function fakeNative(allowed,cold) {
  const calls=globalThis.calls=[];
  let sites=[];
  chrome.cookies.getAll=async()=>{calls.push({op:'cookies'});return []};
  chrome.runtime.sendNativeMessage=async(name,frame)=>{
    if(name!==allowed) throw Error('Unexpected host');
    const {operation:o,request_id}=frame,op=o.operation,capture=o.submission?.capture || o.capture;
    calls.push({op,id:capture?.work_id,site:capture?.site,exact:o.submission?.exact_short_edge,hash:o.identity?.sourceSha256});
    if(capture && /secret-fixture|cookie|password/i.test(JSON.stringify(capture))) throw Error('Unexpected data');
    const reply={version:1,ok:true,request_id,sites};
    if(op==='appearance') return {...reply,appearance:{theme:'light',cat_appearance:'classic'}};
    if(op==='ping')return {...reply,bridge:{capabilities:['page_submit_v1','clip_v1','current_page_video_v1','official_page_v1','quality_options_v1','quality_submit_v1','cover_submit_v1','exact_quality_v1','quality_context_v1']}};
    if(op==='quality_options') {
      if(cold && !globalThis.forwarded) {
        globalThis.forwarded=frame;
        return new Promise(resolve=>globalThis.reply=resolve);
      }
      await new Promise(resolve=>setTimeout(resolve,350));
      const levels=[2160,1440,1080,720,720,480,360].map(short_edge=>({short_edge,width:short_edge*2,height:short_edge,size_bytes:1234000}));
      return {...reply,quality_options:{levels,default_quality:'Balanced'}};
    }
    if(op==='submit_current_page') {globalThis.lastSubmit=frame;await new Promise(resolve=>setTimeout(resolve,120));return {...reply,accepted:{task_id:'fixture:1'}};}
    if(op==='list' && globalThis.offline) return {...reply,ok:false,error:'E_BRIDGE'};
    if(op==='authorize') sites=[{site:o.site,source_id:o.source_id,grant_id:o.grant_id,source_name:o.source_name,cookie_count:0,skipped_partitioned:0,synced_at:1}];
    if(op==='revoke') sites=[];
    return {...reply,sites};
  };
  chrome.runtime.connectNative=name=>{
    let receive;
    return {onMessage:{addListener(fn){receive=fn}},onDisconnect:{addListener(){}},disconnect(){},
      postMessage(frame){chrome.runtime.sendNativeMessage(name,frame).then(receive)}};
  };
}
const bg=join(ext,'background.js');
await writeFile(bg,'('+fakeNative.toString()+')('+JSON.stringify(host)+','+Boolean(cold)+');'+await readFile(bg,'utf8'));
const report={source:fixture.originalBuild.sourceSha256,scope:'Headless Edge action Popup. Intercepted fixtures, empty Cookie API, simulated sessions/submission. Only cold quality can be forwarded to an isolated native host.',checks:[]};
const ctx=await chromium.launchPersistentContext(join(dir,'profile'),{channel:'msedge',env,headless:true,locale:'zh-CN',viewport:{width:980,height:640},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--no-proxy-server','--mute-audio','--disable-sync','--disable-background-networking','--disable-component-update','--load-extension='+ext,'--disable-extensions-except='+ext]});
const dy='7000000000000000001',note='abcdef123456789012345678',wb='5123456789012345';
const urls=['https://www.douyin.com/follow','https://www.xiaohongshu.com/explore/'+note,'https://weibo.com/detail/'+wb];
let popup;
try {
  const worker=ctx.serviceWorkers()[0]||await ctx.waitForEvent('serviceworker');
  const cdp=await ctx.browser().newBrowserCDPSession();
  const p=ctx.pages()[0]; p.setDefaultTimeout(6000);p.setDefaultNavigationTimeout(45000);
  await ctx.route('**/*',async route=>{
    const url=new URL(route.request().url());
    if(url.pathname==='/media.mp4') return route.fulfill({path:file,contentType:'video/mp4'});
    if(!urls.includes(url.href)) return route.abort();
    await route.fulfill({contentType:'text/html',body:'<!doctype html><style>body{margin:30px;background:#eee}video,main{width:860px;height:484px;position:relative;display:block}</style><div class="note-detail-mask" note-id="'+note+'"><div id="noteContainer"><main class="player-el xhs-pip-player-el"><video id="player" muted autoplay loop src="/media.mp4"></video></main></div></div><script>('+function(dy,note,wb){
      const player=document.querySelector('video');
      const rows=[[1920,1080],[1280,720],[854,480]].map(([width,height])=>({width,height,format:'mp4',playAddr:[{src:'https://example.com/'+height+'.mp4'}]}));
      player.__reactFiber$test={stateNode:player,memoizedProps:{awemeInfo:{awemeId:dy,private:'secret-fixture',video:{duration:12000,bitRateList:rows}}}};
      window.__INITIAL_STATE__={note:{currentNoteId:note,noteDetailMap:{[note]:{note:{noteId:note,type:'video',video:{media:{stream:{h264:[{width:640,height:360,duration:12000,masterUrl:'https://example.com/video.mp4'}]}}}}}}}};
      player.__vueParentComponent={props:{mblog:{idstr:wb,page_info:{media_info:{stream_url:'https://example.com/video.mp4'}}}}};
    }.toString()+')('+[dy,note,wb].map(v=>JSON.stringify(v)).join(',')+')</script>'});
  });
  const wait=async fn=>{for(let n=0;n<80;n++){if(await fn())return;await p.waitForTimeout(70)}throw Error('Timeout: '+fn)};
  const calls=()=>worker.evaluate(()=>calls);
  const lookups=async()=> (await calls()).filter(c=>c.op==='quality_options').length;
  const submits=async()=> (await calls()).filter(c=>c.op==='submit_current_page');
  const open=async()=>{popup=await openActionPopup(worker,cdp,dir);};
  const check=async expression=>wait(()=>popup.evaluate(expression));
  const ready=()=>check('!document.querySelector("#download").disabled');
  const cat=p.locator('ameow-page-tools .download');
  const shot=async name=>p.screenshot({path:join(dir,name+'.png'),clip:{x:678,y:30,width:212,height:70}});
  const state=()=>worker.evaluate(async()=>{
    const [tab]=await chrome.tabs.query({active:true,currentWindow:true});
    return (await chrome.scripting.executeScript({target:{tabId:tab.id},func:()=>{
      const t=globalThis.ameowPageTools;
      return {width:t?.toolbar?.offsetWidth,mode:t?.catMotion?.mode,ack:t?.toolbar?.dataset.status,text:t?.root?.querySelector('.feedback')?.textContent};
    }}))[0].result;
  });
  await p.goto(urls[0]);await p.evaluate(()=>player.pause());await cat.waitFor();await cat.hover();await p.waitForTimeout(410);
  assert.equal((await state()).mode,'play');await shot('cat');
  await cat.click();await wait(async()=> (await state()).ack==='accepted');await shot('accepted');
  const first=await worker.evaluate(()=>lastSubmit);
  assert.equal(first.operation.submission.capture.document_url,urls[0]);
  assert.equal(first.operation.submission.capture.url,'https://www.douyin.com/video/'+dy);
  await writeFile(join(dir,'default.json'),JSON.stringify(first));
  await p.mouse.move(70,180);await p.waitForTimeout(1050);assert.equal((await state()).text,'');
  await cat.hover();await p.waitForTimeout(420);assert.equal((await state()).mode,'play');await shot('reentry');
  assert.equal((await submits()).length,1);assert(!(await calls()).some(c=>c.op==='quality_options'));
  report.checks.push('cat ack, reentry, one submit without lookup');
  await p.mouse.move(70,180);await p.waitForTimeout(520);
  await cat.hover();await p.mouse.move(70,180);await p.waitForTimeout(500);assert.notEqual((await state()).mode,'play');
  await cat.hover();await p.waitForTimeout(1950);assert.notEqual((await state()).mode,'play');
  await p.mouse.move(70,180);await p.emulateMedia({reducedMotion:'reduce'});await cat.hover();await p.waitForTimeout(440);
  assert.notEqual((await state()).mode,'play');await p.emulateMedia({reducedMotion:'no-preference'});
  report.checks.push('early exit, no loop, reduced motion');
  if(process.env.AMEOW_MOTION_EVIDENCE==='1') {
    report.motion={};
    for (const cat_appearance of ['classic','ameow_blue','apricot','milk','ginger','soot','huajuan','waipi','jojo','huoguo']) {
      await p.mouse.move(70,180);await worker.evaluate(cat_appearance=>chrome.storage.local.set({appearance:{theme:'light',cat_appearance}}),cat_appearance);
      await p.waitForTimeout(550);await cat.hover();
      const start=performance.now(),times=[];
      while(performance.now()-start<1900) {
        times.push(Math.round(performance.now()-start));await shot(cat_appearance+'-'+times.length);
      }
      report.motion[cat_appearance]=times;
    }
  }
  await open();await ready();await popup.screenshot('popup.png');
  assert.equal((await popup.metrics()).bodyWidth,276);
  assert(!(await calls()).some(c=>['cookies','quality_options','task_status'].includes(c.op)));
  await popup.click('#toggle-tools');await cat.waitFor({state:'detached'});
  await popup.close();await open();await ready();await popup.click('#download-options');
  if(cold){
    await wait(()=>worker.evaluate(()=>!!globalThis.forwarded));
    const frame=await worker.evaluate(()=>forwarded);assert.equal(frame.operation.operation,'quality_options');
    // Signed offline components are discovered relative to the actual versioned executable path.
    const root=join(cold,'owner'),bin=process.argv[5] ? resolve(process.argv[5]) : join(cold,'bin'),run=(exe,args,input)=>spawnSync(join(bin,exe),args,{input,env,windowsHide:true,timeout:30000});
    const stopped=()=>JSON.parse(run('ameow-cli.exe',['--instance-root',root,'list','--json']).stdout).error.code;
    assert.equal(stopped(),'E_NOT_RUNNING');
    const data=Buffer.from(JSON.stringify(frame)),size=Buffer.alloc(4);size.writeUInt32LE(data.length);
    const out=run('ameow-browser-host.exe',['chrome-extension://'+fixture.originalBuild.extensionId+'/','--instance-root',root],Buffer.concat([size,data]));
    const reply=JSON.parse(out.stdout.subarray(4));assert(reply.ok,JSON.stringify(reply));
    assert.deepEqual(reply.quality_options.levels.map(l=>l.short_edge),[1080,720,480]);
    report.cold={host:createHash('sha256').update(await readFile(join(bin,'ameow-browser-host.exe'))).digest('hex'),before:'E_NOT_RUNNING',after:stopped(),levels:reply.quality_options.levels};
    assert.equal(report.cold.after,'E_NOT_RUNNING');await worker.evaluate(value=>reply(value),reply);
  }
  await check(`!!document.querySelector('[data-choice="720"]')`);await popup.screenshot('quality.png');
  await popup.click('[data-choice="720"]');await wait(async()=> (await submits()).length===2);
  await writeFile(join(dir,'exact.json'),JSON.stringify(await worker.evaluate(()=>lastSubmit)));
  assert.equal((await submits())[1].exact,720);await p.waitForTimeout(220);
  assert(await popup.evaluate('document.querySelector("#download").disabled'));
  await check('document.querySelector("#download").textContent.includes("已加入队列")');
  await popup.screenshot('queued.png');await popup.click('#download');assert.equal((await submits()).length,2);await popup.close();
  report.checks.push('disabled capsule, menu and single exact submission');
  await open();await ready();await popup.click('#download-options');
  await popup.move(238,85);await popup.move(225,104);await popup.move(127,175);await popup.move(3,50);
  await p.evaluate(()=>history.replaceState({controls:true},'',location.href));
  await ctx.addCookies([{name:'stat',value:'fixture',url:'https://www.douyin.com/'}]);
  await check('document.querySelectorAll("[data-choice]").length===5');
  await popup.move(152,178);assert(await popup.evaluate('!document.querySelector("#download-menu").hidden'));
  report.checks.push('pointer down, diagonal, leave, same URL history and anonymous cookie preserve Popup menu');
  await popup.evaluate('document.querySelector("#download-menu button:last-child").scrollIntoView({block:"nearest"})');
  await popup.click('#download-menu button:last-child');await check('document.querySelectorAll("[data-choice]").length===7');
  await popup.screenshot('more.png');
  await popup.evaluate(`document.querySelector('[data-choice="720"]').scrollIntoView({block:'nearest'})`);
  await p.evaluate(()=>{player.__reactFiber$test.memoizedProps.awemeInfo.awemeId='7000000000000000002'});
  await popup.click('[data-choice="720"]');await check('document.querySelector("#download").disabled');assert.equal((await submits()).length,2);
  await popup.close();report.checks.push('more, dedup, changed work rejected');
  // Reuse the same paused node and URL. The ID changed first, so it must
  // stay unbound until the matching player source arrives.
  await open();await check('document.querySelector("#toggle-tools:enabled:not([data-initial-value])")?.getAttribute("aria-pressed")==="false"');
  await popup.click('#toggle-tools');await check('document.querySelector("#toggle-tools").getAttribute("aria-pressed")==="true"');await popup.close();
  await p.evaluate(()=>{player.src='/media.mp4?work=2';player.pause()});
  await p.waitForFunction(()=>player.readyState>=2);
  await cat.waitFor();await cat.hover();await p.locator('ameow-page-tools .quality').click();
  await p.locator('[data-preset="720"]').waitFor();
  assert.equal((await calls()).filter(c=>c.op==='quality_options').at(-1).id,'7000000000000000002');
  await p.evaluate(()=>{player.src='/media.mp4?work=3';player.pause()});
  await p.waitForFunction(()=>player.readyState>=2);await cat.waitFor({state:'detached'});
  await p.evaluate(()=>player.__reactFiber$test.memoizedProps.awemeInfo.awemeId='7000000000000000003');
  await cat.waitFor();await cat.hover();await p.locator('ameow-page-tools .select').click();
  await p.locator('.ameow-peek[open]').waitFor();await p.waitForTimeout(1200);
  assert(await p.locator('.ameow-peek[open]').isVisible());
  await p.keyboard.press('Escape');await p.locator('.ameow-peek').waitFor({state:'detached'});
  await cat.waitFor();assert.equal((await submits()).length,2);
  report.checks.push('paused follow, same URL ID-first and source-first switches, menu revocation, Peek restore');
  await p.goto(urls[0]);await p.waitForFunction(()=>player.readyState>=2);await open();await ready();
  const prior=await lookups();await popup.click('#download-options');await wait(async()=>await lookups()>prior);await p.evaluate(()=>history.replaceState(null,'','/jingxuan?modal_id=7000000000000000003'));
  await check('document.querySelector("#download-menu").hidden');await popup.close();
  await p.goto(urls[0]);await p.evaluate(()=>document.querySelector('main').append(document.querySelector('video').cloneNode(true)));
  await open();await check('document.querySelector("#download").textContent.includes("未识别到视频")');await popup.screenshot('ambiguous.png');assert(await popup.evaluate('document.querySelector("#download").disabled'));await popup.close();
  for(const index of [1,2]) {
    await p.goto(urls[index]);await cat.waitFor();await open();await ready();await popup.click('#download');
    await wait(async()=> (await submits()).length===index+2);assert.equal((await submits()).at(-1).id,index===1?note:wb);
    await p.waitForTimeout(250);await popup.close();
    if(index===1){
      await p.evaluate(()=>{const c=document.createElement('canvas');c.width=640;c.height=360;const s=c.captureStream(10);player.srcObject=s;player.play();setInterval(()=>c.getContext('2d').fillRect(0,0,640,360),80)});
      await p.waitForTimeout(1100);await cat.hover();await p.waitForTimeout(410);
      const short=await state();assert.equal(short.width,106);assert.equal(short.mode,'play');await shot('short');report.short=short;
    }
  }
  report.checks.push('ambiguous disabled, XHS stream short and Weibo exact identity');
  assert(!(await calls()).some(c=>['cookies','task_status'].includes(c.op)));
  await worker.evaluate(()=>globalThis.offline=true);await open();await check('document.querySelector("#connection").hasAttribute("data-error")');await popup.screenshot('offline.png');
  await worker.evaluate(()=>globalThis.offline=false);await popup.click('#download');await check('document.querySelector("#connection").hasAttribute("data-ready")');
  await popup.click('#authorize');await popup.click('#confirm-authorize');await check('!document.querySelector("#sync").hidden');
  await p.waitForTimeout(2400);await popup.screenshot('authorized.png');
  await popup.click('#download-options');await check(`!!document.querySelector('[data-choice="720"]')`);
  await ctx.addCookies([{name:'fixture_session',value:'changed',url:'https://weibo.com/'}]);
  await check('document.querySelector("#download-menu").textContent.includes("重新读取画质")');
  assert(await popup.evaluate('!document.querySelector("#download-menu").hidden && !document.querySelector("[data-choice]")'));
  await popup.click('#download-menu button');await check(`!!document.querySelector('[data-choice="720"]')`);
  await popup.click('#download-options');report.checks.push('authorized cookie discards stale choices and supports explicit refresh');
  await popup.click('#toggle-tools');await cat.waitFor({state:'detached'});
  assert(await popup.evaluate('!document.querySelector("#sync").hidden'));
  await popup.click('#toggle-tools');await cat.waitFor();await popup.click('#site-actions');await popup.click('#revoke');
  await check('!document.querySelector("#authorize").hidden');await cat.waitFor();
  assert((await calls()).some(c=>c.op==='revoke'));report.checks.push('offline recovery, explicit authorization and revoke without hiding capsule');
  await worker.evaluate(()=>chrome.storage.local.set({appearance:{theme:'dark',cat_appearance:'ginger'}}));
  await p.waitForTimeout(250);await popup.screenshot('dark.png');
  await popup.close();await p.goto(urls[0]);await p.waitForFunction(()=>player.readyState>=2);
  const original=await worker.evaluate(async()=> (await chrome.tabs.query({active:true,currentWindow:true}))[0]);
  await open();await ready();const beforeTab=await lookups();await popup.click('#download-options');
  await wait(async()=>await lookups()>beforeTab);
  await worker.evaluate(()=>chrome.tabs.create({url:'about:blank',active:true}));
  await p.waitForTimeout(650);assert.equal((await submits()).length,4);
  assert.equal(await worker.evaluate(async()=> (await chrome.runtime.getContexts({contextTypes:['POPUP']})).length),0);
  popup=null;
  await worker.evaluate(id=>chrome.tabs.update(id,{active:true}),original.id);
  report.checks.push('tab change during lookup, no extra submit');
  assert.equal((await calls()).find(c=>c.op==='report_extension_identity').hash,report.source);
  assert(!(await calls()).some(c=>c.op==='task_status'));
  report.ok=true;
} finally {
  report.calls=await ctx.serviceWorkers()[0]?.evaluate(()=>calls).catch(()=>[]);
  if(popup && !report.ok)report.last=await popup.evaluate('document.body.innerText').catch(()=>null);
  await writeFile(join(dir,'report.json'),JSON.stringify(report,null,2));await ctx.close();
}
