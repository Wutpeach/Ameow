import {mediaForPage} from '../src/player.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { captureCurrentWork, captureForSubmit } from '../src/current-page.mjs';
import { readPlayer, PageTools } from '../src/page-background.mjs';
import { canonicalTarget, mediaDelivery } from '../src/page-core.mjs';
const id='68614ad6000000000b01f1a4';
function fixture() {
  const url='https://www.xiaohongshu.com/explore/'+id+'?xsec_token=SYNTHETIC_ONLY';
  const video={isConnected:true,currentSrc:'blob:owned',duration:9,getBoundingClientRect:()=>({width:320,height:180}),checkVisibility:()=>true,closest:selector=>selector.includes('#noteContainer') ? ({}) : null};
  const root={...video,contains:el=>el===video,querySelectorAll:()=>[video]};
  const note={noteId:id,type:'video',title:'Owned fixture',user:{nickname:'Public',access_token:'MUST_NOT_COPY'},video:{media:{stream:{h264:[{masterUrl:'https://media.example.com/video.mp4',width:1280,height:720,headers:{Authorization:'MUST_NOT_COPY'}}]}}},imageList:[{urlDefault:'https://media.example.com/cover.jpg'}]};
  Object.assign(globalThis,{location:new URL(url),document:{hidden:false,querySelectorAll:selector=>selector==='video' ? [video] : [root],querySelector:()=>root},window:{__INITIAL_STATE__:{note:{currentNoteId:id,noteDetailMap:{[id]:{note}}}}}});
  const target={key:'xiaohongshu:'+id,url,duration:9};
  globalThis.ameowPageTools={binding:target,bindingEpoch:1,explicitCapture:true};
  return {url,video,note,target};
}
function apiFor(target,onMain) {
  const calls=[];
  return {calls,tabs:{get:async()=>({active:true,discarded:false})},scripting:{executeScript:async spec=>{
    calls.push({world:spec.world,name:spec.func.name,capture:spec.args?.[1]===true});
    const result=await spec.func(...(spec.args || []));
    if(spec.world==='MAIN') onMain?.();
    return [{documentId:'document-1',frameId:0,result}];
  }},runtime:{sendNativeMessage:async(_host,message)=>{
    calls.push({operation:message.operation.operation});
    if(message.operation.operation==='ping') return {ok:true,bridge:{capabilities:['page_submit_v1','quality_submit_v1','current_page_video_v1','current_page_ready_v1']}};
    if(message.operation.operation==='current_page_ready') return {version:1,request_id:message.request_id,ok:true,current_page:{ready:true}};
    assert.equal(message.operation.operation,'submit_current_page');
    assert.equal(message.operation.submission.capture.document_id,'document-1');
    return {version:1,ok:true,request_id:message.request_id,accepted:{task_id:'owned:1'}};
  }}};
}
const sender={tab:{id:1},frameId:0,documentId:'document-1',url:'https://www.xiaohongshu.com/explore/'+id};
test('capture keeps authorized URL parameters and strips unapproved nested fields',async()=>{
  fixture();const result=await captureCurrentWork({site:'xiaohongshu',id},true);
  assert.ok(result.url.includes('xsec_token='));
  assert.ok(!result.body.includes('MUST_NOT_COPY'));
  const note=JSON.parse(result.body).note.noteDetailMap[id].note;
  assert.equal(note.video.media.stream.h264[0].masterUrl,'https://media.example.com/video.mp4');
});
test('binding returns no media URL and never reads address fields',async()=>{
  const {note}=fixture();Object.defineProperty(note.video.media.stream.h264[0],'masterUrl',{get(){throw Error('capture during binding');}});
  const result=await captureCurrentWork({site:'xiaohongshu',id},false);
  assert.equal(result.id,id);assert.ok(!JSON.stringify(result).includes('media.example'));
});
test('stale currentNoteId and hidden or ambiguous players reject',async()=>{
  fixture();window.__INITIAL_STATE__.note.currentNoteId='other';assert.equal(await captureCurrentWork(null,true),null);
  const {video}=fixture();document.querySelectorAll=()=>[video,video];assert.equal(await captureCurrentWork(null,true),null);
});
test('submit alone captures and keeps existing quality and task ownership',async()=>{
  const {target}=fixture(),api=apiFor(target),pages=new PageTools(api);pages.binding=async()=>target;pages.enabled=async()=>true;
  const accepted=await pages.submit({...target,clip:null,quality:'Saver',request_id:crypto.randomUUID()},sender);
  assert.equal(accepted.task_id,'owned:1');assert.equal(pages.tasks.get('owned:1').key,target.key);
  assert.equal(api.calls.filter(c=>c.name==='captureCurrentWork' && c.capture).length,1);
  assert.deepEqual(api.calls.filter(c=>c.operation).map(c=>c.operation),['ping','current_page_ready','submit_current_page']);
});
test('document and SPA changes or untrusted actions never submit payload',async()=>{
  const {target}=fixture(),api=apiFor(target,()=>ameowPageTools.bindingEpoch++);
  await assert.rejects(()=>captureForSubmit(api,sender,target),/E_PAGE_TARGET/);
  assert.equal(api.calls.filter(c=>c.operation==='submit_current_page').length,0);
  fixture();ameowPageTools.explicitCapture=false;
  await assert.rejects(()=>captureForSubmit(apiFor(target),sender,target),/E_PAGE_TARGET/);
});
test('media result needs settled verified file, never just ACK',()=>{
  assert.equal(mediaDelivery({task_id:'owned:1'}),'running');
  assert.equal(mediaDelivery({phase:'Success',resources_released:true,accepted:{artifact:'media'},files:[]}),'unverified');
  assert.equal(mediaDelivery({phase:'Success',resources_released:true,accepted:{artifact:'media'},files:[{path:'owned.mp4',bytes:20,sha256:'a'.repeat(64)}]}),'saved');
});

test('media result accepts the existing omitted Media default only inside an accepted object',()=>{
  const task={phase:'Success',resources_released:true,accepted:{url:'https://weibo.com/5543176559/R8EBhczqm'},files:[{path:'owned.mp4',bytes:1171960,sha256:'E0ADDAB6B7BDD4E9548BFA706D6172ACD8F5738AAAB4762E232D7B6D79A703A1'}]};
  assert.equal(mediaDelivery(task),'saved');
  for(const accepted of [undefined,null,[],false,{artifact:null},{artifact:'cover'},{artifact:'unknown'}]) assert.equal(mediaDelivery({...task,accepted}),'unverified');
  for(const files of [[],[task.files[0],task.files[0]],[{...task.files[0],bytes:0}],[{...task.files[0],sha256:'short'}],[{...task.files[0],path:'cover.jpg'}]]) assert.equal(mediaDelivery({...task,files}),'unverified');
  assert.equal(mediaDelivery({...task,resources_released:false}),'running');
  assert.equal(mediaDelivery({...task,phase:'Failure'}),'failed');
  assert.equal(mediaDelivery({...task,phase:'Downloading'}),'running');
});
test('new sites require explicit identity-bound evidence',()=>{
  const evidence={id:'7000000000000000001',duration:9,count:1,bound:true,ordinary_vod:true};
  assert.equal(canonicalTarget('https://www.douyin.com/video/7000000000000000001',evidence)?.key,'douyin:7000000000000000001');
  assert.equal(canonicalTarget('https://www.douyin.com/video/7000000000000000002',evidence),null);
  assert.equal(canonicalTarget('https://www.douyin.com/video/7000000000000000001',{...evidence,bound:false}),null);
});


