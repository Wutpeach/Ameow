import test from 'node:test';
import assert from 'node:assert/strict';
import {PAGE_ORIGINS,canonicalTarget,pageHost} from '../src/page-core.mjs';
import {PageTools} from '../src/page-background.mjs';
const url='https://x.com/example/status/1600649710662213632/video/2';
const evidence={url,duration:9,bound:true,count:1};
const target=canonicalTarget('https://x.com/home',evidence);
const sender={documentId:'doc',frameId:0,tab:{id:5},url:'https://x.com/home'};
test('X accepts explicit single attachment URLs only on enabled, exact origins',()=>{
  assert.equal(target.key,'x:1600649710662213632:2');
  assert.equal(target.url,url);
  for(const host of ['x.com','twitter.com']){
    const u=url.replace('x.com',host);assert.equal(PAGE_ORIGINS[host],'https://'+host+'/*');
    assert.equal(canonicalTarget(u,{...evidence,url:u}).url,u);
  }
  for(const other of [url+'?x=1',url+'#x',url.replace('x.com','twitter.com'),url.replace('x.com','x.com.evil'),url.replace('https','http'),url.replace('/2','/0'),url.replace('/2','/5'),url.replace('video','photo'),url.replace('example','a.b'),url.split('/video')[0],url.replace('1600649710662213632','18446744073709551616')]) assert.equal(canonicalTarget(sender.url,{...evidence,url:other}),null,other);
  for(const bad of [{ad:true},{live:true},{duration:Infinity},{count:2},{bound:false}])assert.equal(canonicalTarget(sender.url,{...evidence,...bad}),null);
  assert.equal(pageHost('https://x.com.evil/'),null);
});
function fixture(indexed=true){
 const calls=[];let changed=false,enabled=true;
 const api={storage:{local:{get:async()=>({page_tools:{'x.com':enabled}})}},permissions:{contains:async()=>true},scripting:{executeScript:async s=>{
   assert.equal(s.world,'ISOLATED');assert.deepEqual(s.target.documentIds,['doc']);
   return [{documentId:'doc',result:{...evidence,page_url:'https://x.com/',url:changed?url.replace('/2','/1'):url}}];
 }},runtime:{sendNativeMessage:async (host,{request_id,operation})=>{calls.push(operation);if(operation.operation==='ping')changed=true;return {version:1,request_id,ok:true,bridge:{capabilities:[...(indexed?['indexed_x_video_v1']:[]),'page_submit_v1','quality_options_v1','cover_submit_v1','clip_v1']}};}}};
 return {pages:new PageTools(api),calls,disable:()=>{enabled=false;}};
}
test('X target is checked after capability discovery before all native writes and queries',async()=>{
 for(const action of ['options','submit','submitCover','clip']){
  const {pages,calls}=fixture();const m={...target,clip:action==='clip'?{start_ms:100,end_ms:600}:null,request_id:crypto.randomUUID()};
  await assert.rejects(action==='options'?pages.options(sender,m):action==='submitCover'?pages.submitCover(m,sender):pages.submit(m,sender),/E_PAGE_TARGET/);
  assert.deepEqual(calls.map(o=>o.operation),['ping']);
 }
 const {pages,disable}=fixture();assert.equal(await pages.binding({...sender,documentId:null}),null);
 await assert.rejects(pages.binding({...sender,frameId:3}),/E_PAGE_DISABLED/);disable();await assert.rejects(pages.binding(sender),/E_PAGE_DISABLED/);
});
test('legacy host never receives indexed X queries or submissions',async()=>{
 for(const action of ['options','submit','submitCover']){
  const {pages,calls}=fixture(false);
  const m={...target,clip:null,request_id:crypto.randomUUID()};
  await assert.rejects(action==='options'?pages.options(sender,m):action==='submitCover'?pages.submitCover(m,sender):pages.submit(m,sender),/E_PAGE_UNSUPPORTED/);
  assert.deepEqual(calls.map(o=>o.operation),['ping']);
 }
});
