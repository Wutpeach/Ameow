"""Check that the shared source supplement matches this checkout before release."""
import hashlib
import json
from pathlib import Path
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[2]


def verify(path):
    def check(ok, name):
        if not ok:
            raise ValueError(f'aria2 source mismatch: {name}')

    with zipfile.ZipFile(path) as bundle:
        names = bundle.namelist()
        check(len(names) == len(set(names)), 'duplicate entries')
        checked = set()

        def member(name):
            checked.add(name)
            return bundle.read(name)

        def same(name, source):
            actual, wanted = member(name), (ROOT / source).read_bytes()
            if name.startswith('macos/') or name.endswith('.sha256'):
                actual, wanted = (v.replace(b'\r\n', b'\n') for v in (actual, wanted))
            check(actual == wanted, name)

        same('aria2-slim.conf', 'scripts/aria2-slim.conf')
        same('build_aria2_macos.sh', 'scripts/build_aria2_macos.sh')
        same('macos/package_aria2_macos.mjs', 'scripts/package_aria2_macos.mjs')
        same('macos/manifest.json', 'src/download/macos-runtime-manifest.json')
        for f in ['README.md', 'build.sh', 'build.ps1', 'recipe.py', 'setup.sh', 'inputs.lock.json', 'sources.sha256']:
            same('windows/' + f, 'scripts/aria2_windows/' + f)
        same('windows/NOTICE.txt', 'distribution/notices/aria2/windows-slim2.txt')
        same('windows/GPL-3.0.txt', 'assets/runtime-GPL-3.0.txt')
        version, digest, url = member('aria2-slim.conf').decode().splitlines()[0].split()
        check(url.endswith('/aria2-' + version + '.tar.xz'), 'version')
        cares = json.loads(member('windows/inputs.lock.json'))['items']['c-ares']
        for item in [dict(url=url, sha256=digest), cares]:
            key = 'upstream/' + item['url'].split('/')[-1]
            check(hashlib.sha256(member(key)).hexdigest() == item['sha256'], key)
        prefix = 'windows/dependencies/'
        lock = member(prefix + 'sources.lock.json')
        check(hashlib.sha256(lock).hexdigest() == member('windows/sources.sha256').decode().strip(), 'source lock')
        for item in json.loads(lock)['files']:
            data = member(prefix + item['path'])
            check(len(data) == item['size'] and hashlib.sha256(data).hexdigest() == item['sha256'], item['path'])
        for name in ['collect_sources.py', 'materialize_sources.py']:
            key = prefix + 'scripts/' + name
            check(hashlib.sha256(member(key)).hexdigest() == (Path(__file__).parent / (name + '.sha256')).read_text().strip(), key)
        check(set(names) == checked, 'unlisted entries')
        print(f'PASS shared source archive: {len(names)} members, one upstream aria2 {version}')


if __name__ == '__main__':
    verify(sys.argv[1])