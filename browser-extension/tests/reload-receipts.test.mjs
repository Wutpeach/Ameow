// Executes the current production worker and reload checker in a sealed VM.
// No browser, network, native host, registration, focus or screen access.
import test from 'node:test';
import { PAGE_ORIGINS } from '../src/page-core.mjs';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { runInNewContext } from 'node:vm';

const workerSource = (await readFile(new URL('../src/background.mjs', import.meta.url), 'utf8'))
  .replace(/^import[^\n]+\n/gm, '');
const checkerSource = (await readFile(new URL('../src/reload.mjs', import.meta.url), 'utf8'))
  .replace(/^import[^\n]+\n/gm, '').replace('export function reloadCheck', 'function reloadCheck');
const identity = hash => ({ extensionId: 'icedkidcbbbijndplfofcbhikohlcool',
  version: '0.6.0', sourceSha256: hash.repeat(64), capabilities: ['session_sync_v1', 'self_reload_v1'] });
const manifest = { key: 'fixture', version: '0.6.0', permissions: ['storage'], manifest_version: 3 };
const turn = () => new Promise(resolve => setImmediate(resolve));
async function drained() { for (let i = 0; i < 6; i++) await turn(); }

function fixture(change = {}) {
  return { disk: identity('b'), session: {}, local: {}, source: '1'.repeat(32), reports: [],
    page: true, popup: false, reloads: 0, connections: 0, tabQueries: [], contexts: [], reads: [], hostOk: true,
    draft: { text: 'isolated unsaved draft', selection: [2, 5], playerTime: 12.5 }, ...change };
}

async function boot(state, loaded = identity('a')) {
  const events = {};
  const event = key => ({ addListener(fn) { events[key] = fn; } });
  const area = key => ({ get: async () => ({ ...state[key] }),
    set: async patch => Object.assign(state[key], patch),
    remove: async keyToRemove => { delete state[key][keyToRemove]; } });
  class PageTools { async reconcile() {} invalidateQuality() {} }
  class Sessions { async state() { return { source_id: state.source }; } async sync() {} }
  class Appearance { async refresh() {} async current() {} }
  const api = {
    runtime: { id: identity('a').extensionId, getURL: name => name, getManifest: () => manifest,
      getContexts: async filter => { state.contexts.push([...filter.contextTypes]); return state.popup ? [{}] : []; },
      reload() { state.reloads++; throw Error('UNEXPECTED_RELOAD'); },
      onStartup: event('startup'), onInstalled: event('installed'), onMessage: event('message'),
      async sendNativeMessage(host, message) {
        assert.equal(host, 'org.ameow.browser_sessions');
        assert.equal(message.operation.operation, 'report_extension_identity');
        state.reports.push(JSON.parse(JSON.stringify(message.operation)));
        return { version: 1, ok: state.hostOk, sites: [] };
      } },
    management: { getSelf: async () => ({ installType: state.store ? 'normal' : 'development' }) },
    tabs: { query: async filter => { state.tabQueries.push([...filter.url]); return state.page ? [{ id: 7 }] : []; } },
    storage: { local: area('local'), session: area('session') },
    cookies: { onChanged: event('cookie') },
    permissions: { onAdded: event('permission-add'), onRemoved: event('permission-remove') },
    alarms: { get: async () => ({}), create: async () => {}, onAlarm: event('alarm') },
  };
  const context = { chrome: api, PAGE_ORIGINS, PageTools, Sessions, Appearance, __AMEOW_EXTENSION_IDENTITY__: loaded,
    crypto: { randomUUID: () => 'isolated-request' }, catAssetName: () => 'unused',
    setTimeout() { throw Error('UNEXPECTED_TIMER'); }, clearTimeout() {},
    async fetch(name, options) {
      state.reads.push(name);
      assert.equal(options.cache, 'no-store');
      if (name === 'build.json') return { ok: true, json: async () => state.disk };
      throw Error('UNEXPECTED_RESOURCE');
    },
    nativeClient() { state.connections++; throw Error('UNEXPECTED_PROBE_WITH_LIVE_DOCUMENT'); },
  };
  runInNewContext(checkerSource + '\n' + workerSource, context);
  await drained();
  return { async alarm() { events.alarm({ name: 'ameow-sync' }); await drained(); }, events };
}

