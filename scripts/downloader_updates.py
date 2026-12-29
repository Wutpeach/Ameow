#!/usr/bin/env python3
"""Verify releases and deliver exact, allowlisted downloader recommendations."""
import argparse
import ast
from dataclasses import asdict, dataclass
from datetime import date
import difflib
from email.utils import parsedate_to_datetime
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import stat
import struct
import re
import subprocess
import sys
import tarfile
import tempfile
import time
from urllib.error import HTTPError
from urllib.parse import urlparse
from urllib.request import Request, build_opener, HTTPRedirectHandler
import zipfile

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = 'assets/runtime-manifest.json'
MAC = 'src/download/macos-runtime-manifest.json'
NOTICES = 'distribution/notices/runtime-acquisition.md'
MAC_NOTICES = 'src/download/macos-runtime-notice-inputs.md'
ASSET_NOTICES = 'assets/runtime-notices.md'
LICENSE_INPUTS = 'distribution/macos-license-inputs.json'
ALLOWED = (WINDOWS, MAC, NOTICES, MAC_NOTICES, ASSET_NOTICES, LICENSE_INPUTS)
BRANCH = 'automation/downloader-updates'
HOSTS = {'api.github.com', 'github.com', 'release-assets.githubusercontent.com'}
HTTP_ATTEMPTS = 3
API = 'https://api.github.com/repos/yt-dlp/yt-dlp/releases/'
TOKEN = 'DOWNLOADER_METADATA_TOKEN'
RETRYABLE_HTTP = {408, 425, 500, 502, 503, 504}
MAX_RETRY_DELAY = 5
FINGERPRINTS = {'yt-dlp': 'ac0cbbe6848d6a873464af4e57cf65933b5a7581'}


@dataclass(frozen=True)
class Asset:
    url: str
    data: bytes

    @property
    def sha256(self):
        return hashlib.sha256(self.data).hexdigest().upper()


@dataclass(frozen=True)
class Candidate:
    versions: dict
    before: dict
    files: dict
    validation: tuple

    @property
    def digest(self):
        digest = hashlib.sha256()
        for path in sorted(self.files):
            for value in (path.encode(), self.before[path], self.files[path]):
                digest.update(len(value).to_bytes(8, 'big'))
                digest.update(value)
        return digest.hexdigest()


@dataclass
class RunResult:
    schema: int
    status: str
    versions: dict
    notification_key: str
    validation: list
    pr_url: str | None = None
    reason: str | None = None


class UpdateFailure(Exception):
    def __init__(self, code, versions):
        super().__init__(code)
        self.code = code
        self.versions = dict(versions)


def version(name, value):
    pattern = (r'[0-9]{4}\.[0-9]{2}\.[0-9]{2}' if name == 'yt-dlp'
               else r'(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)')
    if not isinstance(value, str) or not re.fullmatch(pattern, value, flags=re.ASCII):
        raise ValueError(f'Invalid stable {name} version')
    parts = tuple(map(int, value.split('.')))
    if name == 'yt-dlp':
        date(*parts)
    return parts


def checked_url(url):
    parsed = urlparse(url)
    if (parsed.scheme != 'https' or parsed.hostname not in HOSTS or parsed.port
            or parsed.username or parsed.password or parsed.fragment):
        raise ValueError('Disallowed upstream URL')
    return url


class Redirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if req.has_header('Authorization'):
            raise ValueError('Authenticated metadata redirect rejected')
        checked_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def retry_delay(headers, attempt):
    delay = 2 ** (attempt - 1)
    value = headers.get('Retry-After') if headers is not None else None
    if value:
        try:
            if re.fullmatch(r'[0-9]+', value.strip()):
                delay = int(value)
            else:
                retry_at = parsedate_to_datetime(value)
                if retry_at.tzinfo is not None:
                    delay = retry_at.timestamp() - time.time()
        except (ValueError, TypeError, OverflowError, OSError):
            pass
    return min(MAX_RETRY_DELAY, max(0, delay))


def fetch(url, limit=128 * 1024 * 1024, size=None, *, metadata_request=False):
    request = Request(checked_url(url), headers={'User-Agent': 'Mozilla/5.0 (compatible; Ameow/1.0; +https://github.com/Wutpeach/Ameow)'})
    if metadata_request:
        if url != API + 'latest':
            if not url.startswith(API + 'tags/'):
                raise ValueError('Unexpected release API endpoint')
            version('yt-dlp', url.removeprefix(API + 'tags/'))
        if token := os.environ.get(TOKEN):
            request.add_unredirected_header('Authorization', 'Bearer ' + token)
    hostname = urlparse(url).hostname
    for attempt in range(1, HTTP_ATTEMPTS + 1):
        try:
            with build_opener(Redirects()).open(request, timeout=120) as response:
                checked_url(response.url)
                if metadata_request and response.url != url:
                    raise ValueError('Unexpected metadata destination')
                length = response.headers.get('Content-Length')
                if length is not None and (int(length) > limit or (size is not None and int(length) != size)):
                    raise ValueError('Download length mismatch')
                data = response.read(limit + 1)
                if not data or len(data) > limit or (size is not None and len(data) != size):
                    raise ValueError('Incomplete or oversized download')
                if length is not None and int(length) != len(data):
                    raise ValueError('Truncated download')
                return data
        except HTTPError as error:
            headers = error.headers or {}
            limited = error.code == 429 or (error.code == 403 and (
                headers.get('X-RateLimit-Remaining') == '0' or headers.get('Retry-After')))
            diagnostic = ' rate-limited' if limited else ''
            if limited and headers.get('X-RateLimit-Reset'):
                diagnostic += ' reset-provided'
            print(f'downloader HTTP host={hostname} status={error.code} attempt={attempt}/{HTTP_ATTEMPTS}{diagnostic}',
                  file=sys.stderr)
            delay = retry_delay(error.headers, attempt)
            error.close()
            if error.code not in RETRYABLE_HTTP or attempt == HTTP_ATTEMPTS:
                raise
            time.sleep(delay)


