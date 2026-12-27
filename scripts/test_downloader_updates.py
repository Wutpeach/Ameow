import copy
from contextlib import redirect_stderr
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch, Mock
from urllib.error import HTTPError
import zipfile

import downloader_updates as updates


def snapshot():
    return {path: (updates.ROOT / path).read_bytes() for path in updates.ALLOWED}


def assets():
    return {f'{name}-{target}': updates.Asset(
        f'https://github.com/example/{name}-{target}', f'{name}-{target}'.encode())
        for name in ('yt-dlp', 'gallery-dl') for target in ('windows', 'macos')}


def license_body(before):
    text = before[updates.LICENSES].decode()
    start = text.index('===== gallery wheel:')
    start = text.index('\n', start)
    end = text.find('\n===== ', start)
    return text[start:end if end != -1 else len(text)].strip().encode()


def candidate():
    before = snapshot()
    return updates.generate(before, {'yt-dlp': '2099.12.31', 'gallery-dl': '9.0.1'},
                            assets(), '0.9.0', license_body(before))


def wheel(requirements='Requires-Dist: Requests>=2.11.0\n', python='>=3.8', tag='py3-none-any'):
    buffer = io.BytesIO()
    prefix = 'gallery_dl-9.0.1.dist-info/'
    with zipfile.ZipFile(buffer, 'w') as archive:
        archive.writestr(prefix + 'METADATA', f'Name: gallery_dl\nVersion: 9.0.1\nRequires-Python: {python}\n{requirements}')
        archive.writestr(prefix + 'WHEEL', f'Wheel-Version: 1.0\nTag: {tag}\n')
        archive.writestr(prefix + 'licenses/LICENSE', 'license')
    return updates.Asset('https://files.pythonhosted.org/gallery.whl', buffer.getvalue())


def http_response(url, data=b'good'):
    response = Mock(url=url, headers={'Content-Length': str(len(data))})
    response.read.return_value = data
    response.__enter__ = Mock(return_value=response)
    response.__exit__ = Mock(return_value=False)
    return response


