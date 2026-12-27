#!/usr/bin/env python3
"""Verify releases and deliver exact, allowlisted downloader recommendations."""
import argparse
import ast
from dataclasses import asdict, dataclass
from datetime import date
import difflib
from email.parser import BytesParser
from email.utils import parsedate_to_datetime
import hashlib
import io
import json
import os
from pathlib import Path
import platform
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
GALLERY = 'src/download/macos_gallery.rs'
NOTICES = 'distribution/notices/runtime-acquisition.md'
MAC_NOTICES = 'src/download/macos-runtime-notice-inputs.md'
LICENSES = 'src/download/macos-runtime-licenses.txt'
LICENSE_INPUTS = 'distribution/macos-license-inputs.json'
ALLOWED = (WINDOWS, MAC, GALLERY, NOTICES, MAC_NOTICES, LICENSES, LICENSE_INPUTS)
BRANCH = 'automation/downloader-updates'
HOSTS = {'api.github.com', 'github.com', 'release-assets.githubusercontent.com',
         'codeberg.org', 'pypi.org', 'files.pythonhosted.org'}
HTTP_ATTEMPTS = 3
RETRYABLE_HTTP = {403, 408, 425, 429, 500, 502, 503, 504}
MAX_RETRY_DELAY = 5
FINGERPRINTS = {'yt-dlp': 'ac0cbbe6848d6a873464af4e57cf65933b5a7581',
                'gallery-dl': '3e09f5908333dd83dbdce7375680ca389d365a88'}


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


def fetch(url, limit=128 * 1024 * 1024, size=None):
    request = Request(checked_url(url), headers={'User-Agent': 'Mozilla/5.0 (compatible; Ameow/1.0; +https://github.com/Wutpeach/Ameow)'})
    hostname = urlparse(url).hostname
    for attempt in range(1, HTTP_ATTEMPTS + 1):
        try:
            with build_opener(Redirects()).open(request, timeout=120) as response:
                checked_url(response.url)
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
            print(f'downloader HTTP host={hostname} status={error.code} attempt={attempt}/{HTTP_ATTEMPTS}', file=sys.stderr)
            delay = retry_delay(error.headers, attempt)
            error.close()
            if error.code not in RETRYABLE_HTTP or attempt == HTTP_ATTEMPTS:
                raise
            time.sleep(delay)


def metadata(url):
    return json.loads(fetch(url, 4 * 1024 * 1024))


def release(name, raw):
    if not isinstance(raw, dict) or raw.get('draft') is not False or raw.get('prerelease') is not False:
        raise ValueError(f'Not a published stable {name} release')
    tag = raw.get('tag_name')
    value = tag[1:] if name == 'gallery-dl' and isinstance(tag, str) and tag.startswith('v') else tag
    version(name, value)
    if tag != ('v' if name == 'gallery-dl' else '') + value or not isinstance(raw.get('assets'), list):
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


def signed_asset(url, size, sums, name):
    if type(size) is not int or not 0 < size <= 128 * 1024 * 1024:
        raise ValueError('Invalid asset size')
    expected = checksum(sums, name)
    asset = Asset(checked_url(url), fetch(url, size=size))
    if asset.sha256 != expected:
        raise ValueError(f'Signed checksum mismatch for {name}')
    return asset


def component(manifest, name):
    values = [c for c in manifest['components'] if c['name'] == name]
    if len(values) != 1:
        raise ValueError('Duplicate or missing manifest component')
    return values[0]


def wheel_pins(source):
    records = re.findall(r'Wheel \{ name: "([^"]+)", url: "([^"]+)", bytes: ([0-9]+), sha256: "([A-F0-9]{64})" \}', source)
    if len({record[0] for record in records}) != len(records):
        raise ValueError('Duplicate gallery wheel pin')
    return {name: (url, int(size), digest) for name, url, size, digest in records}


def constant_bytes(source, constant):
    literal = re.search(rf'const {constant}: &str = (".*");', source).group(1)
    data = json.loads(literal).encode()
    digest = re.search(rf'const {constant}_SHA: &str = "([A-F0-9]+)";', source).group(1)
    if hashlib.sha256(data).hexdigest().upper() != digest:
        raise ValueError('Mac launcher/entry constant hash mismatch')
    return data


