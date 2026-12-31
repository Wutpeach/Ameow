// Keep the player, its source and surrounding page data in the isolated world.
export const pinterestHost = host => host === 'www.pinterest.com';
const pinPath = /^\/pin\/([1-9]\d{0,23})\/?$/;
const feedPath = /^\/(?:search\/pins\/?)?$/;
const card = '[data-test-id="pin"],[data-test-id="pinWrapper"],[data-grid-item]';
const detail = '[data-test-id="pin-closeup"],[data-test-id="closeup-container"],[data-test-id="closeup-body"],[data-test-id="pin-closeup-content"],[data-test-id="closeup-visual-container"],[data-test-id="pin-closeup-video"]';
const secondary = '[data-test-id="pin"],[data-test-id="pinWrapper"],[data-test-id="related-pins"],[data-test-id="more-like-this"],[data-test-id="comments"],[data-recommendation="true"],[data-recommended="true"]';
const hidden = '[aria-hidden="true"],[inert],[hidden],[data-preload="true"],[data-preloaded="true"]';
const blocked = '[data-is-ad="true"],[data-promoted="true"],[data-live="true"],[data-test-id="promoted-pin"],[data-test-id="ad-label"]';

const rail = '[data-test-id="css-carousel-scroller"]';
const active = '[data-test-id="closeup-carousel-active-slide"]';
const carousel = rail+','+active+',[data-test-id="carousel"]';
const itemId = /^[1-9]\d{0,31}:[1-9]\d{0,31}$/;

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
  const target = {key:'pinterest:'+evidence.id,url:page.origin+'/pin/'+evidence.id+'/',duration:evidence.duration};
  if (evidence.item === undefined) return target;
  const {item,generation} = evidence;
  if (!direct || typeof item !== 'string' || !itemId.test(item) || !Number.isSafeInteger(generation) || generation<1) return null;
  return {...target,item,key:target.key+':'+item+':'+generation};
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
  const grid = node.closest('[data-grid-item]');
  if (!grid) return region;
  // The primary closeup itself occupies a grid cell. Nested cards do not own it.
  const body = node.closest('[data-test-id="closeup-body"]');
  if (!body || !grid.contains(body) || grid.parentElement?.closest('[data-grid-item]')) return null;
  const images = grid.querySelectorAll('[id^="closeup-image-container-"]');
  if (images.length && (images.length!==1 || !images[0].contains(node))) return null;
  return grid;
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
    const relevant = node => !direct || (!node.closest(hidden) && !node.closest(secondary) &&
      (root.matches?.('[data-grid-item]') ? node.closest('[data-grid-item]')===root : mainRegion(node)===root));
    if (direct) {
      for (const node of root.querySelectorAll('[id^="closeup-image-container-"],[data-pin-id]')) {
        if (!relevant(node)) continue;
        if (node.id?.startsWith('closeup-image-container-')) ids.add(node.id.slice('closeup-image-container-'.length));
        if (node.hasAttribute('data-pin-id')) ids.add(node.dataset.pinId);
      }
      if ([...root.querySelectorAll(blocked)].some(relevant)) return null;
    } else if (root.querySelector(blocked+','+carousel) || root.querySelectorAll('video,.ameow-pin-slot').length !== 1) return null;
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

