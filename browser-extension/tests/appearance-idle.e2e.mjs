// Root cwd. Arguments: fresh evidence directory, Chromium executable, owned 8s MP4.
// Actual mounted extension and real service-worker messages; controlled native replies only.
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { randomUUID, createHash } from 'node:crypto';
import { chromium } from 'playwright-core';
import { prepareIsolatedExtension, assertRuntimeIsolation } from './isolation.mjs';

const output = resolve(process.argv[2]), browser = resolve(process.argv[3]), media = await readFile(resolve(process.argv[4]));
await mkdir(output);
const extension = join(output,'extension'), host = 'org.ameow.browser_sessions.fixture.idle_' + randomUUID().replaceAll('-','');
const fixture = await prepareIsolatedExtension(resolve('browser-extension/dist'),extension,host);
const workerFile = join(extension,'background.js');
await writeFile(workerFile,'(' + nativeFixture.toString() + ')(' + JSON.stringify(host) + ');' + await readFile(workerFile,'utf8'));
fixture.files.find(file => file.path === 'background.js').sha256 = createHash('sha256').update(await readFile(workerFile)).digest('hex');
await writeFile(join(extension,'fixture-build.json'),JSON.stringify(fixture,null,2));
function nativeFixture(allowed) {
  chrome.runtime.sendNativeMessage = async (host,request) => {
    if (host !== allowed) throw Error('TEST_NATIVE_HOST_FORBIDDEN');
    const state = await chrome.storage.local.get(['idle_calls','idle_desktop','idle_offline']);
    if (request.operation.operation === 'appearance') await chrome.storage.local.set({idle_calls:(state.idle_calls || 0) + 1});
    if (state.idle_offline) throw Error('E_BRIDGE');
    const reply = {version:1,ok:true,request_id:request.request_id,sites:[]};
    if (request.operation.operation === 'appearance') return {...reply,appearance:state.idle_desktop || {cat_appearance:'classic',theme:'light'}};
    if (request.operation.operation === 'ping') return {...reply,bridge:{capabilities:['page_submit_v1','cat_appearance_v1','quality_submit_v1']}};
    if (request.operation.operation === 'report_extension_identity') return reply;
    throw Error('Unexpected fixture operation');
  };
}
const context = await chromium.launchPersistentContext(join(output,'profile'),{executablePath:browser,headless:true,locale:'zh-CN',viewport:{width:1100,height:800},ignoreDefaultArgs:['--disable-extensions'],args:['--headless=new','--mute-audio','--disable-background-networking','--disable-sync','--load-extension='+extension,'--disable-extensions-except='+extension,'--no-first-run','--no-default-browser-check']});
const report = {scope:'owned actual extension, synthetic player/media and controlled native replies; no desktop/profile changes',fixture};
try {
  const worker = context.serviceWorkers()[0] || await context.waitForEvent('serviceworker');
  report.isolation = await assertRuntimeIsolation(worker,host);
  await context.route('**/*',route => {
    if (new URL(route.request().url()).hostname!=='www.youtube.com') return route.abort();
    if (new URL(route.request().url()).pathname === '/owned.mp4') return route.fulfill({contentType:'video/mp4',body:media});
    return route.fulfill({contentType:'text/html',body:'<!doctype html><style>body{margin:0}.player{position:relative;width:800px;height:450px;margin:35px auto;background:#333}video{width:100%;height:100%}</style><div id="movie_player" class="player"><video controls preload="auto" src="/owned.mp4"></video></div><script>document.querySelector("#movie_player").getVideoData=()=>({video_id:"jNQXAC9IVRw"})</script>'});
  });
  const page = await context.newPage(); await page.goto('https://www.youtube.com/watch?v=jNQXAC9IVRw');
  const capsule = page.locator('ameow-page-tools'); await capsule.waitFor();
  await page.waitForTimeout(400);
  const before = await worker.evaluate(() => chrome.storage.local.get(['idle_calls','appearance']));
  await page.waitForTimeout(10400);
  const after = await worker.evaluate(() => chrome.storage.local.get(['idle_calls','appearance']));
  assert.equal(after.idle_calls || 0,before.idle_calls || 0,'untouched mounted player must not request native appearance');
  assert(await capsule.isVisible());
  await worker.evaluate(() => chrome.storage.local.set({idle_desktop:{cat_appearance:'soot',theme:'dark'}}));
  await capsule.locator('.download').hover(); await capsule.locator('.quality').click();
  await page.waitForFunction(() => document.querySelector('ameow-page-tools').dataset.theme === 'dark');
  const refreshed = await worker.evaluate(() => chrome.storage.local.get(['idle_calls','appearance']));
  assert.equal(refreshed.idle_calls,(after.idle_calls || 0) + 1);
  assert.deepEqual(refreshed.appearance,{cat_appearance:'soot',theme:'dark'});
  await page.screenshot({path:join(output,'explicit-refresh.png')});
  await page.keyboard.press('Escape'); await page.waitForTimeout(10100);
  await worker.evaluate(() => chrome.storage.local.set({idle_offline:true,idle_desktop:{cat_appearance:'milk',theme:'light'}}));
  await capsule.locator('.download').hover(); await capsule.locator('.quality').click();
  await page.waitForTimeout(400);
  const disconnected = await worker.evaluate(() => chrome.storage.local.get(['idle_calls','appearance']));
  assert.equal(disconnected.idle_calls,refreshed.idle_calls+1);
  assert.deepEqual(disconnected.appearance,refreshed.appearance);
  assert.equal(await capsule.getAttribute('data-theme'),'dark');
  report.checks = {stableVisibleBindingMs:10400,appearanceCallsDuringIdle:(after.idle_calls || 0)-(before.idle_calls || 0),explicitActionRefreshed:true,disconnectRetainedCache:true};
  report.browserVersion = context.browser().version(); report.result = 'PASS';
} catch (error) { report.result='FAIL'; report.error=error.stack; throw error; }
finally { await context.close(); await writeFile(join(output,'report.json'),JSON.stringify(report,null,2)); }
console.log(JSON.stringify({result:report.result,...report.checks}));
