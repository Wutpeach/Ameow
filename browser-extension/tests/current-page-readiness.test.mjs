import test from 'node:test';
import assert from 'node:assert/strict';
import {PageTools} from '../src/page-background.mjs';
const id='68614ad6000000000b01f1a4';
function setup(mode,site='xiaohongshu') {
  const url=site==='xiaohongshu' ? 'https://www.xiaohongshu.com/explore/'+id+'?xsec_token=SYNTHETIC_ONLY&xsec_source=pc_feed' : 'https://www.douyin.com/video/7000000000000000001';
  const video={isConnected:true,currentSrc:'blob:owned',duration:9,readyState:4,getBoundingClientRect:()=>({width:320,height:180}),checkVisibility:()=>true,closest:selector=>selector.includes('#noteContainer') ? {} : null};
  const root={...video,contains:el=>el===video,querySelectorAll:()=>[video]};
  let reads=0;
  const stream={duration:9000,width:1280,height:720,get masterUrl(){reads++;return 'https://media.example.com/video.mp4';}};
  const note={noteId:id,type:'video',video:{media:{stream:{h264:[stream]}}}};
  Object.assign(globalThis,{location:new URL(url),document:{hidden:false,querySelectorAll:selector=>selector==='video' ? [video] : [root],querySelector:()=>root},window:{__INITIAL_STATE__:{note:{currentNoteId:id,noteDetailMap:{[id]:{note}}}}}});
  if(site==='douyin') video.__reactFiber$owned={stateNode:video,memoizedProps:{awemeInfo:{awemeId:'7000000000000000001',video:{get playAddr(){reads++;return ['https://media.example.com/video.mp4'];}}}}};
  const key=site==='xiaohongshu' ? 'xiaohongshu:'+id : 'douyin:7000000000000000001';
  globalThis.ameowPageTools={binding:{key,url},bindingEpoch:1,explicitCapture:true};
  const calls=[],writes=[];
  const api={storage:{local:{get:async()=>({page_tools:{}})}},permissions:{contains:async()=>true},tabs:{get:async()=>({active:true,discarded:false})},
    scripting:{executeScript:async spec=>[{documentId:'doc-1',frameId:0,result:await spec.func(...(spec.args || []))}]},
    runtime:{sendNativeMessage:async(_host,message)=>{
      const operation=message.operation.operation;calls.push(operation);
      if(operation==='ping') return {ok:true,bridge:{capabilities:['page_submit_v1','quality_submit_v1',...(mode==='official'?['xhs_official_v1']:mode==='system'?['official_page_v1']:[]),...(mode==='old' ? [] : ['current_page_video_v1','current_page_ready_v1'])]}};
      if(operation==='current_page_ready') {
        if(mode==='read-lost') throw Error('E_DISCONNECTED');
        return {version:1,request_id:message.request_id,ok:true,current_page:{ready:mode!=='missing'}};
      }
      writes.push(message.operation);
      if(mode==='lost') throw Error('E_DISCONNECTED');
      if(mode==='rejected') return {version:1,request_id:message.request_id,ok:false,error:'E_PAGE_REJECTED'};
      return {version:1,request_id:message.request_id,ok:true,accepted:{task_id:'owned:1'}};
    }}};
  return {pages:new PageTools(api),sender:{url,tab:{id:1},frameId:0,documentId:'doc-1'},message:{key,url,clip:null,quality:'Saver',request_id:crypto.randomUUID()},calls,writes,reads:()=>reads};
}
test('official host receives bound details without preflighting the optional component',async()=>{
  for (const site of ['douyin','xiaohongshu']) {
    const f=setup('system',site);await f.pages.submit(f.message,f.sender);
    assert.deepEqual(f.calls,['ping','submit_current_page']);
    assert.equal(f.writes[0].submission.capture.document_url,f.message.url);
  }
});
test('XHS official host retains a bound signed note without component readiness or stream rows',async()=>{
  const f=setup('official');
  delete window.__INITIAL_STATE__.note.noteDetailMap[id].note.video.media.stream;
  await f.pages.submit(f.message,f.sender);
  assert.deepEqual(f.calls,['ping','submit_current_page']);
  assert.equal(f.writes[0].submission.capture.url,f.message.url);
});
test('real binding keeps old bridge and missing-component XHS on one ordinary signed-share submit',async()=>{
  for(const mode of ['old','missing']) {
    const f=setup(mode);assert.ok(await f.pages.binding(f.sender));
    await f.pages.submit(f.message,f.sender);
    assert.equal(f.reads(),0);assert.equal(f.writes.length,1);
    assert.deepEqual(f.writes[0],{operation:'submit',url:f.message.url,clip:null,quality:'Saver'});
  }
});
test('real binding ready component captures and sends exactly one current-page write',async()=>{
  const f=setup('ready');await f.pages.submit(f.message,f.sender);
  assert.ok(f.reads()>0);assert.equal(f.writes.length,1);assert.equal(f.writes[0].operation,'submit_current_page');
  assert.deepEqual(f.calls,['ping','current_page_ready','submit_current_page']);
});
test('lost or rejected writes never trigger a second submit; unknown readiness reads capture nothing',async()=>{
  for(const mode of ['lost','rejected']) {
    const f=setup(mode);await assert.rejects(()=>f.pages.submit(f.message,f.sender));
    assert.equal(f.writes.length,1);assert.equal(f.writes[0].operation,'submit_current_page');
  }
  const f=setup('read-lost');await assert.rejects(()=>f.pages.submit(f.message,f.sender));assert.equal(f.writes.length,0);assert.equal(f.reads(),0);
});
test('new site with unready component reports unavailable without reading body or writing',async()=>{
  const f=setup('missing','douyin');assert.ok(await f.pages.binding(f.sender));
  await assert.rejects(()=>f.pages.submit(f.message,f.sender),/E_CURRENT_PAGE_UNAVAILABLE/);
  assert.equal(f.reads(),0);assert.equal(f.writes.length,0);
});

