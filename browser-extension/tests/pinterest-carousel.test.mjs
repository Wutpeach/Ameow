import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {PageTools} from '../src/page-background.mjs';
import {matchPinterestItem,pinterestTarget,PinterestPlayers} from '../src/pinterest-player.mjs';

const pin='9007199254740993123', url='https://www.pinterest.com/pin/'+pin+'/';
const source='https://media.invalid/image.mp4?part=', hash=s=>createHash('sha256').update(s).digest('hex');
const items=[3,1,2].map(i=>({item:i+':'+(10+i),sha256:[hash(source+i)],quality_options:{levels:[{short_edge:i*100}]}}));
const snapshot={pin,items};
const sender={url,documentId:'one',frameId:0,tab:{active:true,id:7}};
const evidence=(generation=1)=>({id:pin,count:1,bound:true,duration:5,item:'1:11',generation,page_url:url});
const target=pinterestTarget(new URL(url),evidence());
const message={...target,request_id:crypto.randomUUID(),clip:null};

test('match the full source within one parent, independent of order, with item-specific levels',async()=>{
  for (const i of [1,2,3,1]) {
    const match=await matchPinterestItem(snapshot,pin,source+i);
    assert.equal(match.item,i+':'+(10+i));
    assert.equal(match.quality_options.levels[0].short_edge,i*100);
  }
  for (const value of [source,source+'1&extra=1',source+'01']) assert.equal(await matchPinterestItem(snapshot,pin,value),null);
  for (const invalid of [{pin:1,items},{pin:'2',items},{pin,items:[...items,items[1]]},
    {pin,items:[...items,{...items[1],item:'4:14'}]},{pin,items:[{...items[1],sha256:[hash(source+'1'),hash(source+'1')]}]},{pin,items:[{...items[1],item:'1'}]}]) {
    assert.equal(await matchPinterestItem(invalid,pin,source+'1'),null);
  }
  for (const change of [{generation:0},{item:1},{item:'1:02'},{item:'1:'+ '2'.repeat(33)},{item:''}]) {
    assert.equal(pinterestTarget(new URL(url),{...evidence(),...change}),null);
  }
});

test('a delayed A result cannot populate the new A after recycling the player',async()=>{
  const players=new PinterestPlayers();
  let finish;
  const tools={pinCandidates:()=>new Promise(resolve=>{finish=resolve})};
  const a={id:pin,source:source+'1'};
  const read=players.identify(tools,players.slide=a);
  players.reset(); players.slide={...a,source:source+'2'};
  players.reset(); players.slide={...a};
  finish(snapshot);
  assert.equal(await read,null);
  assert.equal(players.cache,null);
});

function fixture() {
  const state={generation:1,operations:[],caps:['pinterest_carousel_v1','page_submit_v1','exact_quality_v1','quality_submit_v1']};
  state.pages=new PageTools({permissions:{contains:async()=>true},storage:{local:{get:async()=>({})}},
    scripting:{executeScript:async({args:[mode]})=>{
      const result=evidence(state.generation);
      if (mode==='probe') { delete result.item; delete result.generation; }
      if (mode==='verify') result.quality_options=items[1].quality_options;
      return [{documentId:sender.documentId,result}];
    }},runtime:{sendNativeMessage:async(_,{request_id,operation})=>{
      state.operations.push(operation);
      if (operation.operation==='ping') state.onPing?.();
      return {ok:true,request_id,version:1,bridge:{capabilities:state.caps},pinterest_candidates:snapshot,accepted:{task_id:'accepted'}};
    }}});
  return state;
}

test('only parent goes to candidate discovery, only the current item to submit',async()=>{
  const {pages,operations}=fixture();
  assert.deepEqual(await pages.pinCandidates(sender,pin),snapshot);
  assert.deepEqual(operations,[{operation:'ping'},{operation:'pinterest_candidates',url}]);
  const options=await pages.options(sender,message);
  assert.deepEqual(options.levels,[{short_edge:100}]);
  assert.equal(options.audio,undefined);
  for (const choice of [{},{quality:'Balanced'},{exact_short_edge:100}]) {
    await pages.deliver({...message,...choice},sender);
    assert.deepEqual(operations.at(-1),{operation:'submit_pinterest',item:'1:11',url,...choice});
  }
});

