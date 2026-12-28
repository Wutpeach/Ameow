import copy
import hashlib
import io
import importlib.util
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
from types import ModuleType, SimpleNamespace
import unittest
from unittest.mock import patch, Mock
from contextlib import redirect_stderr
from urllib.error import HTTPError
import zipfile

import downloader_updates as u


class AriaBridge(unittest.TestCase):
    def bridge(self, version, target):
        base = type('Aria2cFD', (), dict(
            _call_process=lambda *args: None, _hook_progress=lambda *args: None))
        external = SimpleNamespace(Aria2cFD=base, _BY_NAME={'aria2c': base})
        modules = {}
        for name, attributes in {
            'yt_dlp': {}, 'yt_dlp.postprocessor': {}, 'yt_dlp.downloader': {'external': external},
            'yt_dlp.postprocessor.common': {'PostProcessor': object},
            'yt_dlp.version': {'__version__': version}, 'yt_dlp.utils': {'Popen': object},
        }.items():
            module = ModuleType(name)
            module.__dict__.update(attributes)
            modules[name] = module
        spec = importlib.util.spec_from_file_location('ameow_aria_bridge',
            u.ROOT / 'src/download/adapters/yt_dlp/aria2.py')
        module = importlib.util.module_from_spec(spec)
        with patch.dict(sys.modules, modules), patch.object(sys, 'platform', target):
            spec.loader.exec_module(module)
            processor = module.AmeowAria2PP()
            configured = {'http': 'aria2c'}
            processor._downloader = SimpleNamespace(params={'external_downloader': configured})
            processor.run({'protocol': 'https'})
        return configured['http'], external._BY_NAME['aria2c'], base, module

    def test_reviewed_windows_versions_and_unknown_fallback(self):
        for version in ('2026.11.23', '2026.12.12'):
            configured, actual, original, _ = self.bridge(version, 'win32')
            self.assertEqual(configured, 'aria2c')
            self.assertTrue(issubclass(actual, original))
            self.assertIsNot(actual, original)
        configured, actual, original, _ = self.bridge('2099.12.31', 'win32')
        self.assertEqual(configured, 'native')
        self.assertIs(actual, original)

    def test_reviewed_macos_versions_and_unknown_fallback(self):
        for version in ('2026.11.23', '2026.12.12'):
            configured, actual, original, _ = self.bridge(version, 'darwin')
            self.assertEqual(configured, 'aria2c')
            self.assertTrue(issubclass(actual, original))
            self.assertIsNot(actual, original)
        for version in ('2099.12.31', '2026.10.26'):
            configured, actual, original, _ = self.bridge(version, 'darwin')
            self.assertEqual(configured, 'native')
            self.assertIs(actual, original)
        self.assertEqual(self.bridge('2026.12.12', 'linux')[0], 'native')

    def test_private_interface_and_ineligible_inputs_still_keep_native(self):
        for target in ('win32', 'darwin'):
            _, _, _, module = self.bridge('2026.12.12', target)
            processor = module.AmeowAria2PP()
            configured = {'http': 'aria2c'}
            processor._downloader = SimpleNamespace(params={'external_downloader': configured})
            with patch.object(sys, 'platform', target), patch.object(module.external, 'Aria2cFD', object):
                processor.run({'protocol': 'https'})
            self.assertEqual(configured['http'], 'native')
        cases = [({'section_start': 0}, {}), ({'section_end': 1}, {}), ({'is_live': True}, {}),
                 ({'fragments': []}, {}), ({'request_data': ''}, {}), ({'impersonate': True}, {}),
                 ({'http_headers': {'Range': 'bytes=0-'}}, {}),
                 ({'downloader_options': {'http_chunk_size': 1024}}, {}),
                 ({}, {'http_chunk_size': 1024}), ({}, {'proxy': 'https://proxy.invalid'})]
        for info, params in cases:
            _, _, _, module = self.bridge('2026.12.12', 'darwin')
            processor = module.AmeowAria2PP()
            configured = {'http': 'aria2c'}
            processor._downloader = SimpleNamespace(params={'external_downloader': configured, **params})
            with patch.object(sys, 'platform', 'darwin'):
                processor.run({'protocol': 'https', **info})
            self.assertEqual(configured['http'], 'native', (info, params))


def snapshot():
    return {name: (u.ROOT / name).read_bytes() for name in u.ALLOWED}


def archive(extra=(), remove=(), version='2099.12.31'):
    output = io.BytesIO()
    with zipfile.ZipFile(output, 'w') as z:
        for name, data in [('yt-dlp.exe', b'launcher'), ('_internal/python314.dll', b'python'),
                           ('_internal/THIRD_PARTY_LICENSES.txt', b'notices'), *extra]:
            if name not in remove:
                z.writestr(name, data)
    data = output.getvalue()
    for name, _ in extra:
        if chr(92) in name:
            data = data.replace(name.replace(chr(92), '/').encode(), name.encode())
    return u.Asset('https://github.com/yt-dlp/yt-dlp/releases/download/' + version + '/yt-dlp_win.zip', data)


def assets(version='2099.12.31'):
    output = io.BytesIO()
    with zipfile.ZipFile(output, 'w') as z:
        z.writestr('yt_dlp_ejs/_version.py', "__version__ = version = '0.9.0'")
        z.writestr('yt_dlp/utils/_jsruntime.py', 'class DenoJsRuntime:' + chr(10) + ' MIN_SUPPORTED_VERSION = (2, 3, 0)')
        z.writestr('yt_dlp/__init__.py', 'if sys.version_info < (3, 10):' + chr(10) + ' raise ImportError()')
    return {'yt-dlp-windows': archive(version=version), 'yt-dlp-macos': u.Asset(
        'https://github.com/yt-dlp/yt-dlp/releases/download/' + version + '/yt-dlp', output.getvalue())}


def candidate():
    return u.generate(snapshot(), {'yt-dlp': '2099.12.31'}, assets(), '0.9.0')


def http_response(url, data=b'good'):
    response = Mock(url=url, headers={'Content-Length': str(len(data))})
    response.read.return_value = data
    response.__enter__ = Mock(return_value=response)
    response.__exit__ = Mock(return_value=False)
    return response


