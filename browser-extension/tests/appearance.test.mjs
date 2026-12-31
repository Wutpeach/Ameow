import test from 'node:test';
import assert from 'node:assert/strict';
import { Appearance, CAT_APPEARANCES, normalizeAppearance, catAssetName } from '../src/appearance.mjs';
import { coverDelivery } from '../src/page-core.mjs';

test('cover saved requires settled success and verified image outputs, never only an ACK', () => {
  const success = {phase:'Success',resources_released:true,accepted:{artifact:'cover'},files:[{path:'cover.jpg',bytes:120,sha256:'a'.repeat(64)}]};
  assert.equal(coverDelivery(success),'saved');
  assert.equal(coverDelivery({...success,files:[...success.files,...success.files]}),'unverified');
  assert.equal(coverDelivery({...success,accepted:{artifact:'media'}}),'unverified');
  for (const files of [[],[{path:'cover.mp4',bytes:120,sha256:'a'.repeat(64)}],[{path:'cover.jpg',bytes:0,sha256:'a'.repeat(64)}],[{path:'cover.jpg',bytes:120,sha256:null}]]) assert.equal(coverDelivery({...success,files}),'unverified');
  assert.equal(coverDelivery({...success,resources_released:false}),'running');
  assert.equal(coverDelivery({phase:'Queued',resources_released:false}),'running');
  assert.equal(coverDelivery({phase:'Failure',resources_released:true,failure:{code:'E_COVER_MISSING'}}),'missing');
  assert.equal(coverDelivery({phase:'Failure',resources_released:true,failure:{code:'E_ENGINE'}}),'failed');
  assert.equal(coverDelivery({phase:'Cancelled',resources_released:true}),'cancelled');
});

test('ten companions override legacy tray settings and keep a resolved theme', () => {
  assert.equal(CAT_APPEARANCES.length,10);
  for (const cat_appearance of CAT_APPEARANCES) for (const theme of ['light','dark']) {
    assert.deepEqual(normalizeAppearance({settings:{cat_appearance,theme,tray_icon:'apricot'}}),{cat_appearance,theme});
    assert.match(catAssetName({cat_appearance,theme},true), /^(icon-)?(classic-(light|dark)|ameow_blue|apricot|milk|ginger|soot|huajuan|waipi|jojo|huoguo)$/);
  }
  assert.equal(normalizeAppearance({settings:{tray_icon:'ameow_blue'}}).cat_appearance,'ameow_blue');
  assert.equal(normalizeAppearance({snapshot:{settings:{tray_icon:'apricot'}}}).cat_appearance,'apricot');
  assert.deepEqual(normalizeAppearance({cat_appearance:'unexpected',theme:'system'}),{cat_appearance:'classic',theme:'light'});
});

test('saved appearance survives disconnect and restart, and reconnect replaces cached values', async () => {
  const saved = {}, calls = [], icons = []; let response, disconnected = false, writes = 0;
  const api = {storage:{local:{get:async () => structuredClone(saved),set:async data => {writes++;Object.assign(saved,data);}}},
    runtime:{sendNativeMessage:async (host,message) => {calls.push(message); if (disconnected) throw Error('E_BRIDGE'); return {version:1,ok:true,request_id:message.request_id,appearance:response};}}};
  const first = new Appearance(api, async value => icons.push(value));
  for (const cat_appearance of CAT_APPEARANCES) {
    response = {cat_appearance,theme:'dark'}; await first.refresh(true);
    assert.deepEqual(saved.appearance,{cat_appearance,theme:'dark'});
  }
  const restarted = new Appearance(api);
  await restarted.refresh(true);
  assert.equal(writes,CAT_APPEARANCES.length);
  disconnected = true;
  assert.deepEqual(await restarted.refresh(true),{cat_appearance:'huoguo',theme:'dark'});
  assert.deepEqual(saved.appearance,{cat_appearance:'huoguo',theme:'dark'});
  disconnected = false; response = {cat_appearance:'milk',theme:'light'}; await restarted.refresh(true);
  assert.deepEqual(saved.appearance,{cat_appearance:'milk',theme:'light'});
  assert.equal(writes,CAT_APPEARANCES.length+1);
  assert.equal(icons.length,CAT_APPEARANCES.length); assert(calls.every(call => call.operation.operation === 'appearance'));
});
