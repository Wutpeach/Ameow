// node tests/x-player.e2e.mjs <fresh folder> <owned mp4>, run in the isolated extension snapshot.
import {chromium} from 'playwright-core';
import assert from 'node:assert/strict';
import {resolve,join} from 'node:path';
import {mkdir,writeFile,readFile} from 'node:fs/promises';
import {randomUUID} from 'node:crypto';
import {prepareIsolatedExtension} from './isolation.mjs';
const dir=resolve(process.argv[2]),file=resolve(process.argv[3]),ext=join(dir,'extension');
await mkdir(dir);
const host='org.ameow.browser_sessions.fixture.xtest_'+randomUUID().replaceAll('-','');
const fixture=await prepareIsolatedExtension(resolve('dist'),ext,host);
function testNative(host){
  globalThis.wire=[];
  chrome.runtime.connectNative=name=>{
    let receive;
    return {onMessage:{addListener(f){receive=f}},onDisconnect:{addListener(){}},disconnect(){},
      postMessage(frame){chrome.runtime.sendNativeMessage(name,frame).then(receive)}};
  };
  chrome.runtime.sendNativeMessage=async(name,m)=>{
    if(name!==host)throw Error('fixture only');
    const o=m.operation,op=o.operation,reply={version:1,request_id:m.request_id,ok:true};
    if(['submit','submit_cover','quality_options'].includes(op))globalThis.wire.push(m);
    if(op==='ping')return {...reply,bridge:{capabilities:['indexed_x_video_v1','page_submit_v1','quality_options_v1','quality_submit_v1','exact_quality_v1','clip_v1','precise_clip_v1','cover_submit_v1']}};
    if(op==='quality_options')return {...reply,quality_options:{levels:[{short_edge:720,width:1280,height:720,audio:'aac'}]}};
    if(op==='submit'||op==='submit_cover')return {...reply,accepted:{task_id:'test:'+globalThis.wire.length}};
    if(op==='appearance')return {...reply,appearance:{cat_appearance:'soot',theme:'light'}};
    return {...reply,sites:[]};
  };
}
const bg=join(ext,'background.js');await writeFile(bg,'('+testNative.toString()+')('+JSON.stringify(host)+');'+await readFile(bg,'utf8'));
const ctx=await chromium.launchPersistentContext(join(dir,'profile'),{channel:'msedge',headless:true,locale:'zh-CN',viewport:{width:1160,height:900},ignoreDefaultArgs:['--disable-extensions'],args:['--disable-background-networking','--no-proxy-server','--host-resolver-rules=MAP * ~NOTFOUND','--mute-audio','--headless=new','--disable-extensions-except='+ext,'--load-extension='+ext,'--no-first-run','--no-default-browser-check','--disable-sync']});
const report={build:fixture.originalBuild.sourceSha256,checks:[],fixture:'real isolated Edge + built scripts, owned video, intercepted page and native boundary'};
const a='1800000000000000001',b='1800000000000000002';
const post=(id,inner,dated=true)=>'<article><a href="/example/status/'+id+'">'+(dated?'<time>12:00</time>':'date')+'</a><div role="group">'+inner+'</div></article>';
const player=n=>'<div id="p'+n+'"><video muted loop playsinline poster="https://pbs.twimg.com/ext_tw_video_thumb/'+n+'/img/own.jpg" src="/owned.mp4?'+n+'"></video></div>';
const root='https://x.com/example/status/';
try {
 const worker=ctx.serviceWorkers()[0]||await ctx.waitForEvent('serviceworker');
 console.log('worker',worker.url());
 report.scripts=await worker.evaluate(async()=>{const end=Date.now()+20000;let ids;do {ids=(await chrome.scripting.getRegisteredContentScripts()).map(s=>s.id);if(ids.includes('ameow-page-twitter-com'))break;await new Promise(r=>setTimeout(r,150))}while(Date.now()<end);return ids});console.log('registered',report.scripts);
 await ctx.route('**/*',async r=>{const u=new URL(r.request().url());console.log(u.hostname,u.pathname);if(!['x.com','twitter.com'].includes(u.hostname))return r.abort();
  if(u.pathname==='/owned.mp4'){
    const bytes=await readFile(file),range=r.request().headers().range?.match(/^bytes=([0-9]+)-([0-9]*)$/);
    const start=Number(range?.[1]||0),end=Number(range?.[2]||bytes.length-1);
    return r.fulfill({status:range?206:200,contentType:'video/mp4',headers:{'accept-ranges':'bytes',...(range?{'content-range':'bytes '+start+'-'+end+'/'+bytes.length}:{})},body:bytes.subarray(start,end+1)});
  }
  if(!r.request().isNavigationRequest())return r.abort();
  return r.fulfill({contentType:'text/html',body:'<!doctype html><style>body{margin:40px;background:#eee}article{width:960px;margin-bottom:25px}div[role=group]{display:flex;gap:10px}video{display:block;width:440px;height:248px}div[id^=p]{position:relative;overflow:hidden;width:440px;height:248px}div[role=dialog]{position:fixed;inset:60px;background:white;z-index:8;padding:24px}</style><main>'+post(a,player(1))+post(b,player(2))+'</main>'});});
 const p=await ctx.newPage();p.setDefaultTimeout(14000);p.setDefaultNavigationTimeout(45000);console.log("page created");p.on('pageerror',e=>console.log(e.message));await p.goto('https://x.com/home',{waitUntil:'domcontentloaded'});
 const cat=p.locator('ameow-page-tools .download'),menu=p.locator('.quality-menu');
 const calls=()=>worker.evaluate(()=>globalThis.wire);
 const check=name=>{report.checks.push(name);console.log(name)};
 const hover=async n=>{await p.locator('#p'+n+' video').hover();await p.locator('#p'+n+' ameow-page-tools .download').waitFor();};
 const set=async(html,path)=>{await p.mouse.move(2,2);await p.evaluate(([html,path])=>{document.querySelector('main').innerHTML=html;history.pushState(null,'',path)},[html,path]);};
 const empty=async()=>{await p.waitForTimeout(950);assert.equal(await cat.count(),0)};
 const click=async(url,dwell=false)=>{
   const before=(await calls()).length;await cat.hover();
   if(dwell)await p.waitForTimeout(500);
   await cat.click();await p.locator('.toolbar[data-status=accepted]').waitFor();
   const sent=(await calls()).slice(before).map(row=>row.operation);
   assert.deepEqual(sent.map(o=>o.operation),dwell?['quality_options','submit']:['submit']);
   assert(sent.every(o=>o.url===url));
   await p.locator('.toolbar:not([data-status]) .download:enabled').waitFor();};
 report.access=await worker.evaluate(async()=>[await chrome.permissions.contains({origins:['https://x.com/*']}),(await chrome.scripting.getRegisteredContentScripts()).some(s=>s.id==='ameow-page-x-com')]);assert.deepEqual(report.access,[true,true]);
 await empty();await hover(1);await cat.evaluate(button=>button.click());await p.waitForTimeout(350);assert.equal((await calls()).length,0);check('untrusted click rejected');await hover(2);assert.equal(await cat.count(),1);await click(root+b+'/video/1',true);check('two posts, hover query and single default click both bind the pointed post');
 await set(post(a,player(3)+player(4),false),'/example/status/'+a);await hover(4);await cat.hover();await p.locator('ameow-page-tools .quality').click();await menu.locator('[data-preset="720"]').waitFor();
 assert.equal((await calls()).at(-1).operation.url,root+a+'/video/2');
 await p.waitForTimeout(300);const bar=await p.locator('ameow-page-tools .toolbar').boundingBox();report.toolbarWidth=bar.width;assert.equal(bar.width,146);await p.locator('#p4').screenshot({path:join(dir,'capsule.png')});
 await p.mouse.move(120,140,{steps:12});await p.waitForTimeout(1050);
 assert(await p.locator('#p4 .quality-menu').isVisible());check('moving to adjacent player does not retarget an open menu');
 await menu.screenshot({path:join(dir,'quality.png')});await p.keyboard.press('Escape');await menu.waitFor({state:'hidden'});check('detail two videos, quality for slot 2, Escape');
 await hover(4);await click(root+a+'/video/2');
 await cat.hover();await p.locator('ameow-page-tools .quality').click();await menu.locator('[data-preset="720"]').focus();
 await p.mouse.move(120,140,{steps:8});await p.keyboard.press('Enter');await p.waitForTimeout(900);
 assert.equal((await calls()).at(-1).operation.exact_short_edge,720);assert.equal((await calls()).at(-1).operation.url,root+a+'/video/2');check('explicit quality for slot 2');
 await p.evaluate(()=>{document.querySelector('article a').href='/example/status/1800000000000000002'});await empty();check('reused nodes with stale source refused');
 await p.evaluate(()=>{document.querySelector('article a').innerHTML='<time>12:01</time>';let v=document.querySelector('#p4 video');v.poster='https://pbs.twimg.com/ext_tw_video_thumb/42/img/own.jpg';v.src='/owned.mp4?42';history.replaceState(null,'','/home')});await hover(4);await click(root+b+'/video/2');check('virtual list reused node after all evidence changed');
 await set('<div data-testid="socialContext">Reposted</div>'+post(b,player(16)),'/home');await hover(16);await click(root+b+'/video/1');check('repost keeps original post');
 await set(post(a,'<div role="link"><a href="/example/status/'+b+'"><time>12</time></a>'+player(5)+'</div>'),'/search?q=test');await hover(5);await click(root+b+'/video/1');check('quoted post uses own permalink');
 await set(post(a,'<div role="link">'+player(6)+'</div>'),'/home');await empty();check('quote without identity refused');
 await set(post(a,'<div data-live="true">'+player(15)+'</div>'),'/home');await empty();check('live rejected');
 await set(post(a,'<a href="/example/status/'+b+'"><time>12:01</time></a>'+player(21)),'/home');await empty();check('conflicting posts refused');
 await set(post(a,'<span>Ad</span>'+player(7)),'/home');await empty();check('ad refused');
 await set(post(a,'<a href="/example/status/'+a+'/photo/1">photo</a>'+player(8)),'/home');await empty();check('mixed album refused');
 await set(post(b,player(9))+'<div role="dialog"><article><a href="/example/status/'+a+'">date</a></article><div role="group"><div aria-hidden="true">'+player(10)+'</div>'+player(11)+'</div></div>','/example/status/'+a+'/video/2');await hover(11);await click(root+a+'/video/2');check('viewer slot 2 ignores hidden slide and background');
 await p.evaluate(()=>{document.querySelector('[role=dialog]').remove();history.replaceState(null,'','/home')});await hover(9);await click(root+b+'/video/1');check('viewer closed, feed restored');
 const thumbnail='<img src="https://pbs.twimg.com/ext_tw_video_thumb/12/img/own.jpg">';
 await set(post(a,'<div data-testid="videoComponent">'+thumbnail+player(12).replace(/ poster="[^"]+"/,'')+'</div>'),'/example');await hover(12);await cat.hover();await p.locator('ameow-page-tools .select').click();await p.locator('.ameow-peek[open]').waitFor();await p.waitForTimeout(1050);assert.equal(await p.locator('.ameow-peek[open]').count(),1);const seek=async time=>{await p.locator('.ameow-peek video').evaluate((v,t)=>{v.pause();v.currentTime=t},time);await p.waitForFunction(t=>{const v=document.querySelector('.ameow-peek video');return v&&!v.seeking&&Math.abs(v.currentTime-t)<.01},time)};await seek(0);await p.keyboard.press('i');await seek(1);await p.keyboard.press('o');await p.locator('ameow-peek-controls .submit').click();await p.waitForTimeout(900);const clip=(await calls()).at(-1).operation;assert.equal(clip.url,root+a+'/video/1');assert.equal(clip.clip.end_ms,1000);check('Peek clip submitted for original post');await p.keyboard.press('Escape');await p.locator('.ameow-peek').waitFor({state:'detached'});await hover(12);check('profile Peek survives refresh and restores');
 await p.goto('https://twitter.com/home',{waitUntil:'domcontentloaded'});await hover(2);await click('https://twitter.com/example/status/'+b+'/video/1');check('legacy hostname uses own permission and permalink');
 report.ok=true;
} finally {
 const w=ctx.serviceWorkers()[0];if(w)report.wire=await w.evaluate(()=>globalThis.wire);
 await writeFile(join(dir,'report.json'),JSON.stringify(report,null,2));await ctx.close();
}
