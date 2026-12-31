import test from 'node:test';
import assert from 'node:assert/strict';
import {PageTools} from '../src/page-background.mjs';

function fixture() {
  const target={key:'youtube:abc',url:'https://www.youtube.com/watch?v=aaaaaaaaaaa'};
  const sender={tab:{id:1},documentId:'doc'};
  let opens=0,disconnects=0,pings=0;
  const frames=[],notifications=[],sentSignal=Array.from({length:4},()=>Promise.withResolvers());
  const runtime={
    async sendNativeMessage(_,msg){
      assert.equal(msg.operation.operation,'ping');pings++;
      return {ok:true,bridge:{capabilities:['quality_context_v1','quality_submit_v1','quality_options_v1','exact_quality_v1','quality_port_v1']}};
    },
    connectNative(){
      opens++;let reply;
      return {onMessage:{addListener:f=>{reply=f}},onDisconnect:{addListener(){}},disconnect(){disconnects++},
        postMessage(frame){frames.push({frame,answer:(value)=>reply({ok:true,version:1,request_id:frame.request_id,quality_options:value})});sentSignal[frames.length-1].resolve()}};
    },
  };
  const pages=new PageTools({runtime,tabs:{get:async()=>({active:true}),async sendMessage(...args){notifications.push(args)}}});
  pages.binding=async()=>target;
  return {pages,frames,sentSignal,notifications,capsule:(prefetch,epoch=1)=>pages.options({...sender,tab:{id:1,active:true}},{...target,epoch,generation:1,prefetch}),stats:()=>[opens,disconnects,pings],query:(epoch=1)=>pages.options(sender,{...target,epoch,generation:1})};
}
async function sent(f,n){
  await f.sentSignal[n-1].promise;
  assert.equal(f.frames.length,n);return f.frames[n-1];
}
test('warm channel rechecks the owner and default, concurrent reads stay correlated, revocation drops stale replies',async()=>{
  const f=fixture();
  try {
    const first=f.query(),a=await sent(f,1);
    const second=f.query(),b=await sent(f,2);
    assert.deepEqual(f.stats(),[1,0,1]);
    assert.equal(a.frame.operation.cache_context,b.frame.operation.cache_context);
    b.answer({default_quality:'Saver',levels:[{short_edge:720}]});
    a.answer({default_quality:'Highest',levels:[{short_edge:1080}]});
    assert.equal((await first).default_quality,'Highest');assert.equal((await second).default_quality,'Saver');
    const changed=f.query(2),c=await sent(f,3);
    assert.notEqual(c.frame.operation.cache_context,a.frame.operation.cache_context);
    f.pages.invalidateQuality('other.com');assert.equal(f.notifications.length,0);
    f.pages.invalidateQuality('youtube.com');c.answer({levels:[{short_edge:480}]});
    assert.equal((await changed).levels,undefined);assert.equal(f.notifications.length,1);
    const next=f.query(),d=await sent(f,4);
    assert.notEqual(a.frame.operation.cache_context,d.frame.operation.cache_context);
    d.answer({levels:[]});await next;assert.deepEqual(f.stats(),[2,1,2]);
  } finally { f.pages.invalidateQuality(); }
});

test('closed capsule drops port summaries and late reads when the session changes',async()=>{
  const f=fixture();
  try {
    const first=f.capsule(true),a=await sent(f,1);
    a.answer({levels:[{short_edge:720}]});assert.equal((await first).warm,true);
    f.pages.invalidateQuality('youtube.com','cookies');
    assert.deepEqual(f.notifications.map(n=>n[1].action),['quality-invalidated']);
    const next=f.capsule(true),b=await sent(f,2);
    f.pages.invalidateQuality('youtube.com','cookies');b.answer({levels:[{short_edge:480}]});
    assert.equal((await next).levels,undefined);
    const active=f.capsule(false),c=await sent(f,3);
    c.answer({levels:[{short_edge:1080}]});assert.equal((await active).levels[0].short_edge,1080);
    const changed=f.capsule(false,2),d=await sent(f,4);
    d.answer({levels:[]});assert.deepEqual((await changed).levels,[]);
  } finally { f.pages.invalidateQuality(); }
});
