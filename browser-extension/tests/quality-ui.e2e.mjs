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
    globalThis.calls.push({op,id:o.submission?.capture.work_id ?? o.capture?.work_id,exact:o.submission?.exact_short_edge,policy:o.submission?.quality});
    const reply={version:1,request_id,ok:true};
    if(op==='subtitle_options')return s==='restricted'?{...reply,ok:false,error:'E_SUBTITLE_UNAVAILABLE'}:{...reply,subtitles:s==='empty'?[]:[{language:'zh-Hans',automatic:false},{language:'en',automatic:true}]};
    if(op==='save_subtitle'){
      if(o.url!=='https://www.douyin.com/video/7000000000000000001' || o.language!==(o.automatic?'en':'zh-Hans')) throw Error('wrong caption');
      return {...reply,saved_format:o.automatic?'vtt':'srt'};
    }
    if(op==='appearance')return {...reply,appearance:{cat_appearance:'soot',theme:globalThis.theme || 'light'}};
    if(op==='submit_audio'||op==='submit_cover')return {...reply,accepted:{task_id:'test:1',artifact:op.slice(7)}};
    if(op==='ping')return {...reply,bridge:{capabilities:[...(['captions','empty','restricted','late'].includes(s)?['subtitles_v1']:[]),'page_submit_v1','task_status_v1','clip_v1','precise_clip_v1','current_page_video_v1','current_page_ready_v1',...(['legacy','coverOnly'].includes(s)?[]:['audio_submit_v1']),...(s==='legacy'?[]:['cover_submit_v1','quality_submit_v1']),...(['legacy','policy'].includes(s)?[]:['exact_quality_v1','quality_options_v1','quality_context_v1'])]}};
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
const context=await chromium.launchPersistentContext(join(dir,'profile'),{timeout:120000,...(process.env.AMEOW_BROWSER?{executablePath:process.env.AMEOW_BROWSER}:{channel:'msedge'}),headless:true,locale:'zh-CN',viewport:{width:1100,height:760},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--disable-gpu','--no-proxy-server','--disable-background-networking','--disable-component-update','--disable-sync','--mute-audio','--load-extension='+ext,'--disable-extensions-except='+ext,'--no-first-run','--no-default-browser-check']});
const report={source:fixture.originalBuild.sourceSha256,scope:'synthetic pages and Native replies, real isolated Chromium-based browser and extension',checks:[]};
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
 await cat.waitFor();await scene('late');await open();
 const arrow=await quality.boundingBox(),panel=await menu.boundingBox();
 await p.mouse.move(arrow.x+25,panel.y-3,{steps:5});
 await p.mouse.move(panel.x+15,panel.y+24,{steps:9});
 await p.mouse.move(10,10);await p.waitForTimeout(950);
 await p.mouse.move(panel.x+22,panel.y+50,{steps:7});
 await menu.locator('.quality-heading').waitFor();assert(await menu.isVisible());
 report.pointer=true;
 await p.evaluate(()=>history.replaceState({controls:false},'',location.href));
 await p.waitForTimeout(250);report.sameEntry=await menu.isVisible();
 assert(report.sameEntry,'same-work history state closed the menu');
 await p.evaluate(()=>{document.querySelector('ameow-page-tools').remove();player.focus()});
 await menu.waitFor();assert(await menu.isVisible());
 await quality.click();assert(await menu.isHidden());await open();
 await p.mouse.click(15,15);assert(await menu.isHidden());
 for(const [sample,expected] of [['late','人工'],['empty','没有可单独'],['restricted','访问受限']]){
  await scene(sample);await open();assert(!(await calls()).some(x=>x.op==='subtitle_options'));
  await menu.locator('[data-subtitle]').click();await menu.getByText(expected,{exact:false}).first().waitFor();
  if(sample==='late'){
    await p.waitForTimeout(1900);assert.equal(await menu.locator('[data-preset]').count(),0);
    await menu.screenshot({path:join(dir,'subtitles.png')});
    for (const [title,format] of [['zh-Hans','SRT'],['en','VTT']]) {
      await menu.locator('[title="'+title+'"]').click();await menu.getByText('字幕已保存 · '+format).waitFor();
    }
    assert.equal((await calls()).filter(x=>x.op==='save_subtitle').length,2);
  }
  await p.keyboard.press('Escape');assert(await menu.isHidden());
 }
 report.subtitles=true;
 await scene('normal');await cat.click();await p.waitForTimeout(400);
 report.direct=await calls();assert.equal(report.direct.filter(x=>x.op==='quality_options').length,0);assert.equal(report.direct.filter(x=>x.op==='submit_current_page').length,1);
 await p.reload();await cat.waitFor();
 for(const [s,expected] of Object.entries({normal:['2160','1080','720','480'],portrait:['1080','720','480'],single:['720'],fail:['Highest','Balanced','Saver'],unknown:['Highest','Balanced','Saver'],policy:['Highest','Balanced','Saver'],legacy:[],mixed:['2160','720'],narrow:['2160','720']})){
  const rows=await check(s);assert.deepEqual(rows,expected);
  assert.doesNotMatch(await menu.innerText(),/按默认下载|Download with default/);
  if(s==='legacy')assert.equal(await menu.locator('button').count(),0);
  if(s==='fail')assert.match(await menu.innerText(),/点击猫头/);
  assert.equal(await menu.locator('.quality-more').count(),0);
  if(s==='narrow')assert(!(await menu.innerText()).includes('4K'));
  if(s==='mixed')assert((await menu.innerText()).includes('4K'));
  await p.keyboard.press('Escape');
 }
 assert.deepEqual(await check('more'),['2160','1080','720','480']);
 const audio=menu.locator('[data-audio]'),cover=menu.locator('[data-cover]');
 for(const [row,label] of [[audio,'仅下载音频'],[cover,'下载封面']]){
  assert.equal(await row.innerText(),label);
  const icon=row.locator('svg[aria-hidden=true]');
  assert.equal((await icon.boundingBox()).width,16);
  assert(await icon.evaluate(el=>getComputedStyle(el).stroke===getComputedStyle(el.parentNode).color));
 }
 for(const theme of ['light','dark']){
  await worker.evaluate(theme=>{globalThis.theme=theme;return chrome.storage.local.set({appearance:{cat_appearance:'soot',theme}})},theme);
  await p.locator('ameow-page-tools[data-theme='+theme+']').waitFor({state:'attached'});
  await menu.screenshot({path:join(dir,'quality-'+theme+'.png')});
 }
 assert.match(await menu.innerText(),/≈42.2 MB/);
 await menu.locator('.quality-more').click();await p.mouse.move(0,0);
 assert.deepEqual(await menu.locator('[data-preset]').evaluateAll(b=>b.map(v=>v.dataset.preset)),['2160','1440','1080','720','540','480','360']);
 assert.equal(await menu.locator('[data-cover]').count(),1);
 assert.equal((await calls()).filter(x=>x.op==='quality_options').length,1);
 await menu.evaluate(el=>el.style.maxHeight='170px');await menu.hover();await p.mouse.wheel(0,260);
 await p.waitForFunction(()=>document.querySelector('ameow-page-tools').shadowRoot.querySelector('.quality-menu').scrollTop>0);
 assert(await menu.isVisible());await menu.evaluate(el=>{el.style.maxHeight='440px';el.scrollTop=0});
 await menu.screenshot({path:join(dir,'expanded.png')});await p.keyboard.press('Escape');
 await scene('late');await cat.hover();await quality.focus();await p.keyboard.press('Enter');
 const first=menu.locator('button').first();
 const focused=button=>button.evaluate(el=>el===el.getRootNode().activeElement);
 assert(await focused(first));assert(await focused(audio));assert(await first.isEnabled());assert(await cover.isEnabled());
 await p.keyboard.press('Tab');assert(await focused(cover));
 await p.keyboard.press('ArrowUp');assert(await focused(audio));
 await p.keyboard.press('ArrowDown');assert(await focused(cover));
 const before=await cover.boundingBox();await menu.locator('.quality-heading').waitFor();
 assert(await focused(cover));assert.deepEqual(await cover.boundingBox(),before);
 await p.keyboard.press('Escape');assert(await focused(quality));report.keyboard=true;
 for(const [s,target] of [['coverOnly',cover],['legacy',quality]]){
  await scene(s);await quality.press('ArrowDown');await menu.locator('.quality-heading').waitFor();
  assert(await focused(target));await p.keyboard.press('Escape');
 }
 report.artifacts=[];
 for(const [row,op] of [[audio,'submit_audio'],[cover,'submit_cover']]){
  await scene('late');await open();const icon=await row.locator('svg').boundingBox();
  await p.mouse.click(icon.x+8,icon.y+8);await menu.locator('p').filter({hasText:/已加入队列/}).waitFor();
  const submissions=(await calls()).filter(x=>x.op.startsWith('submit_'));
  assert.deepEqual(submissions.map(x=>x.op),[op]);report.artifacts.push(submissions);
  await p.keyboard.press('Escape');assert(await menu.isHidden());
 }
 await scene('late');await open();await cat.click();await capsule.locator('.toolbar[data-status=accepted]').waitFor();
 report.whileReading=await calls();assert.equal(report.whileReading.filter(x=>x.op==='submit_current_page').length,1);
 await p.evaluate(()=>switchWork('7000000000000000002'));await p.waitForTimeout(1100);await cat.waitFor();await scene('late');await open();await p.waitForTimeout(150);await p.evaluate(()=>switchWork('7000000000000000003'));await p.waitForTimeout(2100);assert.equal(await menu.isVisible(),false);
 await check('normal');await menu.locator('[data-preset="1080"]').click();
 await capsule.locator('.toolbar[data-status=accepted]').waitFor();
 await capsule.locator('.toolbar:not([data-status]) .download:enabled').waitFor();
 await p.waitForTimeout(700); // Cross the previous 1.2s first status check.
 assert.equal(await capsule.locator('.feedback').textContent(),'');
 report.exact=await calls();assert.equal(report.exact.filter(x=>x.op==='task_status').length,0);
 assert.deepEqual(report.exact.filter(x=>x.op==='submit_current_page'),[{op:'submit_current_page',id:'7000000000000000003',exact:1080,policy:null}]);
 await scene('normal');await cat.click();await capsule.locator('.toolbar[data-status=accepted]').waitFor();
 report.afterExact=await calls();
 assert.deepEqual(report.afterExact.filter(x=>x.op==='submit_current_page'),[{op:'submit_current_page',id:'7000000000000000003',exact:undefined,policy:null}]);
 await p.evaluate(()=>{
   const frame=document.querySelector('main');frame.removeAttribute('role');
   const layer=document.createElement('section');layer.setAttribute('role','dialog');
   frame.before(layer);layer.append(frame);
   const behind=player.cloneNode();behind.id='behind';behind.setAttribute('data-preload','true');layer.append(behind);
   window.listWork=(id,tab)=>{
     history.replaceState(null,'','/user/self?showTab='+tab+'&modal_id='+id);
     layer.dataset.awemeId=id;delete player.__reactFiber$test;
     layer.__reactFiber$test={stateNode:layer,memoizedProps:{awemeInfo:{awemeId:id,video:{playAddr:[{src:'https://media.example.com/file.mp4'}]}}}};
   };
   listWork('7000000000000000004','favorite');
 });
 for(const [tab,id] of [['favorite','7000000000000000004'],['favorite','7000000000000000005'],['like','7000000000000000006']]){
   await p.evaluate(([id,tab])=>listWork(id,tab),[id,tab]);await cat.waitFor();await scene('normal');await open();
   await menu.locator('.quality-heading').waitFor();assert.equal((await calls()).find(x=>x.op==='quality_options').id,id);
   await p.keyboard.press('Escape');
 }
 await capsule.locator('.select').click();await p.locator('.ameow-peek[open]').waitFor();
 await p.waitForTimeout(1700);assert(await p.locator('.ameow-peek[open]').isVisible());
 await p.keyboard.press('Escape');await p.locator('.ameow-peek').waitFor({state:'detached'});await cat.waitFor();
 report.listPeek=true;
 report.ok=true;
}finally{await writeFile(join(dir,'report.json'),JSON.stringify(report,null,2));await context.close()}