function element(tag, children = [], attrs = {}) {
  const node = {tag,children,attrs,isConnected:true,shown:true,
    getBoundingClientRect() {return {width:this.shown ? 320 : 0,height:this.shown ? 180 : 0};},
    checkVisibility() {return this.shown;},
    getAttribute(key) {return Object.hasOwn(this.attrs,key) ? this.attrs[key] : null;},
    contains(other) {return this===other || this.children.some(child=>child.contains(other));},
    querySelectorAll(selector) {assert.ok(['video','article','header','a[href]'].includes(selector));return this.children.flatMap(child=>[...((selector==='a[href]' ? child.tag==='a' && Object.hasOwn(child.attrs,'href') : child.tag===selector) ? [child] : []),...child.querySelectorAll(selector)]);},
    closest(selector) {
      for(let current=this;current;current=current.parentElement) {
        if(current.tag===selector || Object.keys(current.attrs).some(key=>selector==='['+key+']')) return current;
        for(const [key,value] of Object.entries(current.attrs)) if(selector.includes('['+key+'="'+value+'"]')) return current;
      }
      return null;
    },
  };
  for(const child of children) child.parentElement=node;
  return node;
}
function pageFor(site) {
  const video=element('video');Object.assign(video,{currentSrc:'blob:owned',duration:9,srcObject:null});
  const root=element('div',[video]),outer=element('div',[root]),body=element('body',[outer]);
  const url=site==='douyin' ? 'https://www.douyin.com/video/7000000000000000001' : 'https://weibo.com/5543176559/R8EBhczqm';
  Object.assign(globalThis,{location:new URL(url),document:{hidden:false,body,documentElement:body,querySelectorAll:()=>body.querySelectorAll('video')},window:{}});
  return {video,root,outer,body};
}
function dyWork(id='7000000000000000001',name='current') {
  return {awemeId:id,video:{duration:9000,playAddr:{urlList:['https://media.example.com/'+name+'.mp4']}}};
}
function dyFixture(work=dyWork(),props={}) {
  const page=pageFor('douyin');
  const ancestor={stateNode:page.outer,memoizedProps:{awemeInfo:dyWork('7000000000000000001','ancestor')}};
  const nearest={stateNode:page.root,memoizedProps:{awemeInfo:work,...props},return:ancestor};
  page.video.__reactFiber$owned={stateNode:page.video,memoizedProps:{preload:'auto'},return:nearest};
  return {...page,nearest,ancestor,work};
}
function wbWork(id='5320626952996110',bid='R8EBhczqm',name='current') {
  return {idstr:id,mblogid:bid,page_info:{object_id:'1034:5320622457421944',media_info:{duration:9,stream_url:'https://media.example.com/'+name+'.mp4'}}};
}
function wbFixture(work=wbWork(),props={}) {
  const page=pageFor('weibo');
  const ancestor={vnode:{el:page.outer},props:{mblog:wbWork('5320626952996110','R8EBhczqm','ancestor')}};
  const nearest={vnode:{el:page.root},props:{mblog:work,...props},parent:ancestor};
  page.video.__vueParentComponent=nearest;
  return {...page,nearest,ancestor,work};
}
function wbArticleFixture() {
  const page=pageFor('weibo'),link=element('a',[],{href:location.href}),header=element('header',[link]);
  const article=element('article',[header,page.root]);page.outer.children=[article];article.parentElement=page.outer;
  return {...page,link,header,article};
}
function wbResponse(work=wbWork()) {
  let emitted=false;const bytes=new TextEncoder().encode(JSON.stringify(work));
  return {ok:true,headers:{get:()=>null},body:{getReader:()=>({read:async()=>emitted ? {done:true} : (emitted=true,{done:false,value:bytes}),cancel:async()=>{}})}};
}

for (const entry of ['detail/5320626952996110','newlogin?layerid=5320626952996110']) {
  for (const binding of ['article','card','component']) {
    test('Weibo permalink for '+entry+' via '+binding+' agrees at lookup and submit',async t=>{
      const page=wbArticleFixture(),post=location.href,mid='5320626952996110';
      location.href='https://weibo.com/'+entry;
      if (binding==='card') page.root.attrs['data-mid']=mid;
      if (binding==='component') page.video.__vueParentComponent={vnode:{el:page.root},props:{mblog:wbWork()}};
      t.mock.method(globalThis,'fetch',async()=>wbResponse());
      const target=canonicalTarget(location.href,await captureCurrentWork());
      globalThis.ameowPageTools={binding:target,bindingEpoch:1,video:page.video,explicitCapture:true,qualityMenu:{hidden:false},optionsGeneration:2};
      const api=apiFor(target),source={...sender,url:location.href};
      for (const generation of [2,undefined]) {
        const capture=await captureForSubmit(api,source,target,generation,true);
        assert.equal(capture.url,post);
        assert.equal(capture.document_url,location.href);
      }
      assert.equal((await captureForSubmit(api,source,target)).url,target.url);
      page.link.attrs.href='/detail/'+mid;
      assert.equal((await captureForSubmit(api,source,target,2,true)).url,target.url);
    });
  }
}

test('Weibo permalink never substitutes a foreign or stale title link for a bound card',async t=>{
  const page=wbArticleFixture(),post=location.href,id='5320626952996110';
  location.href='https://weibo.com/detail/'+id;
  page.root.attrs.mid=id;
  const capture=()=>captureCurrentWork({site:'weibo',id,official:true},true);
  const fetch=t.mock.method(globalThis,'fetch',async()=>wbResponse());
  for (const href of [null,post.replace('weibo.com','example.invalid'),post.slice(0,-1)+'n']) {
    page.link.attrs.href=href;
    assert.equal((await capture()).url,location.href);
  }
  page.link.attrs.href=post;
  fetch.mock.mockImplementation(async()=>{page.link.attrs.href='/detail/'+id;return wbResponse();});
  await assert.rejects(capture(),/E_PAGE_TARGET/);
});

test('Weibo nearest own article header binds a unique exact current-post link without idle fetch',async()=>{
  const page=wbArticleFixture(),original=globalThis.fetch;let fetches=0;
  globalThis.fetch=async(url,options)=>{fetches++;assert.equal(url,'https://weibo.com/ajax/statuses/show?id=R8EBhczqm');assert.equal(options.credentials,'same-origin');assert.equal(options.redirect,'error');assert.ok(options.signal);return wbResponse();};
  try {
    const bound=await captureCurrentWork(null,false);assert.equal(bound.id,'5320626952996110');assert.equal(fetches,0);
    const target=canonicalTarget(location.href,bound);globalThis.ameowPageTools={binding:target,bindingEpoch:1,explicitCapture:true};
    const api=apiFor(target),pages=new PageTools(api);pages.enabled=async()=>true;
    await pages.submit({...target,clip:null,quality:'Balanced',request_id:crypto.randomUUID()},{...sender,url:location.href});
    assert.equal(fetches,1);assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,1);
    assert.equal(page.video.closest('article'),page.article);
  } finally {globalThis.fetch=original;}
});

