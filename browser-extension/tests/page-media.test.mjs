import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import {captureCurrentWork} from '../src/current-page.mjs';

const source = await readFile(new URL('../src/player.mjs', import.meta.url), 'utf8');
const begin = source.indexOf('function mediaForPage(');
const end = source.length;
assert(begin >= 0 && end > begin);
const mediaSource = captureCurrentWork.toString()+'\n'+source.slice(begin, end);

function player(width = 802, height = 463.125, visible = true) {
  const video = { isConnected:true,currentSrc:'blob:current',readyState: 4, duration: 22.890998,
    getBoundingClientRect: () => ({width,height}), checkVisibility: () => visible };
  const root = { getBoundingClientRect: () => ({width:1120,height:56}),
    checkVisibility: () => true, querySelectorAll: () => [video] };
  video.parentElement = root;
  return {video,root};
}
function select(videos, host = 'www.douyin.com', boundVideo) {
  const read = vm.runInNewContext(mediaSource + '; mediaForPage;', {
    URL, location: new URL('https://'+host+'/video/123'), document: {querySelectorAll: q => q==='video' ? videos : []},
  });
  return read(boundVideo);
}

test('current-site capsule chooses the video, not a wide parent of a tiny auxiliary video', () => {
  for (const host of ['www.douyin.com','weibo.com','www.weibo.com']) {
    const auxiliary = player(10,10), main = player();
    const result = select([auxiliary.video,main.video], host);
    assert.equal(result?.video,main.video);
    assert.equal(result?.player,main.root);
  }
});

test('hidden and zero-height preload videos do not hide the one visible main player', () => {
  const hidden = player(1280,720,false), zero = player(1280,0), main = player();
  assert.equal(select([hidden.video,zero.video,main.video])?.video,main.video);
  assert.equal(select([hidden.video,zero.video]),null);
});

test('two real visible videos are ambiguous even when they share a parent', () => {
  const first = player(), second = player(640,360);
  assert.equal(select([first.video,second.video]),null);
  second.video.parentElement = first.root;
  first.root.querySelectorAll = () => [first.video,second.video];
  assert.equal(select([first.video,second.video]),null);
});

test('current-site mount still requires readiness, a visible parent and finite duration', () => {
  const main = player();
  main.video.readyState = 1;
  assert.equal(select([main.video]),null);
  assert.equal(select([main.video],'www.douyin.com',main.video)?.video,main.video);
  main.video.duration = Infinity;
  assert.equal(select([main.video],'www.douyin.com',main.video),null);
  main.video.duration = 22.890998;
  main.root.checkVisibility = () => false;
  assert.equal(select([main.video],'www.douyin.com',main.video),null);
});

test('layer mount prefers the active dialog and rejects two eligible foreground videos',()=>{
  const background=player(),main=player(),other=player();
  const videos=[background.video,main.video];
  for(const video of [main.video,other.video]) video.closest=selector=>selector.includes('dialog') ? video.parentElement : null;
  const read=vm.runInNewContext(mediaSource+'; mediaForPage;',{
    location:{hostname:'weibo.com',pathname:'/newlogin'},document:{querySelectorAll:()=>videos},
  });
  assert.equal(read().video,main.video);
  videos.push(other.video);assert.equal(read(),null);
  other.video.getBoundingClientRect=()=>({width:800,height:400,bottom:-1});
  assert.equal(read().video,main.video);
});

test('Weibo feed ignores scrolled cards and prioritizes its real viewer over inline video',()=>{
  const first=player(),second=player(),viewer=player();
  first.video.getBoundingClientRect=()=>({width:542,height:305,top:-1253,bottom:-948});
  const videos=[first.video,second.video];
  const read=vm.runInNewContext(mediaSource+'; mediaForPage;',{
    location:{hostname:'weibo.com',pathname:'/'},document:{querySelectorAll:()=>videos},
  });
  assert.equal(read().video,second.video);
  viewer.video.closest=s=>s.includes('.viewerVideoContainer')?viewer.root:null;
  videos.push(viewer.video);assert.equal(read().video,viewer.video);
});

test('XHS unseekable note needs a live track and owning mask before requesting page evidence',()=>{
  const {root,video}=player();
  root.getBoundingClientRect=()=>({width:457,height:683});
  const stream={active:true,getVideoTracks:()=>[{}]};
  Object.assign(video,{duration:Infinity,currentSrc:'',srcObject:stream,closest:s=>s.includes('[note-id]')?root:null});
  const read=vm.runInNewContext(mediaSource+'; mediaForPage;',{
    location:{hostname:'www.xiaohongshu.com',pathname:'/explore'},document:{querySelectorAll:()=>[root]},
  });
  assert.equal(read().stream,stream);
  stream.active=false;assert.equal(read(),null);
  stream.active=true;video.closest=()=>null;assert.equal(read(),null);
});