const one = (root,selector) => {
  const nodes = root.querySelectorAll(selector);
  return nodes.length===1 ? nodes[0] : null;
};
function exposed(video) {
  if (!visible(video)) return false;
  const r = video.getBoundingClientRect();
  return document.elementsFromPoint(r.x+r.width/2,r.y+r.height/2).includes(video);
}
function primaryCarousel(root) {
  if (!root) return null;
  const image = one(root,'[id^="closeup-image-container-"]');
  return [...root.querySelectorAll(carousel)].find(node=>
    (!image || image.contains(node)) && !node.closest(secondary) && (node.closest('[data-grid-item]') || root)===root);
}
function foreground(root,id) {
  const image = one(root,'[id^="closeup-image-container-"]');
  const track = image && one(image,rail), mark = track && one(track,active);
  if (!image || image.id!=='closeup-image-container-'+id || !image.matches('[data-test-id="closeup-image"]') ||
      !image.closest('[data-test-id="closeup-media-container"]') ||
      !track || !mark || !image.contains(track) || !track.contains(mark) || !image.closest('[data-test-id="closeup-body"]') ||
      image.closest(secondary) || image.querySelector(secondary+','+blocked)) return null;
  const video = one(mark,'video');
  if (!video?.matches('[data-test-id="web-video-player"]') || !exposed(video) || mainRegion(video)!==root ||
      video.readyState<2 || video.srcObject || video.error || !video.videoWidth || !video.videoHeight ||
      !Number.isFinite(video.duration) || video.duration<=0) return null;
  const source = video.getAttribute('src');
  if (!source?.startsWith('https://') || source.length>8192 || source!==video.currentSrc || !/\.mp4$/i.test(source.split(/[?#]/,1)[0])) return null;
  for (const other of image.querySelectorAll('video')) {
    if (other!==video && (exposed(other) || other.currentSrc===source || other.getAttribute('src')===source)) return null;
  }
  return {video,source,mark};
}

export async function matchPinterestItem(snapshot,id,source) {
  if (snapshot?.pin!==id || !Array.isArray(snapshot.items)) return null;
  const bytes = await crypto.subtle.digest('SHA-256',new TextEncoder().encode(source));
  const digest = Array.from(new Uint8Array(bytes),b=>b.toString(16).padStart(2,'0')).join('');
  const ids = new Set();
  let match = null;
  for (const {item,sha256,quality_options} of snapshot.items) {
    if (typeof item!=='string' || !itemId.test(item) || ids.has(item) || !Array.isArray(sha256) || !sha256.length || new Set(sha256).size!==sha256.length ||
        !sha256.every(hash=>typeof hash==='string' && /^[a-f0-9]{64}$/.test(hash))) return null;
    ids.add(item);
    if (sha256.includes(digest)) {
      if (match) return null;
      match = {item,quality_options};
    }
  }
  return match;
}

export class PinterestPlayers {
  slotClass = 'ameow-pin-slot';
  // Popup probes can be reinjected while the same player is changing works.
  constructor() { this.seen = globalThis.ameowPinBindings ??= new WeakMap(); }
  generation = 0;
  // A dismantled rail must never be mistaken for a single-video Pin.
  carousels = globalThis.ameowCarouselPins ??= new Set();
  reset() {
    this.events?.abort();
    this.observer?.disconnect();
    this.observer = null;
    if (this.cache?.pending) this.cache = null;
    this.slide = null;
    this.generation++;
  }
  watch(tools,root,video) {
    const changed = () => {
      this.reset();
      if (tools.binding) tools.unbind();
      tools.onSitePlayer({});
    };
    this.events = new AbortController();
    for (const name of ['loadstart','emptied','error','abort']) video.addEventListener(name,changed,{signal:this.events.signal});
    this.observer = new MutationObserver(records=>{
      const relevant = 'video,source,a[href],'+carousel+','+blocked+','+secondary+',[data-pin-id],[id^="closeup-image-container-"]';
      if (!records.some(r=>{
        if (!root.contains(r.target)) return !root.isConnected || [...r.removedNodes].some(n=>n.contains(root));
        if (r.type==='childList') return [...r.addedNodes,...r.removedNodes].some(n=>
          n.nodeType===1 && (n.matches(relevant) || n.querySelector(relevant)));
        if (r.attributeName==='src') return r.target.matches('video,source');
        if (r.attributeName==='href') return r.target.matches('a');
        return r.target.contains(this.slide?.video) || r.target.matches(relevant) || r.target.querySelector('video');
      })) return;
      changed();
    });
    this.observer.observe(root,{subtree:true,childList:true,attributes:true,attributeFilter:[
      'src','href','id','data-test-id','data-pin-id','data-grid-item','aria-hidden','inert','hidden','data-preload',
      'data-preloaded','data-is-ad','data-live','data-promoted','data-recommended','data-recommendation']});
    for (let parent=root.parentElement; parent; parent=parent.parentElement) this.observer.observe(parent,{childList:true});
  }
  async identify(tools,slide) {
    const {id,source} = slide;
    if (this.cache?.id!==id) {
      clearTimeout(this.expiry);
      const cache = this.cache = {id,pending:true,read:tools.pinCandidates(id)};
      cache.read.then(()=>{
        cache.pending = false;
        if (this.cache===cache) this.expiry=setTimeout(()=>{ this.cache=null; },30000);
      },()=>{ if (this.cache===cache) this.cache=null; });
    }
    const snapshot = await this.cache.read;
    if (this.slide!==slide) return null;
    const match = await matchPinterestItem(snapshot,id,source);
    if (this.slide!==slide || tools.stopped) return null;
    return match;
  }
  resolveSlide(tools,slide,retry=false) {
    // One fresh read after a transient failure. The existing refresh rechecks the
    // visible player first. No timer, background polling or replay of a write.
    const failed = error=>{
      if (!retry && this.slide===slide && !['E_PAGE_DISABLED','E_PAGE_UNSUPPORTED','E_PAGE_TARGET'].includes(error?.message)) {
        slide.retryAt = performance.now()+5000;
      }
    };
    return this.identify(tools,slide).then(match=>{
      if (this.slide!==slide || tools.stopped) return;
      if (!match) return failed();
      slide.item = match.item;
      tools.onSitePlayer({});
    },failed);
  }
  carouselPlayer(tools,page,root,id,probe) {
    const current = foreground(root,id);
    if (!current || ownerId(current.video,current.video,page,id)!==id) return null;
    const {video,source,mark} = current;
    const evidence = {id,count:1,bound:true,duration:video.duration,page_url:page.origin+page.pathname};
    if (probe) return {evidence};
    const previous = this.slide;
    if (!previous || previous.id!==id || previous.video!==video || previous.source!==source || previous.mark!==mark) {
      this.reset();
      this.watch(tools,root,video);
      const slide = this.slide = {...current,id};
      this.resolveSlide(tools,slide);
      return null;
    }
    if (!previous.item) {
      if (previous.retryAt && performance.now()>=previous.retryAt) {
        delete previous.retryAt;
        this.cache = null;
        this.resolveSlide(tools,previous,true);
      }
      return null;
    }
    Object.assign(evidence,{item:previous.item,generation:this.generation});
    return {video,source,player:video.parentElement,evidence,target:pinterestTarget(page,evidence)};
  }
  select(tools, {popup=false,probe=false}={}) {
    const result = this.read(tools,popup,probe);
    if (!popup && !probe && this.slide?.item && !result?.target?.item) this.reset();
    return result;
  }
  read(tools,popup,probe) {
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
        const primary = new Set();
        players = players.filter(node=>{
          const root = mainRegion(node);
          if (root) primary.add(root);
          return root;
        });
        if (primary.size!==1) return null;
        const [root] = primary;
        const railNode = primaryCarousel(root);
        if (railNode) {
          // SPA navigation can update the route before replacing the old closeup.
          const image = one(root,'[id^="closeup-image-container-"]');
          if (!image || image.id!=='closeup-image-container-'+direct || !image.contains(railNode)) return null;
          this.carousels.add(direct);
          return popup ? null : this.carouselPlayer(tools,page,root,direct,probe);
        }
        if (this.carousels.has(direct)) return null;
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
    if (probe || anchor.closest(carousel) || tools.dialog && primaryCarousel(mainRegion(anchor))) return null;
    const source = video.currentSrc;
    if (!source || video.srcObject || video.error || !video.videoWidth || !video.videoHeight ||
        video.readyState < (tools.video === video && tools.boundSource === source ? 1 : 2)) return null;
    const id = ownerId(anchor,video,page,direct);
    const evidence = {id,count:1,bound:true,duration:video.duration,page_url:page.origin+page.pathname};
    const target = pinterestTarget(page,evidence);
    if (this.carousels.has(id) || !target || (tools.dialog && target.key !== tools.binding?.key)) return null;
    const previous = this.seen.get(video);
    // A recycled element can change its source and its owner in either order.
    // Keep the last confirmed pair until both sides have changed together.
    if (previous && (previous.id === id) !== (previous.source === source)) return null;
    this.seen.set(video,{id,source});
    return {video,player:video.parentElement,source,target,evidence};
  }
}
