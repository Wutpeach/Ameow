import { markRange } from './page-fixture.mjs';
import {catState,createCatEntryFixture} from './cat-entry-fixture.mjs';
// Owned profile + real action popups/content scripts; intercepted synthetic VOD, no desktop.
// Run from the repository root: node browser-extension/tests/extension-ui.e2e.mjs <fresh-output> <browser> <8s-mp4>
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile, copyFile } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { randomUUID, createHash } from 'node:crypto';
import { chromium } from 'playwright-core';
import { prepareIsolatedExtension, assertRuntimeIsolation, nativeAudit } from './isolation.mjs';

const entrySmoke=process.argv.includes('--entry-smoke');
const reuseMotion=process.argv.find(arg=>arg.startsWith('--reuse-motion='))?.slice('--reuse-motion='.length);
const root = resolve(process.argv[2]), executablePath = resolve(process.argv[3]);
const longDomain = 'a-very-long-website-name-that-must-stay-readable-in-popup.example';
await mkdir(root); // Preserve earlier evidence.
await copyFile(new URL(import.meta.url), join(root, 'executed-script.mjs'));
await copyFile(new URL('./cat-entry-fixture.mjs',import.meta.url),join(root,'executed-cat-entry-fixture.mjs'));
const media = await readFile(resolve(process.argv[4]));
const extension = join(root, 'extension'), fixtureHost = 'org.ameow.browser_sessions.fixture.ui_' + randomUUID().replaceAll('-', '');
const fixtureBuild = await prepareIsolatedExtension(resolve('browser-extension/dist'), extension, fixtureHost);
const workerPath = join(extension, 'background.js');
await writeFile(workerPath, '(' + installFixtureResponses.toString() + ')(' + JSON.stringify(fixtureHost) + ');' + await readFile(workerPath, 'utf8'));
fixtureBuild.files.find(file => file.path === 'background.js').sha256 = createHash('sha256').update(await readFile(workerPath)).digest('hex');
fixtureBuild.testResponses = 'appearance/ping/submit/submit_cover/task_status only; production hosts rejected before any API call';
await writeFile(join(extension,'fixture-build.json'),JSON.stringify(fixtureBuild,null,2));
// Programmatic openPopup does not grant activeTab; give only this intercepted fixture an origin.
const fixtureManifest = JSON.parse(await readFile(join(extension, 'manifest.json'), 'utf8'));
fixtureManifest.host_permissions.push('https://' + longDomain + '/*');
await writeFile(join(extension, 'manifest.json'), JSON.stringify(fixtureManifest, null, 2));
const context = await chromium.launchPersistentContext(join(root, 'profile'), {
  executablePath, headless: true, locale: "zh-CN", viewport: { width: 1100, height: 900 },
  ignoreDefaultArgs: ['--disable-extensions'],
  args: ['--headless=new', '--load-extension=' + extension, '--disable-extensions-except=' + extension, '--no-first-run', '--no-default-browser-check'],
});
const report = { scope: 'real extension/action host; synthetic intercepted players/media plus one fixture-only long domain origin; unique unregistered guarded native host; no desktop/account/config changes', fixtureBuild, checks: [] };
const worker = context.serviceWorkers()[0] || await context.waitForEvent('serviceworker');
const cdp = await context.browser().newBrowserCDPSession();
const pause = ms => new Promise(r => setTimeout(r, ms));
function installFixtureResponses(allowedHost) {
  const setIcon = chrome.action.setIcon.bind(chrome.action);
  chrome.action.setIcon = async value => { await setIcon(value); await chrome.storage.local.set({fixture_action_icon:value.path}); };
  chrome.runtime.sendNativeMessage = async (host, message) => {
    if (host !== allowedHost) throw Error('TEST_NATIVE_HOST_FORBIDDEN');
    const fixture = await chrome.storage.local.get(['fixture_desktop_appearance','fixture_disconnected','fixture_submits','fixture_submit_delay_ms','fixture_submit_error']);
    if (fixture.fixture_disconnected) throw Error('E_BRIDGE');
    const operation = message.operation.operation;
    const reply = {version:1,ok:true,request_id:message.request_id,sites:[]};
    if (operation === 'appearance') return {...reply,appearance:fixture.fixture_desktop_appearance || {cat_appearance:'classic',theme:'light'}};
    if (operation === 'ping') return {...reply,bridge:{capabilities:['page_submit_v1','clip_v1','precise_clip_v1','cat_appearance_v1','quality_submit_v1','cover_submit_v1','task_status_v1']}};
    if (operation === 'task_status') return {...reply,task:{task_id:message.operation.task_id,phase:'Success',resources_released:true,accepted:{artifact:'cover'},files:[{path:'owned-fixture-cover.jpg',bytes:120,sha256:'a'.repeat(64)}]}};
    if (['submit','submit_cover'].includes(operation)) {
      await chrome.storage.local.set({fixture_submits:[...(fixture.fixture_submits || []),message.operation]});
      if (fixture.fixture_submit_delay_ms) await new Promise(resolve => setTimeout(resolve, fixture.fixture_submit_delay_ms));
      if (fixture.fixture_submit_error) throw Error(fixture.fixture_submit_error);
      return {...reply,accepted:{task_id:'fixture:' + crypto.randomUUID()}};
    }
    if (operation === 'report_extension_identity') return reply;
    throw Error('Unexpected fixture operation');
  };
}
async function contentState(page) {
  const tab = await worker.evaluate(async url => (await chrome.tabs.query({})).find(t => t.url === url), page.url());
  return worker.evaluate(async tabId => (await chrome.scripting.executeScript({ target: { tabId }, func: () => ({
    enabled: !!globalThis.ameowPageTools && !ameowPageTools.stopped,
    draft: globalThis.ameowPageTools?.draft,
    capsuleFocused: globalThis.ameowPageTools?.root?.activeElement === globalThis.ameowPageTools?.select,
  }) }))[0].result, tab.id);
}
const cats=createCatEntryFixture({worker,context,root,pause});
async function actionPopup() {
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
function playerHtml(site) {
  const youtube = site === 'youtube';
  return '<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#eee;font:13px Segoe UI,sans-serif}h1{font-size:15px;margin:24px}.player{position:relative;width:800px;height:450px;margin:30px auto}video{width:100%;height:100%}</style><h1>Owned ' + site + ' player fixture</h1><div class="player ' + (youtube ? '' : 'bpx-player-container') + '" ' + (youtube ? 'id="movie_player"' : '') + '><video src="/ameow-owned.mp4" controls preload="auto"></video></div><script>' + (youtube ? 'document.querySelector("#movie_player").getVideoData=()=>({video_id:"aqz-KE-bpKQ"});' : 'window.player={getManifest:()=>({bvid:"BV17x411w7KC",cid:12345,aid:1,p:1}),mediaElement:()=>document.querySelector("video")};') + '</script>';
}
try {
  report.browserVersion = context.browser().version();
  report.nativeResponses = 'test-only appearance/ping/submit/submit_cover responses, real browser messages; no desktop or filesystem download';
  report.isolation = await assertRuntimeIsolation(worker, fixtureHost);
  await context.route('https://**/*', async route => {
    const url = new URL(route.request().url());
    if (url.pathname === '/ameow-owned.mp4') {
      const range = route.request().headers().range?.match(/^bytes=([0-9]+)-([0-9]*)$/);
      if (range) {
        const start = Number(range[1]), end = range[2] ? Math.min(Number(range[2]),media.length - 1) : media.length - 1;
        return route.fulfill({status:206,contentType:'video/mp4',headers:{'Accept-Ranges':'bytes','Content-Range':'bytes ' + start + '-' + end + '/' + media.length},body:media.subarray(start,end+1)});
      }
      return route.fulfill({ status:200,contentType:'video/mp4',headers:{'Accept-Ranges':'bytes'},body:media });
    }
    if (url.hostname === 'www.youtube.com') return route.fulfill({ contentType: 'text/html', body: playerHtml('youtube') });
    if (url.hostname === 'www.bilibili.com') return route.fulfill({ contentType: 'text/html', body: playerHtml('bilibili') });
    if (url.hostname.endsWith('.example')) return route.fulfill({ contentType: 'text/html', body: '<!doctype html><title>Owned long domain</title>Owned long domain fixture' });
    return route.abort();
  });
  for (const site of (entrySmoke ? ['youtube'] : ['youtube', 'bilibili'])) {
    const page = await context.newPage();
    await page.goto(site === 'youtube' ? 'https://www.youtube.com/watch?v=aqz-KE-bpKQ' : 'https://www.bilibili.com/video/BV17x411w7KC/');
    await page.locator('ameow-page-tools').waitFor();
    await page.evaluate(() => { const v = document.querySelector('video'); v.pause(); v.currentTime = 1.25; });
    const host = page.locator('ameow-page-tools'), controls = page.locator('ameow-peek-controls');
    for (const theme of (entrySmoke ? ['light'] : ['light','dark'])) for (const cat_appearance of (entrySmoke ? ['classic','soot'] : ['classic','ameow_blue','apricot','milk','ginger','soot'])) {
      await worker.evaluate(value => chrome.storage.local.set({fixture_desktop_appearance:value}),{cat_appearance,theme});
      const popup = await actionPopup();
      assert.equal(await popup.evaluate('document.documentElement.dataset.theme'),theme);
      assert.equal(await popup.evaluate('!!document.querySelector(".cat").style.backgroundImage'),true);
      await popup.screenshot(site + '-' + theme + '-' + cat_appearance + '-popup.png');
      await popup.close(); await page.bringToFront();
      await page.waitForFunction(theme => document.querySelector('ameow-page-tools')?.dataset.theme === theme,theme);
      const {idle,opening,hovered,settled,reduced}=await cats.basic(page,host,{site,theme,cat_appearance});
      if(theme==='light' && ['classic','soot'].includes(cat_appearance)) report.checks.push({site,cat_appearance,entry:await cats.detailed(page,host,{cat_appearance})});
      const appearance = await worker.evaluate(() => chrome.storage.local.get(['appearance','fixture_action_icon']));
      assert.deepEqual(appearance.appearance,{cat_appearance,theme});
      assert(appearance.fixture_action_icon['16'].includes(cat_appearance === 'classic' ? 'classic-' + theme : cat_appearance));
      report.checks.push({site,theme,cat_appearance,appearanceSynced:true,toolbarIcon:appearance.fixture_action_icon,motion:{idle,opening,hovered,settled,reduced}});

    }
    if(entrySmoke){await page.close();continue;}
    if(site==='youtube'){
      if(reuseMotion){
        const previous=JSON.parse(await readFile(join(resolve(reuseMotion),'report.json'),'utf8'));
        assert.equal(previous.result,'PASS');assert.equal(previous.fixtureBuild.originalBuild.sourceSha256,fixtureBuild.originalBuild.sourceSha256,'reused motion must belong to the same actual dist');
        report.motion=previous.motion;report.motionEvidenceReused=resolve(reuseMotion);
      }else{report.motion=[];report.motion.push(await cats.capture(page,host,'soot-hover','soot'));report.motion.push(await cats.capture(page,host,'classic-hover','classic'));report.motion.push(await cats.capture(page,host,'soot-reduced','soot',true));}
    }
    await page.emulateMedia({reducedMotion:'no-preference'});
    await worker.evaluate(()=>chrome.storage.local.set({fixture_submit_error:'E_REQUEST_REJECTED'}));
    await host.locator('.download').click();
    await host.locator('.feedback').getByText('Ameow 未受理，请在桌面查看是否已有相同任务或正在退出。',{exact:true}).waitFor();
    assert(!(await catState(host)).highlighted);
    await host.locator('.toolbar').screenshot({path:join(root,site+'-download-failed.png')});
    await worker.evaluate(()=>chrome.storage.local.set({fixture_submit_error:null}));
    await host.locator('.download').hover(); await host.locator('.quality').click(); await host.locator('[data-preset=Balanced]').waitFor();
    await host.locator('[data-preset=Balanced]').click(); await pause(100);
    let submissions = await worker.evaluate(() => chrome.storage.local.get('fixture_submits'));
    assert.equal(submissions.fixture_submits.at(-1).quality,'Balanced');
    await host.locator('.download').hover(); await host.locator('.quality').click(); await host.locator('[data-cover]').click();
    await host.locator('.quality-menu').getByText('封面已加入队列',{exact:true}).waitFor();
    await host.locator('.quality-menu').screenshot({path:join(root,site + '-cover-accepted.png')});
    await host.locator('.quality-menu').getByText('封面已保存',{exact:true}).waitFor();
    await host.locator('.quality-menu').screenshot({path:join(root,site + '-cover-saved-fixture.png')});
    submissions = await worker.evaluate(() => chrome.storage.local.get('fixture_submits'));
    assert.deepEqual(submissions.fixture_submits.at(-1),{operation:'submit_cover',url:site === 'bilibili' ? page.url() + '?p=1' : page.url()});
    await page.keyboard.press('Escape');
    const open = async () => {
      const button = host.getByRole('button', { name: '下载', exact: true }), b = await button.boundingBox();
      await page.mouse.move(b.x + b.width - 14, b.y + 14);
      await host.getByRole('button', { name: '切片', exact: true }).click();
      await page.locator('.ameow-peek[data-transition]').waitFor({ state: 'detached' });
    };
    for (const reduced of [false, true]) {
      await page.emulateMedia({ reducedMotion: reduced ? 'reduce' : 'no-preference', colorScheme: reduced ? 'dark' : 'light' });
      for (const exit of ['escape', 'backdrop']) {
        await open();
        await page.locator('.ameow-peek').screenshot({path:join(root,site + '-' + (reduced ? 'dark' : 'light') + '-peek-open.png')});
        await pause(900); // Let the original capsule idle while the modal holds focus.
        const submit = controls.getByRole('button', { name: '下载片段', exact: true });
        assert(await submit.isDisabled());
        assert.equal(await controls.locator('[data-action=close]').count(), 0);
        assert.equal(await submit.innerText(), '下载');
        await submit.hover();
        const logo = await submit.evaluate(b => ({ color: getComputedStyle(b).color, fill: getComputedStyle(b.querySelector('path')).fill, opacity: getComputedStyle(b).opacity, d: b.querySelector('path').getAttribute('d') }));
        const approved = await readFile('assets/brand/tray/macos/ameow-menu-bar-white.svg', 'utf8');
        assert.equal(logo.d, approved.match(/<path d="([^"]+)"/)[1]);
        assert.equal(logo.fill, logo.color);
        assert.equal(logo.opacity, '0.45');
        await markRange(page);
        const marked = await contentState(page);
        assert(await submit.isEnabled(),JSON.stringify(marked));
        await page.locator('.ameow-peek').screenshot({ path: join(root, site + '-' + (reduced ? 'dark' : 'light') + '-peek.png') });
        if (exit === 'escape') await page.keyboard.press('Escape');
        else await page.mouse.click(4, 4);
        await page.locator('.ameow-peek').waitFor({ state: 'detached' });
        await pause(900);
        const state = await contentState(page);
        assert(state.enabled, 'closing Peek must keep tools enabled');
        assert(state.capsuleFocused, 'closing Peek must restore focus to the capsule');
        assert.deepEqual(state.draft, { start_ms: 1250, end_ms: 4750 });
        assert(await host.isVisible());
        const preference = await worker.evaluate(() => chrome.storage.local.get('page_tools'));
        assert.notEqual(preference.page_tools?.[site === 'youtube' ? 'www.youtube.com' : 'www.bilibili.com'], false);
        await host.locator('.toolbar').screenshot({ path: join(root, site + '-reopened-capsule.png') });
        report.checks.push({ site, reduced, exit, state, logo: { ...logo, d: undefined } });
        // Begin the next cycle with an empty draft and an idle capsule.
        await open(); await controls.locator('[data-action=marker]').click();
        await page.mouse.click(4, 4);
        await page.locator('.ameow-peek').waitFor({ state: 'detached' });
      }
    }
    // Explicit OFF is a separate real popup action, including while Peek is open.
    await open();
    const popup = await actionPopup();
    const before = await popup.metrics();
    assert.equal(before.width, 240); assert.equal(before.bodyWidth, 240); assert.equal(before.scrollWidth, 240);
    await popup.screenshot(site + '-native-popup.png');
    await popup.click('#toggle-tools');
    for (let n = 0; n < 50 && await popup.evaluate('document.querySelector("#toggle-tools").getAttribute("aria-pressed") !== "false"'); n++) await pause(50);
    const off = await worker.evaluate(() => chrome.storage.local.get('page_tools'));
    assert.equal(off.page_tools[site === 'youtube' ? 'www.youtube.com' : 'www.bilibili.com'], false);
    await popup.close();
    await page.locator('ameow-page-tools').waitFor({ state: 'detached' });
    assert.equal(await page.locator('.ameow-peek').count(), 0);
    await page.reload(); await pause(1200);
    assert.equal(await page.locator('ameow-page-tools').count(), 0);
    const on = await actionPopup();
    await on.click('#toggle-tools');
    for (let n = 0; n < 50 && await on.evaluate('document.querySelector("#toggle-tools").getAttribute("aria-pressed") !== "true"'); n++) await pause(50);
    await on.close(); await page.bringToFront();
    await page.locator('ameow-page-tools').waitFor(); await open();
    await page.mouse.click(4, 4);
    await page.locator('.ameow-peek').waitFor({ state: 'detached' });
    report.checks.push({ site, explicitOffRemovesPeekAndCapsule: true, offSurvivesReload: true, reenableAndReopen: true, nativePopup: before });
    await page.close();
  }
  if(!entrySmoke){
  const page = await context.newPage(); await page.goto('https://' + longDomain + '/'); await page.bringToFront();
  const popup = await actionPopup();
  await pause(250);
  const closed = await popup.metrics();
  assert.equal(closed.site, longDomain); assert.equal(closed.width, 240); assert.equal(closed.scrollWidth, 240);
  await popup.screenshot('long-domain-native-popup.png');
  await popup.evaluate('document.querySelector("#site").focus()'); await pause(150);
  const focused = await popup.metrics(); assert.equal(focused.width, 240); assert.equal(focused.scrollWidth, 240); assert.equal(focused.contentHeight,closed.contentHeight);
  await popup.evaluate('document.querySelector("#copy-diagnostic").focus()');
  const diagnosticScroll = await popup.evaluate('({top:document.scrollingElement.scrollTop,bottom:document.querySelector("#copy-diagnostic").getBoundingClientRect().bottom,height:innerHeight})');
  assert(diagnosticScroll.bottom <= diagnosticScroll.height, 'diagnostic copy remains keyboard reachable');
  report.popup = { context: popup.context, closed, focused, diagnosticScroll };
  // The browser decodes each manifest/action image at its advertised dimensions.
  const manifest = await worker.evaluate(() => chrome.runtime.getManifest());
  report.icons = [];
  for (const [size, path] of Object.entries({ ...manifest.icons, ...manifest.action.default_icon })) {
    const bytes = await readFile(join(extension, path));
    assert.equal(bytes.readUInt32BE(16), Number(size)); assert.equal(bytes.readUInt32BE(20), Number(size));
    const image = await popup.evaluate('new Promise((resolve,reject)=>{const image=new Image();image.onload=()=>resolve({width:image.naturalWidth,height:image.naturalHeight});image.onerror=reject;image.src=chrome.runtime.getURL(' + JSON.stringify(path) + ')})');
    assert.equal(image.width, Number(size)); assert.equal(image.height, Number(size));
    report.icons.push({ size, path, sha256: createHash('sha256').update(bytes).digest('hex') });
  }
  await popup.close();
  }
  report.nativeAudit = await nativeAudit(worker);
  assert(report.nativeAudit.filter(row => row.allowed).every(row => row.host === fixtureHost));
  report.mode=entrySmoke?'entry-smoke':'full';
  report.result = 'PASS';
} catch (error) {
  report.error=error.stack;report.failurePages=[];
  for(const page of context.pages())try{
    if(!await page.locator('ameow-page-tools').count())continue;
    const name='failure-'+report.failurePages.length;
    const state=await catState(page.locator('ameow-page-tools'));
    const trace=await page.evaluate(()=>window.ameowMotionTrace||[]);
    await writeFile(join(root,name+'-trace.json'),JSON.stringify(trace,null,2));
    await page.screenshot({path:join(root,name+'.png')});report.failurePages.push({url:page.url(),state,trace:name+'-trace.json'});
  }catch{}
  throw error;
}
finally { await context.close(); await writeFile(join(root, 'report.json'), JSON.stringify(report, null, 2)); }
console.log(JSON.stringify({ result: report.result, checks: report.checks.length, popup: report.popup, icons: report.icons }, null, 2));
