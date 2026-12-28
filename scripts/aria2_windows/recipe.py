"""Windows aria2 slim2. Work only in a fresh external directory, never the checkout."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
RULES = HERE.parent / 'aria2-slim.conf'
VERSION, DIGEST, URL = RULES.read_text().splitlines()[0].split()
ARCHIVE = f'aria2-{VERSION}.tar.xz'
if URL.rsplit('/', 1)[1] != ARCHIVE:
    raise ValueError('Inconsistent release name')


def items():
    return [dict(sha256=DIGEST, url=URL), *json.loads((HERE / 'inputs.lock.json').read_bytes())['items'].values()]


CARES = 'c-ares-1.34.9.tar.gz'


def sha(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def checked(path, spec):
    if (spec.get('size') and path.stat().st_size != spec['size']) or sha(path) != spec['sha256']:
        raise ValueError(f'Input identity mismatch: {path.name}')


def stage(work, cache):
    if not work.is_absolute() or ' ' in str(work) or work.is_relative_to(HERE):
        raise ValueError('Choose a fresh absolute work directory without spaces')
    work.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(RULES, work / RULES.name)
    for name in ('build.ps1', 'build.sh', 'setup.sh', 'inputs.lock.json'):
        shutil.copyfile(HERE / name, work / name)
    inputs = work / 'inputs'
    inputs.mkdir()
    for item in items():
        url = item['url']
        name = url.rsplit('/', 1)[1]
        dst = inputs / name
        local = [HERE.parent / 'upstream' / name]
        if cache:
            local.insert(0, cache / name)
        src = next((p for p in local if p.is_file()), None)
        if src:
            shutil.copyfile(src, dst)
        else:
            subprocess.run(['curl.exe' if os.name == 'nt' else 'curl', '-q', '-fsSL', '--proto', '=https', '--proto-redir', '=https',
                            '--max-time', '300', '--output', dst, url], check=True)
        checked(dst, item)


def add(z, name, path, method=zipfile.ZIP_STORED):
    entry = zipfile.ZipInfo(name, (2023, 11, 15, 0, 0, 0))
    entry.create_system = 0
    entry.external_attr = 32
    z.writestr(entry, path.read_bytes(), compress_type=method, compresslevel=9)


def package(work):
    exe = work / 'out/aria2c.exe'
    archive = work / 'out/aria2c.zip'
    with zipfile.ZipFile(archive, 'x') as z:
        add(z, 'aria2c.exe', exe, zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(archive) as z:
        if z.namelist() != ['aria2c.exe'] or z.read('aria2c.exe') != exe.read_bytes():
            raise ValueError('Archive did not round-trip')
    print(json.dumps({p.name: {'bytes': p.stat().st_size, 'sha256': sha(p).upper()} for p in (archive, exe)}, indent=2))


def sources(work, dest):
    deps = work / 'sources'
    lock = deps / 'sources.lock.json'
    checked(lock, {'sha256': (HERE / 'sources.sha256').read_text().strip()})
    with zipfile.ZipFile(dest, 'x') as z:
        for item in json.loads(lock.read_bytes())['files']:
            path = deps / item['path']
            checked(path, item)
            add(z, 'windows/dependencies/' + item['path'], path)
        for name in ['sources.lock.json', 'scripts/collect_sources.py', 'scripts/materialize_sources.py']:
            add(z, 'windows/dependencies/' + name, deps / name)
        add(z, RULES.name, RULES)
        for name in [ARCHIVE, CARES]:
            item = next(i for i in items()
                        if i['url'].endswith('/' + name))
            checked(work / 'inputs' / name, item)
            add(z, 'upstream/' + name, work / 'inputs' / name)
        for name in ['build.sh', 'build.ps1', 'setup.sh', 'inputs.lock.json', 'recipe.py', 'README.md', 'sources.sha256']:
            add(z, 'windows/' + name, HERE / name)
        add(z, 'windows/NOTICE.txt', ROOT / 'distribution/notices/aria2/windows-slim2.txt')
        add(z, 'windows/GPL-3.0.txt', ROOT / 'assets/runtime-GPL-3.0.txt')
        add(z, 'build_aria2_macos.sh', ROOT / 'scripts/build_aria2_macos.sh')
        add(z, 'macos/package_aria2_macos.mjs', ROOT / 'scripts/package_aria2_macos.mjs')
        add(z, 'macos/manifest.json', ROOT / 'src/download/macos-runtime-manifest.json')
    print(dest.name, dest.stat().st_size, sha(dest))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['stage', 'package', 'sources'])
    parser.add_argument('work', type=Path)
    parser.add_argument('--cache', type=Path)
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    if args.action == 'stage':
        stage(args.work, args.cache)
    elif args.action == 'package':
        package(args.work)
    elif args.output:
        sources(args.work, args.output)
    else:
        parser.error('sources requires --output')