def validate_manifest_records(before, versions, assets):
    for path, target in ((WINDOWS, 'windows'), (MAC, 'macos')):
        manifest = json.loads(before[path])
        for name, value in versions.items():
            item, asset = component(manifest, name), assets[f'{name}-{target}']
            filename = name + ('.exe' if target == 'windows' else '')
            digest = asset.sha256
            if name == 'gallery-dl' and target == 'macos':
                launcher = constant_bytes(before[GALLERY].decode(), 'LAUNCHER')
                digest = hashlib.sha256(launcher).hexdigest().upper()
            expected_file = {'name': filename, 'archive_path': None, 'sha256': digest,
                             'probe': '--version', 'version_contains': value}
            if (item['version'] != value or item['url'] != asset.url
                    or item['bytes'] != len(asset.data) or item['sha256'] != asset.sha256
                    or item['files'] != [expected_file]):
                raise ValueError('Current manifest file identity differs from verified assets')
    wheel = assets['gallery-dl-macos']
    if wheel_pins(before[GALLERY].decode()).get('gallery.whl') != (wheel.url, len(wheel.data), wheel.sha256):
        raise ValueError('Baseline gallery wheel differs from verified Mac asset')


def inspect_wheel(asset, value, python_version, closure):
    from packaging.markers import default_environment
    from packaging.requirements import Requirement
    from packaging.specifiers import SpecifierSet
    with zipfile.ZipFile(io.BytesIO(asset.data)) as wheel:
        prefix = f'gallery_dl-{value}.dist-info/'
        if len(wheel.namelist()) != len(set(wheel.namelist())) or any(i.file_size > 16 * 1024 * 1024 for i in wheel.infolist()):
            raise ValueError('Invalid wheel entries')
        message = BytesParser().parsebytes(wheel.read(prefix + 'METADATA'))
        tags = BytesParser().parsebytes(wheel.read(prefix + 'WHEEL')).get_all('Tag', [])
        if (len(message.get_all('Name', [])) != 1 or len(message.get_all('Version', [])) != 1
                or message['Name'] not in ('gallery_dl', 'gallery-dl')
                or message['Version'] != value or tags != ['py3-none-any']):
            raise ValueError('Not the expected universal gallery wheel')
        requires_python = message.get_all('Requires-Python', [])
        if len(requires_python) != 1 or not SpecifierSet(requires_python[0]).contains(python_version):
            raise ValueError('Gallery requires a different Python')
        env = default_environment()
        env.update(os_name='posix', sys_platform='darwin', platform_system='Darwin', platform_machine='arm64',
                   python_version='.'.join(python_version.split('.')[:2]),
                   python_full_version=python_version, implementation_version=python_version,
                   implementation_name='cpython', platform_python_implementation='CPython', extra='')
        for raw in message.get_all('Requires-Dist', []):
            requirement = Requirement(raw)
            if requirement.marker and re.search(r'\b(platform_release|platform_version)\b', str(requirement.marker)):
                raise ValueError('OS-version-specific gallery dependency requires manual compatibility review')
            if requirement.marker and not requirement.marker.evaluate(env):
                continue
            name = re.sub('[-_.]+', '-', requirement.name).lower()
            if (requirement.url or requirement.extras or name not in closure
                    or not requirement.specifier.contains(closure[name])):
                raise ValueError(f'Gallery incompatible with fixed dependency closure: {raw}')
        return wheel.read(prefix + 'licenses/LICENSE')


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


