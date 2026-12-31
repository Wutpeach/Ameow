import { qualityReason,qualityMenuLevels, qualitySize, clipRange, formatTime, artifactDelivery, audioStatus } from "./page-core.mjs";
import { mediaForPage, sitePlayers } from './player.mjs';
import styles from "./page-ui.css";
import cat from "../../assets/brand/tray/macos/ameow-menu-bar-white.svg";
import scissors from "./icons/scissors.svg";
import markerIn from "./icons/marker-range-in.svg";
import markerOut from "./icons/marker-range-out.svg";
import { normalizeAppearance, QUALITY_PRESETS, catAssetName } from './appearance.mjs';
import { catArt } from './cat-art.mjs';
import { createClassicCat, CLASSIC_DURATION, CLASSIC_TRACKS } from './classic-cat.mjs';

const english = (navigator.language || "").toLowerCase().startsWith("en");
const t = (zh, en) => english ? en : zh;
const icons = {
  subtitle: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="2" y="5" width="20" height="14" rx="3"/><path d="M6 11h3m4 0h5M6 15h6m4 0h2"/></svg>',
  audio: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 10v4m4.5-9v14M12 2v20m4.5-15v10M21 9v6"/></svg>',
  cover: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="3"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m5 20 9-9a2 2 0 0 1 3 0l4 4"/></svg>',
  select: scissors,
  markerIn, markerOut,
  marker: '<svg viewBox="0 0 24 24"><path d="M7 3h10a1 1 0 0 1 1 1v10l-6 6-6-6V4a1 1 0 0 1 1-1Z"/></svg>',
  focus: '<svg viewBox="0 0 24 24"><path d="M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5"/><path d="M9 9h6v6H9Z"/></svg>',
  whole: '<svg viewBox="0 0 24 24"><path d="M3 8V3h5m8 0h5v5M3 16v5h5m13-5v5h-5"/></svg>',
  keyboard: '<svg viewBox="0 0 24 24"><rect x="2" y="5" width="20" height="14" rx="2"/><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 12h.01M10 12h.01M14 12h.01M18 12h.01M7 16h10"/></svg>',
  download: cat,
  waiting: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg>',
  play: '<svg viewBox="0 0 24 24"><path d="m8 5 11 7-11 7Z"/></svg>',
  pause: '<svg viewBox="0 0 24 24"><path d="M8 5v14m8-14v14"/></svg>',
  check: '<svg viewBox="0 0 24 24"><path d="m5 12 4 4L19 6"/></svg>',
  receipt: '<svg class="queue-receipt" viewBox="0 0 18 18" aria-hidden="true"><circle cx="9" cy="9" r="8"/><path pathLength="1" d="M5.5 9.1 8 11.6 12.6 6.7"/></svg>',
  precision: '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="3"/><path class="precision-check" d="m5 8 2 2 4-4"/></svg>',
};
const errors = {
  E_SUBTITLE_UNSUPPORTED:t('请更新桌面应用后下载字幕。','Update Ameow to download subtitles.'),
  E_SUBTITLE_MISSING:t('没有可单独下载的字幕。','No separate subtitles available.'),
  E_SUBTITLE_SAVE:t('字幕未保存，请检查下载目录。','Could not save subtitles. Check the download folder.'),
  E_CURRENT_PAGE_UNSUPPORTED: "请更新桌面连接后再下载当前作品。",
  E_CURRENT_PAGE_UNAVAILABLE: "当前作品下载组件尚未就绪，请先在桌面完成连接。",
  E_PAGE_TOO_LARGE: "当前作品数据过大，未提交下载。",
  E_PAGE_REJECTED: "当前作品未受理，请检查可选组件或回到作品重新点击。",
  E_CLIP_UNSUPPORTED: "浏览器连接或桌面版本不支持此功能，请更新同一候选后重试。",
  E_CLIP_RANGE: "请设置有效的入点和出点，出点须晚于入点且不超出视频。",
  E_PAGE_TARGET: "当前播放目标已变化或无法准确对应，请回到单个点播视频。",
  E_PAGE_PENDING: t('已在提交，请稍候。','Already submitting. Please wait.'),
  E_PAGE_DISABLED: "页面工具已关闭，请从扩展重新启用。",
  E_NOT_RUNNING: "未连接到 Ameow，请启动桌面应用后重试。",
  E_REQUEST_REJECTED: "Ameow 未受理，请在桌面查看是否已有相同任务或正在退出。",
  E_APP_UPDATE_BUSY: "Ameow 正在更新或退出，请稍后重试。",
  E_QUALITY_UNAVAILABLE: t('画质不可用，请重新打开画质菜单。','Quality unavailable. Reopen the quality menu.'),
  E_QUALITY_MISMATCH: t('画质不符，未保存。','Resolution mismatch. File not saved.'),
  E_QUALITY_UNVERIFIED: t('无法核实画质，未保存。','Could not verify resolution. File not saved.'),
  E_QUALITY_UNSUPPORTED: "当前浏览器连接不支持选择画质，请更新桌面应用后重试。",
  E_AUDIO_UNSUPPORTED: t('请更新桌面应用后下载音频。','Update Ameow to download audio.'),
  E_COVER_UNSUPPORTED: "当前浏览器连接不支持下载封面，请更新桌面应用后重试。",
  E_COVER_MISSING: "当前视频没有可下载的封面。",
};
async function request(action, data = {}) {
  const reply = await chrome.runtime.sendMessage({ action, ...data });
  if (!reply?.ok) throw Error(reply?.error || "E_BRIDGE");
  return reply.value;
}
function shadow(host, html) {
  const root = host.attachShadow({ mode: "open" });
  const sheet = new CSSStyleSheet(); sheet.replaceSync(styles); root.adoptedStyleSheets = [sheet];
  // Markup is extension-owned; site strings are never interpreted as HTML.
  root.innerHTML = html;
  return root;
}
function iconButton(root, action, label, icon, className = "icon") {
  const button = document.createElement("button"); button.type = "button"; button.className = className;
  button.dataset.action = action; button.setAttribute("aria-label", label); button.innerHTML = icon; root.append(button);
  return button;
}
class PageVideoTools {
  constructor() {
    this.bindingEpoch=0; this.explicitCapture=false;
    this.binding = null; this.draft = { start_ms: null, end_ms: null }; this.precise = false; this.pending = false; this.stopped = false;
    this.motion = matchMedia("(prefers-reduced-motion: reduce)");
    this.catMotion = null; this.catEntryPlayed = false;
    this.catInput = 'pointer'; this.catPointerTarget = null;
    this.onMotion = () => { if (this.motion.matches) this.stopCatMotion(true); this.syncCatMotion(); };
    this.motion.addEventListener('change', this.onMotion);
    this.appearance = normalizeAppearance({theme:matchMedia('(prefers-color-scheme:dark)').matches ? 'dark' : 'light'});
    this.onAppearance = (changes, area) => { if (area === 'local' && changes.appearance) this.applyAppearance(changes.appearance.newValue); };
    chrome.storage?.onChanged?.addListener(this.onAppearance);
    void chrome.storage?.local?.get('appearance').then(value => { if (value.appearance) this.applyAppearance(value.appearance); }).catch(() => {});
    this.pinCandidates = id => request('page-pinterest',{id});
    this.onVisibility = () => {
      if (document.hidden) {
        if (this.sitePlayers?.slide) { this.sitePlayers.reset(); this.unbind(); }
        this.cancelHover();
        if (this.artifactTask && (this.artifactTask.poll || this.artifactTimer)) this.artifactTask.resume=true;
        this.stopArtifactPoll();
      }
      this.syncNativeFeedback(); this.syncCatMotion();
      if (!document.hidden) void this.refresh().then(()=>{
        if (this.artifactTask?.resume) void this.pollArtifact(this.artifactTask);
      });
    };
    document.addEventListener("visibilitychange", this.onVisibility);
    this.onEntryChange = event => {
      // Players also replace history state to track controls without changing the work.
      if (event.from?.url===location.href && event.navigationType==='replace') { void this.refresh(); return; }
      this.sitePlayers?.reset?.();
      if (this.binding) this.unbind();
      if (!document.hidden) void this.refresh();
    };
    this.sitePlayers=sitePlayers(location.hostname);
    if (this.sitePlayers) {
      this.onSitePlayer=event=>{
        if (event.target?.closest?.('ameow-page-tools,.ameow-peek')) return;
        if (event.type==='pointerover' && !event.target?.closest?.('article,[role="dialog"],[data-test-id="pin"],[data-grid-item],[data-pin-id]')) return;
        clearTimeout(this.siteTimer);
        this.siteTimer=setTimeout(()=>void this.refresh(),60);
      };
      for (const name of ['pointerover','play','loadeddata','emptied','scroll']) document.addEventListener(name,this.onSitePlayer,true);
    }
    if (this.sitePlayers || ['www.douyin.com','www.xiaohongshu.com','weibo.com','www.weibo.com'].includes(location.hostname)) globalThis.navigation?.addEventListener('currententrychange',this.onEntryChange);
    this.onResize = () => { if (this.dialog && !this.closing) this.fitPeek(); };
    window.addEventListener("resize", this.onResize);
    this.onStop = message => {
      if (message.action === 'page-stop') this.stop();
      if (message.action === 'quality-expired') this.readyQuality=null;
      if (message.action === 'quality-invalidated') {
        this.readyQuality=null;
        this.cancelHover(); this.qualityRead=null;
        if (this.qualityMenu?.hidden!==false) return;
        // Discard stale choices without hiding the current artifact's terminal feedback.
        if (message.reason==='task' && message.task_id && this.artifactTask?.task_id===message.task_id) {
          this.qualityMenu.querySelectorAll('[data-preset],.quality-more,.quality-heading').forEach(row=>row.remove());
          return;
        }
        if (message.reason!=='cookies') return this.closeQuality();
        if (this.pending) return;
        this.stopArtifactPoll(); this.artifactTask=null;
        this.optionsGeneration++;
        const retry=document.createElement('button');
        retry.type='button'; retry.setAttribute('role','menuitem');
        retry.textContent=t('会话已变化，重新读取画质','Session changed. Reload resolutions');
        retry.onclick=event=>{if(event.isTrusted){this.closeQuality();void this.openQuality(true,!event.detail)}};
        const focused=this.qualityMenu.contains(this.root.activeElement);
        this.qualityMenu.replaceChildren(retry);
        if (focused) retry.focus({preventScroll:true});
      }
    };
    chrome.runtime.onMessage.addListener(this.onStop);
    this.schedule();
  }
  schedule() {
    if (this.stopped) return;
    void this.refresh().finally(() => { if (!this.stopped) this.timer = setTimeout(() => this.schedule(), 800); });
  }
  async refresh() {
    if (document.hidden || this.refreshing) return;
    // A previous isolated world can outlive its extension during manual reload.
    if (!this.host) {
      const previous = document.querySelector('ameow-page-tools, ameow-peek-controls');
      if (previous) {
        previous.title = t('Ameow 已更新，请刷新此页以使用新工具。', 'Refresh this page to use the updated Ameow tools.');
        return;
      }
    }
    this.refreshing = true;
    try {
      const href=location.href, epoch=this.bindingEpoch;
      const select=()=>this.sitePlayers ? this.sitePlayers.select(this) : mediaForPage(this.video);
      const media = select();
      const target = media ? await request("page-binding") : null;
      if (this.stopped || epoch!==this.bindingEpoch) return;
      const after=media && target && select();
      if (href!==location.href || !media || !target || after?.video!==media.video || (this.sitePlayers && (after.target.url!==target.url || media.target.url!==target.url || target.item && (after.target.key!==target.key || media.target.key!==target.key))) || (media.source!==undefined && media.source!==media.video.currentSrc) ||
          (media.stream ? media.stream!==media.video.srcObject : Math.abs(target.duration-media.video.duration)>.5)) { this.unbind(); return; }
      if (this.binding?.key !== target.key || this.video !== media.video || this.player !== media.player || this.boundStream!==media.stream || this.boundSource!==media.source) {
        const changed = this.binding?.key !== target.key;
        this.unbind();
        if (changed) { this.draft = { start_ms: null, end_ms: null }; this.precise = false; }
        this.binding = target; this.video = media.video; this.player = media.player;
        this.boundStream=media.stream; this.boundSource=media.source; this.mount();
      } else {
        this.binding = target;
        if (this.host.parentNode!==this.player) this.player.append(this.host);
      }
      this.syncNativeFeedback();
    } catch (error) {
      this.unbind();
      if (error.message === "E_PAGE_DISABLED") this.stop();
    } finally { this.refreshing = false; }
  }
  mount() {
    this.host = document.createElement("ameow-page-tools");
    this.host.style.cssText = "position:absolute;top:10px;right:10px;z-index:2147483646;display:block;width:177px;height:36px;pointer-events:none";
    this.position = this.player.style.getPropertyValue("position");
    this.positionPriority = this.player.style.getPropertyPriority("position");
    this.positionChanged = getComputedStyle(this.player).position === "static";
    if (this.positionChanged) this.player.style.setProperty("position", "relative");
    this.player.append(this.host);
    this.root = shadow(this.host, '<div class="toolbar"><div class="capsule"></div><div class="feedback" role="status" aria-live="polite"></div></div>');
    this.toolbar = this.root.querySelector(".toolbar");
    this.toolbar.lang=english?'en':'zh';
    for (const event of ["click", "pointerdown"]) this.toolbar.addEventListener(event, e => e.stopPropagation());
    this.select = iconButton(this.toolbar, "peek", "切片", icons.select + '<span>切片</span>', "select");
    this.select.tabIndex = -1; this.select.inert = true;
    if (this.boundStream || this.binding?.item) {
      this.toolbar.dataset.unseekable='';
      this.select.disabled=true;
    }
    this.download = iconButton(this.toolbar, "download", "下载", '<span class="download-icon">' + cat + '</span>' + icons.receipt + '<span class="download-label">下载</span>', "download");
    this.download.title = "下载";
    this.applyAppearance(this.appearance);
    this.select.onclick = () => { this.closeQuality(); this.openPeek(); };
    this.download.onclick = event => { this.closeQuality(); void this.submit(null,undefined,event.isTrusted); };
    this.quality = iconButton(this.toolbar, "quality", t("选择画质、音频、封面或字幕", "Choose quality, audio, cover or subtitles"), '<span>' + t("画质", "Quality") + '</span><svg viewBox="0 0 24 24"><path d="m6 9 6 6 6-6"/></svg>', "quality");
    if (this.binding.item) this.quality.setAttribute('aria-label',t('选择画质','Choose quality'));
    this.quality.setAttribute("aria-expanded", "false");
    this.quality.setAttribute("aria-haspopup", "menu");
    this.quality.inert = true; this.quality.tabIndex = -1;
    this.quality.onclick = event => this.qualityMenu?.hidden === false ? this.closeQuality() : this.openQuality(event.isTrusted,event.detail===0);
    this.onEscape = event => {
      if (event.key!=='Escape' || this.qualityMenu?.hidden!==false) return;
      event.preventDefault();event.stopPropagation();this.closeQuality();this.quality.focus({preventScroll:true});
    };
    document.addEventListener('keydown',this.onEscape,true);
    this.onQualityOutside = event => { if (!event.composedPath().includes(this.host)) this.closeQuality(); };
    document.addEventListener("pointerdown", this.onQualityOutside, true);
    this.root.addEventListener("keydown", event => {
      this.catInput = 'keyboard'; queueMicrotask(() => this.syncCatMotion());
      if (event.key === "ArrowLeft" && event.target === this.download) { event.preventDefault(); this.quality.focus(); }
      if (event.key === "ArrowLeft" && event.target === this.quality && !this.select.disabled) { event.preventDefault(); this.select.focus(); }
      if (event.key === "ArrowRight" && event.target === this.select) { event.preventDefault(); this.quality.focus(); }
      if (event.key === "ArrowRight" && event.target === this.quality) { event.preventDefault(); this.download.focus(); }
      if (event.key === "ArrowDown" && event.target === this.quality) { event.preventDefault(); this.openQuality(event.isTrusted,true); this.qualityMenu?.querySelector("button")?.focus({preventScroll:true}); }
    });
    this.toolbar.addEventListener("mouseenter", () => this.wake());
    this.toolbar.addEventListener("mouseleave", () => { this.cancelHover(); this.rest(); });
    this.download.addEventListener('pointermove', event => {
      // A new player under a stationary pointer can fire pointerenter without intent.
      if (!event.isTrusted || event.pointerType!=='mouse' || event.buttons || this.hoverTimer || this.qualityRead ||
          this.pending || this.qualityMenu?.hidden===false || document.hidden) return;
      const source=this.video.currentSrc;
      this.hoverTimer=setTimeout(()=>{
        if (this.pending || this.download.disabled || this.dialog || this.qualityMenu?.hidden===false ||
            !this.toolbar.matches(':hover') || !this.toolbar.checkVisibility({checkVisibilityCSS:true,checkOpacity:true}) ||
            source!==this.video.currentSrc || !this.currentPlayer()) return;
        void this.readQuality(true).catch(()=>{});
      },250);
    });
    this.toolbar.addEventListener('pointerdown',()=>this.cancelHover());
    this.toolbar.addEventListener('wheel',()=>this.cancelHover(),{passive:true});
    this.toolbar.addEventListener("focusin", () => this.wake());
    this.toolbar.addEventListener("focusout", () => queueMicrotask(() => this.rest()));
    for (const button of [this.download, this.select, this.quality]) {
      button.addEventListener('pointerenter', () => { this.catInput='pointer'; this.catPointerTarget=button; this.wake(); this.syncCatMotion(); });
      button.addEventListener('pointerleave', () => { if (this.catPointerTarget===button) this.catPointerTarget=null; this.syncCatMotion(); });
      button.addEventListener('pointermove', () => { if (this.catInput!=='pointer') { this.catInput='pointer'; this.catPointerTarget=button; this.syncCatMotion(); } });
      button.addEventListener('focus', () => { if (button.matches(':focus-visible')) this.catInput='keyboard'; this.wake(); queueMicrotask(() => this.syncCatMotion()); });
      button.addEventListener('blur', () => queueMicrotask(() => this.syncCatMotion()));
    }
    for (const event of ['transitionend','transitioncancel']) this.toolbar.addEventListener(event, e => {
      if (e.target===this.toolbar && e.propertyName==='width') this.syncCatMotion();
    });
    this.catStateObserver = new MutationObserver(() => this.syncCatMotion());
    this.catStateObserver.observe(this.toolbar,{attributes:true,attributeFilter:['data-status','data-expanded']});
    this.catStateObserver.observe(this.download,{attributes:true,attributeFilter:['disabled']});
    this.catStateObserver.observe(this.root.querySelector('.feedback'),{childList:true,characterData:true,subtree:true});
    this.intersection = new IntersectionObserver(entries => {
      this.host.style.visibility = entries[0].isIntersecting ? "" : "hidden"; this.syncNativeFeedback(); this.syncCatMotion();
    });
    this.feedbackObserver = new MutationObserver(() => this.syncNativeFeedback());
    this.feedbackObserver.observe(this.player, { childList:true, subtree:true });
    this.visibilityObserver = new MutationObserver(() => this.syncNativeFeedback());
    for (let node = this.host; node; node = node.parentElement) {
      this.visibilityObserver.observe(node, { attributes:true, attributeFilter:["style","class","hidden"] });
    }
    this.visibilityObserver.observe(this.toolbar, { attributes:true, attributeFilter:["style","class","hidden"] });
    this.sizeObserver=new ResizeObserver(([entry])=>{
      const {width,height}=entry.contentRect;
      this.toolbar?.toggleAttribute('data-small',width<480 || height<260);
    });
    this.sizeObserver.observe(this.player);
    this.intersection.observe(this.player); this.rest();
  }
  restoreNativeFeedback() {
    const saved = this.nativeFeedback;
    if (!saved) return;
    this.nativeFeedback = null;
    if (saved.value) saved.button.style.setProperty("visibility", saved.value, saved.priority);
    else saved.button.style.removeProperty("visibility");
  }
  syncNativeFeedback() {
    // Bilibili's player-owned feedback button was confirmed on the live VOD DOM.
    // YouTube's sampled player had no confirmed feedback target; leave it unchanged.
    const buttons = location.hostname === "www.bilibili.com"
      ? this.player?.querySelectorAll(".bpx-player-top-issue") : null;
    const button = buttons?.length === 1 ? buttons[0] : null;
    const visible = !document.hidden && !this.dialog && this.host?.isConnected &&
      this.toolbar?.checkVisibility({ checkVisibilityCSS:true, checkOpacity:true });
    if (this.nativeFeedback && (!visible || button !== this.nativeFeedback.button)) this.restoreNativeFeedback();
    if (visible && button && !this.nativeFeedback) {
      this.nativeFeedback = { button, value:button.style.getPropertyValue("visibility"), priority:button.style.getPropertyPriority("visibility") };
      button.style.setProperty("visibility", "hidden", "important");
    }
  }
  held() { return this.toolbar?.matches(":hover") || this.qualityMenu?.hidden === false || Boolean(this.root?.activeElement); }
  wake() {
    clearTimeout(this.collapseTimer); clearTimeout(this.dimTimer);
    this.toolbar.removeAttribute("data-dim"); this.toolbar.setAttribute("data-expanded", "");
    this.select.inert = false; this.select.tabIndex = 0;
    if (this.quality) { this.quality.inert = false; this.quality.tabIndex = 0; }
  }
  rest() {
    if (this.held()) return;
    clearTimeout(this.collapseTimer);
    this.collapseTimer = setTimeout(() => {
      if (this.held()) return;
      this.toolbar?.removeAttribute("data-expanded");
      if (this.select) { this.select.inert = true; this.select.tabIndex = -1; }
      if (this.quality) { this.quality.inert = true; this.quality.tabIndex = -1; }
      clearTimeout(this.dimTimer);
      this.dimTimer = setTimeout(() => { if (!this.held() && !this.pending) this.toolbar?.setAttribute("data-dim", ""); }, 2850);
    }, 150);
  }
  applyAppearance(value) {
    this.appearance = normalizeAppearance(value, this.appearance);
    if (this.host) this.host.dataset.theme = this.appearance.theme;
    if (this.controls) this.controls.host.dataset.theme = this.appearance.theme;
    if (this.download) this.renderCat();
  }
  renderCat() {
    const family = ['milk','ginger','soot','huajuan','waipi','jojo','huoguo'].includes(this.appearance.cat_appearance) ? 'crayon' : 'classic';
    const art = this.download.querySelector('.download-icon'), key=catAssetName(this.appearance);
    const existing = family==='classic' ? art.querySelector('.classic-cat') : art.querySelector('img');
    if (art.dataset.catKey===key && existing) return;
    const progress = this.catMotion?.mode==='play' ? (this.catMotion.animations[0].currentTime || 0)/this.catMotion.duration : null;
    this.stopCatMotion(true);
    this.download.dataset.catFamily = family;
    if (family==='classic') art.replaceChildren(createClassicCat(this.appearance));
    else { const image=document.createElement('img'); image.src=catArt(this.appearance); image.alt=''; art.replaceChildren(image); }
    art.dataset.catKey=key;
    if (progress!==null && this.download.hasAttribute('data-cat-active') && this.catReady() && !this.motion.matches) this.playCatMotion(progress);
  }
  catReady() {
    return this.toolbar.hasAttribute('data-expanded') && !this.toolbar.getAnimations().some(
      animation => animation.transitionProperty === 'width' && animation.playState !== 'finished'
    );
  }
  syncCatMotion() {
    if (!this.download) return;
    const entered = this.catInput==='pointer' ? this.catPointerTarget===this.download :
      this.root.activeElement===this.download && this.download.matches(':focus-visible');
    if (!entered) this.catEntryPlayed = false;
    const available = entered && !this.pending && !this.download.disabled && !this.toolbar.hasAttribute('data-status') &&
      !this.root.querySelector('.feedback').textContent && this.qualityMenu?.hidden !== false &&
      !document.hidden && this.host.checkVisibility({checkVisibilityCSS:true});
    this.download.toggleAttribute('data-cat-active', available);
    if (!available || !this.toolbar.hasAttribute('data-expanded')) {
      if (entered) this.catEntryPlayed=true;
      this.stopCatMotion(document.hidden || this.toolbar.hasAttribute('data-status')); return;
    }
    if (this.catEntryPlayed) return;
    if (!this.catReady()) return;
    this.catEntryPlayed = true;
    if (this.motion.matches) return;
    this.playCatMotion();
  }
  playCatMotion(progress = null) {
    const art = this.download.querySelector('.download-icon');
    const crayon = this.download.dataset.catFamily === 'crayon';
    const frames = [
      {rotate:'0deg',offset:0},{rotate:'-10deg',offset:.1},{rotate:'1.6deg',offset:.22},
      {rotate:'0deg',offset:.29},{rotate:'0deg',offset:.67},{rotate:'10deg',offset:.78},
      {rotate:'-1.6deg',offset:.9},{rotate:'0deg',offset:.97},{rotate:'0deg',offset:1},
    ];
    const tracks = crayon ? [{element:art,property:'rotate',neutral:'0deg',frames}] :
      CLASSIC_TRACKS.map(track => ({...track,element:art.querySelector('[data-cat-part="'+track.part+'"]')}));
    const presented = tracks.map(track => getComputedStyle(track.element)[track.property]);
    this.stopCatMotion(true);
    const plans=tracks.map((track,i)=>({...track,frames:track.frames.map((frame,n)=>({easing:'cubic-bezier(.22,.8,.3,1)',...frame,
      ...(n===0 && progress===null ? {[track.property]:presented[i]} : {})}))}));
    this.runCatMotion(plans,crayon ? 1100 : CLASSIC_DURATION,'play',progress || 0);
  }
  runCatMotion(tracks,duration,mode,progress=0) {
    const animations=tracks.map(track=>track.element.animate(track.frames,{duration}));
    if (progress>0) for (const animation of animations) animation.currentTime=Math.min(progress,1)*duration;
    const group={tracks,animations,duration,mode}; this.catMotion=group;
    Promise.all(animations.map(animation=>animation.finished.catch(()=>{}))).then(()=>{if(this.catMotion===group)this.catMotion=null;});
  }
  stopCatMotion(immediate = false) {
    if (!this.catMotion) return;
    if (this.catMotion.mode==='reset' && !immediate && !this.motion.matches) return;
    const tracks=this.catMotion.tracks.map(track=>({...track,frames:[
      {[track.property]:getComputedStyle(track.element)[track.property],easing:'cubic-bezier(.16,1,.3,1)'},
      {[track.property]:track.neutral},
    ]}));
    for (const animation of this.catMotion.animations) animation.cancel();
    this.catMotion=null;
    if (!immediate && !this.motion.matches) this.runCatMotion(tracks,110,'reset');
  }
  cancelHover() {
    clearTimeout(this.hoverTimer);this.hoverTimer=null;
  }
  currentPlayer() {
    if (!this.binding || document.hidden) return false;
    const media=this.sitePlayers ? this.sitePlayers.select(this) : mediaForPage(this.video);
    return media?.video===this.video && media.player===this.player && media.source===this.boundSource &&
      media.stream===this.boundStream && (!this.sitePlayers || media.target.url===this.binding.url && (!this.binding.item || media.target.key===this.binding.key));
  }
  readQuality(prefetch=false) {
    const {key,url}=this.binding, epoch=this.bindingEpoch, source=this.video.currentSrc, href=location.href;
    const ready=this.readyQuality;
    if (ready && ready.url===url && ready.source===source && ready.href===href && Date.now()<ready.until && this.currentPlayer()) {
      return Promise.resolve(ready.options);
    }
    this.readyQuality=null;
    const previous=this.qualityRead;
    if (previous && previous.source===source && previous.url===url) return previous.promise;
    const generation=this.optionsGeneration=(this.optionsGeneration || 0)+1;
    const read=this.qualityRead={generation,source,url};
    let timer;
    read.promise=Promise.race([
      request('page-options',{key,url,generation,epoch,prefetch}),
      new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('E_TIMEOUT')),50000)})
    ]).then(options=>{
      if (this.qualityRead!==read || this.video.currentSrc!==source || !this.currentPlayer()) throw Error('E_PAGE_TARGET');
      // A single display summary, shorter than the native port's 20s idle deadline.
      if (options.warm && href===location.href) this.readyQuality={source,url,href,options,until:Date.now()+15000};
      return options;
    }).finally(()=>{
      clearTimeout(timer);
      if (this.qualityRead===read) this.qualityRead=null;
    });
    return read.promise;
  }
  async openQuality(trusted,keyboard=false) {
    if (!trusted || !this.binding || this.pending || this.download.disabled || this.qualityMenu?.hidden===false) return;
    this.wake();
    this.status("");
    this.cancelHover();
    const {key,url}=this.binding;
    const menu=document.createElement('div');
    this.qualityMenu?.remove(); this.qualityMenu=menu;
    menu.className='quality-menu'; menu.setAttribute('role','menu');
    // Video.js and XGPlayer clip their children. Keep the last menu item reachable.
    {
      const box=this.player.getBoundingClientRect();
      menu.style.maxHeight='min(440px, '+Math.max(60,Math.floor(Math.min(innerHeight,box.bottom)-box.top-62))+'px)';
      menu.style.maxWidth=Math.max(100,Math.floor(box.width-20))+'px';
    }
    menu.addEventListener('keydown',event=>{
      if (!['ArrowDown','ArrowUp','Home','End'].includes(event.key)) return;
      const rows=[...menu.querySelectorAll('button:enabled')];
      if (!rows.length) return;
      event.preventDefault();event.stopPropagation();
      const index=rows.indexOf(event.target)+(event.key==='ArrowDown'?1:-1);
      rows[event.key==='Home'?0:event.key==='End'?rows.length-1:(index+rows.length)%rows.length].focus();
    });
    menu.addEventListener('click',event=>event.stopPropagation());
    menu.addEventListener('pointerdown',event=>event.stopPropagation());
    menu.addEventListener('mouseenter',()=>this.wake());
    menu.addEventListener('mouseleave',()=>this.rest());
    const output=document.createElement('p'); output.setAttribute('role','status');
    menu.append(output);
    const epoch=this.bindingEpoch;
    let generation;
    const active=()=>epoch===this.bindingEpoch && this.binding?.url===url && this.qualityMenu===menu && !menu.hidden && generation===this.optionsGeneration && this.binding?.key===key;
    let catalogue;
    const add=(label,detail,choice)=>{
      const button=document.createElement('button'); button.type='button';button.setAttribute('role','menuitem');
      button.textContent=label;
      const info=document.createElement('small'); info.textContent=detail;button.append(info);
      button.dataset.preset=String(choice);
      button.onclick=event=>{
        if (!event.isTrusted || !active()) return;
        this.closeQuality();this.download.focus();void this.submit(null,choice,true,catalogue);
      };
      menu.insertBefore(button,output);return info;
    };
    const names={Highest:t('最高','Best'),Balanced:t('均衡','Balanced'),Saver:t('省流','Saver')};
    const help={Highest:t('最佳可用','Best available'),Balanced:t('最高 1080p','Up to 1080p'),Saver:t('最高 480p','Up to 480p')};
    // These actions stay in the same slots. Submission still verifies support.
    let artifactRequested=false;
    const addArtifact=(kind,title)=>{
      const row=document.createElement('button');
      row.type='button';row.dataset[kind]='';row.setAttribute('role','menuitem');
      row.innerHTML=icons[kind];row.append(title);
      row.onclick=event=>{
        if (!event.isTrusted || !active()) return;
        if (kind==='subtitle') return void this.openSubtitles(menu,active,{key,url,epoch,generation});
        artifactRequested=true;
        void this.submitArtifact(kind);
      };
      if (!this.binding.item) menu.insertBefore(row,output);
      return row;
    };
    const audio=addArtifact('audio',t('仅下载音频','Download audio only'));
    const cover=addArtifact('cover',t('下载封面','Download cover'));
    const subtitle=addArtifact('subtitle',t('下载字幕','Download subtitles'));
    this.root.append(menu); this.quality.setAttribute('aria-expanded','true'); this.syncCatMotion();
    if (keyboard) audio.focus({preventScroll:true});
    const timer=setTimeout(()=>{
      if (active() && menu.dataset.subtitles===undefined && !artifactRequested && !output.textContent)
        output.textContent=t('正在读取可用画质…','Checking resolutions…');
    },120);
    try {
      const reading=this.readQuality();
      generation=this.optionsGeneration;
      const options=await reading;
      if (!active()) return;
      if (menu.dataset.subtitles!==undefined) return;
      const focused=this.root.activeElement;
      if (!options.audio) audio.remove();
      if (!options.cover) cover.remove();
      if (!options.subtitles) subtitle.remove();
      catalogue=options.catalogue;
      if (!this.pending && !this.artifactTask && !artifactRequested) output.textContent='';
      const {all:levels,primary}=qualityMenuLevels(options.levels || []);
      const mixed=levels.some(l=>l.audio==='unknown') && levels.some(l=>l.audio && !['unknown','absent'].includes(l.audio));
      const strategies=QUALITY_PRESETS.filter(p=>options.quality?.includes(p));
      const heading=document.createElement('div');heading.className='quality-heading';
      heading.textContent=levels.length?t('本次指定','This download'):strategies.length?t('本次策略','This download'):t('点击猫头按默认画质下载','Click the cat for default quality');
      const hint=document.createElement('span');
      hint.textContent=levels.length?(mixed?t('音轨','Audio'):''):strategies.length?(qualityReason(options.reason,t) || t('仅支持策略','Presets only')):'';
      heading.append(hint); menu.insertBefore(heading,output);
      if (levels.length) {
        const showLevels = rows => {
          for (const row of rows) {
            const {width,height,short_edge:edge,audio}=row;
            const tag=mixed && edge===2160 && Math.max(width,height)>=3840?' · 4K':'';
            const sound=audio==='absent'?t('无音轨','No audio'):!audio || audio==='unknown'?t('未知','Unknown'):audio.toUpperCase();
            const info=add(edge+'p'+tag,mixed?sound:width+' × '+height,edge);
            const size=qualitySize(row);
            if (size) {
              const bytes=document.createElement('small');
              bytes.textContent=size;
              bytes.title=row.size_estimated?t('预计源文件大小','Estimated source size'):t('源文件大小','Source size');
              info.before(bytes);
              info.parentElement.classList.add('with-size');
            }
          }
        };
        showLevels(primary);
        if (levels.length>primary.length) {
          const more=document.createElement('button');
          more.type='button'; more.className='quality-more'; more.setAttribute('role','menuitem');
          more.textContent=t('更多画质','More resolutions');
          more.onclick=event=>{
            if (!event.isTrusted || !active()) return;
            menu.querySelectorAll('[data-preset]').forEach(button=>button.remove());
            more.remove(); showLevels(levels);
            menu.querySelector('[data-preset]')?.focus({preventScroll:true});
          };
          menu.insertBefore(more,output);
        }
      } else for (const preset of strategies) add(names[preset],help[preset],preset);
      if (!levels.length && strategies.length && ['timeout','failed'].includes(options.reason) && !output.textContent) {
        output.textContent=t('也可点击猫头按默认画质下载。','Click the cat to use default quality.');
      }
      if (this.pending) menu.querySelectorAll('button').forEach(button=>{button.disabled=true});
      if (keyboard && this.binding.item || (focused===audio || focused===cover || focused===subtitle) && !focused.isConnected) {
        (menu.querySelector('button:enabled') || this.quality).focus({preventScroll:true});
      }
      if (!artifactRequested && this.artifactTask?.key===key && options[this.artifactTask.kind]) void this.pollArtifact(this.artifactTask);
    } catch (error) {
      if (!active() || menu.dataset.subtitles!==undefined || this.pending || this.artifactTask || artifactRequested) return;
      if (['E_PAGE_TARGET','E_PAGE_DISABLED'].includes(error.message)) {this.closeQuality();return;}
      output.textContent=error.message==='E_TIMEOUT' ? t('读取超时，点击猫头按默认画质下载。','Timed out. Click the cat for default quality.') : t('未能读取画质，点击猫头按默认画质下载。','Could not read resolutions. Click the cat for default quality.');
    } finally {clearTimeout(timer)}
  }
  subtitleTarget(epoch,generation) {
    const media=this.sitePlayers ? this.sitePlayers.select(this) : mediaForPage(this.video);
    return !document.hidden && this.qualityMenu?.hidden===false && this.qualityMenu.dataset.subtitles!==undefined &&
      epoch===this.bindingEpoch && generation===this.optionsGeneration && media?.video===this.video &&
      media?.player===this.player && media?.source===this.boundSource && media?.stream===this.boundStream;
  }
  async openSubtitles(menu,active,target) {
    this.stopArtifactPoll(); this.artifactTask=null;
    menu.dataset.subtitles=''; menu.replaceChildren();
    const back=document.createElement('button');
    back.type='button';back.setAttribute('role','menuitem');
    back.textContent=t('‹ 返回画质菜单','‹ Back to quality');
    back.onclick=event=>{
      if (!event.isTrusted || !active()) return;
      this.closeQuality();void this.openQuality(true,!event.detail);
    };
    const status=document.createElement('p');status.setAttribute('role','status');
    status.textContent=t('正在读取字幕…','Checking subtitles…');
    menu.append(back,status);back.focus({preventScroll:true});
    const failure=error=>{
      if (!active()) return;
      if (['E_PAGE_TARGET','E_PAGE_DISABLED'].includes(error.message)) return this.closeQuality();
      status.textContent=errors[error.message] || t('字幕不可用或访问受限。','Subtitles unavailable or access restricted.');
    };
    try {
      const rows=await request('page-subtitles',target);
      if (!active()) return;
      status.textContent=rows.length?'':errors.E_SUBTITLE_MISSING;
      const names=new Intl.DisplayNames([english?'en':'zh'],{type:'language'});
      for (const {language,automatic} of rows) {
        const row=document.createElement('button'),kind=document.createElement('small');
        row.type='button';row.setAttribute('role','menuitem');row.lang=english?'en':'zh';
        row.title=language;
        try { row.textContent=names.of(language); } catch { row.textContent=language; }
        kind.textContent=automatic?t('自动','Auto'):t('人工','Manual');
        row.append(kind);menu.append(row);
        row.onclick=async event=>{
          if (!event.isTrusted || !active() || this.pending) return;
          const epoch=this.bindingEpoch;
          this.pending=true;this.quality.focus({preventScroll:true});
          menu.querySelectorAll('button').forEach(button=>button.disabled=true);
          status.textContent=t('正在保存字幕…','Saving subtitles…');menu.scrollTop=0;
          try {
            const format=await request('page-save-subtitle',{...target,language,automatic});
            if (active()) status.textContent=t('字幕已保存 · ','Subtitles saved · ')+format.toUpperCase();
          } catch (error) { failure(error); }
          finally {
            if (epoch===this.bindingEpoch) this.pending=false;
            if (active()) menu.querySelectorAll('button').forEach(button=>button.disabled=false);
          }
        };
      }
    } catch (error) { failure(error); }
  }
  async submitArtifact(kind) {
    const audio=kind==='audio';
    if (this.pending || !this.binding) return;
    this.stopArtifactPoll();
    this.artifactTask=null;
    const epoch=this.bindingEpoch;
    const bound = this.binding, menu = this.qualityMenu; this.pending = true;
    // Disabling the active row would drop focus out of the shadow root and lose Escape.
    if (menu?.contains(this.root.activeElement)) this.quality.focus({preventScroll:true});
    menu?.querySelectorAll('button').forEach(button => { button.disabled = true; });
    const output = menu?.querySelector('p'); if (output) output.textContent = audio ? t('正在提交音频…','Submitting audio…') : t('正在提交封面…', 'Submitting cover…');
    try {
      const accepted = await request('page-'+kind, {key:bound.key,url:bound.url,request_id:crypto.randomUUID()});
      if (this.binding?.key === bound.key && output?.isConnected) {
        output.textContent = audio ? t('音频已加入队列','Audio queued') : t('封面已加入队列', 'Cover added to queue');
        this.artifactTask = {kind,key:bound.key,task_id:accepted.task_id,checks:0};
        this.artifactTimer = setTimeout(() => void this.pollArtifact(this.artifactTask), 1200);
      }
    } catch (error) {
      if (this.binding?.key === bound.key && output?.isConnected) output.textContent = errors[error.message] || t('未确认受理，请检查桌面队列后重试。', 'Submission was not confirmed. Check the desktop queue and retry.');
    } finally {
      if (epoch===this.bindingEpoch) {
        this.pending=false;
        if (menu === this.qualityMenu) menu?.querySelectorAll('button').forEach(button => { button.disabled = false; });
      }
    }
  }
  async pollArtifact(task) {
    const menu=this.qualityMenu;
    if (!task || task!==this.artifactTask || task.key!==this.binding?.key || menu?.hidden!==false) return;
    task.resume=document.hidden;
    if (document.hidden) return;
    clearTimeout(this.artifactTimer);
    this.artifactTimer=null;
    const output=menu.querySelector('p');
    const poll=task.poll={};
    const current=()=>task.poll===poll && task===this.artifactTask && task.key===this.binding?.key &&
      menu===this.qualityMenu && !menu.hidden && output.isConnected && this.currentPlayer();
    try {
      const result = await request('page-task-status', {task_id:task.task_id,key:task.key});
      if (!current()) return;
      const state = artifactDelivery(result,task.kind);
      const messages = {
        running:t('正在下载封面…', 'Downloading cover…'), saved:t('封面已保存', 'Cover saved'),
        failed:t('封面下载失败，请在桌面查看原因后重试。', 'Cover download failed. Check the desktop queue and retry.'),
        missing:t('当前视频没有可下载的封面。', 'This video has no downloadable cover.'),
        cancelled:t('封面下载已取消', 'Cover download cancelled'),
        unverified:t('封面结果待确认，请查看桌面队列。', 'Cover output is unconfirmed. Check the desktop queue.'),
      };
      output.textContent = task.kind==='audio' ? audioStatus(state,t) : messages[state];
      output.title = state === 'saved' ? result.files.map(file => file.path).join(', ') : result.failure?.reason || result.message || '';
      if (state === 'running' && ++task.checks < 120) this.artifactTimer = setTimeout(() => void this.pollArtifact(task), 1500);
      else if (state === 'running') {
        this.stopArtifactPoll();
        output.textContent = t('任务仍在处理中，请在桌面查看进度。', 'The task is still running. Check the desktop queue.');
      } else task.poll=null;
    } catch {
      if (current()) output.textContent = t('已加入队列，暂时无法读取进度，请查看桌面队列。', 'Added to queue. Progress is unavailable; check the desktop queue.');
    }
  }
  stopArtifactPoll() {
    clearTimeout(this.artifactTimer);
    this.artifactTimer=null;
    if (this.artifactTask?.poll) {
      this.artifactTask.poll=null;
      const {task_id,key}=this.artifactTask;
      void request('page-stop-status',{task_id,key}).catch(()=>{});
    }
  }
  closeQuality() {
    this.stopArtifactPoll();
    if (this.qualityMenu) this.qualityMenu.hidden = true;
    this.quality?.setAttribute("aria-expanded", "false"); this.syncCatMotion(); this.rest();
  }
  async submit(clip, quality, trusted=false, catalogue) {
    if (this.pending || !this.binding || this.toolbar.dataset.status === "accepted") return;
    let range = null;
    try { if (clip !== null) range = clipRange(clip, this.video.duration); }
    catch (error) { this.status(errors[error.message]); return; }
    const currentPage=/^(douyin|xiaohongshu|weibo):/.test(this.binding.key) && clip===null;
    if ((currentPage || this.binding.key.startsWith('weibo-tv:') || this.sitePlayers || quality!==undefined) && !trusted) return;
    const epoch=this.bindingEpoch;
    const exact=typeof quality==='number';
    this.explicitCapture=currentPage;
    const bound = this.binding; this.pending = true; this.wake();
    this.toolbar.dataset.status = "pending"; this.download.disabled = true;
    if (this.submitButton) { this.submitButton.disabled = true; this.setSubmitStatus("pending"); }
    if (this.precisionButton) this.precisionButton.disabled = true;
    this.status(""); this.updateFields();
    try {
      await request("page-submit", { key: bound.key, url: bound.url, epoch, clip: range, ...(exact?{exact_short_edge:quality,catalogue}:quality===undefined?{}:{quality}), request_id: crypto.randomUUID() });
      if (this.bindingEpoch!==epoch || this.binding?.key !== bound.key || this.stopped) return;
      this.toolbar.dataset.status = "accepted";
      this.download.setAttribute("aria-label", "已加入队列");
      if (this.submitButton) this.setSubmitStatus("accepted");
      clearTimeout(this.ackTimer); this.ackTimer = setTimeout(() => {
        if (this.download) { this.download.disabled = false; this.download.setAttribute("aria-label", "下载"); }
        if (this.toolbar) delete this.toolbar.dataset.status;
        this.syncCatMotion();
        if (this.submitButton) this.setSubmitStatus();
        this.updateFields(); this.rest();
      }, clip === null ? 820 : 1600);
    } catch (error) {
      if (epoch===this.bindingEpoch && this.binding?.key === bound.key) { this.status(errors[error.message] || "连接未确认受理。请检查桌面队列后再重试。"); delete this.toolbar.dataset.status; }
    } finally {
      if (epoch===this.bindingEpoch) {
        this.explicitCapture=false;
        this.pending = false;
        if (this.download && this.toolbar.dataset.status !== "accepted") this.download.disabled = false;
        this.syncCatMotion();
        if (this.submitButton && this.submitButton.dataset.status !== "accepted") this.setSubmitStatus();
        this.updateFields(); this.rest();
      }
    }
  }
  status(text) {
    const output = this.controls?.querySelector(".status") || this.root?.querySelector(".feedback");
    if (output) output.textContent = text || "";
    if (output && !this.controls) {
      clearTimeout(this.feedbackTimer);
      if (text) this.feedbackTimer = setTimeout(() => { output.textContent = ""; }, 4500);
    }
    this.syncCatMotion();
  }
  openPeek() {
    if (this.boundStream || this.binding?.item) return;
    if (!this.binding || !this.player.isConnected) return;
    if (this.dialog || this.pending) return;
    this.status("");
    this.view = null;
    this.returnFocus = this.root.activeElement || document.activeElement;
    this.savedScroll = { left: window.scrollX, top: window.scrollY, behavior: "instant" };
    const from = this.player.getBoundingClientRect();
    this.sourceAspect = location.hostname === "www.xiaohongshu.com" && this.video.videoWidth > 0 && this.video.videoHeight > 0 ? this.video.videoWidth / this.video.videoHeight : from.width / from.height;
    this.placeholder = document.createElement("div");
    if (location.hostname==='www.douyin.com') this.placeholder.className='ameow-douyin-slot';
    if (this.sitePlayers) this.placeholder.className=this.sitePlayers.slotClass || 'ameow-x-slot';
    this.placeholder.style.cssText = "width:" + from.width + "px;height:" + from.height + "px;pointer-events:none";
    this.player.before(this.placeholder);
    this.savedStyle = this.player.getAttribute("style");
    this.savedControls = this.video.controls;
    this.savedOverflow = document.documentElement.style.getPropertyValue("overflow");
    this.savedOverflowPriority = document.documentElement.style.getPropertyPriority("overflow");
    document.documentElement.style.setProperty("overflow", "hidden", "important");
    this.dialog = document.createElement("dialog"); this.dialog.className = "ameow-peek";
    this.restoreNativeFeedback();
    this.dialog.setAttribute("aria-label", t("Ameow 选择片段", "Ameow select a clip"));
    this.stage = document.createElement("div"); this.stage.className = "ameow-peek-stage";
    this.dialog.append(this.stage); document.body.append(this.dialog);
    const playing = !this.video.paused;
    this.stage.append(this.player); this.player.classList.add("ameow-peek-player"); this.video.controls = false;
    const host = document.createElement("ameow-peek-controls"); this.dialog.append(host);
    host.dataset.theme = this.appearance.theme;
    this.controls = shadow(host, '<div class="controls"><div class="timeline"><div class="track"><div class="ticks" aria-hidden="true"></div><div class="rail"></div><div class="buffered" aria-hidden="true"></div><div class="band"></div><input type="range" min="0" step="0.001" aria-label="播放位置"><button type="button" class="handle in" role="slider" aria-label="拖动入点" aria-valuemin="0"></button><button type="button" class="handle out" role="slider" aria-label="拖动出点" aria-valuemin="0"></button><div class="playhead" aria-hidden="true"></div><button type="button" class="range-body" role="slider" aria-label="平移选区" aria-valuemin="0" hidden></button><output class="time-bubble" id="marker-time" role="tooltip" hidden></output></div><div class="track-times"><span class="time"></span><span class="buffering" role="status"></span><span class="duration" aria-live="polite"></span></div></div><div class="control-row"><div class="tools"></div><div class="actions"></div></div><p class="status" role="status" aria-live="polite"></p></div>');
    for (const event of ["click", "pointerdown"]) this.controls.addEventListener(event, e => e.stopPropagation());
    const tools = this.controls.querySelector(".tools"), actions = this.controls.querySelector(".actions");
    const tool = (root, action, label, svg, className = "icon") => {
      const button = iconButton(root, action, label, svg, className); button.dataset.tip = label; return button;
    };
    this.playButton = tool(tools, "play", t("播放", "Play"), icons.play);
    this.playButton.onclick = () => this.togglePlayback();
    this.markerButton = tool(tools, "marker", t("添加标记", "Add marker"), icons.marker);
    this.markerButton.onclick = () => this.markCurrent();
    tool(tools, "view", t("聚焦选区", "Focus selection"), icons.focus, "icon view-toggle");
    this.setupShortcuts(tools, tool);
    this.precisionButton = iconButton(actions, "precise", t("精确切分", "Precise cutting"), icons.precision + "<span>" + t("精确", "Precise") + "</span>", "icon precision");
    this.precisionButton.onclick = () => {
      if (this.pending) return;
      this.precise = !this.precise; this.updateFields(); this.status("");
    };
    this.submitButton = tool(actions, "submit", t("下载片段", "Download clip"), icons.download + '<span aria-hidden="true">' + t("下载", "Download") + "</span>", "icon submit");
    this.submitButton.onclick = event => void this.submit({ ...this.draft, ...(this.precise ? { precise: true } : {}) },undefined,event.isTrusted);
    this.seek = this.controls.querySelector('.track input'); this.seek.max = this.video.duration;
    this.seek.setAttribute("aria-label", t("播放位置", "Playback position"));
    this.seek.setAttribute("aria-description", t("方向键调整播放位置", "Use arrow keys to adjust playback position"));
    this.seek.onfocus = () => this.showTrackTime(this.video.currentTime * 1000);
    this.seek.oninput = () => { this.video.currentTime = Number(this.seek.value); this.updatePlayback(); };
    this.sliders = [...this.controls.querySelectorAll(".handle")];
    this.setupMarkerHandles(); this.setupTimeline();
    this.controls.addEventListener("keydown", e => { if (e.key !== "Escape") e.stopPropagation(); });
    this.handledKeys = new Set();
    this.keydown = e => {
      if (!this.controls || !this.dialog?.open || this.closing || e.isComposing) return;
      const path = e.composedPath(), editing = path.some(n => n instanceof Element && n.matches("input:not([type=range]),textarea,select,[contenteditable]:not([contenteditable='false']),[role='textbox']"));
      const interactive = path.some(n => n instanceof Element && n.matches("input,button,select,textarea,a[href],[contenteditable]:not([contenteditable='false']),[role='button'],[role='slider']"));
      if (this.shortcuts.matches(":popover-open")) {
        this.handledKeys.add(e.code); e.stopImmediatePropagation();
        if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); this.closeShortcuts(); }
        return;
      }
      if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); this.closePeek(); }
      else if (!editing && !e.ctrlKey && !e.metaKey && !e.altKey && ["i", "o", "I", "O"].includes(e.key)) {
        this.handledKeys.add(e.code); e.preventDefault(); e.stopImmediatePropagation(); this.setMark(e.key.toLowerCase() === "i" ? "start_ms" : "end_ms");
      } else if (!editing && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f") {
        this.handledKeys.add(e.code); e.preventDefault(); e.stopImmediatePropagation();
        this.toggleView();
      } else if (!interactive && e.key === " " && !e.ctrlKey && !e.metaKey && !e.altKey) {
        this.handledKeys.add(e.code); e.preventDefault(); e.stopImmediatePropagation(); this.togglePlayback();
      } else if (path.includes(this.controls.host) && [" ", "Enter"].includes(e.key)) {
        // Keep native activation/text entry while stopping the site's capture shortcuts.
        this.handledKeys.add(e.code); e.stopImmediatePropagation();
      }
    };
    this.keyup = e => {
      if (this.handledKeys.delete(e.code)) e.stopImmediatePropagation();
    };
    window.addEventListener("keydown", this.keydown, true); window.addEventListener("keyup", this.keyup, true);
    this.dialog.addEventListener("cancel", e => { e.preventDefault(); this.closePeek(); });
    this.dialog.addEventListener("click", e => { const r = this.dialog.getBoundingClientRect(); if (e.target === this.dialog && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom)) this.closePeek(); });
    this.onTime = () => this.updatePlayback();
    for (const event of ["timeupdate", "play", "pause", "seeked", "seeking", "waiting", "playing", "progress", "durationchange"]) this.video.addEventListener(event, this.onTime);
    this.dialog.showModal(); this.fitPeek(); window.dispatchEvent(new Event("resize"));
    this.dialog.setAttribute("data-transition", "");
    const dialog = this.dialog;
    const entry = this.animateStage(from, this.stage.getBoundingClientRect(), this.motion.matches ? 0 : 200);
    if (entry) entry.finished.then(() => { if (this.dialog === dialog && !this.closing) dialog.removeAttribute("data-transition"); }, () => {});
    else dialog.removeAttribute("data-transition");
    host.animate([{ opacity: 0 }, { opacity: 1 }], { duration: this.motion.matches ? 60 : 180 });
    this.updateFields(); this.updatePlayback(); this.playButton.focus({ preventScroll: true });
    if (playing && this.video.paused) this.togglePlayback();
  }
  setSubmitStatus(state) {
    if (!this.submitButton) return;
    if (state) this.submitButton.dataset.status = state; else delete this.submitButton.dataset.status;
    const label = state === "pending" ? t("等待 Ameow 受理…", "Waiting for Ameow to accept…") : state === "accepted" ? t("已加入队列", "Added to queue") : t("下载片段", "Download clip");
    this.submitButton.setAttribute("aria-label", label); this.submitButton.dataset.tip = label;
    this.submitButton.innerHTML = (state === "pending" ? icons.waiting : state === "accepted" ? icons.check : icons.download) + '<span aria-hidden="true">' + t("下载", "Download") + "</span>";
  }
  markCurrent() {
    if (this.draft.start_ms !== null || this.draft.end_ms !== null) this.clearSelection();
    else this.setDraft(Math.round(this.video.currentTime * 1000), null);
  }
  setupShortcuts(tools, tool) {
    const label = t("快捷键", "Keyboard shortcuts");
    const button = this.shortcutsButton = tool(tools, "shortcuts", label, icons.keyboard);
    button.setAttribute("aria-expanded", "false"); button.setAttribute("aria-controls", "peek-shortcuts");
    const panel = this.shortcuts = document.createElement("section");
    panel.id = "peek-shortcuts"; panel.className = "shortcuts"; panel.popover = "auto"; panel.tabIndex = -1;
    panel.setAttribute("role", "dialog"); panel.setAttribute("aria-labelledby", "shortcuts-title");
    panel.innerHTML = '<header><strong id="shortcuts-title">' + label + '</strong><button type="button" aria-label="' + t("关闭快捷键帮助", "Close keyboard shortcuts") + '"><svg viewBox="0 0 24 24"><path d="m6 6 12 12M18 6 6 18"/></svg></button></header><dl></dl>';
    for (const [key, description] of [
      ["Space", t("播放 / 暂停", "Play / pause")],
      ["I / O", t("设置入点 / 出点", "Set in / out point")],
      ["F", t("聚焦 / 返回完整时间轴", "Focus / full timeline")],
      ["← / →", t("微调焦点标记或选区 1 ms", "Move focused marker or selection by 1 ms")],
      ["Shift + ← / →", t("微调焦点标记或选区 1 s", "Move focused marker or selection by 1 s")],
      ["Home / End", t("焦点标记或选区移到边界", "Move focused marker or selection to an edge")],
      ["Esc", t("关闭帮助 / 关闭浮窗", "Close help / close Peek")],
    ]) {
      const term = document.createElement("dt"), text = document.createElement("dd"), kbd = document.createElement("kbd");
      kbd.textContent = key; term.append(kbd); text.textContent = description; panel.querySelector("dl").append(term, text);
    }
    this.controls.append(panel);
    panel.querySelector("button").onclick = () => this.closeShortcuts();
    panel.addEventListener("beforetoggle", event => button.setAttribute("aria-expanded", String(event.newState === "open")));
    button.onclick = () => {
      if (panel.matches(":popover-open")) this.closeShortcuts();
      else { panel.showPopover(); this.positionShortcuts(); panel.focus({ preventScroll:true }); this.hideTrackTime(); }
    };
  }
  positionShortcuts() {
    const panel = this.shortcuts; if (!panel?.matches(":popover-open")) return;
    const anchor = this.shortcutsButton.getBoundingClientRect(), bounds = panel.getBoundingClientRect();
    panel.style.left = Math.max(12, Math.min(innerWidth - bounds.width - 12, anchor.left)) + "px";
    const top = anchor.top - bounds.height - 8;
    panel.style.top = Math.max(12, Math.min(innerHeight - bounds.height - 12, top >= 12 ? top : anchor.bottom + 8)) + "px";
  }
  closeShortcuts() {
    this.shortcuts.hidePopover(); this.shortcutsButton.setAttribute("aria-expanded", "false");
    this.shortcutsButton.focus({ preventScroll:true });
  }
  setDraft(start, end) {
    this.draft = { start_ms: start, end_ms: end }; this.status("");
    this.updateFields();
  }
  setupMarkerHandles() {
    const keys = ["start_ms", "end_ms"];
    for (const [index, handle] of this.sliders.entries()) {
      handle.innerHTML = icons.marker; handle.setAttribute("aria-label", index ? t("拖动出点", "Move out point") : t("拖动入点", "Move in point")); handle.setAttribute("aria-describedby", "marker-time");
      const time = () => this.draft[keys[index]];
      const tip = () => { if (time() !== null) this.showTrackTime(time(), (index ? t("出点 ", "Out ") : t("入点 ", "In ")) + formatTime(time())); };
      handle.onfocus = tip;
      handle.onpointerenter = handle.onpointermove = e => {
        if (this.draggingTrack) return;
        if (handle.classList.contains("single")) handle.dataset.side = e.clientX < handle.getBoundingClientRect().left + handle.clientWidth / 2 ? "in" : "out";
        tip();
      };
      handle.onpointerdown = e => {
        if (e.button !== 0) return;
        e.preventDefault(); e.stopPropagation(); handle.focus({ preventScroll: true }); handle.setPointerCapture(e.pointerId);
        const single = this.draft.start_ms === null || this.draft.end_ms === null;
        const anchor = this.draft.start_ms ?? this.draft.end_ms;
        const rect = handle.getBoundingClientRect();
        const selected = single ? (e.clientX < rect.left + rect.width / 2 ? 0 : 1) : index;
        const from = this.draft[keys[index]], other = this.draft[keys[1 - index]], origin = e.clientX;
        const width = this.controls.querySelector(".track").clientWidth, span = this.timeWindow().span * 1000;
        const show = value => this.showTrackTime(value, (selected ? t("出点 ", "Out ") : t("入点 ", "In ")) + formatTime(value));
        handle.dataset.side = selected ? "out" : "in";
        this.draggingTrack = true; handle.dataset.dragging = ""; show(from);
        const drag = event => {
          let value = Math.max(0, Math.min(Math.round(this.video.duration * 1000), Math.round(from + (event.clientX - origin) / width * span)));
          if (single) {
            if (selected === 0 && value < anchor) this.setDraft(value, anchor);
            else if (selected === 1 && value > anchor) this.setDraft(anchor, value);
            else return;
          } else {
            if (other !== null) value = index ? Math.max(other + 1, value) : Math.min(other - 1, value);
            this.setMark(keys[index], value);
          }
          if (this.controls.activeElement !== this.sliders[selected]) this.sliders[selected].focus({ preventScroll: true });
          delete handle.dataset.dragging; this.sliders[selected].dataset.dragging = "";
          show(value);
        };
        const hover = handle.onpointermove;
        handle.onpointermove = drag;
        const finish = event => {
          handle.onpointerup = handle.onpointercancel = handle.onlostpointercapture = null;
          handle.onpointermove = hover; this.draggingTrack = false; delete handle.dataset.dragging; delete this.sliders[selected].dataset.dragging;
          if (event.type === "pointerup" && this.controls && !this.closing) {
            const edited = this.draft[keys[selected]] === null ? index : selected;
            this.sliders[edited].focus({ preventScroll: true });
            const value = this.draft[keys[edited]];
            this.showTrackTime(value, (edited ? t("出点 ", "Out ") : t("入点 ", "In ")) + formatTime(value));
          } else this.hideTrackTime();
        };
        handle.onpointerup = handle.onpointercancel = handle.onlostpointercapture = finish;
      };
      handle.onkeydown = e => {
        const value = time(); if (value === null) return;
        const delta = e.shiftKey ? 1000 : 1;
        let next = { ArrowLeft: value - delta, ArrowDown: value - delta, ArrowRight: value + delta, ArrowUp: value + delta, Home: 0, End: Math.round(this.video.duration * 1000) }[e.key];
        if (next === undefined) return;
        e.preventDefault(); next = Math.max(0, Math.min(Math.round(this.video.duration * 1000), next));
        const other = this.draft[keys[1 - index]];
        if (other !== null) next = index ? Math.max(other + 1, next) : Math.min(other - 1, next);
        this.setMark(keys[index], next); tip();
      };
    }
  }
  setupTimeline() {
    const track = this.controls.querySelector(".track"), body = this.controls.querySelector(".range-body");
    body.setAttribute("aria-label", t("平移选区", "Move selection"));
    const at = x => Math.max(0, Math.min(this.video.duration * 1000, (this.timeWindow().start + (x - track.getBoundingClientRect().left) / track.clientWidth * this.timeWindow().span) * 1000));
    track.addEventListener("pointermove", e => { if (!this.draggingTrack && !e.target.closest(".handle")) this.showTrackTime(at(e.clientX)); });
    track.addEventListener("pointerleave", () => { if (!this.draggingTrack) this.hideTrackTime(); });
    track.addEventListener("pointerdown", e => {
      if (e.button !== 0 || !(e.target === track || e.target.closest(".ticks"))) return;
      e.preventDefault(); track.setPointerCapture(e.pointerId); this.seek.focus({ preventScroll: true });
      const seekTo = x => { this.seek.value = at(x) / 1000; this.video.currentTime = Number(this.seek.value); this.updatePlayback(); this.showTrackTime(this.video.currentTime * 1000); };
      this.draggingTrack = true; seekTo(e.clientX);
      track.onpointermove = event => seekTo(event.clientX);
      track.onpointerup = track.onpointercancel = track.onlostpointercapture = () => {
        track.onpointermove = track.onpointerup = track.onpointercancel = track.onlostpointercapture = null;
        this.draggingTrack = false; this.hideTrackTime();
      };
    });
    const shift = (delta, start = this.draft.start_ms, end = this.draft.end_ms) => {
      if (start === null || end === null || end <= start) return;
      delta = Math.max(-start, Math.min(Math.round(this.video.duration * 1000) - end, Math.round(delta)));
      this.draft = { start_ms: start + delta, end_ms: end + delta };
      this.updateFields(); this.showTrackTime((this.draft.start_ms + this.draft.end_ms) / 2, formatTime(this.draft.start_ms) + " – " + formatTime(this.draft.end_ms));
    };
    body.onpointerdown = e => {
      if (e.button !== 0) return;
      e.preventDefault(); body.focus({ preventScroll: true }); body.setPointerCapture(e.pointerId);
      const start = this.draft.start_ms, end = this.draft.end_ms, origin = e.clientX, width = track.clientWidth;
      this.draggingTrack = true; body.setAttribute("data-dragging", "");
      body.onpointermove = event => { if (Math.abs(event.clientX - origin) >= 3) shift((event.clientX - origin) / width * this.timeWindow().span * 1000, start, end); };
      body.onpointerup = body.onpointercancel = body.onlostpointercapture = () => { body.onpointermove = null; this.draggingTrack = false; body.removeAttribute("data-dragging"); this.hideTrackTime(); };
    };
    body.onkeydown = e => {
      const delta = e.shiftKey ? 1000 : 1;
      const move = { ArrowLeft: -delta, ArrowDown: -delta, ArrowRight: delta, ArrowUp: delta, Home: -this.draft.start_ms, End: this.video.duration * 1000 - this.draft.end_ms }[e.key];
      if (move !== undefined) { e.preventDefault(); shift(move); }
    };
    this.controls.querySelector(".view-toggle").onclick = () => this.toggleView();
    this.seek.addEventListener("input", () => this.showTrackTime(Number(this.seek.value) * 1000));
    this.seek.addEventListener("change", () => this.hideTrackTime());
    this.controls.addEventListener("focusout", () => queueMicrotask(() => this.hideTrackTime()));
    this.renderTicks();
  }
  toggleView() {
    if (!this.controls || this.controls.querySelector(".view-toggle").disabled) return;
    if (this.view) this.view = null;
    else {
      const single = this.draft.start_ms === null || this.draft.end_ms === null;
      const anchor = (this.draft.start_ms ?? this.draft.end_ms) / 1000;
      const length = single ? 0 : (this.draft.end_ms - this.draft.start_ms) / 1000, padding = single ? 4 : Math.max(.75, length * .6);
      const span = Math.min(this.video.duration, length + padding * 2);
      const start = Math.max(0, Math.min(this.video.duration - span, anchor - padding));
      this.view = { start, end: start + span };
    }
    this.hideTrackTime(); this.updateFields(); this.updatePlayback();
  }
  timeWindow() {
    const start = this.view?.start ?? 0, end = this.view?.end ?? this.video.duration;
    return { start, end, span: end - start };
  }
  trackPercent(ms) { const window = this.timeWindow(); return (ms / 1000 - window.start) / window.span * 100; }
  renderTicks() {
    if (!this.controls) return;
    const track = this.controls.querySelector(".track"), ticks = track.querySelector(".ticks");
    const window = this.timeWindow(), duration = window.span, width = track.clientWidth;
    const target = duration / Math.max(1, Math.floor(width / 62));
    const step = [1,2,5,10,15,30,60,120,300,600,1200,1800,3600,7200,14400,86400].find(n => n >= target) || duration;
    const signature = window.start + ":" + duration + ":" + width + ":" + step;
    if (ticks.dataset.signature === signature) return;
    ticks.dataset.signature = signature; ticks.replaceChildren();
    for (let time = Math.ceil(window.start / step) * step; time <= window.end; time += step) {
      const tick = document.createElement("span"); tick.style.left = this.trackPercent(time * 1000) + "%";
      tick.textContent = formatTime(time * 1000).replace(/\.\d{3}$/, ""); ticks.append(tick);
    }
  }
  showTrackTime(ms, text = formatTime(ms)) {
    const bubble = this.controls?.querySelector(".time-bubble"); if (!bubble) return;
    const duration = this.draft.end_ms - this.draft.start_ms;
    if (this.draggingTrack && duration > 0) text += " · " + formatTime(duration);
    bubble.textContent = text; bubble.hidden = false;
    const percent = Math.max(0, Math.min(100, this.trackPercent(ms)));
    bubble.style.left = percent + "%";
    const track = bubble.parentElement;
    const half = bubble.getBoundingClientRect().width / 2;
    const center = percent / 100 * track.clientWidth;
    bubble.style.transform = "translateX(" + Math.max(-center, Math.min(-half, track.clientWidth - center - half * 2)) + "px)";
  }
  hideTrackTime() {
    const active = this.controls?.activeElement;
    if (active?.matches(".handle") && !active.hidden && !this.closing) {
      const out = active.classList.contains("out"), value = this.draft[out ? "end_ms" : "start_ms"];
      this.showTrackTime(value, (out ? t("出点 ", "Out ") : t("入点 ", "In ")) + formatTime(value)); return;
    }
    const bubble = this.controls?.querySelector(".time-bubble"); if (bubble) bubble.hidden = true;
  }
  animateStage(from, to, duration) {
    this.animation?.cancel();
    if (!duration || !to.width || !to.height) return null;
    const dx = from.left - to.left, dy = from.top - to.top;
    this.animation = this.stage.animate([
      { transform: "translate(" + dx + "px," + dy + "px) scale(" + from.width / to.width + "," + from.height / to.height + ")" },
      { transform: "none" },
    ], { duration, easing: "cubic-bezier(.16,1,.3,1)" });
    return this.animation;
  }
  fitPeek() {
    const margin = innerWidth < 600 ? 16 : 48;
    const maxWidth = Math.min(1040, innerWidth - margin), maxHeight = Math.min(780, innerHeight - (innerWidth < 600 ? 32 : 48));
    for (let pass = 0; pass < 3; pass++) {
      const footer = this.controls.host.getBoundingClientRect().height;
      const height = Math.max(60, Math.min(maxHeight - footer, maxWidth / this.sourceAspect));
      this.dialog.style.setProperty("width", height * this.sourceAspect + "px", "important");
      this.dialog.style.setProperty("height", height + footer + "px", "important");
    }
    this.renderTicks();
    this.positionShortcuts();
  }
  closePeek(immediate = false) {
    if (!this.dialog || this.closing && !immediate) return;
    const dialog = this.dialog;
    if (immediate || this.motion.matches || !this.placeholder?.isConnected) { this.restorePeek(); return; }
    this.closing = true; dialog.setAttribute("data-closing", "");
    dialog.setAttribute("data-transition", "");
    const from = this.stage.getBoundingClientRect(); this.animation?.cancel();
    const base = this.stage.getBoundingClientRect(), to = this.placeholder.getBoundingClientRect();
    const transform = r => "translate(" + (r.left - base.left) + "px," + (r.top - base.top) + "px) scale(" + r.width / base.width + "," + r.height / base.height + ")";
    this.animation = this.stage.animate([{ transform: transform(from) }, { transform: transform(to) }], { duration: 110, easing: "cubic-bezier(.4,0,1,1)", fill: "forwards" });
    this.animation.finished.then(() => { if (this.dialog === dialog) this.restorePeek(); }, () => {});
  }
  restorePeek() {
    if (!this.dialog) return;
    this.draggingTrack = false; this.playbackRequest = (this.playbackRequest ?? 0) + 1;
    window.removeEventListener("keydown", this.keydown, true); window.removeEventListener("keyup", this.keyup, true);
    const originalConnected = this.placeholder.isConnected;
    this.animation?.cancel(); this.animation = null;
    for (const event of ["timeupdate", "play", "pause", "seeked", "seeking", "waiting", "playing", "progress", "durationchange"]) this.video.removeEventListener(event, this.onTime);
    this.player.classList.remove("ameow-peek-player");
    if (this.savedStyle === null) this.player.removeAttribute("style"); else this.player.setAttribute("style", this.savedStyle);
    this.video.controls = this.savedControls;
    if (!originalConnected) this.video.pause();
    this.placeholder.replaceWith(this.player);
    document.documentElement.style.setProperty("overflow", this.savedOverflow, this.savedOverflowPriority);
    // Peek let the capsule idle; restore its focus target before the dialog returns focus.
    if (originalConnected) this.wake();
    this.dialog.close(); this.dialog.remove();
    this.dialog = null; this.controls = null; this.shortcuts = null; this.shortcutsButton = null; this.submitButton = null; this.closing = false;
    this.syncNativeFeedback();
    window.dispatchEvent(new Event("resize"));
    if (originalConnected) {
      if (this.returnFocus?.isConnected) this.returnFocus.focus({ preventScroll: true });
      window.scrollTo(this.savedScroll);
      this.rest();
    }
  }
  togglePlayback() {
    const video = this.video, request = this.playbackRequest = (this.playbackRequest ?? 0) + 1;
    if (video.paused) void video.play().catch(() => {
      if (this.controls && this.video === video && this.playbackRequest === request) this.status("播放未开始，请重试播放。");
    });
    else { video.pause(); this.status(""); }
  }
  setMark(key, value = Math.round(this.video.currentTime * 1000)) {
    this.draft[key] = value; this.status("");
    this.updateFields();
  }
  clearSelection() {
    this.view = null;
    this.draft = { start_ms: null, end_ms: null };
    this.updateFields(); this.updatePlayback(); this.hideTrackTime(); this.status("");
  }
  updateFields() {
    if (!this.controls) return;
    let valid = false;
    try { clipRange(this.draft, this.video.duration); valid = true; } catch { /* Incomplete drafts are normal. */ }
    this.submitButton.disabled = !valid || this.pending || this.submitButton.dataset.status === "accepted";
    this.precisionButton.disabled = this.pending;
    this.precisionButton.setAttribute("aria-pressed", String(this.precise));
    this.precisionButton.dataset.tip = this.precise
      ? t("关闭精确切分，改用快速切分，边界可能略有偏移。", "Turn off precise cutting and use fast cutting; boundaries may shift slightly.")
      : t("开启精确切分，按所选时间重新编码，可能耗时更长。", "Turn on precise cutting to re-encode the selected times; this may take longer.");
    if (this.pending) this.precisionButton.dataset.tip = t("正在等待 Ameow 受理，暂时无法更改切分模式。", "Waiting for Ameow to accept; the cutting mode cannot be changed yet.");
    this.precisionButton.setAttribute("aria-description", this.precisionButton.dataset.tip);
    const marked = this.draft.start_ms !== null || this.draft.end_ms !== null;
    this.markerButton.setAttribute("aria-pressed", String(marked));
    this.markerButton.setAttribute("aria-label", marked ? t("清除标记", "Clear markers") : t("添加标记", "Add marker"));
    this.markerButton.dataset.tip = marked ? t("清除标记", "Clear markers") : t("添加标记", "Add marker");
    const duration = this.controls.querySelector(".duration");
    duration.textContent = valid ? formatTime(this.draft.end_ms - this.draft.start_ms) : "";
    for (const [index, key] of ["start_ms", "end_ms"].entries()) {
      const ms = this.draft[key] ?? (index ? this.video.duration * 1000 : 0);
      const handle = this.sliders[index];
      const position = this.trackPercent(ms);
      const shape = valid ? (index ? "out" : "in") : "single";
      if (handle.dataset.shape !== shape) {
        handle.dataset.shape = shape;
        handle.innerHTML = valid ? (index ? icons.markerOut : icons.markerIn) : icons.marker;
      }
      handle.style.left = position + "%"; handle.hidden = this.draft[key] === null || position < 0 || position > 100;
      handle.classList.toggle("single", this.draft.start_ms === null || this.draft.end_ms === null);
      handle.setAttribute("aria-valuemax", Math.round(this.video.duration * 1000));
      handle.setAttribute("aria-valuenow", ms);
      handle.setAttribute("aria-valuetext", this.draft[key] === null ? t("未设置", "Not set") : formatTime(ms));
      handle.toggleAttribute("data-unset", this.draft[key] === null);
    }
    const toggle = this.controls.querySelector(".view-toggle"); toggle.disabled = !this.view && (!marked || this.draft.start_ms !== null && this.draft.end_ms !== null && !valid);
    const label = this.view ? t("返回完整时间轴", "Return to full timeline") : valid ? t("聚焦选区", "Focus selection") : t("聚焦标记", "Focus marker");
    toggle.innerHTML = this.view ? icons.whole : icons.focus; toggle.setAttribute("aria-label", label); toggle.dataset.tip = toggle.disabled ? (marked ? t("先设置有效选区", "Set a valid selection first") : t("先添加标记", "Add a marker first")) : label; toggle.setAttribute("aria-pressed", String(Boolean(this.view)));
    toggle.setAttribute("aria-keyshortcuts", "F");
    const window = this.timeWindow(); this.seek.min = window.start; this.seek.max = window.end;
    const band = this.controls.querySelector(".band"); band.style.opacity = valid ? ".22" : "0";
    const body = this.controls.querySelector(".range-body"); body.hidden = !valid;
    this.controls.querySelector(".track").toggleAttribute("data-selection", valid);
    if (valid) {
      const left = Math.max(0, this.trackPercent(this.draft.start_ms)), right = Math.min(100, this.trackPercent(this.draft.end_ms));
      body.hidden = right <= left; band.hidden = right <= left;
      body.style.left = (left + right) / 2 + "%"; body.style.width = (right - left) + "%";
      band.style.left = left + "%"; band.style.right = 100 - right + "%";
      body.setAttribute("aria-valuenow", this.draft.start_ms); body.setAttribute("aria-valuemax", this.video.duration * 1000 - (this.draft.end_ms - this.draft.start_ms));
      body.setAttribute("aria-valuetext", formatTime(this.draft.start_ms) + " – " + formatTime(this.draft.end_ms));
    } else band.hidden = false;
    this.renderTicks();
  }

  updatePlayback() {
    if (!this.controls) return;
    if (this.controls.activeElement !== this.seek) this.seek.value = this.video.currentTime;
    this.seek.setAttribute("aria-valuetext", formatTime(this.video.currentTime * 1000));
    this.playButton.innerHTML = this.video.paused ? icons.play : icons.pause;
    this.playButton.setAttribute("aria-label", this.video.paused ? t("播放", "Play") : t("暂停", "Pause")); this.playButton.dataset.tip = this.video.paused ? t("播放", "Play") : t("暂停", "Pause");
    this.renderTicks();
    const position = this.trackPercent(this.video.currentTime * 1000), head = this.controls.querySelector(".playhead");
    head.hidden = position < 0 || position > 100; head.style.left = position + "%";
    const waiting = this.video.seeking || !this.video.paused && this.video.readyState < 3;
    this.controls.querySelector(".buffering").textContent = waiting ? t("缓冲中…", "Buffering…") : "";
    const buffered = this.controls.querySelector(".buffered"); buffered.replaceChildren();
    for (let i = 0; i < this.video.buffered.length; i++) {
      const left = Math.max(0, this.trackPercent(this.video.buffered.start(i) * 1000)), right = Math.min(100, this.trackPercent(this.video.buffered.end(i) * 1000));
      if (right <= left) continue;
      const span = document.createElement("span"); span.style.left = left + "%";
      span.style.width = (right - left) + "%"; buffered.append(span);
    }
    const time = this.controls.querySelector(".time");
    time.textContent = (position < 0 ? "◀ " : position > 100 ? "▶ " : "") + formatTime(this.video.currentTime * 1000) + " / " + formatTime(this.video.duration * 1000);
    time.setAttribute("aria-label", position < 0 ? t("播放位置在视窗之前", "Playback position is before the view") : position > 100 ? t("播放位置在视窗之后", "Playback position is after the view") : t("播放位置", "Playback position"));
  }
  unbind() {
    this.stopCatMotion(true); this.catEntryPlayed = false;
    this.catPointerTarget=null; this.catInput='pointer'; this.catStateObserver?.disconnect();
    this.cancelHover(); this.qualityRead=null; this.readyQuality=null;
    this.bindingEpoch++; this.pending=false; this.explicitCapture=false; clearTimeout(this.feedbackTimer);
    this.closePeek(true);
    this.stopArtifactPoll(); this.artifactTask = null;
    document.removeEventListener("pointerdown", this.onQualityOutside, true);
    document.removeEventListener('keydown',this.onEscape,true);
    this.qualityMenu = null; this.quality = null;
    this.feedbackObserver?.disconnect(); this.visibilityObserver?.disconnect(); this.restoreNativeFeedback();
    this.sizeObserver?.disconnect(); this.intersection?.disconnect(); this.host?.remove();
    if (this.positionChanged && this.player) this.player.style.setProperty("position", this.position, this.positionPriority);
    for (const timer of [this.collapseTimer, this.dimTimer, this.ackTimer]) clearTimeout(timer);
    this.host = null; this.root = null; this.toolbar = null; this.download = null; this.select = null;
    this.binding = null; this.boundStream=null; this.boundSource=null;
  }
  stop() {
    clearTimeout(this.siteTimer);
    if (this.onSitePlayer) for (const name of ['pointerover','play','loadeddata','emptied','scroll']) document.removeEventListener(name,this.onSitePlayer,true);
    this.sitePlayers?.reset?.();
    this.stopped = true; clearTimeout(this.timer); this.unbind();
    document.removeEventListener("visibilitychange", this.onVisibility); chrome.runtime.onMessage.removeListener(this.onStop);
    chrome.storage?.onChanged?.removeListener(this.onAppearance);
    this.motion.removeEventListener('change', this.onMotion);
    globalThis.navigation?.removeEventListener('currententrychange',this.onEntryChange);
    window.removeEventListener("resize", this.onResize);
    delete globalThis.ameowPageTools;
  }
}
if (!globalThis.ameowPageTools) globalThis.ameowPageTools = new PageVideoTools();
