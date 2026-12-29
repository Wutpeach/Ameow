// Only the page-local Chrome API boundary is replaced; the popup itself is the product bundle.
const samples = globalThis.ameowPopupSamples;
const params = new URLSearchParams(location.search);
Object.defineProperty(navigator, 'language', {value: params.get('lang') === 'en' ? 'en' : 'zh-CN'});
Object.defineProperty(navigator, 'userAgent', {value: navigator.userAgent + ' Edg/130.0.0.0'});
Object.defineProperty(navigator, 'clipboard', {value: {writeText: async text => { globalThis.manualCopiedDiagnostic = text; }}});
let state = params.get('sample') || 'not_authorized';
if (!Object.hasOwn(samples.status_response, state)) state = 'not_authorized';
const preferenceKey = 'manual-page-tools-' + samples.site;
const stored = sessionStorage.getItem(preferenceKey);
let enabled = stored === null ? samples.other_messages.pages_status.value.enabled : stored === 'on';
const permission = params.get('tools') !== 'permission_unavailable';
if (!permission) enabled = false;
// Show the real options but stop every submission at the example boundary.
document.addEventListener('click', event => {
  const button = event.target.closest('#download, #download-menu button');
  if (!button || (button.id !== 'download' && !button.hasAttribute('data-choice') && button.previousElementSibling)) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  const status = document.getElementById('download-status');
  status.hidden = false;
  status.textContent = params.get('lang') === 'en'
    ? 'Example only. No task was sent.' : '演示中不会提交任务。';
}, true);
globalThis.chrome = {
  tabs: {query: async () => [structuredClone(samples.tab)]},
  permissions: {request: async () => permission},
  runtime: {sendMessage: async message => {
    if (message.action === 'appearance') return {ok:true,value:{theme:document.documentElement.dataset.theme || 'light'}};
    if (message.action === 'pages-status') return {ok:true,value:{enabled,access:permission}};
    if (message.action === 'popup-binding') return {ok:true,value:permission ? {key:'manual:video'} : null};
    if (message.action === 'popup-options') return {ok:true,value:{
      default_quality:'Balanced', audio:true, cover:true, catalogue:'demo',
      levels:[1080,720,480].map(short_edge => ({short_edge,height:short_edge,width:Math.round(short_edge*16/9)}))
    }};
    if (message.action === 'pages-set') { enabled = message.enabled; sessionStorage.setItem(preferenceKey,enabled ? 'on' : 'off'); return {ok:true,value:{enabled}}; }
    if (message.action === 'status') return structuredClone(samples.status_response[state]);
    if (message.action === 'authorize' || message.action === 'sync') {
      state = 'saved'; return {ok:true,value:{[samples.site]:'synced'}};
    }
    if (message.action === 'revoke') { state = 'not_authorized'; return {ok:true,value:{[samples.site]:'revoked'}}; }
    throw Error('Unsupported example action');
  }}
};
addEventListener('message', event => {
  if (event.source !== parent || event.origin !== location.origin || event.data?.kind !== 'manual-theme') return;
  document.documentElement.dataset.theme = event.data.theme;
});
addEventListener('load', () => parent.postMessage({kind:'manual-popup-ready'},location.origin));
new ResizeObserver(() => parent.postMessage({kind:'manual-popup-size',height:document.querySelector('main').getBoundingClientRect().height},location.origin)).observe(document.querySelector('main'));
