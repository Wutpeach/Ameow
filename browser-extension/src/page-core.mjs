import {xHost,xTarget} from './x-player.mjs';
import {pinterestHost,pinterestTarget} from './pinterest-player.mjs';
export const PAGE_ORIGINS = {
  'www.pinterest.com': 'https://www.pinterest.com/*',
  'x.com': 'https://x.com/*',
  'twitter.com': 'https://twitter.com/*',
  "www.youtube.com": "https://www.youtube.com/*",
  "www.bilibili.com": "https://www.bilibili.com/*",
  "www.xiaohongshu.com": "https://www.xiaohongshu.com/*",
  "www.douyin.com": "https://www.douyin.com/*",
  "weibo.com": "https://weibo.com/*",
  "www.weibo.com": "https://www.weibo.com/*",
};
export function pageHost(value) {
  try { const u = new URL(value); return u.protocol === "https:" && !u.username && !u.password && Object.hasOwn(PAGE_ORIGINS, u.hostname) ? u.hostname : null; } catch { return null; }
}
export function audioStatus(state,t) {
  return {
    running:t('正在下载音频…','Downloading audio…'), saved:t('音频已保存','Audio saved'),
    failed:t('音频下载失败，请查看桌面队列。','Audio download failed. Check the desktop queue.'),
    missing:t('当前视频没有可用音轨。','This video has no available audio track.'),
    cancelled:t('音频下载已取消','Audio download cancelled'),
    unverified:t('请在桌面队列查看音频结果。','Check the desktop queue for the audio result.'),
  }[state];
}
export function coverDelivery(task) { return artifactDelivery(task,'cover'); }
export function artifactDelivery(task,kind) {
  if (!task?.resources_released) return 'running';
  if (task.phase === 'Cancelled') return 'cancelled';
  if (['Failure','Partial'].includes(task.phase)) return task.failure?.code === (kind === 'audio' ? 'E_AUDIO_MISSING' : 'E_COVER_MISSING') ? 'missing' : 'failed';
  if (task.phase !== 'Success') return 'running';
  if (task.accepted?.artifact !== kind) return 'unverified';
  const extension = kind === 'audio' ? /[.](m4a|mp3)$/i : /[.](jpe?g|png|webp|avif|gif|bmp|tiff?)$/i;
  const verified = task.files?.length === 1 && task.files.every(file => typeof file.path === 'string'
    && extension.test(file.path) && Number.isSafeInteger(file.bytes) && file.bytes > 0 && /^[a-f0-9]{64}$/i.test(file.sha256 || ''));
  return verified ? 'saved' : 'unverified';
}
export function clipRange(value, duration) {
  if (!value || Object.keys(value).some(k => !["start_ms", "end_ms", "precise"].includes(k))
    || Object.hasOwn(value, "precise") && typeof value.precise !== "boolean"
    || !Number.isSafeInteger(value.start_ms) || !Number.isSafeInteger(value.end_ms)
    || value.start_ms < 0 || value.end_ms <= value.start_ms
    || Number.isFinite(duration) && value.end_ms > Math.round(duration * 1000)) throw Error("E_CLIP_RANGE");
  return { start_ms: value.start_ms, end_ms: value.end_ms, ...(value.precise ? { precise: true } : {}) };
}
export function formatTime(ms) {
  if (ms === null || !Number.isFinite(ms)) return "";
  ms = Math.max(0, Math.round(ms));
  const hours = Math.floor(ms / 3600000), mins = Math.floor(ms / 60000) % 60;
  return (hours ? hours + ":" + String(mins).padStart(2, "0") : String(mins)) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0") + "." + String(ms % 1000).padStart(3, "0");
}
export function canonicalTarget(url, evidence) {
  const host = pageHost(url), u = new URL(url);
  if (!host || !evidence || evidence.ad || evidence.live || !Number.isFinite(evidence.duration) || evidence.duration <= 0 || evidence.count !== 1) return null;
  if (xHost(host)) return xTarget(u,evidence);
  if (pinterestHost(host)) return pinterestTarget(u,evidence);
  if (host === "www.youtube.com") {
    const id = u.searchParams.get("v");
    if (u.pathname !== "/watch" || u.searchParams.getAll("v").length !== 1 || !/^[\w-]{11}$/.test(id || "") || id !== evidence.id) return null;
    return { key: `youtube:${id}`, url: `https://www.youtube.com/watch?v=${id}`, duration: evidence.duration };
  }
  if (host === 'www.douyin.com' || host === 'weibo.com' || host === 'www.weibo.com') {
    if (u.port || u.hash || !evidence.bound || evidence.ordinary_vod !== true || !/^[1-9][0-9]{0,23}$/.test(evidence.id || '')) return null;
    if (host === 'www.douyin.com') {
      const ids=u.searchParams.getAll('modal_id');
      if (BigInt(evidence.id)>18446744073709551615n || ids.length>1 || ids.length && ids[0]!==evidence.id) return null;
      const channel=/^[/](?:[a-z][a-z0-9_-]*[/]?)?$/.test(u.pathname) && !/^[/](video|live|note|user|search|login)[/]?$/.test(u.pathname);
      const modal=ids.length===1 && (channel || /^[/](user|search)([/][^/]+)+[/]?$/.test(u.pathname));
      const foreground=channel && evidence.foreground===true && evidence.page_url===u.href;
      if (!modal && !foreground && u.pathname.replace(/[/]$/,'')!=='/video/'+evidence.id) return null;
      return {key:'douyin:'+evidence.id,url:u.origin+'/video/'+evidence.id,duration:evidence.duration};
    }
    if (u.pathname.startsWith('/tv/')) {
      const oid=u.pathname.match(/^[/]tv[/]show[/](1034:[1-9][0-9]{15})[/]?$/)?.[1];
      if (!oid || oid!==evidence.oid || u.searchParams.has('layerid') || !/^[1-9][0-9]{15}$/.test(evidence.id) ||
          !/^[1-9][0-9]{0,19}$/.test(evidence.author)) return null;
      // No current-page capture or session material for this permalink-only path.
      return {key:'weibo-tv:'+oid+':'+evidence.id,url:u.origin+'/'+evidence.author+'/'+evidence.id,duration:evidence.duration};
    }
    const ids=u.searchParams.getAll('layerid');
    if (ids.length && (ids.length!==1 || !/^[1-9][0-9]{15}$/.test(ids[0]) || ids[0]!==evidence.id)) return null;
    if (u.pathname==='/') {
      if (evidence.articleId!==evidence.id || !/^[1-9][0-9]{15}$/.test(evidence.id)) return null;
      return {key:'weibo:'+evidence.id,url:u.origin+'/detail/'+evidence.id,duration:evidence.duration};
    }
    if (u.pathname==='/newlogin') {
      if (!ids.length) return null;
      return {key:'weibo:'+evidence.id,url:'https://weibo.com/detail/'+evidence.id,duration:evidence.duration};
    }
    return {key:'weibo:'+evidence.id,url:u.href,duration:evidence.duration};
  }
  if (host === "www.xiaohongshu.com") {
    if (/^\/explore\/?$/.test(u.pathname) && /^[a-f0-9]{24}$/.test(evidence.id || '') && evidence.ordinary_vod===true) {
      u.pathname='/explore/'+evidence.id;
      u.search='';
    }
    const match = u.pathname.match(/^\/(?:explore|discovery\/item)\/([a-f0-9]{24})\/?$/);
    if (u.port || !match || match[1] !== evidence.id || match[1] !== evidence.currentId || evidence.noteType !== "video" || !evidence.bound) return null;
    u.hash = "";
    return { key: "xiaohongshu:" + match[1], url: u.href, duration: evidence.duration };
  }
  const match = u.pathname.match(/^\/video\/(BV[A-Za-z0-9]{10}|av\d+)\/?$/);
  const part = Number(u.searchParams.get("p") || 1);
  if (!match || u.searchParams.getAll("p").length > 1 || !Number.isSafeInteger(part) || part < 1
    || part !== evidence.part || !/^BV[A-Za-z0-9]{10}$/.test(evidence.id || "")
    || match[1] !== evidence.id && match[1] !== `av${evidence.aid}`) return null;
  return { key: `bilibili:${evidence.id}:${part}:${evidence.cid}`, url: `https://www.bilibili.com/video/${evidence.id}/?p=${part}`, duration: evidence.duration };
}

