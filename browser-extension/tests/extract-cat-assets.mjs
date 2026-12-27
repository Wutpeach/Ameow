// Render the exact approved artwork. Arguments: One-Cat-04 HTML and a Chromium path.
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { createHash } from 'node:crypto';
import { chromium } from 'playwright-core';
const source = await readFile(resolve(process.argv[2]), 'utf8');
const drawings = JSON.parse(source.split('const drawings=')[1].split(';')[0]);
const variables = Object.fromEntries([...source.matchAll(/--([\w-]+):url\((data:[^)]+)\)/g)].map(m => [m[1], m[2]]));
const target = resolve('browser-extension/src/cats'); await mkdir(target, {recursive:true});
const browser = await chromium.launch({executablePath:resolve(process.argv[3]),headless:true});
const page = await browser.newPage({viewport:{width:128,height:128},deviceScaleFactor:1});
const receipt = {sourceSha256:createHash('sha256').update(source).digest('hex'), files:[]};
try {
  for (const [index, name] of ['classic-light','classic-dark','ameow_blue','apricot','milk','ginger','soot'].entries()) {
    const sketch = index >= 4, key = name === 'soot' ? 'head' : name;
    const markup = sketch ? '<img src="'+variables[key]+'"><img src="'+variables[name === 'soot' ? 'eyes' : name+'Eye']+'">' : drawings[index][1];
    await page.setContent('<style>html,body{margin:0;background:transparent}#canvas{position:relative;width:128px;height:128px;display:grid;place-items:center}#canvas>img{position:absolute;inset:0;width:128px;height:128px;object-fit:contain}#canvas>svg{width:128px;height:auto}</style><div id="canvas">'+markup+'</div>');
    await page.locator('img').evaluateAll(images=>Promise.all(images.map(i=>i.decode())));
    await page.locator('#canvas').screenshot({path:join(target,name+'.png'),omitBackground:true});
    const iconKey = ['light','dark','blue-cat','apricot'][index];
    if (iconKey) await writeFile(join(target,'icon-'+name+'.png'), Buffer.from(variables[iconKey].split(',')[1],'base64'));
    receipt.files.push(name+'.png');
  }
  await writeFile(join(target,'source.json'),JSON.stringify(receipt,null,2));
} finally { await browser.close(); }
