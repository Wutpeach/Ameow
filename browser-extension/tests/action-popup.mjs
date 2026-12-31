import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));
export async function openActionPopup(worker,cdp,root) {
  await worker.evaluate(async () => {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    await chrome.windows.update(tab.windowId, { focused: true });
    await chrome.action.openPopup({ windowId: tab.windowId });
  });
  const views = await worker.evaluate(() => chrome.runtime.getContexts({ contextTypes: ['POPUP'] }));
  assert.equal(views.length, 1, 'must be a native POPUP context');
  const target = (await cdp.send('Target.getTargets')).targetInfos.find(t => t.url === views[0].documentUrl);
  assert(target);
  const { sessionId } = await cdp.send('Target.attachToTarget', { targetId: target.targetId, flatten: false });
  let serial = 0;
  const pending = new Map();
  const onMessage = event => {
    if (event.sessionId !== sessionId) return;
    const message = JSON.parse(event.message), waiter = pending.get(message.id);
    if (waiter) { clearTimeout(waiter.timeout); pending.delete(message.id); waiter.resolve(message); }
  };
  cdp.on('Target.receivedMessageFromTarget', onMessage);
  async function send(method, params = {}) {
    const id = ++serial;
    const result = new Promise((resolve, reject) => pending.set(id, { resolve, timeout: setTimeout(() => reject(Error('Popup CDP timeout: ' + method)), 10000) }));
    await cdp.send('Target.sendMessageToTarget', { sessionId, message: JSON.stringify({ id, method, params }) });
    const response = await result;
    if (response.error) throw Error(JSON.stringify(response.error));
    return response.result;
  }
  async function evaluate(expression) {
    const result = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  }
  await send('Runtime.enable');
  for (let n = 0; n < 50 && !await evaluate('!!document.querySelector("#site")?.textContent'); n++) await pause(50);
  for (let n = 0; n < 200 && !await evaluate('!!document.querySelector("#connection[data-error],#connection[data-ready]")'); n++) await pause(50);
  assert.equal(await evaluate('document.documentElement.hasAttribute("data-initializing")'),false,'native Popup must complete initialization');
  assert.equal(await evaluate('getComputedStyle(document.querySelector("main")).visibility'),'visible');
  return {
    evaluate, context: views[0],
    move: (x,y) => send('Input.dispatchMouseEvent',{type:'mouseMoved',x,y}),
    click: async selector => {
      const point = await evaluate('(()=>{const r=document.querySelector(' + JSON.stringify(selector) + ').getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()');
      await send('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', clickCount: 1, ...point });
      await send('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', clickCount: 1, ...point });
    },
    metrics: () => evaluate('({width:innerWidth,height:innerHeight,bodyWidth:document.body.getBoundingClientRect().width,contentHeight:document.body.getBoundingClientRect().height,scrollWidth:document.documentElement.scrollWidth,site:document.querySelector("#site").textContent})'),
    screenshot: async name => { const shot = await send('Page.captureScreenshot', { format: 'png' }); await writeFile(join(root, name), Buffer.from(shot.data, 'base64')); },
    close: async () => {
      cdp.off('Target.receivedMessageFromTarget', onMessage);
      await cdp.send('Target.closeTarget', { targetId: target.targetId });
      for (let n = 0; n < 50 && (await worker.evaluate(() => chrome.runtime.getContexts({ contextTypes: ['POPUP'] }))).length; n++) await pause(50);
    },
  };
}