class Trust(unittest.TestCase):
    def test_transient_http_retry_preserves_source_and_sanitizes_diagnostics(self):
        initial = 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS.sig'
        resolved = 'https://release-assets.githubusercontent.com/asset?X-Amz-Signature=signed-query-secret'
        attempts = []

        def open_request(request, timeout):
            self.assertEqual(request.get_header('User-agent'),
                             'Mozilla/5.0 (compatible; Ameow/1.0; +https://github.com/Wutpeach/Ameow)')
            attempts.append(request.full_url)
            redirect = updates.Redirects().redirect_request(request, None, 302, 'redirect', {}, resolved)
            self.assertEqual(redirect.full_url, resolved)
            if len(attempts) < 3:
                raise HTTPError(resolved, 403 if len(attempts) == 1 else 429,
                                'credential-secret', {'Retry-After': '600' if len(attempts) == 1 else 'header-secret'},
                                io.BytesIO(b'response-body-secret'))
            return http_response(resolved)

        diagnostic = io.StringIO()
        with patch.object(updates, 'build_opener') as opener, patch.object(updates.time, 'sleep') as sleep, \
                redirect_stderr(diagnostic):
            opener.return_value.open.side_effect = open_request
            self.assertEqual(updates.fetch(initial, size=4), b'good')
        self.assertEqual(attempts, [initial] * 3)
        self.assertEqual([call.args[0] for call in sleep.call_args_list], [5, 2])
        self.assertEqual(diagnostic.getvalue().splitlines(), [
            'downloader HTTP host=github.com status=403 attempt=1/3',
            'downloader HTTP host=github.com status=429 attempt=2/3'])
        self.assertNotIn('secret', diagnostic.getvalue())
        self.assertNotIn('https://', diagnostic.getvalue())

    def test_persistent_and_permanent_http_failures_are_bounded(self):
        for status, maximum in [(403, 3), (408, 3), (425, 3), (429, 3), (500, 3),
                                (502, 3), (503, 3), (504, 3), (404, 1), (401, 1)]:
            with self.subTest(status=status), patch.object(updates, 'build_opener') as opener, \
                    patch.object(updates.time, 'sleep') as sleep, redirect_stderr(io.StringIO()) as diagnostic:
                def fail(*args, **kwargs):
                    raise HTTPError('https://codeberg.org/hidden?token=secret', status, 'private', {}, io.BytesIO(b'secret'))
                opener.return_value.open.side_effect = fail
                with self.assertRaises(HTTPError):
                    updates.fetch('https://codeberg.org/mikf/gallery-dl/releases/download/v1.32.23/SHA256SUMS.sig')
                self.assertEqual(opener.return_value.open.call_count, maximum)
                self.assertEqual(sleep.call_count, maximum - 1)
                self.assertIn(f'host=codeberg.org status={status} attempt={maximum}/3', diagnostic.getvalue())
                self.assertNotIn('secret', diagnostic.getvalue())

    def test_retries_keep_redirect_and_final_response_guards(self):
        for destination, through_redirect in [('https://evil.test/asset', True),
                                               ('http://github.com/asset', True),
                                               ('https://user:secret@github.com/asset', True),
                                               ('https://evil.test/asset', False)]:
            count = 0

            def open_request(request, timeout):
                nonlocal count
                count += 1
                if count == 1:
                    raise HTTPError('https://github.com/asset', 503, 'temporary', {}, io.BytesIO())
                if through_redirect:
                    updates.Redirects().redirect_request(request, None, 302, 'redirect', {}, destination)
                return http_response(destination)

            with self.subTest(destination=destination, redirect=through_redirect), \
                    patch.object(updates, 'build_opener') as opener, patch.object(updates.time, 'sleep') as sleep, \
                    redirect_stderr(io.StringIO()):
                opener.return_value.open.side_effect = open_request
                with self.assertRaises(ValueError):
                    updates.fetch('https://github.com/asset')
                self.assertEqual(count, 2)
                sleep.assert_called_once_with(1)

    def test_retry_after_seconds_dates_and_invalid_values_are_capped(self):
        with patch.object(updates.time, 'time', return_value=0):
            for header, expected in [('0', 0), ('3', 3), ('99999', 5),
                                     ('Thu, 01 Jan 1970 00:00:04 GMT', 4),
                                     ('Thu, 01 Jan 1970 00:05:00 GMT', 5),
                                     ('Wed, 31 Dec 1969 23:59:59 GMT', 0), ('invalid', 2)]:
                with self.subTest(header=header):
                    self.assertEqual(updates.retry_delay({'Retry-After': header}, 2), expected)
            self.assertEqual(updates.retry_delay(None, 1), 1)

    def test_actual_hash_and_signature_failures_are_never_retried(self):
        sums = hashlib.sha256(b'good').hexdigest().encode() + b'  tool\n'
        with patch.object(updates, 'build_opener') as opener, patch.object(updates.time, 'sleep') as sleep:
            opener.return_value.open.return_value = http_response('https://files.pythonhosted.org/tool', b'evil')
            with self.assertRaisesRegex(ValueError, 'Signed checksum mismatch'):
                updates.signed_asset('https://files.pythonhosted.org/tool', 4, sums, 'tool')
            self.assertEqual(opener.return_value.open.call_count, 1)
            sleep.assert_not_called()
        fixture = updates.ROOT / 'assets/test/yt-dlp-2026.10.26-SHA2-256SUMS'
        damaged = b'!' + fixture.read_bytes()[1:]
        signature = fixture.with_name(fixture.name + '.sig').read_bytes()
        manifest = json.loads(snapshot()[updates.WINDOWS])
        releases = [{'tag_name': ('v' if name == 'gallery-dl' else '') + updates.component(manifest, name)['version'],
                     'draft': False, 'prerelease': False, 'assets': []} for name in ('yt-dlp', 'gallery-dl')]
        with patch.object(updates, 'metadata', side_effect=releases), patch.object(updates, 'build_opener') as opener, \
                patch.object(updates.time, 'sleep') as sleep:
            opener.return_value.open.side_effect = [http_response('https://github.com/sums', damaged),
                                                    http_response('https://github.com/signature', signature)]
            with self.assertRaises(updates.UpdateFailure) as failure:
                updates.discover(validate_current=True)
            self.assertEqual(failure.exception.code, 'E_SIGNATURE')
            self.assertEqual(opener.return_value.open.call_count, 2)
            sleep.assert_not_called()

    def test_signature_http_failure_retains_targets_and_stable_network_identity(self):
        manifest = json.loads(snapshot()[updates.WINDOWS])
        versions = {name: updates.component(manifest, name)['version'] for name in ('yt-dlp', 'gallery-dl')}
        results = []
        for _ in range(2):
            with tempfile.TemporaryDirectory() as temporary:
                releases = [{'tag_name': ('v' if name == 'gallery-dl' else '') + versions[name],
                             'draft': False, 'prerelease': False, 'assets': []} for name in versions]
                errors = [HTTPError('https://release-assets.githubusercontent.com/asset?token=' + temporary,
                                    503, temporary, {'Retry-After': '0'}, io.BytesIO(b'secret')) for _ in range(3)]
                with patch.object(updates, 'metadata', side_effect=releases), \
                        patch.object(updates, 'build_opener') as opener, patch.object(updates.time, 'sleep'), \
                        patch.object(updates, 'verify_signature') as verify, patch.object(updates, 'publish') as publish, \
                        patch.object(updates, 'emit') as emit, redirect_stderr(io.StringIO()) as diagnostic:
                    opener.return_value.open.side_effect = [http_response('https://github.com/sums', b'sums'), *errors]
                    self.assertEqual(updates.main(['check', '--validate-current', '--platform', 'windows']), 1)
                    self.assertEqual(opener.return_value.open.call_count, 4)
                    self.assertEqual(emit.call_args.args[0].versions, versions)
                    self.assertEqual(emit.call_args.args[0].reason, 'E_DOWNLOAD: HTTPError')
                    self.assertIn('host=github.com status=503 attempt=3/3', diagnostic.getvalue())
                    self.assertNotIn(temporary, diagnostic.getvalue())
                    self.assertNotIn('secret', diagnostic.getvalue())
                    verify.assert_not_called()
                    publish.assert_not_called()
                    results.append(emit.call_args.args[0])
        self.assertEqual(results[0].notification_key, results[1].notification_key)

    def test_pinned_signatures_and_tampering(self):
        for name, fixture in [('yt-dlp', 'yt-dlp-2026.10.26-SHA2-256SUMS'),
                              ('gallery-dl', 'gallery-dl-1.32.21-SHA256SUMS')]:
            sums = (updates.ROOT / 'assets/test' / fixture).read_bytes()
            signature = (updates.ROOT / 'assets/test' / (fixture + '.sig')).read_bytes()
            with self.subTest(name=name):
                updates.verify_signature(name, sums, signature)
                for damaged in [sums + b'\n', bytes([sums[0] ^ 1]) + sums[1:], sums.replace(b'\n', b'\r\n')]:
                    with self.assertRaises(Exception):
                        updates.verify_signature(name, damaged, signature)
                for damaged in [signature + b'\0', signature[:-1] + bytes([signature[-1] ^ 1])]:
                    with self.assertRaises(Exception):
                        updates.verify_signature(name, sums, damaged)
                for n in range(len(signature)):
                    with self.assertRaises(Exception):
                        updates.verify_signature(name, sums, signature[:n])
                with self.assertRaises(Exception):
                    updates.verify_signature('gallery-dl' if name == 'yt-dlp' else 'yt-dlp', sums, signature)

    def test_signer_identity_matches_app(self):
        source = (updates.ROOT / 'src/download/release_signature.rs').read_text()
        for fingerprint in updates.FINGERPRINTS.values():
            numbers = [f'0x{fingerprint[i:i+2]}' for i in range(0, len(fingerprint), 2)]
            self.assertIn(','.join(numbers), ''.join(source.split()))

    def test_strict_stable_metadata(self):
        for name, valid in [('yt-dlp', '2026.12.12'), ('gallery-dl', '1.32.23')]:
            raw = {'tag_name': ('v' if name == 'gallery-dl' else '') + valid,
                   'prerelease': False, 'draft': False, 'assets': []}
            self.assertEqual(updates.release(name, raw)[0], valid)
            for key, value in [('prerelease', True), ('draft', True), ('assets', None),
                               ('tag_name', raw['tag_name'] + '-rc1'), ('tag_name', '1.2.3\nrun')]:
                with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                    updates.release(name, {**raw, key: value})
        for value in ['2026.02.30', '2026.1.01', 'v2026.12.12', '２０２６.１２.１２', '2026.12.12\n']:
            with self.assertRaises(ValueError):
                updates.version('yt-dlp', value)
        for value in ['1.2', '01.2.3', '1.2.3.4', '1.2.3rc1']:
            with self.assertRaises(ValueError):
                updates.version('gallery-dl', value)

    def test_asset_hash_and_size_fail_closed(self):
        sums = hashlib.sha256(b'good').hexdigest().encode() + b'  tool\n'
        with patch.object(updates, 'fetch', return_value=b'bad'), self.assertRaises(ValueError):
            updates.signed_asset('https://github.com/tool', 4, sums, 'tool')
        with self.assertRaises(ValueError):
            updates.signed_asset('https://github.com/tool', -1, sums, 'tool')
        with self.assertRaises(ValueError):
            updates.checksum(sums + sums, 'tool')

    def test_network_boundary_checks_redirects_and_truncation(self):
        for url in ['http://github.com/tool', 'https://evil.test/tool', 'https://github.com:443/tool',
                    'https://user@github.com/tool', 'https://github.com/tool#fragment']:
            with self.assertRaises(ValueError):
                updates.checked_url(url)
        response = Mock(url='https://github.com/tool', headers={'Content-Length': '4'})
        response.read.return_value = b'abc'
        response.__enter__ = Mock(return_value=response)
        response.__exit__ = Mock(return_value=False)
        with patch.object(updates, 'build_opener') as opener:
            opener.return_value.open.return_value = response
            with self.assertRaises(ValueError):
                updates.fetch('https://github.com/tool', size=4)
            response.headers = {'Content-Length': '9'}
            with self.assertRaises(ValueError):
                updates.fetch('https://github.com/tool', limit=8)


