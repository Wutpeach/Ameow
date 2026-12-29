"""Verify the Windows application carries one pinned archive, without executing its payload."""
import argparse
import hashlib
import io
import json
import mmap
from pathlib import Path
import struct
import zipfile

ROOT = Path(__file__).resolve().parents[2]


def require(value, message):
    if not value:
        raise ValueError(message)


def verify(folder):
    manifest = json.loads((ROOT / 'assets/runtime-manifest.json').read_bytes())
    require(manifest['platform'] == 'windows-x86_64', 'unexpected platform')
    c, = [c for c in manifest['components'] if c['name'] == 'aria2']
    member, = c['files']
    require(c['url'] == 'bundle://aria2c.zip' and member['name'] == member['archive_path'] == 'aria2c.exe',
            'expected bundled Windows archive')
    materials = json.loads((ROOT / 'distribution/license-inputs.json').read_bytes())['materials']
    texts = {item['source']: (ROOT / item['source']).read_bytes() for item in materials}
    page = (folder / 'licenses/THIRD_PARTY_NOTICES.html').read_bytes()
    inventory = json.loads((folder / 'licenses/license-inputs.json').read_bytes())
    record, = [r for r in inventory['materials'] if r['destination'] == 'licenses/THIRD_PARTY_NOTICES.html']
    require(hashlib.sha256(page).hexdigest() == record['sha256'].lower(), 'offline notice hash')
    require(b'aria2 GPL version 2' in page and texts['assets/runtime-GPL-3.0.txt'][:64] in page,
            'missing offline aria2 or GPL material')
    texts['offline HTML'] = page
    hits = []
    for path in folder.glob('*.exe'):
        with path.open('rb') as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as mapped:
            for name, body in texts.items():
                require(mapped.find(body) < 0, f'{path.name}: embedded notice {name}')
            pos = 0
            while (pos := mapped.find(b'PK\x03\x04', pos)) != -1:
                if mapped[pos + 30:pos + 40] == b'aria2c.exe':
                    data = mapped[pos:pos + c['bytes']]
                    require(hashlib.sha256(data).hexdigest().upper() == c['sha256'], 'unrecognized aria2 ZIP')
                    with zipfile.ZipFile(io.BytesIO(data)) as archive:
                        item, = archive.infolist()
                        require(item.filename == member['name'] and item.file_size == member['bytes'], 'bad member')
                        exe = archive.read(item)
                    require(hashlib.sha256(exe).hexdigest().upper() == member['sha256'], 'wrong member digest')
                    header = struct.unpack_from('<I', exe, 60)[0]
                    require(exe[:2] == b'MZ' and exe[header:header+6] == b'PE\0\0\x64\x86', 'not AMD64')
                    hits.append(path.name.lower())
                pos += 4
    require(hits == ['ameow.exe'], f'expected one copy only in versioned Ameow.exe, found {hits}')
    print(f"Verified Windows aria2 {c['version']} in Ameow.exe ({c['bytes']} bytes, {c['sha256']})")


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    verify(parser.parse_args().directory)