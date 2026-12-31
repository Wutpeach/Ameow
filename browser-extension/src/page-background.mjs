import { captureCurrentWork, captureForSubmit, currentWork } from "./current-page.mjs";
import { HOST } from "./core.mjs";
import { PAGE_ORIGINS, pageHost, canonicalTarget, clipRange, artifactDelivery } from "./page-core.mjs";
import { QUALITY_PRESETS } from './appearance.mjs';
import { pinterestHost } from './pinterest-player.mjs';
import { xHost } from './x-player.mjs';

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
    const indicated = value => ![undefined,null,false,0,'','0','false'].includes(value);
    const sources = [note,note?.video].filter(Boolean);
    const live = Boolean(videos[0]?.srcObject) || sources.some(value => ['isLive','is_live','isLiving','is_living','live','liveRoom','live_room','roomId','room_id'].some(key => indicated(value[key]))
      || ['liveStatus','live_status'].some(key => indicated(value[key]) && !['not_live','was_live'].includes(value[key])));
    const ad = sources.some(value => ['isAd','is_ad','isAds','is_ads','adPlaying','isAdPlaying','is_ad_playing','isPromoted','is_promoted','isAdvertisement','is_advertisement'].some(key => indicated(value[key])))
      || Boolean(videos[0]?.closest?.('[data-is-ad="true"], [data-ad-playing="true"], .ad-showing'));
    return { page_url: location.href, id: note?.noteId, currentId, noteType: note?.type, live, ad,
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
// Each owner gets its own port. A slow catalogue must never queue a submit behind it.
function pagePort(runtime, dispose, idleMs=20000, timeoutMs=50000) {
  const port=runtime.connectNative(HOST), pending=new Map();
  let idle=setTimeout(close,idleMs), closed=false;
  function close() {
    if (closed) return;
    closed=true; clearTimeout(idle); dispose();
    for (const waiter of pending.values()) {
      clearTimeout(waiter.timer); waiter.reject(Error('E_BRIDGE'));
    }
    pending.clear(); port.disconnect();
  }
  port.onDisconnect.addListener(()=>{void runtime.lastError; close()});
  port.onMessage.addListener(reply=>{
    const waiter=pending.get(reply?.request_id);
    if (!waiter) return close();
    pending.delete(reply.request_id); clearTimeout(waiter.timer); waiter.resolve(reply);
    if (!pending.size) idle=setTimeout(close,idleMs);
  });
  function read(message) {
    if (closed) throw Error('E_BRIDGE');
    clearTimeout(idle);
    return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{reject(Error('E_TIMEOUT'));close()},timeoutMs);
      pending.set(message.request_id,{resolve,reject,timer});
      try { port.postMessage(message); } catch { close(); }
    });
  }
  return {read,close};
}
export class PageTools {
  constructor(api) { this.api = api; this.pending = new Set(); this.tasks = new Map(); this.contexts = new Map(); this.catalogues = new Map(); }
  remember(task_id, target, sender, kind) {
    if (this.tasks.size >= 64) {
      const oldest=this.tasks.keys().next().value;
      this.tasks.get(oldest).port?.close();this.tasks.delete(oldest);
    }
    this.tasks.get(task_id)?.port?.close();
    this.tasks.set(task_id,{key:target.key,tab_id:sender.tab?.id,documentId:sender.documentId,host:pageHost(target.url),kind,revision:0});
  }
  stopStatus(message,sender) {
    const owned=this.tasks.get(message.task_id);
    if (!owned || owned.tab_id!==sender.tab?.id || owned.documentId!==sender.documentId || owned.key!==message.key) return;
    owned.revision++;owned.port?.close();
  }
  invalidateQuality(domain,reason,task_id) {
    if (!task_id) for (const owned of this.tasks.values()) {
      if (domain && owned.host!==domain && !owned.host?.endsWith('.'+domain)) continue;
      owned.revision++;owned.port?.close();
    }
    this.api.runtime?.sendMessage?.({action:'quality-invalidated',domain,reason}).catch(()=>{});
    for (const entry of this.catalogues.values()) {
      if (domain && entry.host!==domain && !entry.host.endsWith('.'+domain)) continue;
      entry.warm=false; // The invalidation below also clears the capsule summary.
      entry.port.close();
      this.api.tabs.sendMessage(entry.tab,{action:'quality-invalidated',reason,task_id:this.tasks.get(task_id)?.documentId===entry.documentId ? task_id : undefined}, {documentId:entry.documentId}).catch(()=>{});
    }
    if (!domain) return this.contexts.clear();
    for (const host of this.contexts.keys()) {
      if (host===domain || host.endsWith('.'+domain)) this.contexts.delete(host);
    }
  }
  async qualityContext(sender,target,message,capabilities) {
    if (!capabilities.includes('quality_context_v1') || !sender.documentId || !Number.isSafeInteger(message.epoch)) return null;
    const host=pageHost(target.url);
    if (!this.contexts.has(host)) this.contexts.set(host,crypto.randomUUID());
    const salt=this.contexts.get(host);
    const bytes=new TextEncoder().encode(JSON.stringify([salt,sender.tab.id,sender.documentId,target.key,target.url,message.epoch]));
    const digest=await crypto.subtle.digest('SHA-256',bytes);
    const cache_context=Array.from(new Uint8Array(digest),b=>b.toString(16).padStart(2,'0')).join('');
    return {current:()=>this.contexts.get(host)===salt,cache_context};
  }
  catalogue(sender,target,capabilities) {
    const runtime=this.api.runtime;
    if (!sender.documentId || !capabilities.includes('quality_port_v1') || !runtime.connectNative) return null;
    const id=sender.documentId;
    let entry=this.catalogues.get(id);
    if (!entry) {
      if (this.catalogues.size>=8) return null;
      const port=pagePort(runtime,()=>{
        this.catalogues.delete(id);
        if (entry.warm) this.api.tabs.sendMessage(entry.tab,{action:'quality-expired'},{documentId:id}).catch(()=>{});
      });
      entry={tab:sender.tab.id,documentId:id,host:pageHost(target.url),port,capabilities};
      this.catalogues.set(id,entry);
    }
    return entry.port;
  }
  async state() { return (await this.api.storage.local.get("page_tools")).page_tools || {}; }
  async access(host) {
    if (!Object.hasOwn(PAGE_ORIGINS,host)) throw Error('E_PAGE_TARGET');
    return this.api.permissions.contains({origins:[PAGE_ORIGINS[host]]});
  }
  async status(host) {
    const access=await this.access(host);
    return {access, enabled:access && (await this.state())[host]!==false};
  }
  async enabled(host) { return (await this.status(host)).enabled; }
  async reconcile(state, stopHost) {
    state ??= await this.state();
    const registered = await this.api.scripting.getRegisteredContentScripts();
    for (const [host, origin] of Object.entries(PAGE_ORIGINS)) {
      const id = "ameow-page-" + host.replaceAll(".", "-");
      const enabled = state[host] !== false && await this.api.permissions.contains({ origins: [origin] });
      const exists = registered.some(s => s.id === id);
      if (!enabled && exists) await this.api.scripting.unregisterContentScripts({ ids: [id] });
      if (enabled && !exists) await this.api.scripting.registerContentScripts([{ id, matches: [origin], js: ["page.js"], css: ["page.css"], runAt: "document_idle", allFrames: false }]);
      if (!enabled && (exists || host === stopHost)) {
        const tabs = await this.api.tabs.query({ url: [origin] });
        for (const tab of tabs) if (tab.id != null) await this.api.tabs.sendMessage(tab.id, { action: "page-stop" }).catch(() => {});
      }
      if (enabled) {
        const tabs = await this.api.tabs.query({ url: [origin] });
        for (const tab of tabs) if (tab.id != null) {
          try {
            const [probe] = await this.api.scripting.executeScript({ target: { tabId: tab.id }, args: [host],
              func: expected => location.protocol === 'https:' && location.hostname === expected && !globalThis.ameowPageTools });
            // A tab can navigate to an unrelated site while the extension wakes up.
            if (probe?.result && probe.documentId) {
              const target = { tabId: tab.id, documentIds: [probe.documentId] };
              await this.api.scripting.insertCSS({ target, files: ["page.css"] });
              await this.api.scripting.executeScript({ target, files: ["page.js"] });
            }
          } catch { /* A tab may have closed or navigated during reconciliation. */ }
        }
      }
    }
  }
  async set(host, enabled) {
    if (!Object.hasOwn(PAGE_ORIGINS, host)) throw Error("E_PAGE_TARGET");
    if (enabled && !await this.api.permissions.contains({ origins: [PAGE_ORIGINS[host]] })) throw Error("E_PERMISSION");
    this.invalidateQuality(host);
    const state = await this.state(); state[host] = enabled;
    await this.api.storage.local.set({ page_tools: state });
    // An already injected tab can outlive its script registration.
    await this.reconcile(state, enabled ? undefined : host);
    return { enabled };
  }
  // Only the extension popup route constructs this sender. Never trust a tab,
  // document or page-tools preference supplied by a content script.
  async popup(message) {
    const [tab] = await this.api.tabs.query({active:true, currentWindow:true});
    const host = pageHost(tab?.url);
    if (!host || tab.id !== message.tab_id || tab.url !== message.page_url || tab.discarded) throw Error('E_PAGE_TARGET');
    if (!await this.access(host)) throw Error('E_PERMISSION');
    const sender = {tab, frameId:0, url:tab.url, popup:true, documentId:message.documentId, epoch:message.epoch};
    if (message.action === 'popup-binding') {
      const [probe] = await this.api.scripting.executeScript({target:{tabId:tab.id,frameIds:[0]},func:probePopupPlayer});
      if (!probe?.documentId) throw Error('E_PAGE_TARGET');
      sender.documentId = probe.documentId;
      sender.epoch = null;
      const target = await this.binding(sender);
      return target && {...target,documentId:sender.documentId,epoch:sender.epoch};
    }
    if (!sender.documentId || !Number.isSafeInteger(sender.epoch)) throw Error('E_PAGE_TARGET');
    if (message.action === 'popup-options') return this.options(sender,message);
    if (message.action === 'popup-cover') return this.submitCover(message,sender);
    if (message.action === 'popup-audio') return this.submitAudio(message,sender);
    if (message.action === 'popup-cover-status' || message.action === 'popup-audio-status') return this.taskStatus(message,sender);
    return this.submit({...message,clip:null},sender);
  }
  async popupMedia(sender) {
    const [probe] = await this.api.scripting.executeScript({target:{tabId:sender.tab.id,documentIds:[sender.documentId]},
      func:()=>globalThis.ameowPopupMedia?.()});
    const [active] = await this.api.tabs.query({active:true,currentWindow:true});
    const media = probe?.result;
    if (active?.id!==sender.tab.id || active.url!==sender.url || probe?.documentId!==sender.documentId || !media ||
        sender.epoch!=null && media.epoch!==sender.epoch) throw Error('E_PAGE_TARGET');
    sender.epoch = media.epoch;
    return media;
  }
  async pinCandidates(sender,id) {
    if (!pinterestHost(pageHost(sender.url)) || sender.popup || !sender.documentId) throw Error('E_PAGE_TARGET');
    const read = async operation => {
      const request_id = crypto.randomUUID();
      const reply = await this.api.runtime.sendNativeMessage(HOST,{version:1,request_id,operation});
      if (!reply?.ok || reply.version!==1 || reply.request_id!==request_id) throw Error('E_BRIDGE');
      return reply;
    };
    const ping = await read({operation:'ping'});
    if (!ping.bridge?.capabilities?.includes('pinterest_carousel_v1')) throw Error('E_PAGE_UNSUPPORTED');
    const target = await this.binding(sender,'probe');
    if (!target || target.key!=='pinterest:'+id) throw Error('E_PAGE_TARGET');
    const reply = await read({operation:'pinterest_candidates',url:target.url});
    if (reply.pinterest_candidates?.pin!==id) throw Error('E_PAGE_TARGET');
    return reply.pinterest_candidates;
  }
  async binding(sender,mode) {
    const host = pageHost(sender.url);
    if (!host || sender.frameId !== 0 || !sender.tab?.id || !(sender.popup ? await this.access(host) : await this.enabled(host))) throw Error("E_PAGE_DISABLED");
    const media = sender.popup && await this.popupMedia(sender);
    if (media && pinterestHost(host)) return media.evidence?.item===undefined ? canonicalTarget(sender.url,media.evidence) : null;
    if (media && xHost(host)) return canonicalTarget(new URL(sender.url).origin+'/',media.evidence);
    if (xHost(host) || pinterestHost(host)) {
      if (!sender.documentId) return null;
      const [result]=await this.api.scripting.executeScript({target:{tabId:sender.tab.id,documentIds:[sender.documentId]},world:'ISOLATED',args:[mode || null],func:async mode=>{
        const tools=globalThis.ameowPageTools;
        if (!tools?.sitePlayers || tools.stopped || document.hidden) return null;
        const media=tools.sitePlayers.select(tools,{probe:mode==='probe'});
        if (!media) return null;
        if (media.target?.item && mode==='verify') {
          const match = await tools.sitePlayers.identify(tools,tools.sitePlayers.slide);
          if (match?.item!==media.target.item || tools.sitePlayers.select(tools)?.target.key!==media.target.key) return null;
          return {...media.evidence,quality_options:match.quality_options};
        }
        return {...media.evidence,page_url:media.evidence.page_url ?? location.origin+'/'};
      }});
      if (result?.documentId!==sender.documentId || pageHost(result.result?.page_url)!==host) return null;
      const target = canonicalTarget(result.result.page_url,result.result);
      if (target?.item && mode==='verify') target.options = result.result.quality_options;
      return target;
    }
    const currentHost = ['www.douyin.com','www.xiaohongshu.com','weibo.com','www.weibo.com'].includes(host);
    const checkFeed=async expected=>{
      const [check]=await this.api.scripting.executeScript({target:{tabId:sender.tab.id,documentIds:[sender.documentId]},
        world:'ISOLATED',func:captureCurrentWork,args:[expected,false,true]});
      return check?.documentId===sender.documentId && check.result;
    };
    const token=host==='www.douyin.com' && sender.documentId && await checkFeed({probe:true});
    const [result] = await this.api.scripting.executeScript({ target: { tabId: sender.tab.id, ...(sender.documentId ? {documentIds:[sender.documentId]} : {frameIds:[0]}) }, world: "MAIN", func: currentHost ? captureCurrentWork : readPlayer, ...(currentHost ? {args:[null,false]} : {}) });
    if (sender.documentId && result?.documentId && sender.documentId !== result.documentId) return null;
    if (host === "www.bilibili.com" && !result?.result?.bound) return null;
    // A content script's sender URL can retain its document URL after SPA navigation.
    if (pageHost(result?.result?.page_url) !== host) return null;
    if (host==='www.douyin.com' && result.result.foreground) {
      if (!token || await checkFeed({id:result.result.id,href:result.result.page_url,token})!==true) return null;
    }
    if (media) await this.popupMedia(sender);
    if (media && !media.stream && Math.abs(result.result.duration-media.duration)>.5) return null;
    return canonicalTarget(result.result.page_url, result.result);
  }
  async submit(message, sender) {
    return this.once(message,sender,'video',()=>this.deliver(message,sender));
  }
  async once(message,sender,kind,deliver) {
    const key = JSON.stringify([sender.tab?.id,message.key,kind]);
    if (this.pending.has(key)) throw Error('E_PAGE_PENDING');
    this.pending.add(key);
    try {
      const result = await deliver();
      if (sender.documentId && (kind !== 'video' || !message.clip)) setTimeout(()=>this.pending.delete(key),820);
      else this.pending.delete(key);
      return result;
    } catch (error) {
      this.pending.delete(key);
      throw error;
    }
  }
  async deliver(message, sender) {
    const target = await this.binding(sender);
    if (!target || target.key !== message.key || target.url !== message.url) throw Error("E_PAGE_TARGET");
    if (target.item && (sender.popup || message.clip!==null || message.catalogue)) throw Error('E_PAGE_TARGET');
    const clip = message.clip === null ? null : clipRange(message.clip, target.duration);
    if (!/^[a-f0-9-]{36}$/.test(message.request_id || "")) throw Error("E_INVALID_REQUEST");
    const runtime=this.api.runtime;
    const direct=!clip && !currentWork(target) && message.quality===undefined && message.exact_short_edge===undefined;
    const port=direct && runtime.connectNative ? pagePort(runtime,()=>{}) : null;
    try {
      const send=frame=>port ? port.read(frame) : runtime.sendNativeMessage(HOST,frame);
      return await this.deliverVideo(message,sender,target,clip,send,!!port);
    } finally { port?.close(); }
  }
  async deliverVideo(message,sender,target,clip,send,connected) {
    const pingId=crypto.randomUUID();
    const ping=await send({version:1,request_id:pingId,operation:{operation:'ping'}});
    if (target.item && (ping?.version!==1 || ping.request_id!==pingId)) throw Error('E_BRIDGE');
    if (target.item && !ping?.bridge?.capabilities?.includes('pinterest_carousel_v1')) throw Error('E_PAGE_UNSUPPORTED');
    if (connected && ping?.version!==1) throw Error('E_BRIDGE');
    if (!ping?.ok || !ping.bridge?.capabilities?.includes("page_submit_v1") || clip && !ping.bridge.capabilities.includes("clip_v1")) throw Error("E_CLIP_UNSUPPORTED");
    if (target.key.startsWith('x:') && !ping.bridge.capabilities.includes('indexed_x_video_v1')) throw Error('E_PAGE_UNSUPPORTED');
    if (clip?.precise && !ping.bridge.capabilities.includes("precise_clip_v1")) throw Error("E_CLIP_UNSUPPORTED");
    if (message.quality !== undefined && (!QUALITY_PRESETS.includes(message.quality) || !ping.bridge.capabilities.includes('quality_submit_v1'))) throw Error('E_QUALITY_UNSUPPORTED');
    let operation;
    const work=clip===null && currentWork(target);
    const exact=message.exact_short_edge;
    if (exact!==undefined && (clip || message.quality!==undefined || !Number.isSafeInteger(exact) || exact<=0 || !ping.bridge.capabilities.includes('exact_quality_v1'))) throw Error('E_QUALITY_UNSUPPORTED');
    const context=(work || message.catalogue) && await this.qualityContext(sender,target,message,ping.bridge.capabilities);
    const capture=work && await this.currentCapture(sender,target,work,ping.bridge.capabilities);
    if (exact!==undefined && work?.site==='xiaohongshu' && !capture && new URL(target.url).search) throw Error('E_QUALITY_UNAVAILABLE');
    if (exact!==undefined && message.catalogue && (!context?.current() || message.catalogue!==context.cache_context)) throw Error('E_QUALITY_UNAVAILABLE');
    const choice=exact===undefined ? {} : {exact_short_edge:exact};
    if (capture) {
      const reuse=context?.current() && capture.page_epoch===message.epoch ? {cache_context:context.cache_context} : {};
      operation={operation:'submit_current_page',submission:{capture,quality:message.quality ?? null,...choice,...reuse}};
      if (new TextEncoder().encode(JSON.stringify(operation)).length>380*1024) throw Error('E_PAGE_TOO_LARGE');
    } else {
      // Even a default download can outlive the work or episode that opened the menu.
      const current = await this.confirmBinding(sender,target);
      if (target.item && exact!==undefined && !current.options?.levels?.some(level=>level.short_edge===exact)) throw Error('E_QUALITY_UNAVAILABLE');
      if (message.catalogue && !context?.current()) throw Error('E_QUALITY_UNAVAILABLE');
      operation={...(target.item ? {operation:'submit_pinterest',item:target.item} : {operation:'submit',clip}),url:target.url,...(message.quality===undefined?{}:{quality:message.quality}),...choice};
    }
    const reply = await send({version:1,request_id:message.request_id,operation});
    if (reply?.version !== 1 || reply.request_id !== message.request_id || !reply.ok || typeof reply.accepted?.task_id !== "string") throw Error(reply?.error || "E_BRIDGE");
    this.remember(reply.accepted.task_id, target, sender);
    return reply.accepted;
  }
  async confirmBinding(sender,target) {
    const after=await this.binding(sender,target.item ? 'verify' : undefined);
    if (!after || after.key!==target.key || after.url!==target.url) throw Error('E_PAGE_TARGET');
    return after;
  }
  async currentCapture(sender,target,work,capabilities,intent,port) {
    const official=capabilities.includes('official_page_v1');
    // The host decides whether the bound document or a verified permalink is usable.
    let pageReady=!!work && capabilities.includes('current_page_video_v1') &&
      (official || work.site==='xiaohongshu' && capabilities.includes('xhs_official_v1'));
    if (!pageReady && work && capabilities.includes('current_page_video_v1') && capabilities.includes('current_page_ready_v1')) {
      const request_id=crypto.randomUUID();
      const message={version:1,request_id,operation:{operation:'current_page_ready'}};
      const state=await (port ? port.read(message) : this.api.runtime.sendNativeMessage(HOST,message));
      if (state?.version!==1 || state.request_id!==request_id || !state.ok || typeof state.current_page?.ready!=='boolean') throw Error(state?.error || 'E_BRIDGE');
      pageReady=state.current_page.ready;
    }
    if (work && !pageReady && work.site!=='xiaohongshu') throw Error('E_CURRENT_PAGE_UNAVAILABLE');
    if (work && pageReady) {
      const capture=await captureForSubmit(this.api,sender,target,intent,official);
      if (!sender.popup && !await this.enabled(pageHost(capture.url))) throw Error('E_PAGE_DISABLED');
      await this.confirmBinding(sender,target);
      return capture;
    }
    return null;
  }
  async options(sender, message) {
    if (message?.prefetch && (!sender.tab?.active || sender.tab.discarded || !sender.documentId)) throw Error('E_PAGE_TARGET');
    const target=await this.binding(sender,'verify');
    if (!target || message && (message.key!==target.key || message.url!==target.url)) throw Error('E_PAGE_TARGET');
    if (target.item) {
      if (sender.popup || !target.options) throw Error('E_PAGE_TARGET');
      const {levels,default_quality,reason}=target.options;
      return {quality:QUALITY_PRESETS,levels,default_quality,reason};
    }
    return this.optionsForTarget(sender,target,message);
  }
  async optionsForTarget(sender,target,message) {
    let capabilities=message && this.catalogues.get(sender.documentId)?.capabilities;
    if (!capabilities) {
      const ping=await this.api.runtime.sendNativeMessage(HOST, {version:1,request_id:crypto.randomUUID(),operation:{operation:'ping'}});
      if (!ping?.ok) throw Error(ping?.error || 'E_BRIDGE');
      capabilities=ping.bridge?.capabilities || [];
    }
    if (target.key.startsWith('x:') && !capabilities.includes('indexed_x_video_v1')) throw Error('E_PAGE_UNSUPPORTED');
    const fallback={...(capabilities.includes('subtitles_v1')?{subtitles:true}:{}),quality:capabilities.includes('quality_submit_v1') ? QUALITY_PRESETS : [], audio:capabilities.includes('audio_submit_v1'), cover:capabilities.includes('cover_submit_v1')};
    // Audio and cover only need capability discovery.
    if (!message || !capabilities.includes('quality_options_v1')) return fallback;
    try {
      const context=await this.qualityContext(sender,target,message,capabilities);
      if (context && !context.current()) throw Error('E_PAGE_TARGET');
      const port=this.catalogue(sender,target,capabilities);
      const work=currentWork(target);
      const capture=work && await this.currentCapture(sender,target,work,capabilities,message.generation,port);
      if (!capture) {
        await this.confirmBinding(sender,target);
        // A share query belongs only to the user's explicit URL download, never a catalogue probe.
        if (work?.site==='xiaohongshu' && new URL(target.url).search) return {...fallback,reason:'policy'};
      }
      if (context && !context.current()) throw Error('E_PAGE_TARGET');
      if (capture && Number.isSafeInteger(message.epoch) && capture.page_epoch!==message.epoch) throw Error('E_PAGE_TARGET');
      const reuse=context?.current() && (!capture || capture.page_epoch===message.epoch) ? {cache_context:context.cache_context} : {};
      const operation={operation:'quality_options',url:target.url,...(capture?{capture}:{}),...reuse};
      if (new TextEncoder().encode(JSON.stringify(operation)).length>380*1024) throw Error('E_PAGE_TOO_LARGE');
      if (message.prefetch) {
        const tab=await this.api.tabs.get(sender.tab.id);
        if (!tab.active || tab.discarded || context && !context.current()) throw Error('E_PAGE_TARGET');
      }
      const request_id=crypto.randomUUID();
      const frame={version:1,request_id,operation};
      const reply=await (port ? port.read(frame) : this.api.runtime.sendNativeMessage(HOST,frame));
      if (reply?.version!==1 || reply.request_id!==request_id || !reply.ok || !reply.quality_options) throw Error('E_BRIDGE');
      await this.confirmBinding(sender,target);
      if (context && !context.current()) return {...fallback,reason:'failed'};
      const {levels,default_quality,reason}=reply.quality_options;
      const options={...fallback,catalogue:reuse.cache_context,levels:capabilities.includes('exact_quality_v1') ? levels : [],default_quality,reason};
      const entry=this.catalogues.get(sender.documentId);
      if (!sender.popup && port && entry?.port===port && context && !reason && options.levels?.length) {
        entry.warm=true;
        options.warm=true;
      }
      return options;
    } catch (error) {
      if (error.message==='E_PAGE_TARGET' || error.message==='E_PAGE_DISABLED') throw error;
      return {...fallback,reason:error.message==='E_TIMEOUT'?'timeout':error.message==='E_CURRENT_PAGE_UNAVAILABLE'?'unavailable':'failed'};
    }
  }
  async subtitles(message,sender,save=false) {
    const target=await this.binding(sender);
    if (target?.item) throw Error('E_PAGE_TARGET');
    if (!target || target.key!==message.key || target.url!==message.url || sender.popup || !sender.documentId) throw Error('E_PAGE_TARGET');
    const {language,automatic}=message;
    if (save && (typeof automatic!=='boolean' || typeof language!=='string' || !/^[A-Za-z][A-Za-z0-9_-]{0,39}$/.test(language))) throw Error('E_INVALID_REQUEST');
    const native=async operation=>{
      const request_id=crypto.randomUUID();
      const reply=await this.api.runtime.sendNativeMessage(HOST,{version:1,request_id,operation});
      if (reply?.version!==1 || reply.request_id!==request_id) throw Error('E_BRIDGE');
      if (!reply.ok) throw Error(reply.error || 'E_BRIDGE');
      return reply;
    };
    const ping=await native({operation:'ping'});
    if (!ping.bridge?.capabilities?.includes('subtitles_v1')) throw Error('E_SUBTITLE_UNSUPPORTED');
    const confirm=async()=>{
      await this.confirmBinding(sender,target);
      const [probe]=await this.api.scripting.executeScript({target:{tabId:sender.tab.id,documentIds:[sender.documentId]},
        func:(epoch,generation)=>globalThis.ameowPageTools?.subtitleTarget(epoch,generation),args:[message.epoch,message.generation]});
      if (probe?.documentId!==sender.documentId || probe.result!==true) throw Error('E_PAGE_TARGET');
    };
    await confirm();
    if (save) {
      const {saved_format}=await native({operation:'save_subtitle',url:target.url,language,automatic});
      if (!['srt','vtt'].includes(saved_format)) throw Error('E_BRIDGE');
      return saved_format;
    }
    const {subtitles}=await native({operation:'subtitle_options',url:target.url});
    await confirm();
    if (!Array.isArray(subtitles)) throw Error('E_BRIDGE');
    return subtitles.map(({language,automatic})=>({language,automatic}));
  }
  async submitCover(message, sender) {
    return this.once(message,sender,'cover',()=>this.deliverArtifact(message,sender,'cover'));
  }
  async submitAudio(message, sender) {
    return this.once(message,sender,'audio',()=>this.deliverArtifact(message,sender,'audio'));
  }
  async deliverArtifact(message,sender,kind) {
    const target = await this.binding(sender);
    if (target?.item) throw Error('E_PAGE_TARGET');
    if (!target || target.key !== message.key || target.url !== message.url) throw Error('E_PAGE_TARGET');
    if (!/^[a-f0-9-]{36}$/.test(message.request_id || '')) throw Error('E_INVALID_REQUEST');
    const options = await this.optionsForTarget(sender,target);
    if (!options[kind]) throw Error(kind === 'audio' ? 'E_AUDIO_UNSUPPORTED' : 'E_COVER_UNSUPPORTED');
    await this.confirmBinding(sender,target);
    const reply = await this.api.runtime.sendNativeMessage(HOST, {version:1,request_id:message.request_id,operation:{operation:'submit_'+kind,url:target.url}});
    if (reply?.version !== 1 || reply.request_id !== message.request_id || !reply.ok || typeof reply.accepted?.task_id !== 'string') throw Error(reply?.error || 'E_BRIDGE');
    if (kind === 'audio' && reply.accepted.artifact !== kind) throw Error('E_BRIDGE');
    this.remember(reply.accepted.task_id, target, sender, kind); return reply.accepted;
  }
  async taskStatus(message, sender) {
    const owned = this.tasks.get(message.task_id);
    if (!owned || owned.tab_id!==sender.tab?.id || owned.documentId!==sender.documentId || owned.key!==message.key) throw Error('E_PAGE_TARGET');
    const revision=owned.revision;
    let port;
    try {
      const target=await this.binding(sender);
      if (!target || target.key!==owned.key || owned.revision!==revision || this.tasks.get(message.task_id)!==owned) throw Error('E_PAGE_TARGET');
      const runtime=this.api.runtime;
      if (owned.kind && runtime.connectNative) {
        port=owned.port ??= pagePort(runtime,()=>{owned.port=null},2300,10000);
      }
      const send=frame=>port ? port.read(frame) : runtime.sendNativeMessage(HOST,frame);
      const handshake=async()=>{
        const hello=await send({version:1,request_id:crypto.randomUUID(),operation:{operation:'ping'}});
        if (port && hello?.version!==1) throw Error('E_BRIDGE');
        if (!hello?.ok || !hello.bridge?.capabilities?.includes('task_status_v1')) throw Error('E_TASK_STATUS_UNSUPPORTED');
      };
      await (port ? port.ready ??= handshake() : handshake());
      const request_id=crypto.randomUUID();
      const reply=await send({version:1,request_id,operation:{operation:'task_status',task_id:message.task_id}});
      if (reply?.version!==1 || reply.request_id!==request_id || !reply.ok || reply.task?.task_id!==message.task_id) throw Error('E_BRIDGE');
      if (sender.popup) await this.confirmBinding(sender,target);
      if (owned.revision!==revision) throw Error('E_PAGE_TARGET');
      if (artifactDelivery(reply.task,owned.kind)!=='running') port?.close();
      if (['Failure','Partial','Cancelled'].includes(reply.task.phase)) this.invalidateQuality(pageHost(target.url),'task',message.task_id);
      return reply.task;
    } catch (error) {
      if (owned.revision===revision) owned.port?.close();
      throw error;
    }
  }
}