class Archive(unittest.TestCase):
    def test_ambiguous_raw_zip_headers_and_trailers_rejected(self):
        item = archive()
        variants = [b'prefix' + item.data, item.data + b'comment']
        damaged = bytearray(item.data)
        damaged[30] = ord('x')
        variants.append(bytes(damaged))
        output = io.BytesIO()
        with zipfile.ZipFile(output, 'w') as z:
            z.writestr('_internal/', b'unexpected directory payload')
        variants.append(output.getvalue())
        for raw in variants:
            with self.assertRaises((ValueError, zipfile.BadZipFile)):
                u.windows_files(u.Asset(item.url, raw), '2099.12.31')

    def test_complete_members_and_entry_are_distinct_from_archive(self):
        item = archive()
        files = u.windows_files(item, '2099.12.31')
        self.assertEqual(len(files), 3)
        self.assertEqual(files[0]['name'], 'yt-dlp.exe')
        self.assertNotEqual(files[0]['sha256'], item.sha256)
        self.assertEqual(sum(bool(f['probe']) for f in files), 1)
        self.assertTrue(all(f['archive_path'] == f['name'] for f in files))

    def test_traversal_alias_and_unknown_root_members_rejected(self):
        names = ['../outside', '/absolute', 'yt-dlp.exe:stream', '_internal/../bad',
                 '_internal/CON.dll', '_internal/foo.', '_internal/a /file', '_internal/a:stream',
                 '_internal/a' + chr(92) + 'b', 'extra.dll', '_internal//bad', '_internal/é.dll',
                 '_internal/PYTHON314.DLL', '_internal/empty/', '_internal/THIRD_PARTY_LICENSES.txt']
        for name in names:
            with self.subTest(name=name), self.assertRaises(ValueError):
                u.windows_files(archive([(name, b'bad')]), '2099.12.31')

    def test_links_and_missing_licenses_rejected(self):
        output = io.BytesIO()
        with zipfile.ZipFile(output, 'w') as z:
            item = zipfile.ZipInfo('_internal/link')
            item.create_system = 3
            item.external_attr = (stat.S_IFLNK | 0o777) << 16
            z.writestr(item, 'outside')
        with self.assertRaises(ValueError):
            u.windows_files(u.Asset('https://github.com/archive', output.getvalue()), '2099.12.31')
        for name in ['yt-dlp.exe', '_internal/THIRD_PARTY_LICENSES.txt']:
            with self.assertRaises(ValueError):
                u.windows_files(archive(remove=[name]), '2099.12.31')

    def test_file_directory_conflict_rejected(self):
        with self.assertRaises(ValueError):
            u.windows_files(archive([('_internal/part', b'file'), ('_internal/part/child', b'child')]), '2099.12.31')
        for entries in [
            [('_internal/Lib/a.pyd', b'a'), ('_internal/lib/b.pyd', b'b')],
            [('_internal/Part', b'file'), ('_internal/part/child', b'child')],
        ]:
            with self.assertRaises(ValueError):
                u.windows_files(archive(entries), '2099.12.31')


class Generation(unittest.TestCase):
    def test_preserves_other_components_and_mac_layout(self):
        item = candidate()
        self.assertEqual(set(item.files), set(u.ALLOWED))
        for name in (u.WINDOWS, u.MAC):
            before, after = json.loads(item.before[name]), json.loads(item.files[name])
            self.assertEqual([c for c in before['components'] if c['name'] != 'yt-dlp'],
                             [c for c in after['components'] if c['name'] != 'yt-dlp'])
            self.assertNotIn('gallery-dl', [c['name'] for c in after['components']])
        windows = u.component(json.loads(item.files[u.WINDOWS]), 'yt-dlp')
        self.assertTrue(windows['url'].endswith('/yt-dlp_win.zip'))
        self.assertEqual(windows['files'], u.windows_files(assets()['yt-dlp-windows'], '2099.12.31'))
        mac = u.component(json.loads(item.files[u.MAC]), 'yt-dlp')
        self.assertEqual(mac['files'][0]['archive_path'], None)
        self.assertEqual(mac['files'][0]['name'], 'yt-dlp')
        for material in json.loads(item.files[u.LICENSE_INPUTS])['materials']:
            if material['source'] == u.MAC_NOTICES:
                self.assertEqual(material['sha256'], hashlib.sha256(item.files[u.MAC_NOTICES]).hexdigest().upper())

    def test_generate_repeats_without_metadata_drift(self):
        first = candidate()
        second = u.generate(first.files, first.versions, assets(), '0.9.0')
        self.assertEqual(first.files, second.files)
        self.assertEqual(first.digest, candidate().digest)

    def test_nested_member_hash_and_missing_member_fail_current_validation(self):
        item = candidate()
        u.validate_manifest_records(item.files, item.versions, assets())
        for mutate in [lambda c: c['files'][1].update(sha256='0' * 64), lambda c: c['files'].pop(),
                       lambda c: c['files'][0].update(probe=''), lambda c: c.update(sha256='0' * 64)]:
            files = dict(item.files)
            manifest = json.loads(files[u.WINDOWS])
            mutate(u.component(manifest, 'yt-dlp'))
            files[u.WINDOWS] = json.dumps(manifest).encode()
            with self.assertRaises(ValueError):
                u.validate_manifest_records(files, item.versions, assets())

    def test_no_change_does_not_download_or_publish(self):
        value = u.component(json.loads(snapshot()[u.WINDOWS]), 'yt-dlp')['version']
        raw = dict(tag_name=value, draft=False, prerelease=False, assets=[])
        with patch.object(u, 'metadata', return_value=raw), patch.object(u, 'fetch') as fetch:
            versions, item, _ = u.discover()
            self.assertEqual(versions, {'yt-dlp': value})
            self.assertIsNone(item)
            fetch.assert_not_called()

    def test_same_version_legacy_layout_requires_update(self):
        before = snapshot()
        value = u.component(json.loads(before[u.WINDOWS]), 'yt-dlp')['version']
        raw = dict(tag_name=value, draft=False, prerelease=False, assets=[])
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for name, data in before.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            bridge = root / 'src/download/adapters/yt_dlp/aria2.py'
            bridge.parent.mkdir(parents=True, exist_ok=True)
            bridge.write_bytes((u.ROOT / 'src/download/adapters/yt_dlp/aria2.py').read_bytes())
            win = json.loads(before[u.WINDOWS])
            u.component(win, 'yt-dlp')['url'] = 'https://github.com/yt-dlp/yt-dlp/releases/download/' + value + '/yt-dlp.exe'
            (root / u.WINDOWS).write_text(json.dumps(win))
            with patch.object(u, 'metadata', return_value=raw), patch.object(u, 'fetch', side_effect=ValueError('network')):
                with self.assertRaises(u.UpdateFailure) as caught:
                    u.discover(root=root)
            self.assertEqual(caught.exception.versions, {'yt-dlp': value})
            self.assertEqual(caught.exception.code, 'E_DOWNLOAD')

    def test_publish_repeat_and_tamper(self):
        item = candidate()
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary) / 'candidate'
            result = u.result_for('candidate', item.versions, item)
            u.publish(directory, item, result)
            stamps = {p.name: p.stat().st_mtime_ns for p in directory.iterdir()}
            u.publish(directory, item, result)
            self.assertEqual(stamps, {p.name: p.stat().st_mtime_ns for p in directory.iterdir()})
            restored, _ = u.load_candidate(directory)
            self.assertEqual(restored.files, item.files)
            (directory / 'candidate.patch').write_text('bad')
            with self.assertRaises(ValueError):
                u.load_candidate(directory)

    def test_entry_only_is_probed(self):
        item = candidate()
        with patch.object(u.sys, 'platform', 'win32'), patch.object(u, 'run', return_value='2099.12.31') as run:
            u.probe(item, assets(), 'windows')
            run.assert_called_once()
            self.assertEqual(run.call_args.args[0][-2:], ['--ignore-config', '--version'])

    def test_failed_native_probe_or_mismatching_receipt_never_publishes(self):
        item = candidate()
        with patch.object(u, 'discover', return_value=(item.versions, item, assets())), patch.object(u, 'publish') as publish, patch.object(u, 'emit') as emit:
            self.assertEqual(u.main(['finalize', '--windows-digest', item.digest, '--macos-digest', 'wrong']), 1)
            self.assertEqual(emit.call_args.args[0].status, 'failed')
            publish.assert_not_called()
            with patch.object(u, 'probe', side_effect=ValueError('failed')):
                self.assertEqual(u.main(['check', '--platform', 'windows']), 1)
            publish.assert_not_called()


