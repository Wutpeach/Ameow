import test from 'node:test';
import assert from 'node:assert/strict';
import { reloadCheck } from '../src/reload.mjs';

const loaded = { extensionId: 'icedkidcbbbijndplfofcbhikohlcool', sourceSha256: 'a'.repeat(64), version: '0.5.4' };
const next = { ...loaded, sourceSha256: 'b'.repeat(64), capabilities: ['self_reload_v1'] };
const manifest = { key: 'same', version: loaded.version, permissions: ['storage'], host_permissions: ['https://example.test/*'] };
const marker = 'ameow-check-' + 'X'.repeat(24);
function fixture(t, change = {}) {
  const state = { disk: next, target: next, manifest, local: {}, session: {}, quiet: true,
    reloads: 0, connections: 0, reports: [], ...change };
  const area = key => ({ get: async () => state[key], set: async patch => Object.assign(state[key], patch),
    remove: async name => { delete state[key][name]; } });
  t.mock.method(globalThis, 'fetch', async (name, options) => {
    assert.equal(options.cache, 'no-store');
    if (name === 'build.json') return { ok: true, json: async () => state.disk };
    assert.equal(name, marker); return { ok: !state.copy };
  });
  const api = {
    runtime: { id: loaded.extensionId, getURL: path => path, getManifest: () => manifest,
      getContexts: async () => state.popup ? [{}] : [], reload() { state.reloads++; throw Error('simulate failed reload'); } },
    management: { getSelf: async () => ({ installType: state.store ? 'normal' : 'development' }) },
    tabs: { query: async () => state.page ? [{}] : [] }, storage: { local: area('local'), session: area('session') },
  };
  function connect() {
    state.connections++;
    if (state.legacy) throw Error('old host');
    return { connected: true, close() {}, async request({check}) {
      if (check.operation === 'probe_extension_reload') return { marker };
      if (state.interrupt) state.quiet = false;
      return { target: state.target, manifest: state.manifest };
    } };
  }
  state.wake = () => reloadCheck(api, loaded, async key => { state.reports.push(key); return 'profile'; }, () => state.quiet, connect);
  state.check = state.wake();
  return state;
}

test('same version, new build: one reserved attempt even across overlap, failure, worker and session restart', async t => {
  const f = fixture(t);
  await Promise.all([f.check(), f.check()]);
  assert.equal(f.reloads, 1); assert.equal(f.connections, 1);
  f.session = {}; await f.wake()(); assert.equal(f.reloads, 1); assert.equal(f.connections, 1);
  f.disk = f.target = { ...next, sourceSha256: 'c'.repeat(64) };
  await f.check(); assert.equal(f.reloads, 2);
  f.local = {}; f.session = {}; await f.wake()(); assert.equal(f.reloads, 3);
});

test('a live page, popup, queued work or incoming operation postpones the check without consuming the attempt', async t => {
  const f = fixture(t, { quiet: false }); await f.check(); assert.equal(f.connections, 0);
  f.quiet = true; f.page = true; await f.check(); assert.equal(f.connections, 0);
  f.page = false; f.popup = true; await f.check(); assert.equal(f.connections, 0);
  f.popup = false; f.interrupt = true; await f.check(); assert.equal(f.reloads, 0);
  f.interrupt = false; f.quiet = true; await f.check(); assert.equal(f.reloads, 1);
});

for (const [name, change] of Object.entries({
  unchanged: { disk: loaded }, store: { store: true }, copy: { copy: true }, legacy: { legacy: true },
  wrong: { target: loaded }, malformed: { disk: {} }, incompatible: { target: { ...next, capabilities: [] } },
  permission: { manifest: { ...manifest, host_permissions: ['https://*/*'] } },
  key: { manifest: { ...manifest, key: 'different' } }, downgrade: { manifest: { ...manifest, version: '0.5.3' } },
})) test('no blind reload or repeated bridge probe: ' + name, async t => {
  const f = fixture(t, change); await f.check(); await f.wake()();
  assert.equal(f.reloads, 0); assert.equal(f.local.reload_attempt, undefined);
  assert.equal(f.connections, ['unchanged', 'store', 'malformed'].includes(name) ? 0 : 1);
});

// Exercise the real worker dispatcher, including the unqueued page route and
// queued session mutations. No page action may select or request a reload.
test('worker waits for submit, revoke and sync, with no replay or page-driven reload', async () => {
  const { readFile } = await import('node:fs/promises');
  const { runInNewContext } = await import('node:vm');
  const source = (await readFile(new URL('../src/background.mjs', import.meta.url), 'utf8')).replace(/^import[^\n]+\n/gm, '');
  const events = {}, calls = [], pending = {};
  const event = name => ({ addListener(fn) { events[name] = fn; } });
  const pause = name => new Promise(resolve => { calls.push(name); pending[name] = resolve; });
  let quiet;
  class PageTools { async reconcile() {} submit() { return pause('submit'); } invalidateQuality() {} }
  class Sessions {
    async state() { return { source_id: '1'.repeat(32) }; }
    sync() { return pause('sync'); }
    revoke() { return pause('revoke'); }
  }
  class Appearance { async refresh() {} async current() {} }
  const chrome = {
    runtime: { id: 'owned', getURL: name => 'ext/' + name, onStartup: event('startup'), onInstalled: event('install'), onMessage: event('message') },
    management: { getSelf() {} }, cookies: { onChanged: event('cookie') },
    permissions: { onAdded: event('add'), onRemoved: event('remove') },
    alarms: { get: async () => ({}), create: async () => {}, onAlarm: event('alarm') },
  };
  runInNewContext(source, { chrome, PageTools, Sessions, Appearance, __AMEOW_EXTENSION_IDENTITY__: loaded,
    reloadCheck: (_api, _identity, _report, idle) => { quiet = idle; return () => calls.push('check'); } });
  const turn = () => new Promise(resolve => setImmediate(resolve));
  await turn();
  const page = { id: 'owned', tab: { id: 1 }, url: 'https://example.test/' };
  assert.equal(events.message({ action: 'reload' }, page, () => {}), false);
  const responses = [];
  events.message({ action: 'page-submit' }, page, r => responses.push(r));
  events.message({ action: 'revoke', site: 'example.test' }, { id: 'owned', url: 'ext/popup.html' }, r => responses.push(r));
  events.alarm({ name: 'ameow-sync' }); await turn(); assert(!quiet());
  pending.revoke(); await turn(); assert(!quiet());
  pending.sync(); await turn(); assert(!quiet());
  pending.submit(); await turn(); assert(quiet());
  assert.equal(responses.length, 2); assert(responses.every(r => r.ok));
  assert.deepEqual(calls, ['submit', 'revoke', 'sync', 'check']);
});