test('Weibo article identity rejects wrong, external, ambiguous, nested or non-header evidence',async()=>{
  const mutations=[
    page=>{page.link.attrs.href='https://weibo.com/5543176559/R8EBhczqn';},
    page=>{page.link.attrs.href='https://weibo.com/5543176560/R8EBhczqm';},
    page=>{page.link.attrs.href='https://www.weibo.com/5543176559/R8EBhczqm';},
    page=>{page.link.attrs.href='https://evil.example/5543176559/R8EBhczqm';},
    page=>{page.link.attrs.href='https://user@weibo.com/5543176559/R8EBhczqm';},
    page=>{page.link.attrs.href=location.href+'#other';},
    page=>{const link=element('a',[],{href:location.href+'#other'});page.header.children.push(link);link.parentElement=page.header;},
    page=>{const link=element('a',[],{href:'https://weibo.com/5543176559/R8EBhczqn'});page.header.children.push(link);link.parentElement=page.header;},
    page=>{page.header.children=[];page.article.children.push(page.link);page.link.parentElement=page.article;},
    page=>{const header=element('header');page.article.children.push(header);header.parentElement=page.article;},
    page=>{const nested=element('article');page.article.children.push(nested);nested.parentElement=page.article;},
    page=>{const nearest=element('article',[page.root]);page.article.children=[page.header,nearest];nearest.parentElement=page.article;},
    page=>{const sibling=element('video');sibling.shown=false;page.article.children.push(sibling);sibling.parentElement=page.article;},
    page=>{const sibling=element('video');page.article.children.push(sibling);sibling.parentElement=page.article;},
    page=>{page.root.attrs['data-mid']='5320626952996111';},
    page=>{page.video.__vueParentComponent={vnode:{el:page.root},props:{status:wbWork('5320626952996111','R8EBhczqn')}};},
  ];
  for(const mutate of mutations) {
    const page=wbArticleFixture();mutate(page);
    const bound=await captureCurrentWork(null,false).catch(error=>{assert.match(error.message,/E_PAGE_TARGET/);return null;});
    assert.equal(bound,null);
  }
});

test('Weibo article capture rechecks the same header, player and every fetched identity',async()=>{
  const original=globalThis.fetch;
  try {for(const mutate of [
    page=>{page.link.attrs.href='https://weibo.com/5543176559/R8EBhczqn';},
    page=>{page.article.isConnected=false;},
    page=>{const replacement=element('a',[],{href:location.href});page.header.children=[replacement];replacement.parentElement=page.header;},
    page=>{const sibling=element('video');sibling.shown=false;page.article.children.push(sibling);sibling.parentElement=page.article;},
    page=>{location=new URL('https://weibo.com/5543176559/R8EBhczqn');},
  ]) {
    const page=wbArticleFixture();globalThis.fetch=async()=>{mutate(page);return wbResponse();};
    await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  }
  wbArticleFixture();globalThis.fetch=async()=>wbResponse({...wbWork(),mid:'5320626952996111'});
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  } finally {globalThis.fetch=original;}
});

test('Weibo article navigation cancels pending capture without a write and allows a fresh click',async()=>{
  const originalFetch=globalThis.fetch,originalNavigation=globalThis.navigation;globalThis.navigation=new EventTarget();
  try {
    wbArticleFixture();const target=canonicalTarget(location.href,await captureCurrentWork(null,false));
    globalThis.ameowPageTools={binding:target,bindingEpoch:1,explicitCapture:true};
    let signal;globalThis.fetch=async(_url,options)=>{signal=options.signal;return new Promise(()=>{});};
    const api=apiFor(target),pages=new PageTools(api);pages.enabled=async()=>true;
    const message={...target,clip:null,request_id:crypto.randomUUID()},origin={...sender,url:location.href};
    const pending=pages.submit(message,origin);await new Promise(setImmediate);ameowPageTools.bindingEpoch++;navigation.dispatchEvent(new Event('navigate'));
    await assert.rejects(pending,/E_PAGE_TARGET/);assert.equal(signal.aborted,true);assert.equal(globalThis.ameowCaptureGuard,undefined);assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,0);
    globalThis.fetch=async()=>wbResponse();await pages.submit({...message,request_id:crypto.randomUUID()},origin);
    assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,1);
  } finally {globalThis.fetch=originalFetch;globalThis.navigation=originalNavigation;}
});

