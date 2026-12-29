import {xHost,XPlayers} from './x-player.mjs';
import {pinterestHost,PinterestPlayers} from './pinterest-player.mjs';

export function sitePlayers(host) {
  if (xHost(host)) return new XPlayers();
  if (pinterestHost(host)) return new PinterestPlayers();
  return null;
}

export function mediaForPage(boundVideo) {
  const currentSite = ["www.douyin.com","weibo.com","www.weibo.com"].includes(location.hostname);
  const selector = currentSite ? "video" : location.hostname === "www.youtube.com" ? "#movie_player" : ".bpx-player-container";
  let scope=document;
  const visible = el => el.getBoundingClientRect().width > 120 && el.getBoundingClientRect().height > 60 && el.checkVisibility({ checkVisibilityCSS:true, checkOpacity:true });
  const notePage=location.hostname==='www.xiaohongshu.com';
  const weibo=['weibo.com','www.weibo.com'].includes(location.hostname);
  const home=weibo && location.pathname==='/';
  const layer=weibo && (home || location.pathname==='/newlogin');
  const activeVideo=el=>{
    if (!visible(el)) return false;
    if (!notePage && !weibo && location.hostname!=='www.douyin.com') return true;
    if (weibo && el.closest?.('.mini-player,.woo-picture-slot')) return false;
    const box=el.getBoundingClientRect();
    if (box.bottom<=0 || box.right<=0 || box.top>=globalThis.innerHeight || box.left>=globalThis.innerWidth) return false;
    return !el.closest?.('[aria-hidden="true"],[data-preload="true"],[data-preloaded="true"],[data-recommendation="true"],[data-recommended="true"]');
  };
  if (notePage || layer) {
    const selector=notePage ? '#noteContainer .player-el, .ameow-peek .player-el, #noteContainer:not(:has(.player-el))' : 'video';
    const candidates=[...document.querySelectorAll(selector)];
    const players=notePage ? candidates.filter(root=>visible(root) && [...(root.querySelectorAll?.('video') || [])].some(activeVideo)) : candidates.filter(activeVideo);
    const foreground=players.filter(el=>el.closest?.('dialog[open],[role="dialog"],[aria-modal="true"],.woo-modal-main,.viewerVideoContainer,.ameow-peek,.note-detail-mask'));
    const active=foreground.length ? foreground : players;
    if (active.length!==1) return null;
    scope=active[0];
  }
  if (location.hostname==='www.douyin.com' && location.pathname==='/jingxuan') {
    const dialogs=[...document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"]')]
      .filter(el=>visible(el) && [...el.querySelectorAll('video')].some(activeVideo));
    if (dialogs.length>1) return null;
    if (dialogs.length) scope=dialogs[0];
    const slides=[...scope.querySelectorAll('video')].filter(el=>el.closest?.('[data-e2e="feed-active-video"]'));
    if (slides.length) {
      const active=slides.filter(activeVideo);
      if (active.length!==1) return null;
      scope=active[0].closest('[data-e2e="feed-active-video"]');
    }
  }
  const candidates = notePage || layer ? [scope] : [...scope.querySelectorAll(selector)];
  const roots = (currentSite ? candidates.filter(activeVideo).map(el => el.parentElement) : candidates).filter(el => el && el.getBoundingClientRect().width > 120 && el.checkVisibility({ checkVisibilityCSS:true, checkOpacity:true }));
  if (roots.length !== 1) return null;
  const media = [...roots[0].querySelectorAll("video, bwp-video")].filter(activeVideo);
  const video = media[0];
  const ready = video && (video.readyState >= 2 || video === boundVideo && video.readyState >= 1);
  const stream=notePage && !video?.currentSrc && video?.srcObject;
  const timed=Number.isFinite(video?.duration) && video.duration>0;
  const eligible=stream ? stream.active && stream.getVideoTracks?.().length===1 && video.closest('.note-detail-mask[note-id]') : timed;
  return media.length===1 && ready && eligible ? {player:roots[0],video,stream,source:(currentSite || notePage) ? video.currentSrc : undefined} : null;
}
