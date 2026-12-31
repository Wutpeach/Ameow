import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import { Appearance, CAT_APPEARANCES, catAssetName } from '../src/appearance.mjs';

const source = (await readFile(new URL('../src/background.mjs', import.meta.url), 'utf8')).replace(/^import[^\n]+\n/gm, '');

test('only foreground returns, startup, Popup and spaced explicit actions refresh appearance', async t => {
  t.mock.timers.enable({apis:['Date','setTimeout'],now:100000});
  const listeners = {}, native = [], saved = {appearance:{cat_appearance:'milk',theme:'dark'}}, alarms = [];
  let online = true, desktop = {cat_appearance:'ginger',theme:'light'};
  const event = name => ({addListener(fn) { listeners[name] = fn; }});
  let writes=0, syncs=0, failIcon=false, release;
  const icons=[],session={};
  const chrome = {
    action:{async setIcon({path}){icons.push(path[16]);if(failIcon)throw Error('icon failed')}},
    windows:{WINDOW_ID_NONE:-1,onFocusChanged:event('focus')},
    runtime:{id:'owned',getURL:path=>'chrome-extension://owned/'+path,onInstalled:event('install'),onStartup:event('startup'),onMessage:event('message'),
      sendNativeMessage:async (_host,message) => { native.push(message.operation.operation); if (release) await release.promise; if (!online) throw Error('E_BRIDGE'); return {version:1,ok:true,request_id:message.request_id,appearance:desktop}; }},
    storage:{local:{get:async()=>structuredClone(saved),set:async value=>{writes++;Object.assign(saved,structuredClone(value))}},
      session:{get:async()=>({...session}),set:async v=>Object.assign(session,v),remove:async k=>delete session[k]}},
    alarms:{onAlarm:event('alarm'),get:async()=>({}),create:async(...args)=>alarms.push(args)},
    permissions:{onAdded:event('added'),onRemoved:event('removed')},cookies:{onChanged:event('cookies')},
  };
  class PageTools {
    async binding() { return {key:'same-video'}; }
    async taskStatus() { return {phase:'Queued'}; }
    async options() { return {}; }
    async submit() { return {}; }
    async submitCover() { return {}; }
    async reconcile() {}
    invalidateQuality() {}
  }
  class Sessions { async sync() {syncs++} }
  const load=()=>vm.runInNewContext(source,{chrome,PageTools,Sessions,Appearance,catAssetName,setTimeout,clearTimeout,Date});
  load();
  const turn = () => new Promise(resolve => setImmediate(resolve));
  const page = {id:'owned',tab:{id:7},url:'https://www.youtube.com/watch?v=jNQXAC9IVRw'};
  const popup = {id:'owned',url:chrome.runtime.getURL('popup.html')};
  const call = (action,sender=page,prefetch=false) => new Promise(resolve => assert.equal(listeners.message({action,prefetch},sender,resolve),true));
  await turn();
  for (let n=0;n<150;n++) { t.mock.timers.tick(800); await call('page-binding'); await call('page-task-status'); await turn(); }
  assert.deepEqual(native,[], 'two idle minutes must launch no appearance requests');
  assert.deepEqual(saved.appearance,{cat_appearance:'milk',theme:'dark'});
  await call('appearance',popup); await turn();
  assert.deepEqual(native,['appearance']); assert.deepEqual(saved.appearance,desktop);
  online = false; t.mock.timers.tick(4000); await call('appearance',popup); await turn();
  assert.deepEqual(saved.appearance,{cat_appearance:'ginger',theme:'light'},'disconnect retains the last confirmed cache');
  online = true; desktop = {cat_appearance:'soot',theme:'dark'};
  listeners.alarm({name:'ameow-sync'}); await turn();
  listeners.removed();await turn();
  assert.equal(syncs,2);assert.equal(native.length,2);
  assert.equal(alarms.at(-1)[0],'ameow-sync');assert.equal(alarms.at(-1)[1].periodInMinutes,1);
  listeners.startup();await turn();assert.deepEqual(saved.appearance,desktop);
  listeners.install();await turn();assert.equal(native.length,4);assert.equal(writes,2);assert.equal(icons.length,3);
  const tick=async ms=>{t.mock.timers.tick(ms);await turn()};
  await tick(11000);await call('page-options',page,true);assert.equal(native.length,4);
  for(const action of ['page-options','page-submit','page-cover']){await call(action);await tick(4000)}
  assert.equal(native.length,5);assert.equal(writes,2);assert.equal(icons.length,3);
  const focus=id=>listeners.focus(id);
  focus(1);focus(2);focus(-1);await tick(20);focus(3);await tick(1800);
  assert.equal(native.length,5,'internal window switches are quiet');
  focus(-1);await tick(300);assert.equal(native.length,5);
  load();await turn();focus(4);await turn();await tick(200);
  assert.equal(native.length,6,'return after worker suspend');assert.equal(icons.length,3);
  focus(-1);await tick(20);focus(4);await tick(200);
  focus(-1);await tick(150);focus(4);desktop={cat_appearance:'classic',theme:'dark'};
  await tick(1250);assert.equal(native.length,7);assert.deepEqual(saved.appearance,desktop);
  assert.equal(icons.at(-1),'cats/icon-classic-dark.png');
  release=Promise.withResolvers();const waiting=call('appearance',popup);await turn();
  assert.equal((await call('page-submit')).ok,true,'a pending appearance read cannot hold a download');
  focus(-1);await tick(150);focus(4);await tick(1300);
  release.resolve();release=null;await waiting;await turn();assert.equal(native.length,9,'trailing refresh after an older pending read');
  failIcon=true;desktop={cat_appearance:'classic',theme:'light'};await call('appearance',popup);
  assert.deepEqual(saved.appearance,desktop);failIcon=false;await call('appearance',popup);await call('appearance',popup);
  assert.deepEqual(icons.slice(-2),['cats/icon-classic-light.png','cats/icon-classic-light.png']);assert.equal(icons.length,6);
  delete chrome.windows;load();await turn();await call('appearance',popup);assert.equal(icons.length,6);
  for (const cat_appearance of CAT_APPEARANCES) {
    desktop={cat_appearance,theme:'dark'};
    await call('appearance',popup);
    assert.equal(icons.at(-1),'cats/'+catAssetName(desktop,true)+'.png');
    const count=icons.length, previousWrites=writes;
    await call('appearance',popup);
    assert.equal(icons.length,count);assert.equal(writes,previousWrites);
    desktop={...desktop,theme:'light'};await call('appearance',popup);
    assert.equal(icons.length,count+Number(cat_appearance==='classic'));
    assert.deepEqual(saved.appearance,desktop);
  }
});
