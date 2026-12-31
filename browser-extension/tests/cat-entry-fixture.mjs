import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';

export function readCatState() {
  const root=document.querySelector('ameow-page-tools').shadowRoot;
  const button=root.querySelector('.download'),art=button.querySelector('.download-icon'),toolbar=button.parentElement;
  const style=getComputedStyle(art),b=button.getBoundingClientRect(),a=art.getBoundingClientRect();
  const part=name=>art.querySelector('[data-cat-part="'+name+'"]');
  const css=(name,property)=>{const node=part(name);return node ? getComputedStyle(node)[property] : null;};
  const vector=value=>(value||'0px 0px').split(' ').map(parseFloat);
  const bounds=node=>{if(!node)return null;const r=node.getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height};};
  const lower=art.querySelector('clipPath[id$="-lower"] path'),matrix=lower?.getScreenCTM();
  const animations=art.getAnimations({subtree:true}).map(animation=>({start:animation.startTime,time:animation.currentTime,duration:animation.effect.getTiming().duration,playState:animation.playState,part:animation.effect.target.dataset.catPart||'art',targetY:Math.min(0,...animation.effect.getKeyframes().map(frame=>parseFloat((frame.translate||'0px 0px').split(' ')[1])||0))}));
  return {x:b.x,y:b.y,width:b.width,height:b.height,artWidth:art.offsetWidth,artHeight:art.offsetHeight,
    centerX:a.x+a.width/2,centerY:a.y+a.height/2,buttonCenterX:b.x+b.width/2,
    angle:parseFloat(style.rotate)||0,scale:parseFloat(style.scale)||1,
    headY:vector(css('head','translate'))[1]||0,eyeLeftY:vector(css('eye-left','scale')||'1 1')[1]??1,eyeRightY:vector(css('eye-right','scale')||'1 1')[1]??1,
    paw0Y:vector(css('paw0','translate'))[1]||0,paw1Y:vector(css('paw1','translate'))[1]||0,
    lowerMatrix:matrix?[matrix.a,matrix.b,matrix.c,matrix.d,matrix.e,matrix.f]:null,
    svgBounds:bounds(art.querySelector('.classic-cat')),ears:[bounds(art.querySelector('[id$="-ear-left"]')),bounds(art.querySelector('[id$="-ear-right"]'))],
    eyes:[bounds(part('eye-left')),bounds(part('eye-right'))],paws:[bounds(part('paw0')),bounds(part('paw1'))],animations,
    highlighted:button.hasAttribute('data-cat-active'),family:button.dataset.catFamily,key:art.dataset.catKey,
    title:button.title,label:button.getAttribute('aria-label'),children:button.children.length,svg:button.querySelectorAll('svg').length,
    cue:button.querySelectorAll('.download-cue').length,expanded:toolbar.hasAttribute('data-expanded'),dim:toolbar.hasAttribute('data-dim'),
    toolbarWidth:parseFloat(getComputedStyle(toolbar).width),widthTransition:toolbar.getAnimations().some(animation=>animation.transitionProperty==='width'&&animation.playState==='running'),
    toolbarAnimations:toolbar.getAnimations().length,focused:button.matches(':focus-visible'),status:toolbar.dataset.status||null,disabled:button.disabled};
}
export const playing=state=>state.animations.filter(a=>a.duration>500&&a.playState==='running');
export async function installCatTrace(page) {
  await page.evaluate(source=>{window.ameowReadCatState=(0,eval)('('+source+')');},readCatState.toString());
}
export async function catState(host) {return host.evaluate(readCatState);}
export async function startCatTrace(page) {
  await installCatTrace(page);
  await page.evaluate(()=>{window.ameowMotionTrace=[];window.ameowTraceActive=true;const start=performance.now();
    const sample=()=>{if(!window.ameowTraceActive)return;window.ameowMotionTrace.push({elapsed:performance.now()-start,...window.ameowReadCatState()});requestAnimationFrame(sample);};requestAnimationFrame(sample);});
}
export async function stopCatTrace(page) {return page.evaluate(()=>{window.ameowTraceActive=false;return window.ameowMotionTrace;});}
export function checkCatTrace(trace,crayon,{groups=1}={}) {
  const active=trace.filter(s=>playing(s).length);
  assert(active.length>8,'need real presented animation samples');
  assert(active.every(s=>s.toolbarWidth>=176.99&&!s.widthTransition),'art must wait for actual completed 177px width');
  const starts=new Set(active.map(s=>playing(s)[0].start).filter(start=>start!==null));
  assert.equal(starts.size,groups,'entry group count');
  if(crayon){
    assert(Math.min(...active.map(s=>s.angle)) < -8);assert(Math.max(...active.map(s=>s.angle)) > 8);
    const held=active.filter(s=>playing(s)[0].time>=330&&playing(s)[0].time<=730);
    assert(held.length>8&&held.every(s=>Math.abs(s.angle)<.01),'visible static pause between tilts');
  } else {
    assert(active.every(s=>s.scale===1&&s.angle===0),'classic whole image must remain neutral');
    assert(Math.min(...active.map(s=>s.headY))<=-6.9,'head must visibly rise seven SVG units');
    assert(Math.min(...active.map(s=>s.eyeLeftY))<.2&&Math.min(...active.map(s=>s.eyeRightY))<.2,'short blink');
    assert(Math.min(...active.map(s=>s.paw0Y))<-3&&Math.min(...active.map(s=>s.paw1Y))<-3,'both paws must visibly lift');
    assert(['paw0','paw1'].every(part=>active.some(s=>s.animations.some(a=>a.part===part&&a.targetY===-4))),'both presented paw animations target four SVG units');
    assert(active.some(s=>s.paw0Y<-3&&Math.abs(s.paw1Y)<.01)&&active.some(s=>s.paw1Y<-3&&Math.abs(s.paw0Y)<.01),'paws alternate');
    const lower=JSON.stringify(active[0].lowerMatrix);assert(active.every(s=>JSON.stringify(s.lowerMatrix)===lower),'fixed lower clip screen matrix');
    for(const s of active){
      assert(s.ears.every(e=>e&&e.y>=s.svgBounds.y-.1&&e.y+e.height<=s.svgBounds.y+s.svgBounds.height+.1),'ears remain in the 28px artwork');
      assert(s.paws.every(p=>s.eyes.every(e=>Math.min(p.x+p.width,e.x+e.width)<=Math.max(p.x,e.x)||Math.min(p.y+p.height,e.y+e.height)<=Math.max(p.y,e.y))),'paws must not cover eyes');
    }
  }
  const last=trace.at(-1);assert.equal(last.angle,0);assert.equal(last.scale,1);assert.equal(last.headY,0);assert.equal(last.paw0Y,0);assert.equal(last.paw1Y,0);
}

