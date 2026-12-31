"""Isolated identity/error tests; synthetic packages never assert production signing or GUI PASS."""
import argparse
import copy
import json
import re
from pathlib import Path
import tempfile
import shutil
import unittest
from unittest.mock import patch

import check_release_readiness as checker


class EmbeddedInputs(unittest.TestCase):
    def test_literal_rust_resources_are_covered_by_platform_receipts(self):
        root = Path(__file__).resolve().parents[4]
        self.assertTrue((root / 'src/main.rs').is_file())
        for source in (root / 'src').rglob('*.rs'):
            rust = source.read_text(encoding='utf-8')
            for literal in re.findall(r'include_(?:str|bytes)!\s*\(\s*"([^"]+)"', rust):
                path = (source.parent / literal).resolve().relative_to(root).as_posix()
                if path.startswith('tests/fixtures/'):
                    continue
                platforms = {'windows': checker.WINDOWS_SOURCE_ROOTS}
                if source != root / 'src/app_update/installer.rs':
                    platforms['mac'] = checker.MAC_SOURCE_ROOTS
                for platform, roots in platforms.items():
                    with self.subTest(source=source.relative_to(root), platform=platform, resource=path):
                        self.assertTrue(checker.under(path, roots),
                                        f'{path}: move the embedded resource under src or assets, '
                                        f'or update both the {platform} package and receipt inputs')