class Compatibility(unittest.TestCase):
    def test_fixed_python_and_dependency_closure(self):
        check = lambda asset: updates.inspect_wheel(asset, '9.0.1', '3.13.18', {'requests': '2.34.2'})
        self.assertEqual(check(wheel()), b'license')
        self.assertEqual(check(wheel('Requires-Dist: new-package; extra == "optional"\n')), b'license')
        with self.assertRaises(ValueError):
            check(wheel('Requires-Dist: new-package; os_name == "posix"\n'))
        with self.assertRaises(ValueError):
            check(wheel('Requires-Dist: new-package; platform_release >= "23"\n'))
        for asset in [wheel(python='>=3.14'), wheel(tag='cp313-macosx_arm64'),
                      wheel('Requires-Dist: Requests>=9\n'), wheel('Requires-Dist: new-package\n'),
                      wheel('Requires-Dist: Requests[security]\n'),
                      wheel('Requires-Dist: Requests @ https://example.test/requests.whl\n')]:
            with self.assertRaises(ValueError):
                check(asset)

    def test_deno_python_requirements_and_ejs_version(self):
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, 'w') as archive:
            archive.writestr('yt_dlp_ejs/_version.py', "__version__ = version = '0.9.0'")
            archive.writestr('yt_dlp/utils/_jsruntime.py', 'class DenoJsRuntime:\n MIN_SUPPORTED_VERSION = (2, 3, 0)')
            archive.writestr('yt_dlp/__init__.py', 'if sys.version_info < (3, 11):\n raise ImportError()')
        asset = updates.Asset('https://github.com/yt-dlp', buffer.getvalue())
        self.assertEqual(updates.inspect_yt(asset, '3.13.18', '2.9.8'), '0.9.0')
        for python, deno in [('3.10.0', '2.9.8'), ('3.13.18', '2.2.9')]:
            with self.assertRaises(ValueError):
                updates.inspect_yt(asset, python, deno)


