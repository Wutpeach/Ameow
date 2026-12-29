// Check the actual delivered media, local references, and GitHub-rendered reading view.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile, writeFile, mkdir, stat } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { resolve, dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const output = join(root, 'docs/readme-media/.work/check');
const port = Number(process.env.README_PREVIEW_PORT || 8871);
if (!Number.isInteger(port) || port < 1024 || port > 65535) throw Error('README_PREVIEW_PORT must be an integer from 1024 to 65535');
const origin = `http://127.0.0.1:${port}`;
const previewURL = (lang = 'zh', theme = 'light') => {
  const url = process.env.README_PREVIEW_FILE ? pathToFileURL(resolve(process.env.README_PREVIEW_FILE)) : new URL(origin);
  url.searchParams.set('lang', lang); url.searchParams.set('theme', theme);
  return url.href;
};
await mkdir(output, { recursive: true });
const images = ['desktop-cat', 'paste-link', 'clip-selection', 'session-sync'];
const posters = ['desktop-cat-poster', 'paste-link-poster', 'clip-poster', 'session-sync-poster'];
const report = { media: [], views: [] };
for (const [index, name] of images.entries()) {
  const file = join(root, 'docs/images/readme', name + '.gif');
  const probe = JSON.parse(execFileSync('ffprobe', ['-v','error','-show_entries','stream=width,height,nb_frames,duration','-of','json',file], { encoding:'utf8' })).streams[0];
  assert(+probe.nb_frames > 1 && +probe.duration >= 4 && +probe.duration <= 10, name);
  // Decode every frame, including the last one, instead of relying on a header probe.
  execFileSync('ffmpeg', ['-v','error','-i',file,'-f','null','-'], { stdio:'pipe' });
  const size = (await stat(file)).size;
  const poster = join(root, 'docs/images/readme', posters[index] + '.png');
  assert((await stat(poster)).size > 0);
  report.media.push({ name, ...probe, bytes:size });
}
// Keep the native demonstrations and the current clip capture pinned.
const preserved = {
  'desktop-cat.gif': 'e773eabe1a47107519b1b2ddb8b482bf8ce9cb5e66bfd02e19b726f1416a8caf',
  'desktop-cat-poster.png': '82ca1279f3b6a064d828178345a3129ea440bbaf7a90900567bc94f80bfa960b',
  'paste-link.gif': 'cd894a9370797d40f0d6056b9cf8104af69655715195826688db400473ab0c82',
  'paste-link-poster.png': '8f57a0560983e85d0866718311b0687169d4c566eca96052d35a4a1f472c2c17',
  'clip-selection.gif': '13c979579209022032de59a30dfd181ada661d0ea854a4daa433bb54e1b092a8',
  'clip-poster.png': '6aec763f0c83619a843bc86e2bac37daf7eb0f7a06382e9b86498e5afd028064',
};
for (const [name, expected] of Object.entries(preserved)) {
  assert.equal(createHash('sha256').update(await readFile(join(root,'docs/images/readme',name))).digest('hex'), expected, name + ' must retain its reviewed bytes');
}
for (const file of ['README.md', 'README.en.md']) {
  const source = await readFile(join(root,file), 'utf8');
  assert.equal(source.split('<picture>').length - 1, 5);
  for (const match of source.matchAll(/(?:src|srcset|href)="([^\"]+)"|\]\(([^)]+)\)/g)) {
    const link = match[1] || match[2];
    if (!/^https?:/.test(link)) await stat(join(root,link));
  }
}
const module = process.env.PLAYWRIGHT_MODULE || join(root, 'browser-extension/node_modules/playwright-core/index.mjs');
const { chromium } = await import(pathToFileURL(module));
const browser = await chromium.launch({ headless:true, executablePath:process.env.CHROMIUM_PATH, args:['--disable-extensions','--no-first-run','--mute-audio'] });
try {
  for (const lang of ['zh','en']) for (const theme of ['light','dark']) for (const width of [980,390,320]) {
    const page = await browser.newPage({ viewport:{ width,height:900 }, colorScheme:theme });
    const errors = [];
    const requests = [];
    page.on('pageerror', e => errors.push(e.message));
    page.on('request', r => requests.push(r.url()));
    await page.goto(previewURL(lang, theme), { waitUntil:'networkidle' });
    await page.locator('article img').evaluateAll(images => Promise.all(images.map(image => image.decode())));
    const metrics = await page.evaluate(() => ({ width:innerWidth, scroll:document.documentElement.scrollWidth, images:[...document.querySelectorAll('article picture img')].map(i => ({ source:i.currentSrc.startsWith('data:') ? i.currentSrc.split(',')[0] + ',' : i.currentSrc, naturalWidth:i.naturalWidth, width:i.getBoundingClientRect().width, alt:i.alt })), headings:[...document.querySelectorAll('article h3')].map(h => h.textContent), background:getComputedStyle(document.body).backgroundColor }));
    const badges = await page.locator('article a img:not(picture img)').evaluateAll(images => images.map(i => ({
      alt:i.alt, width:i.naturalWidth, height:i.naturalHeight, top:Math.round(i.getBoundingClientRect().top),
    })));
    const links = page.locator('article a[href="https://github.com/Wutpeach/Ameow/releases/latest"]');
    assert.equal(await links.count(), 3);
    const nav = links.first().locator('xpath=ancestor::p[1]');
    const lines = await nav.locator('a').evaluateAll(items => items.map(a => {
      const range = document.createRange();
      range.selectNodeContents(a);
      return [...range.getClientRects()].map(r => Math.round(r.top));
    }));
    assert.equal(lines.length, 4);
    assert(Math.max(...lines.flat()) - Math.min(...lines.flat()) < 8, 'README navigation should fit on one line');
    assert(metrics.scroll <= width, JSON.stringify(metrics));
    assert.equal(metrics.headings.length, 6);
    assert(metrics.images.every(image => image.naturalWidth > 0 && image.width <= width && image.alt));
    assert.deepEqual(errors, []);
    if (process.env.README_PREVIEW_FILE) assert(requests.every(url => /^(file|data):/.test(url)), 'Single-file preview requested an external resource');
    assert.equal(metrics.images.length, 5);
    assert.equal(badges.length, 4);
    assert(badges.every(badge => badge.alt && badge.width > 0 && badge.height === 20));
    assert.equal(badges[0].top, badges[1].top);
    assert.equal(badges[2].top, badges[3].top);
    if (width === 980) assert.equal(badges[0].top, badges[3].top);
    for (const image of metrics.images) {
      assert(image.source.endsWith('-' + theme + '.webp') || image.source.startsWith('data:image/webp;'));
    }
    const sections = page.locator('article details');
    assert.equal(await sections.count(), 4);
    for (const section of await sections.all()) {
      await section.locator('summary').click();
      assert(await section.evaluate(el => el.open && document.documentElement.scrollWidth <= innerWidth));
      await section.locator('summary').click();
    }
    await page.locator('article').screenshot({ path:join(output,[lang,theme,width].join('-') + '.png') });
    report.views.push({ lang,theme,badges,...metrics });
    await page.close();
  }
  report.pass = true;
} finally { await browser.close(); await writeFile(join(output,'result.json'), JSON.stringify(report,null,2)); }
console.log(JSON.stringify({pass:report.pass,media:report.media,views:report.views.length,output},null,2));