class ReleaseReadinessTests(unittest.TestCase):
    template = None

    @classmethod
    def tearDownClass(cls):
        if cls.template:
            cls.template['temp'].cleanup()

    def setUp(self):
        if type(self).template:
            template = type(self).template
            self.temp = tempfile.TemporaryDirectory()
            self.addCleanup(self.temp.cleanup)
            self.root = Path(self.temp.name)
            shutil.copytree(template['root'], self.root, dirs_exist_ok=True)
            self.repo = self.root/'repo'
            self.real_run = checker.run
            self.head, self.tree = template['head'], template['tree']
            self.app, self.assets, self.evidence = copy.deepcopy(template['data'])
            self.args = argparse.Namespace(repo=self.repo, assets=self.root/'ASSETS.json',
                                           evidence=self.root/'evidence.json', version='1.2.3', commit=self.head, phase='release')
            self.start_mock()
            return
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.repo = self.root / 'repo'
        self.repo.mkdir()
        self.real_run = checker.run
        self.git('init', '-b', 'main')
        self.git('config', 'core.autocrlf', 'false')
        self.git('remote', 'add', 'origin', 'https://github.com/example/Ameow.git')
        sources = {
            'Cargo.toml': '[package]\nname="ameow"\nversion="1.2.3"\n',
            'Cargo.lock': '[[package]]\nname="ameow"\nversion="1.2.3"\n',
            'rust-toolchain.toml': '[toolchain]\nchannel="1.100.1"\n',
            'browser-extension/manifest.json': '{"version":"1.2.3"}',
            'browser-extension/package.json': '{"version":"1.2.3"}',
            'browser-extension/package-lock.json': '{"version":"1.2.3","packages":{"":{"version":"1.2.3"}}}',
            'src/main.rs': 'fn main() {}\n',
            'distribution/macos-license-inputs.json': '{"synthetic":true}',
            'distribution/legacy-windows-0.5.1.json': '{"synthetic":true}',
        }
        pins = {}
        staged = {}
        for platform, catalog, binary in [
            ('windows', 'assets/runtime-manifest.json', 'ameow-extractor-windows-x86_64.exe'),
            ('macos', 'src/download/macos-runtime-manifest.json', 'ameow-extractor-macos-aarch64'),
        ]:
            item = dict(bytes=64, sha256=checker.digest(bytes(64)))
            tools = ['deno', 'yt-dlp', 'ffmpeg'] + (['ffprobe', 'python'] if platform == 'macos' else [])
            sources[catalog] = json.dumps(dict(components=[dict(name=n, **item) for n in tools]))
            parser = {n: item for n in ('extractor-v1.json', 'extractor-v1.json.sig', binary)}
            pins[platform] = dict(version='1.2.3', supplement=item, extractor=parser,
                                  artifacts={n: item['sha256'] for n in tools})
            files = ['OFFLINE-NOTICES.html'] + [n + '.artifact' for n in tools] + ['extractor/' + n for n in parser]
            staged[platform] = dict(platform=platform, version='1.2.3', inspection=False,
                                    files=[dict(path=n, **item) for n in files])
        self.write(self.repo/'distribution/offline-inputs.json', json.dumps(pins).encode())
        package_paths = ['scripts/package_portable.ps1', 'scripts/package_windows.ps1',
                         'scripts/package_macos.sh', '.github/workflows/rust.yml',
                         'distribution/ameow.iss', 'site/public/ameow-logo.png']
        for name, data in sources.items():
            self.write(self.repo / name, data.encode())
        for name in package_paths:
            self.write(self.repo / name, b'synthetic input\n')
        self.commit()
        self.head = self.git('rev-parse', 'HEAD')
        self.tree = self.git('rev-parse', 'HEAD^{tree}')
        self.args = argparse.Namespace(repo=self.repo, assets=self.root/'ASSETS.json',
                                       evidence=self.root/'evidence.json', version='1.2.3', commit=self.head, phase='release')
        self.app = self.record('app', b'synthetic executable')
        identity = dict(version='1.2.3', commit=self.head, tree=self.tree)
        source_records = [self.record(n, (self.repo/n).read_bytes()) for n in sorted(sources)]
        source_digest = checker.digest(json.dumps(source_records, ensure_ascii=False, separators=(',', ':')).encode())
        inputs = dict(baselineHead=self.head, baselineTree=self.tree, dirty=False,
                      sourceAndResources=source_records, sourceInventorySha256=source_digest,
                      packagingInputs=[self.record(n, (self.repo/n).read_bytes()) for n in package_paths])
        build = dict(identity, schema=3, target=checker.WINDOWS, dirty=False, app=self.app, launcher=self.app, cli=self.app,
                     browser=[dict(self.app, path='ameow-browser-host.exe')],
                     source_sha256=source_digest, cargo_lock_sha256=checker.digest((self.repo/'Cargo.lock').read_bytes()))
        self.assets = dict(identity, mac={'app': self.app},
                           windows=dict(app=self.app, launcher=self.app, cli=self.app, host=self.app, sourceSha256=source_digest,
                                        cargoLockSha256=build['cargo_lock_sha256']), assets=[],
                           ci={'rust':'https://github.com/example/Ameow/actions/runs/1',
                               'docs':'https://github.com/example/Ameow/actions/runs/2'})
        mac_verified = {}
        for name, target in checker.expected_assets('1.2.3').items():
            if name.endswith('.json'):
                continue
            data = ('synthetic package '+name).encode()
            self.write(self.root/name, data)
            self.assets['assets'].append(dict(self.record(name, data), name=name, relativePath=name, target=target))
        for suffix, target in [('windows-x64', checker.WINDOWS), ('macos-arm64', checker.MAC)]:
            package = next(a for a in self.assets['assets'] if a['name'] == f'Ameow-1.2.3-{suffix + ("-portable" if target == checker.WINDOWS else "")}.zip')
            payload = dict(schema=1, product='Ameow', channel='stable', target=target, version='1.2.3', sequence=1,
                           issued=1, url=f'https://example.invalid/{package["name"]}',
                           package_bytes=package['bytes'], package_sha256=package['sha256'],
                           exe_bytes=self.app['bytes'], exe_sha256=self.app['sha256'])
            name = f'ameow-update-{suffix}.json'
            self.json(name, {'payload':json.dumps(payload), 'signature':'synthetic-not-a-signature'})
            self.assets['assets'].append(dict(self.record(name, (self.root/name).read_bytes()),
                                               name=name, relativePath=name, target=target))
            if target == checker.MAC:
                mac_verified = dict(payload, status='signature-and-package-verified', source=self.head)
        assets_by_name = {a['name']:a for a in self.assets['assets']}
        delivery = dict(build=build, fixture=False, members=[self.app],
                        installerSource=dict(commit=self.head, tree=self.tree, dirty=False),
                        installerDefinition=self.record('distribution/ameow.iss', b'synthetic input\n'),
                        packaging=self.record('scripts/package_windows.ps1', b'synthetic input\n'), installerResources=[])
        for key, name in zip(('installer','portable','manifest'), list(checker.expected_assets('1.2.3'))[:3]):
            a = assets_by_name[name]
            delivery[key] = {k:a[k] for k in ('path','bytes','sha256')}
        delivery['update'] = delivery['portable']
        win, mac = [assets_by_name[n] for n in checker.offline_assets('1.2.3')]
        installer = {k: win[k] for k in ('path', 'bytes', 'sha256')}
        self.json('offline-win.json', dict(delivery, offline=staged['windows'], assets=[installer],
                                           licenseMeasurementOnly=False, installer=installer))
        self.json('offline-mac.json', dict(staged['macos'], archive={k: mac[k] for k in ('bytes', 'sha256')}))
        verified = dict(build=build, fixture=False, members=[self.app], update=delivery['update'], portable=delivery['portable'])
        for name, data in [('build.json', build), ('inputs.json', inputs), ('delivery.json', delivery),
                           ('verified.json', verified), ('mac-verified.json', mac_verified)]:
            self.json(name, data)
        self.write(self.root/'report.txt', b'Synthetic evidence; no real acceptance or signing performed.')
        self.evidence = dict(schema=1, identity=identity,
                             windows=dict(offline='offline-win.json', build='build.json', inputs='inputs.json', delivery='delivery.json', verified='verified.json'),
                             mac=dict(offline='offline-mac.json', inputs='inputs.json', verified='mac-verified.json'),
                             records=[dict(id=n, status='PASS', note='Synthetic fixture only', commit=self.head,
                                           files=[dict(path='report.txt',sha256=checker.digest((self.root/'report.txt').read_bytes()))])
                                      for n in checker.REQUIRED])
        self.save()
        type(self).template = dict(temp=self.temp, root=self.root, head=self.head, tree=self.tree,
                                   data=copy.deepcopy((self.app, self.assets, self.evidence)))
        # The reusable template stays immutable; each test mutates its own copy.
        self.setUp()

    def start_mock(self):
        self.ci_status = 'success'
        self.ci_head = self.head
        self.ci_overrides = {}
        self.mock = patch.object(checker, 'run', side_effect=self.run_command)
        self.mock.start()
        self.addCleanup(self.mock.stop)

    def write(self, path, data):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    def json(self, name, value):
        (self.root/name).write_text(json.dumps(value), encoding='utf-8')

    def record(self, name, data):
        return dict(path=name, bytes=len(data), sha256=checker.digest(data))

    def git(self, *args):
        return self.real_run(['git', *args], self.repo)

    def commit(self):
        self.git('add', '.')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-m', 'fixture')

    def save(self):
        self.json('ASSETS.json', self.assets)
        self.evidence['identity']['assetsSha256'] = checker.digest(self.args.assets.read_bytes())
        self.json('evidence.json', self.evidence)

    def run_command(self, args, cwd):
        if args[:2] == ['git', 'ls-remote']:
            return self.git('rev-parse', 'HEAD') + '\trefs/heads/main'
        if args[:2] == ['gh', 'api']:
            workflow = 'rust.yml' if args[-1].endswith('/1') else 'deploy-docs.yml'
            receipt = dict(head_sha=self.ci_head, head_branch='main',
                           event='workflow_dispatch' if workflow == 'rust.yml' else 'push',
                           repository=dict(full_name='example/Ameow'), head_repository=dict(full_name='example/Ameow'),
                           path=f'.github/workflows/{workflow}', status='completed',
                           conclusion=self.ci_status, run_attempt=1)
            return json.dumps(dict(receipt, **self.ci_overrides))
        return self.real_run(args, cwd)

    def test_complete_and_pending_are_distinct(self):
        self.assertEqual(checker.Check(self.args).check()['status'], 'PASS')
        next(r for r in self.evidence['records'] if r['id']=='windows.paste')['status']='PENDING'
        self.save()
        with self.assertRaises(checker.Pending): checker.Check(self.args).record('windows.paste')
        next(r for r in self.evidence['records'] if r['id']=='windows.paste')['status']='FAIL'
        self.save()
        with self.assertRaises(ValueError): checker.Check(self.args).record('windows.paste')

    def test_wrong_version_candidate_and_evidence(self):
        check = checker.Check(self.args)
        check.args.version = '9.9.9'
        with self.assertRaises(ValueError): check.candidate()
        check.args.version = '1.2.3'
        check.assets['commit'] = '0'*40
        with self.assertRaises(ValueError): check.candidate()
        check.evidence['identity']['assetsSha256'] = '0'*64
        with self.assertRaises(ValueError): check.evidence_identity()

    def test_missing_and_tampered_assets(self):
        check = checker.Check(self.args)
        path = self.root/self.assets['assets'][0]['relativePath']
        original = path.read_bytes()
        path.unlink()
        with self.assertRaises(FileNotFoundError): check.asset_files()
        path.write_bytes(original+b'tampered')
        with self.assertRaises(ValueError): check.asset_files()

    def test_failed_wrong_head_and_unavailable_ci(self):
        check = checker.Check(self.args)
        self.ci_status = 'failure'
        with self.assertRaises(ValueError): check.ci('rust')
        self.ci_status, self.ci_head = 'success', '0'*40
        with self.assertRaises(ValueError): check.ci('docs')
        def unavailable(args, cwd):
            if args[:2] == ['gh', 'api']:
                raise FileNotFoundError('gh unavailable')
            return self.run_command(args, cwd)
        with patch.object(checker, 'run', side_effect=unavailable):
            with self.assertRaises(checker.Pending): check.ci('rust')

    def test_exact_main_manual_and_historical_push_ci(self):
        check = checker.Check(self.args)
        for event in ('workflow_dispatch', 'push'):
            with self.subTest(event=event):
                self.ci_overrides = dict(event=event)
                self.assertEqual(check.ci('rust')['head'], self.head)
        self.assertEqual(check.ci('docs')['conclusion'], 'success')

    def test_manual_ci_rejects_wrong_identity_event_and_incomplete_results(self):
        check = checker.Check(self.args)
        for change in (dict(head_sha='0'*40), dict(head_branch='topic'),
                       dict(repository=dict(full_name='other/Ameow')),
                       dict(head_repository=dict(full_name='fork/Ameow')),
                       dict(event='pull_request'), dict(event='workflow_run'),
                       dict(path='.github/workflows/deploy-docs.yml'),
                       dict(conclusion='failure'), dict(conclusion='cancelled'), dict(conclusion='skipped')):
            with self.subTest(change=change):
                self.ci_overrides = change
                with self.assertRaises(ValueError): check.ci('rust')
        for status in ('queued', 'in_progress'):
            with self.subTest(status=status):
                self.ci_overrides = dict(status=status, conclusion=None)
                with self.assertRaises(checker.Pending): check.ci('rust')
        self.ci_overrides = dict(event='workflow_dispatch')
        with self.assertRaises(ValueError): check.ci('docs')
        self.ci_overrides = {}
        check.assets['ci']['rust'] = 'https://github.com/other/Ameow/actions/runs/1'
        with self.assertRaises(ValueError): check.ci('rust')

    def test_docs_tools_can_follow_product_but_inputs_cannot(self):
        self.write(self.repo/'.agents/skills/ameow-release-prep/scripts/check_release_readiness.py', b'# tool\n')
        for path in ('.github/workflows/pr-checks.yml', 'scripts/pr_checks.py', 'scripts/test_pr_checks.py',
                     'scripts/release_checks.py', 'scripts/test_release_checks.py',
                     'scripts/docs-sync.mjs', 'scripts/docs-sync.test.mjs',
                     'scripts/schedule-checks/ameow-docs-sync.mjs'):
            self.write(self.repo/path, b'# non-product tool\n')
        self.write(self.repo/'docs/guide.md', b'Updated guide\n')
        self.commit()
        self.assertFalse(checker.Check(self.args).followups()['rebuildRequired'])
        with self.assertRaises(checker.Pending): checker.Check(self.args).record('docs')
        self.write(self.repo/'src/main.rs', b'fn main() { panic!() }\n')
        with self.assertRaises(ValueError): checker.Check(self.args).followups()
        (self.repo/'src/main.rs').write_bytes(b'fn main() {}\n')
        self.write(self.repo/'new-input.cfg', b'unknown')
        with self.assertRaises(checker.Pending): checker.Check(self.args).followups()

    def test_missing_input_and_changed_report(self):
        inputs = checker.load_json(self.root/'inputs.json')
        inputs['packagingInputs'] = []
        self.json('inputs.json', inputs)
        with self.assertRaises(ValueError): checker.Check(self.args).inputs('windows')
        self.write(self.root/'report.txt', b'changed after acceptance')
        with self.assertRaises(ValueError): checker.Check(self.args).record('user-acceptance')

    def test_windows_receipt_rejects_missing_embedded_legacy_input(self):
        inputs = checker.load_json(self.root/'inputs.json')
        omitted = 'distribution/legacy-windows-0.5.1.json'
        inputs['sourceAndResources'] = [r for r in inputs['sourceAndResources'] if r['path'] != omitted]
        inputs['sourceInventorySha256'] = checker.digest(json.dumps(
            inputs['sourceAndResources'], ensure_ascii=False, separators=(',', ':')).encode())
        self.json('inputs.json', inputs)
        build = checker.load_json(self.root/'build.json')
        build['source_sha256'] = inputs['sourceInventorySha256']
        self.json('build.json', build)
        check = checker.Check(self.args)
        check.add('windows.inputs', lambda: check.inputs('windows'))
        result = check.results[0]
        self.assertEqual(result['status'], 'FAIL', result)
        self.assertIn(omitted, result['detail'])
        self.assertIn('regenerate', result['detail'].lower())

    def test_missing_source_and_packaging_inputs_name_the_paths(self):
        original = checker.load_json(self.root/'inputs.json')
        for group, omitted in (('sourceAndResources', 'src/main.rs'),
                               ('packagingInputs', 'scripts/package_portable.ps1')):
            with self.subTest(omitted=omitted):
                inputs = copy.deepcopy(original)
                inputs[group] = [r for r in inputs[group] if r['path'] != omitted]
                inputs['sourceInventorySha256'] = checker.digest(json.dumps(
                    inputs['sourceAndResources'], ensure_ascii=False, separators=(',', ':')).encode())
                self.json('inputs.json', inputs)
                with self.assertRaises(ValueError) as caught:
                    checker.Check(self.args).inputs('windows')
                self.assertIn(omitted, str(caught.exception))
                self.assertIn('regenerate', str(caught.exception).lower())

    def test_windows_receipt_does_not_require_unrelated_documentation(self):
        self.write(self.repo/'docs/example.md', b'Not a build input\n')
        self.commit()
        self.args.commit = self.git('rev-parse', 'HEAD')
        tree = self.git('rev-parse', 'HEAD^{tree}')
        inputs = checker.load_json(self.root/'inputs.json')
        inputs.update(baselineHead=self.args.commit, baselineTree=tree)
        self.json('inputs.json', inputs)
        build = checker.load_json(self.root/'build.json')
        build.update(commit=self.args.commit, tree=tree)
        self.json('build.json', build)
        self.assertEqual(checker.Check(self.args).inputs('windows')['commit'], self.args.commit)

    def test_mac_receipt_does_not_require_windows_legacy_input(self):
        inputs = checker.load_json(self.root/'inputs.json')
        inputs['sourceAndResources'] = [r for r in inputs['sourceAndResources']
                                       if r['path'] != 'distribution/legacy-windows-0.5.1.json']
        inputs['sourceInventorySha256'] = checker.digest(json.dumps(
            inputs['sourceAndResources'], ensure_ascii=False, separators=(',', ':')).encode())
        self.json('inputs.json', inputs)
        self.assertEqual(checker.Check(self.args).inputs('mac')['format'], 'split')

    def test_historical_windows_commit_without_legacy_input_stays_valid(self):
        omitted = 'distribution/legacy-windows-0.5.1.json'
        (self.repo/omitted).unlink()
        self.commit()
        self.args.commit = self.git('rev-parse', 'HEAD')
        tree = self.git('rev-parse', 'HEAD^{tree}')
        inputs = checker.load_json(self.root/'inputs.json')
        inputs.update(baselineHead=self.args.commit, baselineTree=tree)
        inputs['sourceAndResources'] = [r for r in inputs['sourceAndResources'] if r['path'] != omitted]
        inputs['sourceInventorySha256'] = checker.digest(json.dumps(
            inputs['sourceAndResources'], ensure_ascii=False, separators=(',', ':')).encode())
        self.json('inputs.json', inputs)
        build = checker.load_json(self.root/'build.json')
        build.update(commit=self.args.commit, tree=tree, source_sha256=inputs['sourceInventorySha256'])
        self.json('build.json', build)
        self.assertEqual(checker.Check(self.args).inputs('windows')['commit'], self.args.commit)

    def test_windows_migration_data_is_not_a_mac_development_input(self):
        changes = dict(dirty=True, buildInputsMatch=True,
                       dirtyPaths=['distribution/legacy-windows-0.5.1.json'])
        check = checker.Check(self.args)
        for platform in ('windows', None):
            with self.assertRaisesRegex(ValueError, 'dirty inputs'):
                check.development_inputs(changes, platform)
        check.development_inputs(changes, 'mac')

    def test_changed_embedded_legacy_input_invalidates_source_and_release(self):
        self.write(self.repo/'distribution/legacy-windows-0.5.1.json', b'changed embedded input')
        for phase in ('source', 'release'):
            with self.subTest(phase=phase):
                self.args.phase = phase
                with self.assertRaisesRegex(ValueError, 'distribution/legacy-windows-0.5.1.json'):
                    checker.Check(self.args).followups()

    def test_mac_original_combined_input_receipt(self):
        inputs = checker.load_json(self.root/'inputs.json')
        sources = inputs['sourceAndResources'] + [r for r in inputs['packagingInputs']
                   if r['path'] in ('scripts/package_macos.sh', 'site/public/ameow-logo.png')]
        receipt = dict(commit=self.head, tree=self.tree, dirty=False, source=sources,
                       cargoLockSha256=checker.digest((self.repo/'Cargo.lock').read_bytes()))
        def save():
            receipt['sourceInventorySha256'] = checker.digest(json.dumps(receipt['source'], ensure_ascii=False,
                                                                         separators=(',', ':')).encode())
            self.json('mac-combined.json', receipt)
        save()
        self.evidence['mac']['inputs'] = 'mac-combined.json'
        self.save()
        self.assertEqual(checker.Check(self.args).inputs('mac')['format'], 'mac-combined')
        receipt['source'] = [r for r in sources if r['path'] != 'scripts/package_macos.sh']
        save()
        with self.assertRaises(ValueError): checker.Check(self.args).inputs('mac')
        receipt['source'] = copy.deepcopy(sources)
        receipt['source'][0]['sha256'] = '0'*64
        save()
        with self.assertRaises(ValueError): checker.Check(self.args).inputs('mac')

    def test_mixed_verification_and_mac_feed(self):
        verified = checker.load_json(self.root/'verified.json')
        verified['build']['commit'] = '0'*40
        self.json('verified.json', verified)
        with self.assertRaises(ValueError): checker.Check(self.args).packaging('windows')
        feed = checker.load_json(self.root/'ameow-update-macos-arm64.json')
        payload = json.loads(feed['payload'])
        payload['sequence'] = 99
        feed['payload'] = json.dumps(payload)
        self.json('ameow-update-macos-arm64.json', feed)
        with self.assertRaises(ValueError): checker.Check(self.args).feeds()

    def test_raw_report_and_asset_declaration_cannot_relabel_old_candidate(self):
        self.json('old-report.json', dict(version='0.0.1', commit='0'*40, app_sha256='0'*64))
        record = next(r for r in self.evidence['records'] if r['id']=='windows.download')
        record['files'] = [dict(path='old-report.json', sha256=checker.digest((self.root/'old-report.json').read_bytes()))]
        self.save()
        with self.assertRaises(ValueError): checker.Check(self.args).record('windows.download')
        self.assets['windows']['app'] = dict(self.app, sha256='0'*64)
        self.save()
        with self.assertRaises(ValueError): checker.Check(self.args).packaging('windows')

    def test_source_acceptance_has_no_release_asset_prerequisite(self):
        self.args.phase, self.args.assets = 'source', None
        for record in self.evidence['records']:
            if record['id'] != 'docs':
                record['source'] = dict(kind='development', version='1.2.3', commit=self.head, tree=self.tree,
                                        buildInputsMatch=True,
                                        app=dict(path=str(self.repo/'target/debug/ameow.exe'), sha256=self.app['sha256']))
        self.evidence['phase'] = 'source'
        self.json('evidence.json', self.evidence)
        (self.root/'ASSETS.json').unlink()
        result = checker.Check(self.args).check()
        self.assertEqual(result['status'], 'PASS')
        self.assertEqual(result['releaseAssetsStatus'], 'NOT_PREPARED')
        self.assertFalse(result['publicationAuthorized'])
        self.assertFalse(any(c['id'] in ('assets', 'feeds', 'windows.packaging', 'ci.rust') for c in result['checks']))

    def test_retired_evidence_does_not_request_recreated_packages(self):
        self.evidence['status'] = 'RETIRED'
        self.json('evidence.json', self.evidence)
        (self.root/'ASSETS.json').unlink()
        with self.assertRaises(checker.Pending): checker.Check(self.args)

    def test_development_functional_evidence_uses_its_own_executable(self):
        self.write(self.repo/'.agents/skills/ameow-release-prep/scripts/check_release_readiness.py', b'# tool-only followup\n')
        self.commit()
        commit, tree = self.git('rev-parse', 'HEAD'), self.git('rev-parse', 'HEAD^{tree}')
        app = dict(path=str(self.repo/'target/debug/ameow.exe'), sha256=checker.digest(b'development executable'))
        self.json('development-run.json', dict(version='1.2.3', commit=commit, tree=tree, app_sha256=app['sha256']))
        record = next(r for r in self.evidence['records'] if r['id']=='windows.paste')
        record['source'] = dict(kind='development', version='1.2.3', commit=commit, tree=tree,
                                buildInputsMatch=True, app=copy.deepcopy(app))
        record['files'] = [dict(path='development-run.json', sha256=checker.digest((self.root/'development-run.json').read_bytes()))]
        self.save()
        self.assertEqual(checker.Check(self.args).record('windows.paste')['source']['kind'], 'development')
        check = checker.Check(self.args)
        with self.assertRaises(ValueError):
            check.report_identity('windows.paste', record, dict(dirty=True, buildInputsMatch=False))
        with self.assertRaises(ValueError):
            check.report_identity('windows.paste', record, dict(dirty=True, dirtyPaths=['src/main.rs']))
        check.report_identity('windows.paste', record, dict(dirty=True, dirtyPaths=['AGENTS.md']))
        self.write(self.repo/'scripts/package_windows.ps1', b'# packaging-only change\n')
        self.commit()
        record['source'].update(commit=self.git('rev-parse', 'HEAD'), tree=self.git('rev-parse', 'HEAD^{tree}'))
        check = checker.Check(self.args)
        check.functional_source('windows.paste', record)
        self.write(self.repo/'site/public/ameow-logo.png', b'changed Mac App resource')
        self.commit()
        record['source'].update(commit=self.git('rev-parse', 'HEAD'), tree=self.git('rev-parse', 'HEAD^{tree}'))
        check = checker.Check(self.args)
        check.functional_source('windows.paste', record)
        with self.assertRaises(ValueError): check.functional_source('mac.paste', record)
        self.write(self.repo/'unknown-build.cfg', b'needs classification')
        self.commit()
        record['source'].update(commit=self.git('rev-parse', 'HEAD'), tree=self.git('rev-parse', 'HEAD^{tree}'))
        with self.assertRaises(checker.Pending): checker.Check(self.args).functional_source('windows.paste', record)
        (self.repo/'unknown-build.cfg').unlink()
        self.commit()
        record['source'].update(commit=commit, tree=tree)
        record['source']['app']['sha256'] = '0'*64
        self.save()
        with self.assertRaises(ValueError): checker.Check(self.args).record('windows.paste')
        record['source']['app'] = app
        self.write(self.repo/'src/main.rs', b'fn main() { panic!() }\n')
        self.commit()
        record['source'].update(commit=self.git('rev-parse', 'HEAD'), tree=self.git('rev-parse', 'HEAD^{tree}'))
        self.save()
        with self.assertRaisesRegex(ValueError, 'Functional source changes'): checker.Check(self.args).record('windows.paste')

    def test_five_assets_reuse_portable_without_rewriting_historical_release_layout(self):
        current = checker.expected_assets('0.5.2')
        self.assertEqual(len(current), 5)
        self.assertIn('Ameow-0.5.2-windows-x64-portable.zip', current)
        self.assertNotIn('Ameow-0.5.2-windows-x64.zip', current)
        self.assertEqual(len(checker.expected_assets('0.5.1')), 6)

    def test_offline_pair_and_feeds_are_separate(self):
        self.assertEqual(len(checker.expected_assets('0.5.4')), 5)
        self.assertEqual(len(checker.expected_assets('0.6.0')), 7)
        for name in checker.offline_assets('1.2.3'):
            check = checker.Check(self.args)
            check.assets['assets'] = [a for a in check.assets['assets'] if a['name'] != name]
            with self.assertRaises(ValueError): check.asset_files()
        path = self.root/'ameow-update-windows-x64.json'
        envelope = checker.load_json(path)
        payload = json.loads(envelope['payload'])
        payload['url'] = 'https://example.invalid/Ameow_1.2.3_windows_x64_offline_installer.exe'
        self.json(path, dict(envelope, payload=json.dumps(payload)))
        with self.assertRaisesRegex(ValueError, 'standard package'): checker.Check(self.args).feeds()

    def test_offline_reports_bound_to_pins_and_delivery(self):
        for platform in ('windows', 'mac'):
            check = checker.Check(self.args)
            original = check.receipt(platform, 'offline')
            path = check.evidence[platform]['offline']
            for fault in ('inspect', 'tamper', 'missing', 'wrong_package'):
                report = copy.deepcopy(original)
                stage = report['offline'] if platform == 'windows' else report
                if fault == 'inspect': stage['inspection'] = True
                if fault == 'tamper': stage['files'][0]['sha256'] = 'f'*64
                if fault == 'missing': stage['files'].pop()
                if fault == 'wrong_package': report['installer' if platform == 'windows' else 'archive']['bytes'] += 1
                self.json(path, report)
                with self.subTest(platform=platform, fault=fault), self.assertRaises(ValueError): check.offline(platform)
            self.json(path, original)
        with patch.object(checker, 'git_blobs', return_value={
            'distribution/offline-inputs.json': b'{"macos":null}'
        }):
            with self.assertRaisesRegex(ValueError, 'not approved'): check.offline('mac')
        for path in checker.OFFLINE_INPUTS:
            self.assertTrue(checker.input_change(path))

    def test_crlf_is_explained_not_arbitrary_content(self):
        record = self.record('text', b'line\r\n')
        self.assertTrue(checker.source_match(record, b'line\n'))
        self.assertFalse(checker.source_match(record, b'other\n'))
        self.assertFalse(checker.source_match(self.record('binary', b'\0\r\n'), b'\0\n'))


if __name__ == '__main__':
    unittest.main()