def metadata(url):
    return json.loads(fetch(url, 4 * 1024 * 1024, metadata_request=True))


def release(name, raw):
    if name != 'yt-dlp' or not isinstance(raw, dict) or raw.get('draft') is not False or raw.get('prerelease') is not False:
        raise ValueError('Not a published stable yt-dlp release')
    value = raw.get('tag_name')
    version(name, value)
    if not isinstance(raw.get('assets'), list):
        raise ValueError('Malformed release metadata')
    return value, raw['assets']


class Reader:
    def __init__(self, data):
        self.data = io.BytesIO(data)

    def take(self, n):
        value = self.data.read(n)
        if len(value) != n:
            raise ValueError('Truncated signature')
        return value

    def number(self, n):
        return int.from_bytes(self.take(n), 'big')

    def end(self):
        if self.data.read():
            raise ValueError('Trailing signature bytes')


def packet(raw):
    """Same definite-length OpenPGP subset as release_signature.rs."""
    data = Reader(raw)
    tag = data.number(1)
    if tag & 0xc0 == 0xc0 and tag & 0x3f == 2:
        first = data.number(1)
        if first <= 191:
            length = first
        elif first <= 223:
            length = ((first - 192) << 8) + data.number(1) + 192
        elif first == 255:
            length = data.number(4)
        else:
            raise ValueError('Partial signature packet')
    elif tag & 0x80 and not tag & 0x40 and (tag >> 2) & 15 == 2 and tag & 3 != 3:
        length = data.number((1, 2, 4)[tag & 3])
    else:
        raise ValueError('Unsupported signature packet')
    body = data.take(length)
    data.end()
    return body


def subpackets(raw, hashed, fingerprint):
    data, found = Reader(raw), set()
    while data.data.tell() < len(raw):
        first = data.number(1)
        if first <= 191:
            length = first
        elif first <= 254:
            length = ((first - 192) << 8) + data.number(1) + 192
        else:
            length = data.number(4)
        value = data.take(length)
        if not value or value[0] in found:
            raise ValueError('Invalid signature subpacket')
        kind = value[0]
        if not ((hashed and kind == 33 and value[1:] == b'\x04' + fingerprint)
                or (hashed and kind == 2 and len(value) == 5)
                or (not hashed and kind == 16 and len(value) == 9)):
            raise ValueError('Unsupported signature subpacket')
        found.add(kind)
    if found != ({33, 2} if hashed else {16}):
        raise ValueError('Missing signature identity')