class RecommendationCompatibility(unittest.TestCase):
    def test_recommendation_requires_reviewed_platform_bridges(self):
        for value in ('2026.11.23', '2026.12.12'):
            u.validate_aria2_version(value)
        with self.assertRaises(ValueError):
            u.validate_aria2_version('2099.12.31')
        value = '2099.12.31'
        with patch.object(u, 'metadata', return_value=dict(
                tag_name=value, draft=False, prerelease=False, assets=[])), patch.object(u, 'fetch') as fetch:
            with self.assertRaises(u.UpdateFailure) as caught:
                u.discover()
            self.assertEqual(caught.exception.code, 'E_COMPATIBILITY')
            fetch.assert_not_called()

    def test_missing_macos_approval_fails_update_and_unchanged_pin_without_downloads(self):
        before = snapshot()
        for target in ('2099.12.31', '2026.12.12'):
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                for name, data in before.items():
                    path = root / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(data)
                source = root / 'src/download/adapters/yt_dlp/aria2.py'
                source.parent.mkdir(parents=True, exist_ok=True)
                source.write_text('_WINDOWS_VERSIONS = (' + repr(target) + ',)\n'
                                  '_MACOS_VERSIONS = ("2026.11.23",)\n')
                with patch.object(u, 'metadata', return_value=dict(
                        tag_name=target, draft=False, prerelease=False, assets=[])), patch.object(u, 'fetch') as fetch:
                    with self.assertRaises(u.UpdateFailure) as caught:
                        u.discover(root=root)
                    self.assertEqual(caught.exception.code, 'E_COMPATIBILITY')
                    self.assertIn('macOS', str(caught.exception.__cause__))
                    fetch.assert_not_called()
                self.assertTrue(all((root / name).read_bytes() == data for name, data in before.items()))


