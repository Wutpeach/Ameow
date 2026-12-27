import { Sessions, within, scope, siteFromUrl } from './core.mjs';
import { PageTools } from './page-background.mjs';
import { Appearance, catAssetName } from './appearance.mjs';
const pages = new PageTools(chrome);
const sessions = new Sessions(chrome);
const renderCatIcon = appearance => chrome.action?.setIcon({path:{16:'cats/' + catAssetName(appearance, true) + '.png', 32:'cats/' + catAssetName(appearance, true) + '.png'}});
const appearance = new Appearance(chrome, renderCatIcon);
// Compile the running identity into the worker: reading build.json after replacement would report code that is not loaded.
const loadedIdentity = typeof __AMEOW_EXTENSION_IDENTITY__ === 'undefined' ? null : __AMEOW_EXTENSION_IDENTITY__;
let identityReporting = false;
async function reportLoadedIdentity() {
  if (!loadedIdentity || identityReporting) return;
  identityReporting = true;
  try {
    const { source_id } = await sessions.state();
    const token = `${source_id}:${loadedIdentity.sourceSha256}`;
    if ((await chrome.storage.session.get('reported_extension_identity')).reported_extension_identity === token) return;
    const reply = await chrome.runtime.sendNativeMessage('org.ameow.browser_sessions', { version: 1, request_id: crypto.randomUUID(),
      operation: { operation: 'report_extension_identity', source_id, identity: loadedIdentity } });
    if (reply?.version === 1 && reply.ok && Array.isArray(reply.sites)) {
      await chrome.storage.session.set({ reported_extension_identity:token });
    }
  } catch { /* An older or unavailable host must not change session/page behavior. */ }
  finally { identityReporting = false; }
}
let work = Promise.resolve();
const enqueue = action => { const next = work.then(action); work = next.catch(() => {}); return next; };
async function reconcile() {
  void reportLoadedIdentity();
  void appearance.refresh(true);
  await enqueue(() => pages.reconcile());
  await chrome.alarms.create('ameow-sync', { periodInMinutes: 1 });
  return enqueue(() => sessions.sync());
}
chrome.runtime.onInstalled.addListener(() => { void reconcile(); });
chrome.runtime.onStartup.addListener(() => { void reconcile(); });
chrome.alarms.onAlarm.addListener(alarm => { if (alarm.name === 'ameow-sync') void reconcile(); });
chrome.permissions.onRemoved.addListener(() => { void reconcile(); });
chrome.permissions.onAdded.addListener(() => { void enqueue(() => pages.reconcile()); });
let changes;
const changedDomains = new Set();
chrome.cookies.onChanged.addListener(change => {
  changedDomains.add(change.cookie.domain.replace(/^\./, ''));
  clearTimeout(changes);
  changes = setTimeout(() => {
    const domains = [...changedDomains]; changedDomains.clear();
    void enqueue(async () => {
      const { grants } = await sessions.state();
      for (const site of Object.keys(grants)) {
        if (domains.some(domain => within(domain, site))) await sessions.sync(site);
      }
    });
  }, 500);
});
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id === chrome.runtime.id && sender.tab && ["page-binding", "page-submit", "page-options", "page-cover", "page-task-status"].includes(message.action)) {
    // Binding and task checks consume the cached appearance without waking the native host.
    if (['page-submit', 'page-options', 'page-cover'].includes(message.action)) void appearance.refresh();
    const action = {"page-binding":() => pages.binding(sender), "page-submit":() => pages.submit(message, sender),
      "page-options":() => pages.options(sender), "page-cover":() => pages.submitCover(message, sender), "page-task-status":() => pages.taskStatus(message, sender)}[message.action];
    action().then(value => respond({ ok: true, value }), error => respond({ ok: false, error: /^E_[A-Z_]+$/.test(error.message) ? error.message : "E_BRIDGE" }));
    return true;
  }
  if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL('popup.html')) return false;
  const action = {
    appearance: () => appearance.refresh(true),
    "pages-status": async () => ({ enabled: await pages.enabled(message.host) }),
    "pages-set": () => pages.set(message.host, message.enabled, message.tab_id),
    status: () => sessions.status(message.site),
    authorize: () => sessions.authorize(message.site, message.replaces, message.source_name),
    sync: () => sessions.sync(message.site),
    revoke: () => sessions.revoke(message.site),
  }[message.action];
  if (!action) return false;
  // Request before queueing/awaiting so the Popup click's user gesture reaches Chromium.
  // The worker owns the continuation even if the native permission prompt closes the Popup.
  let permission;
  try {
    const needsPermission = message.action === 'authorize' || message.action === 'sync' && message.request_permission === true;
    if (needsPermission && siteFromUrl(`https://${message.site}/`) !== message.site) throw Error('E_PAGE');
    permission = needsPermission ? chrome.permissions.request({ origins: scope(message.site) }) : Promise.resolve(true);
  } catch { respond({ ok: false, error: 'E_PERMISSION' }); return false; }
  const read = ['pages-status', 'status', 'appearance'].includes(message.action);
  permission.catch(() => false).then(allowed => allowed ? read ? action() : enqueue(action) : { [message.site]: 'E_PERMISSION' })
    .then(value => respond({ ok: true, value }), () => respond({ ok: false, error: 'E_BRIDGE' }));
  return true;
});
// Recreate an alarm lost during an extension update or browser restart.
void reportLoadedIdentity();
void appearance.current().then(renderCatIcon).catch(() => {});
void chrome.alarms.get('ameow-sync').then(alarm => { if (!alarm) void reconcile(); });