def generate(before, versions, assets, ejs, gallery_license):
    """Pure generator. Output is exact bytes for a fixed set of source files."""
    files = dict(before)
    windows, mac = (json.loads(before[path]) for path in (WINDOWS, MAC))
    old_mac_gallery = component(mac, 'gallery-dl')['version']
    old_versions = {name: component(windows, name)['version'] for name in versions}
    old_yt_hash = component(windows, 'yt-dlp')['sha256']
    for path, manifest, suffix in ((WINDOWS, windows, 'windows'), (MAC, mac, 'macos')):
        for name, value in versions.items():
            item = component(manifest, name)
            if version(name, value) < version(name, item['version']):
                raise ValueError('Recommendation downgrade rejected')
            asset = assets[f'{name}-{suffix}']
            repo = 'yt-dlp/yt-dlp' if name == 'yt-dlp' else 'mikf/gallery-dl'
            tag = ('v' if name == 'gallery-dl' else '') + value
            item.update(version=value, url=asset.url, bytes=len(asset.data), sha256=asset.sha256,
                        source=f'https://github.com/{repo}/tree/{tag}')
            item['files'][0]['version_contains'] = value
            if not (name == 'gallery-dl' and suffix == 'macos'):
                item['files'][0]['sha256'] = asset.sha256
            if name == 'yt-dlp' and suffix == 'windows':
                item['license'] = re.sub(r'bundled EJS [0-9.]+', f'bundled EJS {ejs}', item['license'])
        files[path] = (json.dumps(manifest, indent=2) + '\n').encode()
    wheel = assets['gallery-dl-macos']
    lines = before[GALLERY].decode().splitlines(keepends=True)
    matches = [i for i, line in enumerate(lines) if 'Wheel { name: "gallery.whl"' in line]
    if len(matches) != 1:
        raise ValueError('Expected one baseline gallery wheel')
    lines[matches[0]] = f'    Wheel {{ name: "gallery.whl", url: "{wheel.url}", bytes: {len(wheel.data)}, sha256: "{wheel.sha256}" }},\n'
    files[GALLERY] = ''.join(lines).encode()
    notices = before[NOTICES].decode()
    yt_rows = re.findall(r'(?m)^\| yt-dlp \| .*$', notices)
    gallery_rows = re.findall(r'(?m)^- gallery-dl [0-9.]+:.*$', notices)
    if len(yt_rows) != 1 or len(gallery_rows) != 1:
        raise ValueError('Expected current Windows downloader provenance rows')
    if (not yt_rows[0].startswith(f'| yt-dlp | {old_versions["yt-dlp"]} standalone EXE;')
            or not gallery_rows[0].startswith(f'- gallery-dl {old_versions["gallery-dl"]}:')):
        raise ValueError('Current Windows provenance differs from manifest versions')
    row = yt_rows[0].replace(old_versions['yt-dlp'], versions['yt-dlp'])
    row = replace_once(row, old_yt_hash, assets['yt-dlp-windows'].sha256)
    row = re.sub(r'EJS [0-9.]+', f'EJS {ejs}', row)
    row = re.sub(r'https://github.com/yt-dlp/ejs/tree/[0-9.]+',
                 f'https://github.com/yt-dlp/ejs/tree/{ejs}', row)
    notices = replace_once(notices, yt_rows[0], row)
    notices = replace_once(notices, gallery_rows[0],
                           gallery_rows[0].replace(old_versions['gallery-dl'], versions['gallery-dl']))
    files[NOTICES] = notices.encode()
    value = versions['gallery-dl']
    notice = before[MAC_NOTICES].decode()
    line = next(line for line in notice.splitlines() if line.startswith('| gallery-dl |'))
    files[MAC_NOTICES] = replace_once(notice, line, line.replace(old_mac_gallery, value)).encode()
    text = files[MAC_NOTICES].decode()
    text = re.sub(r'The yt-dlp [0-9.]+ zipapp includes EJS [0-9.]+\..*?optional extras remain disabled\.',
                  f'The yt-dlp {versions["yt-dlp"]} zipapp includes EJS {ejs}. Its bytes and the gallery-dl\n'
                  f'{value} wheel matched signed upstream checksums. The wheel also matched\n'
                  'its PyPI SHA-256 and size. Python, Deno and the required gallery dependencies\n'
                  'fit the existing fixed closure; optional extras remain disabled.', text, flags=re.S)
    files[MAC_NOTICES] = text.encode()
    license_text = before[LICENSES].decode()
    markers = list(re.finditer(r'===== gallery wheel: gallery_dl-[0-9.]+\.dist-info/licenses/LICENSE =====', license_text))
    if len(markers) != 1:
        raise ValueError('Expected one gallery license header')
    match = markers[0]
    end = license_text.find('\n===== ', match.end())
    if end == -1:
        end = len(license_text)
    if license_text[match.end():end].strip() != gallery_license.decode().strip():
        raise ValueError('Gallery license changed; manual notice review required')
    files[LICENSES] = replace_once(license_text, match[0], f'===== gallery wheel: gallery_dl-{value}.dist-info/licenses/LICENSE =====').encode()
    inputs = json.loads(before[LICENSE_INPUTS])
    for item in inputs['materials']:
        if item['source'] in (MAC_NOTICES, LICENSES):
            item['sha256'] = hashlib.sha256(files[item['source']]).hexdigest().upper()
    files[LICENSE_INPUTS] = (json.dumps(inputs, indent=2) + '\n').encode()
    return Candidate(versions, before, files, ('pinned RSA/SHA512 signatures', 'four complete asset hashes and sizes',
                                             'fixed Python/Deno/dependency compatibility', 'unchanged gallery license'))


