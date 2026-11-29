import { createHash } from 'node:crypto';
import { lstatSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

const [manifestPath, archivePath, destination] = process.argv.slice(2);
if (!manifestPath || !archivePath || !destination) {
  throw new Error('Expected manifest, pinned archive, and new runtime resource directory');
}
const component = JSON.parse(readFileSync(manifestPath, 'utf8')).components
  .find(component => component.name === 'aria2');
const executable = component?.files.find(file => file.name === 'aria2c');
if (component?.url !== 'bundle://aria2c.tgz' || executable?.archive_path !== 'aria2c') {
  throw new Error('Compiled Mac manifest does not declare the pinned bundled aria2c input');
}
if (!lstatSync(archivePath).isFile()) throw new Error('Expected a regular aria2 archive');
const archive = readFileSync(archivePath);
const digest = bytes => createHash('sha256').update(bytes).digest('hex').toUpperCase();
if (archive.length !== component.bytes || digest(archive) !== component.sha256.toUpperCase()) {
  throw new Error('aria2 archive differs from the compiled Mac manifest');
}
const extracted = spawnSync('tar', ['-xzOf', '-', 'aria2c'], {
  input: archive, maxBuffer: 32 * 1024 * 1024,
});
if (extracted.error || extracted.status !== 0 || digest(extracted.stdout) !== executable.sha256.toUpperCase()) {
  throw new Error('aria2c member differs from the compiled Mac manifest');
}
mkdirSync(destination, { recursive: true });
writeFileSync(join(destination, 'aria2c.tgz'), archive, { flag: 'wx' });
writeFileSync(join(destination, 'aria2-input.json'), JSON.stringify({
  component: component.name, version: component.version, archive_bytes: archive.length,
  archive_sha256: digest(archive), executable_sha256: digest(extracted.stdout),
  source: component.source, signing: 'development input; no production signing',
}, null, 2) + '\n', { flag: 'wx' });
console.log('Bundled verified optional aria2 archive', component.version, digest(archive));