class PullRequestMetadata(unittest.TestCase):
    def setUp(self):
        import yaml
        from contextlib import chdir
        jobs = yaml.load((u.ROOT / '.github/workflows/pr-checks.yml').read_bytes(), Loader=yaml.BaseLoader)['jobs']
        self.scope = jobs['scope']
        self.native = jobs['downloader-native']
        self.steps = {step['id']: step for step in self.scope['steps'] if 'id' in step}
        lines = self.steps['pinned']['run'].splitlines()
        self.assertEqual(lines[0], "/usr/bin/python3 -I -B <<'PY'")
        self.code = '\n'.join(lines[1:-1])
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(chdir(self.root))
        self.output = self.root / 'yt-release.json'
        self.enterContext(patch.dict(os.environ, RUNNER_TEMP=str(self.root), GITHUB_OUTPUT=str(self.root / 'output')))
        self.tag = u.component(json.loads(snapshot()[u.WINDOWS]), 'yt-dlp')['version']
        self.packages = assets(self.tag)
        self.url = u.API + 'tags/' + self.tag
        self.raw = dict(tag_name=self.tag, draft=False, prerelease=False, assets=[
            dict(name=name, browser_download_url=self.packages['yt-dlp-' + target].url,
                 size=len(self.packages['yt-dlp-' + target].data)) for target, name in u.PACKAGES])
        for name, data in u.generate(snapshot(), {'yt-dlp': self.tag}, self.packages, '0.9.0').files.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        bridge = Path('src/download/adapters/yt_dlp/aria2.py')
        bridge.parent.mkdir(parents=True)
        bridge.write_bytes((u.ROOT / bridge).read_bytes())
        self.opener = self.enterContext(patch('urllib.request.build_opener'))
        self.http = self.opener.return_value.open
        self.git = self.enterContext(patch.object(u.subprocess, 'check_output'))

    def execute(self, path=u.WINDOWS):
        def diff(command):
            self.assertNotIn(u.TOKEN, os.environ)
            self.assertEqual(command[0:2], ['/usr/bin/git', 'diff'])
            return path.encode() + b'\0'
        self.git.side_effect = diff
        self.http.return_value = http_response(self.url, json.dumps(self.raw).encode())
        with patch.dict(os.environ, {u.TOKEN: 'test-secret'}):
            exec(self.code, {})

    def test_trusted_step_precedes_pr_code_and_matches_native_scope(self):
        import ast
        import inspect
        import pr_checks
        self.assertEqual(list(self.steps), ['pinned', 'descriptor', 'paths'])
        self.assertEqual(self.steps['descriptor']['with']['retention-days'], '1')
        self.assertIn('steps.descriptor.outputs.artifact-id', self.scope['outputs']['metadata'])
        self.assertIn('needs.scope.outputs.metadata', str(self.native))
        self.assertIn('--validate-current --release-metadata', str(self.native))
        self.assertNotIn(u.TOKEN, str(self.native))
        def path_set(source):
            values, = [node for node in ast.walk(ast.parse(source)) if isinstance(node, ast.Set)]
            return ast.literal_eval(values)
        self.assertEqual(path_set(self.code), path_set(inspect.getsource(pr_checks.downloader_native)))
        with self.assertRaises(SystemExit) as skipped:
            self.execute('docs/notes.md')
        self.assertEqual(skipped.exception.code, 0)
        self.http.assert_not_called()
        self.assertFalse(self.output.exists())

    def test_single_authenticated_read_and_native_checks_without_any_api_fallback(self):
        public = json.dumps(self.raw, sort_keys=True).encode()
        self.raw.update(body='test-secret')
        self.raw['assets'][0]['label'] = 'test-secret'
        self.execute()
        self.http.assert_called_once()
        request = self.http.call_args.args[0]
        self.assertEqual(request.full_url, self.url)
        self.assertEqual(request.get_header('Authorization'), 'Bearer test-secret')
        self.assertEqual(self.output.read_bytes(), public)
        self.assertEqual((self.root / 'output').read_text(), 'needed=true\n')
        for destination in (self.url, 'https://github.com/elsewhere'):
            with self.assertRaises(ValueError):
                self.opener.call_args.args[0].redirect_request(request, None, 302, '', {}, destination)
        payload = {'SHA2-256SUMS.sig': b'sig', 'SHA2-256SUMS': b''}
        for target, name in u.PACKAGES:
            asset = self.packages['yt-dlp-' + target]
            payload[name] = asset.data
            payload['SHA2-256SUMS'] += f'{asset.sha256}  {name}\n'.encode()
        args = ['check', '--validate-current', '--release-metadata', str(self.output), '--platform', 'windows']
        discover = u.discover
        with (patch.object(u, 'discover', side_effect=lambda **kw: discover(root=self.root, **kw)),
              patch.object(u, 'metadata') as api, patch.object(u, 'emit') as emit,
              patch.object(u, 'fetch', side_effect=lambda url, *a, **kw: payload[url.split('/')[-1]]),
              patch.object(u, 'verify_signature') as signature, patch.object(u, 'probe') as probe,
              patch.object(u, 'validate_manifest_records', wraps=u.validate_manifest_records) as records):
            self.assertEqual(u.main(args), 0)
            signature.assert_called_once()
            records.assert_called_once()
            probe.assert_called_once()
            payload['yt-dlp'] = b'!' + payload['yt-dlp'][1:]
            self.assertEqual(u.main(args), 1)
            self.assertIn('E_ASSET', emit.call_args.args[0].reason)
            probe.assert_called_once()
            api.assert_not_called()

    def test_invalid_descriptor_or_mode_never_falls_back(self):
        with (patch.object(u, 'metadata') as api, patch.object(u, 'fetch') as fetch, patch.object(u, 'emit'),
              patch.object(u, 'open_pr') as writer):
            args = ['--release-metadata', str(self.output)]
            for mode in ['check', 'open-pr', 'stage', 'discover', 'finalize', 'verify']:
                self.assertEqual(u.main([mode, *args]), 1)
            for data in (None, b'[]', b'!' * 4097, json.dumps(dict(self.raw, draft=True)).encode()):
                if data is not None:
                    self.output.write_bytes(data)
                self.assertEqual(u.main(['check', '--validate-current', *args]), 1)
            writer.assert_not_called()
            api.assert_not_called()
            fetch.assert_not_called()

    def test_bad_pin_or_release_fails_closed(self):
        original = copy.deepcopy(self.raw)
        for change in [dict(tag_name='2020.01.01'), dict(draft=True), dict(prerelease=True), dict(assets=[]),
                       dict(assets=original['assets'] * 2),
                       *[dict(assets=[dict(original['assets'][0], **bad), original['assets'][1]])
                         for bad in (dict(size=True), dict(size=0), dict(size=2**30), dict(browser_download_url='bad'))]]:
            self.raw = dict(original, **change)
            with self.assertRaises(SystemExit) as error:
                self.execute()
            self.assertNotEqual(error.exception.code, 0)
            self.assertFalse(self.output.exists())
        self.http.reset_mock()
        for tag in ('2026.02.30', '2026.12.12?x', '2025.01.01'):
            for path in (u.WINDOWS, u.MAC):
                data = json.loads(snapshot()[path])
                if path == u.WINDOWS or tag != '2025.01.01':
                    u.component(data, 'yt-dlp')['version'] = tag
                Path(path).write_bytes(json.dumps(data).encode())
            with self.assertRaises(SystemExit):
                self.execute()
        self.http.assert_not_called()

    def test_http_denial_is_single_attempt_and_sanitized(self):
        for status, headers, limited in [(403, {}, False), (403, {'X-RateLimit-Remaining': '0'}, True),
                                         (429, {'Retry-After': 'test-secret'}, True)]:
            self.http.reset_mock()
            self.http.side_effect = HTTPError(self.url, status, 'test-secret', headers, io.BytesIO(b'test-secret'))
            with self.assertRaises(SystemExit) as error:
                self.execute()
            self.http.assert_called_once()
            self.assertEqual('rate-limited' in str(error.exception), limited)
            self.assertNotIn('secret', str(error.exception))
            self.assertFalse(self.output.exists())


