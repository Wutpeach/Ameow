"""Stage only fixed data inputs. Never read release keys or execute staged tools."""
import argparse
import hashlib
import json
import re
import shutil
import stat
import sys
from html.parser import HTMLParser
from pathlib import Path
from zipfile import ZipFile

SUPPLEMENT = 'OFFLINE-NOTICES.html'
ROOT = Path(__file__).resolve().parents[1]
CATALOGS = {'windows': 'assets/runtime-manifest.json', 'macos': 'src/download/macos-runtime-manifest.json'}
EXTRACTOR = {'windows': 'ameow-extractor-windows-x86_64.exe', 'macos': 'ameow-extractor-macos-aarch64'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_links(page, archives):
    # Review pins cover the final HTML bytes, including the installed relative links.
    class Links(HTMLParser):
        def handle_starttag(self, tag, attrs):
            values = dict(attrs)
            require(tag != 'base', 'Offline notices must use local archive paths')
            if tag == 'a' and 'href' in values:
                url = values['href'] or ''
                require(url in archives or url.startswith(('#', 'https://')),
                        'Offline notices refer outside the installed layout')

    parser = Links()
    parser.feed(page.read_text(encoding='utf8'))
    parser.close()


def plain_directory(path):
    meta = path.lstat()
    require(stat.S_ISDIR(meta.st_mode) and not getattr(meta, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            f'Not a regular directory: {path.name}')


def record(path):
    meta = path.lstat()
    require(stat.S_ISREG(meta.st_mode) and not getattr(meta, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            f'Not a regular input: {path.name}')
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(block)
    return {'bytes': meta.st_size, 'sha256': digest.hexdigest()}


def snapshot(source, dest, expected):
    require(record(source) == expected, f'Unpinned offline input: {source.name}')
    with source.open('rb') as stream, dest.open('xb') as output:
        shutil.copyfileobj(stream, output)
    require(record(dest) == expected, f'Offline copy changed: {dest.name}')


def extractor(source, dest, platform, pins):
    # All three hashes come from reviewed release inputs in the source checkout.
    # The installed runtime must independently apply its own signature and selection policy.
    plain_directory(source)
    plain_directory(dest.parent)
    names = {'extractor-v1.json', 'extractor-v1.json.sig', EXTRACTOR[platform]}
    require(set(pins) == names and {p.name for p in source.iterdir()} == names, 'Wrong extractor inputs')
    require(pins['extractor-v1.json.sig']['bytes'] == 64, 'Expected raw detached signature')
    dest.mkdir()
    for name in sorted(names):
        snapshot(source / name, dest / name, pins[name])
    if platform == 'macos':
        # The verifier opens this file in place. Do not inherit special mode bits.
        (dest / EXTRACTOR[platform]).chmod(0o755)
    asset = json.loads((dest / 'extractor-v1.json').read_bytes())[platform]
    require(pins[EXTRACTOR[platform]] == {'bytes': asset['size'], 'sha256': asset['sha256']},
            'Extractor asset differs from release manifest')


def stage(platform, source, dest, version, inspect):
    current = re.search(r'^version = "([0-9.]+)"$', (ROOT / 'Cargo.toml').read_text(), re.M)[1]
    require(version == current and dest.name == version, 'Mismatched app version')
    catalog = json.loads((ROOT / CATALOGS[platform]).read_bytes())
    components = [c for c in catalog['components'] if c['name'] != 'aria2']
    expected = ['yt-dlp', 'deno', 'ffmpeg']
    if platform == 'macos':
        expected += ['python', 'ffprobe']
    require(sorted(c['name'] for c in components) == sorted(expected), 'Review changed runtime closure')
    provenance = [{k: c[k] for k in ('name', 'version', 'url', 'sha256', 'bytes', 'license', 'source')}
                  for c in components]
    if not inspect:
        release = json.loads((ROOT / 'distribution/offline-inputs.json').read_bytes())[platform]
        require(release and release['version'] == version, 'Missing corresponding source, notices or signed extractor inputs')
        require(release['artifacts'] == {c['name']: c['sha256'].lower() for c in components}, 'Review new binaries')
        aria = next(c for c in catalog['components'] if c['name'] == 'aria2')
        require(aria['url'] == ('bundle://aria2c.zip' if platform == 'windows' else 'bundle://aria2c.tgz'), 'Missing bundled aria2')
    plain_directory(source)
    dest.parent.mkdir(parents=True, exist_ok=True)
    plain_directory(dest.parent)
    dest.mkdir()
    for c in components:
        name = c['name'] + '.artifact'
        snapshot(source / name, dest / name, {'bytes': c['bytes'], 'sha256': c['sha256'].lower()})
    if inspect:
        (dest / 'NOTICES.txt').write_text('INSPECTION ONLY. Incomplete redistribution materials. No extractor.\n'
                                          + json.dumps(provenance, indent=2), encoding='utf8')
    else:
        snapshot(source / SUPPLEMENT, dest / SUPPLEMENT, release['supplement'])
        check_links(dest / SUPPLEMENT, {c['name'] + '.artifact' for c in components})
        extractor(source / 'extractor', dest / 'extractor', platform, release['extractor'])
    files = [dict(path=p.relative_to(dest).as_posix(), **record(p)) for p in sorted(dest.rglob('*'), key=lambda f: f.as_posix()) if p.is_file()]
    return dict(platform=platform, version=version, inspection=inspect, files=files, components=provenance)


def verify_zip(archive, receipt):
    report = json.loads(receipt.read_bytes())
    prefix = 'Ameow.app/Contents/Resources/AmeowOffline/' + report['version'] + '/'
    with ZipFile(archive) as package:
        # Directory entries may be omitted. Never accept a link in the resource path.
        for entry in package.infolist():
            name = entry.filename.rstrip('/') + '/'
            if (prefix + 'extractor/').startswith(name):
                require(entry.is_dir() and stat.S_ISDIR(entry.external_attr >> 16),
                        'Invalid offline ZIP directory: ' + entry.filename)
        files = [i for i in package.infolist() if i.filename.startswith(prefix) and not i.is_dir()]
        require(sorted(i.filename for i in files) == sorted(prefix + f['path'] for f in report['files']),
                'Offline ZIP member mismatch')
        for file in report['files']:
            info = package.getinfo(prefix + file['path'])
            if file['path'] == 'extractor/' + EXTRACTOR['macos']:
                mode = info.external_attr >> 16
                require(info.create_system == 3 and stat.S_ISREG(mode) and stat.S_IMODE(mode) == 0o755,
                        'Mac extractor must be an executable regular file with mode 0755')
            require(info.file_size == file['bytes'] and not stat.S_ISLNK(info.external_attr >> 16)
                    and hashlib.sha256(package.read(info)).hexdigest() == file['sha256'],
                    'Signed bundle changed offline member: ' + file['path'])
    report['archive'] = record(archive)
    receipt.write_text(json.dumps(report, indent=2), encoding='utf8')


if __name__ == '__main__':
    if len(sys.argv) == 4 and sys.argv[1] == '--verify-zip':
        verify_zip(Path(sys.argv[2]), Path(sys.argv[3]))
        sys.exit(0)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('platform', choices=CATALOGS)
    parser.add_argument('source', type=Path)
    parser.add_argument('destination', type=Path)
    parser.add_argument('version')
    parser.add_argument('--inspect', action='store_true', help='component-only developer staging')
    args = parser.parse_args()
    print(json.dumps(stage(args.platform, args.source, args.destination, args.version, args.inspect), indent=2))