test('unknown Xiaohongshu codec groups retain safe candidates and null facts',async()=>{
  const {note}=fixture();
  note.video.media.stream.future_codec_v2=[{masterUrl:'https://media.example.com/future.mp4',backupUrls:['https://media.example.com/backup.mp4'],videoCodec:null,audioCodec:null,headers:{Authorization:'MUST_NOT_COPY'}}];
  note.video.media.stream['']=[{masterUrl:'https://media.example.com/unknown.mp4'}];
  const result=await captureCurrentWork(null,true),stream=JSON.parse(result.body).note.noteDetailMap[id].note.video.media.stream;
  assert.equal(stream.h264.length,1);assert.equal(stream.future_codec_v2.length,1);assert.equal(stream[''].length,1);
  assert.equal(stream.future_codec_v2[0].videoCodec,null);assert.equal(stream.future_codec_v2[0].audioCodec,null);
  assert.deepEqual(stream.future_codec_v2[0].backupUrls,['https://media.example.com/backup.mp4']);
  assert.ok(!result.body.includes('MUST_NOT_COPY'));
});
test('unknown group names cannot alter prototypes and keep bounded shape',async()=>{
  const {note}=fixture();
  Object.defineProperty(note.video.media.stream,'__proto__',{enumerable:true,value:[{masterUrl:'https://media.example.com/prototype.mp4'}]});
  const value=JSON.parse((await captureCurrentWork(null,true)).body).note.noteDetailMap[id].note.video.media.stream;
  assert.equal(Object.hasOwn(value,'__proto__'),true);assert.equal(Object.prototype.masterUrl,undefined);
  note.video.media.stream['x'.repeat(65)]=[];
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Douyin nearest conflicting player object cannot be replaced by matching ancestor',async()=>{
  const {ancestor}=dyFixture(dyWork('7000000000000000002','wrong'));
  let ancestorRead=false;Object.defineProperty(ancestor,'memoizedProps',{get(){ancestorRead=true;throw Error('ancestor must not be consulted');}});
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  assert.equal(ancestorRead,false);
});
test('Douyin same-ID objects use only the nearest actual player',async()=>{
  dyFixture();const result=await captureCurrentWork(null,true);const work=JSON.parse(result.body).aweme_detail;
  assert.deepEqual(work.video.playAddr.urlList,['https://media.example.com/current.mp4']);
  assert.ok(!result.body.includes('ancestor.mp4'));
});
test('Douyin same-ID preloaded or recommended contexts are not ordinary current players',async()=>{
  for(const props of [{isPreload:true},{isActive:false},{isRecommendation:true},{recommendList:[]}]) {
    dyFixture(dyWork(),props);await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  }
  const page=dyFixture();const preload=element('video');preload.shown=false;preload.parentElement=page.root;page.root.children.push(preload);
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  document.querySelectorAll=q=>q==='video'?[page.video,preload]:[page.root];
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Douyin never searches past a mismatched fiber attachment or contradictory ID aliases',async()=>{
  const page=dyFixture();page.video.__reactFiber$owned.stateNode=element('video');
  page.root.__reactFiber$other={stateNode:page.root,memoizedProps:{awemeInfo:dyWork()}};
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  dyFixture({...dyWork(),aweme_id:'7000000000000000002'});
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  const near=dyFixture();near.video.__reactFiber$owned.memoizedProps.aweme_info=dyWork('111');
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  near.video.__reactFiber$owned.memoizedProps={awemeId:'111'};
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Weibo nearest conflicting post cannot be replaced by a matching ancestor',async()=>{
  const {ancestor}=wbFixture(wbWork('5320626952996111','R8EBhczqn','wrong'));
  let ancestorRead=false;Object.defineProperty(ancestor,'props',{get(){ancestorRead=true;throw Error('ancestor must not be consulted');}});
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);assert.equal(ancestorRead,false);
});
test('Weibo nearest card conflict remains a conflict despite a matching parent card and component',async()=>{
  const page=wbFixture();page.root.attrs['data-mid']='5320626952996111';page.outer.attrs['data-mid']='5320626952996110';
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Weibo same-ID current post never borrows another post object',async()=>{
  wbFixture();const result=await captureCurrentWork(null,true);
  assert.equal(JSON.parse(result.body).page_info.media_info.stream_url,'https://media.example.com/current.mp4');
  assert.ok(!result.body.includes('ancestor.mp4'));
});
test('Weibo same-ID recommended, inactive, retweeted and sibling player contexts reject',async()=>{
  for(const props of [{isRecommendation:true},{isActive:false},{isPreload:true}]) {
    wbFixture(wbWork(),props);await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  }
  wbFixture({...wbWork(),retweeted_status:wbWork()});await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  const page=wbFixture();const preload=element('video');preload.shown=false;preload.parentElement=page.root;page.root.children.push(preload);
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('ordinary eligibility rejects live and advertisement signals even with finite video time',async()=>{
  for(const setup of [dyFixture,wbFixture]) {
    for(const signal of [{isLive:true},{live_status:'is_live'},{room_id:'owned-live-room'},{isAd:true},{adPlaying:true}]) {
      const page=setup();Object.assign(page.work,signal);
      await assert.rejects(()=>captureCurrentWork(null,false),/E_PAGE_TARGET/);
      await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
    }
    const page=setup();page.video.srcObject={};await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
    const dom=setup();dom.root.attrs['data-is-ad']='true';await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  }
  const {note}=fixture();note.video.isLive=true;await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('new binding reports finite-player eligibility rather than fabricating absent live/ad facts',async()=>{
  dyFixture();const evidence=await captureCurrentWork(null,false);
  assert.equal(evidence.ordinary_vod,true);assert.equal(Object.hasOwn(evidence,'live'),false);assert.equal(Object.hasOwn(evidence,'ad'),false);
  assert.equal(canonicalTarget(location.href,{...evidence,ordinary_vod:undefined}),null);
});
test('legacy Xiaohongshu player reader derives disqualifiers from the actual note',()=>{
  const {note,video}=fixture();const root={...video,querySelectorAll:()=>[video]};
  document.querySelectorAll=()=>[root];document.querySelector=()=>root;
  note.video.media.stream.h264[0].duration=9000;
  note.isLive=true;assert.equal(readPlayer().live,true);
  delete note.isLive;note.video.isAd=true;assert.equal(readPlayer().ad,true);
  assert.equal(canonicalTarget(location.href,readPlayer()),null);
});

test('Weibo card-only binding does not fetch until explicit capture and rechecks the card',async()=>{
  const page=pageFor('weibo');page.root.attrs['data-mid']='5320626952996110';
  const originalFetch=globalThis.fetch;let fetches=0,closed=0;
  globalThis.fetch=async(url,options)=>{
    fetches++;assert.equal(url,'https://weibo.com/ajax/statuses/show?id=R8EBhczqm');
    assert.equal(options.credentials,'same-origin');assert.equal(options.redirect,'error');assert.equal(options.headers,undefined);
    let emitted=false;const bytes=new TextEncoder().encode(JSON.stringify(wbWork()));
    return {ok:true,headers:{get:()=>null},body:{getReader:()=>({read:async()=>emitted ? {done:true} : (emitted=true,{done:false,value:bytes}),cancel:async()=>{closed++;}})}};
  };
  try {
    const bound=await captureCurrentWork(null,false);assert.equal(bound.id,'5320626952996110');assert.equal(fetches,0);
    const result=await captureCurrentWork(null,true);assert.equal(result.work_id,'5320626952996110');assert.equal(fetches,1);assert.equal(closed,1);
    const readerFetch=globalThis.fetch;
    globalThis.fetch=async(...args)=>{const response=await readerFetch(...args);page.root.attrs['data-mid']='5320626952996111';return response;};
    await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  } finally {globalThis.fetch=originalFetch;}
});
test('nearest inactive wrapper rejects before a higher same-ID player object',async()=>{
  const page=dyFixture();page.video.__reactFiber$owned.memoizedProps.isPreload=true;
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  const wb=wbFixture();wb.video.__vueParentComponent={vnode:{el:wb.video},props:{isCurrent:false},parent:wb.nearest};
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});

test('Douyin audio candidates are minimally retained without credentials or unrelated fields',async()=>{
  const page=dyFixture();page.work.video.audioTracks=[{id:'associated',audioCodec:'aac',playAddr:{urlList:['https://media.example.com/voice.m4a'],headers:{Authorization:'MUST_NOT_COPY'}},headers:{Cookie:'MUST_NOT_COPY'}}];
  page.work.video.audioCodec=null;
  const work=JSON.parse((await captureCurrentWork(null,true)).body).aweme_detail;
  assert.deepEqual(work.video.audioTracks[0].playAddr.urlList,['https://media.example.com/voice.m4a']);
  assert.equal(work.video.audioTracks[0].audioCodec,'aac');assert.equal(work.video.audioCodec,null);
  assert.ok(!JSON.stringify(work).includes('MUST_NOT_COPY'));
});
test('Xiaohongshu separate audio stays associated with the captured note and unknown video remains',async()=>{
  const {note}=fixture();note.video.media.stream.future=[{masterUrl:'https://media.example.com/video-only.mp4',audioCodec:'none',videoCodec:null}];
  note.video.media.audioStream={future_audio:[{masterUrl:'https://media.example.com/audio.m4a',audioCodec:'future_audio',headers:{Authorization:'MUST_NOT_COPY'}}]};
  const media=JSON.parse((await captureCurrentWork(null,true)).body).note.noteDetailMap[id].note.video.media;
  assert.equal(media.stream.future[0].audioCodec,'none');assert.equal(media.stream.future[0].videoCodec,null);
  assert.equal(media.audioStream.future_audio[0].audioCodec,'future_audio');assert.ok(!JSON.stringify(media).includes('MUST_NOT_COPY'));
});

test('normalized Douyin player address arrays survive for video and bitrate variants',async()=>{
  const {work}=dyFixture();
  work.video.playAddr=['https://media.example.com/main.mp4','https://media.example.com/backup.mp4'];
  work.video.bitRateList=[{playAddr:['https://media.example.com/variant.mp4'],width:null,height:null,codec_type:null,audioCodec:null,headers:{Authorization:'MUST_NOT_COPY'}}];
  work.video.audioTracks=[{audioCodec:'aac',playAddr:['https://media.example.com/associated.m4a'],headers:{Cookie:'MUST_NOT_COPY'}}];
  const video=JSON.parse((await captureCurrentWork(null,true)).body).aweme_detail.video;
  assert.deepEqual(video.playAddr,work.video.playAddr);
  assert.deepEqual(video.bitRateList[0].playAddr,work.video.bitRateList[0].playAddr);
  assert.equal(video.bitRateList[0].height,null);assert.equal(video.bitRateList[0].codec_type,null);assert.equal(video.bitRateList[0].audioCodec,null);
  assert.deepEqual(video.audioTracks[0].playAddr,work.video.audioTracks[0].playAddr);
  assert.equal(video.audioTracks[0].audioCodec,'aac');assert.ok(!JSON.stringify(video).includes('MUST_NOT_COPY'));
});

test('supported address objects inside arrays retain only known URL values and scalar metadata',async()=>{
  const {work}=dyFixture();
  work.video.downloadAddr=[{url:'https://media.example.com/download.mp4',headers:{Authorization:'MUST_NOT_COPY'},width:null}];
  work.video.cover=[{src:'https://media.example.com/cover.jpg',Cookie:'MUST_NOT_COPY'}];
  const video=JSON.parse((await captureCurrentWork(null,true)).body).aweme_detail.video;
  assert.deepEqual(video.downloadAddr,[{url:'https://media.example.com/download.mp4',width:null}]);
  assert.deepEqual(video.cover,[{src:'https://media.example.com/cover.jpg'}]);
  assert.ok(!JSON.stringify(video).includes('MUST_NOT_COPY'));
});

test('malformed and excessive address arrays reject instead of silently dropping values',async()=>{
  const tooDeep=[[[[[['https://media.example.com/a.mp4']]]]]];
  for(const value of [[null],[42],Array(1),[{headers:{Cookie:'MUST_NOT_COPY'}}],Array(129).fill('https://media.example.com/a.mp4'),['https://media.example.com/'+'x'.repeat(16385)],tooDeep]) {
    const {work}=dyFixture();work.video.playAddr=value;
    await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
  }
  const {work}=dyFixture();work.video.bitRateList=[{playAddr:[false]}];
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Douyin nonempty album aliases reject before projection while empty albums remain single-video',async()=>{
  for(const key of ['imageAlbum','image_album','imagePostInfo','image_post_info']) {
    const empty=dyFixture();empty.work[key]={images:[]};assert.ok(await captureCurrentWork(null,true));
    for(const image of [{},{video:{}}]) {const page=dyFixture();page.work[key]={images:[image]};await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);}
  }
});
test('Douyin every accepted identity alias normalizes only after agreement',async()=>{
  for(const key of ['awemeId','aweme_id','itemId','item_id','id']) {
    const work={video:dyWork().video,[key]:'7000000000000000001'};dyFixture(work);
    assert.equal(JSON.parse((await captureCurrentWork(null,true)).body).aweme_detail.aweme_id,'7000000000000000001');
  }
  dyFixture({...dyWork(),id:'7000000000000000002'});await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Weibo flat playback and 1080p aliases survive while JPEG previews are omitted',async()=>{
  let page=wbFixture();let media=page.work.page_info.media_info;delete media.stream_url;
  media.playback_list=[{url:'https://media.example.com/flat.mp4',label:'1080p',mime:'video/mp4',audio_codecs:null},{url:'https://media.example.com/preview.jpg',label:'scrubber_0',mime:'image/jpeg'}];
  let captured=JSON.parse((await captureCurrentWork(null,true)).body).page_info.media_info;
  assert.equal(captured.playback_list.length,1);assert.equal(captured.playback_list[0].play_info.url,media.playback_list[0].url);assert.equal(captured.playback_list[0].play_info.audio_codecs,null);
  for(const key of ['mp4_1080p_mp4','hevc_mp4_1080p','h265_mp4_1080p']) {page=wbFixture();media=page.work.page_info.media_info;delete media.stream_url;media[key]='https://media.example.com/full.mp4';captured=JSON.parse((await captureCurrentWork(null,true)).body).page_info.media_info;assert.equal(captured[key],media[key]);}
});
test('XHS binding and capture share the note player scope and unknown metadata duration is allowed',async()=>{
  const {video,target}=fixture();const root={...video,contains:el=>el===video,querySelectorAll:()=>[video]};
  const outside={...video};document.querySelectorAll=selector=>selector==='video' ? [video,outside] : [root];document.querySelector=()=>root;
  const pages=new PageTools(apiFor(target));pages.enabled=async()=>true;
  assert.ok(await pages.binding(sender));assert.ok(await captureCurrentWork(null,true));
  const note=window.__INITIAL_STATE__.note.noteDetailMap[id].note;note.video.media.stream.h264[0].duration=3000;
  assert.equal(await pages.binding(sender),null);assert.equal(await captureCurrentWork(null,true),null);
});
test('Weibo stalled response and body abort then allow a fresh explicit submit',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const original=globalThis.fetch;
  try {for(const stalled of ['headers','body']) {
    const page=pageFor('weibo');page.root.attrs['data-mid']='5320626952996110';
    const target=canonicalTarget(location.href,await captureCurrentWork(null,false));
    globalThis.ameowPageTools={binding:target,bindingEpoch:1,explicitCapture:true};
    let signal,cancelled=0;
    globalThis.fetch=async(_url,options)=>{signal=options.signal;if(stalled==='headers')return new Promise(()=>{});let first=true;return {ok:true,headers:{get:()=>null},body:{getReader:()=>({read:async()=>first ? (first=false,{done:false,value:new TextEncoder().encode('{')}) : new Promise(()=>{}),cancel:async()=>{cancelled++;}})}};};
    const api=apiFor(target),pages=new PageTools(api);pages.enabled=async()=>true;
    const origin={...sender,url:location.href};const message={...target,clip:null,request_id:crypto.randomUUID()};
    const attempt=pages.submit(message,origin);await new Promise(setImmediate);t.mock.timers.tick(10000);
    await assert.rejects(attempt,/E_PAGE_TARGET/);assert.equal(signal.aborted,true);assert.equal(globalThis.ameowCaptureGuard,undefined);assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,0);
    if(stalled==='body') assert.ok(cancelled>0);
    globalThis.fetch=async()=>{let done=false;return {ok:true,headers:{get:()=>null},body:{getReader:()=>({read:async()=>done ? {done:true} : (done=true,{done:false,value:new TextEncoder().encode(JSON.stringify(wbWork()))}),cancel:async()=>{}})}};};
    const accepted=await pages.submit({...message,request_id:crypto.randomUUID()},origin);assert.equal(accepted.task_id,'owned:1');assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,1);
  }} finally {globalThis.fetch=original;}
});
test('Weibo navigation aborts pending capture and the next click uses a fresh guard',async()=>{
  const originalFetch=globalThis.fetch,originalNavigation=globalThis.navigation;
  globalThis.navigation=new EventTarget();
  try {
    const page=pageFor('weibo');page.root.attrs['data-mid']='5320626952996110';
    const target=canonicalTarget(location.href,await captureCurrentWork(null,false));
    globalThis.ameowPageTools={binding:target,bindingEpoch:1,explicitCapture:true};
    let signal;globalThis.fetch=async(_url,options)=>{signal=options.signal;return new Promise(()=>{});};
    const api=apiFor(target),pages=new PageTools(api);pages.enabled=async()=>true;const origin={...sender,url:location.href};const message={...target,clip:null,request_id:crypto.randomUUID()};
    const pending=pages.submit(message,origin);await new Promise(setImmediate);ameowPageTools.bindingEpoch++;navigation.dispatchEvent(new Event('navigate'));
    await assert.rejects(pending,/E_PAGE_TARGET/);assert.equal(signal.aborted,true);assert.equal(globalThis.ameowCaptureGuard,undefined);assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,0);
    globalThis.fetch=async()=>{let done=false;return {ok:true,headers:{get:()=>null},body:{getReader:()=>({read:async()=>done ? {done:true} : (done=true,{done:false,value:new TextEncoder().encode(JSON.stringify(wbWork()))}),cancel:async()=>{}})}};};
    await pages.submit({...message,request_id:crypto.randomUUID()},origin);assert.equal(api.calls.filter(row=>row.operation==='submit_current_page').length,1);
  } finally {globalThis.fetch=originalFetch;globalThis.navigation=originalNavigation;}
});