function menuBridge(mode='ready') {
  const f=setup('ready');const queries=[];
  const send=f.pages.api.runtime.sendNativeMessage;
  f.pages.api.runtime.sendNativeMessage=async(host,m)=>{
    if (m.operation.operation==='quality_options') {
      queries.push(m.operation);
      if(mode==='failed')throw Error('disconnected');
      return {version:1,request_id:m.request_id,ok:true,quality_options:{default_quality:'Balanced',levels:[{short_edge:1080,width:1080,height:1920,audio:'aac'}],reason:null}};
    }
    const r=await send(host,m);
    if(r.bridge)r.bridge.capabilities.push('quality_options_v1','exact_quality_v1','cover_submit_v1');
    return r;
  };
  Object.assign(globalThis.ameowPageTools,{qualityMenu:{hidden:false},optionsGeneration:2,explicitCapture:false});
  return {...f,queries,options:{...f.message,generation:2}};
}

test('menu reads current-page quality; exact is a single fresh submission',async()=>{
  const f=menuBridge();
  assert.equal((await f.pages.options(f.sender)).cover,true);assert.equal(f.reads(),0);
  const menu=await f.pages.options(f.sender,f.options);
  assert.equal(menu.default_quality,'Balanced');assert.equal(menu.levels[0].short_edge,1080);
  assert.equal(f.queries.length,1);assert.equal(f.writes.length,0);
  const before=f.reads();assert.ok(before>0);
  globalThis.ameowPageTools.qualityMenu.hidden=true;globalThis.ameowPageTools.explicitCapture=true;
  await f.pages.submit({...f.message,quality:undefined,exact_short_edge:1080},f.sender);
  assert.equal(f.queries.length,1);assert.equal(f.writes.length,1);assert.ok(f.reads()>before);
  assert.equal(f.writes[0].submission.exact_short_edge,1080);assert.equal(f.writes[0].submission.quality,null);
});

test('hover capture requires the active document and matching read, rechecks access after ping',async()=>{
  const f=menuBridge();const message={...f.options,prefetch:true};
  globalThis.ameowPageTools.qualityMenu.hidden=true;
  globalThis.ameowPageTools.qualityRead={generation:2};
  await assert.rejects(f.pages.options(f.sender,message),/E_PAGE_TARGET/);
  assert.equal(f.calls.length,0);
  f.sender.tab.active=true;
  assert.equal((await f.pages.options(f.sender,message)).levels[0].short_edge,1080);
  const send=f.pages.api.runtime.sendNativeMessage;
  f.pages.api.runtime.sendNativeMessage=async(h,m)=>{
    if(m.operation.operation==='ping')f.pages.api.permissions.contains=async()=>false;
    return send(h,m);
  };
  await assert.rejects(f.pages.options(f.sender,message),/E_PAGE_DISABLED/);
  assert.equal(f.queries.length,1);assert.equal(f.writes.length,0);
});

test('lost quality reads never submit; stale or closed menu cannot read body',async()=>{
  const f=menuBridge('failed');const options=await f.pages.options(f.sender,f.options);
  assert.equal(options.reason,'failed');assert.ok(options.quality.includes('Highest'));assert.equal(f.writes.length,0);
  const g=menuBridge();globalThis.ameowPageTools.optionsGeneration++;
  await assert.rejects(()=>g.pages.options(g.sender,g.options),/E_PAGE_TARGET/);
  assert.equal(g.reads(),0);assert.equal(g.queries.length,0);
});

