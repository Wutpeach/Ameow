import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import vm from 'node:vm';
import {clipRange,mediaDelivery} from '../src/page-core.mjs';

const source=await readFile(new URL('../src/page.mjs',import.meta.url),'utf8');
const classSource=source.slice(source.indexOf('class PageVideoTools'),source.lastIndexOf('if (!globalThis.ameowPageTools)'));
function fixture() {
  const timers=new Map(),calls=[],events=[];
  const context={clipRange,mediaDelivery,crypto,t:(_zh,en)=>en,icons:{check:'checked'},errors:{},document:{hidden:false,removeEventListener(){}},
    setTimeout(fn,ms){const token={};timers.set(token,{fn,ms});return token;},clearTimeout(token){timers.delete(token);},
    getComputedStyle:node=>({width:String(node.width)}),
    request:async(action,value)=>{calls.push({action,value});return action==='page-submit' ? {task_id:'owned:1'} : {phase:'Success',resources_released:true,accepted:{},files:[{path:'owned.mp4',bytes:20,sha256:'a'.repeat(64)}]};},
  };
  const PageTools=vm.runInNewContext(classSource+';PageVideoTools;',context);
  const tools=Object.create(PageTools.prototype);
  const feedback={textContent:''},icon={innerHTML:'cat'},attrs=new Set();
  const download={disabled:false,querySelector:()=>icon,setAttribute(name,value){this[name]=value;},matches:()=>false,
    toggleAttribute(name,on){if(on)attrs.add(name);else attrs.delete(name);},hasAttribute:name=>attrs.has(name)};
  const toolbar={dataset:{},width:36,expanded:true,transitioning:false,
    hasAttribute(name){return name==='data-expanded' ? this.expanded : name==='data-status' ? this.dataset.status!==undefined : false;},
    getAnimations(){return this.transitioning ? [{transitionProperty:'width',playState:'running'}] : [];}};
  Object.assign(tools,{binding:{key:'weibo:5320626952996110',url:'https://weibo.com/5543176559/R8EBhczqm'},bindingEpoch:3,
    pending:false,stopped:false,explicitCapture:false,video:{duration:9},motion:{matches:false},catInput:'pointer',
    catPointerTarget:download,catEntryPlayed:false,download,toolbar,root:{querySelector:()=>feedback},
    host:{checkVisibility:()=>true,remove(){events.push('host-removed');}},
    wake(){toolbar.expanded=true;},rest(){},updateFields(){},renderCat(){icon.innerHTML='cat';},
    playCatMotion(){events.push('play');},stopCatMotion(immediate){events.push(immediate ? 'stop-now' : 'stop');},
  });
  return {tools,toolbar,download,feedback,timers,calls,events,context};
}

test('merged cat entry waits for actual expansion and replays only after leaving the primary action',()=>{
  const f=fixture();f.toolbar.transitioning=true;f.tools.syncCatMotion();
  assert.equal(f.download.hasAttribute('data-cat-active'),true);assert.equal(f.events.filter(e=>e==='play').length,0);
  f.toolbar.width=177;f.tools.syncCatMotion();assert.equal(f.events.filter(e=>e==='play').length,0);
  f.toolbar.transitioning=false;f.tools.syncCatMotion();f.tools.syncCatMotion();assert.equal(f.events.filter(e=>e==='play').length,1);
  for(const secondary of ['select','quality']) {
    f.tools.catPointerTarget={secondary};f.tools.syncCatMotion();
    f.tools.catPointerTarget=f.download;f.tools.syncCatMotion();
  }
  assert.equal(f.events.filter(e=>e==='play').length,3);
  f.tools.catPointerTarget=null;f.tools.syncCatMotion();f.tools.motion.matches=true;f.tools.catPointerTarget=f.download;f.tools.syncCatMotion();
  assert.equal(f.download.hasAttribute('data-cat-active'),true);assert.equal(f.events.filter(e=>e==='play').length,3);
});

test('merged current-work click writes once immediately while opening and saved feedback suppresses motion',async()=>{
  const f=fixture();let release;
  const request=f.context.request;f.context.request=async(action,value)=>{if(action==='page-submit') {f.calls.push({action,value});return new Promise(resolve=>{release=resolve;});}return request(action,value);};
  await f.tools.submit(null,undefined,false);assert.equal(f.calls.length,0);
  const pending=f.tools.submit(null,'Balanced',true);
  assert.equal(f.calls.length,1);assert.equal(f.tools.explicitCapture,true);assert.equal(f.toolbar.width,36);
  assert.equal(f.download.disabled,true);assert.equal(f.download.hasAttribute('data-cat-active'),false);
  await f.tools.submit(null,'Balanced',true);assert.equal(f.calls.length,1);
  release({task_id:'owned:1'});await pending;
  assert.equal(f.tools.explicitCapture,false);assert.equal(f.toolbar.dataset.status,'accepted');
  assert.equal(f.events.filter(e=>e==='play').length,0);
  await f.tools.pollCurrent(f.tools.currentTask);assert.equal(f.feedback.textContent,'Saved');
  const ack=[...f.timers.values()].find(timer=>timer.ms===1600);ack.fn();
  assert.equal(f.toolbar.dataset.status,undefined);assert.equal(f.download.hasAttribute('data-cat-active'),false);
  assert.equal(f.events.filter(e=>e==='play').length,0);assert.equal(f.calls.filter(call=>call.action==='page-submit').length,1);
});

test('merged unbind cancels motion and task polling before closing Peek and invalidates old capture generation',async()=>{
  const f=fixture(),oldTask={key:f.tools.binding.key,task_id:'owned:1',checks:0};
  f.tools.currentTask=oldTask;f.tools.explicitCapture=true;
  for(const name of ['currentTaskTimer','coverTimer','collapseTimer','dimTimer','ackTimer']) f.tools[name]=f.context.setTimeout(()=>assert.fail('stale timer ran'),1);
  f.tools.catStateObserver={disconnect(){f.events.push('cat-observer-disconnected');}};
  f.tools.feedbackObserver={disconnect(){}};f.tools.visibilityObserver={disconnect(){}};f.tools.intersection={disconnect(){}};
  f.tools.closePeek=()=>{assert.equal(f.tools.bindingEpoch,4);assert.equal(f.tools.explicitCapture,false);assert.equal(f.tools.currentTask,null);f.events.push('peek-closed');};
  f.tools.restoreNativeFeedback=()=>{};
  f.tools.unbind();await f.tools.pollCurrent(oldTask);
  assert.equal(f.tools.binding,null);assert.equal(f.tools.catPointerTarget,null);assert.equal(f.tools.catInput,'pointer');
  assert.equal(f.timers.size,0);assert.equal(f.calls.length,0);
  assert.ok(f.events.indexOf('stop-now')<f.events.indexOf('peek-closed'));
  assert.ok(f.events.indexOf('cat-observer-disconnected')<f.events.indexOf('peek-closed'));
});