test('Jingxuan scopes the active dialog, ignores an offscreen preload and submits the canonical detail with the original document', async()=>{
  const page=dyFixture(), id=page.work.awemeId;
  const old=element('video');old.getBoundingClientRect=()=>({width:800,height:450,top:-500,bottom:-50});
  page.root.children.push(old);old.parentElement=page.root;
  const behind=element('video');const href='https://www.douyin.com/jingxuan?modal_id='+id;
  globalThis.location=new URL(href);
  document.querySelectorAll=q=>q.includes('dialog')?[page.root]:[page.video,old,behind];
  const evidence=await captureCurrentWork(null,false);
  const target=canonicalTarget(href,evidence);
  assert.equal(target.url,'https://www.douyin.com/video/'+id);
  assert.equal(target.key,canonicalTarget(target.url,evidence).key);
  const wire=await captureCurrentWork({site:'douyin',id},true);
  assert.equal(wire.document_url,href);assert.equal(wire.url,target.url);
  for (const bad of [href+'&modal_id='+id,href+'&modal_id=42',target.url+'?modal_id=42',href.replace(id,'0'),href.split('?')[0]]) {
    globalThis.location=new URL(bad);
    assert.equal(await captureCurrentWork(null,false),null);
    assert.equal(canonicalTarget(bad,evidence),null);
  }
  globalThis.location=new URL(href);page.work.awemeId='333';
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});

