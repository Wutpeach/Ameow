import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import { Appearance, catAssetName } from '../src/appearance.mjs';

const source = (await readFile(new URL('../src/background.mjs', import.meta.url), 'utf8')).replace(/^import[^\n]+\n/gm, '');

test('idle binding and task checks never refresh native appearance; user actions and minute alarm do', async t => {
  t.mock.timers.enable({apis:['Date','setTimeout'],now:100000});
  const listeners = {}, native = [], saved = {appearance:{cat_appearance:'milk',theme:'dark'}}, alarms = [];
  let online = true, desktop = {cat_appearance:'ginger',theme:'light'};
  const event = name => ({addListener(fn) { listeners[name] = fn; }});
  const chrome = {
    runtime:{id:'owned',getURL:path=>'chrome-extension://owned/'+path,onInstalled:event('install'),onStartup:event('startup'),onMessage:event('message'),
      sendNativeMessage:async (_host,message) => { native.push(message.operation.operation); if (!online) throw Error('E_BRIDGE'); return {version:1,ok:true,request_id:message.request_id,appearance:desktop}; }},
    storage:{local:{get:async()=>structuredClone(saved),set:async value=>Object.assign(saved,structuredClone(value))}},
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
  }
  class Sessions { async sync() {} }
  vm.runInNewContext(source,{chrome,PageTools,Sessions,Appearance,catAssetName,setTimeout,clearTimeout});
  const turn = () => new Promise(resolve => setImmediate(resolve));
  const page = {id:'owned',tab:{id:7},url:'https://www.youtube.com/watch?v=jNQXAC9IVRw'};
  const popup = {id:'owned',url:chrome.runtime.getURL('popup.html')};
  const call = (action,sender=page) => new Promise(resolve => assert.equal(listeners.message({action},sender,resolve),true));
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
  assert.deepEqual(saved.appearance,desktop);
  assert.equal(alarms.at(-1)[0],'ameow-sync'); assert.equal(alarms.at(-1)[1].periodInMinutes,1);
  for (const action of ['page-options','page-submit','page-cover']) { t.mock.timers.tick(4000); await call(action); await turn(); }
  assert.equal(native.length,6,'Popup, recovery/alarm and three explicit page actions remain refresh points');
  for (let n=0;n<75;n++) { t.mock.timers.tick(800); await call('page-binding'); await turn(); }
  assert.equal(native.length,6,'another untouched minute adds no appearance requests');
});
