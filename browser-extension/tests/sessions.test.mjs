import test from 'node:test';
import assert from 'node:assert/strict';
import { siteFromUrl, scope, cookiesForSite, Sessions, nativeClient } from '../src/core.mjs';
const cookie = { domain: '.example.com', path: '/', name: 'session', value: 'SYNTHETIC_ONLY', secure: true, httpOnly: true, hostOnly: false, session: true };
test('site scope follows the public and private suffix boundaries', () => {
  assert.equal(siteFromUrl('https://www.bilibili.com/video/fixture'), 'bilibili.com');
  assert.equal(siteFromUrl('https://app.example.co.uk/page'), 'example.co.uk');
  assert.equal(siteFromUrl('https://one.github.io/page'), 'one.github.io');
  assert.deepEqual(scope('example.com'), ['https://*.example.com/*', 'http://*.example.com/*']);
  for (const url of ['file:///tmp/a', 'edge://settings', 'http://localhost/', 'http://127.0.0.1/', 'https://name:secret@example.com/']) assert.throws(() => siteFromUrl(url));
});
test('only scoped unpartitioned cookies are converted, with native semantics', () => {
  const result = cookiesForSite([cookie, { ...cookie, domain: 'api.example.com', hostOnly: true },
    { ...cookie, domain: '.evilexample.com' }, { ...cookie, domain: '.evil.net' },
    { ...cookie, partitionKey: { topLevelSite: 'https://example.com' } }], 'example.com');
  assert.equal(result.cookies.length, 2); assert.equal(result.skipped_partitioned, 1);
  assert.equal(result.cookies[0].http_only, true); assert.equal(result.cookies[0].expires, null);
  assert.equal(result.cookies[1].host_only, true);
});
function fixture(onRequest) {
  const saved = {}; let allowed = true; let cookies = [cookie]; let responseError;
  const messages = []; const removed = [];
  const api = {
    storage: { local: { get: async () => structuredClone(saved), set: async data => Object.assign(saved, structuredClone(data)) } },
    permissions: { contains: async () => allowed, remove: async data => { removed.push(data); allowed = false; } },
    cookies: { getAll: async data => { assert.equal(data.domain, 'example.com'); assert.equal(data.storeId, '0'); return data.partitionKey ? [] : cookies; } },
  };
  const sessions = new Sessions(api, () => ({ request: async message => {
    messages.push(structuredClone(message)); await onRequest?.(message);
    if (responseError && !['ping', 'list'].includes(message.operation)) throw Error(responseError); return [];
  }, close() {} }));
  return { sessions, saved, messages, removed, permissions(value) { allowed = value; }, cookies(value) { cookies = value; }, error(value) { responseError = value; } };
}
test('explicit authorization, changes, deletions and worker restart use monotonic grants', async () => {
  const f = fixture();
  await f.sessions.authorize('example.com', null, 'Isolated Edge');
  assert.equal(f.messages.find(m => m.operation === 'authorize').replaces, null);
  const grant = f.saved.grants['example.com'].grant_id;
  f.cookies([{ ...cookie, value: 'CHANGED_SYNTHETIC' }]); await f.sessions.sync();
  const changed = f.messages.filter(m => m.operation === 'sync').at(-1);
  assert.equal(changed.grant_id, grant); assert.equal(changed.sequence, 2); assert.equal(changed.cookies[0].value, 'CHANGED_SYNTHETIC');
  f.cookies([]); await f.sessions.sync(); assert.deepEqual(f.messages.filter(m => m.operation === 'sync').at(-1).cookies, []);
  assert(!JSON.stringify(f.saved).includes('SYNTHETIC')); // Browser storage never contains cookie values.
  f.permissions(false); await f.sessions.sync(); assert.equal(f.messages.at(-1).operation, 'revoke');
  assert.deepEqual(f.saved.grants, {});
});
for (const code of ['E_SESSION_REVOKED', 'E_SESSION_SOURCE_CHANGED']) test(`${code} cannot be recreated by automatic synchronization`, async () => {
  const f = fixture(); await f.sessions.authorize('example.com', null, 'Isolated Edge');
  f.error(code); await f.sessions.sync();
  assert.deepEqual(f.saved.grants, {}); assert.deepEqual(f.removed, [{ origins: ['https://*.example.com/*', 'http://*.example.com/*'] }]);
  f.messages.length = 0; await f.sessions.sync(); assert.equal(f.messages.length, 0);
});

test('a one-shot failure of old error reporting cannot block a fresh snapshot', async () => {
  let rejectOneReport = false;
  const f = fixture(message => {
    if (message.operation === 'report_failure' && rejectOneReport) {
      rejectOneReport = false; throw Error('E_SESSION_STORAGE');
    }
  });
  await f.sessions.authorize('example.com', null, 'Isolated Edge');
  f.error('E_COOKIE_READ'); await f.sessions.sync(); f.error(undefined);
  const before = structuredClone(f.saved);
  f.cookies([]); f.messages.length = 0; rejectOneReport = true;
  assert.deepEqual(await f.sessions.sync('example.com'), { 'example.com': 'synced' });
  const snapshot = f.messages.find(message => message.operation === 'sync');
  assert.equal(snapshot.source_id, before.source_id);
  assert.equal(snapshot.grant_id, before.grants['example.com'].grant_id);
  assert.equal(snapshot.sequence, before.grants['example.com'].sequence + 1);
  assert.deepEqual(snapshot.cookies, []);
  assert.equal(f.saved.grants['example.com'].error, null);
  assert.equal(f.saved.grants['example.com'].error_sequence, null);
});

