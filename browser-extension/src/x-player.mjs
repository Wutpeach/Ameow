// X renders several players in a post and retains hidden slides in its viewer.
// Keep all DOM references in the extension world. Only a public permalink and
// finite playback facts cross into the worker, never a media URL or page text.
export const xHost = host => host==='x.com' || host==='twitter.com';
export function xPost(value, origin) {
  let u;
  try { u=new URL(value,origin); } catch { return null; }
  if (!xHost(u.hostname) || u.protocol!=='https:' || u.port || u.username || u.password) return null;
  const m=u.pathname.match(/^\/([a-zA-Z0-9_]{1,15})\/status\/([1-9]\d{0,19})(?:\/video\/([1-4]))?\/?$/);
  if (!m || BigInt(m[2])>18446744073709551615n) return null;
  return {user:m[1],id:m[2],index:Number(m[3]||0)};
}
export function xTarget(page, evidence) {
  const p=xPost(evidence?.url);
  if (!p?.index || !evidence.bound || evidence.count!==1 || evidence.ad || evidence.live ||
      !Number.isFinite(evidence.duration) || evidence.duration<=0 || !xHost(page.hostname) ||
      page.protocol!=='https:' || page.port || page.username || page.password) return null;
  const url=page.origin+'/'+p.user+'/status/'+p.id+'/video/'+p.index;
  if (url!==evidence.url) return null;
  return {key:'x:'+p.id+':'+p.index,url,duration:evidence.duration};
}
const article='article,[data-testid="tweet"]';
const quote='[data-testid="quoteTweet"],div[role="link"]';
const blocked='[data-testid="placementTracking"],[data-testid="promotedIndicator"],[data-testid="ad"],[data-testid="liveBroadcast"],[data-is-ad="true"],[data-ad-playing="true"],[data-is-live="true"],[data-live="true"],a[href*="/i/broadcasts/"]';
function ownerOf(node) {
  const post=node.closest(article);
  const nested=node.closest(quote);
  return nested && post?.contains(nested) ? nested : post;
}
function permalink(owner,page) {
  const links=[...owner.querySelectorAll('a[href*="/status/"]')].filter(a=>ownerOf(a)===owner);
  const dated=links.filter(a=>a.querySelector('time'));
  const direct=xPost(page.href);
  const parsed=(dated.length?dated:links).map(a=>xPost(a.getAttribute('href'),page.origin));
  if (dated.length && parsed.some(p=>!p || p.index)) return null;
  const posts=parsed.filter(p=>p && !p.index);
  const post=posts[0];
  if (!post || posts.some(p=>p.id!==post.id || p.user.toLowerCase()!==post.user.toLowerCase())) return null;
  // A detail header can omit <time>. Never infer a timeline card from page URL alone.
  if (!dated.length && (direct?.id!==post.id || direct.user.toLowerCase()!==post.user.toLowerCase())) return null;
  return post;
}
function posterId(value) {
  try {
    const u=new URL(value);
    if (u.origin==='https://pbs.twimg.com' && !u.username && !u.password) return u.pathname.match(/^\/(?:ext_tw_video_thumb|amplify_video_thumb)\/(\d+)\//)?.[1];
  } catch { /* Not a native X video poster. */ }
}
function mediaId(node) {
  const id=posterId(node.poster);
  if (id) return id;
  const selector='[data-testid="videoPlayer"],[data-testid="videoComponent"]';
  for(let player=node.closest(selector);player;player=player.parentElement?.closest(selector)) {
    if (player.querySelectorAll('video,.ameow-x-slot').length!==1) return null;
    const ids=new Set([...player.querySelectorAll('img')].map(img=>posterId(img.currentSrc || img.src)).filter(Boolean));
    if (ids.size) return ids.size===1 ? [...ids][0] : null;
  }
  return null;
}
function eligible(node) {
  if (!node.isConnected || node.closest('[aria-hidden="true"],[inert],[data-preload="true"],[data-preloaded="true"]') || !node.checkVisibility({checkVisibilityCSS:true,checkOpacity:true})) return false;
  const r=node.getBoundingClientRect();
  return Math.min(innerWidth,r.right)-Math.max(0,r.left)>120 && Math.min(innerHeight,r.bottom)-Math.max(0,r.top)>60;
}
function identify(video,anchor,viewer,page) {
  // Resolve the pointed player before rejecting ads so another post never wins by default.
  if (anchor.closest(blocked)) return null;
  const owner=ownerOf(anchor);
  const direct=xPost(page.href);
  const enlarged=viewer && !owner;
  if (viewer && owner && direct?.index) return null; // sidebar or a reply, never the slide
  if (!owner && !enlarged) return null;
  const box=enlarged ? viewer : owner;
  const outer=anchor.closest(article) || box;
  if (outer.closest(blocked) || outer.querySelector(blocked) || outer.querySelector('[aria-label="Ad"],[aria-label="Promoted"],[aria-label="广告"]')) return null;
  if ([...outer.querySelectorAll('span')].some(s=>!s.childElementCount && /^(Ad|Promoted|广告|推广)$/.test(s.textContent.trim()))) return null;
  const post=enlarged ? direct : permalink(owner,page);
  if (!post || (enlarged && !post.index)) return null;
  if (enlarged) {
    const sidebar=viewer.querySelector(article);
    if (sidebar && permalink(sidebar,page)?.id!==post.id) return null;
  }
  const elements=[...box.querySelectorAll('video,.ameow-x-slot')].filter(el=>ownerOf(el)===owner);
  const slot=elements.indexOf(anchor);
  if (slot<0 || elements.length>4) return null;
  const group=anchor.closest('[role="group"]');
  if (elements.length>1 && !enlarged && (!group || !elements.every(el=>group.contains(el)))) return null;
  // TwitterIE indexes ALL attachments, including photographs. A mixed grid or
  // a recycled duplicate is unsafe to count as an array of videos.
  if ([...box.querySelectorAll('a[href*="/photo/"],img[src*="pbs.twimg.com/media/"],[data-testid="tweetPhoto"]')]
    .some(el=>ownerOf(el)===owner && !el.querySelector('video,.ameow-x-slot'))) return null;
  // In Peek the sibling thumbnail can remain at the original slot.
  const poster=mediaId(video) || (anchor!==video && mediaId(anchor));
  const ids=elements.map(el=>el===anchor ? poster : mediaId(el));
  if (ids.some(id=>!id) || new Set(ids).size!==ids.length) return null;
  let index=slot+1;
  if (enlarged) {
    if (elements.length>1 && (index!==post.index || elements.some(el=>el!==anchor && !el.closest('[aria-hidden="true"],[inert]') && eligible(el)))) return null;
    index=post.index;
  }
  const link=anchor.closest('a[href*="/video/"]');
  if (link) {
    const item=xPost(link.getAttribute('href'),page.origin);
    if (!item || item.id!==post.id || item.user.toLowerCase()!==post.user.toLowerCase() || !item.index) return null;
    if (!enlarged && elements.length===1) index=item.index;
    else if (item.index!==index) return null;
  } else if (!enlarged) {
    // A virtualized card can mount just one player while still linking other slides.
    for (const a of box.querySelectorAll('a[href*="/video/"]')) {
      if (ownerOf(a)!==owner) continue;
      const item=xPost(a.getAttribute('href'),page.origin);
      if (item?.id===post.id && item.index>elements.length) return null;
    }
  }
  if (!viewer && direct?.index) return null;
  const url=page.origin+'/'+post.user+'/status/'+post.id+'/video/'+index;
  return {url,poster:ids[slot]};
}
export class XPlayers {
  constructor() { this.seen=new WeakMap(); }
  select(tools) {
    const page=new URL(location.href);
    if (document.hidden || !xHost(page.hostname) || page.protocol!=='https:' || page.port ||
        !(/^\/(?:[a-zA-Z0-9_]{1,15}(?:\/(?:media|with_replies|likes))?)?\/?$/.test(page.pathname) || xPost(page.href)) ||
        /^\/(?:messages|notifications|settings|chat|i|compose|login|account)(?:\/|$)/i.test(page.pathname)) return null;
    const peek=tools.dialog && tools.placeholder?.isConnected;
    const dialogs=[...document.querySelectorAll('[role="dialog"],dialog[open]')].filter(el=>!el.matches('.ameow-peek') && eligible(el));
    if (dialogs.length>1) return null;
    const viewer=dialogs[0];
    const players=peek ? [tools.video] : [...(viewer||document).querySelectorAll('video')].filter(eligible);
    if (peek && (!tools.video?.isConnected || !tools.dialog.contains(tools.video) || (viewer && !viewer.contains(tools.placeholder)))) return null;
    const locked=tools.qualityMenu?.hidden===false || tools.pending;
    if (locked && (!players.includes(tools.video) || tools.video.currentSrc!==tools.boundSource)) return null;
    const hovered=locked ? [tools.video] : players.filter(v=>v.parentElement.matches(':hover'));
    const pointed=hovered.length ? hovered : players.filter(v=>v.parentElement.contains(document.activeElement));
    const playing=players.filter(v=>!v.paused && !v.ended);
    const active=pointed.length ? pointed : playing.length ? playing : players;
    if (active.length!==1) return null;
    const video=active[0],anchor=peek ? tools.placeholder : video;
    const alreadyBound=tools.binding && tools.video===video && tools.boundSource===video.currentSrc;
    if (!video.currentSrc || video.srcObject || video.readyState<(alreadyBound?1:2) || !Number.isFinite(video.duration) || video.duration<=0) return null;
    const item=identify(video,anchor,viewer,page);
    if (!item || locked && item.url!==tools.binding?.url) return null;
    const source=video.currentSrc,previous=this.seen.get(video);
    if (previous && previous.url!==item.url && (previous.source===source || previous.poster===item.poster)) return null;
    if (previous && previous.url===item.url && previous.poster!==item.poster) return null;
    this.seen.set(video,{...item,source});
    const evidence={url:item.url,count:1,bound:true,duration:video.duration};
    const target=xTarget(page,evidence);
    return target ? {video,player:video.parentElement,source,target,evidence} : null;
  }
}
