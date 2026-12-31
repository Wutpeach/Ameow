import test from 'node:test';
import assert from 'node:assert/strict';
import {canonicalTarget,PAGE_ORIGINS,pageHost} from '../src/page-core.mjs';
import {sitePlayers} from '../src/player.mjs';
import {currentWork} from '../src/current-page.mjs';

const origin = 'https://www.pinterest.com';
const id = '664281013778109217';
const url = origin+'/pin/'+id+'/';
const target = {key:'pinterest:'+id,url,duration:9};
const evidence = {id,bound:true,count:1,duration:9};

function setup(href = url) {
  const videos = [], dialogs = [];
  Object.assign(globalThis,{location:new URL(href),innerWidth:960,innerHeight:720,
    document:{hidden:false,querySelectorAll:s=>s==='video'?videos:dialogs}});
  const players = sitePlayers(location.hostname);
  function add(pin = id, detail = false) {
    const links = [{getAttribute:()=>'/pin/'+pin+'/?tracking=discard',closest:s=>video.closest(s)}];
    const root = {getAttribute:()=>null,querySelector:()=>null,
      querySelectorAll:s=>s.startsWith('video')?[video]:s.startsWith('a[')?links:[]};
    const video = {parentElement:{matches:()=>false,parentElement:root,getAttribute:()=>null},
      currentSrc:'blob:local-'+pin,srcObject:null,videoWidth:640,videoHeight:360,readyState:4,duration:9,
      paused:true,isConnected:true,checkVisibility:()=>true,getAttribute:()=>null,
      getBoundingClientRect:()=>({top:0,left:0,right:320,bottom:180}),
      closest:s=>(!detail && s.includes('pinWrapper')) || (detail && s.includes('pin-closeup')) ? root : null};
    videos.push(video);
    return {video,root,links};
  }
  return {videos,dialogs,add,select:(tools={})=>players.select(tools),popup:()=>players.select({},{popup:true})};
}

test('Pin targets keep only the public numeric permalink and bypass current-page capture',()=>{
  assert.equal(PAGE_ORIGINS[pageHost(url)],origin+'/*');
  for (const page of [url+'?tracking=discard',origin+'/',origin+'/search/pins/?q=discard'])
    assert.deepEqual(canonicalTarget(page,evidence),target);
  for (const page of [origin+'/pin/55/',origin+'/login/',origin+'/pin/0/',url+'#x',url.replace('.com','.com.evil'),url.replace('.com','.com:4433')])
    assert.equal(canonicalTarget(page,evidence),null);
  for (const change of [{id:42},{id:'00'},{count:2},{ad:true},{live:true},{bound:false},{duration:Infinity}])
    assert.equal(canonicalTarget(url,{...evidence,...change}),null);
  assert.equal(currentWork(target),null);
});

test('image details ignore recommendations and SPA changes require a new matching source',()=>{
  const {select,add} = setup();
  assert.equal(select(),null);
  add('11');
  assert.equal(select(),null);
  const {video,links} = add(id,true);
  assert.deepEqual(select().target,target);
  location.href = origin+'/pin/22/';
  assert.equal(select(),null);
  links[0].getAttribute = ()=>'/pin/22/';
  assert.equal(select(),null);
  video.currentSrc = 'blob:replacement';
  assert.equal(select().target.key,'pinterest:22');
});

test('source-first navigation cannot submit the previous Pin or poison the new binding',()=>{
  for (const href of [url, origin+'/']) {
    const {select:page,popup,add} = setup(href);
    const select=href===url ? page : popup;
    const {video,links} = add(id,true);
    assert.deepEqual(select().target,target);
    video.currentSrc = 'blob:replacement';
    assert.equal(select(),null);
    assert.equal(select(),null);
    if (href === url) location.href = origin+'/pin/22/';
    links[0].getAttribute = ()=>'/pin/22/';
    assert.equal(select().target.key,'pinterest:22');
  }
});

test('capsules require a closeup, but a unique feed player remains available to Popup',()=>{
  for(const href of [origin+'/',origin+'/search/pins/?q=art',url]) {
    const {select,popup,add} = setup(href);
    const {video}=add();
    video.paused=false;
    video.parentElement.matches=()=>true;
    assert.equal(select(),null);
    if(href!==url)assert.deepEqual(popup().target,target);
  }
});

test('a linkless detail uses the route, never a conflicting ID or a second primary',()=>{
  const {select,add}=setup();
  const {video,links,root}=add(id,true);
  links.length=0;
  assert.deepEqual(select().target,target);
  root.getAttribute=()=> '22';
  assert.equal(select(),null);
  root.getAttribute=()=>null;
  const other=add('22',true);
  assert.equal(select({video,boundSource:video.currentSrc,qualityMenu:{hidden:false}}),null);
  other.video.checkVisibility=()=>false;
  assert.deepEqual(select().target,target);
});

test('feed Popup rejects ambiguous, hidden, mixed, promoted and unowned players',()=>{
  const {popup:select,add,dialogs} = setup(origin+'/');
  const {video,links,root} = add();
  const other = add('22');
  assert.equal(select(),null);
  video.paused = other.video.paused = false;
  assert.equal(select(),null);
  other.video.paused = true;
  assert.deepEqual(select().target,target);
  other.video.parentElement.matches = ()=>true;
  assert.equal(select().target.key,'pinterest:22');
  other.video.checkVisibility = ()=>false;
  assert.deepEqual(select().target,target);
  for (const change of [{duration:Infinity},{videoWidth:0},{currentSrc:''},{srcObject:{}},{readyState:0}]) {
    const previous = {...video};
    Object.assign(video,change);
    assert.equal(select(),null);
    Object.assign(video,previous);
  }
  dialogs.push({...video,querySelectorAll:()=>[]});
  assert.equal(select(),null);
  dialogs.pop();
  root.querySelector = ()=>({});
  assert.equal(select(),null);
  root.querySelector = ()=>null;
  for (const link of ['/pin/22/',origin+'.evil/pin/22/','https://user@www.pinterest.com/pin/22/']) {
    links.push({getAttribute:()=>link});
    assert.equal(select(),null);
    links.pop();
  }
  links.length = 0;
  assert.equal(select(),null);
  root.getAttribute = ()=>id;
  assert.deepEqual(select().target,target);
  root.querySelectorAll = ()=>[video,other.video];
  assert.equal(select(),null);
});

test('popup revalidates the same player and never exposes a source or tracking parameters',async()=>{
  const {add} = setup(origin+'/search/pins/?q=discard');
  const {video,links} = add();
  await import('../src/popup-probe.mjs');
  const read = globalThis.ameowPopupMedia;
  const initial = read();
  assert.deepEqual(initial.evidence,{...evidence,page_url:origin+'/search/pins/'});
  assert.doesNotMatch(JSON.stringify(initial),/blob:|discard/);
  links[0].getAttribute = ()=>'/pin/22/';
  assert.equal(read(),null);
  video.currentSrc = 'blob:changed';
  assert.equal(read(),null);
});
