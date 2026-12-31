import { Sessions, scope, siteFromUrl } from './core.mjs';
import { PageTools } from './page-background.mjs';
import { Appearance, catAssetName } from './appearance.mjs';
import { reloadCheck } from './reload.mjs';
const pages = new PageTools(chrome);
const sessions = new Sessions(chrome);
// Serialize cache restoration with fresh reads. Only a successful setIcon counts.
let iconWork=Promise.resolve(), renderedIcon;
function renderCatIcon(value) {
  const path='cats/'+catAssetName(value,true)+'.png';
  iconWork=iconWork.then(async()=>{
    if (!chrome.action?.setIcon) return;
    if (renderedIcon===undefined) {
      const session=await chrome.storage.session?.get('appearanceIcon').catch(()=>null);
      renderedIcon=session?.appearanceIcon ?? null;
    }
    if (path===renderedIcon) return;
    await chrome.action.setIcon({path:{16:path,32:path}});
    renderedIcon=path;
    await chrome.storage.session?.set({appearanceIcon:path});
  }).catch(()=>{});
  return iconWork;
}
const appearance = new Appearance(chrome, renderCatIcon);
// Compile the running identity into the worker: reading build.json after replacement would report code that is not loaded.
const loadedIdentity = typeof __AMEOW_EXTENSION_IDENTITY__ === 'undefined' ? null : __AMEOW_EXTENSION_IDENTITY__;
let identityReporting = false;
async function reportLoadedIdentity(target = '') {
  if (!loadedIdentity || identityReporting) return;
  identityReporting = true;
  try {
    const { source_id } = await sessions.state();
    const token = `${source_id}:${loadedIdentity.sourceSha256}`;
    const cache = await chrome.storage.session.get(['reported_extension_identity', 'reported_extension_target']);
    if (cache.reported_extension_identity === token && (!target || cache.reported_extension_target === target)) return source_id;
    const reply = await chrome.runtime.sendNativeMessage('org.ameow.browser_sessions', { version: 1, request_id: crypto.randomUUID(),
      operation: { operation: 'report_extension_identity', source_id, identity: loadedIdentity } });
    if (reply?.version === 1 && reply.ok === true && Array.isArray(reply.sites)) {
      await chrome.storage.session.set({ reported_extension_identity:token, reported_extension_target:target });
      return source_id;
    }
  } catch { /* An older or unavailable host must not change session/page behavior. */ }
  finally { identityReporting = false; }
}
let active = 0;
function track(promise) {
  active++;
  return promise.finally(() => { active--; });
}
let work = Promise.resolve();
const enqueue = action => { const next = track(work.then(action)); work = next.catch(() => {}); return next; };
async function reconcile() {
  void reportLoadedIdentity();
  await enqueue(() => pages.reconcile());
  await chrome.alarms.create('ameow-sync', { periodInMinutes: 1 });
  const result = await enqueue(() => sessions.sync());
  void checkReload?.();
  return result;
}
function start() {
  void appearance.refresh(true).catch(()=>{});
  void reconcile();
}
chrome.runtime.onInstalled.addListener(start);
chrome.runtime.onStartup.addListener(start);

// Chrome may emit a transient WINDOW_ID_NONE between two of its own windows.
// Keep only a confirmed absence in session storage, across MV3 worker suspension.
let blurTimer, returnTimer, lastWindow, away;
chrome.windows?.onFocusChanged?.addListener(id=>{
  if (id===(chrome.windows.WINDOW_ID_NONE ?? -1)) {
    clearTimeout(blurTimer);
    blurTimer=setTimeout(()=>{
      away=true;
      void chrome.storage.session?.set({appearanceAway:true}).catch(()=>{});
    },120);
    return;
  }
  clearTimeout(blurTimer);
  const sameWindow=lastWindow===id;
  lastWindow=id;
  const returnedAt=Date.now();
  const schedule=()=>{
    clearTimeout(returnTimer);
    returnTimer=setTimeout(async()=>{
      await appearance.pending?.catch(()=>{});
      // A Popup or page action after the return already read the latest state.
      if (away || blurTimer || appearance.checked>=returnedAt) return;
      void appearance.refresh(true).catch(()=>{});
    },Math.max(180,1200-(returnedAt-(appearance.checked || 0))));
  };
  const previous=away;
  away=false;
  if (previous || sameWindow && blurTimer) schedule();
  blurTimer=null;
  if (previous) void chrome.storage.session?.remove('appearanceAway').catch(()=>{});
  if (previous===undefined && chrome.storage.session) {
    void chrome.storage.session.get('appearanceAway').then(async state=>{
      if (!state.appearanceAway || away) return;
      schedule();
      await chrome.storage.session.remove('appearanceAway');
    }).catch(()=>{});
  }
});
chrome.alarms.onAlarm.addListener(alarm => { if (alarm.name === 'ameow-sync') void reconcile(); });
chrome.permissions.onRemoved.addListener(() => { pages.invalidateQuality(); void reconcile(); });
chrome.permissions.onAdded.addListener(() => { pages.invalidateQuality(); void enqueue(() => pages.reconcile()); });
const pendingSync = new Map();
const checkReload = loadedIdentity && chrome.management?.getSelf
  ? reloadCheck(chrome, loadedIdentity, reportLoadedIdentity, () => !active && !identityReporting && !pendingSync.size)
  : null;