test('recovery keeps its error and previous snapshot time until the sync receipt', async () => {
  let pendingReceipt;
  const f = fixture(message => message.operation === 'sync' ? pendingReceipt : undefined);
  await f.sessions.authorize('example.com', null, 'Isolated Edge');
  f.error('E_SESSION_STORAGE'); await f.sessions.sync(); f.error(undefined);
  const before = structuredClone(f.saved.grants['example.com']);
  let acknowledge; pendingReceipt = new Promise(resolve => { acknowledge = resolve; });
  const recovery = f.sessions.sync('example.com');
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.messages.at(-1).operation, 'sync');
  assert.equal(f.saved.grants['example.com'].error, 'E_SESSION_STORAGE');
  assert.equal(f.saved.grants['example.com'].last_sync, before.last_sync);
  acknowledge();
  assert.deepEqual(await recovery, { 'example.com': 'synced' });
  assert.equal(f.saved.grants['example.com'].error, null);
});

test('a fresh sync failure stays visible even when reporting that failure also fails', async () => {
  let rejectReports = false;
  const f = fixture(message => {
    if (rejectReports && message.operation === 'report_failure') throw Error('E_SESSION_STORAGE');
  });
  await f.sessions.authorize('example.com', null, 'Isolated Edge');
  f.error('E_COOKIE_READ'); await f.sessions.sync();
  const before = structuredClone(f.saved.grants['example.com']);
  f.messages.length = 0; rejectReports = true; f.error('E_SESSION_INVALID');
  assert.deepEqual(await f.sessions.sync('example.com'), { 'example.com': 'E_SESSION_INVALID' });
  const grant = f.saved.grants['example.com'];
  assert.equal(grant.error, 'E_SESSION_INVALID');
  assert.equal(grant.error_sequence, before.sequence + 1);
  assert.equal(grant.last_sync, before.last_sync);
  assert.equal(f.messages.find(message => message.operation === 'sync').sequence, grant.sequence);
  const failure = f.messages.find(message => message.operation === 'report_failure');
  assert.equal(failure.sequence, grant.sequence);
  assert.equal(failure.error, 'E_SESSION_INVALID');
  assert.equal(failure.source_id, f.saved.source_id);
  assert.equal(failure.grant_id, grant.grant_id);
});
test('lost initial receipt retries only the explicitly pending authorization', async () => {
  const f = fixture(); f.error('E_BRIDGE'); await f.sessions.authorize('example.com', null, 'Isolated Edge');
  const grant = f.saved.grants['example.com'].grant_id; assert.equal(f.saved.grants['example.com'].pending, true);
  f.error(undefined); await f.sessions.sync();
  const retries = f.messages.filter(m => m.operation === 'authorize');
  assert.equal(retries.length, 2); assert.equal(retries[1].grant_id, grant);
  assert.equal(f.messages.at(-1).operation, 'sync');
  assert.equal(f.saved.grants['example.com'].pending, false);
});
test('browser read failure stores only a safe code and sends no partial credential set', async () => {
  const saved = {};
  const messages = [];
  const api = {storage:{local:{get:async()=>structuredClone(saved),set:async data=>Object.assign(saved,structuredClone(data))}},
    permissions:{contains:async()=>true},cookies:{getAll:async()=>{throw Error('vendor text with PRIVATE_COOKIE');}}};
  const sessions = new Sessions(api,()=>({request:async message=>{messages.push(message);return [];},close(){}}));
  const result = await sessions.authorize('example.com',null,'Isolated browser');
  assert.equal(result['example.com'],'E_COOKIE_READ'); assert(messages.every(m => m.operation === 'ping'));
  assert(!JSON.stringify(saved).includes('PRIVATE_COOKIE'));
});
test('oversized native payload is rejected before transmission', async () => {
  let sent = false;
  const port = {onMessage:{addListener(){}},onDisconnect:{addListener(){}},postMessage(){sent=true;},disconnect(){}};
  const client = nativeClient({runtime:{connectNative:()=>port}});
  await assert.rejects(client.request({operation:'sync',cookies:['x'.repeat(600*1024)]}),/E_SESSION_LIMIT/);
  assert.equal(sent,false); client.close();
});
test('native disconnects and unsupported protocols use safe distinct errors', async () => {
  for (const [message, expected] of [['Specified native messaging host not found.','E_BRIDGE_NOT_REGISTERED'],['Error when communicating with the native messaging host.','E_BRIDGE_IO']]) {
    let disconnect; const api={runtime:{lastError:{message},connectNative:()=>({onMessage:{addListener(){}},onDisconnect:{addListener(fn){disconnect=fn;}},postMessage(){queueMicrotask(disconnect);},disconnect(){}})}};
    const client=nativeClient(api); await assert.rejects(client.request({operation:'ping'}),new RegExp(expected));client.close();
  }
  let receive; const api={runtime:{connectNative:()=>({onMessage:{addListener(fn){receive=fn;}},onDisconnect:{addListener(){}},postMessage(){queueMicrotask(()=>receive({version:1,ok:false,error:'E_SESSION_PROTOCOL'}));},disconnect(){}})}};
  const client=nativeClient(api);await assert.rejects(client.request({operation:'ping'}),/E_SESSION_PROTOCOL/);client.close();
});
