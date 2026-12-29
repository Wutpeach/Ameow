import test from 'node:test';
import assert from 'node:assert/strict';
import {PageTools} from '../src/page-background.mjs';
import {artifactDelivery} from '../src/page-core.mjs';

const url='https://www.youtube.com/watch?v=jNQXAC9IVRw';
const target={url,key:'youtube:jNQXAC9IVRw',duration:19};
const sender={tab:{id:17,url},documentId:'doc'};
const message={...target,request_id:crypto.randomUUID(),clip:{start_ms:0,end_ms:900},quality:'Highest',args:['ignored']};
function fixture(capabilities, afterPing=()=>{}) {
  const calls=[];
  const pages=new PageTools({runtime:{sendNativeMessage:async (_host,{request_id,operation})=>{
    if (operation.operation==='ping') {afterPing(pages);return {ok:true,bridge:{capabilities}};}
    calls.push(operation);
    return {version:1,request_id,ok:true,accepted:{task_id:'test:1',artifact:'audio'}};
  }},tabs:{query:async()=>[sender.tab]}});
  pages.api.permissions={contains:async()=>true};
  let bindings=0;
  pages.binding=async()=>{bindings++;return target;};
  return {pages,calls,bindings:()=>bindings};
}
const popup={...message,action:'popup-audio',tab_id:17,page_url:url,documentId:'doc',epoch:3};
test('popup checks host access before binding without reading the toolbar preference',async()=>{
  const {pages,calls,bindings}=fixture(['audio_submit_v1']);
  pages.api.permissions.contains=async()=>false;
  await assert.rejects(pages.popup(popup),/E_PERMISSION/);
  assert.equal(bindings(),0);
  assert.deepEqual(calls,[]);
});
test('audio is a single URL-only operation, deduplicated across popup and capsule',async()=>{
  for (const fromPopup of [false,true]) {
    const {pages,calls,bindings}=fixture(['audio_submit_v1']);
    const first=await (fromPopup?pages.popup(popup):pages.submitAudio(message,sender));
    await assert.rejects(fromPopup?pages.submitAudio(message,sender):pages.popup(popup),/E_PAGE_PENDING/);
    assert.equal(first.artifact,'audio');
    assert.equal(bindings(),2);
    assert.deepEqual(calls,[{operation:'submit_audio',url}]);
  }
});
test('old hosts and a work changed during capability discovery never submit video',async()=>{
  const old=fixture(['page_submit_v1','cover_submit_v1']);
  await assert.rejects(old.pages.submitAudio(message,sender),/E_AUDIO_UNSUPPORTED/);
  assert.equal(old.bindings(),1);
  const switched=fixture(['audio_submit_v1'],pages=>{pages.binding=async()=>({...target,key:'other'});});
  await assert.rejects(switched.pages.popup(popup),/E_PAGE_TARGET/);
  assert.deepEqual([...old.calls,...switched.calls],[]);
});
test('only one settled verified audio output counts as saved',()=>{
  const task={resources_released:true,accepted:{artifact:'audio'},phase:'Success',files:[{path:'track.m4a',bytes:30,sha256:'a'.repeat(64)}]};
  const state=changes=>artifactDelivery({...task,...changes},'audio');
  assert.equal(state({}),'saved');
  assert.equal(state({resources_released:false}),'running');
  assert.equal(state({phase:'Cancelled'}),'cancelled');
  assert.equal(state({phase:'Failure',failure:{code:'E_AUDIO_MISSING'}}),'missing');
  assert.equal(state({files:[{...task.files[0],path:'video.mp4'}]}),'unverified');
  assert.equal(state({accepted:{artifact:'cover'}}),'unverified');
});
