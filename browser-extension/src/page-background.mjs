import { HOST } from "./core.mjs";
import { PAGE_ORIGINS, REQUIRED_PAGE_HOSTS, pageHost, canonicalTarget, clipRange } from "./page-core.mjs";
import { QUALITY_PRESETS } from './appearance.mjs';

// This function runs in the page world. Return only current work/time evidence.
export function readPlayer() {
  const visible = el => el && el.getBoundingClientRect().width > 120 && el.getBoundingClientRect().height > 60 && el.checkVisibility({ checkVisibilityCSS:true, checkOpacity:true });
  if (location.hostname === "www.youtube.com") {
    const root = document.querySelector("#movie_player"), videos = [...(root?.querySelectorAll("video") || [])].filter(visible);
    const data = root?.getVideoData?.();
    return { page_url: location.href, id: data?.video_id, live: Boolean(data?.isLive || data?.isWindowedLive),
      ad: Boolean(root?.classList.contains("ad-showing")), duration: videos[0]?.duration, count: videos.length };
  }
  if (location.hostname === "www.xiaohongshu.com") {
    const state = window.__INITIAL_STATE__?.note, id = location.pathname.match(/^\/(?:explore|discovery\/item)\/([a-f0-9]{24})\/?$/)?.[1];
    const current = state?.currentNoteId, currentId = typeof current === "string" ? current : current?.value;
    const note = id && state?.noteDetailMap?.[id]?.note;
    const roots = [...document.querySelectorAll("#noteContainer .player-el.xhsplayer-skin-default, .ameow-peek .player-el.xhsplayer-skin-default")].filter(visible);
    const videos = roots.length === 1 ? [...roots[0].querySelectorAll("video")].filter(visible) : [];
    const durations = Object.values(note?.video?.media?.stream || {}).flatMap(rows => Array.isArray(rows) ? rows.map(row => row.duration / 1000) : []).filter(value => Number.isFinite(value) && value > 0);
    return { page_url: location.href, id: note?.noteId, currentId, noteType: note?.type, live:false, ad:false,
      duration:videos[0]?.duration, count:videos.length,
      bound:visible(document.querySelector("#noteContainer")) && Boolean(videos[0]?.currentSrc) && durations.some(value => Math.abs(value - videos[0]?.duration) <= .25) };
  }
  const root = document.querySelector(".bpx-player-container"), videos = [...(root?.querySelectorAll("video, bwp-video") || [])].filter(visible);
  const params = window.player?.getManifest?.();
  const id = params?.bvid, cid = Number(params?.cid);
  const part = Number(params?.p);
  return { page_url: location.href, id, cid, aid: Number(params?.aid), part, live: false, ad: Boolean(window.player?.hasValidAdv?.()),
    duration: videos[0]?.duration, count: videos.length, bound: videos[0] === window.player?.mediaElement?.() };
}
export class PageTools {
  constructor(api) { this.api = api; this.tasks = new Map(); }
  remember(task_id, target, sender) {
    if (this.tasks.size >= 64) this.tasks.delete(this.tasks.keys().next().value);
    this.tasks.set(task_id, {key:target.key,tab_id:sender.tab?.id});
  }
  async state() { return (await this.api.storage.local.get("page_tools")).page_tools || {}; }
  async enabled(host) { return Boolean((await this.state())[host] !== false && PAGE_ORIGINS[host] && await this.api.permissions.contains({ origins: [PAGE_ORIGINS[host]] })); }
  async reconcile() {
    const state = await this.state();
    const registered = await this.api.scripting.getRegisteredContentScripts();
    for (const [host, origin] of Object.entries(PAGE_ORIGINS)) {
      const id = "ameow-page-" + host.replaceAll(".", "-");
      const enabled = state[host] !== false && await this.api.permissions.contains({ origins: [origin] });
      const exists = registered.some(s => s.id === id);
      if (!enabled && exists) await this.api.scripting.unregisterContentScripts({ ids: [id] });
      if (enabled && !exists) await this.api.scripting.registerContentScripts([{ id, matches: [origin], js: ["page.js"], css: ["page.css"], runAt: "document_idle", allFrames: false }]);
      if (!enabled && exists) {
        const tabs = await this.api.tabs.query({ url: [origin] });
        for (const tab of tabs) if (tab.id != null) await this.api.tabs.sendMessage(tab.id, { action: "page-stop" }).catch(() => {});
      }
      if (enabled) {
        const tabs = await this.api.tabs.query({ url: [origin] });
        for (const tab of tabs) if (tab.id != null) {
          try {
            const [probe] = await this.api.scripting.executeScript({ target: { tabId: tab.id }, func: () => Boolean(globalThis.ameowPageTools) });
            if (!probe?.result) {
              await this.api.scripting.insertCSS({ target: { tabId: tab.id }, files: ["page.css"] });
              await this.api.scripting.executeScript({ target: { tabId: tab.id }, files: ["page.js"] });
            }
          } catch { /* A tab may have closed or navigated during reconciliation. */ }
        }
      }
    }
  }
  async set(host, enabled) {
    if (!Object.hasOwn(PAGE_ORIGINS, host)) throw Error("E_PAGE_TARGET");
    if (enabled && !await this.api.permissions.contains({ origins: [PAGE_ORIGINS[host]] })) throw Error("E_PERMISSION");
    const state = await this.state(); state[host] = enabled;
    await this.api.storage.local.set({ page_tools: state });
    await this.reconcile();
    if (!enabled) {
      const tabs = await this.api.tabs.query({ url: [PAGE_ORIGINS[host]] });
      for (const tab of tabs) if (tab.id != null) await this.api.tabs.sendMessage(tab.id, { action: "page-stop" }).catch(() => {});
      const grants = (await this.api.storage.local.get("grants")).grants || {};
      if (!REQUIRED_PAGE_HOSTS.includes(host) && !grants[host.replace(/^www\./, "")]) await this.api.permissions.remove({ origins:[PAGE_ORIGINS[host]] });
    }
    return { enabled };
  }
  async binding(sender) {
    const host = pageHost(sender.url);
    if (!host || sender.frameId !== 0 || !sender.tab?.id || !await this.enabled(host)) throw Error("E_PAGE_DISABLED");
    const [result] = await this.api.scripting.executeScript({ target: { tabId: sender.tab.id, frameIds: [0] }, world: "MAIN", func: readPlayer });
    if (host === "www.bilibili.com" && !result?.result?.bound) return null;
    // A content script's sender URL can retain its document URL after SPA navigation.
    if (pageHost(result?.result?.page_url) !== host) return null;
    return canonicalTarget(result.result.page_url, result.result);
  }
  async submit(message, sender) {
    const target = await this.binding(sender);
    if (!target || target.key !== message.key || target.url !== message.url) throw Error("E_PAGE_TARGET");
    const clip = message.clip === null ? null : clipRange(message.clip, target.duration);
    if (!/^[a-f0-9-]{36}$/.test(message.request_id || "")) throw Error("E_INVALID_REQUEST");
    const ping = await this.api.runtime.sendNativeMessage(HOST, { version: 1, request_id: crypto.randomUUID(), operation: { operation: "ping" } });
    if (!ping?.ok || !ping.bridge?.capabilities?.includes("page_submit_v1") || clip && !ping.bridge.capabilities.includes("clip_v1")) throw Error("E_CLIP_UNSUPPORTED");
    if (clip?.precise && !ping.bridge.capabilities.includes("precise_clip_v1")) throw Error("E_CLIP_UNSUPPORTED");
    if (message.quality !== undefined && (!QUALITY_PRESETS.includes(message.quality) || !ping.bridge.capabilities.includes('quality_submit_v1'))) throw Error('E_QUALITY_UNSUPPORTED');
    const reply = await this.api.runtime.sendNativeMessage(HOST, { version: 1, request_id: message.request_id, operation: { operation: "submit", url: target.url, clip, ...(message.quality === undefined ? {} : {quality:message.quality}) } });
    if (reply?.version !== 1 || reply.request_id !== message.request_id || !reply.ok || typeof reply.accepted?.task_id !== "string") throw Error(reply?.error || "E_BRIDGE");
    this.remember(reply.accepted.task_id, target, sender); return reply.accepted;
  }
  async options(sender) {
    if (!await this.binding(sender)) throw Error('E_PAGE_TARGET');
    const ping = await this.api.runtime.sendNativeMessage(HOST, {version:1,request_id:crypto.randomUUID(),operation:{operation:'ping'}});
    if (!ping?.ok) throw Error(ping?.error || 'E_BRIDGE');
    const capabilities = ping.bridge?.capabilities || [];
    return {quality:capabilities.includes('quality_submit_v1') ? QUALITY_PRESETS : [], cover:capabilities.includes('cover_submit_v1')};
  }
  async submitCover(message, sender) {
    const target = await this.binding(sender);
    if (!target || target.key !== message.key || target.url !== message.url) throw Error('E_PAGE_TARGET');
    if (!/^[a-f0-9-]{36}$/.test(message.request_id || '')) throw Error('E_INVALID_REQUEST');
    const options = await this.options(sender);
    if (!options.cover) throw Error('E_COVER_UNSUPPORTED');
    const reply = await this.api.runtime.sendNativeMessage(HOST, {version:1,request_id:message.request_id,operation:{operation:'submit_cover',url:target.url}});
    if (reply?.version !== 1 || reply.request_id !== message.request_id || !reply.ok || typeof reply.accepted?.task_id !== 'string') throw Error(reply?.error || 'E_BRIDGE');
    this.remember(reply.accepted.task_id, target, sender); return reply.accepted;
  }
  async taskStatus(message, sender) {
    const owned = this.tasks.get(message.task_id);
    if (!owned || owned.tab_id !== sender.tab?.id || owned.key !== message.key) throw Error('E_PAGE_TARGET');
    const target = await this.binding(sender);
    if (!target || target.key !== owned.key) throw Error('E_PAGE_TARGET');
    const ping = await this.api.runtime.sendNativeMessage(HOST, {version:1,request_id:crypto.randomUUID(),operation:{operation:'ping'}});
    if (!ping?.ok || !ping.bridge?.capabilities?.includes('task_status_v1')) throw Error('E_TASK_STATUS_UNSUPPORTED');
    const request_id = crypto.randomUUID();
    const reply = await this.api.runtime.sendNativeMessage(HOST, {version:1,request_id,operation:{operation:'task_status',task_id:message.task_id}});
    if (reply?.version !== 1 || !reply.ok || reply.request_id !== request_id || reply.task?.task_id !== message.task_id) throw Error(reply?.error || 'E_BRIDGE');
    return reply.task;
  }
}
