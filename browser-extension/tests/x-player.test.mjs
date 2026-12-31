import {XPlayers} from '../src/x-player.mjs';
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

function timeline() {
  const videos=[];
  Object.assign(globalThis,{innerWidth:1200,innerHeight:800,location:new URL('https://x.com/home'),
    document:{querySelectorAll:q=>q==='video'?videos:[]}});
  function card(id,count=1) {
    const group={contains:v=>items.includes(v)};
    const post={id,closest:()=>null,querySelector:()=>null,querySelectorAll:q=>{
      if(q==='video,.ameow-x-slot')return items;
      if(q==='a[href*="/status/"]')return [link];
      return [];
    }};
    const link={closest:q=>q.startsWith('article')?post:null,querySelector:q=>q==='time',getAttribute:()=>'/example/status/'+post.id};
    const items=Array.from({length:count},()=>{
      const n=videos.length+1;
      const video={isConnected:true,paused:true,duration:9,readyState:4,currentSrc:'blob:'+n,
        poster:'https://pbs.twimg.com/ext_tw_video_thumb/'+n+'/img/frame.jpg',
        parentElement:{matches:()=>video.hover,contains:()=>false},
        closest:q=>q.startsWith('article')?post:q==='[role="group"]'?group:video.block && q.includes(video.block)?post:null,
        getBoundingClientRect:()=>({top:20,left:20,right:460,bottom:270}),checkVisibility:()=>!video.hidden};
      videos.push(video);return video;
    });
    return {post,items};
  }
  return {card,players:new XPlayers()};
}

test('X search, profile and timeline lock the exact attachment only while the menu and player remain valid',()=>{
  const {card,players}=timeline(),[first]=card('100').items,[one,two]=card('200',2).items;
  assert.equal(players.select({}),null);
  two.hover=true;
  for(const path of ['/home','/search?q=example','/example','/example/media','/example/with_replies']) {
    location.href='https://x.com'+path;
    assert.equal(players.select({})?.target.url,'https://x.com/example/status/200/video/2');
  }
  const tools={video:two,boundSource:two.currentSrc,binding:players.select({}).target,qualityMenu:{hidden:false}};
  two.hover=false;first.hover=true;one.paused=false;
  assert.equal(players.select(tools)?.video,two);
  two.hidden=true;assert.equal(players.select(tools),null);two.hidden=false;
  two.currentSrc='blob:changed';assert.equal(players.select(tools),null);
  tools.qualityMenu.hidden=true;assert.equal(players.select(tools)?.video,first);
  first.block='[data-is-ad="true"]';assert.equal(players.select(tools),null);
});

test('X rejects reused and promoted players until an unambiguous new owner, stream and poster agree',()=>{
  const {card,players}=timeline(),{post,items:[video]}=card('101');
  const poster=video.poster;video.poster='blob:placeholder';
  const closest=video.closest;
  video.closest=q=>q.startsWith('[data-testid="videoPlayer"]') ? {querySelectorAll:s=>s==='img'?[]:[video],parentElement:{closest:()=>({querySelectorAll:s=>s==='img'?[{src:poster}]:[video]})}} : closest(q);
  assert.equal(players.select({})?.target.key,'x:101:1');
  post.id='102';assert.equal(players.select({}),null);
  video.currentSrc='blob:next';assert.equal(players.select({}),null);
  video.poster=poster.replace('/1/','/2/');assert.equal(players.select({})?.target.key,'x:102:1');
  for(const block of ['[data-is-ad="true"]','[data-is-live="true"]','[data-preloaded="true"]']) {
    video.block=block;assert.equal(players.select({}),null);
  }
  video.block=null;video.duration=Infinity;assert.equal(players.select({}),null);
});