test('Jingxuan rejects ambiguous visible siblings, and a preloaded second player does not take ownership',async()=>{
  const p=dyFixture();location.href='https://www.douyin.com/jingxuan?modal_id='+p.work.awemeId;
  const second=element('video');document.querySelectorAll=q=>q==='video'?[p.video,second]:[];
  assert.equal(await captureCurrentWork(null,false),null);
  second.attrs['data-preload']='true';assert.equal((await captureCurrentWork(null,false)).id,p.work.awemeId);
});

test('Jingxuan non-dialog slider must have the active visible slide and matching fiber after a switch',async()=>{
  const p=dyFixture(),old=element('video'),url='https://www.douyin.com/jingxuan?modal_id='+p.work.awemeId;
  location.href=url;
  document.querySelectorAll=q=>q==='video'?[old,p.video]:[];
  p.root.attrs['data-e2e']='feed-active-video';
  assert.equal((await captureCurrentWork()).id,p.work.awemeId);
  const box=p.video.getBoundingClientRect;
  p.video.getBoundingClientRect=()=>({width:1241,height:867,top:915,bottom:1782});
  globalThis.innerHeight=914;
  try {assert.equal(await captureCurrentWork(),null);} finally {delete globalThis.innerHeight;}
  p.video.getBoundingClientRect=box;
  location.href=url.replace(/1$/,'2');await assert.rejects(captureCurrentWork(),/E_PAGE_TARGET/);
  location.href=url;assert.equal((await captureCurrentWork()).id,p.work.awemeId);
  old.attrs['data-e2e']='feed-active-video';assert.equal(await captureCurrentWork(),null);
});

test('exact delivery is confirmed only by real matching short edge, independent of orientation',()=>{
  const file={path:'v.mp4',bytes:8,sha256:'a'.repeat(64)};
  const task={phase:'Success',resources_released:true,accepted:{},files:[file]};
  assert.equal(mediaDelivery(task,1080),'unverified');
  Object.assign(file,{width:1080,height:1920});assert.equal(mediaDelivery(task,1080),'saved');
  assert.equal(mediaDelivery(task,1920),'unverified');
});

test('separate Douyin DASH rows and their primary aliases never become whole clips; retain audio obligation and muxed backup',async()=>{
  const work=dyWork();const split='https://media.example.com/split';const muxed='https://media.example.com/whole';
  work.video={playAddr:[{src:split}],bitRateAudioList:[{private:'not forwarded'}],bitRateList:[
    {width:2880,height:2160,format:'dash',audioFileId:'not forwarded',playAddr:[{src:split}]},
    {width:2880,height:2160,format:'mp4',playAddr:[{src:muxed}]},
  ]};dyFixture(work);const wire=await captureCurrentWork(null,true);const v=JSON.parse(wire.body).aweme_detail.video;
  assert.equal(v.hasAudio,true);assert.equal(v.bitRateList.length,1);assert.ok(wire.body.includes(muxed));assert.ok(!wire.body.includes(split));assert.ok(!wire.body.includes('not forwarded'));
});

const layerUrl='https://weibo.com/newlogin?tabtype=weibo&gid=102803&openLoginLayer=0&url=https%3A%2F%2Fweibo.com%2F&layerid=5381083499861662';
test('Weibo layer uses only a unique decimal mid and foreground post, preserving document URL',async()=>{
  const mid='5381083499861662',work=wbWork(mid);delete work.mblogid;
  const {root,body}=wbFixture(work);
  root.attrs.role='dialog';root.attrs['data-mid']=mid;
  body.children.push(element('video'));
  globalThis.location=new URL(layerUrl);
  const evidence=await captureCurrentWork(null,false),target=canonicalTarget(location.href,evidence);
  assert.equal(target.url,'https://weibo.com/detail/'+mid);
  const capture=await captureCurrentWork({site:'weibo',id:mid},true);
  assert.equal(capture.document_url,layerUrl);assert.equal(capture.url,target.url);
  for(const value of ['',mid.slice(1),'0'+mid.slice(1),mid+'0','R8EBhczqm',mid+'&layerid='+mid]) {
    location.href=layerUrl.replace(mid,value);
    assert.equal(await captureCurrentWork(null,false),null);
    assert.equal(canonicalTarget(location.href,evidence),null);
  }
  location.href=layerUrl;root.attrs['data-mid']='5320626952996110';
  await assert.rejects(()=>captureCurrentWork(null,true),/E_PAGE_TARGET/);
});
test('Weibo layer article header matches by post identity without a fabricated author',async()=>{
  wbArticleFixture();globalThis.location=new URL(layerUrl.replace('5381083499861662','5320626952996110'));
  assert.equal((await captureCurrentWork(null,false)).id,'5320626952996110');
});
test('bare Explore follows the active note across switches and rejects stale capture or closed note',async()=>{
  const {video,note}=fixture(),state=window.__INITIAL_STATE__.note;
  globalThis.location=new URL('https://www.xiaohongshu.com/explore');
  Object.assign(video,element('video'));
  const root=element('div',[video],{role:'dialog'});
  let owner=id;
  video.closest=selector=>selector==='[data-note-id]' ? {getAttribute:()=>owner} : selector.includes('#noteContainer') ? root : null;
  document.querySelectorAll=()=>[root,element('div',[element('video')])];
  const next='68614ad6000000000b01f1a5';state.noteDetailMap[next]={note:{...note,noteId:next}};
  for(const active of [id,next,id]) {
    state.currentNoteId={value:active};
    if(owner!==active) assert.equal(await captureCurrentWork(null,false),null);
    owner=active;
    const target=canonicalTarget(location.href,await captureCurrentWork(null,false));
    const capture=await captureCurrentWork({site:'xiaohongshu',id:active},true);
    assert.equal(capture.url,location.href+'/'+active);assert.equal(capture.url,target.url);assert.equal(capture.document_url,location.href);
    await assert.rejects(()=>captureCurrentWork({site:'xiaohongshu',id:active===id?next:id},true),/E_PAGE_TARGET/);
  }
  root.shown=false;document.querySelectorAll=()=>[root];assert.equal(await captureCurrentWork(null,false),null);
  root.shown=true;assert.equal((await captureCurrentWork(null,false)).id,id);
  owner=null;
  video.__vueParentComponent={props:{noteId:id},appContext:{config:{globalProperties:{$pinia:{state:{value:{note:state}}}}}}};
  window.__INITIAL_STATE__={};assert.equal((await captureCurrentWork(null,false)).id,id);
  video.__vueParentComponent.props.noteId=next;assert.equal(await captureCurrentWork(null,false),null);
  video.__vueParentComponent.props={};video.currentSrc=note.video.media.stream.h264[0].masterUrl;
  assert.equal((await captureCurrentWork(null,false)).id,id);
  video.currentSrc+='-old';assert.equal(await captureCurrentWork(null,false),null);
  video.currentSrc='blob:unknown';note.video.media.stream.h264[0].duration=video.duration*1000;
  assert.equal(await captureCurrentWork(null,false),null);
  video.__vueParentComponent.props={video:note.video};
  assert.equal((await captureCurrentWork(null,false)).id,id);
});

