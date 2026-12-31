import subprocess
import sys
import unittest
from unittest.mock import patch

import pr_checks


class PullRequestChecks(unittest.TestCase):
    def test_media_paths_run_light_policy_and_delivery_checks(self):
        for path in ['src/download/verification/video.rs', 'src/download/adapters/yt_dlp/compatible_mp4.py',
                     'src/download/adapters/yt_dlp/local_output.rs', 'scripts/test_encoding_events.py']:
            with self.subTest(path=path), patch.dict('os.environ', GITHUB_ACTIONS='true'):
                commands = list(pr_checks.checks({path}, windows=True))
                self.assertTrue(any(cmd[-1].startswith('yt-dlp==') for cmd in commands))
                for script in ('scripts/test_compatible_mp4.py', 'scripts/test_encoding_events.py'):
                    self.assertIn([sys.executable, '-B', script], commands)
                cargo, = [cmd for cmd in commands if cmd[:2] == ['cargo', 'test']]
                self.assertIn('download::adapters::yt_dlp::compatible_mp4_tests::rotation_requires_source_evidence_and_matching_delivery', cargo)
                self.assertNotIn('--ignored', cargo)
                self.assertFalse(pr_checks.downloader_native({path}))

    def test_paths_select_only_affected_checks(self):
        cases = [
            ({'docs/notes.md', 'site/index.html'}, set()),
            ({'distribution/legacy-windows-0.5.1.json'}, {'receipt'}),
            ({'src/main.rs'}, {'receipt'}),
            ({'scripts/compact_licenses.py'}, {'licenses'}),
            ({'scripts/package_notices.py'}, {'receipt', 'licenses'}),
            ({'Cargo.lock'}, {'receipt', 'licenses'}),
            ({'Cargo.toml', 'docs/notes.md'}, {'receipt', 'licenses'}),
            ({'.github/workflows/pr-checks.yml'}, {'receipt', 'routing', 'downloaders'}),
            ({'scripts/downloader_updates.py'}, {'downloaders'}),
            ({'.github/workflows/downloader-updates.yml'}, {'downloaders'}),
        ]
        for paths, expected in cases:
            with self.subTest(paths=paths):
                commands = list(pr_checks.checks(paths))
                arguments = [arg for command in commands for arg in command]
                markers = {'receipt': 'test_release_readiness.py', 'licenses': '--check-graph',
                           'routing': 'test_pr_checks.py', 'downloaders': 'test_downloader_updates.py'}
                self.assertEqual({key for key, marker in markers.items()
                                  if any(arg.endswith(marker) for arg in arguments)}, expected)
                self.assertEqual('fetch' in arguments, 'licenses' in expected)
                rust = sys.platform == 'win32' and bool(paths & {
                    'Cargo.lock', 'Cargo.toml'})
                self.assertEqual(len(commands), len(expected) + 2 * ('licenses' in expected) + rust)

    def test_affected_rust_checks_select_both_targets_once(self):
        cases = [
            ('src/download/queue.rs', 'download::queue::tests::cancelled_ready_'),
            ('src/download/runtime.rs', 'download::queue::tests::prestart_identity_loss_'),
            ('src/download/process_supervisor.rs', 'download::queue::tests::settlement_workspace_single_retry_'),
            ('src/control/cli.rs', 'control::cli::receipt_tests::'),
            ('src/app_update/service.rs', 'control::maintenance::receipt_tests::'),
            ('src/notes/export.rs', 'notes_window::export_tests::'),
            ('src/notes_window.rs', 'notes_window::export_tests::'),
            ('src/capture_editor/radial.rs', 'capture_editor::gesture_tests::'),
        ]
        with patch.object(sys, 'platform', 'win32'):
            for path, prefix in cases:
                with self.subTest(path=path):
                    commands = [cmd for cmd in pr_checks.checks({path}) if cmd[:2] == ['cargo', 'test']]
                    self.assertEqual(len(commands), 1)
                    self.assertTrue(any(arg.startswith(prefix) for arg in commands[0]))
                    self.assertIn('--locked', commands[0])
                    self.assertEqual('--features' in commands[0], prefix.startswith(('notes_', 'capture_')))
            combined = [cmd for cmd in pr_checks.checks({path for path, _ in cases}) if cmd[:2] == ['cargo', 'test']]
            self.assertEqual(len(combined), 1)
            self.assertIn('download_ui::tests::settlement_diagnostics_cannot_disable_a_live_cleanup', combined[0])
            self.assertIn('download_ui::tests::settlement_task_details_follow_visible_lost_jobs_not_retry_targets', combined[0])
            self.assertIn('--lib', combined[0])
            self.assertIn('--bin', combined[0])
            self.assertIn('screen-tools-fixture,notes-fixture', combined[0])

    def test_windows_selection_from_linux_scope(self):
        weibo = 'download::adapters::automatic::tests::ordinary_weibo_former_gallery_and_generic_have_one_native_attempt_without_retired_tools'
        pin = 'capture_pin::fast_tests::external_change_with_original_mtime_is_repaired_before_saving'
        damage = 'capture_pin::fast_tests::matching_file_stamp_cannot_hide_damage_in_the_last_pixel'
        pixels = 'cached_layers_preserve_the_surface_mask_rest_and_hidden_endpoints'
        for paths, names, targets in [
            ({'src/download/adapters/yt_dlp/route_tests.rs'}, {weibo}, {'--lib'}),
            ({'src/download/adapters/automatic.rs'}, {weibo}, {'--lib'}),
            ({'src/capture_pin/pixels.rs'}, {pin, damage}, {'--bin'}),
            ({'src/capture_pin/fast_tests.rs', 'tests/mascot_reveal.rs'}, {pin, damage, pixels}, {'--bin', '--test'}),
            *[({path}, {pixels}, {'--test'}) for path in ('src/mascot.rs', 'src/mascot_layers.rs',
                'tests/mascot_reveal.rs', 'assets/mascot/night-02-compact.svg', 'assets/mascot/light.svg')],
            *[({path}, {weibo, pin, damage, pixels}, {'--lib', '--bin', '--test'})
              for path in ('Cargo.lock', 'build_support/version.rs', '.cargo/config.toml')],
        ]:
            with self.subTest(paths=paths), patch.object(sys, 'platform', 'linux'):
                command, = [cmd for cmd in pr_checks.checks(paths, windows=True) if cmd[:2] == ['cargo', 'test']]
                self.assertEqual(set(command) & {'--lib', '--bin', '--test'}, targets)
                self.assertEqual(set(command[command.index('--exact') + 1:]) & {weibo, pin, damage, pixels}, names)
                self.assertEqual('mascot_reveal' in command, pixels in names)
        for path, enabled in [('docs/notes.md', False), ('site/public/ameow-logo.png', False),
                              ('tests/mascot_reveal.rs', True), ('src/main.rs', True)]:
            with (self.subTest(path=path), patch.object(sys, 'platform', 'linux'),
                  patch.object(sys, 'argv', ['pr_checks.py', '--ci-scope']),
                  patch.object(pr_checks, 'changed_paths', return_value={path}), patch('builtins.print') as output):
                self.assertEqual(pr_checks.main(), 0)
                output.assert_any_call('windows=' + str(enabled).lower())

    def test_release_graph_and_cache_ownership(self):
        import yaml
        workflows = pr_checks.ROOT / '.github/workflows'
        pr, release = [yaml.load((workflows / path).read_bytes(), Loader=yaml.BaseLoader)
                       for path in ('pr-checks.yml', 'rust.yml')]
        self.assertEqual(pr['concurrency']['cancel-in-progress'], 'true')
        self.assertEqual(pr['jobs']['checks']['if'], "needs.scope.outputs.windows == 'true'")
        self.assertEqual(list(release['on']), ['workflow_dispatch'])
        jobs = release['jobs']
        for job in ('aria2', 'check'):
            self.assertNotIn('needs', jobs[job])
        package = jobs['package']
        self.assertEqual(set(package['needs']), {'aria2', 'check'})
        download, = [step['with'] for step in package['steps'] if 'download-artifact' in step.get('uses', '')]
        self.assertIn('needs.aria2.outputs.artifact', download['artifact-ids'])
        self.assertNotIn('run-id', download)
        for token in ('needs.aria2.outputs.sha', 'needs.check.outputs.sha', 'GITHUB_SHA', 'Get-FileHash', '$pin.bytes'):
            self.assertIn(token, str(package))
        def cache(job):
            config, = [step['with'] for step in job['steps'] if 'rust-cache' in step.get('uses', '')]
            return config
        consumer, producer, delivery = map(cache, (pr['jobs']['checks'], jobs['check'], package))
        self.assertEqual(consumer['save-if'], 'false')
        self.assertIn('refs/heads/main', producer['save-if'])
        for key in ('shared-key', 'key'):
            self.assertEqual(consumer[key], producer[key])
        self.assertNotEqual(producer['shared-key'], delivery['shared-key'])

    def test_filtered_success_must_include_each_required_test(self):
        command = ['cargo', 'test', '--lib', '--', '--exact', 'case_one', 'case_two']
        for output, code in [('', 1), ('test case_one ... FAILED\ntest case_two ... ok\n', 1), ('test case_one ... ok\ntest case_two ... ignored\n', 1),
                             ('test case_one ... ok\ntest case_two ... ok\n', 0)]:
            with (
                self.subTest(output=output),
                patch.object(sys, 'argv', ['pr_checks.py']),
                patch.object(pr_checks, 'changed_paths', return_value=set()),
                patch.object(pr_checks, 'checks', return_value=[command]),
                patch.object(subprocess, 'run', return_value=subprocess.CompletedProcess(command, 0, output)),
                patch('builtins.print'),
            ):
                self.assertEqual(pr_checks.main(), code)

    def test_workflow_prepares_cargo_only_for_rust_or_license_checks(self):
        for path, expected in [('docs/cli.md', 'false'), ('src/notes_window.rs', 'true'),
                               ('scripts/test_compact_licenses.py', 'true')]:
            with (
                self.subTest(path=path),
                patch.object(sys, 'platform', 'win32'),
                patch.object(sys, 'argv', ['pr_checks.py', '--needs-rust']),
                patch.object(pr_checks, 'changed_paths', return_value={path}),
                patch.object(subprocess, 'run') as run,
                patch('builtins.print') as output,
            ):
                self.assertEqual(pr_checks.main(), 0)
                output.assert_called_once_with(expected)
                run.assert_not_called()

    def test_failure_reaches_the_caller(self):
        with (
            patch.object(sys, 'argv', ['pr_checks.py']),
            patch.object(pr_checks, 'changed_paths', return_value={'Cargo.lock'}),
            patch.object(subprocess, 'run', return_value=subprocess.CompletedProcess([], 7)) as run,
            patch('builtins.print'),
        ):
            self.assertEqual(pr_checks.main(), 7)
            run.assert_called_once()

    def test_light_routing_and_native_paths(self):
        for path in ['scripts/pr_checks.py', 'scripts/test_pr_checks.py', 'scripts/test_downloader_updates.py',
                     '.github/workflows/pr-checks.yml', '.github/workflows/downloader-updates.yml',
                     'assets/runtime-notices.md', 'distribution/macos-license-inputs.json',
                     'assets/test/yt-dlp-example-SHA2-256SUMS.sig']:
            with self.subTest(path=path), patch.object(sys, 'platform', 'win32'):
                self.assertTrue(pr_checks.downloader_change({path}))
                self.assertFalse(pr_checks.downloader_native({path}))
                if path.startswith(('scripts/', '.github/')):
                    self.assertFalse(any(cmd[0] == 'cargo' for cmd in pr_checks.checks({path})))
        for path in ['scripts/downloader_updates.py', 'assets/runtime-manifest.json',
                     'src/download/macos-runtime-manifest.json', 'src/download/adapters/yt_dlp/aria2.py',
                     'assets/yt-dlp-release-rsa-modulus.bin', 'src/download/release_signature.rs',
                     'src/download/runtime_archive_macos.rs', 'src/download/runtime_update_trust.rs']:
            with self.subTest(path=path), patch.object(sys, 'platform', 'linux'):
                self.assertTrue(pr_checks.downloader_native({path}))
                self.assertTrue(pr_checks.downloader_change({path}))

    def test_downloader_paths_select_unit_and_native_checks(self):
        for path in ['scripts/downloader_updates.py', 'scripts/test_downloader_updates.py',
                     'src/download/adapters/yt_dlp/aria2.py',
                     '.github/workflows/downloader-updates.yml', 'assets/runtime-manifest.json',
                     'src/download/macos-runtime-manifest.json', 'src/download/runtime_archive_windows.rs',
                     'assets/yt-dlp-release-rsa-modulus.bin', 'src/download/runtime_update_trust.rs']:
            with self.subTest(path=path):
                self.assertTrue(pr_checks.downloader_change({path}))
                self.assertTrue(any(command[-1] == 'scripts/test_downloader_updates.py'
                                    for command in pr_checks.checks({path})))
        for path in ['docs/notes.md', 'site/index.html', 'src/notes_window.rs']:
            self.assertFalse(pr_checks.downloader_change({path}))


if __name__ == '__main__':
    unittest.main()
