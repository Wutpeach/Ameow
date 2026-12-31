// executeScript serializes this function without imports. The isolated player
// probe uses its synchronous DOM selector without accessing React or page data.
export function captureCurrentWork(expected, capture = false, selectOnly = false) {
  const fail = () => { throw Error('E_PAGE_TARGET'); };
  const visible = el => el && el.isConnected && el.getBoundingClientRect().width > 120 && el.getBoundingClientRect().height > 60 && el.checkVisibility({checkVisibilityCSS:true,checkOpacity:true});
  let scope=document;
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
  const douyin=location.hostname==='www.douyin.com';
  const validId=id=>typeof id==='string' && /^[1-9][0-9]{0,19}$/.test(id) && BigInt(id)<=18446744073709551615n;
  function douyinPlayer() {
    const u=new URL(location.href);
    if (document.hidden || u.origin!=='https://www.douyin.com' || u.username || u.password) return null;
    const modal=u.searchParams.getAll('modal_id');
    const detail=u.pathname.match(/^\/video\/([1-9][0-9]{0,23})\/?$/)?.[1];
    const channel=/^[/](?:[a-z][a-z0-9_-]*[/]?)?$/.test(u.pathname) && !/^[/](video|live|note|user|search|login)[/]?$/.test(u.pathname);
    const list=channel || /^[/](user|search)([/][^/]+)+[/]?$/.test(u.pathname);
    if (!detail && !list || modal.length>1 || modal.length && !validId(modal[0]) ||
        detail && (!validId(detail) || modal.length && modal[0]!==detail)) return null;
    let id=detail || modal[0];
    const feed=!id;
    if (feed && !channel) return null;
    const dialogs=[...document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"],[data-e2e="video-detail-modal"]')]
      .filter(el=>{
        if (!visible(el) || !el.querySelectorAll('video').length) return false;
        const r=el.getBoundingClientRect();
        return !(r.bottom<=0 || r.right<=0 || r.top>=globalThis.innerHeight || r.left>=globalThis.innerWidth);
      });
    const peek=dialogs.find(el=>el.matches?.('dialog.ameow-peek[open]'));
    const slot=peek && document.querySelector('.ameow-douyin-slot');
    if (peek && !slot?.isConnected) return null;
    const front=peek ? [peek] : dialogs.filter(el=>!dialogs.some(other=>other!==el && el.contains(other)));
    if (front.length>1) return null;
    const videos=[...(front[0] || document).querySelectorAll('video')];
    const candidates=videos.filter(activeVideo).filter(el=>{
      if (!feed) return true;
      if (el.closest?.('aside,[data-e2e="video-card"],[data-e2e="feed-video-card"]')) return false;
      const r=el.getBoundingClientRect();
      return r.height>=180 && r.width>=200;
    });
    const marker='[data-e2e="feed-active-video"]';
    const slides=candidates.filter(el=>el.closest?.(marker));
    const active=slides.length ? slides : candidates;
    if (active.length!==1) return null;
    const video=active[0];
    if (feed) {
      if (!video.currentSrc || video.error || video.srcObject || !(video.readyState>=2) ||
          !Number.isFinite(video.duration) || video.duration<=0) return null;
      const r=video.getBoundingClientRect();
      const central=r.left<globalThis.innerWidth/2 && r.right>globalThis.innerWidth/2 && r.top<globalThis.innerHeight/2 &&
        r.bottom>globalThis.innerHeight/2 && r.height>=globalThis.innerHeight/2;
      if (!slides.length && !slot?.closest(marker) && !central) return null;
    }
    for (const start of [video,slot]) for (let node=start;node;node=node.parentElement) {
      for (const key of ['data-aweme-id','data-item-id']) {
        const value=node.getAttribute?.(key);
        if (value==null) continue;
        if (!validId(value) || id && value!==id) return null;
        id=value;
      }
    }
    return {video,id,list,slot,feed};
  }
  if (selectOnly) {
    const foreground=douyin && douyinPlayer();
    if (!expected) return foreground || null;
    // Keep source history in the extension's isolated world, including Popup reinjections.
    if (!foreground?.feed) return false;
    const {video}=foreground, source=video.currentSrc;
    const tokens=globalThis.ameowDouyinSources ??= new WeakMap();
    const before=tokens.get(video);
    if (expected.probe) {
      if (before?.source===source) return before.token;
      const token=crypto.randomUUID();
      tokens.set(video,{source,token});
      return token;
    }
    if (!before || before.token!==expected.token || before.source!==source || location.href.split('#')[0]!==expected.href ||
        foreground.id && foreground.id!==expected.id) return false;
    const seen=globalThis.ameowDouyinBindings ??= new WeakMap();
    const previous=seen.get(video);
    if (previous && (previous.id===expected.id)!==(previous.source===source)) return false;
    seen.set(video,{id:expected.id,source});
    return true;
  }
  return inspect();
  async function inspect() {
  if (notePage || layer) {
    const selector=notePage ? '#noteContainer .player-el, .ameow-peek .player-el, #noteContainer:not(:has(.player-el))' : 'video';
    const candidates=[...document.querySelectorAll(selector)];
    const players=notePage ? candidates.filter(root=>visible(root) && [...(root.querySelectorAll?.('video') || [])].some(activeVideo)) : candidates.filter(activeVideo);
    const foreground=players.filter(el=>el.closest?.('dialog[open],[role="dialog"],[aria-modal="true"],.woo-modal-main,.viewerVideoContainer,.ameow-peek,.note-detail-mask'));
    const active=foreground.length ? foreground : players;
    if (active.length!==1) return null;
    scope=active[0];
  }
  const current=douyin && douyinPlayer();
  if (douyin && !current) return null;
  const videos = current ? [current.video] : layer ? [scope] : [...scope.querySelectorAll('video')].filter(activeVideo);
  if (videos.length !== 1 || document.hidden) return null;
  const video = videos[0], locationAtStart = location.href, sourceAtStart = video.currentSrc;
  const stream=notePage && !sourceAtStart && video.srcObject;
  if (!sourceAtStart && !(stream?.active && stream.getVideoTracks?.().length===1 && video.readyState>=2)) return null;
  let duration=video.duration;
  const u = new URL(locationAtStart);
  const scalar = value => value === null || ['string','number','boolean'].includes(typeof value);
  const fields = (value, keys) => Object.fromEntries(keys.filter(key => Object.hasOwn(value || {},key) && scalar(value[key])).map(key => [key,value[key]]));
  const byteFields=['dataSize','data_size','filesize','filesize_approx'];
  let addressNodes=0;
  const urls = (value,depth=0) => {
    if (depth > 4 || ++addressNodes > 4096) fail();
    if (Array.isArray(value)) {
      if (value.length > 128) fail();
      return Array.from(value,row=>urls(row,depth+1));
    }
    if (typeof value === 'string') {if (value.length > 16384) fail();return value;}
    if (!value || typeof value !== 'object') fail();
    const out = fields(value,['uri','width','height',...byteFields]);
    for (const key of ['url_list','urlList','UrlList','download_url_list','downloadUrlList','url','Url','src']) if (value[key] !== undefined) {
      out[key] = urls(value[key],depth+1);
    }
    if (!Object.keys(out).length) fail();
    return out;
  };
  const audioFields = ['audioCodec','audio_codec','audio_codecs','hasAudio','has_audio','audioChannels','audio_channels'];
  const takeAudio = (value,depth=0) => {
    if (depth > 3) fail();
    if (Array.isArray(value)) {if (value.length > 128) fail();return value.map(row=>takeAudio(row,depth+1));}
    if (typeof value === 'string') return urls(value);
    if (!value || typeof value !== 'object') return value;
    const out={...fields(value,['id','duration','codec','codec_type','format','bit_rate','bitRate','bitrate','audioBitrate','audio_bitrate',...audioFields])};
    for (const key of ['url','src','masterUrl','play_url','playUrl','play_addr','playAddr']) if (value[key] !== undefined) out[key]=urls(value[key]);
    for (const key of ['url_list','urlList','UrlList','download_url_list','downloadUrlList']) if (value[key] !== undefined) out[key]=urls(value[key]);
    if (value.backupUrls !== undefined) {
      if (!Array.isArray(value.backupUrls) || value.backupUrls.length > 128 || value.backupUrls.some(url=>typeof url !== 'string' || url.length > 16384)) fail();
      out.backupUrls=[...value.backupUrls];
    }
    return out;
  };
  const takeStreamGroups = source => {
    const groups=Object.entries(source || {}),out=Object.create(null);
    if (groups.length > 64) fail();
    for (const [codec,rows] of groups) {
      if (codec.length > 64 || !Array.isArray(rows) || rows.length > 128) fail();
      out[codec]=rows.map(row=>{
        if (!row || typeof row !== 'object' || Array.isArray(row)) fail();
        const stream=fields(row,['masterUrl','width','height',...byteFields,'size','bitrate','qualityType','duration','avgBitrate','audioBitrate','audio_bitrate','videoCodec','format',...audioFields]);
        if (row.backupUrls !== undefined) {
          if (!Array.isArray(row.backupUrls) || row.backupUrls.length > 128 || row.backupUrls.some(url=>typeof url !== 'string' || url.length > 16384)) fail();
          stream.backupUrls=[...row.backupUrls];
        }
        return stream;
      });
    }
    return out;
  };
  const weiboId = value => {
    if (/^[1-9][0-9]{0,23}$/.test(value || '')) return String(value);
    if (!/^[A-Za-z0-9]{1,16}$/.test(value || '')) return null;
    const alphabet = '0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ', groups = [];
    for (let end = value.length; end > 0; end -= 4) {
      let n = 0; for (const c of value.slice(Math.max(0,end-4),end)) n = n * 62 + alphabet.indexOf(c);
      if (n >= 10000000) return null; groups.unshift(n);
    }
    return groups.map((n,i) => i ? String(n).padStart(7,'0') : String(n)).join('');
  };
  const explore=notePage && /^\/explore\/?$/.test(u.pathname);
  const activeOnly=layer || explore || current?.list;
  const ownsVideo = root => {
    if (!root || root === document.body || root === document.documentElement) return false;
    if (root === video) return true;
    if (current?.slot && root.contains?.(current.slot)) {
      return ![...root.querySelectorAll('video')].some(activeVideo);
    }
    if (!root.contains?.(video)) return false;
    const owned = [...(root.querySelectorAll?.('video') || [])].filter(el=>!activeOnly || activeVideo(el));
    return owned.length === 1 && owned[0] === video;
  };
  const indicated = value => value !== undefined && value !== null && value !== false
    && value !== 0 && value !== '' && value !== '0' && value !== 'false';
  const inactive = value => value === false || value === 0 || value === '0' || value === 'false';
  const playerEligible = (...sources) => {
    if ((video.srcObject && video.srcObject!==stream) || !Number.isFinite(duration) || duration <= 0) fail();
    if (video.closest?.('[data-is-ad="true"], [data-ad-playing="true"], [data-live="true"], [data-is-live="true"], .ad-showing')) fail();
    if (video.closest?.('[data-preload="true"], [data-preloaded="true"], [data-recommendation="true"], [data-recommended="true"], [aria-hidden="true"]')) fail();
    for (const source of sources.filter(Boolean)) {
      for (const key of ['isLive','is_live','isLiving','is_living','live','liveRoom','live_room','roomId','room_id']) {
        if (indicated(source[key])) fail();
      }
      for (const key of ['liveStatus','live_status']) {
        if (indicated(source[key]) && !['not_live','was_live'].includes(source[key])) fail();
      }
      for (const key of ['isAd','is_ad','isAds','is_ads','adPlaying','isAdPlaying','is_ad_playing','isPromoted','is_promoted','isAdvertisement','is_advertisement']) {
        if (indicated(source[key])) fail();
      }
    }
  };
  const currentPlayerProps = props => {
    for (const key of ['isCurrent','is_current','isActive','is_active']) if (inactive(props?.[key])) fail();
    if ([true,1,'true','1'].includes(props?.preload)) fail();
    for (const key of ['isPreload','is_preload','preloaded','isPreloaded','isRecommendation','is_recommendation','isRecommend']) {
      if (indicated(props?.[key])) fail();
    }
    for (const key of ['awemeList','aweme_list','recommendList','recommend_list']) if (props?.[key] !== undefined) fail();
    playerEligible(props);
  };
  let playerProps, playerRoot = scope===document ? video : scope;
  const captureAbort=capture ? new AbortController() : null;
  let fetchTimer,abortListener;
  let navigated=false;const onNavigation=()=>{navigated=true;captureAbort?.abort();};
  if(capture){globalThis.navigation?.addEventListener('navigate',onNavigation);globalThis.addEventListener?.('pagehide',onNavigation);globalThis.addEventListener?.('popstate',onNavigation);}
  try {
  let site, id, selected, data, workUrl=locationAtStart;
  if (u.hostname === 'www.douyin.com') {
    site = 'douyin';
    id=current.id;
    const agree=value=>{
      if (Number.isSafeInteger(value)) value=String(value);
      if (!validId(value) || id && value!==id) fail();
      id=value;
    };
    // Follow one verified player fiber chain. Never search past its nearest work object.
    let fiber;
    // Peek moves the player, while its React owner stays in the original slide.
    const parentOf=el=>el===video.parentElement && current.slot ? current.slot.parentElement : el.parentElement;
    for (let el = video, depth = 0; el && depth < 10; el = parentOf(el), depth++) {
      const keys = Object.keys(el).filter(key => key.startsWith('__reactFiber'));
      if (!keys.length) continue;
      if (keys.length !== 1 || el[keys[0]]?.stateNode !== el || !ownsVideo(el)) fail();
      fiber = el[keys[0]];
      playerRoot = el;
      break;
    }
    for (let depth = 0; fiber && depth < 24; depth++, fiber = fiber.return) {
      if (fiber.stateNode?.querySelectorAll) {
        if (!ownsVideo(fiber.stateNode)) fail();
        playerRoot = fiber.stateNode;
      }
      const props = fiber.memoizedProps;
      currentPlayerProps(props);
      if (!props) continue;
      for (const key of ['awemeId','aweme_id','itemId','item_id']) {
        if (props[key]!==undefined) agree(props[key]);
      }
      if (!Object.hasOwn(props,'awemeInfo') && !Object.hasOwn(props,'aweme_info')) continue;
      if (Object.hasOwn(props,'awemeInfo') && Object.hasOwn(props,'aweme_info') && props.awemeInfo!==props.aweme_info) fail();
      selected = props.awemeInfo ?? props.aweme_info;
      if (!selected || typeof selected !== 'object' || Array.isArray(selected) || !selected.video) fail();
      const ids = ['awemeId','aweme_id','itemId','item_id','id'].filter(key => selected[key] !== undefined);
      if (!ids.length) fail();
      for (const key of ids) agree(selected[key]);
      playerProps = props;
      break;
    }
    if (!selected) return null;
    playerEligible(selected,selected.video,playerProps);
    if (current.feed) {
      const ms=selected.video.duration ?? selected.duration;
      if (!Number.isFinite(ms) || ms<=0 || Math.abs(ms/1000-duration)>.5) return null;
    }
    if (capture || current.feed) {
      if (selected.images?.length || selected.videos?.length || selected.video_list?.length || selected.videoList?.length) fail();
      for (const key of ['image_post_info','imagePostInfo','image_album','imageAlbum']) {
        const images=selected[key]?.images;
        if (images!==undefined && images!==null && (!Array.isArray(images) || images.length)) fail();
      }
      const takeVideo = source => {
        const out = fields(source,['duration','width','height',...audioFields]);
        const groups=['bit_rate','bitRate','bitrateInfo','bitRateList'];
        const separate=row=>row && (row.audioFileId || row.audio_file_id || /^(dash|m4s)$/i.test(row.format || row.videoFormat || ''));
        const separated=groups.some(key=>Array.isArray(source[key]) && source[key].some(separate));
        const audioRefs=source.bitRateAudioList?.length || source.bit_rate_audio_list?.length ||
          groups.some(key=>Array.isArray(source[key]) && source[key].some(row=>row?.audioFileId || row?.audio_file_id));
        if (audioRefs) out.hasAudio=true;
        // A top-level address can alias a separated track. Use only intact variants in this case.
        const primary=['play_addr','playAddr','play_addr_h264','playAddrH264','play_addr_bytevc1','playAddrBytevc1','download_addr','downloadAddr'];
        if (!separated) for (const key of primary) if (source[key]) out[key]=urls(source[key]);
        for (const key of ['cover','origin_cover','dynamic_cover']) if (source[key]) out[key]=urls(source[key]);
        for (const key of groups) if (source[key] !== undefined) {
          if (!Array.isArray(source[key]) || source[key].length > 128) fail();
          out[key] = source[key].filter(row=>!separate(row)).map(row => {const variant = fields(row,['width','height','bit_rate','bitRate','bitrate','duration',...byteFields,'gear_name','gearName','isH265','format','fps','codec_type',...audioFields]);for (const address of ['play_addr','playAddr']) if (row[address]) variant[address] = urls(row[address]); return variant;});
        }
        for (const key of ['audio','audio_tracks','audioTracks','audio_list','audioList']) if (source?.[key] !== undefined) out[key]=takeAudio(source[key]);
        return out;
      };
      const work = {...fields(selected,['desc','aweme_type',...audioFields]),aweme_id:id,video:takeVideo(selected.video),author:fields(selected.author,['nickname'])};
      if (selected.awemeId!==undefined) work.awemeId=id;
      for (const key of ['music','audio']) if (selected[key] !== undefined) work[key]=takeAudio(selected[key]);
      if (current.feed) {
        work.video.duration ??= selected.duration;
        const playable=value=>typeof value==='string' ? /^https?:[/][/]/.test(value) :
          value && typeof value==='object' && Object.values(value).some(playable);
        if (!Object.entries(work.video).some(([key,value])=>/^(play|download|bit)/.test(key) && playable(value))) return null;
      }
      data = {aweme_detail:work};
    }
  } else if (u.hostname === 'www.xiaohongshu.com') {
    site = 'xiaohongshu'; id = u.pathname.match(/^\/(?:explore|discovery\/item)\/([a-f0-9]{24})\/?$/)?.[1];
    let component;
    for (let el=video;el && el!==document.body;el=el.parentElement) {
      if (el.__vueParentComponent) { component=el.__vueParentComponent;break; }
      if (el.id==='noteContainer') break;
    }
    const pinia=component?.appContext?.config?.globalProperties?.$pinia || document.querySelector('#app')?.__vue_app__?.config?.globalProperties?.$pinia;
    const noteState=pinia?.state?.value?.note ?? window.__INITIAL_STATE__?.note;
    const current=noteState?.currentNoteId;
    const currentId=typeof current === 'string' ? current : current?.value;

    if (explore) {
      if (!/^[a-f0-9]{24}$/.test(currentId || '')) return null;
      id=currentId;
      workUrl=u.origin+'/explore/'+id;
    }
    const container=explore && scope.closest?.('#noteContainer') || document.querySelector('#noteContainer');
    if (!id || currentId!==id || !visible(container)) return null;
    const map=noteState?.noteDetailMap;
    selected=(map?.value ?? map)?.[id]?.note;
    if (selected?.noteId !== id || selected.type !== 'video' || !video.closest('#noteContainer, .ameow-peek')) return null;
    const mask=video.closest?.('.note-detail-mask[note-id]')?.getAttribute?.('note-id');
    if (mask!=null && mask!==id) return null;
    if (stream) {
      // XHS renders some VODs as an unseekable MediaStream. Require the
      // owning mask, current note and a matching, timed rendition together.
      if (mask!==id || !container.contains(video) || !video.closest('.xhs-pip-player-el')) return null;
      const row=Object.values(selected.video?.media?.stream || {}).flat().find(row=>
        row?.width===video.videoWidth && row?.height===video.videoHeight && video.videoWidth>0 && video.videoHeight>0 &&
        Number.isFinite(row.duration) && row.duration>0 && /^https?:[/][/]/.test(row.masterUrl));
      if (row) duration=row.duration/1000;
      else if (Object.keys(selected.video?.media?.stream || {}).length || !Number.isFinite(duration) || duration<=0) return null;
    }
    playerEligible(selected,selected.video);
    const durations=Object.values(selected.video?.media?.stream || {}).flatMap(rows=>Array.isArray(rows) ? rows.map(row=>row.duration/1000) : []).filter(value=>Number.isFinite(value) && value>0);
    const owner=video.closest?.('[data-note-id]')?.getAttribute('data-note-id');
    if (owner!=null && owner!==id) return null;
    if (explore) {
      let vueId;
      for (let vm=component,depth=0;vm && depth<8;vm=vm.parent,depth++) {
        const props=vm.props;
        currentPlayerProps(props);
        const ids=[props?.noteId,props?.note?.noteId,props?.noteData?.noteId,props?.noteDetail?.noteId].filter(v=>v!=null);
        if (ids.some(v=>v!==id)) return null;
        vueId=ids[0];
        if (!vueId && (props?.video===selected.video || props?.videoInfo===selected.video) && selected.video) vueId=id;
        if (vueId!=null) break;
      }
      if (!mask && !owner && !vueId && /^https?:/.test(video.currentSrc)) {
        const streams=Object.values(selected.video?.media?.stream || {}).flat();
        if (!streams.some(row=>row?.masterUrl===video.currentSrc || Array.isArray(row?.backupUrls) && row.backupUrls.includes(video.currentSrc))) return null;
      } else if (!mask && !owner && !vueId) return null;
    }
    if (durations.length && !durations.some(value=>Math.abs(value-duration)<=.25)) return null;
    if (capture) {
      const media={stream:takeStreamGroups(selected.video?.media?.stream)};
      for (const key of ['audioStream','audio_stream']) if (selected.video?.media?.[key] !== undefined) media[key]=takeStreamGroups(selected.video.media[key]);
      if (selected.imageList !== undefined && (!Array.isArray(selected.imageList) || selected.imageList.length > 256)) fail();
      const note = {...fields(selected,['noteId','type','title',...audioFields]),user:fields(selected.user,['nickname']),video:{...fields(selected.video,audioFields),media,capa:fields(selected.video?.capa,['duration'])},imageList:(selected.imageList || []).map(image=>fields(image,['urlDefault','width','height']))};
      data = {note:{noteDetailMap:{[id]:{note}}}};
    }
  } else if (['weibo.com','www.weibo.com'].includes(u.hostname)) {
    site = 'weibo';
    // TV routes name the video object, not the post. Require both the player
    // owner and its local permalink to identify the same public post.
    const tv=u.pathname.match(/^[/]tv[/]show[/](1034:[1-9][0-9]{15})[/]?$/)?.[1];
    if (tv) {
      if (capture || u.port || u.hash || u.searchParams.has('layerid')) return null;
      for (let node=video,depth=0;node && depth<12;node=node.parentElement,depth++) {
        const component=node.__vue__, oid=component?.$props?.oid;
        if (oid==null) continue;
        const data=component.$data;
        const mid=String(data?.curWeiboData?.idstr ?? '');
        if (oid!==tv || !ownsVideo(node) || !/^[1-9][0-9]{15}$/.test(mid) ||
            String(data?.composerData?.mid)!==mid || String(data?.composerData?.id)!==mid) return null;
        let author;
        for (const link of node.querySelectorAll('a[href]')) {
          let post;
          try { post=new URL(link.getAttribute('href'),u); } catch { continue; }
          const parts=post.pathname.match(/^[/]([1-9][0-9]*)[/]([A-Za-z0-9]+)[/]?$/);
          if (!parts) continue;
          if (post.origin!==u.origin || post.username || post.password || weiboId(parts[2])!==mid ||
              (author && author!==parts[1])) return null;
          author=parts[1];
        }
        if (!author || !node.isConnected || document.hidden || location.href!==locationAtStart ||
            video.currentSrc!==sourceAtStart || !activeVideo(video)) return null;
        playerEligible(component.$props,data.curWeiboData,data.playerOptions);
        return {page_url:locationAtStart,id:mid,author,oid,ordinary_vod:true,duration,count:1,bound:true};
      }
      return null;
    }
    const match=u.pathname.match(/^\/([1-9][0-9]*)\/([A-Za-z0-9]+)\/?$/);
    const layers=u.searchParams.getAll('layerid');
    if (((layer && !home) || layers.length) && (layers.length!==1 || !/^[1-9][0-9]{15}$/.test(layers[0]))) return null;
    const detail=u.pathname.match(/^[/]detail[/]([1-9][0-9]{15})[/]?$/)?.[1];
    id=layer ? layers[0] : detail || (match && weiboId(match[2]));
    if (layers.length && layers[0]!==id) return null;
    if (!home && !id) return null;
    // The nearest card and nearest post-bearing component must both agree.
    let card = null, component, componentRoot, articleBinding;
    const readArticle = () => {
      // The viewer moves Video.js beside the post. Never search past its first article.
      const viewer=video.closest?.('.viewerVideoContainer');
      let root=video.closest?.('article'), owner=root;
      if (viewer) {
        if (!layer || !layers.length) return null;
        owner=viewer;
        for (let depth=0;depth<4;depth++) {
          owner=owner.parentElement;
          if (!owner || owner===document.body || owner===document.documentElement) return null;
          const articles=owner.querySelectorAll('article');
          if (articles.length>1) return null;
          if (articles.length) { root=articles[0];break; }
        }
      } else if (home && layers.length) return null;
      if (!root?.isConnected || !ownsVideo(owner) || root.querySelectorAll('article').length) return null;
      const headers=[...root.querySelectorAll('header')];
      if (headers.length!==1 || headers[0].closest('article')!==root) return null;
      const posts=[];
      for (const link of headers[0].querySelectorAll('a[href]')) {
        let href;try {href=new URL(link.getAttribute('href'),u);}catch {continue;}
        if (href.origin!==u.origin) continue;
        const detail=/^[/]detail[/][1-9][0-9]{15}[/]?$/.test(href.pathname);
        if (!detail && !/^\/[1-9][0-9]*\/[A-Za-z0-9]+\/?$/.test(href.pathname)) continue;
        if (href.username || href.password || href.hash || (match && !detail && href.pathname!==u.pathname)) return null;
        posts.push({link,href});
      }
      const ids=new Set(posts.map(post=>weiboId(post.href.pathname.split('/')[2])));
      const [postId]=ids;
      if (ids.size!==1 || !/^[1-9][0-9]{15}$/.test(postId) || (id && postId!==id)) return null;
      const mid=root.getAttribute?.('data-mid') ?? root.getAttribute?.('mid');
      if (mid!=null && weiboId(mid)!==postId) return null;
      const post=posts.find(({href})=>/^[/][1-9][0-9]*[/]/.test(href.pathname)) || posts[0];
      return {root,owner,postId,header:headers[0],link:post.link,href:post.href.href};
    };
    if (home || video.closest?.('.viewerVideoContainer')) {
      articleBinding=readArticle();
      if (!articleBinding) return null;
      id=articleBinding.postId;
      playerRoot=articleBinding.owner;
    }
    if (layer) workUrl=u.origin+'/detail/'+id;
    if (expected && (expected.site!==site || expected.id!==id)) fail();
    for (let el=video,depth=0;el && depth<12;el=el.parentElement,depth++) {
      if (!component && el.__vueParentComponent) {component=el.__vueParentComponent;componentRoot=el;}
      const cardId=el.getAttribute?.('data-mid') ?? el.getAttribute?.('mid');
      if (cardId === undefined || cardId === null) continue;
      if (weiboId(String(cardId))!==id || !ownsVideo(el)) fail();
      card={root:el,raw:String(cardId)};
      playerRoot=el;
      break;
    }
    for(let depth=0;component && depth<6;depth++,component=component.parent) {
      const props=component.props || {};
      currentPlayerProps(props);
      const candidates=[props.mblog,props.status];
      if (props.data && ['mblogid','bid','page_info','retweeted_status','text','text_raw'].some(key=>Object.hasOwn(props.data,key))) candidates.push(props.data);
      const posts=[...new Set(candidates.filter(value=>value && typeof value==='object'))];
      if (!posts.length) continue;
      if (posts.length!==1) fail();
      selected=posts[0];
      const ids=['id','idstr','mid','mblogid','bid'].filter(key=>selected[key]!==undefined).map(key=>weiboId(String(selected[key])));
      if (!ids.length || ids.some(value=>value!==id)) fail();
      const root=component.vnode?.el || componentRoot;
      if (!ownsVideo(root)) fail();
      playerProps=props;
      playerRoot=root;
      break;
    }
    if (!selected && !card && !articleBinding) {
      articleBinding=readArticle();
      if (!articleBinding) return null;
      playerRoot=articleBinding.root;
    }
    // Cards and components can establish ownership without reading the header.
    // Retain any verified permalink for the same post-fetch check as article binding.
    if (expected?.official && (layer || detail)) {
      articleBinding ??= readArticle();
      if (articleBinding && /^[/][1-9][0-9]*[/]/.test(new URL(articleBinding.href).pathname)) {
        workUrl=articleBinding.href;
      }
    }
    playerEligible(selected,selected?.page_info,selected?.page_info?.media_info,playerProps);
    if (capture) {
      if (!selected) {
        const stopped=new Promise((_,reject)=>{abortListener=()=>reject(Error('E_PAGE_TARGET'));captureAbort.signal.addEventListener('abort',abortListener,{once:true});});
        fetchTimer=setTimeout(()=>captureAbort.abort(),10000);
        try {
          const response=await Promise.race([fetch(u.origin+'/ajax/statuses/show?id='+encodeURIComponent(match?.[2] ?? id),{credentials:'same-origin',redirect:'error',signal:captureAbort.signal}),stopped]);
          if (!response.ok || Number(response.headers.get('Content-Length') || 0)>2*1024*1024) fail();
          const reader=response.body.getReader();let size=0;const chunks=[];
          try {while(true){const row=await Promise.race([reader.read(),stopped]);if(row.done)break;size+=row.value.byteLength;if(size>2*1024*1024)fail();chunks.push(row.value);}}
          finally {try {void reader.cancel().catch(()=>{});}catch{}}
          const bytes=new Uint8Array(size);let at=0;for(const chunk of chunks){bytes.set(chunk,at);at+=chunk.length;}selected=JSON.parse(new TextDecoder().decode(bytes));
        } catch {fail();}
      }
      if (weiboId(String(selected.idstr || selected.id || ''))!==id || ['id','idstr','mid','mblogid','bid'].some(key=>selected[key]!==undefined && weiboId(String(selected[key]))!==id) || selected.retweeted_status || selected.pic_ids?.length || selected.pics?.length || Object.keys(selected.pic_infos || {}).length || selected.mix_media_info || selected.mixed_media_info) fail();
      const source=selected.page_info?.media_info;
      if (!source || source.video_download_strategy?.abandon_download===1) fail();
      if (card && (!card.root.isConnected || String(card.root.getAttribute('data-mid') ?? card.root.getAttribute('mid'))!==card.raw)) fail();
      if (articleBinding) {
        const after=readArticle();
        if (!after || after.root!==articleBinding.root || after.owner!==articleBinding.owner || after.header!==articleBinding.header || after.link!==articleBinding.link || after.href!==articleBinding.href) fail();
      }
      playerEligible(selected,selected.page_info,source,playerProps);
      const imageUrl=value=>typeof value==='string' && /\.(jpe?g|png|webp)(?:[?#]|$)/i.test(value);
      const media=fields(source,['duration',...audioFields]);
      for(const key of ['stream_url','stream_url_hd','mp4_sd_url','mp4_hd_url','mp4_720p_mp4','mp4_1080p_mp4','hevc_mp4_hd','hevc_mp4_720p','hevc_mp4_1080p','h265_mp4_hd','h265_mp4_ld','h265_mp4_720p','h265_mp4_1080p','replay_hd']) {
        if (typeof source[key]==='string' && !imageUrl(source[key])) media[key]=urls(source[key]);
      }
      if (source.playback_list !== undefined) {
        if (!Array.isArray(source.playback_list) || source.playback_list.length>128) fail();
        media.playback_list=source.playback_list.map(row=>row.play_info || row).filter(row=>!String(row.mime || '').toLowerCase().startsWith('image/') && !String(row.label || '').toLowerCase().startsWith('scrubber_') && !imageUrl(row.url)).map(row=>({play_info:fields(row,['url','label','quality_desc','bitrate',...byteFields,'width','height','video_codecs','video_codec','audio_codecs','audio_codec','mime','duration'])}));
      }
      data={...fields(selected,['id','idstr','mid','mblogid','bid']),user:fields(selected.user,['screen_name']),page_info:{...fields(selected.page_info,['object_id','page_id']),media_info:media}};
    }
  } else return null;
  if (expected && (expected.site!==site || expected.id!==id)) fail();
  if (navigated || location.href!==locationAtStart || document.hidden || video.currentSrc!==sourceAtStart || !activeVideo(video) || !ownsVideo(playerRoot) || (stream ? video.srcObject!==stream || !stream.active : !Number.isFinite(video.duration) || video.duration<=0)) fail();
  if (current) {
    const after=douyinPlayer();
    if (after?.video!==video || after.id!==current.id || video.duration!==duration || (playerProps.awemeInfo ?? playerProps.aweme_info)!==selected) fail();
  }
  // Finite current-work eligibility is observed, not a site attestation of absent ads/live state.
  const documentUrl=douyin ? locationAtStart.split('#')[0] : locationAtStart;
  const evidence={page_url:documentUrl,id,currentId:id,noteType:'video',ordinary_vod:true,duration,count:1,bound:true};
  if (current?.feed) evidence.foreground=true;
  if (home) evidence.articleId=id;
  if (!capture) return evidence;
  const body=JSON.stringify(data);
  if (new TextEncoder().encode(body).length>256*1024) throw Error('E_PAGE_TOO_LARGE');
  return {site,work_id:id,url:site==='douyin' ? u.origin+'/video/'+id : workUrl,document_url:documentUrl,body};
  } finally {if(capture){clearTimeout(fetchTimer);if(abortListener)captureAbort.signal.removeEventListener('abort',abortListener);captureAbort.abort();globalThis.navigation?.removeEventListener('navigate',onNavigation);globalThis.removeEventListener?.('pagehide',onNavigation);globalThis.removeEventListener?.('popstate',onNavigation);}}
  }
}

export function currentWork(target) {
  const match=/^(douyin|xiaohongshu|weibo):([^:]+)$/.exec(target?.key || '');
  return match ? {site:match[1],id:match[2]} : null;
}
export async function captureForSubmit(api,sender,target,generation,official=false) {
  const expected=currentWork(target);
  if (!expected || !sender.documentId || sender.frameId!==0) throw Error('E_PAGE_TARGET');
  const tab=await api.tabs.get(sender.tab.id);
  if (!tab.active || tab.discarded) throw Error('E_PAGE_TARGET');
  const token=crypto.randomUUID();
  const execution={tabId:sender.tab.id,documentIds:[sender.documentId]};
  const [start]=await api.scripting.executeScript({target:execution,world:'ISOLATED',func:(token,key,generation,popupEpoch)=>{
    if (popupEpoch!=null) {
      if (globalThis.ameowPopupMedia?.()?.epoch!==popupEpoch) return null;
      return {token,epoch:popupEpoch};
    }
    const tools=globalThis.ameowPageTools;
    if (!tools?.binding || tools.binding.key!==key) return null;
    if (key.startsWith('douyin:') && tools.boundSource && tools.video?.currentSrc!==tools.boundSource) return null;
    if (generation!=null) {
      if (tools.optionsGeneration!==generation || (tools.qualityMenu?.hidden!==false && tools.qualityRead?.generation!==generation)) return null;
    } else if (!tools.explicitCapture) return null;
    globalThis[generation==null?'ameowCaptureGuard':'ameowQualityGuard']={token,key:tools.binding.key,epoch:tools.bindingEpoch,url:location.href,generation,video:tools.video,source:tools.video?.currentSrc,stream:tools.video?.srcObject};
    return {token,epoch:tools.bindingEpoch};
  },args:[token,target.key,generation??null,sender.popup ? sender.epoch : null]});
  if (start?.documentId!==sender.documentId || start.result?.token!==token) throw Error('E_PAGE_TARGET');
  try {
  const [result]=await api.scripting.executeScript({target:execution,world:'MAIN',func:captureCurrentWork,args:[{...expected,official},true]});
  const [finish]=await api.scripting.executeScript({target:execution,world:'ISOLATED',func:(token,popupEpoch,reading)=>{
    if (popupEpoch!=null) return globalThis.ameowPopupMedia?.()?.epoch===popupEpoch;
    const slot=reading?'ameowQualityGuard':'ameowCaptureGuard';
    const guard=globalThis[slot];
    if (guard?.token!==token) return false;
    delete globalThis[slot];
    const tools=globalThis.ameowPageTools;
    return guard.key===tools?.binding?.key && guard.epoch===tools.bindingEpoch && guard.url===location.href &&
      guard.video===tools.video && guard.source===tools.video?.currentSrc && guard.stream===tools.video?.srcObject && (!guard.video || guard.video.isConnected) &&
      (guard.generation==null ? tools.explicitCapture===true : guard.generation===tools.optionsGeneration &&
        (tools.qualityMenu?.hidden===false || tools.qualityRead?.generation===guard.generation));
  },args:[token,sender.popup ? sender.epoch : null,generation!=null]});
  const currentTab=await api.tabs.get(sender.tab.id);
  if (result?.documentId!==sender.documentId || !result.result || finish?.documentId!==sender.documentId || finish.result!==true || !currentTab.active) throw Error('E_PAGE_TARGET');
  if (result.result.site!==expected.site || result.result.work_id!==expected.id) throw Error('E_PAGE_TARGET');
  if (result.result.url!==target.url) {
    const link=new URL(result.result.url),doc=new URL(result.result.document_url);
    if (!official || expected.site!=='weibo' || link.origin!==doc.origin || link.username || link.password || link.hash ||
        !/^[/][1-9][0-9]*[/][A-Za-z0-9]+[/]?$/.test(link.pathname)) throw Error('E_PAGE_TARGET');
  }
  return {...result.result,tab_id:sender.tab.id,document_id:sender.documentId,page_epoch:start.result.epoch};
  } finally {
    await api.scripting.executeScript({target:execution,world:'ISOLATED',func:(token,slot)=>{if(globalThis[slot]?.token===token)delete globalThis[slot];},args:[token,generation==null?'ameowCaptureGuard':'ameowQualityGuard']}).catch(()=>{});
  }
}