class Generation(unittest.TestCase):
    def test_current_manifest_nested_records_and_baseline_wheel_match(self):
        item = candidate()
        updates.validate_manifest_records(item.files, item.versions, assets())
        corrupt = {'sha256': '0' * 64, 'version_contains': 'wrong', 'name': 'wrong',
                   'archive_path': 'wrong', 'probe': '--wrong'}
        for path in (updates.WINDOWS, updates.MAC):
            for name in item.versions:
                for field, value in corrupt.items():
                    with self.subTest(path=path, name=name, field=field):
                        before = dict(item.files)
                        manifest = json.loads(before[path])
                        updates.component(manifest, name)['files'][0][field] = value
                        before[path] = json.dumps(manifest).encode()
                        with self.assertRaises(ValueError):
                            updates.validate_manifest_records(before, item.versions, assets())
        before = dict(item.files)
        gallery_url, size, digest = updates.wheel_pins(before[updates.GALLERY].decode())['gallery.whl']
        line = f'Wheel {{ name: "gallery.whl", url: "{gallery_url}", bytes: {size}, sha256: "{digest}" }}'
        before[updates.GALLERY] = before[updates.GALLERY].replace(line.encode(), line.replace(f'bytes: {size}', f'bytes: {size+1}').encode())
        with self.assertRaises(ValueError):
            updates.validate_manifest_records(before, item.versions, assets())
        before[updates.GALLERY] = item.files[updates.GALLERY] + (line + '\n').encode()
        with self.assertRaises(ValueError):
            updates.validate_manifest_records(before, item.versions, assets())

    def test_identical_publication_is_noop_and_different_payload_is_untouched(self):
        item = candidate()
        result = updates.result_for('candidate', item.versions, item)
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary) / 'candidate'
            updates.publish(directory, item, result)
            original = {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in directory.iterdir()}
            updates.publish(directory, item, result)
            self.assertEqual(original, {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in directory.iterdir()})
            other = updates.Candidate(item.versions, item.before, {**item.files, updates.NOTICES: b'different'}, ())
            with self.assertRaises(ValueError):
                updates.publish(directory, other, result)
            self.assertEqual(original, {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in directory.iterdir()})

    def test_update_changes_only_owned_recommendations(self):
        item = candidate()
        self.assertEqual(set(item.files), set(updates.ALLOWED))
        for path in (updates.WINDOWS, updates.MAC):
            before, after = json.loads(item.before[path]), json.loads(item.files[path])
            for component in before['components']:
                updated = updates.component(after, component['name'])
                if component['name'] not in item.versions:
                    self.assertEqual(component, updated)
                elif component['name'] == 'gallery-dl' and path == updates.MAC:
                    self.assertEqual(component['files'][0]['sha256'], updated['files'][0]['sha256'])
        before_lines = item.before[updates.GALLERY].decode().splitlines()
        after_lines = item.files[updates.GALLERY].decode().splitlines()
        self.assertEqual([line for line in before_lines if 'Wheel { name: "gallery.whl"' not in line],
                         [line for line in after_lines if 'Wheel { name: "gallery.whl"' not in line])
        def historical_lines(data):
            return [line for line in data.splitlines(keepends=True)
                    if not line.startswith((b'| yt-dlp |', b'- gallery-dl '))]
        self.assertEqual(historical_lines(item.before[updates.NOTICES]), historical_lines(item.files[updates.NOTICES]))
        self.assertIn(b'EJS 0.9.0', item.files[updates.NOTICES])
        inputs = json.loads(item.files[updates.LICENSE_INPUTS])
        for material in inputs['materials']:
            if material['source'] in (updates.MAC_NOTICES, updates.LICENSES):
                self.assertEqual(material['sha256'], hashlib.sha256(item.files[material['source']]).hexdigest().upper())

    def test_repeat_generation_converges(self):
        first = candidate()
        repeated = updates.generate(first.files, first.versions, assets(), '0.9.0', license_body(first.files))
        self.assertEqual(first.files, repeated.files)
        self.assertEqual(first.digest, candidate().digest)
        self.assertEqual(updates.result_for('candidate', first.versions, first).notification_key,
                         updates.result_for('candidate', first.versions, candidate()).notification_key)

    def test_changed_license_or_downgrade_stops_generation(self):
        before = snapshot()
        for versions, text in [({'yt-dlp': '2020.01.01', 'gallery-dl': '1.0.0'}, license_body(before)),
                               ({'yt-dlp': '2099.12.31', 'gallery-dl': '9.0.1'}, b'changed license')]:
            with self.assertRaises(ValueError):
                updates.generate(before, versions, assets(), '0.9.0', text)
        self.assertEqual(before, snapshot())

    def test_publish_roundtrip_and_tamper_rejection(self):
        item = candidate()
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary) / 'candidate'
            updates.publish(directory, item, updates.result_for('candidate', item.versions, item))
            restored, _ = updates.load_candidate(directory)
            self.assertEqual(restored.files, item.files)
            raw = json.loads((directory / 'candidate.json').read_bytes())
            raw['files']['src/main.rs'] = 'injected'
            (directory / 'candidate.json').write_text(json.dumps(raw))
            with self.assertRaises(ValueError):
                updates.load_candidate(directory)


