// From repository root: node browser-extension/tests/verify-cat-integration.mjs <fresh-evidence> <browser.exe> <8s-video.mp4>
import { mkdir, readdir, writeFile } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { spawn } from 'node:child_process';
const output = resolve(process.argv[2]), browser = resolve(process.argv[3]), media = resolve(process.argv[4]);
const project = resolve('.'), extension = join(project, 'browser-extension');
const loadedOnly = process.argv.includes('--loaded-only');
await mkdir(output);
const units = (await readdir(join(extension,'tests'))).filter(name => name.endsWith('.test.mjs')).map(name => 'tests/' + name);
const commands = [
  {name:'build',cwd:extension,args:['build.mjs']},
  {name:'unit',cwd:extension,args:['--test',...units]},
  {name:'geometry',cwd:project,args:['browser-extension/tests/page-capsule.e2e.mjs',join(output,'geometry')]},
  {name:'loaded-extension',cwd:project,args:['browser-extension/tests/extension-ui.e2e.mjs',join(output,'loaded'),browser,media]},
];
const report = {scope:'built extension; deterministic protocol tests; owned real browser with synthetic media/native replies; no desktop download or user profile',commands:[]};
try {
  for (const command of commands.filter(command => !loadedOnly || ['build','loaded-extension'].includes(command.name))) {
    const started = new Date().toISOString(); let log = '';
    const exit = await new Promise((resolve, reject) => {
      const child = spawn(process.execPath,command.args,{cwd:command.cwd,windowsHide:true,stdio:['ignore','pipe','pipe']});
      for (const stream of [child.stdout,child.stderr]) stream.on('data',data => {log += data; process.stdout.write(data);});
      child.on('error',reject); child.on('exit',resolve);
    });
    await writeFile(join(output,command.name + '.log'),log);
    report.commands.push({...command,started,finished:new Date().toISOString(),exit});
    if (exit !== 0) throw Error(command.name + ' failed with exit ' + exit);
  }
  report.result = 'PASS';
} catch (error) { report.result='FAIL'; report.error=error.message; process.exitCode=1; }
finally { await writeFile(join(output,'report.json'),JSON.stringify(report,null,2)); }