def discover(root=ROOT, validate_current=False):
    versions = {}
    code = 'E_METADATA'
    try:
        before = {path: (root / path).read_bytes() for path in ALLOWED}
        windows, mac = (json.loads(before[path]) for path in (WINDOWS, MAC))
        releases = {}
        for name, api in [('yt-dlp', 'https://api.github.com/repos/yt-dlp/yt-dlp/releases/'),
                          ('gallery-dl', 'https://codeberg.org/api/v1/repos/mikf/gallery-dl/releases/')]:
            tag = ('v' if name == 'gallery-dl' else '') + component(windows, name)['version']
            endpoint = f'tags/{tag}' if validate_current else 'latest'
            releases[name] = release(name, metadata(api + endpoint))
            versions[name] = releases[name][0]
        code = 'E_RECOMMENDATION'
        changed = False
        for manifest in (windows, mac):
            for name, value in versions.items():
                current = component(manifest, name)['version']
                if version(name, value) < version(name, current):
                    raise ValueError('Upstream stable release is older than recommendation')
                changed |= value != current
        if not changed and not validate_current:
            return versions, None, {}
        assets = {}
        for name, (value, items) in releases.items():
            base = (f'https://github.com/yt-dlp/yt-dlp/releases/download/{value}' if name == 'yt-dlp'
                    else f'https://codeberg.org/mikf/gallery-dl/releases/download/v{value}')
            sums_name = 'SHA2-256SUMS' if name == 'yt-dlp' else 'SHA256SUMS'
            code = 'E_DOWNLOAD'
            sums = fetch(f'{base}/{sums_name}', 1024 * 1024)
            signature = fetch(f'{base}/{sums_name}.sig', 4096)
            code = 'E_SIGNATURE'
            verify_signature(name, sums, signature, root)
            code = 'E_ASSET'
            for suffix, filename in [('windows', f'{name}.exe')] + ([('macos', 'yt-dlp')] if name == 'yt-dlp' else []):
                records = [item for item in items if item.get('name') == filename]
                if len(records) != 1 or records[0].get('browser_download_url') != f'{base}/{filename}':
                    raise ValueError('Missing or unexpected official release asset')
                assets[f'{name}-{suffix}'] = signed_asset(f'{base}/{filename}', records[0]['size'], sums, filename)
            if name == 'gallery-dl':
                pypi = metadata(f'https://pypi.org/pypi/gallery-dl/{value}/json')
                filename = f'gallery_dl-{value}-py3-none-any.whl'
                records = [item for item in pypi['urls'] if item.get('filename') == filename
                           and item.get('packagetype') == 'bdist_wheel' and item.get('yanked') is False]
                if len(records) != 1 or urlparse(records[0]['url']).hostname != 'files.pythonhosted.org':
                    raise ValueError('Missing unyanked universal PyPI wheel')
                asset = signed_asset(records[0]['url'], records[0]['size'], sums, filename)
                if asset.sha256.lower() != records[0]['digests']['sha256']:
                    raise ValueError('PyPI and signed wheel digests differ')
                assets['gallery-dl-macos'] = asset
        code = 'E_COMPATIBILITY'
        pins = wheel_pins(before[GALLERY].decode())
        closure = {}
        for key, (url, _, _) in pins.items():
            if key == 'gallery.whl':
                continue
            match = re.fullmatch(r'([A-Za-z0-9_]+)-([0-9.]+)-py3-none-any.whl', url.rsplit('/', 1)[-1])
            if not match:
                raise ValueError('Unknown fixed dependency wheel')
            closure[match[1].replace('_', '-')] = match[2]
        if set(closure) != {'requests', 'idna', 'urllib3', 'charset-normalizer', 'certifi'}:
            raise ValueError('Unexpected fixed gallery dependency closure')
        python_version = component(mac, 'python')['version']
        license_bytes = inspect_wheel(assets['gallery-dl-macos'], versions['gallery-dl'], python_version, closure)
        ejs = inspect_yt(assets['yt-dlp-macos'], python_version, component(mac, 'deno')['version'])
        if component(windows, 'deno')['version'] != component(mac, 'deno')['version']:
            raise ValueError('Deno pins differ across platforms')
        code = 'E_GENERATION'
        candidate = generate(before, versions, assets, ejs, license_bytes)
        if validate_current:
            code = 'E_CURRENT_MANIFEST'
            validate_manifest_records(before, versions, assets)
        return versions, candidate, assets
    except Exception as error:
        raise UpdateFailure(code, versions) from error


def run(command, cwd=None):
    return subprocess.run(command, cwd=cwd, check=True, text=True, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=120).stdout.strip()


