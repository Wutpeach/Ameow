// Keep the player, its source and surrounding page data in the isolated world.
export const pinterestHost = host => host === 'www.pinterest.com';
const pinPath = /^\/pin\/([1-9]\d{0,23})\/?$/;
const feedPath = /^\/(?:search\/pins\/?)?$/;
const card = '[data-test-id="pin"],[data-test-id="pinWrapper"],[data-grid-item]';
const detail = '[data-test-id="pin-closeup"],[data-test-id="closeup-container"],[data-test-id="closeup-body"],[data-test-id="pin-closeup-content"],[data-test-id="closeup-visual-container"],[data-test-id="pin-closeup-video"]';
const secondary = card + ',[data-test-id="related-pins"],[data-test-id="more-like-this"],[data-test-id="comments"],[data-recommendation="true"],[data-recommended="true"]';
const hidden = '[aria-hidden="true"],[inert],[hidden],[data-preload="true"],[data-preloaded="true"]';
const blocked = '[data-is-ad="true"],[data-promoted="true"],[data-live="true"],[data-test-id="promoted-pin"],[data-test-id="ad-label"],[data-test-id="carousel"]';

function validPage(page) {
  return pinterestHost(page.hostname) && page.protocol === 'https:' && !page.port &&
    !page.username && !page.password && !page.hash && (pinPath.test(page.pathname) || feedPath.test(page.pathname));
}

export function pinterestTarget(page,evidence) {
  if (!validPage(page) || evidence?.bound !== true || evidence.count !== 1 || evidence.ad || evidence.live ||
      !Number.isFinite(evidence.duration) || evidence.duration <= 0 || typeof evidence.id !== 'string' ||
      !/^[1-9]\d{0,23}$/.test(evidence.id)) return null;
  const direct = pinPath.exec(page.pathname)?.[1];
  if (direct && direct !== evidence.id) return null;
  return {key:'pinterest:'+evidence.id,url:page.origin+'/pin/'+evidence.id+'/',duration:evidence.duration};
}

function visible(el) {
  if (!el.isConnected || el.closest(hidden) ||
      !el.checkVisibility({checkVisibilityCSS:true,checkOpacity:true})) return false;
  const r = el.getBoundingClientRect();
  return Math.min(innerWidth,r.right)>Math.max(0,r.left) && Math.min(innerHeight,r.bottom)>Math.max(0,r.top);
}

function mainRegion(node) {
  if (node.closest(secondary)) return null;
  let region = node.closest(detail);
  for (let parent = region?.parentElement?.closest(detail); parent; parent = parent.parentElement?.closest(detail)) region = parent;
  return region;
}

function ownerId(anchor,video,page,direct) {
  // Peek moves the player (sometimes the visual region itself) out of the closeup.
  const roots = direct ? new Set([mainRegion(anchor),mainRegion(video)].filter(Boolean)) :
    new Set([anchor.closest(card) || anchor.closest(detail) || anchor.closest('[data-pin-id],a[href*="/pin/"]')].filter(Boolean));
  if (!roots.size || anchor.closest(blocked) || video.closest(blocked)) return null;
  const ids = new Set(direct ? [direct] : []);
  const links = [];
  for (const root of roots) {
    // A closeup can contain a second grid. Ignore its links and ad labels.
    const relevant = node => !direct || (!node.closest(hidden) && mainRegion(node) === root);
    if (direct) {
      if ([...root.querySelectorAll(blocked)].some(relevant)) return null;
    } else if (root.querySelector(blocked) || root.querySelectorAll('video,.ameow-pin-slot').length !== 1) return null;
    links.push(...[...root.querySelectorAll('a[href*="/pin/"]')].filter(relevant));
  }
  for (const start of new Set([anchor,video])) {
    for (let node = start; node; node = node.parentElement) {
      const id = node.getAttribute('data-pin-id');
      if (id !== null) ids.add(id);
    }
    const enclosing = start.closest('a[href*="/pin/"]');
    if (enclosing) links.push(enclosing);
  }
  for (const link of links) {
    let url;
    try { url = new URL(link.getAttribute('href'),page); } catch { return null; }
    if (!validPage(url) || !pinPath.test(url.pathname)) return null;
    ids.add(pinPath.exec(url.pathname)[1]);
  }
  return ids.size === 1 ? [...ids][0] : null;
}

export class PinterestPlayers {
  slotClass = 'ameow-pin-slot';
  // Popup probes can be reinjected while the same player is changing works.
  constructor() { this.seen = globalThis.ameowPinBindings ??= new WeakMap(); }
  select(tools, {popup=false}={}) {
    const page = new URL(location.href);
    const direct = pinPath.exec(page.pathname)?.[1];
    if (document.hidden || !validPage(page) || (!direct && !popup)) return null;
    const dialogs = [...document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"]')]
      .filter(node => node !== tools.dialog && visible(node));
    if (dialogs.length > 1) return null;
    const scope = dialogs[0] || document;
    let video, anchor;
    if (tools.dialog) {
      video = tools.video;
      anchor = tools.placeholder;
      if (!direct || !anchor?.isConnected || anchor.closest(secondary) || anchor.closest(hidden) ||
          !scope.contains(anchor) || !tools.dialog.contains(video) || !visible(video) ||
          video.currentSrc !== tools.boundSource) return null;
      if ([...scope.querySelectorAll('video')].some(node=>node!==video && mainRegion(node) && visible(node))) return null;
    } else {
      let players = [...scope.querySelectorAll('video')].filter(visible);
      if (direct) {
        players = players.filter(mainRegion);
      } else {
        const focused = players.filter(node => node.parentElement.matches(':hover,:focus-within'));
        const playing = players.filter(node => !node.paused && !node.ended);
        players = focused.length ? focused : playing.length ? playing : players;
      }
      if (players.length !== 1) return null;
      video = anchor = players[0];
      if ((tools.qualityMenu?.hidden===false || tools.pending) &&
          (video!==tools.video || video.currentSrc!==tools.boundSource)) return null;
    }
    const source = video.currentSrc;
    if (!source || video.srcObject || video.error || !video.videoWidth || !video.videoHeight ||
        video.readyState < (tools.video === video && tools.boundSource === source ? 1 : 2)) return null;
    const id = ownerId(anchor,video,page,direct);
    const evidence = {id,count:1,bound:true,duration:video.duration,page_url:page.origin+page.pathname};
    const target = pinterestTarget(page,evidence);
    if (!target || (tools.dialog && target.key !== tools.binding?.key)) return null;
    const previous = this.seen.get(video);
    // A recycled element can change its source and its owner in either order.
    // Keep the last confirmed pair until both sides have changed together.
    if (previous && (previous.id === id) !== (previous.source === source)) return null;
    this.seen.set(video,{id,source});
    return {video,player:video.parentElement,source,target,evidence};
  }
}
