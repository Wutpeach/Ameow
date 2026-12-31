import { pinterestHost } from './pinterest-player.mjs';
import { qualityReason,qualityMenuLevels, qualitySize, artifactDelivery, audioStatus } from './page-core.mjs';
import { QUALITY_PRESETS } from './appearance.mjs';

export function setupDownload({tab,host,t,refresh,makeIcon}) {
  const byId = id => document.getElementById(id);
  const split = byId('download-split'), main = byId('download'), arrow = byId('download-options');
  const menu = byId('download-menu'), status = byId('download-status');
  split.hidden = !host || pinterestHost(host);
  if (!host) return () => {};
  const names = {Highest:t('最高','Best'), Balanced:t('均衡','Balanced'), Saver:t('省流','Saver')};
  const changed = t('视频已切换，请重新打开扩展。','Video changed. Reopen the popup.');
  const retry = t('重新连接','Reconnect');
  const label = main.lastChild;
  const title = label.textContent.trim();
  main.setAttribute('aria-live','polite');
  let target, busy = false, acknowledged = false, unavailable = false, generation = 0, connection = 'checking', timer;
  function render() {
    if (pinterestHost(host)) split.hidden = !target;
    const offline = connection === 'unavailable';
    main.disabled = busy || (!offline && !target);
    arrow.disabled = busy || !target || offline;
    const text = acknowledged ? t('已加入队列','Added to queue') : offline ? retry :
      unavailable ? t('未识别到视频','No video found') : title;
    if (label.textContent !== text) {
      main.firstElementChild.replaceWith(makeIcon(acknowledged ? 'check' : offline ? 'refresh' : 'download'));
      label.textContent = text;
    }
  }
  function notice(text = '', delay = 0) {
    clearTimeout(timer);
    status.hidden = !text;
    status.textContent = text;
    if (delay) timer = setTimeout(() => notice(),delay);
  }
  async function request(action, fields = {}) {
    const result = await chrome.runtime.sendMessage({action,tab_id:tab.id,page_url:tab.url,...target,...fields});
    if (!result?.ok) throw Error(result?.error || 'E_BRIDGE');
    return result.value;
  }
  function close(focus = false) {
    generation++;
    menu.hidden = true;
    arrow.setAttribute('aria-expanded','false');
    if (focus) arrow.focus();
  }
  function failure(error) {
    const code = error.message;
    if (['E_PAGE_TARGET','E_PAGE_DISABLED','E_PERMISSION'].includes(code)) {
      target = null; unavailable = true;
      notice(code === 'E_PERMISSION' ? t('请允许访问此网站后重试。','Allow access to this site and retry.') : changed);
    } else if (code.startsWith('E_QUALITY')) notice(t('画质不可用，请重新选择。','Quality unavailable. Choose again.'),4000);
    else if (code === 'E_PAGE_PENDING') notice(t('此视频正在提交。','Already submitting this video.'),2200);
    else if (code === 'E_CURRENT_PAGE_UNAVAILABLE') notice(t('请先在桌面端配置页面解析器。','Set up the page extractor in Ameow first.'),4500);
    else if (code === 'E_AUDIO_UNSUPPORTED') notice(t('请更新桌面应用后下载音频。','Update Ameow to download audio.'),4000);
    else if (code === 'E_COVER_UNSUPPORTED') notice(t('请更新桌面应用后下载封面。','Update Ameow to download covers.'),4000);
    else notice(t('未确认受理，请先检查桌面队列。','Check the desktop queue before retrying.'),4500);
    render();
  }
  async function artifactResult(task_id,kind) {
    for (let n=0; n<30; n++) {
      await new Promise(resolve => setTimeout(resolve,1000));
      let task;
      try { task = await request('popup-'+kind+'-status',{task_id}); }
      catch (error) {
        if (error.message === 'E_PAGE_TARGET') throw error;
        notice(kind === 'audio' ? audioStatus('unverified',t) : t('封面已受理，请在桌面端查看结果。','Cover queued. Check Ameow for the result.'),3500);
        return;
      }
      const state = artifactDelivery(task,kind);
      if (state === 'running') continue;
      notice(kind === 'audio' ? audioStatus(state,t) : state === 'saved' ? t('封面已保存','Cover saved') : state === 'missing' ? t('没有可用封面','No cover available') : t('封面未保存，请检查桌面队列。','Cover not saved. Check the desktop queue.'),3500);
      return;
    }
    notice(kind === 'audio' ? audioStatus('unverified',t) : t('请在桌面队列查看封面结果。','Check the desktop queue for the cover.'),3500);
  }
  async function submit(choice, catalogue) {
    if (busy || !target) return;
    busy = true;
    close(); render(); notice();
    const artifact = choice === 'cover' || choice === 'audio';
    try {
      const fields = typeof choice === 'number' ? {exact_short_edge:choice,catalogue} : artifact ? {} : {quality:choice};
      const accepted = await request(artifact ? 'popup-'+choice : 'popup-submit',{...fields,request_id:crypto.randomUUID()});
      if (!accepted?.task_id) throw Error('E_BRIDGE');
      if (artifact) {
        notice(choice === 'audio' ? t('音频已加入队列','Audio queued') : t('封面已加入队列','Cover queued'),1400);
        await artifactResult(accepted.task_id,choice);
      } else {
        acknowledged = true;
        render();
        await new Promise(resolve => setTimeout(resolve,820));
      }
    } catch (error) { failure(error); }
    finally { acknowledged = false; busy = false; render(); }
  }
  async function open(keyboard) {
    if (busy || !target || arrow.disabled) return;
    const id = ++generation;
    const active = () => id === generation && !menu.hidden;
    menu.replaceChildren(); menu.hidden = false; notice();
    arrow.setAttribute('aria-expanded','true');
    let catalogue;
    function add(name, detail, choice, fn) {
      const row = document.createElement('button'), info = document.createElement('small');
      row.type = 'button'; row.setAttribute('role','menuitem');
      row.append(name,info); info.textContent = detail;
      if (choice != null) row.dataset.choice = choice;
      row.onclick = event => {
        if (!event.isTrusted || !active()) return;
        if (fn) fn(); else void submit(choice,catalogue);
      };
      menu.append(row);
      return row;
    }
    const first = add(t('按默认下载','Use default'),'');
    const audio = add(t('仅下载音频','Download audio only'),'','audio');
    const cover = add(t('下载封面','Download cover'),'','cover');
    const hint = document.createElement('p');
    hint.textContent = t('正在读取可用画质…','Checking resolutions…'); menu.append(hint);
    if (keyboard) first.focus();
    try {
      const options = await request('popup-options',{generation:id});
      if (!active()) return;
      catalogue = options.catalogue;
      first.querySelector('small').textContent = names[options.default_quality] || '';
      if (!options.audio) {
        if (document.activeElement === audio) first.focus();
        audio.remove();
      }
      if (!options.cover) {
        if (document.activeElement === cover) first.focus();
        cover.remove();
      }
      const {primary,all} = qualityMenuLevels(options.levels || []);
      const presets = QUALITY_PRESETS.filter(p => options.quality?.includes(p));
      if (!all.length) {
        hint.textContent = presets.length ? qualityReason(options.reason,t) || t('本次策略 · 未获取到具体画质','Presets only · No resolutions') : t('仅支持默认下载','Default only');
        const limits = [t('最佳可用','Best available'),t('最高 1080p','Up to 1080p'),t('最高 480p','Up to 480p')];
        for (const preset of presets) add(names[preset],limits[QUALITY_PRESETS.indexOf(preset)],preset);
        return;
      }
      hint.textContent = t('本次指定','This download');
      function show(rows) {
        for (const row of rows) {
          const edge = row.short_edge;
          const info = [row.audio==='absent' ? t('无音轨','No audio') : '', qualitySize(row) || row.width+' × '+row.height].filter(Boolean);
          add(edge+'p',info.join(' · '),edge);
        }
      }
      show(primary);
      if (primary.length < all.length) add(t('更多画质','More resolutions'),'⌄',null,() => {
        while (hint.nextSibling) hint.nextSibling.remove();
        show(all); hint.nextSibling.focus();
      });
    } catch (error) {
      if (!active()) return;
      if (['E_PAGE_TARGET','E_PAGE_DISABLED','E_PERMISSION'].includes(error.message)) { close(true); failure(error); }
      else hint.textContent=t('未能读取画质，可按默认下载。','Could not check resolutions. Use default instead.');
    }
  }
  main.onclick = event => {
    if (!event.isTrusted || busy) return;
    if (connection === 'unavailable') { close(); void refresh(); }
    else void submit();
  };
  arrow.onclick = event => {
    if (event.isTrusted) menu.hidden ? void open(!event.detail) : close();
  };
  arrow.onkeydown = event => {
    if (event.isTrusted && event.key==='ArrowDown') { event.preventDefault(); if (menu.hidden) void open(true); else menu.querySelector('button')?.focus(); }
  };
  menu.onkeydown = event => {
    const rows = [...menu.querySelectorAll('button')], index = rows.indexOf(document.activeElement);
    const next = {ArrowDown:index+1,ArrowUp:index-1,Home:0,End:rows.length-1}[event.key];
    if (next != null) { event.preventDefault(); rows[(next+rows.length)%rows.length].focus(); }
  };
  document.addEventListener('keydown',event => {
    if (event.key==='Escape' && !menu.hidden) { event.preventDefault(); event.stopPropagation(); close(true); }
  },true);
  for (const name of ['pointerdown','focusin']) document.addEventListener(name,event => {
    if (!menu.hidden && !menu.contains(event.target) && !split.contains(event.target)) close();
  });
  chrome.runtime.onMessage?.addListener(({action,domain,reason}) => {
    if (action!=='quality-invalidated' || menu.hidden || (domain && host!==domain && !host.endsWith('.'+domain))) return;
    if (reason!=='cookies') return close();
    generation++;
    const retry=document.createElement('button');
    retry.type='button';retry.setAttribute('role','menuitem');
    retry.textContent=t('会话已变化，重新读取画质','Session changed. Reload resolutions');
    retry.onclick=event=>{if(event.isTrusted) void open(!event.detail)};
    const focused=menu.contains(document.activeElement);
    menu.replaceChildren(retry);
    if (focused) retry.focus();
  });
  request('popup-binding').then(value => {
    target = value;
    unavailable = !value;
    render();
  },error => {
    unavailable = true;
    if (error.message === 'E_PERMISSION') notice(t('请允许访问此网站。','Allow access to this site.'));
    render();
  });
  return kind => { connection = kind; if (kind === 'unavailable') close(); render(); };
}