chrome.cookies.onChanged.addListener(({cookie}) => {
  if (cookie.storeId !== '0' || cookie.partitionKey) return;
  const domain = cookie.domain.replace(/^\./, '');
  void track(sessions.matchingGrant(domain)).then(site=>{
    if (!site) return;
    pages.invalidateQuality(site,'cookies');
    clearTimeout(pendingSync.get(site));
    pendingSync.set(site,setTimeout(()=>{
      pendingSync.delete(site);
      void enqueue(()=>sessions.sync(site));
    },500));
  }).catch(()=>{});
});
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id===chrome.runtime.id && sender.tab && message.action==='page-stop-status') {
    pages.stopStatus(message,sender);respond({ok:true});return false;
  }
  if (sender.id === chrome.runtime.id && sender.tab && ["page-pinterest", "page-binding", "page-submit", "page-options", "page-subtitles", "page-save-subtitle", "page-cover", "page-audio", "page-task-status"].includes(message.action)) {
    // Binding and task checks consume the cached appearance without waking the native host.
    if (!message.prefetch && ['page-submit', 'page-options', 'page-cover', 'page-audio'].includes(message.action)) void appearance.refresh().catch(()=>{});
    const action = {"page-pinterest":() => pages.pinCandidates(sender,message.id), "page-binding":() => pages.binding(sender), "page-submit":() => pages.submit(message, sender),
      "page-subtitles":() => pages.subtitles(message,sender),
      "page-save-subtitle":() => pages.once(message,sender,['subtitle',message.language,message.automatic],()=>pages.subtitles(message,sender,true)),
      "page-options":() => pages.options(sender,message), "page-audio":() => pages.submitAudio(message, sender), "page-cover":() => pages.submitCover(message, sender), "page-task-status":() => pages.taskStatus(message, sender)}[message.action];
    track(action()).then(value => respond({ ok: true, value }), error => respond({ ok: false, error: /^E_[A-Z_]+$/.test(error.message) ? error.message : "E_BRIDGE" }));
    return true;
  }
  if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL('popup.html')) return false;
  if (['popup-binding','popup-options','popup-submit','popup-cover','popup-audio','popup-cover-status','popup-audio-status'].includes(message.action)) {
    track(pages.popup(message)).then(value=>respond({ok:true,value}),error=>respond({ok:false,
      error:/^E_[A-Z_]+$/.test(error.message) ? error.message : 'E_BRIDGE'}));
    return true;
  }
  const action = {
    appearance: () => appearance.refresh(true),
    "pages-status": () => pages.status(message.host),
    "pages-set": () => pages.set(message.host, message.enabled, message.tab_id),
    status: () => sessions.status(message.site),
    authorize: () => sessions.authorize(message.site, message.replaces, message.source_name),
    sync: () => sessions.sync(message.site),
    revoke: () => sessions.revoke(message.site),
  }[message.action];
  if (!action) return false;
  if (['authorize','sync','revoke'].includes(message.action)) pages.invalidateQuality(message.site);
  // Browser host access never creates a sync grant. Only the popup can authorize one.
  if (message.action === 'authorize') {
    try { if (siteFromUrl('https://'+message.site+'/')!==message.site) throw Error('E_PAGE'); }
    catch { respond({ok:false,error:'E_PERMISSION'}); return false; }
  }
  const read = ['pages-status', 'status', 'appearance'].includes(message.action);
  const execute = async () => {
    if (message.action==='authorize' && !await chrome.permissions.contains({origins:scope(message.site)}).catch(()=>false)) {
      return {[message.site]:'E_PERMISSION'};
    }
    return action();
  };
  track(read ? execute() : enqueue(execute))
    .then(value => respond({ ok: true, value }), () => respond({ ok: false, error: 'E_BRIDGE' }));
  return true;
});
// Recreate an alarm lost during an extension update or browser restart.
void reportLoadedIdentity();
void appearance.current().then(renderCatIcon).catch(() => {});
void chrome.alarms.get('ameow-sync').then(alarm => { if (!alarm) void reconcile(); });