export function createCatEntryFixture({worker,context,root,pause}) {
  async function redraw(page){const tab=await worker.evaluate(async url=>(await chrome.tabs.query({})).find(t=>t.url===url),page.url());return worker.evaluate(async tabId=>(await chrome.scripting.executeScript({target:{tabId},func:()=>{const t=ameowPageTools,a=t.download.querySelector('.download-icon').firstChild;t.renderCat();return a===t.download.querySelector('.download-icon').firstChild;}}))[0].result,tab.id);}
  async function waitArt(host){await host.locator('.download-icon').evaluate(async art=>{const image=art.querySelector('img');if(image)await image.decode();});}
  async function reset(page,host){await page.mouse.move(10,850);await host.locator('.toolbar').evaluate(toolbar=>toolbar.getRootNode().activeElement?.blur());await pause(400);}
  async function move(page,host,selector='.download'){const b=await host.locator(selector).boundingBox();await page.mouse.move(b.x+b.width/2,b.y+b.height/2);}
  async function waitPlaying(page){await page.waitForFunction(()=>window.ameowReadCatState().animations.some(a=>a.duration>500&&a.playState==='running'),null,{timeout:1500});}
  async function keyboardEnter(page){for(let i=0;i<25;i++){await page.keyboard.press('Tab');if(await page.evaluate(()=>window.ameowReadCatState().focused))return;}assert.fail('Tab must reach the primary action');}
  async function basic(page,host,{site,theme,cat_appearance}) {
    await page.emulateMedia({reducedMotion:'no-preference'});await waitArt(host);await reset(page,host);
    const idle=await catState(host);assert(!idle.highlighted);assert.equal(idle.cue,0);assert.equal(idle.children,3);
    assert.equal(await host.locator('.download > .queue-receipt').count(),1);
    const collapsed=await host.locator('.capsule').evaluate(node=>[getComputedStyle(node).backgroundColor,getComputedStyle(node).boxShadow]);
    assert.deepEqual(collapsed,['rgba(0, 0, 0, 0)','none']);
    assert.equal(idle.key,cat_appearance==='classic'?'classic-'+theme:cat_appearance);
    const filter=await host.locator('.download-icon').evaluate(node=>getComputedStyle(node).filter);
    assert.match(filter,/drop-shadow/);
    await startCatTrace(page);await move(page,host);await pause(55);
    const opening=await catState(host);assert(opening.highlighted);assert.equal(opening.animations.length,0,'first open must not animate any artwork track');
    await waitPlaying(page);const hovered=await catState(host);
    assert.equal(hovered.width,36);assert.equal(hovered.height,36);assert.equal(hovered.artWidth,28);assert.equal(hovered.artHeight,28);
    assert.equal(hovered.toolbarWidth,177);assert(!hovered.widthTransition);assert(Math.abs(hovered.centerX-idle.centerX)<.01);
    assert.equal(hovered.title,'下载');assert.equal(hovered.label,'下载');assert.equal(hovered.x,idle.x);assert.equal(hovered.y,idle.y);
    await pause(2300);const settled=await catState(host);assert.equal(settled.animations.length,0,'long hover must not repeat');
    const trace=await stopCatTrace(page);
    await writeFile(join(root,site+'-'+theme+'-'+cat_appearance+'-trace.json'),JSON.stringify(trace,null,2));
    checkCatTrace(trace,['milk','ginger','soot','huajuan','waipi','jojo','huoguo'].includes(cat_appearance));
    await host.locator('.toolbar').screenshot({path:join(root,site+'-'+theme+'-'+cat_appearance+'-capsule.png')});
    await reset(page,host);await page.emulateMedia({reducedMotion:'reduce'});await move(page,host);await pause(60);
    const reduced=await catState(host);assert(reduced.highlighted);assert.equal(reduced.animations.length,0);assert.equal(reduced.toolbarAnimations,0);assert.equal(reduced.toolbarWidth,177);
    await host.locator('.toolbar').screenshot({path:join(root,site+'-'+theme+'-'+cat_appearance+'-reduced.png')});
    await reset(page,host);await page.emulateMedia({reducedMotion:'no-preference'});
    return {idle,opening,hovered,settled,reduced};
  }
  async function detailed(page,host,{cat_appearance}) {
    const result={};await installCatTrace(page);
    await reset(page,host);await startCatTrace(page);await move(page,host);await pause(50);await page.mouse.move(10,850);await pause(600);
    let trace=await stopCatTrace(page);assert(trace.every(s=>!playing(s).length),'early leave must not play later');result.earlyLeave=true;
    await reset(page,host);await move(page,host);await pause(45);await host.locator('.download').evaluate(button=>button.disabled=true);await pause(300);await host.locator('.download').evaluate(button=>button.disabled=false);await pause(160);
    assert.equal(playing(await catState(host)).length,0,'enable cannot replay a spent disabled entry');result.disabledWait=true;
    await reset(page,host);await move(page,host);await pause(45);await host.locator('.toolbar').evaluate(toolbar=>toolbar.removeAttribute('data-expanded'));await pause(330);
    assert.equal(playing(await catState(host)).length,0,'cancelled expansion must not play');await reset(page,host);await move(page,host);await waitPlaying(page);result.cancelAndReenter=true;
    const first=playing(await catState(host))[0].start;
    await move(page,host,'.select');await pause(150);await move(page,host);await pause(60);let state=await catState(host);assert(playing(state).length);assert.notEqual(playing(state)[0].start,first);result.selectReentry=true;
    const second=playing(state)[0].start;await move(page,host,'.quality');await pause(150);await move(page,host);await pause(60);state=await catState(host);assert(playing(state).length);assert.notEqual(playing(state)[0].start,second);result.qualityReentry=true;
    await move(page,host,'.quality');await host.locator('.quality').click();await move(page,host);await pause(180);assert.equal(playing(await catState(host)).length,0,'open menu suppresses motion');await page.keyboard.press('Escape');result.menuSuppression=true;
    await reset(page,host);await keyboardEnter(page);state=await catState(host);if(state.toolbarWidth<176.99)assert.equal(playing(state).length,0);await waitPlaying(page);state=await catState(host);assert(state.focused);result.keyboard=true;
    await page.keyboard.press('ArrowLeft');await pause(150);assert(await host.locator('.quality').evaluate(button=>button.matches(':focus-visible')));await move(page,host);await pause(70);assert(playing(await catState(host)).length,'old keyboard focus must not override new pointer intent');result.pointerOverOldFocus=true;
    await reset(page,host);for(let i=0;i<5;i++){await move(page,host);await pause(20);await page.mouse.move(10,850);await pause(20);}await move(page,host);await waitPlaying(page);result.rapidReentry=true;
    await pause(180);const before=await catState(host);const same=await redraw(page);assert(same,'same-key render must retain actual DOM');
    const next=cat_appearance==='soot'?'milk':'ameow_blue';await worker.evaluate(value=>chrome.storage.local.set({appearance:value}),{cat_appearance:next,theme:'light'});await page.waitForFunction(key=>window.ameowReadCatState().key===key,next);state=await catState(host);assert(playing(state).length);assert(playing(state)[0].time>=playing(before)[0].time-30,'real key change must continue progress');
    await worker.evaluate(value=>chrome.storage.local.set({appearance:value}),{cat_appearance,theme:'light'});await waitArt(host);result.sameKeyAndChangedKey=true;
    await reset(page,host);await page.emulateMedia({reducedMotion:'reduce'});await keyboardEnter(page);await pause(60);state=await catState(host);assert(state.focused&&state.highlighted);assert.equal(state.animations.length,0);assert.equal(state.toolbarAnimations,0);await reset(page,host);await page.emulateMedia({reducedMotion:'no-preference'});result.reducedKeyboard=true;
    const count=(await worker.evaluate(()=>chrome.storage.local.get('fixture_submits'))).fixture_submits?.length||0;await worker.evaluate(()=>chrome.storage.local.set({fixture_submit_delay_ms:800}));
    await startCatTrace(page);await move(page,host);await page.mouse.down();await page.mouse.up();await host.locator('.toolbar[data-status=pending]').waitFor();state=await catState(host);assert(state.toolbarWidth<177,'primary action accepts while still opening');assert(!state.highlighted);assert.equal(playing(state).length,0);
    await host.locator('.toolbar[data-status=accepted]').waitFor();assert.equal(playing(await catState(host)).length,0);trace=await stopCatTrace(page);assert(trace.every(s=>!playing(s).length));
    assert.equal((await worker.evaluate(()=>chrome.storage.local.get('fixture_submits'))).fixture_submits.length,count+1);await page.waitForFunction(()=>!window.ameowReadCatState().status);await worker.evaluate(()=>chrome.storage.local.set({fixture_submit_delay_ms:0}));await reset(page,host);result.earlySingleSubmit=true;
    assert.equal(await host.locator('.feedback').textContent(),'');
    await host.locator('.toolbar').evaluate(node=>node.setAttribute('data-unseekable',''));
    await move(page,host);await waitPlaying(page);state=await catState(host);
    assert.equal(state.toolbarWidth,106);assert(!state.widthTransition);
    await move(page,host,'.quality');await move(page,host);await waitPlaying(page);
    await reset(page,host);await host.locator('.toolbar').evaluate(node=>node.removeAttribute('data-unseekable'));
    result.shortReentryAfterSubmit=true;
    await worker.evaluate(()=>chrome.storage.local.set({fixture_submit_error:'E_REQUEST_REJECTED'}));await move(page,host);await waitPlaying(page);await page.mouse.down();await page.mouse.up();
    await host.locator('.feedback').getByText('Ameow 未受理，请在桌面查看是否已有相同任务或正在退出。',{exact:true}).waitFor();state=await catState(host);assert(!state.highlighted);assert.equal(state.animations.length,0,'failed submission suppresses every artwork track');
    await worker.evaluate(()=>chrome.storage.local.set({fixture_submit_error:null}));await host.locator('.feedback').waitFor({state:'hidden',timeout:6000});await reset(page,host);result.failedStateSuppression=true;
    await pause(3100);state=await catState(host);assert(state.dim&&state.toolbarWidth===36,'existing idle dim/collapse behavior');await move(page,host);await waitPlaying(page);assert(!(await catState(host)).dim);await reset(page,host);result.idleDimming=true;
    return result;
  }
  async function capture(page,host,name,cat_appearance,reduced=false) {
    await reset(page,host);await page.emulateMedia({reducedMotion:reduced?'reduce':'no-preference'});await worker.evaluate(value=>chrome.storage.local.set({appearance:value,fixture_desktop_appearance:value}),{cat_appearance,theme:'light'});await waitArt(host);await pause(100);
    await page.locator('video').evaluate(video=>video.style.filter='brightness(0) invert(.19)');
    await page.evaluate(()=>{let cue=document.querySelector('#fixture-pointer');if(!cue){cue=document.createElement('div');cue.id='fixture-pointer';cue.style.cssText='position:fixed;width:7px;height:7px;border:1px solid #f59832;border-radius:50%;pointer-events:none;z-index:2147483647;';document.body.append(cue);document.addEventListener('pointermove',event=>{cue.style.left=(event.clientX+16)+'px';cue.style.top=(event.clientY+14)+'px';});const label=document.createElement('span');label.id='fixture-pointer-label';label.textContent='辅助光标 · 非产品';label.style.cssText='position:fixed;font:6px/6px Segoe UI;color:#aaa;pointer-events:none';document.body.append(label);}});
    const b=await host.locator('.download').boundingBox(),clip={x:Math.floor(b.x-147),y:Math.floor(b.y-8),width:190,height:54};
    await page.locator('#fixture-pointer-label').evaluate((label,clip)=>{label.style.left=(clip.x+4)+'px';label.style.top=(clip.y+47)+'px';},clip);
    const session=await context.newCDPSession(page),frames=[],events=[];const started=Date.now();
    session.on('Page.screencastFrame',event=>{frames.push({data:event.data,timestamp:event.metadata.timestamp,elapsed:Math.max(0,event.metadata.timestamp*1000-started)});void session.send('Page.screencastFrameAck',{sessionId:event.sessionId}).catch(()=>{});});
    await startCatTrace(page);await session.send('Page.startScreencast',{format:'png',maxWidth:1100,maxHeight:900,everyNthFrame:1});
    const at=async(time,event,selector)=>{await pause(Math.max(0,time-(Date.now()-started)));if(selector)await move(page,host,selector);else await page.mouse.move(10,850);events.push({name:event,at:Date.now()-started});};
    await at(420,'enter','.download');await at(3200,'select','.select');await at(3600,'return-from-select','.download');await at(5600,'quality','.quality');await at(6000,'return-from-quality','.download');await at(8400,'leave');await pause(Math.max(0,9000-(Date.now()-started)));
    const duration=Date.now()-started;await session.send('Page.stopScreencast');await session.detach();const trace=await stopCatTrace(page);
    const entries=[];for(let i=0;i<frames.length;i++){const {data,...frame}=frames[i],path=name+'-'+String(i).padStart(3,'0')+'.png';await writeFile(join(root,path),Buffer.from(data,'base64'));entries.push({...frame,path});}
    const receipt={name,cat_appearance,reduced,clip,hoverAt:events[0].at,leaveAt:events.at(-1).at,duration,frames:entries,trace,events,method:'Actual isolated final extension; real pointer; PNG CDP screencast immediate ACK; real timestamp, no seek or animation clock override; pointer ring is fixture-only assistance.'};await writeFile(join(root,name+'.json'),JSON.stringify(receipt,null,2));
    if(!reduced)checkCatTrace(trace,cat_appearance==='soot',{groups:3});else assert(trace.every(s=>!playing(s).length&&s.angle===0&&s.headY===0));
    return {name,frames:entries.length,events,duration};
  }
  return {waitArt,reset,move,basic,detailed,capture};
}
