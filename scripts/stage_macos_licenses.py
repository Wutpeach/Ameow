"""Stage the checked-in notices with the macOS system Python, before signing."""
import hashlib
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]


def stage_macos(directory, root=ROOT):
    """Keep the same shared text IDs as Windows, with only the Mac runtime extras."""
    directory.mkdir()
    for inventory in ['distribution/license-inputs.json', 'distribution/macos-license-inputs.json']:
        for item in json.loads((root / inventory).read_bytes())['materials']:
            if item.get('platform') == 'windows':
                continue
            destination = item['destination']
            if destination == 'LICENSE':
                destination = 'licenses/Ameow-MIT.txt'
            if not re.fullmatch(r'licenses/[A-Za-z0-9_.-]+\.(txt|md)', destination):
                raise ValueError(f'Invalid license path: {destination}')
            source = item['source']
            if not re.fullmatch(r'LICENSE|THIRD_PARTY_NOTICES\.md|'
                                r'(?:distribution/notices|assets/fonts|assets|src/download)/'
                                r'[A-Za-z0-9_.-]+\.(txt|md)', source):
                raise ValueError(f'Invalid license source: {source}')
            data = (root / source).read_bytes()
            if hashlib.sha256(data).hexdigest() != item['sha256'].lower():
                raise ValueError(f'License hash mismatch: {source}')
            if not data.decode('utf8').strip() or b'\0' in data:
                raise ValueError(f'Invalid license text: {source}')
            with (directory / Path(destination).name).open('xb') as out:
                out.write(data)


if __name__ == '__main__':
    stage_macos(Path(sys.argv[1]))