test('no parent fallback for an old host, wrong generation, clip, artifacts or conflicting choices',async()=>{
  const f=fixture(), {pages,operations}=f;
  for (const choice of [{clip:{start_ms:0,end_ms:100}},{quality:'Saver',exact_short_edge:100},{exact_short_edge:0},{exact_short_edge:200}])
    await assert.rejects(pages.deliver({...message,...choice},sender));
  await assert.rejects(pages.subtitles(message,sender));
  for (const kind of ['audio','cover']) await assert.rejects(pages.deliverArtifact(message,sender,kind));
  f.onPing=()=>{f.generation+=2};
  await assert.rejects(pages.deliver(message,sender),/E_PAGE_TARGET/);
  await assert.rejects(pages.options(sender,message),/E_PAGE_TARGET/);
  f.generation=1; f.onPing=null; f.caps.shift();
  await assert.rejects(pages.pinCandidates(sender,pin),/E_PAGE_UNSUPPORTED/);
  await assert.rejects(pages.deliver(message,sender),/E_PAGE_UNSUPPORTED/);
  assert(operations.every(o=>o.operation==='ping'));
});

// Model only the primary grid, with no media IDs attached to either player.
test('outer grid permits a single closeup, then binds only the exposed active MP4',async()=>{
  const players = new PinterestPlayers();
  const body={}, grid={contains:n=>n===body || n===video,matches:s=>s==='[data-grid-item]',getAttribute:()=>null};
  const closest=s=>s==='[data-grid-item]' ? grid : s.includes('closeup-body') || s.includes('closeup-media-container') ? body : null;
  const image={id:'closeup-image-container-'+pin,closest,contains:()=>true,matches:()=>true,querySelector:()=>null};
  const video={closest,addEventListener(){},isConnected:true,checkVisibility:()=>true,parentElement:grid,getAttribute:k=>k==='src'?src:null,
    currentSrc:source+'1',videoWidth:160,videoHeight:90,duration:5,readyState:4,
    getBoundingClientRect:()=>({x:0,y:0,width:160,height:90,left:0,top:0,right:160,bottom:90}),matches:()=>true};
  const mark={querySelectorAll:()=>[video]}, track={closest,contains:n=>n===mark,querySelectorAll:()=>[mark]};
  let src=video.currentSrc, carousel=false, invalidate, mounted;
  const videos=[video];
  grid.querySelector=()=>carousel?track:null;
  grid.querySelectorAll=s=>s.includes('closeup-image-container-')?[image]:s.includes('scroller')&&carousel?[track]:[];
  image.hasAttribute=()=>false;
  image.querySelectorAll=s=>s.includes('scroller')?[track]:videos;
  Object.assign(globalThis,{location:new URL(url),innerWidth:800,innerHeight:600,
    document:{querySelectorAll:s=>s==='video'?videos:[],elementsFromPoint:()=>videos},
    MutationObserver:class {constructor(fn){invalidate=fn} observe(){} disconnect(){}}});
  const tools={pinCandidates:async()=>snapshot,onSitePlayer:()=>mounted?.()};
  const select=()=>players.select(tools);
  assert.equal(select().target.key,'pinterest:'+pin);
  carousel=true;
  const bind=async()=>{
    const done=new Promise(resolve=>{mounted=resolve});
    assert.equal(select(),null);
    await done;
    return select().target;
  };
  try {
    const a=await bind();
    assert.equal(a.item,'1:11');
    assert.equal(players.select(tools,{popup:true}),null);
    const change=()=>invalidate([{type:'attributes',attributeName:'src',target:video}]);
    change();src=source+'2';
    assert.equal(select(),null);
    video.currentSrc=src;
    assert.equal((await bind()).item,'2:12');
    change();src=video.currentSrc=source+'1';
    assert.notEqual((await bind()).key,a.key);
    videos.push({...video,currentSrc:source+'3',getAttribute:()=>source+'3'});
    assert.equal(select(),null);
    videos.pop();
    let reads=0,lookup;
    const resolveSlide=players.resolveSlide.bind(players);
    players.resolveSlide=(...args)=>lookup=resolveSlide(...args);
    players.cache=null;
    tools.pinCandidates=async()=>{if (++reads===1) throw Error('E_BUSY');return snapshot};
    assert.equal(select(),null);
    await lookup;
    for(let n=0;n<5;n++) assert.equal(select(),null);
    assert.equal(reads,1);
    const recovered=new Promise(resolve=>{mounted=resolve});
    players.slide.retryAt=performance.now()-1;
    assert.equal(select(),null);
    await recovered;
    assert.equal(select().target.item,'1:11');
    assert.equal(reads,2);
    change();players.cache=null;reads=0;
    tools.pinCandidates=async()=>{reads++;return {pin,items:[]}};
    assert.equal(select(),null);
    await lookup;
    players.slide.retryAt=performance.now()-1;
    assert.equal(select(),null);
    await lookup;
    for(let n=0;n<5;n++) assert.equal(select(),null);
    assert.equal(reads,2);
    assert.equal(players.slide.retryAt,undefined);
    carousel=false;
    assert.equal(select(),null);
  } finally {clearTimeout(players.expiry)}
});
