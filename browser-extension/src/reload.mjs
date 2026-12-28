import { nativeClient } from './core.mjs';
import { PAGE_ORIGINS } from './page-core.mjs';

const resource = async (api, name) => {
  const response = await fetch(api.runtime.getURL(name), { cache: 'no-store' });
  if (!response.ok) throw Error('E_RELOAD_RESOURCE');
  return response;
};

function compatible(current, next) {
  // Only reload across the same permission surface and runtime requirements.
  for (const key of ['key', 'manifest_version', 'minimum_chrome_version', 'background',
    'permissions', 'host_permissions', 'optional_permissions', 'optional_host_permissions',
    'content_scripts', 'externally_connectable', 'incognito']) {
    if (JSON.stringify(current[key]) !== JSON.stringify(next[key])) return false;
  }
  const a = current.version.split('.').map(Number), b = next.version.split('.').map(Number);
  for (let i = 0; i < 4; i++) {
    const difference = (b[i] || 0) - (a[i] || 0);
    if (difference) return difference > 0;
  }
  return true;
}

async function idle(api, quiet) {
  // Page tools own in-memory drafts and player state. Leave these documents intact,
  // even when the service worker slept and no longer remembers their last message.
  const tabs = await api.tabs.query({ url: Object.values(PAGE_ORIGINS) });
  if (tabs.length) return false;
  const views = await api.runtime.getContexts({ contextTypes: ['POPUP', 'TAB'] });
  return !views.length && quiet();
}

export function reloadCheck(api, loaded, report, quiet, connect = nativeClient) {
  let checking = false;
  return async () => {
    if (checking || !loaded || !quiet()) return;
    checking = true;
    let port;
    try {
      if ((await api.management.getSelf()).installType !== 'development') return;
      // This is only a cheap change hint. Never report the disk value as loaded.
      const disk = await (await resource(api, 'build.json')).json();
      if (disk.extensionId !== api.runtime.id || loaded.extensionId !== api.runtime.id ||
          !/^[a-f0-9]{64}$/.test(disk.sourceSha256) || disk.sourceSha256 === loaded.sourceSha256) return;
      const key = disk.version + ':' + disk.sourceSha256;
      const source = await report(key);
      if (!source) return;
      const attempt = source + ':' + key;
      const deferred = (await api.storage.session.get('reload_deferred')).reload_deferred;
      if (deferred?.attempt === attempt && deferred.until > Date.now()) return;
      if ((await api.storage.local.get('reload_attempt')).reload_attempt === attempt || !await idle(api, quiet)) return;
      // Bound retries for older hosts, mismatched copies and interrupted updates,
      // including across MV3 worker sleeps. A different target bypasses this delay.
      await api.storage.session.set({ reload_deferred: { attempt, until: Date.now() + 15 * 60_000 } });
      port = connect(api);
      const check = operation => port.request({ operation: 'check_extension_reload', check: { operation } });
      const { marker } = await check('probe_extension_reload');
      if (!/^ameow-check-[a-zA-Z0-9]{24}$/.test(marker)) return;
      const visible = await resource(api, marker).catch(() => null);
      const { target, manifest } = await check('finish_extension_reload');
      if (!visible || !port.connected || target.extensionId !== loaded.extensionId || target.version !== disk.version ||
          target.sourceSha256 !== disk.sourceSha256 || !target.capabilities.includes('self_reload_v1') ||
          !compatible(api.runtime.getManifest(), manifest)) return;
      await api.storage.session.remove('reload_deferred');
      if (!await idle(api, quiet)) return;
      // storage.session is reset by reload. Reserve in this profile before the
      // non-returning call so a failed attempt or worker restart cannot loop.
      await api.storage.local.set({ reload_attempt: attempt });
      if (quiet() && port.connected) api.runtime.reload();
      else await api.storage.local.remove('reload_attempt');
    } catch { /* Old bridge, lost port or unverifiable resources: retain manual reload. */ }
    finally { port?.close(); checking = false; }
  };
}