test('exact quality cannot silently downgrade on an old bridge or conflict with a preset or clip',async()=>{
  const f=setup('old');await assert.rejects(()=>f.pages.submit({...f.message,quality:undefined,exact_short_edge:1080},f.sender),/E_QUALITY_UNSUPPORTED/);
  assert.equal(f.writes.length,0);
  const g=menuBridge();for(const quality of ['Saver',undefined]){
    await assert.rejects(()=>g.pages.submit({...g.message,quality,exact_short_edge:quality?1080:0},g.sender),/E_QUALITY_UNSUPPORTED/);
  }
  assert.equal(g.writes.length,0);assert.equal(g.reads(),0);
});

test('unready signed XHS shares never go to metadata inspection; explicit URL submit remains intact',async()=>{
  const f=menuBridge();const send=f.pages.api.runtime.sendNativeMessage;
  f.pages.api.runtime.sendNativeMessage=async(h,m)=>m.operation.operation==='current_page_ready' ? {version:1,request_id:m.request_id,ok:true,current_page:{ready:false}} : send(h,m);
  assert.equal((await f.pages.options(f.sender,f.options)).reason,'policy');
  assert.equal(f.queries.length,0);assert.equal(f.reads(),0);
  await assert.rejects(()=>f.pages.submit({...f.message,quality:undefined,exact_short_edge:720},f.sender),/E_QUALITY_UNAVAILABLE/);
  await f.pages.submit(f.message,f.sender);assert.equal(f.writes.length,1);assert.equal(f.writes[0].url,f.message.url);
  await assert.rejects(()=>f.pages.submit(f.message,f.sender),/E_PAGE_PENDING/);
  assert.equal(f.writes.length,1);
});

test('revoking access during readiness stops the URL quality query before native dispatch',async()=>{
  const f=menuBridge();const send=f.pages.api.runtime.sendNativeMessage;
  f.pages.api.runtime.sendNativeMessage=async(h,m)=>{
    if (m.operation.operation==='current_page_ready') {
      f.pages.api.permissions.contains=async()=>false;
      return {version:1,request_id:m.request_id,ok:true,current_page:{ready:false}};
    }
    return send(h,m);
  };
  await assert.rejects(()=>f.pages.options(f.sender,f.options),/E_PAGE_DISABLED/);
  assert.equal(f.queries.length,0);assert.equal(f.writes.length,0);
});

test('live capture uses the same context at lookup and click, invalidates on session changes',async()=>{
  const f=setup('ready','douyin');const seen=[];
  const api=f.pages.api.runtime, send=api.sendNativeMessage;
  globalThis.ameowPageTools.qualityMenu={hidden:false};globalThis.ameowPageTools.optionsGeneration=2;
  api.sendNativeMessage=async(host,msg)=>{
    const op=msg.operation;
    if (op.operation==='quality_options') {seen.push(op.cache_context);return {ok:true,version:1,request_id:msg.request_id,quality_options:{levels:[],default_quality:'Saver'}};}
    const reply=await send(host,msg);
    if(op.operation==='ping') reply.bridge.capabilities.push('quality_options_v1','quality_context_v1');
    return reply;
  };
  const message={...f.message,generation:2,epoch:1};
  await f.pages.options(f.sender,message);await f.pages.options(f.sender,message);
  await f.pages.submit(message,f.sender);
  assert.match(seen[0],/^[0-9a-f]{64}$/);assert.equal(seen[0],seen[1]);assert.equal(seen[0],f.writes[0].submission.cache_context);
  f.pages.invalidateQuality('douyin.com');await f.pages.options(f.sender,message);
  assert.notEqual(seen[0],seen[2]);assert.equal(f.writes.length,1);
});

test('exact submission rejects a stale catalogue after an account change',async()=>{
  const f=menuBridge();
  const runtime=f.pages.api.runtime,send=runtime.sendNativeMessage;
  runtime.sendNativeMessage=async(host,message)=>{
    const result=await send(host,message);
    if (result.bridge) result.bridge.capabilities.push('quality_context_v1');
    return result;
  };
  const options=await f.pages.options(f.sender,{...f.options,epoch:1});
  assert.match(options.catalogue,/^[0-9a-f]{64}$/);
  f.pages.invalidateQuality('xiaohongshu.com');
  Object.assign(globalThis.ameowPageTools,{explicitCapture:true});
  await assert.rejects(()=>f.pages.submit({...f.message,quality:undefined,epoch:1,catalogue:options.catalogue,exact_short_edge:1080},f.sender),/E_QUALITY_UNAVAILABLE/);
  assert.equal(f.writes.length,0);
});