class Orchestration(unittest.TestCase):
    def test_discovered_targets_survive_trust_download_and_compatibility_failures(self):
        before = snapshot()
        windows, mac = (json.loads(before[p]) for p in (updates.WINDOWS, updates.MAC))
        versions = {name: updates.component(windows, name)['version'] for name in ('yt-dlp', 'gallery-dl')}
        verified = {f'{name}-{target}': updates.Asset(updates.component(manifest, name)['url'], b'fixture')
                    for name in versions for target, manifest in [('windows', windows), ('macos', mac)]}
        releases = {}
        for name in versions:
            filenames = [name + '.exe'] + (['yt-dlp'] if name == 'yt-dlp' else [])
            records = [{'name': filename, 'browser_download_url': verified[f'{name}-{target}'].url, 'size': 7}
                       for filename, target in zip(filenames, ['windows', 'macos'])]
            releases[name] = {'tag_name': ('v' if name == 'gallery-dl' else '') + versions[name],
                              'draft': False, 'prerelease': False, 'assets': records}
        gallery = verified['gallery-dl-macos']

        def metadata(url):
            if 'pypi.org' in url:
                return {'urls': [{'filename': f'gallery_dl-{versions["gallery-dl"]}-py3-none-any.whl',
                                  'packagetype': 'bdist_wheel', 'yanked': False, 'url': gallery.url,
                                  'size': 7, 'digests': {'sha256': gallery.sha256.lower()}}]}
            return releases['gallery-dl' if 'codeberg' in url else 'yt-dlp']

        for phase, expected in [('download', 'E_DOWNLOAD'), ('signature', 'E_SIGNATURE'),
                                ('compatibility', 'E_COMPATIBILITY')]:
            results = []
            for _ in range(2):
                with tempfile.TemporaryDirectory() as temporary:
                    error = OSError(str(Path(temporary) / 'random-probe-file'))
                    with patch.object(updates, 'metadata', side_effect=metadata), \
                            patch.object(updates, 'fetch', side_effect=error if phase == 'download' else None, return_value=b'proof'), \
                            patch.object(updates, 'verify_signature', side_effect=error if phase == 'signature' else None), \
                            patch.object(updates, 'signed_asset', side_effect=lambda url, *args: next(a for a in verified.values() if a.url == url)), \
                            patch.object(updates, 'inspect_wheel', side_effect=error), \
                            patch.object(updates, 'emit') as emit:
                        self.assertEqual(updates.main(['check', '--validate-current', '--platform', 'windows']), 1)
                        result = emit.call_args.args[0]
                        self.assertEqual(result.versions, versions)
                        self.assertEqual(result.reason, expected + ': OSError')
                        self.assertNotIn(temporary, result.reason)
                        results.append(result)
            self.assertEqual(results[0].notification_key, results[1].notification_key)
        with patch.object(updates, 'metadata', side_effect=[releases['yt-dlp'], {'draft': True}]), \
                patch.object(updates, 'emit') as emit:
            self.assertEqual(updates.main(['check', '--validate-current', '--platform', 'windows']), 1)
            self.assertEqual(emit.call_args.args[0].versions, {'yt-dlp': versions['yt-dlp']})

    def test_both_native_probe_paths_ignore_personal_configuration(self):
        item, verified = candidate(), assets()
        calls = []

        def execute(command, cwd=None):
            calls.append(command)
            if command[-3:] == ['-I', '-B', '--version']:
                return 'Python 3.13.18'
            self.assertIn('--ignore-config', command)
            return item.versions['gallery-dl' if Path(command[0]).name.startswith('gallery') else 'yt-dlp']

        with patch.object(updates.sys, 'platform', 'win32'), patch.object(updates, 'run', side_effect=execute):
            updates.probe(item, verified, 'windows')
        before, files = dict(item.before), dict(item.files)
        python_data = b'fake isolated Python'
        archive_bytes = io.BytesIO()
        with tarfile.open(fileobj=archive_bytes, mode='w:gz') as archive:
            member = tarfile.TarInfo('python/bin/python3.13')
            member.size, member.mode = len(python_data), 0o755
            archive.addfile(member, io.BytesIO(python_data))
        archive_data = archive_bytes.getvalue()
        manifest = json.loads(before[updates.MAC])
        python = updates.component(manifest, 'python')
        python.update(url='https://github.com/python-fixture', bytes=len(archive_data),
                      sha256=hashlib.sha256(archive_data).hexdigest().upper())
        python['files'][0]['sha256'] = hashlib.sha256(python_data).hexdigest().upper()
        before[updates.MAC] = json.dumps(manifest).encode()
        downloads = {python['url']: archive_data}
        source = files[updates.GALLERY].decode()
        for name, (url, size, digest) in updates.wheel_pins(source).items():
            if name != 'gallery.whl':
                data = b'dependency fixture'
                downloads[url] = data
                source = source.replace(f'bytes: {size}, sha256: "{digest}"',
                                        f'bytes: {len(data)}, sha256: "{hashlib.sha256(data).hexdigest().upper()}"')
        files[updates.GALLERY] = source.encode()
        mac_candidate = updates.Candidate(item.versions, before, files, ())
        with patch.object(updates.sys, 'platform', 'darwin'), patch.object(updates.platform, 'machine', return_value='arm64'), \
                patch.object(updates, 'fetch', side_effect=lambda url, **kwargs: downloads[url]), \
                patch.object(updates, 'run', side_effect=execute):
            updates.probe(mac_candidate, verified, 'macos')
        native = [command for command in calls if '--ignore-config' in command]
        self.assertEqual(len(native), 4)
        self.assertTrue(all(command[-2:] == ['--ignore-config', '--version'] for command in native))

    def test_fixed_branch_converges_with_real_local_git(self):
        item = candidate()
        actual_run = updates.run
        prs = []

        def execute(command, cwd=None):
            if command[:2] == ['gh', 'api']:
                return json.dumps({'default_branch': 'main'})
            if command[:3] == ['gh', 'pr', 'list']:
                return json.dumps(prs)
            if command[:3] == ['gh', 'pr', 'create']:
                prs.append({'number': 1, 'url': 'https://github.com/Wutpeach/Ameow/pull/1',
                            'headRepositoryOwner': {'login': 'Wutpeach'},
                            'body': Path(command[command.index('--body-file') + 1]).read_text()})
                return prs[0]['url']
            if command[:3] == ['gh', 'pr', 'edit']:
                self.assertEqual(command[3], '1')
                prs[0]['body'] = Path(command[command.index('--body-file') + 1]).read_text()
                return prs[0]['url']
            if command[0] != 'git':
                raise AssertionError('Unmocked external command in local Git fixture')
            return actual_run(command, cwd)

        with tempfile.TemporaryDirectory() as temporary:
            base = Path(temporary)
            remote, root, directory = base / 'remote', base / 'checkout', base / 'candidate'
            actual_run(['git', 'init', '--bare', str(remote)])
            actual_run(['git', 'init', '-b', 'main', str(root)])
            actual_run(['git', 'config', 'core.autocrlf', 'false'], root)
            actual_run(['git', 'config', 'user.name', 'test'], root)
            actual_run(['git', 'config', 'user.email', 'test@example.invalid'], root)
            for path, data in item.before.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes(data)
            actual_run(['git', 'add', '.'], root)
            actual_run(['git', 'commit', '-m', 'base'], root)
            actual_run(['git', 'remote', 'add', 'origin', str(remote)], root)
            actual_run(['git', 'push', 'origin', 'main'], root)
            updates.publish(directory, item, updates.result_for('candidate', item.versions, item))
            actual_run(['git', 'apply', '--check', str(directory / 'candidate.patch')], root)
            with patch.object(updates, 'run', side_effect=execute), \
                    patch.dict(os.environ, {'GITHUB_REPOSITORY': 'Wutpeach/Ameow'}):
                first = updates.open_pr(directory, root)
                head = actual_run(['git', 'rev-parse', 'HEAD'], root)
                actual_run(['git', 'checkout', 'main'], root)
                repeated = updates.open_pr(directory, root)
                self.assertEqual(actual_run(['git', 'rev-parse', 'HEAD'], root), head)
                self.assertEqual(first.pr_url, repeated.pr_url)
                self.assertEqual(len(prs), 1)
                actual_run(['git', 'checkout', 'main'], root)
                (root / 'unrelated.txt').write_text('new main content')
                actual_run(['git', 'add', 'unrelated.txt'], root)
                actual_run(['git', 'commit', '-m', 'main advances'], root)
                actual_run(['git', 'push', 'origin', 'main'], root)
                self.assertEqual(updates.open_pr(directory, root).status, 'pr_opened')
                changed = set(actual_run(['git', 'diff', '--name-only', 'origin/main...HEAD'], root).splitlines())
                self.assertTrue(changed)
                self.assertLessEqual(changed, set(updates.ALLOWED))
                self.assertEqual((root / 'unrelated.txt').read_text(), 'new main content')
                actual_run(['git', 'checkout', 'main'], root)
                newer = updates.generate(item.before, {'yt-dlp': '2100.01.01', 'gallery-dl': '9.0.2'},
                                         assets(), '0.9.1', license_body(item.before))
                newer_directory = base / 'newer-candidate'
                updates.publish(newer_directory, newer, updates.result_for('candidate', newer.versions, newer))
                refreshed = updates.open_pr(newer_directory, root)
                self.assertEqual(refreshed.pr_url, first.pr_url)
                self.assertEqual(len(prs), 1)
                self.assertIn('2100.01.01', prs[0]['body'])
                self.assertIn('9.0.2', prs[0]['body'])
                self.assertNotIn('2099.12.31', prs[0]['body'])
                self.assertEqual(json.loads((root / updates.WINDOWS).read_bytes())['components'][0]['version'], '2100.01.01')

    def test_no_change_skips_downloads_and_artifacts(self):
        windows = json.loads(snapshot()[updates.WINDOWS])
        releases = [{'tag_name': ('v' if name == 'gallery-dl' else '') + updates.component(windows, name)['version'],
                     'draft': False, 'prerelease': False, 'assets': []} for name in ('yt-dlp', 'gallery-dl')]
        with patch.object(updates, 'metadata', side_effect=releases), patch.object(updates, 'fetch') as fetch:
            versions, item, _ = updates.discover()
            self.assertIsNone(item)
            fetch.assert_not_called()
        with patch.object(updates, 'discover', return_value=(versions, None, {})), \
                patch.object(updates, 'publish') as publish, patch.object(updates, 'emit') as emit:
            self.assertEqual(updates.main(['finalize']), 0)
            self.assertEqual(emit.call_args.args[0].status, 'no_change')
            publish.assert_not_called()

    def test_failed_trust_download_or_probe_cannot_publish(self):
        original = snapshot()
        for error in ['signature verification failed', 'download truncated', 'malformed metadata']:
            with patch.object(updates, 'discover', side_effect=ValueError(error)), \
                    patch.object(updates, 'publish') as publish, patch.object(updates, 'emit') as emit:
                self.assertEqual(updates.main(['finalize']), 1)
                self.assertEqual(emit.call_args.args[0].status, 'failed')
                publish.assert_not_called()
        item = candidate()
        with patch.object(updates, 'discover', return_value=(item.versions, item, assets())), \
                patch.object(updates, 'probe', side_effect=ValueError('probe failed')), \
                patch.object(updates, 'publish') as publish, patch.object(updates, 'emit') as emit:
            self.assertEqual(updates.main(['check', '--platform', 'windows']), 1)
            self.assertEqual(emit.call_args.args[0].status, 'failed')
            publish.assert_not_called()
        self.assertEqual(original, snapshot())

    def test_independent_platform_receipts_must_match_exact_candidate(self):
        item = candidate()
        with patch.object(updates, 'discover', return_value=(item.versions, item, {})), \
                patch.object(updates, 'publish') as publish, patch.object(updates, 'emit'):
            self.assertEqual(updates.main(['finalize', '--windows-digest', item.digest, '--macos-digest', 'wrong']), 1)
            publish.assert_not_called()
            self.assertEqual(updates.main(['finalize', '--windows-digest', item.digest, '--macos-digest', item.digest]), 0)
            publish.assert_called_once()
        with patch.object(updates, 'discover', return_value=(item.versions, None, {})), \
                patch.object(updates, 'publish') as publish, patch.object(updates, 'emit'):
            self.assertEqual(updates.main(['finalize', '--windows-digest', item.digest]), 1)
            publish.assert_not_called()

    def test_wrong_native_surface_fails(self):
        with patch.object(sys, 'platform', 'darwin'), patch.object(updates.platform, 'machine', return_value='x86_64'):
            with self.assertRaises(ValueError):
                updates.probe(candidate(), assets(), 'macos')

    def test_pr_enabled_permission_denied_and_existing_pr_reuse(self):
        for exists, denied in [(False, None), (True, None), (False, 'push'), (False, 'policy')]:
            item = candidate()
            result = updates.result_for('candidate', item.versions, item)
            calls = []

            def execute(command, cwd=None):
                calls.append(command)
                if command[:2] == ['gh', 'api']:
                    return json.dumps({'default_branch': 'main'})
                if command[:3] == ['gh', 'pr', 'list']:
                    return json.dumps([{'number': 1, 'url': 'https://github.com/Wutpeach/Ameow/pull/1',
                                        'headRepositoryOwner': {'login': 'Wutpeach'}}] if exists else [])
                if command[:2] == ['git', 'rev-parse']:
                    return 'same-head'
                if command[:2] == ['git', 'ls-remote']:
                    return 'old-branch' if exists else ''
                if command[:3] == ['git', 'diff', '--cached']:
                    return '' if exists else updates.WINDOWS
                if command[:2] == ['git', 'push'] and denied == 'push':
                    raise subprocess.CalledProcessError(1, command, stderr='remote: write access denied (403)')
                if command[:3] == ['gh', 'pr', 'create']:
                    if denied == 'policy':
                        raise subprocess.CalledProcessError(1, command, stderr='GitHub Actions is not permitted to create or approve pull requests')
                    return 'https://github.com/Wutpeach/Ameow/pull/2'
                return ''

            with tempfile.TemporaryDirectory() as temporary, \
                    patch.object(updates, 'load_candidate', return_value=(item, result)), \
                    patch.object(updates, 'run', side_effect=execute), \
                    patch.dict(os.environ, {'GITHUB_REPOSITORY': 'Wutpeach/Ameow'}):
                root = Path(temporary)
                for path in updates.ALLOWED:
                    (root / path).parent.mkdir(parents=True, exist_ok=True)
                directory = root / 'evidence'
                directory.mkdir()
                returned = updates.open_pr(directory, root)
                self.assertEqual(returned.status, 'candidate' if denied else 'pr_opened')
                if denied:
                    self.assertIsNone(returned.pr_url)
                    self.assertIn('permission unavailable', returned.reason)
                else:
                    self.assertTrue(returned.pr_url.startswith('https://github.com/Wutpeach/Ameow/pull/'))
                self.assertEqual(any(c[:3] == ['gh', 'pr', 'create'] for c in calls), not exists and denied != 'push')
                self.assertEqual(any(c[:3] == ['gh', 'pr', 'edit'] for c in calls), exists)
                self.assertFalse(any('--force' in c or '--force-with-lease' in c for c in calls))
                for call in calls:
                    if call[:2] == ['git', 'push']:
                        self.assertEqual(call[-1], f'HEAD:refs/heads/{updates.BRANCH}')

    def test_machine_outputs_summary_and_notification_identity(self):
        item = candidate()
        ready = updates.result_for('candidate', item.versions, item)
        opened = updates.result_for('pr_opened', item.versions, item)
        opened.pr_url = 'https://github.com/Wutpeach/Ameow/pull/1'
        retained = updates.result_for('candidate', item.versions, item,
                                      reason='PR write permission unavailable; validated candidate retained')
        failed = updates.result_for('failed', item.versions, reason='E_PROBE: CalledProcessError')
        self.assertEqual(ready.notification_key, opened.notification_key)
        self.assertEqual(ready.notification_key, retained.notification_key)
        self.assertNotEqual(ready.notification_key, failed.notification_key)
        self.assertNotEqual(failed.notification_key, updates.result_for('failed', item.versions, reason='E_SIGNATURE: ValueError').notification_key)
        for result in [ready, opened, retained, failed, updates.result_for('no_change', item.versions)]:
            with tempfile.TemporaryDirectory() as temporary, \
                    patch.dict(os.environ, {'GITHUB_OUTPUT': str(Path(temporary) / 'output'),
                                            'GITHUB_STEP_SUMMARY': str(Path(temporary) / 'summary')}), \
                    patch('builtins.print'):
                updates.emit(result, item)
                output = dict(line.split('=', 1) for line in (Path(temporary) / 'output').read_text().splitlines())
                self.assertEqual(output['status'], result.status)
                self.assertEqual(output['notification_key'], result.notification_key)
                self.assertEqual(json.loads(output['versions']), result.versions)
                self.assertEqual(output['pr_url'], result.pr_url or '')
                self.assertEqual(json.loads(output['result_json'])['reason'], result.reason)
                summary = Path(temporary) / 'summary'
                self.assertEqual(summary.exists(), result.status != 'no_change')
                if summary.exists():
                    self.assertIn(result.status, summary.read_text())
                    if result.pr_url:
                        self.assertIn('Pull request: ' + result.pr_url, summary.read_text())
                    if result.reason:
                        self.assertIn(result.reason, summary.read_text())

    def test_no_change_has_no_step_summary(self):
        with tempfile.TemporaryDirectory() as temporary, patch.dict(os.environ, {'GITHUB_STEP_SUMMARY': str(Path(temporary) / 'summary')}):
            with patch('builtins.print'):
                updates.emit(updates.result_for('no_change', {}))
            self.assertFalse((Path(temporary) / 'summary').exists())

    def test_workflows_keep_writer_isolated_and_validate_before_artifact(self):
        import yaml
        source = (updates.ROOT / '.github/workflows/downloader-updates.yml').read_text()
        daily = yaml.safe_load(source)
        triggers = yaml.load(source, Loader=yaml.BaseLoader)['on']
        self.assertEqual(triggers['schedule'][0]['cron'], '23 0 * * *')
        self.assertIn('workflow_dispatch', triggers)
        self.assertNotIn('pull_request_target', triggers)
        self.assertEqual(daily['permissions'], {'contents': 'read'})
        jobs = daily['jobs']
        self.assertEqual(jobs['pull-request']['permissions'], {'contents': 'write', 'pull-requests': 'write'})
        self.assertEqual(set(jobs['pull-request']['outputs']), {'status', 'notification_key', 'versions', 'pr_url', 'result_json'})
        writer = next(step for step in jobs['pull-request']['steps'] if step.get('id') == 'writer')
        self.assertEqual(writer['run'], 'python -B scripts/downloader_updates.py open-pr')
        self.assertIn("github.ref == 'refs/heads/main'", jobs['pull-request']['if'])
        self.assertEqual(jobs['candidate']['needs'], ['windows', 'macos'])
        for job in jobs.values():
            self.assertEqual(job['steps'][0]['run'], 'git config --global core.autocrlf false')
        steps = jobs['candidate']['steps']
        upload = next(step for step in steps if step.get('uses', '').startswith('actions/upload-artifact'))
        self.assertEqual(upload['if'], "steps.finalize.outputs.status == 'candidate'")
        self.assertNotIn('pull_request_target', daily)
        pr = yaml.safe_load((updates.ROOT / '.github/workflows/pr-checks.yml').read_text())
        native = pr['jobs']['downloader-native']
        self.assertEqual({p['platform'] for p in native['strategy']['matrix']['include']}, {'windows', 'macos'})


if __name__ == '__main__':
    unittest.main()
