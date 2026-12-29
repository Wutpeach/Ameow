import { mediaForPage } from './player.mjs';
import { xHost, XPlayers } from './x-player.mjs';

// Injected in the isolated world, including when automatic page tools are off.
// Keep no media URLs in the popup, and no strong references to detached players.
const xPlayers = xHost(location.hostname) && new XPlayers();
const select = () => {
  const tools = globalThis.ameowPageTools || {};
  return xPlayers ? (tools.xPlayers || xPlayers).select(tools) : mediaForPage(tools.video);
};
const initial = !document.hidden && select();
globalThis.ameowPopupMedia = initial ? bind(initial) : null;

function bind({video, target}) {
  const ref = new WeakRef(video), source = video.currentSrc, stream = video.srcObject;
  const href = location.href, entry = globalThis.navigation?.currentEntry?.id;
  const epoch = crypto.getRandomValues(new Uint32Array(1))[0];
  return () => {
    if (document.hidden || href !== location.href || entry !== globalThis.navigation?.currentEntry?.id) return null;
    const media = select(), current = ref.deref();
    if (!current || media?.video !== current || current.currentSrc !== source || current.srcObject !== stream ||
        media.target?.url !== target?.url) return null;
    return {epoch, duration:current.duration, stream:!!stream, evidence:media.evidence};
  };
}