def probe(candidate, assets, target):
    if target == 'windows' and sys.platform != 'win32':
        raise ValueError('Windows probe requires Windows')
    if target == 'macos' and (sys.platform != 'darwin' or platform.machine() != 'arm64'):
        raise ValueError('Mac probe requires Apple Silicon macOS')
    with tempfile.TemporaryDirectory(prefix='ameow-downloader-probe-') as temporary:
        directory = Path(temporary)
        commands = {}
        if target == 'windows':
            for name in candidate.versions:
                path = directory / f'{name}.exe'
                path.write_bytes(assets[f'{name}-windows'].data)
                commands[name] = [str(path), '--ignore-config', '--version']
        else:
            mac = json.loads(candidate.before[MAC])
            python = component(mac, 'python')
            archive = fetch(python['url'], size=python['bytes'])
            if hashlib.sha256(archive).hexdigest().upper() != python['sha256']:
                raise ValueError('Fixed Python archive hash mismatch')
            with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as tar:
                tar.extractall(directory, filter='data')
            interpreter = directory / python['files'][0]['name']
            if hashlib.sha256(interpreter.read_bytes()).hexdigest().upper() != python['files'][0]['sha256']:
                raise ValueError('Fixed Python executable hash mismatch')
            if run([str(interpreter), '-I', '-B', '--version']) != python['files'][0]['version_contains']:
                raise ValueError('Fixed Python version probe failed')
            yt = directory / 'yt-dlp'
            yt.write_bytes(assets['yt-dlp-macos'].data)
            commands['yt-dlp'] = [str(interpreter), '-I', '-B', str(yt), '--ignore-config', '--version']
            wheels = directory / 'gallery-wheels'
            wheels.mkdir()
            for name, (url, size, digest) in wheel_pins(candidate.files[GALLERY].decode()).items():
                data = assets['gallery-dl-macos'].data if name == 'gallery.whl' else fetch(url, size=size)
                if len(data) != size or hashlib.sha256(data).hexdigest().upper() != digest:
                    raise ValueError('Fixed dependency wheel hash mismatch')
                (wheels / name).write_bytes(data)
            source = candidate.files[GALLERY].decode()
            for constant, name in [('LAUNCHER', 'gallery-dl'), ('ENTRY', 'gallery-entry.py')]:
                (directory / name).write_bytes(constant_bytes(source, constant))
            launcher = directory / 'gallery-dl'
            launcher.chmod(0o755)
            if hashlib.sha256(launcher.read_bytes()).hexdigest().upper() != component(mac, 'gallery-dl')['files'][0]['sha256']:
                raise ValueError('Mac launcher identity changed')
            commands['gallery-dl'] = [str(launcher), '--ignore-config', '--version']
        for name, command in commands.items():
            if run(command, directory) != candidate.versions[name]:
                raise ValueError(f'{target} {name} version probe failed')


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
                               ('gallery_version', result.versions.get('gallery-dl', ''))]:
                stream.write(f'{key}={value}\n')
    if result.status != 'no_change' and (summary := os.environ.get('GITHUB_STEP_SUMMARY')):
        with open(summary, 'a', encoding='utf-8') as stream:
            stream.write(f'### Downloader Updates: {result.status}\n\n{encoded}\n')
            if result.pr_url:
                stream.write(f'\nPull request: {result.pr_url}\n')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['check', 'finalize', 'open-pr'])
    parser.add_argument('--platform', choices=['windows', 'macos'])
    parser.add_argument('--validate-current', action='store_true')
    parser.add_argument('--candidate-dir', type=Path, default=Path('evidence/downloader-candidate'))
    parser.add_argument('--windows-digest')
    parser.add_argument('--macos-digest')
    args = parser.parse_args(argv)
    versions = {}
    code = 'E_METADATA'
    try:
        if args.mode == 'open-pr':
            code = 'E_PR'
            emit(open_pr(args.candidate_dir))
            return 0
        versions, candidate, assets = discover(validate_current=args.validate_current)
        code = 'E_VALIDATION'
        if candidate is None:
            if args.mode == 'finalize' and (args.windows_digest or args.macos_digest):
                raise ValueError('Stable release changed after native validation')
            emit(result_for('no_change', versions))
            return 0
        validation = list(candidate.validation)
        if args.mode == 'check':
            code = 'E_PROBE'
            if not args.platform:
                raise ValueError('A real platform probe is required')
            probe(candidate, assets, args.platform)
            validation.append(f'{args.platform} actual candidate --version probes')
        else:
            code = 'E_VALIDATION'
            if args.validate_current or args.windows_digest != candidate.digest or args.macos_digest != candidate.digest:
                raise ValueError('Independent platform validations do not match candidate bytes')
            validation.extend(['windows actual candidate --version probes',
                               'macos arm64 managed Python, dependency wheels and exact launcher probes',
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