class Staging(unittest.TestCase):
    def test_one_discovery_reverified_offline_with_distinct_native_receipts(self):
        packages = assets()
        raw = dict(tag_name='2099.12.31', prerelease=False, draft=False, assets=[], body='private-marker')
        downloads = {'SHA2-256SUMS.sig': b'signature', 'SHA2-256SUMS': b''}
        for target, name in u.PACKAGES:
            asset = packages['yt-dlp-' + target]
            raw['assets'].append(dict(name=name, size=len(asset.data), browser_download_url=asset.url))
            downloads[name] = asset.data
            downloads['SHA2-256SUMS'] += f'{asset.sha256}  {name}\n'.encode()
        with (tempfile.TemporaryDirectory() as temp, patch.object(u, 'metadata', return_value=raw) as api,
              patch.object(u, 'validate_aria2_version'), patch.object(u, 'verify_signature') as signature,
              patch.object(u, 'fetch', side_effect=lambda url, *a, **kw: downloads[url.split('/')[-1]]) as fetch,
              patch.object(u, 'python_archive') as python, patch.object(u, 'probe') as probe,
              patch.object(u, 'step_output') as output, patch.object(u, 'emit') as emit):
            directory = Path(temp) / 'inputs'
            final = Path(temp) / 'candidate'
            args = ['--inputs', str(directory), '--candidate-dir', str(final), '--python-path', str(Path(temp) / 'py')]
            self.assertEqual(u.main(['discover', *args]), 0)
            output.assert_called_once_with('changed', 'true')
            fetch.assert_not_called()
            self.assertNotIn(b'private-marker', (directory / 'release.json').read_bytes())
            self.assertEqual(u.main(['stage', *args]), 0)
            python.assert_called_once()
            self.assertTrue(python.call_args.kwargs['stage'])
            self.assertEqual(fetch.call_count, 4)
            api.assert_called_once_with(u.API + 'latest')
            api.side_effect = fetch.side_effect = AssertionError('No online rediscovery')
            identity = output.call_args.args[1]
            args += ['--identity', identity]
            before_probe = output.call_count
            probe.side_effect = RuntimeError('Controlled native probe failure')
            self.assertEqual(u.main(['verify', '--platform', 'windows', *args]), 1)
            self.assertEqual(output.call_count, before_probe)
            self.assertEqual(emit.call_args.args[0].status, 'failed')
            self.assertTrue(emit.call_args.args[0].reason.startswith('E_PROBE:'))
            self.assertFalse(final.exists())
            probe.side_effect = None
            emit.reset_mock()
            receipts = []
            for target in ['windows', 'macos']:
                self.assertEqual(u.main(['verify', '--platform', target, *args]), 0)
                self.assertEqual(probe.call_args.args[2], target)
                receipts.append(output.call_args.args[1])
            self.assertEqual(signature.call_count, 4)  # Stage, failed probe and both native consumers.
            self.assertNotEqual(*receipts)
            emit.assert_not_called()
            for win, mac in [('', receipts[1]), receipts[::-1], [receipts[0]] * 2]:
                self.assertEqual(u.main(['finalize', *args, '--windows-digest', win, '--macos-digest', mac]), 1)
                self.assertFalse(final.exists())
            finalize = ['finalize', *args, '--windows-digest', receipts[0], '--macos-digest', receipts[1]]
            for name in u.INPUTS:
                path = directory / name
                original = path.read_bytes()
                path.write_bytes(original + b' ')
                self.assertEqual(u.main(finalize), 1)
                self.assertFalse(final.exists())
                path.write_bytes(original)
            signature.reset_mock()
            with patch.object(u, 'generate', wraps=u.generate) as generate:
                self.assertEqual(u.main(finalize), 0)
                generate.assert_called_once()
                signature.assert_called_once()
            self.assertEqual({p.name for p in final.iterdir()},
                             {'candidate.patch', 'candidate.json', 'result.json', 'validation.md'})
            item, result = u.load_candidate(final)
            self.assertEqual(item.files, u.generate(snapshot(), item.versions, packages, '0.9.0').files)
            self.assertEqual(result.status, 'candidate')
            self.assertEqual(result.schema, 1)
            self.assertEqual(api.call_count, 1)
            self.assertEqual(fetch.call_count, 4)
            altered = dict(item.before)
            altered[u.ASSET_NOTICES] += b' '
            changed = u.Candidate(item.versions, altered, item.files, ())
            self.assertNotEqual(u.material_digest(directory, changed), identity)

    def test_python_crosses_only_the_verified_mac_boundary(self):
        item = candidate()
        pin = json.loads(item.before[u.MAC])
        u.component(pin, 'python').update(bytes=4, sha256=hashlib.sha256(b'good').hexdigest().upper())
        item.before[u.MAC] = json.dumps(pin).encode()
        with tempfile.TemporaryDirectory() as temp, patch.object(u, 'fetch', return_value=b'good') as fetch:
            path = Path(temp) / 'python.tar.gz'
            u.python_archive(item, path, stage=True)
            self.assertEqual(u.python_archive(item, path), b'good')
            path.write_bytes(b'evil')
            with self.assertRaises(ValueError):
                u.python_archive(item, path)
            fetch.assert_called_once()

    def test_bad_local_tag_precedes_metadata_and_no_token_is_required(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(u, 'metadata') as api:
            root = Path(temp)
            for name, data in snapshot().items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                if name == u.WINDOWS:
                    manifest = json.loads(data)
                    u.component(manifest, 'yt-dlp')['version'] = '2026.02.30'
                    data = json.dumps(manifest).encode()
                path.write_bytes(data)
            with self.assertRaises(u.UpdateFailure):
                u.discover(root, validate_current=True)
            api.assert_not_called()
        with patch.dict(os.environ, {u.TOKEN: ''}), patch.object(u, 'build_opener') as opener:
            opener.return_value.open.return_value = http_response(u.API + 'latest', b'{}')
            self.assertEqual(u.metadata(u.API + 'latest'), {})
            self.assertFalse(opener.return_value.open.call_args.args[0].has_header('Authorization'))

    def test_daily_unchanged_and_downgrade_never_stage(self):
        current = u.component(json.loads(snapshot()[u.WINDOWS]), 'yt-dlp')['version']
        for value, status in [(current, 'no_change'), ('2026.11.23', 'failed')]:
            raw = dict(tag_name=value, draft=False, prerelease=False, assets=[])
            with (patch.object(u, 'metadata', return_value=raw), patch.object(u, 'fetch') as fetch,
                  patch.object(u, 'emit') as emit, patch.object(u, 'step_output') as output,
                  patch.object(u, 'probe') as probe):
                self.assertEqual(u.main(['discover']), int(status == 'failed'))
                self.assertEqual(emit.call_args.args[0].status, status)
                fetch.assert_not_called()
                output.assert_not_called()
                probe.assert_not_called()

    def test_workflow_gates_and_writer_boundary(self):
        import yaml
        workflows = u.ROOT / '.github/workflows'
        daily, pr = [yaml.load((workflows / path).read_bytes(), Loader=yaml.BaseLoader)
                     for path in ('downloader-updates.yml', 'pr-checks.yml')]
        self.assertEqual(daily['on']['schedule'], [{'cron': '23 0 * * *'}])
        self.assertIn('workflow_dispatch', daily['on'])
        jobs = daily['jobs']
        self.assertEqual(daily['permissions'], {'contents': 'read'})
        self.assertEqual([name for name, job in jobs.items() if 'permissions' in job], ['pull-request'])
        self.assertEqual(jobs['pull-request']['needs'], 'candidate')
        self.assertEqual(jobs['candidate']['needs'], ['discovery', 'windows', 'macos'])
        self.assertTrue(jobs['discovery']['runs-on'].startswith('ubuntu'))
        authenticated = [step['id'] for job in jobs.values() for step in job['steps'] if u.TOKEN in step.get('env', {})]
        self.assertEqual(authenticated, ['latest'])
        for target in ('windows', 'macos'):
            self.assertEqual(jobs[target]['needs'], 'discovery')
            self.assertEqual(jobs[target]['if'], "needs.discovery.outputs.changed == 'true'")
            self.assertIn('receipt', jobs[target]['outputs'])
        self.assertEqual(str(jobs).count('test_downloader_updates.py'), 1)
        self.assertEqual(pr['on'], 'pull_request')
        self.assertEqual(pr['permissions'], {'contents': 'read'})
        for job in ('checks', 'downloader-native'):
            self.assertEqual(pr['jobs'][job]['needs'], 'scope')
        native = pr['jobs']['downloader-native']
        self.assertEqual([item['platform'] for item in native['strategy']['matrix']['include']], ['windows', 'macos'])
        self.assertIn('--validate-current', str(native))
        self.assertNotIn('test_downloader_updates.py', str(native))
        self.assertIn('--needs-rust', str(pr['jobs']['checks']))
        self.assertNotIn('--needs-rust', str(pr['jobs']['scope']))


class Automation(unittest.TestCase):
    def writer(self, root, existing=False, denied=False, changed=True, newer=False, advanced=False):
        item = candidate()
        for name, data in item.before.items():
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        directory = root / 'candidate'
        directory.mkdir(exist_ok=True)
        result = u.result_for('candidate', item.versions, item)
        commands = []
        url = 'https://example.invalid/pull/1'

        def run(command, cwd=None):
            commands.append(command)
            if command[:2] == ['gh', 'api']:
                return json.dumps({'default_branch': 'main'})
            if command[:3] == ['gh', 'pr', 'list']:
                return json.dumps([dict(url=url, number=1, headRepositoryOwner=dict(login='Wutpeach'))] if existing else [])
            if command[:2] == ['git', 'show']:
                manifest = json.loads(item.files[command[2].split(':', 1)[1]])
                if newer:
                    u.component(manifest, 'yt-dlp')['version'] = '2100.01.01'
                return json.dumps(manifest)
            if command[:2] == ['git', 'rev-parse']:
                if advanced and command[-1] == 'origin/main':
                    return 'new-main'
                return '.git/MERGE_HEAD' if '--git-path' in command else 'same-synthetic-head'
            if command[:2] == ['git', 'ls-remote']:
                return 'synthetic-existing-branch' if existing else ''
            if command[:2] == ['git', 'diff']:
                return u.WINDOWS if changed else ''
            if command[:3] == ['gh', 'pr', 'create']:
                if denied:
                    raise u.subprocess.CalledProcessError(1, command, stderr='HTTP 403: Resource not accessible by integration')
                return url
            return ''

        with patch.dict(os.environ, GITHUB_REPOSITORY='Wutpeach/Ameow'), \
                patch.object(u, 'load_candidate', return_value=(item, result)), patch.object(u, 'run', side_effect=run):
            outcome = u.open_pr(directory, root)
        return outcome, commands, item

    def test_writer_creates_then_reuses_one_pr_without_force_or_merge_approval(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            first, commands, _ = self.writer(root)
            second, repeated, _ = self.writer(root, existing=True, changed=False)
            self.assertEqual(first.status, second.status)
            self.assertEqual(first.status, 'pr_opened')
            self.assertEqual(first.pr_url, second.pr_url)
            self.assertEqual(first.notification_key, second.notification_key)
            self.assertEqual(sum(c[:3] == ['gh', 'pr', 'create'] for c in commands + repeated), 1)
            self.assertTrue(any(c[:3] == ['gh', 'pr', 'edit'] for c in repeated))
            self.assertFalse(any(c[:3] in (['gh', 'pr', 'merge'], ['gh', 'pr', 'review'])
                                 or '--force' in c or '--force-with-lease' in c for c in commands + repeated))
            self.assertTrue(all(c[-1] == 'HEAD:refs/heads/' + u.BRANCH
                                for c in commands + repeated if c[:2] == ['git', 'push']))

    def test_writer_never_resets_newer_branch_or_advanced_main(self):
        for flags in [dict(newer=True), dict(advanced=True)]:
            with tempfile.TemporaryDirectory() as temporary:
                result, commands, _ = self.writer(Path(temporary), existing=True, **flags)
                self.assertEqual(result.status, 'candidate')
                self.assertTrue(result.reason)
                self.assertFalse(any(cmd[1] in ('checkout', 'push', 'read-tree') or 'edit' in cmd for cmd in commands))

    def test_denied_writer_retains_candidate_and_never_claims_a_pr(self):
        with tempfile.TemporaryDirectory() as temporary:
            result, _, item = self.writer(Path(temporary), denied=True)
            self.assertEqual(result.status, 'candidate')
            self.assertIsNone(result.pr_url)
            self.assertEqual(result.notification_key, u.result_for('candidate', item.versions, item).notification_key)
            self.assertIn('unavailable', result.reason)

    def test_finalize_rejects_stale_native_receipts_after_no_change(self):
        with patch.object(u, 'discover', return_value=({'yt-dlp':'2026.12.12'}, None, {})), \
                patch.object(u, 'publish') as publish, patch.object(u, 'emit') as emit:
            self.assertEqual(u.main(['finalize', '--windows-digest', 'stale', '--macos-digest', 'stale']), 1)
            self.assertEqual(emit.call_args.args[0].status, 'failed')
            publish.assert_not_called()


class Trust(unittest.TestCase):
    def test_existing_key_signature_and_tamper(self):
        prefix = u.ROOT / 'assets/test/yt-dlp-2026.10.26-SHA2-256SUMS'
        sums, signature = prefix.read_bytes(), Path(str(prefix) + '.sig').read_bytes()
        u.verify_signature('yt-dlp', sums, signature)
        for damaged in [sums + bytes([10]), sums.replace(bytes([10]), bytes([13, 10]))]:
            with self.assertRaises(Exception):
                u.verify_signature('yt-dlp', damaged, signature)

    def test_exact_update_identity_and_failure_identity(self):
        item = candidate()
        self.assertEqual(u.result_for('candidate', item.versions, item).notification_key,
                         u.result_for('pr_opened', item.versions, item).notification_key)
        self.assertEqual(u.result_for('failed', item.versions, reason='E_DOWNLOAD: HTTPError').notification_key,
                         u.result_for('failed', dict(item.versions), reason='E_DOWNLOAD: HTTPError').notification_key)

    def test_runtime_compatibility(self):
        asset = assets()['yt-dlp-macos']
        self.assertEqual(u.inspect_yt(asset, '3.13.18', '2.9.8'), '0.9.0')
        for python, deno in [('3.8.0', '2.9.8'), ('3.13.18', '2.0.0')]:
            with self.assertRaises(ValueError):
                u.inspect_yt(asset, python, deno)

    def test_transient_http_retry_preserves_source_and_sanitizes_diagnostics(self):
        initial = 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS.sig'
        resolved = 'https://release-assets.githubusercontent.com/asset?X-Amz-Signature=signed-query-secret'
        attempts = []

        def open_request(request, timeout):
            self.assertEqual(request.get_header('User-agent'),
                             'Mozilla/5.0 (compatible; Ameow/1.0; +https://github.com/Wutpeach/Ameow)')
            attempts.append(request.full_url)
            redirect = u.Redirects().redirect_request(request, None, 302, 'redirect', {}, resolved)
            self.assertEqual(redirect.full_url, resolved)
            if len(attempts) < 3:
                raise HTTPError(resolved, 503 if len(attempts) == 1 else 502,
                                'credential-secret', {'Retry-After': '600' if len(attempts) == 1 else 'header-secret'},
                                io.BytesIO(b'response-body-secret'))
            return http_response(resolved)

        diagnostic = io.StringIO()
        with patch.object(u, 'build_opener') as opener, patch.object(u.time, 'sleep') as sleep, \
                redirect_stderr(diagnostic):
            opener.return_value.open.side_effect = open_request
            self.assertEqual(u.fetch(initial, size=4), b'good')
        self.assertEqual(attempts, [initial] * 3)
        self.assertEqual([call.args[0] for call in sleep.call_args_list], [5, 2])
        self.assertEqual(diagnostic.getvalue().splitlines(), [
            'downloader HTTP host=github.com status=503 attempt=1/3',
            'downloader HTTP host=github.com status=502 attempt=2/3'])
        self.assertNotIn('secret', diagnostic.getvalue())
        self.assertNotIn('https://', diagnostic.getvalue())

    def test_metadata_credentials_are_scoped_and_no_redirect_or_child_inherits_them(self):
        with patch.dict(os.environ, {u.TOKEN: 'test-secret'}), patch.object(u, 'build_opener') as opener:
            for url in (u.API + 'latest', u.API + 'tags/2026.12.12'):
                opener.return_value.open.return_value = http_response(url, b'{}')
                u.metadata(url)
                request = opener.return_value.open.call_args.args[0]
                self.assertEqual(request.get_header('Authorization'), 'Bearer test-secret')
                for other in (u.API + 'latest', 'https://github.com/asset'):
                    with self.assertRaises(ValueError):
                        u.Redirects().redirect_request(request, None, 302, 'redirect', {}, other)
            for bad in ('latest?extra', 'tags/2026.02.30', 'tags/2026.01.01/extra', '../other'):
                with self.assertRaises(ValueError):
                    u.metadata(u.API + bad)
            self.assertEqual(opener.return_value.open.call_count, 2)
            for name in ('yt-dlp', 'yt-dlp_win.zip', 'SHA2-256SUMS.sig', 'python.tar.gz'):
                url = 'https://github.com/' + name
                opener.return_value.open.return_value = http_response(url)
                u.fetch(url)
                self.assertFalse(opener.return_value.open.call_args.args[0].has_header('Authorization'))
            with patch.object(u.subprocess, 'run') as child:
                u.run(['dummy'])
                self.assertNotIn(u.TOKEN, child.call_args.kwargs['env'])

    def test_rate_limit_and_generic_denial_stop_without_secret_or_short_retry(self):
        for headers, limited in [({}, False), ({'X-RateLimit-Remaining': '0', 'X-RateLimit-Reset': '999999'}, True),
                                 ({'Retry-After': '600'}, True), ({'X-RateLimit-Remaining': '45'}, False)]:
            with patch.object(u, 'build_opener') as opener, patch.object(u.time, 'sleep') as sleep,                     redirect_stderr(io.StringIO()) as diagnostic, patch.dict(os.environ, {u.TOKEN: 'test-secret'}):
                opener.return_value.open.side_effect = HTTPError(u.API + 'latest', 403, 'test-secret', headers, io.BytesIO())
                with self.assertRaises(HTTPError):
                    u.metadata(u.API + 'latest')
                self.assertEqual('rate-limited' in diagnostic.getvalue(), limited)
                self.assertNotIn('secret', diagnostic.getvalue())
                self.assertEqual(opener.return_value.open.call_count, 1)
                sleep.assert_not_called()

    def test_persistent_and_permanent_http_failures_are_bounded(self):
        for status, maximum in [(403, 1), (408, 3), (425, 3), (429, 1), (500, 3),
                                (502, 3), (503, 3), (504, 3), (404, 1), (401, 1)]:
            with self.subTest(status=status), patch.object(u, 'build_opener') as opener, \
                    patch.object(u.time, 'sleep') as sleep, redirect_stderr(io.StringIO()) as diagnostic:
                def fail(*args, **kwargs):
                    raise HTTPError('https://github.com/hidden?token=secret', status, 'private', {}, io.BytesIO(b'secret'))
                opener.return_value.open.side_effect = fail
                with self.assertRaises(HTTPError):
                    u.fetch('https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA256SUMS.sig')
                self.assertEqual(opener.return_value.open.call_count, maximum)
                self.assertEqual(sleep.call_count, maximum - 1)
                self.assertIn(f'host=github.com status={status} attempt={maximum}/3', diagnostic.getvalue())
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
                    u.Redirects().redirect_request(request, None, 302, 'redirect', {}, destination)
                return http_response(destination)

            with self.subTest(destination=destination, redirect=through_redirect), \
                    patch.object(u, 'build_opener') as opener, patch.object(u.time, 'sleep') as sleep, \
                    redirect_stderr(io.StringIO()):
                opener.return_value.open.side_effect = open_request
                with self.assertRaises(ValueError):
                    u.fetch('https://github.com/asset')
                self.assertEqual(count, 2)
                sleep.assert_called_once_with(1)

    def test_retry_after_seconds_dates_and_invalid_values_are_capped(self):
        with patch.object(u.time, 'time', return_value=0):
            for header, expected in [('0', 0), ('3', 3), ('99999', 5),
                                     ('Thu, 01 Jan 1970 00:00:04 GMT', 4),
                                     ('Thu, 01 Jan 1970 00:05:00 GMT', 5),
                                     ('Wed, 31 Dec 1969 23:59:59 GMT', 0), ('invalid', 2)]:
                with self.subTest(header=header):
                    self.assertEqual(u.retry_delay({'Retry-After': header}, 2), expected)
            self.assertEqual(u.retry_delay(None, 1), 1)

    def test_actual_hash_and_signature_failures_are_never_retried(self):
        sums = hashlib.sha256(b'good').hexdigest().encode() + b'  tool\n'
        with patch.object(u, 'build_opener') as opener, patch.object(u.time, 'sleep') as sleep:
            opener.return_value.open.return_value = http_response('https://github.com/tool', b'evil')
            with self.assertRaisesRegex(ValueError, 'Signed checksum mismatch'):
                u.signed_asset('https://github.com/tool', 4, sums, 'tool')
            self.assertEqual(opener.return_value.open.call_count, 1)
            sleep.assert_not_called()
        fixture = u.ROOT / 'assets/test/yt-dlp-2026.10.26-SHA2-256SUMS'
        damaged = b'!' + fixture.read_bytes()[1:]
        signature = fixture.with_name(fixture.name + '.sig').read_bytes()
        manifest = json.loads(snapshot()[u.WINDOWS])
        releases = [{'tag_name': u.component(manifest, 'yt-dlp')['version'],
                     'draft': False, 'prerelease': False, 'assets': []}]
        with patch.object(u, 'metadata', side_effect=releases), patch.object(u, 'build_opener') as opener, \
                patch.object(u.time, 'sleep') as sleep:
            opener.return_value.open.side_effect = [http_response('https://github.com/sums', damaged),
                                                    http_response('https://github.com/signature', signature)]
            with self.assertRaises(u.UpdateFailure) as failure:
                u.discover(validate_current=True)
            self.assertEqual(failure.exception.code, 'E_SIGNATURE')
            self.assertEqual(opener.return_value.open.call_count, 2)
            sleep.assert_not_called()

    def test_signer_identity_matches_app(self):
        source = (u.ROOT / 'src/download/release_signature.rs').read_text()
        for fingerprint in u.FINGERPRINTS.values():
            numbers = [f'0x{fingerprint[i:i+2]}' for i in range(0, len(fingerprint), 2)]
            self.assertIn(','.join(numbers), ''.join(source.split()))

    def test_asset_hash_and_size_fail_closed(self):
        sums = hashlib.sha256(b'good').hexdigest().encode() + b'  tool\n'
        with patch.object(u, 'fetch', return_value=b'bad'), self.assertRaises(ValueError):
            u.signed_asset('https://github.com/tool', 4, sums, 'tool')
        with self.assertRaises(ValueError):
            u.signed_asset('https://github.com/tool', -1, sums, 'tool')
        with self.assertRaises(ValueError):
            u.checksum(sums + sums, 'tool')

    def test_network_boundary_checks_redirects_and_truncation(self):
        for url in ['http://github.com/tool', 'https://evil.test/tool', 'https://github.com:443/tool',
                    'https://user@github.com/tool', 'https://github.com/tool#fragment']:
            with self.assertRaises(ValueError):
                u.checked_url(url)
        response = Mock(url='https://github.com/tool', headers={'Content-Length': '4'})
        response.read.return_value = b'abc'
        response.__enter__ = Mock(return_value=response)
        response.__exit__ = Mock(return_value=False)
        with patch.object(u, 'build_opener') as opener:
            opener.return_value.open.return_value = response
            with self.assertRaises(ValueError):
                u.fetch('https://github.com/tool', size=4)
            response.headers = {'Content-Length': '9'}
            with self.assertRaises(ValueError):
                u.fetch('https://github.com/tool', limit=8)


if __name__ == '__main__':
    unittest.main()
