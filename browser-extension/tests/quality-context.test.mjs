import test from 'node:test';
import assert from 'node:assert/strict';
import {qualityReason,qualityMenuLevels,qualitySize} from '../src/page-core.mjs';
import {PageTools} from '../src/page-background.mjs';
const rows=edges=>edges.map(short_edge=>({short_edge,width:short_edge,height:short_edge*2}));
test('best existing short edges under each threshold, no artificial tiers',()=>{
  for (const [source,expected] of [[[480,360,720,576,1440,2160,720,960],[2160,960,720,480]],[[576,540,360],[576,360]],[[720,1080,1440],[1440,1080,720]],[[360],[360]],[[],[]]]) {
    const {all,primary}=qualityMenuLevels(rows(source));
    assert.deepEqual(primary.map(r=>r.short_edge),expected);
    assert.equal(all.length,new Set(source).size);
  }
  assert.equal(qualitySize({size_bytes:12300000,size_estimated:true}),'≈12.3 MB');
  assert.equal(qualitySize({size_bytes:12300000}),'12.3 MB');
  for(const size_bytes of [0,null,undefined,-1,NaN,Infinity])assert.equal(qualitySize({size_bytes}),'');
});
test('binding context survives menu reopen and separates identities, authority, tab, page and epoch',async()=>{
  const p=new PageTools({});const query=(id=1,documentId='doc',key='a',epoch=4,caps=['quality_context_v1'])=>p.qualityContext({tab:{id},documentId},{key,url:'https://www.douyin.com/video/7000000000000000001'},{epoch},caps);
  const first=await query();assert.match(first.cache_context,/^[a-f0-9]{64}$/);
  assert.equal(first.cache_context,(await query()).cache_context);
  for(const changed of [query(2),query(1,'other'),query(1,'doc','b'),query(1,'doc','a',5)])assert.notEqual(first.cache_context,(await changed).cache_context);
  p.invalidateQuality('weibo.com');assert(first.current());p.invalidateQuality('douyin.com');assert(!first.current());
  assert.notEqual(first.cache_context,(await query()).cache_context);
  const second=await query();p.invalidateQuality();assert(!second.current());
  assert.equal(await query(1,'doc','a',4,[]),null);
});

test('catalogue failures explain why only presets remain, including older hosts',()=>{
  const zh = text => text;
  assert.deepEqual(['login_required','access_denied','detail_missing','work_required','component_unavailable','unavailable','policy',undefined].map(reason => qualityReason(reason,zh)),
    ['需要登录','访问受限','缺少详情','请先选片','组件未就绪','组件未就绪','','']);
});
