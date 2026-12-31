import { build } from 'esbuild';
import { mkdir, copyFile, writeFile, readFile, readdir } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
const out = new URL('./dist/', import.meta.url);
const manifest = JSON.parse(await readFile(new URL('manifest.json', import.meta.url)));
if (manifest.optional_host_permissions || JSON.stringify([...manifest.host_permissions].sort()) !== JSON.stringify(['http://*/*','https://*/*'])) {
  throw Error('Expected only HTTP and HTTPS host access at installation');
}
const extensionId = [...createHash('sha256').update(Buffer.from(manifest.key, 'base64')).digest().subarray(0, 16)]
  .map(b => String.fromCharCode(97 + (b >> 4), 97 + (b & 15))).join('');
const source = createHash('sha256');
source.update('src/x-player.mjs'); source.update(await readFile(new URL('src/x-player.mjs', import.meta.url)));
source.update('src/pinterest-player.mjs'); source.update(await readFile(new URL('src/pinterest-player.mjs', import.meta.url)));
for (const file of ['manifest.json','popup.html','popup.css','build.mjs','package-lock.json','src/core.mjs','src/background.mjs','src/popup.mjs','src/popup-download.mjs','src/player.mjs','src/popup-probe.mjs','src/page.mjs','src/icons/scissors.svg','src/icons/marker-range-in.svg','src/icons/marker-range-out.svg','third-party/lucide-LICENSE','src/page-core.mjs','src/page-background.mjs','src/current-page.mjs','src/page-ui.css','src/page.css','../assets/brand/tray/macos/ameow-menu-bar-white.svg','../assets/brand/ameow.ico']) {
  source.update(file); source.update(await readFile(new URL(file, import.meta.url)));
}
for(const name of ['download','copy','check','rotate-ccw','circle-alert','info','chevron-down']) {
  const file='../assets/'+name+'.svg'; source.update(file); source.update(await readFile(new URL(file,import.meta.url)));
}
for (const file of ['src/appearance.mjs','src/cat-art.mjs','src/classic-cat.mjs',...['light','night','blue','apricot'].map(name=>'../assets/mascot/'+name+'-02-corner.svg'),...(await readdir(new URL('src/cats/', import.meta.url))).sort().map(name => 'src/cats/' + name)]) {
  source.update(file); source.update(await readFile(new URL(file, import.meta.url)));
}
source.update('src/reload.mjs'); source.update(await readFile(new URL('src/reload.mjs', import.meta.url)));
const identity = { version: manifest.version, extensionId, sourceSha256: source.digest('hex'),
  capabilities: ['self_reload_v1', 'session_sync_v1', 'page_tools_v1', 'page_submit_v1', 'clip_v1', 'precise_clip_v1', 'cat_appearance_v1', 'quality_submit_v1', 'cover_submit_v1', 'task_status_v1', 'current_page_video_v1', 'current_page_ready_v1', 'quality_options_v1', 'exact_quality_v1', 'quality_context_v1', 'indexed_x_video_v1'] };
// Identity reports must also fit older Hosts. Negotiate new operations via ping.
if (identity.capabilities.length > 16) throw Error('Too many extension identity capabilities');
await mkdir(out, { recursive: true });
await build({ entryPoints: ['src/popup.mjs'], outdir: fileURLToPath(out), bundle: true, format: 'esm', target: 'chrome120', minify: false, loader:{'.svg':'text','.png':'dataurl'},
  define: { __AMEOW_EXTENSION_IDENTITY__: JSON.stringify(identity) } });
// executeScript serializes a function without its imports. Bundle the shared
// selectors inside that function and keep the signed file set unchanged.
const probe = await build({entryPoints:['src/popup-probe.mjs'],bundle:true,format:'iife',target:'chrome120',write:false});
await build({entryPoints:['src/background.mjs'],outdir:fileURLToPath(out),bundle:true,format:'esm',target:'chrome120',
  banner:{js:'function probePopupPlayer() {\n'+probe.outputFiles[0].text+'\n}'},
  define:{__AMEOW_EXTENSION_IDENTITY__:JSON.stringify(identity)}});
await build({ entryPoints: ['src/page.mjs'], outdir: fileURLToPath(out), bundle: true, format: 'iife', target: 'chrome120', loader: { ".svg": "text", ".css": "text", '.png':'dataurl' } });
await mkdir(new URL('cats/', out), {recursive:true});
for (const name of await readdir(new URL('src/cats/', import.meta.url))) if (name.endsWith('.png')) await copyFile(new URL('src/cats/' + name, import.meta.url), new URL('cats/' + name, out));
await copyFile(new URL('../assets/brand/tray/macos/ameow-menu-bar-white.svg', import.meta.url), new URL('ameow-cat.svg', out));
await copyFile(new URL('src/page.css', import.meta.url), new URL('page.css', out));
for (const file of ['manifest.json', 'popup.html', 'popup.css']) await copyFile(new URL(file, import.meta.url), new URL(file, out));
// Reuse the approved application icon's PNG frames without redrawing or resampling.
const appIcon = await readFile(new URL('../assets/brand/ameow.ico', import.meta.url));
await mkdir(new URL('icons/', out), { recursive: true });
for (const [size, path] of Object.entries({ ...manifest.icons, ...manifest.action.default_icon })) {
  const entries = Array.from({ length: appIcon.readUInt16LE(4) }, (_, i) => 6 + i * 16);
  const entry = entries.find(p => (appIcon[p] || 256) === Number(size) && (appIcon[p + 1] || 256) === Number(size));
  if (entry === undefined) throw Error(`Missing approved Ameow icon frame: ${size}`);
  const offset = appIcon.readUInt32LE(entry + 12);
  const png = appIcon.subarray(offset, offset + appIcon.readUInt32LE(entry + 8));
  if (png.subarray(0, 8).toString('hex') !== '89504e470d0a1a0a') throw Error(`Ameow icon frame is not PNG: ${size}`);
  await writeFile(new URL(path, out), png);
}
const licenses = await Promise.all(['tldts', 'tldts-core'].map(async name => name + '\n' + await readFile(new URL('node_modules/' + name + '/LICENSE', import.meta.url), 'utf8')));
licenses.push('Lucide icons (page tools and Popup)\n' + await readFile(new URL('third-party/lucide-LICENSE', import.meta.url), 'utf8'));
await writeFile(new URL('LICENSES.txt', out), licenses.join('\n\n'));
await writeFile(new URL('build.json', out), JSON.stringify(identity, null, 2));
if (process.argv.includes('--reload-dev')) {
  // The debug host alone reads this inventory, outside the unpacked directory.
  const files = ['background.js', 'popup.js', 'page.js', 'page.css', 'build.json', 'manifest.json',
    'popup.html', 'popup.css', 'ameow-cat.svg', 'LICENSES.txt',
    ...Object.values({ ...manifest.icons, ...manifest.action.default_icon }),
    ...(await readdir(new URL('src/cats/', import.meta.url))).filter(n => n.endsWith('.png')).map(n => 'cats/' + n)];
  const records = await Promise.all(files.map(async path => {
    const data = await readFile(new URL(path, out));
    return { path, bytes: data.length, sha256: createHash('sha256').update(data).digest('hex') };
  }));
  await writeFile(new URL('reload-dev.local', import.meta.url), JSON.stringify(records));
}
console.log(`Extension ${manifest.version}: ${extensionId}`);