export function mediaDelivery(task,exact) {
  if (!task?.resources_released) return 'running';
  if (task.phase==='Cancelled') return 'cancelled';
  if (['Failure','Partial'].includes(task.phase)) return 'failed';
  if (task.phase!=='Success') return 'running';
  const file=task.files?.[0];
  if (exact && (!Number.isInteger(file?.width) || !Number.isInteger(file?.height) || Math.min(file.width,file.height)!==exact)) return 'unverified';
  const accepted=task.accepted;
  const media=accepted && typeof accepted==='object' && !Array.isArray(accepted) && (!Object.hasOwn(accepted,'artifact') || accepted.artifact==='media');
  return media && task.files?.length===1 && task.files.every(file=>/\.(mp4|mkv)$/i.test(file.path || '') && Number.isSafeInteger(file.bytes) && file.bytes>0 && /^[a-f0-9]{64}$/i.test(file.sha256 || '')) ? 'saved' : 'unverified';
}

// Select existing short edges only. The full list and fallback streams stay on the host.
export function qualityReason(reason, t) {
  switch (reason) {
    case 'login_required': return t('需要登录','Sign in first');
    case 'access_denied': return t('访问受限','Restricted');
    case 'detail_missing': return t('缺少详情','No details');
    case 'work_required': return t('请先选片','Select a video');
    case 'component_unavailable':
    case 'unavailable': return t('组件未就绪','Not ready');
    case 'timeout': return t('读取超时','Timed out');
    case 'failed': return t('读取失败','Check failed');
    case 'unknown': return t('尺寸未知','Size unknown');
    default: return '';
  }
}
export function qualityMenuLevels(levels) {
  const unique = new Map();
  for (const row of levels) {
    const edge = row.short_edge;
    if (!Number.isSafeInteger(edge) || edge < 1 || Math.min(row.width,row.height) !== edge) continue;
    if (!unique.has(edge)) unique.set(edge,row);
  }
  const all = [...unique.values()].sort((a,b)=>b.short_edge-a.short_edge);
  const primary = [...new Set([Infinity,1080,720,480].map(cap=>all.find(row=>row.short_edge<=cap)).filter(Boolean))];
  return {primary,all};
}

export function qualitySize({size_bytes: bytes, size_estimated: estimated}) {
  if (!Number.isSafeInteger(bytes) || bytes <= 0) return '';
  const units = ['B','KB','MB','GB','TB','PB'];
  let unit=0, value=bytes;
  while (value>=1000) { value/=1000; unit++; }
  return (estimated?'≈':'')+Number(value.toFixed(value<100?1:0))+' '+units[unit];
}