test('same-version disk change reports compiled old code before safely retaining a page draft', async () => {
  const state = fixture();
  const draft = structuredClone(state.draft);
  const worker = await boot(state);
  assert.equal(state.reports.length, 1);
  assert.deepEqual(state.reports[0].identity, identity('a'));
  await worker.alarm();
  assert.equal(state.reports.length, 2);
  assert.deepEqual(state.reports[1].identity, identity('a'));
  assert.equal(state.session.reported_extension_target, '0.6.0:' + 'b'.repeat(64));
  assert.equal(state.connections, 0);
  assert.equal(state.reloads, 0);
  assert.deepEqual(state.draft, draft);
  assert.equal(state.local.reload_attempt, undefined);
});

test('old successful receipt cache suppresses repeats but a different disk target refreshes the receipt', async () => {
  const state = fixture();
  const worker = await boot(state);
  await worker.alarm();
  await worker.alarm();
  assert.equal(state.reports.length, 2);
  state.disk = identity('c');
  await worker.alarm();
  assert.equal(state.reports.length, 3);
  assert(state.reports.every(report => report.identity.sourceSha256 === 'a'.repeat(64)));
  assert.equal(state.session.reported_extension_target, '0.6.0:' + 'c'.repeat(64));
  assert.equal(state.reloads, 0);
});

test('new loaded worker bypasses the old receipt cache and reports the new compiled identity', async () => {
  const state = fixture();
  const oldWorker = await boot(state);
  await oldWorker.alarm();
  const newWorker = await boot(state, identity('b'));
  assert.equal(state.reports.length, 3);
  assert.deepEqual(state.reports.at(-1).identity, identity('b'));
  assert.equal(state.session.reported_extension_identity, state.source + ':' + 'b'.repeat(64));
  await newWorker.alarm();
  assert.equal(state.reports.length, 3);
  assert.equal(state.reloads, 0);
});

test('a second browser source cannot reuse the first source receipt cache', async () => {
  const state = fixture();
  const worker = await boot(state);
  await worker.alarm();
  state.source = '2'.repeat(32);
  await worker.alarm();
  assert.equal(state.reports.at(-1).source_id, '2'.repeat(32));
  assert(state.reports.some(report => report.source_id === '1'.repeat(32)));
  assert(state.reports.every(report => report.identity.sourceSha256 === 'a'.repeat(64)));
  assert.equal(state.reloads, 0);
});

test('failed host receipts never poison the successful receipt cache', async () => {
  const state = fixture({ hostOk: false });
  const worker = await boot(state);
  await worker.alarm();
  assert.equal(state.session.reported_extension_identity, undefined);
  const rejected = state.reports.length;
  state.hostOk = true;
  await worker.alarm();
  assert(state.reports.length > rejected);
  assert.equal(state.session.reported_extension_target, '0.6.0:' + 'b'.repeat(64));
  assert.equal(state.reloads, 0);
});

test('popup or busy document keeps the attempt unconsumed after a real mismatch receipt', async () => {
  for (const change of [{ page: true }, { page: false, popup: true }]) {
    const state = fixture(change);
    const worker = await boot(state);
    await worker.alarm();
    assert.equal(state.reports.at(-1).identity.sourceSha256, 'a'.repeat(64));
    assert.deepEqual(state.tabQueries.at(-1), Object.values(PAGE_ORIGINS));
    if (change.page) assert.equal(state.contexts.length, 0);
    else assert.deepEqual(state.contexts.at(-1), ['POPUP', 'TAB']);
    assert.equal(state.connections, 0);
    assert.equal(state.reloads, 0);
    assert.equal(state.local.reload_attempt, undefined);
    assert.equal(state.session.reload_deferred, undefined);
  }
});

test('idle mismatch reaches the probe but cannot reload without a verified host', async () => {
  const state = fixture({ page: false });
  const worker = await boot(state);
  await worker.alarm();
  assert.equal(state.connections, 1);
  assert.equal(state.reloads, 0);
  assert.equal(state.local.reload_attempt, undefined);
});

test('no compiled loaded identity never turns disk metadata into a browser report', async () => {
  const state = fixture();
  const worker = await boot(state, null);
  await worker.alarm();
  assert.equal(state.reports.length, 0);
  assert.equal(state.reads.length, 0);
  assert.equal(state.reloads, 0);
});