def verify_signature(name, sums, signature, root=ROOT):
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives.asymmetric import padding, rsa
    if len(sums) > 1024 * 1024 or len(signature) > 4096:
        raise ValueError('Oversized signed material')
    body = packet(signature)
    data = Reader(body)
    if data.take(4) != bytes([4, 0, 1, 10]):
        raise ValueError('Unsupported signature algorithms')
    hashed_len = data.number(2)
    subpackets(data.take(hashed_len), True, bytes.fromhex(FINGERPRINTS[name]))
    header_len = 6 + hashed_len
    subpackets(data.take(data.number(2)), False, bytes.fromhex(FINGERPRINTS[name]))
    prefix = data.take(2)
    bits = data.number(2)
    if not 0 < bits <= 4096:
        raise ValueError('Invalid signature MPI')
    mpi = data.take((bits + 7) // 8)
    data.end()
    if int.from_bytes(mpi, 'big').bit_length() != bits:
        raise ValueError('Noncanonical signature MPI')
    signed = sums + body[:header_len] + bytes([4, 255]) + header_len.to_bytes(4, 'big')
    if hashlib.sha512(signed).digest()[:2] != prefix:
        raise ValueError('Signature digest prefix mismatch')
    modulus = (root / f'assets/{name}-release-rsa-modulus.bin').read_bytes()
    key = rsa.RSAPublicNumbers(65537, int.from_bytes(modulus, 'big')).public_key()
    key.verify(mpi.rjust(512, b'\0'), signed, padding.PKCS1v15(), hashes.SHA512())


def checksum(sums, name):
    matches = []
    for line in sums.decode('utf-8').splitlines():
        found = re.fullmatch(r'([0-9a-fA-F]{64})  (.+)', line)
        if found and found[2] == name:
            matches.append(found[1].upper())
    if len(matches) != 1:
        raise ValueError(f'Missing or duplicate signed checksum for {name}')
    return matches[0]


def signed_asset(url, size, sums, name, read=None):
    if type(size) is not int or not 0 < size <= 128 * 1024 * 1024:
        raise ValueError('Invalid asset size')
    expected = checksum(sums, name)
    asset = Asset(checked_url(url), (read or fetch)(url, size=size))
    if len(asset.data) != size:
        raise ValueError('Asset size mismatch')
    if asset.sha256 != expected:
        raise ValueError(f'Signed checksum mismatch for {name}')
    return asset


def component(manifest, name):
    values = [c for c in manifest['components'] if c['name'] == name]
    if len(values) != 1:
        raise ValueError('Duplicate or missing manifest component')
    return values[0]






def windows_directory(data, archive):
    # Match the application's definite ZIP directory/local-header checks.
    if len(data) < 22:
        raise ValueError('Truncated Windows archive')
    end = struct.unpack('<4s4H2IH', data[-22:])
    infos = archive.infolist()
    if (end[0] != b'PK\x05\x06' or end[1:3] != (0, 0) or end[3] != end[4]
            or end[4] != len(infos) or end[-1] != 0
            or end[5] + end[6] + 22 != len(data) or archive.start_dir != end[6]
            or not infos or min(info.header_offset for info in infos) != 0):
        raise ValueError('Ambiguous Windows archive directory')
    offset = end[6]
    for info in infos:
        header = data[offset:offset + 46]
        if len(header) != 46 or header[:4] != b'PK\x01\x02':
            raise ValueError('Malformed central directory')
        lengths = struct.unpack_from('<3H', header, 28)
        raw = data[offset + 46:offset + 46 + lengths[0]]
        local = data[info.header_offset:info.header_offset + 30]
        if (raw != info.filename.encode('ascii') or len(raw) > 513
                or len(local) != 30 or local[:4] != b'PK\x03\x04'
                or local[6:10] != header[8:12]
                or struct.unpack_from('<H', local, 26)[0] != len(raw)
                or data[info.header_offset + 30:info.header_offset + 30 + len(raw)] != raw):
            raise ValueError('Mismatched Windows archive headers')
        offset += 46 + sum(lengths)
    if offset + 22 != len(data):
        raise ValueError('Unexpected Windows archive trailer')


def windows_files(asset, value):
    """Derive launcher and dependency identities from an authenticated ZIP."""
    records, entries, folders = {}, set(), set()
    with zipfile.ZipFile(io.BytesIO(asset.data)) as archive:
        windows_directory(asset.data, archive)
        infos = archive.infolist()
        if not 1 <= len(infos) <= 4096 or sum(info.file_size for info in infos) > 512 * 1024 * 1024:
            raise ValueError('Windows archive exceeds member limits')
        for info in infos:
            raw = info.filename
            name = raw[:-1] if info.is_dir() else raw
            parts = name.split('/')
            if (raw != info.orig_filename or not name.isascii() or len(name) > 512
                    or any(not part or part in ('.', '..') or part.endswith(('.', ' '))
                           or len(part) > 255 or any(not (ch.isascii() and (ch.isalnum() or ch in '._-+')) for ch in part)
                           or re.fullmatch(r'(?i)(CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])(?:\..*)?', part) for part in parts)
                    or (name != 'yt-dlp.exe' and parts[0] != '_internal')
                    or name.lower() in entries or info.flag_bits & 1
                    or info.external_attr & 0x400
                    or (info.external_attr & 0x10 and not info.is_dir())
                    or (info.is_dir() and info.file_size != 0)
                    or stat.S_IFMT(info.external_attr >> 16) not in (0, stat.S_IFDIR if info.is_dir() else stat.S_IFREG)):
                raise ValueError('Unsafe or ambiguous Windows archive member')
            entries.add(name.lower())
            if info.is_dir():
                folders.add(name)
                continue
            records[name] = {'archive_path': name, 'name': name,
                'sha256': hashlib.sha256(archive.read(info)).hexdigest().upper(),
                'probe': '--version' if name == 'yt-dlp.exe' else '',
                'version_contains': value if name == 'yt-dlp.exe' else ''}
    parents = set()
    for name in records:
        parts = name.split('/')
        parents.update('/'.join(parts[:i]) for i in range(1, len(parts)))
    paths = [name.lower() for name in (*records, *parents)]
    if (set(records) & parents or not folders <= parents or 'yt-dlp.exe' not in records
            or len(paths) != len(set(paths))
            or '_internal/THIRD_PARTY_LICENSES.txt' not in records
            or not any(re.fullmatch(r'_internal/python[0-9]+\.dll', name) for name in records)):
        raise ValueError('Incomplete or conflicting Windows archive inventory')
    return [records['yt-dlp.exe'], *(records[name] for name in sorted(records) if name != 'yt-dlp.exe')]


def validate_manifest_records(before, versions, assets):
    value = versions['yt-dlp']
    for path, target in ((WINDOWS, 'windows'), (MAC, 'macos')):
        item = component(json.loads(before[path]), 'yt-dlp')
        asset = assets['yt-dlp-' + target]
        files = windows_files(asset, value) if target == 'windows' else [{
            'archive_path': None, 'name': 'yt-dlp', 'sha256': asset.sha256,
            'probe': '--version', 'version_contains': value}]
        if (item['version'] != value or item['url'] != asset.url or item['bytes'] != len(asset.data)
                or item['sha256'] != asset.sha256 or item['files'] != files):
            raise ValueError('Current archive or member identity differs from verified assets')




def inspect_yt(asset, python_version, deno_version):
    with zipfile.ZipFile(io.BytesIO(asset.data)) as archive:
        ejs = archive.read('yt_dlp_ejs/_version.py').decode()
        match = re.search(r"__version__ = version = ['\"]([0-9]+\.[0-9]+\.[0-9]+)['\"]", ejs)
        if not match:
            raise ValueError('Unknown bundled EJS version')
        source = ast.parse(archive.read('yt_dlp/utils/_jsruntime.py'))
        minima = [ast.literal_eval(node.value) for cls in source.body
                  if isinstance(cls, ast.ClassDef) and cls.name == 'DenoJsRuntime'
                  for node in cls.body if isinstance(node, ast.Assign)
                  and any(isinstance(t, ast.Name) and t.id == 'MIN_SUPPORTED_VERSION' for t in node.targets)]
        if len(minima) != 1 or tuple(map(int, deno_version.split('.'))) < minima[0]:
            raise ValueError('yt-dlp requires a different Deno')
        source = archive.read('yt_dlp/__init__.py').decode()
        minimum = re.search(r'if sys.version_info < \(([0-9]+), ([0-9]+)\):', source)
        if not minimum or tuple(map(int, python_version.split('.')[:2])) < tuple(map(int, minimum.groups())):
            raise ValueError('yt-dlp requires a different Python')
        return match[1]


def replace_once(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f'Expected exactly one current provenance marker: {old[:80]}')
    return text.replace(old, new, 1)


def generate(before, versions, assets, ejs):
    files = dict(before)
    value = versions['yt-dlp']
    old = component(json.loads(before[WINDOWS]), 'yt-dlp')
    for path, target in ((WINDOWS, 'windows'), (MAC, 'macos')):
        manifest = json.loads(before[path])
        item = component(manifest, 'yt-dlp')
        if version('yt-dlp', value) < version('yt-dlp', item['version']):
            raise ValueError('Recommendation downgrade rejected')
        asset = assets['yt-dlp-' + target]
        item.update(version=value, url=asset.url, bytes=len(asset.data), sha256=asset.sha256,
                    source='https://github.com/yt-dlp/yt-dlp/tree/' + value)
        if target == 'windows':
            item['files'] = windows_files(asset, value)
            item['license'] = ('GPL-3.0-or-later (official directory distribution); repository Unlicense; '
                               f'bundled EJS {ejs} Unlicense with ISC/MIT third-party notices')
        else:
            item['files'] = [{'archive_path': None, 'name': 'yt-dlp', 'sha256': asset.sha256,
                              'probe': '--version', 'version_contains': value}]
        files[path] = (json.dumps(manifest, indent=2) + '\n').encode()
    notices = before[NOTICES].decode()
    rows = re.findall(r'(?m)^\| yt-dlp \| .*$', notices)
    if len(rows) != 1 or old['version'] not in rows[0] or old['sha256'] not in rows[0]:
        raise ValueError('Current provenance differs from manifest')
    row = rows[0].replace(old['version'], value)
    parts = row.split('|')
    win = assets['yt-dlp-windows']
    entry = component(json.loads(files[WINDOWS]), 'yt-dlp')['files'][0]
    parts[2] = f' {value} official yt-dlp_win.zip directory package; archive SHA-256 {win.sha256}; launcher SHA-256 {entry["sha256"]} '
    parts[3] = re.sub(r'EJS [0-9.]+', f'EJS {ejs}', parts[3])
    parts[3] = re.sub(r'https://github.com/yt-dlp/ejs/tree/[0-9.]+', f'https://github.com/yt-dlp/ejs/tree/{ejs}', parts[3])
    parts[3] = parts[3].replace('standalone executable', 'official directory distribution')
    files[NOTICES] = replace_once(notices, rows[0], '|'.join(parts)).encode()
    text = before[ASSET_NOTICES].decode()
    lines = re.findall(r'(?m)^- yt-dlp [0-9.]+:.*$', text)
    if len(lines) != 1:
        raise ValueError('Expected current yt-dlp notice')
    text = replace_once(text, lines[0], f'- yt-dlp {value}: official Windows x64 yt-dlp_win.zip directory distribution, '
                        f'GPL-3.0-or-later with bundled dependencies. Repository source is Unlicense. '
                        f'Source/notices: https://github.com/yt-dlp/yt-dlp/tree/{value}. '
                        f'Bundled EJS {ejs}: https://github.com/yt-dlp/ejs/tree/{ejs}. '
                        'Preserve the launcher and all _internal members, including THIRD_PARTY_LICENSES.txt.')
    files[ASSET_NOTICES] = text.encode()
    text = before[MAC_NOTICES].decode()
    paragraph = ('\n## Downloader recommendation\n\n'
                 f'yt-dlp {value} remains the official zipapp, using the pinned managed Python. '
                 f'Its signed checksum and full size/hash were verified. Bundled EJS is {ejs}; '
                 'Python and Deno pins are unchanged.\n')
    if '\n## Downloader recommendation\n' in text:
        text = re.sub(r'\n## Downloader recommendation\n.*?(?=\n## |\Z)', lambda _: paragraph, text, flags=re.S)
    else:
        text += paragraph
    files[MAC_NOTICES] = text.encode()
    inputs = json.loads(before[LICENSE_INPUTS])
    for item in inputs['materials']:
        if item['source'] == MAC_NOTICES:
            item['sha256'] = hashlib.sha256(files[MAC_NOTICES]).hexdigest().upper()
    data = (json.dumps(inputs, indent=2) + '\n').encode()
    files[LICENSE_INPUTS] = data.replace(bytes([10]), bytes([13, 10])) if bytes([13, 10]) in before[LICENSE_INPUTS] else data
    return Candidate(versions, before, files, ('pinned RSA/SHA512 signature', 'two complete asset hashes and sizes',
        'complete canonical Windows archive member inventory and licenses', 'fixed Mac Python/Deno compatibility'))


def validate_aria2_version(value, root=ROOT):
    # Read the production allowlist without importing/executing the plugin.
    source = root / 'src/download/adapters/yt_dlp/aria2.py'
    assignments = ast.parse(source.read_bytes()).body
    for platform, name in (('Windows', '_WINDOWS_VERSIONS'), ('macOS', '_MACOS_VERSIONS')):
        definitions = [node.value for node in assignments
                       if isinstance(node, ast.Assign) and any(
                           isinstance(target, ast.Name) and target.id == name
                           for target in node.targets)]
        approved = ast.literal_eval(definitions[0]) if len(definitions) == 1 else ()
        if not isinstance(approved, tuple) or value not in approved:
            raise ValueError(f'{platform} aria2 bridge requires review for this yt-dlp version')


PACKAGES = [('windows', 'yt-dlp_win.zip'), ('macos', 'yt-dlp')]
INPUTS = {'release.json', 'SHA2-256SUMS', 'SHA2-256SUMS.sig', 'yt-dlp_win.zip', 'yt-dlp'}


def material_digest(directory, candidate):
    if directory.is_symlink() or {p.name for p in directory.iterdir()} != INPUTS:
        raise ValueError('Unexpected input set')
    digest = hashlib.sha256(candidate.digest.encode())
    for name in sorted(INPUTS):
        path = directory / name
        if path.is_symlink() or not path.is_file():
            raise ValueError('Expected regular input')
        digest.update(hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def receipt(identity, target):
    return hashlib.sha256(f'{identity}:{target}'.encode()).hexdigest()


def release_asset(items, base, filename):
    matches = [item for item in items if item.get('name') == filename]
    url = base + '/' + filename
    if len(matches) != 1 or matches[0].get('browser_download_url') != url:
        raise ValueError('Unexpected official asset')
    size = matches[0]['size']
    if type(size) is not int or not 0 < size <= 128 * 1024 * 1024:
        raise ValueError('Invalid asset size')
    return dict(name=filename, size=size, browser_download_url=url)


def discover(root=ROOT, validate_current=False, *, mode='check', directory=None, release_metadata=None):
    versions, code = {}, 'E_METADATA'
    try:
        before = {path: (root / path).read_bytes() for path in ALLOWED}
        windows, mac = (json.loads(before[path]) for path in (WINDOWS, MAC))
        current = component(windows, 'yt-dlp')
        version('yt-dlp', current['version'])
        endpoint = 'tags/' + current['version'] if validate_current else 'latest'
        online = mode in ('check', 'discover')
        if online and release_metadata is None:
            raw = metadata(API + endpoint)
        else:
            descriptor = release_metadata if release_metadata is not None else directory / 'release.json'
            if (descriptor.parent.is_symlink() or descriptor.is_symlink() or not descriptor.is_file()
                    or descriptor.stat().st_size > 4096):
                raise ValueError('Invalid release descriptor')
            raw = json.loads(descriptor.read_bytes())
        value, items = release('yt-dlp', raw)
        if validate_current and value != current['version']:
            raise ValueError('Unexpected release tag')
        versions['yt-dlp'] = value
        code = 'E_RECOMMENDATION'
        for manifest in (windows, mac):
            if version('yt-dlp', value) < version('yt-dlp', component(manifest, 'yt-dlp')['version']):
                raise ValueError('Upstream stable is older than recommendation')
        base = 'https://github.com/yt-dlp/yt-dlp/releases/download/' + value
        changed = any(pin['version'] != value or pin['url'] != base + '/' + filename
                      for pin, filename in [(current, 'yt-dlp_win.zip'), (component(mac, 'yt-dlp'), 'yt-dlp')])
        code = 'E_COMPATIBILITY'
        validate_aria2_version(value, root)
        if not changed and not validate_current:
            if not online:
                raise ValueError('Stale update inputs')
            return versions, None, {}
        if mode != 'check' or release_metadata is not None:
            code = 'E_METADATA'
            # Keep only public fields. Consumers require the same canonical descriptor.
            records = [release_asset(items, base, filename) for _, filename in PACKAGES]
            encoded = json.dumps(dict(tag_name=value, draft=False, prerelease=False, assets=records),
                                 sort_keys=True).encode()
            if mode == 'discover':
                directory.mkdir(parents=True)
                (directory / 'release.json').write_bytes(encoded)
                return versions, None, {'changed': True}
            if descriptor.read_bytes() != encoded:
                raise ValueError('Unexpected release descriptor')

        def read(url, limit=128 * 1024 * 1024, size=None):
            if online:
                return fetch(url, limit, size=size)
            path = directory / url.rsplit('/', 1)[1]
            if mode == 'stage':
                data = fetch(url, limit, size=size)
                with path.open('xb') as stream:
                    stream.write(data)
                return data
            if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
                raise ValueError('Invalid staged input')
            return path.read_bytes()

        code = 'E_DOWNLOAD'
        sums = read(base + '/SHA2-256SUMS', 1024 * 1024)
        signature = read(base + '/SHA2-256SUMS.sig', 4096)
        code = 'E_SIGNATURE'
        verify_signature('yt-dlp', sums, signature, root)
        code = 'E_ASSET'
        assets = {}
        for target, filename in PACKAGES:
            record = release_asset(items, base, filename)
            assets['yt-dlp-' + target] = signed_asset(record['browser_download_url'], record['size'],
                                                      sums, filename, read)
        code = 'E_COMPATIBILITY'
        ejs = inspect_yt(assets['yt-dlp-macos'], component(mac, 'python')['version'], component(mac, 'deno')['version'])
        if component(windows, 'deno')['version'] != component(mac, 'deno')['version']:
            raise ValueError('Deno pins differ')
        code = 'E_GENERATION'
        candidate = generate(before, versions, assets, ejs)
        if validate_current:
            code = 'E_CURRENT_MANIFEST'
            validate_manifest_records(before, versions, assets)
        return versions, candidate, assets
    except Exception as error:
        raise UpdateFailure(code, versions) from error


def run(command, cwd=None):
    env = {k: v for k, v in os.environ.items() if k != TOKEN}
    return subprocess.run(command, cwd=cwd, env=env, check=True, text=True, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=120).stdout.strip()


def python_archive(candidate, path=None, stage=False):
    pin = component(json.loads(candidate.before[MAC]), 'python')
    if path is not None and not stage:
        if path.is_symlink() or not path.is_file() or path.stat().st_size != pin['bytes']:
            raise ValueError('Invalid fixed Python input')
        archive = path.read_bytes()
    else:
        archive = fetch(pin['url'], size=pin['bytes'])
    if len(archive) != pin['bytes'] or hashlib.sha256(archive).hexdigest().upper() != pin['sha256']:
        raise ValueError('Fixed Python archive hash mismatch')
    if stage:
        with path.open('xb') as stream:
            stream.write(archive)
    return archive


def probe(candidate, assets, target, python_path=None):
    if target == 'windows' and sys.platform != 'win32':
        raise ValueError('Windows probe requires Windows')
    if target == 'macos' and (sys.platform != 'darwin' or platform.machine() != 'arm64'):
        raise ValueError('Mac probe requires Apple Silicon macOS')
    with tempfile.TemporaryDirectory(prefix='ameow-downloader-probe-') as temporary:
        directory = Path(temporary)
        if target == 'windows':
            asset = assets['yt-dlp-windows']
            members = windows_files(asset, candidate.versions['yt-dlp'])
            with zipfile.ZipFile(io.BytesIO(asset.data)) as archive:
                for member in members:
                    path = directory / member['name']
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(archive.read(member['archive_path']))
            command = [str(directory / 'yt-dlp.exe'), '--ignore-config', '--version']
        else:
            python = component(json.loads(candidate.before[MAC]), 'python')
            archive = python_archive(candidate, python_path)
            with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as tar:
                tar.extractall(directory, filter='data')
            interpreter = directory / python['files'][0]['name']
            if hashlib.sha256(interpreter.read_bytes()).hexdigest().upper() != python['files'][0]['sha256']:
                raise ValueError('Fixed Python executable hash mismatch')
            if run([str(interpreter), '-I', '-B', '--version']) != python['files'][0]['version_contains']:
                raise ValueError('Fixed Python probe failed')
            yt = directory / 'yt-dlp'
            yt.write_bytes(assets['yt-dlp-macos'].data)
            command = [str(interpreter), '-I', '-B', str(yt), '--ignore-config', '--version']
        if run(command, directory) != candidate.versions['yt-dlp']:
            raise ValueError('Native yt-dlp version probe failed')


def result_for(status, versions, candidate=None, validation=(), reason=None):
    event = 'update' if status in ('candidate', 'pr_opened') else status
    identity = {'event': event, 'versions': versions}
    if status == 'failed':
        identity['code'] = (reason or 'E_UNKNOWN').split(':', 1)[0]
    material = json.dumps(identity, sort_keys=True)
    return RunResult(1, status, versions, 'downloader-' + hashlib.sha256(material.encode()).hexdigest(),
                     list(validation), reason=reason)


def patch_text(candidate):
    return ''.join(''.join(difflib.unified_diff(candidate.before[path].decode().splitlines(True),
                                             candidate.files[path].decode().splitlines(True),
                                             fromfile='a/' + path, tofile='b/' + path))
                   for path in sorted(candidate.files))


def publish(directory, candidate, result):
    payload = {'schema': 1, 'digest': candidate.digest, 'versions': candidate.versions,
               'before': {p: b.decode() for p, b in candidate.before.items()},
               'files': {p: b.decode() for p, b in candidate.files.items()}}
    contents = {'candidate.patch': patch_text(candidate).encode(),
                'candidate.json': (json.dumps(payload, indent=2) + '\n').encode(),
                'result.json': (json.dumps(asdict(result), indent=2) + '\n').encode(),
                'validation.md': ('\n'.join('- ' + s for s in result.validation) + '\n').encode()}
    if directory.exists():
        if (directory.is_symlink() or not directory.is_dir()
                or {p.name for p in directory.iterdir()} != set(contents)
                or any((directory / name).is_symlink() or not (directory / name).is_file()
                       or (directory / name).read_bytes() != data for name, data in contents.items())):
            raise ValueError('Existing candidate directory differs from verified publication')
        return
    directory.mkdir(parents=True, exist_ok=False)
    for name, data in contents.items():
        (directory / name).write_bytes(data)


def load_candidate(directory, root=ROOT):
    raw = json.loads((directory / 'candidate.json').read_bytes())
    if raw.get('schema') != 1 or set(raw['before']) != set(ALLOWED) or set(raw['files']) != set(ALLOWED):
        raise ValueError('Candidate file allowlist mismatch')
    candidate = Candidate(raw['versions'], {p: s.encode() for p, s in raw['before'].items()},
                          {p: s.encode() for p, s in raw['files'].items()}, ())
    if candidate.digest != raw['digest'] or (directory / 'candidate.patch').read_bytes().decode() != patch_text(candidate):
        raise ValueError('Candidate content digest mismatch')
    for path, before in candidate.before.items():
        if (root / path).read_bytes() != before:
            raise ValueError('Candidate base no longer matches checkout')
    result = RunResult(**json.loads((directory / 'result.json').read_bytes()))
    if (result.status != 'candidate' or result.versions != candidate.versions
            or result.notification_key != result_for('candidate', candidate.versions, candidate).notification_key):
        raise ValueError('Candidate result identity mismatch')
    return candidate, result


def open_pr(directory, root=ROOT):
    candidate, result = load_candidate(directory, root)
    repository = os.environ.get('GITHUB_REPOSITORY', '')
    try:
        if repository != 'Wutpeach/Ameow':
            raise ValueError('Unexpected PR destination')
        default = json.loads(run(['gh', 'api', f'repos/{repository}']))['default_branch']
        existing = json.loads(run(['gh', 'pr', 'list', '--repo', repository, '--head', BRANCH,
                                   '--base', default, '--state', 'open', '--json', 'url,number,headRepositoryOwner']))
        existing = [pr for pr in existing if pr['headRepositoryOwner']['login'].lower() == 'wutpeach']
        if len(existing) > 1:
            raise ValueError('Multiple downloader update PRs exist')
        run(['git', 'fetch', 'origin', default], root)
        if run(['git', 'rev-parse', 'HEAD'], root) != run(['git', 'rev-parse', f'origin/{default}'], root):
            result.reason = 'Main advanced; retain candidate and retry on the next run'
            return result
        run(['git', 'config', 'user.name', 'github-actions[bot]'], root)
        run(['git', 'config', 'user.email', '41898282+github-actions[bot]@users.noreply.github.com'], root)
        remote = run(['git', 'ls-remote', '--heads', 'origin', BRANCH], root)
        if remote:
            run(['git', 'fetch', 'origin', BRANCH], root)
            for path in (WINDOWS, MAC):
                previous = json.loads(run(['git', 'show', 'FETCH_HEAD:' + path], root))
                if version('yt-dlp', component(previous, 'yt-dlp')['version']) > version('yt-dlp', candidate.versions['yt-dlp']):
                    result.reason = 'Newer recommendation already on the managed branch; retain candidate'
                    return result
            run(['git', 'checkout', '-B', BRANCH, 'FETCH_HEAD'], root)
            # Record main ancestry so the PR diff contains only the candidate.
            run(['git', 'merge', '--strategy=ours', '--no-commit', '--no-ff', f'origin/{default}'], root)
            run(['git', 'read-tree', '--reset', '-u', f'origin/{default}'], root)
        else:
            run(['git', 'checkout', '-b', BRANCH], root)
        for path, data in candidate.files.items():
            (root / path).write_bytes(data)
        run(['git', 'add', '--', *ALLOWED], root)
        merge_head = root / run(['git', 'rev-parse', '--git-path', 'MERGE_HEAD'], root)
        if run(['git', 'diff', '--cached', '--name-only'], root) or merge_head.is_file():
            run(['git', '-c', 'user.name=github-actions[bot]',
                 '-c', 'user.email=41898282+github-actions[bot]@users.noreply.github.com',
                 'commit', '-m', 'chore(downloaders): update pinned recommendations'], root)
            run(['git', 'push', 'origin', f'HEAD:refs/heads/{BRANCH}'], root)
        body = directory.resolve() / 'pr-body.md'
        body.write_text('## Why\n\nKeep pinned downloader recommendations current after signed-asset verification.\n\n'
                        '## What changed\n\n' + ', '.join(f'{n} {v}' for n, v in candidate.versions.items())
                        + '. Runtime selection, Python, Deno and dependency pins are unchanged.\n\n'
                        '## Verification\n\nPinned signatures, full asset hashes and sizes, fixed closure compatibility, '
                        'unit checks, Windows executable probes and Apple Silicon managed-launcher probes passed.\n',
                        encoding='utf-8', newline='\n')
        if existing:
            run(['gh', 'pr', 'edit', str(existing[0]['number']), '--repo', repository,
                 '--title', 'chore(downloaders): update pinned recommendations', '--body-file', str(body)], root)
            result.pr_url = existing[0]['url']
        else:
            result.pr_url = run(['gh', 'pr', 'create', '--repo', repository, '--base', default, '--head', BRANCH,
                                 '--title', 'chore(downloaders): update pinned recommendations', '--body-file', str(body)], root)
        result.status = 'pr_opened'
        result.notification_key = result_for('pr_opened', candidate.versions, candidate).notification_key
    except subprocess.CalledProcessError as error:
        detail = (error.stderr or '') + (error.stdout or '')
        if re.search(r'403|401|permission|not permitted|Resource not accessible|not allowed', detail, re.I):
            result.reason = 'PR write permission unavailable; validated candidate retained'
        else:
            raise UpdateFailure('E_PR', candidate.versions) from error
    except Exception as error:
        raise UpdateFailure('E_PR', candidate.versions) from error
    return result


def emit(result, candidate=None):
    encoded = json.dumps(asdict(result), sort_keys=True)
    print(encoded)
    if output := os.environ.get('GITHUB_OUTPUT'):
        with open(output, 'a', encoding='utf-8') as stream:
            for key, value in [('status', result.status), ('notification_key', result.notification_key),
                               ('versions', json.dumps(result.versions, sort_keys=True)),
                               ('pr_url', result.pr_url or ''), ('result_json', encoded),
                               ('digest', candidate.digest if candidate else ''),
                               ('yt_version', result.versions.get('yt-dlp', '')),
]:
                stream.write(f'{key}={value}\n')
    if result.status != 'no_change' and (summary := os.environ.get('GITHUB_STEP_SUMMARY')):
        with open(summary, 'a', encoding='utf-8') as stream:
            stream.write(f'### Downloader Updates: {result.status}\n\n{encoded}\n')
            if result.pr_url:
                stream.write(f'\nPull request: {result.pr_url}\n')


def step_output(key, value):
    print(f'{key}={value}')
    if output := os.environ.get('GITHUB_OUTPUT'):
        with open(output, 'a', encoding='utf-8') as stream:
            print(f'{key}={value}', file=stream)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['discover', 'stage', 'verify', 'check', 'finalize', 'open-pr'])
    parser.add_argument('--platform', choices=['windows', 'macos'])
    parser.add_argument('--release-metadata', type=Path)
    parser.add_argument('--validate-current', action='store_true')
    parser.add_argument('--candidate-dir', type=Path, default=Path('evidence/downloader-candidate'))
    parser.add_argument('--inputs', type=Path, default=Path('evidence/downloader-inputs'))
    parser.add_argument('--python-path', type=Path, default=Path('evidence/python.tar.gz'))
    parser.add_argument('--identity')
    parser.add_argument('--windows-digest')
    parser.add_argument('--macos-digest')
    args = parser.parse_args(argv)
    versions = {}
    code = 'E_METADATA'
    try:
        if args.release_metadata is not None and (args.mode != 'check' or not args.validate_current):
            raise ValueError('Release metadata requires check --validate-current')
        if args.mode == 'open-pr':
            code = 'E_PR'
            emit(open_pr(args.candidate_dir))
            return 0
        if args.validate_current and args.mode != 'check':
            raise ValueError('Current pin checks cannot publish')
        versions, candidate, assets = discover(validate_current=args.validate_current,
                                                mode=args.mode, directory=args.inputs,
                                                release_metadata=args.release_metadata)
        code = 'E_VALIDATION'
        if args.mode == 'discover' and assets:
            step_output('changed', 'true')
            return 0
        if candidate is None:
            if args.mode not in ('check', 'discover'):
                raise ValueError('Missing update candidate')
            emit(result_for('no_change', versions))
            return 0
        if args.mode != 'check':
            identity = material_digest(args.inputs, candidate)
            if args.mode == 'stage':
                code = 'E_PYTHON'
                python_archive(candidate, args.python_path, stage=True)
                step_output('identity', identity)
                return 0
            if identity != args.identity:
                raise ValueError('Input or candidate digest mismatch')
        validation = list(candidate.validation)
        if args.mode in ('check', 'verify'):
            code = 'E_PROBE'
            if not args.platform:
                raise ValueError('A real platform probe is required')
            if args.mode == 'verify':
                probe(candidate, assets, args.platform, args.python_path)
                step_output('receipt', receipt(identity, args.platform))
                return 0
            probe(candidate, assets, args.platform)
            validation.append(f'{args.platform} actual candidate --version probes')
        else:
            if (args.windows_digest != receipt(identity, 'windows')
                    or args.macos_digest != receipt(identity, 'macos')):
                raise ValueError('Independent platform validations do not match candidate bytes')
            validation.extend(['windows actual candidate --version probes',
                               'macos arm64 managed Python and official zipapp probe',
                               'focused Python unit checks'])
        result = result_for('candidate', versions, candidate, validation)
        if args.mode == 'finalize':
            code = 'E_PUBLICATION'
            publish(args.candidate_dir, candidate, result)
        emit(result, candidate)
        return 0
    except Exception as error:
        if isinstance(error, UpdateFailure):
            versions, code = error.versions, error.code
            error = error.__cause__ or error
        emit(result_for('failed', versions, reason=f'{code}: {type(error).__name__}'))
        return 1


if __name__ == '__main__':
    sys.exit(main())