test('Weibo detail refuses a conflicting layer identity',async()=>{
  wbFixture();const evidence=await captureCurrentWork(null,false);
  location.search='?layerid=5381083499861662';
  assert.equal(await captureCurrentWork(null,false),null);
  assert.equal(canonicalTarget(location.href,evidence),null);
});

test('Weibo detail and feed deduplicate title and time, reject mixed identities and stale clicks',async()=>{
  const page=wbArticleFixture(),post=location.href,mid='5320626952996110';
  const twin=element('a',[],{href:post});twin.parentElement=page.header;page.header.children.push(twin);
  assert.equal((await captureCurrentWork()).id,mid);
  location.href='https://weibo.com/';
  const original=globalThis.fetch;let calls=0;
  globalThis.fetch=async url=>{calls++;assert.equal(url,'https://weibo.com/ajax/statuses/show?id='+mid);return wbResponse();};
  try {
    const target=canonicalTarget(location.href,await captureCurrentWork());
    assert.equal(target.url,'https://weibo.com/detail/'+mid);
    assert.equal(canonicalTarget(location.href,{...await captureCurrentWork(),articleId:undefined}),null);
    assert.equal(calls,0);
    const capture=await captureCurrentWork({site:'weibo',id:mid},true);
    assert.equal(capture.document_url,location.href);assert.equal(capture.url,target.url);
    const upstream=await captureCurrentWork({site:'weibo',id:mid,official:true},true);
    assert.equal(upstream.url,post);assert.equal(upstream.document_url,location.href);
    twin.attrs.href='https://weibo.com/detail/'+mid;
    assert.equal((await captureCurrentWork()).id,mid);
    twin.attrs.href=post.slice(0,-1)+'n';assert.equal(await captureCurrentWork(),null);
    page.link.attrs.href=twin.attrs.href;
    assert.notEqual((await captureCurrentWork()).id,mid);
    await assert.rejects(captureCurrentWork({site:'weibo',id:mid},true),/E_PAGE_TARGET/);
    page.link.attrs.href=twin.attrs.href=post;
    assert.equal((await captureCurrentWork()).id,mid);
    globalThis.fetch=async()=>{twin.attrs.href=post.slice(0,-1)+'n';return wbResponse();};
    await assert.rejects(captureCurrentWork({site:'weibo',id:mid},true),/E_PAGE_TARGET/);
  } finally {globalThis.fetch=original;}
});

test('Weibo sibling viewer follows layer, close, reopen and rejects wrong or multiple sidebars',async()=>{
  const {root,article,header,outer}=wbArticleFixture(),mid='5320626952996110';
  const viewer=element('.viewerVideoContainer',[root]);
  const wrap=element('div',[element('div',[element('div',[viewer])]),article]);
  article.children=[header];outer.children=[wrap];wrap.parentElement=outer;
  const url='https://weibo.com/?layerid='+mid;
  location.href=url;
  assert.equal((await captureCurrentWork()).id,mid);
  location.search='';assert.equal(await captureCurrentWork(),null);
  location.href=url+'1';assert.equal(await captureCurrentWork(),null);
  location.href=url.replace(/0$/,'1');assert.equal(await captureCurrentWork(),null);
  location.href=url;assert.equal((await captureCurrentWork()).id,mid);
  wrap.children.push(element('article'));assert.equal(await captureCurrentWork(),null);
  wrap.children.pop();article.children.push(root);root.parentElement=article;viewer.children=[];
  assert.equal(await captureCurrentWork(),null);
  location.search='';assert.equal((await captureCurrentWork()).id,mid);
});

test('XHS pip MediaStream binds only with matching note mask, Pinia and timed VOD rendition',async()=>{
  const {video,note,target}=fixture();let owner=id;
  const stream={active:true,getVideoTracks:()=>[{}]};
  Object.assign(video,{readyState:4,currentSrc:'',srcObject:stream,duration:Infinity,videoWidth:1280,videoHeight:720});
  video.closest=s=>s==='.note-detail-mask[note-id]' ? {getAttribute:()=>owner} : s.includes('#noteContainer') || s==='.xhs-pip-player-el' ? {} : null;
  const row=note.video.media.stream.h264[0];row.duration=9000;
  const state=window.__INITIAL_STATE__.note,root=document.querySelector();
  window.__INITIAL_STATE__={};document.querySelector=s=>s==='#app'?{__vue_app__:{config:{globalProperties:{$pinia:{state:{value:{note:state}}}}}}}:root;
  assert.deepEqual(canonicalTarget(location.href,await captureCurrentWork()),target);
  assert.equal((await captureCurrentWork({site:'xiaohongshu',id},true)).work_id,id);
  owner='other';assert.equal(await captureCurrentWork(),null);owner=id;
  row.width=720;assert.equal(await captureCurrentWork(),null);row.width=1280;
  row.duration=0;assert.equal(await captureCurrentWork(),null);row.duration=9000;
  stream.active=false;assert.equal(await captureCurrentWork(),null);stream.active=true;
  note.type='normal';assert.equal(await captureCurrentWork(),null);note.type='video';
  note.isLive=true;await assert.rejects(captureCurrentWork(),/E_PAGE_TARGET/);
  delete note.isLive;note.isAd=true;await assert.rejects(captureCurrentWork(),/E_PAGE_TARGET/);
});


test('Weibo TV binds its player to a verified post permalink, never the video object number',async()=>{
  const {root,body}=pageFor('weibo');
  const oid='1034:5096953566920759', mid='5097008983969035', author='2022252207';
  const page='https://weibo.com/tv/show/'+oid;
  location.href=page+'?from=tracking';
  const links=[mid,'OEHE6gEwH'].map(id=>element('a',[],{href:'/'+author+'/'+id}));
  const owner=element('div',[root,...links]);body.children=[owner];owner.parentElement=body;
  const data={curWeiboData:{idstr:mid},composerData:{mid,id:mid}};
  owner.__vue__={$props:{oid},$data:data};
  const evidence=await captureCurrentWork(null,false);
  const target=canonicalTarget(location.href,evidence);
  assert.equal(target.url,'https://weibo.com/'+author+'/'+mid);
  assert.equal(canonicalTarget(page+'?layerid='+mid,evidence),null);
  assert.equal(await captureCurrentWork({site:'weibo',id:mid},true),null);
  location.href=page.replace('0759','0760');
  assert.equal(await captureCurrentWork(null,false),null);
  location.href=page;
  data.composerData.mid='5097008983969036';
  assert.equal(await captureCurrentWork(null,false),null);
  data.composerData.mid=mid;
  links[1].attrs.href='/2022252207/5097008983969036';
  assert.equal(await captureCurrentWork(null,false),null);
  owner.children=[root];
  assert.equal(await captureCurrentWork(null,false),null);
});


