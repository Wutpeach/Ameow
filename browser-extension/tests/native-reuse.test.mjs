import test from 'node:test';
import assert from 'node:assert/strict';
import {PageTools} from '../src/page-background.mjs';

function fixture(kind='audio') {
  const target={key:'youtube:00000000001',url:'https://www.youtube.com/watch?v=00000000001',duration:12};
  const sender={tab:{id:3},frameId:0,documentId:'one',url:target.url};
  const task={key:target.key,task_id:'owned:1'};
  const ports=[],flags={phase:'Queued',caps:['task_status_v1','page_submit_v1']};
  const runtime={connectNative(){
    let answer,lost;
    const port={ops:[],closed:false,onMessage:{addListener:f=>answer=f},onDisconnect:{addListener:f=>lost=f},
      disconnect(){this.closed=true},drop(){lost()},postMessage({request_id,operation:o}){
        this.ops.push(o.operation);
        const reply={version:1,ok:true,request_id};
        if(o.operation==='ping')reply.bridge={capabilities:flags.caps};
        if(o.operation==='submit')reply.accepted={task_id:'owned:2'};
        if(o.operation==='task_status')reply.task={task_id:flags.wrongTask?'other':o.task_id,phase:flags.phase,resources_released:true};
        if(flags.mismatch===o.operation)reply.request_id='other';
        if(flags.drop===o.operation)return lost();
        if(flags.hold===o.operation){flags.started.resolve();return flags.resume.promise.then(()=>answer(reply))}
        queueMicrotask(()=>answer(reply));
      }};
    ports.push(port);return port;
  },sendNativeMessage(){throw Error('unexpected resend')}};
  const pages=new PageTools({runtime});pages.binding=async()=>target;
  pages.remember(task.task_id,target,sender,kind);
  return {pages,flags,ports,sender,task,read:()=>pages.taskStatus(task,sender),
    submit:()=>pages.submit({...target,clip:null,request_id:crypto.randomUUID()},sender)};
}

test('a status port belongs to one task and document, including queued jobs with released resources',async()=>{
  const f=fixture();await Promise.all([f.read(),f.read()]);
  assert.deepEqual(f.ports[0].ops,['ping','task_status','task_status']);
  await assert.rejects(f.pages.taskStatus(f.task,{...f.sender,documentId:'next'}),/E_PAGE_TARGET/);
  f.flags.phase='Success';await f.read();assert(f.ports[0].closed);
  for(const phase of ['Failure','Partial','Cancelled']){
    f.flags.phase=phase;await f.read();assert(f.ports.at(-1).closed);
  }
});

test('stop, expiry, navigation, authority change and disconnect release the lease; reconnect checks capabilities',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const f=fixture();await f.read();f.pages.stopStatus(f.task,f.sender);assert(f.ports[0].closed);
  await f.read();t.mock.timers.tick(2400);assert(f.ports[1].closed);
  await f.read();f.pages.invalidateQuality('youtube.com','cookies');assert(f.ports[2].closed);
  await f.read();f.ports[3].drop();f.flags.caps=[];await assert.rejects(f.read(),/E_TASK_STATUS_UNSUPPORTED/);
  assert.deepEqual(f.ports[4].ops,['ping']);assert(f.ports[4].closed);
  f.flags.caps=['task_status_v1'];await f.read();f.pages.binding=async()=>null;
  await assert.rejects(f.read(),/E_PAGE_TARGET/);assert(f.ports[5].closed);
});

test('cover already finished at first poll closes immediately; mismatched tasks fail closed',async()=>{
  const f=fixture('cover');f.flags.phase='Success';await f.read();assert(f.ports[0].closed);
  f.flags.wrongTask=true;await assert.rejects(f.read(),/E_BRIDGE/);
  assert.deepEqual(f.ports[1].ops,['ping','task_status']);assert(f.ports[1].closed);
});

test('revocation during status discards the late response',async()=>{
  const f=fixture();Object.assign(f.flags,{hold:'task_status',started:Promise.withResolvers(),resume:Promise.withResolvers()});
  const pending=f.read();await f.flags.started.promise;f.pages.invalidateQuality();f.flags.resume.resolve();
  await assert.rejects(pending,/E_BRIDGE/);assert(f.ports[0].closed);
});

test('a direct submit does not join a slow catalogue, and a missing ACK is never replayed',async()=>{
  const f=fixture();const slow=f.pages.catalogue(f.sender,{url:f.sender.url},['quality_port_v1']);
  Object.assign(f.flags,{hold:'quality_options',started:Promise.withResolvers(),resume:Promise.withResolvers()});
  const reading=slow.read({request_id:'slow',operation:{operation:'quality_options'}});
  await f.flags.started.promise;
  try {await f.submit();assert.deepEqual(f.ports[1].ops,['ping','submit']);assert(f.ports[1].closed)}
  finally {f.flags.resume.resolve();await reading;slow.close()}
  for(const [flag,op] of [['drop','submit'],['mismatch','submit'],['mismatch','ping']]){
    const g=fixture();g.flags[flag]=op;await assert.rejects(g.submit(),/E_BRIDGE/);
    assert.equal(g.ports.length,1);assert(g.ports[0].closed);
    assert.deepEqual(g.ports[0].ops,op==='ping'?['ping']:['ping','submit']);
  }
});
