// Run from the repository root with a fresh evidence directory and an owned MP4.
import {chromium} from 'playwright-core';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {randomUUID} from 'node:crypto';
import assert from 'node:assert/strict';
import {prepareIsolatedExtension} from './isolation.mjs';
import {openActionPopup} from './action-popup.mjs';
import {markRange} from './page-fixture.mjs';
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
    if(o.operation==='ping')return {...reply,bridge:{capabilities:['page_submit_v1','clip_v1','quality_submit_v1','cover_submit_v1','audio_submit_v1','task_status_v1','pinterest_carousel_v1','exact_quality_v1']}};
    if(o.operation==='pinterest_candidates') {
      if (o.url!=='https://www.pinterest.com/pin/910/' || Object.keys(o).length!==2) throw Error('Unexpected discovery');
      const items=await Promise.all([3,1,2].map(async n=>{
        const bytes=await crypto.subtle.digest('SHA-256',new TextEncoder().encode('https://www.pinterest.com/sample.mp4?slide='+n));
        const sha256=[Array.from(new Uint8Array(bytes),b=>b.toString(16).padStart(2,'0')).join('')];
        const edge=n*240;
        return {item:n+':'+(10+n),sha256,quality_options:{default_quality:'Highest',levels:[{short_edge:edge,width:edge*2,height:edge,audio:'absent'}]}};
      }));
      return {...reply,pinterest_candidates:{pin:'910',items}};
    }
    if(o.operation.startsWith('submit')) {
      const task_id='test:'+submits.push(o);
      tasks.set(task_id,o.operation);
      if(o.operation==='submit' || o.operation==='submit_pinterest')return {...reply,accepted:{task_id,job_id:submits.length}};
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
    if(u.pathname==='/sample.mp4') {
      const start=Number(route.request().headers().range?.match(/^bytes=(\d+)-/)?.[1] || 0);
      return route.fulfill({status:206,contentType:'video/mp4',headers:{'Accept-Ranges':'bytes',
        'Content-Range':'bytes '+start+'-'+(bytes.length-1)+'/'+bytes.length},body:bytes.subarray(start)});
    }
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

  await change('/?tracking=discard',card(345).replaceAll('640','229').replace('>Pin</a>',
    '>Pin</a><button id="save" onclick="window.saves++" style="position:absolute;right:10px;top:10px;z-index:1">Save</button>'));
  await page.evaluate(()=>{window.saves=0;document.querySelector('[data-test-id=pin]').style='position:relative;width:229px'});
  await page.locator('video').hover();
  await page.waitForTimeout(1100);
  assert.equal(await cat.count(),0);
  await page.locator('[data-test-id=pin]').screenshot({path:join(dir,'feed.png')});
  await open();await ready('!document.querySelector("#download").disabled');
  await popup.click('#download');
  await submitted(video(345),'feed has no capsule, unique permalink works in Popup');
  await popup.close();
  assert.equal(await page.evaluate(()=>window.saves),0);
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
  await change('/pin/678/','<div data-test-id="pin-closeup"><img alt="image only">'+card(678)+'</div>');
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

  // A narrow primary and a wider recommendation must not swap roles.
  const visual='<div id="visual" style="position:relative;width:350px"><video style="object-fit:cover" width="350" height="400" muted autoplay loop src="/sample.mp4?902"></video></div>';
  await change('/pin/902/','<div data-test-id="pin-closeup">'+visual+
    '<video data-preload="true" muted src="/sample.mp4?903"></video><aside>Comments</aside>'+card(904)+'</div>');
  await page.evaluate(()=>{
    globalThis.saved=0;
    document.querySelector('main').addEventListener('click',()=>saved++);
    globalThis.original=document.querySelector('#visual video');
  });
  await cat.waitFor();await page.waitForTimeout(1000);
  assert.equal(await page.locator('#visual ameow-page-tools').count(),1);
  assert.equal(await page.locator('[data-test-id=pin] ameow-page-tools').count(),0);
  await cat.hover();await page.waitForTimeout(340);
  const toolbar=page.locator('ameow-page-tools .toolbar');
  assert.equal(await toolbar.evaluate(el=>el.offsetWidth),146);
  await page.locator('#visual').screenshot({path:join(dir,'detail.png')});
  await page.locator('ameow-page-tools .quality').click();
  await page.locator('[data-preset=Balanced]').click();
  await submitted({...video(902),quality:'Balanced'},'linkless detail with preload, grid and short menu');
  await page.waitForFunction(()=>!document.querySelector('ameow-page-tools').shadowRoot.querySelector('.download').disabled);
  assert.equal(await page.evaluate(()=>saved),0);
  for(let n=0;n<2;n++) {
    await cat.hover();await page.locator('ameow-page-tools .select').click();
    await page.locator('.ameow-peek[open]').waitFor();await page.waitForTimeout(1100);
    assert(await page.locator('.ameow-peek[open]').isVisible());
    await page.keyboard.press('Escape');await page.locator('.ameow-peek').waitFor({state:'detached'});
    await cat.waitFor();assert(await page.evaluate(()=>document.querySelector('#visual video')===original));
  }
  cases.push('Peek survives revalidation twice and restores the original player');
  await page.evaluate(()=>{
    const main=document.querySelector('main'),visual=document.querySelector('#visual');
    history.pushState(null,'','/search/pins/?q=art');main.replaceChildren(visual);
    visual.dataset.testId='pin';visual.dataset.pinId='902';
  });
  await cat.waitFor({state:'detached'});await page.locator('video').hover();await page.waitForTimeout(1000);
  assert.equal(await cat.count(),0);
  await page.evaluate(()=>{
    const visual=document.querySelector('#visual');delete visual.dataset.pinId;delete visual.dataset.testId;
    const dialog=document.createElement('div');dialog.setAttribute('role','dialog');dialog.dataset.testId='closeup-container';
    document.querySelector('main').append(dialog);dialog.append(visual);history.pushState(null,'','/pin/902/');
  });
  await cat.waitFor();assert(await page.evaluate(()=>document.querySelector('#visual video')===original));
  await page.evaluate(()=>history.pushState(null,'','/pin/905/'));
  await cat.waitFor({state:'detached'});await page.waitForTimeout(1000);assert.equal(await cat.count(),0);
  await page.evaluate(()=>original.src='/sample.mp4?905');await cat.waitFor();
  await cat.click();await submitted(video(905),'same node leaves detail, returns in dialog and changes work');
  assert.equal(await page.evaluate(()=>saved),0);
  await change('/pin/906/',visual.replace('id="visual"','id="visual" data-test-id="closeup-visual-container"').replaceAll('350','229').replace('902','906'));
  await cat.hover();await page.locator('ameow-page-tools .select').click();
  await page.locator('.ameow-peek[open]').waitFor();await page.waitForTimeout(1100);
  assert(await page.locator('.ameow-peek[open]').isVisible());
  await page.keyboard.press('Escape');await page.locator('.ameow-peek').waitFor({state:'detached'});
  await cat.waitFor();
  await page.evaluate(()=>document.querySelector('#visual').dataset.pinId='907');
  await cat.waitFor({state:'detached'});
  assert.deepEqual(await calls(),expected);
  cases.push('229px visual root supports Peek, conflicting owner revokes the binding');
  await change('/pin/908/','<div data-test-id="pin-closeup"><section><a href="/pin/909/">other</a></section>'+
    visual.replace('id="visual"','id="visual" data-test-id="closeup-visual-container"').replace('902','908')+'</div>');
  await page.waitForFunction(()=>document.querySelector('video').readyState>=2);
  await page.waitForTimeout(1000);assert.equal(await cat.count(),0);
  await open();await ready('document.querySelector("#download-split").hidden && document.querySelector("#download").disabled');await popup.close();
  await page.evaluate(()=>document.querySelector('section').dataset.testId='pin');await cat.waitFor();
  await page.evaluate(()=>document.querySelector('section').insertAdjacentHTML('afterend','<i data-test-id="ad-label"></i>'));
  await cat.waitFor({state:'detached'});assert.deepEqual(await calls(),expected);
  await page.evaluate(()=>document.querySelector('i').remove());await cat.hover();
  await page.locator('ameow-page-tools .select').click();await page.locator('.ameow-peek[open]').waitFor();
  await page.locator('.ameow-peek video').evaluate(v=>v.pause());await markRange(page);
  await page.locator('.ameow-peek').screenshot({path:join(dir,'peek.png')});
  await page.locator('ameow-peek-controls [data-action=submit]').click();
  await submitted({...video(908),clip:{start_ms:1250,end_ms:4750}},'outer link/ad conflict rejected, recommendation ignored and Peek clip targets primary');
  const grid=(id,body)=>'<div data-grid-item="true" role="listitem"><div data-test-id="closeup-body">'+
    '<div data-test-id="closeup-media-container"><div data-test-id="closeup-image" id="closeup-image-container-'+id+'">'+
    body+'</div></div></div></div>';
  await change('/pin/909/',grid(909,pin(909)));
  await cat.click();await submitted(video(909),'single primary inside the outer grid');
  const marker='closeup-carousel-active-slide';
  const slides=[1,2,3].map(n=>'<div style="width:480px;position:relative" '+(n===1?'data-test-id="'+marker+'"':'hidden')+'>'+
    '<video data-test-id="web-video-player" width="480" height="320" muted loop autoplay src="'+origin+'/sample.mp4?slide='+n+'"></video></div>');
  await change('/pin/910/?tracking=discard',grid(910,'<div data-test-id="carousel"><div data-test-id="css-carousel-scroller">'+slides.join('')+'</div></div>'));
  const switchTo=async (...sequence)=>{
    await page.evaluate(([marker,sequence])=>{
      const slides=document.querySelector('[data-test-id="css-carousel-scroller"]').children;
      for (const n of sequence) [...slides].forEach((el,i)=>{
        el.hidden=i!==n-1;
        if (el.hidden) delete el.dataset.testId;
        else el.dataset.testId=marker;
      });
    },[marker,sequence]);
    await page.locator('[data-test-id="'+marker+'"] ameow-page-tools').waitFor();
  };
  const selected=n=>({operation:'submit_pinterest',url:origin+'/pin/910/',item:n+':'+(10+n)});
  await cat.hover();
  assert(await page.locator('ameow-page-tools .select').isDisabled());
  await open();await ready('document.querySelector("#download-split").hidden && document.querySelector("#download").disabled');await popup.close();
  await cat.click();await submitted(selected(1),'first item, Popup and clip unavailable');
  await switchTo(2);await cat.hover();await page.locator('ameow-page-tools .quality').click();
  await page.locator('[data-preset="480"]').waitFor();
  assert.equal(await page.locator('ameow-page-tools [data-audio],ameow-page-tools [data-cover],ameow-page-tools [data-subtitle]').count(),0);
  await page.locator('[data-preset="480"]').click();
  await submitted({...selected(2),exact_short_edge:480},'second item exact level');
  await switchTo(3);await cat.click();await submitted(selected(3),'third item with two preloads');
  await switchTo(1);
  await worker.evaluate(()=>{globalThis.blockNextPing=true});
  await cat.click();await wait(()=>worker.evaluate(()=>!!globalThis.resumePing),'held carousel submit');
  await switchTo(2,1);
  await worker.evaluate(()=>{globalThis.resumePing();delete globalThis.resumePing});
  await page.waitForTimeout(500);assert.deepEqual(await calls(),expected);
  await cat.click();await submitted(selected(1),'ABA invalidates the old submit but accepts the new click');
  await page.evaluate(()=>document.querySelector('[data-test-id="css-carousel-scroller"]').children[1].hidden=false);
  await cat.waitFor({state:'detached'});
  await switchTo(2);
  await page.evaluate(()=>document.querySelector('[data-test-id="closeup-body"]').insertAdjacentHTML('beforebegin','<i data-test-id="ad-label"></i>'));
  await cat.waitFor({state:'detached'});
  assert.deepEqual(await calls(),expected);
  cases.push('two visible players and outer grid ad both revoke the capsule');
  // URL changes before the old carousel leaves. The new single Pin must not
  // inherit that lock, even with a nested recommendation carousel.
  await page.evaluate(()=>document.querySelector('i[data-test-id="ad-label"]').remove());
  await cat.waitFor();
  await page.evaluate(()=>history.pushState(null,'','/pin/911/'));
  await cat.waitFor({state:'detached'});
  await page.waitForTimeout(900);
  await page.evaluate(html=>{document.querySelector('main').innerHTML=html},
    grid(911,pin(911)+'<aside data-test-id="related-pins"><div data-test-id="carousel"></div></aside>'));
  await cat.click();await submitted(video(911),'old rail after SPA route change and secondary carousel do not block the new single Pin');
  await open();await ready('!document.querySelector("#download").disabled');await popup.close();
  await change('/pin/910/',grid(910,pin(910)));
  await page.waitForFunction(()=>document.querySelector('video').readyState>=2);
  await page.waitForTimeout(1000);assert.equal(await cat.count(),0);
  assert.deepEqual(await calls(),expected);
  cases.push('return to a dismantled rail cannot submit the bare parent');
  await writeFile(join(dir,'report.json'),JSON.stringify({hash:fixture.originalBuild.sourceSha256,browser:ctx.browser().version(),cases,submissions:await calls(),statusReads:await polls(),scope:'Isolated headless Edge, owned media, intercepted pages and Native replies'},null,2));
} finally {await ctx.close();}