test('Douyin list modals and details select only the foreground player and preserve the real document',async()=>{
  const p=dyFixture(),id=p.work.awemeId,canonical='https://www.douyin.com/video/'+id;
  p.video.readyState=4;
  const behind=element('video'),tiny=element('video'),preload=element('video',[],{'data-preload':'true'});
  tiny.getBoundingClientRect=()=>({width:10,height:10});
  const frame=element('div',[p.root,element('div',[tiny]),preload]);
  document.querySelectorAll=q=>q==='video'?[behind,p.video,tiny,preload]:[frame];
  for (const path of ['/','/jingxuan','/user/self?showTab=favorite','/user/self?showTab=like','/user/owner','/search/%E7%8C%AB','/video/'+id]) {
    location.href='https://www.douyin.com'+path+(path.includes('?')?'&':'?')+'modal_id='+id;
    assert.equal(mediaForPage()?.video,p.video);
    const evidence=await captureCurrentWork();
    assert.equal(canonicalTarget(location.href,evidence)?.url,canonical);
    const wire=await captureCurrentWork({site:'douyin',id},true);
    assert.equal(wire.url,canonical);assert.equal(wire.document_url,location.href);
    location.href+='#controls';
    const fragment=await captureCurrentWork({site:'douyin',id},true);
    assert.equal(fragment.document_url,wire.document_url);
  }
  const evidence=await captureCurrentWork();
  for (const path of ['/user/self','/user/?modal_id='+id,'/search?modal_id='+id,'/search/word?modal_id=18446744073709551616','/live?modal_id='+id,'/user/self?modal_id=0','/user/self?modal_id='+id+'&modal_id='+id,'/video/9?modal_id='+id]) {
    location.href='https://www.douyin.com'+path;
    assert.equal(mediaForPage(),null);assert.equal(await captureCurrentWork(),null);
    assert.equal(canonicalTarget(location.href,evidence),null);
  }
});

test('paused Douyin feeds bind the nearest work without inventing a modal or using a tiny helper',async()=>{
  const p=dyFixture(),id=p.work.awemeId;
  Object.assign(p.video,{paused:true,readyState:4});
  p.root.attrs['data-e2e']='feed-active-video';
  const tiny=element('video');tiny.getBoundingClientRect=()=>({width:10,height:10});
  element('div',[tiny]).getBoundingClientRect=()=>({width:1120,height:56});
  const extra=element('video',[],{'data-preload':'true'});
  document.querySelectorAll=q=>q==='video'?[extra,tiny,p.video]:[];
  for(const path of ['/follow','/','/jingxuan','/another-channel?tab=1','/follow?modal_id='+id]) {
    location.href='https://www.douyin.com'+path;
    assert.equal(mediaForPage()?.video,p.video);
    const evidence=await captureCurrentWork();
    const target=canonicalTarget(location.href,evidence);
    assert.equal(target.url,'https://www.douyin.com/video/'+id);
    const wire=await captureCurrentWork({site:'douyin',id},true);
    assert.equal(wire.document_url,location.href);
    assert.equal(wire.url,target.url);
    assert.equal(JSON.parse(wire.body).aweme_detail.aweme_id,id);
  }
  location.href='https://www.douyin.com/follow';
  const probe=()=>captureCurrentWork({probe:true},false,true);
  const confirm=(id,token=probe())=>captureCurrentWork({href:location.href,id,token},false,true);
  assert.equal(confirm(id),true);
  const stale=probe();p.video.currentSrc='blob:other';assert.equal(confirm('22',stale),false);
  assert.equal(confirm(id),false);
  p.nearest.memoizedProps.awemeInfo=dyWork('22');assert.equal(confirm('22'),true);
  assert.equal(confirm('33'),false);
  p.video.currentSrc='blob:third';assert.equal(confirm('33'),true);
  p.root.attrs['data-aweme-id']='111';await assert.rejects(captureCurrentWork(),/E_PAGE_TARGET/);
  delete p.root.attrs['data-aweme-id'];
  extra.attrs={'data-e2e':'feed-active-video'};assert.equal(mediaForPage(),null);
});

test('a marked corner preview cannot claim a channel or outrank its primary video',async()=>{
  const p=dyFixture(dyWork(123));location.href='https://www.douyin.com/follow';
  const card=element('video',[],{'data-e2e':'feed-active-video'});
  Object.assign(card,{currentSrc:'blob:card',readyState:4,duration:9,getBoundingClientRect:()=>({width:160,height:90,top:0,left:0,right:160,bottom:90})});
  document.querySelectorAll=q=>q==='video'?[card]:[];
  assert.equal(mediaForPage(),null);
  p.video.readyState=4;
  p.video.getBoundingClientRect=()=>({width:802,height:463,top:30,left:140,right:942,bottom:493});
  document.querySelectorAll=q=>q==='video'?[card,p.video]:[];
  globalThis.innerWidth=1000;globalThis.innerHeight=640;
  try {
    assert.equal(mediaForPage().video,p.video);
    const wire=await captureCurrentWork(null,true);
    assert.equal(JSON.parse(wire.body).aweme_detail.awemeId,'123');
  } finally {delete globalThis.innerWidth;delete globalThis.innerHeight;}
});

test('Douyin feeds reject missing VOD evidence, unsafe IDs, conflicts and unrelated cards',async()=>{
  const p=dyFixture();location.href='https://www.douyin.com/follow';
  p.video.readyState=4;
  assert.equal(mediaForPage(),null);
  p.root.attrs['data-e2e']='feed-active-video';
  for(const patch of [{isAd:true},{isLive:true},{images:[{}]},{awemeId:7000000000000000001},{awemeId:'0001'},{awemeId:'18446744073709551616'},{itemId:'2'}]) {
    p.nearest.memoizedProps.awemeInfo={...p.work,...patch};await assert.rejects(captureCurrentWork(),/E_PAGE_TARGET/);
  }
  for(const video of [{},{duration:9000},{...p.work.video,duration:4000}]) {
    p.nearest.memoizedProps.awemeInfo={...p.work,video};assert.equal(await captureCurrentWork(),null);
  }
  for(const suffix of ['?modal_id=0','?modal_id=','?modal_id=1&modal_id=1','?modal_id=18446744073709551616']) {
    location.href='https://www.douyin.com/follow'+suffix;assert.equal(mediaForPage(),null);
  }
});

test('Douyin transitions reject stale ownership even with matching ancestor and equal durations',async()=>{
  const p=dyFixture(),first=p.work.awemeId;
  p.video.readyState=4;p.root.attrs['data-e2e']='feed-active-video';
  const old=element('video');document.querySelectorAll=q=>q==='video'?[p.video,old]:[];
  for(const id of [first,'7000000000000000002','7000000000000000003',first]) {
    location.href='https://www.douyin.com/user/self?showTab=favorite&modal_id='+id;
    p.ancestor.memoizedProps.awemeInfo=dyWork(id);
    p.root.attrs['data-aweme-id']='111';
    assert.equal(mediaForPage(),null);assert.equal(await captureCurrentWork(),null);
    p.root.attrs['data-aweme-id']=id;
    p.nearest.memoizedProps.awemeInfo=dyWork('111');
    await assert.rejects(captureCurrentWork(),/E_PAGE_TARGET/);
    p.nearest.memoizedProps.awemeInfo=dyWork(id);
    p.video.currentSrc='blob:'+id;
    assert.equal(mediaForPage()?.video,p.video);
    assert.equal((await captureCurrentWork()).id,id);
    await assert.rejects(captureCurrentWork({site:'douyin',id:'111'},true),/E_PAGE_TARGET/);
  }
  p.root.attrs['data-recommended']='true';
  assert.equal(mediaForPage(),null);assert.equal(await captureCurrentWork(),null);
});
