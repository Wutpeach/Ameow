import io
import subprocess
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch

import release_checks as release


class ReleaseChecks(unittest.TestCase):
    def test_two_failures_are_reported_and_clean_rerun_recovers(self):
        commands = [['first'], ['second'], ['third']]
        ok = subprocess.CompletedProcess([], 0)
        failed = subprocess.CompletedProcess([], 7)
        output = io.StringIO()
        with patch('subprocess.run', side_effect=[failed, FileNotFoundError('missing'), ok, ok, ok, ok]) as run:
            with redirect_stdout(output):
                self.assertEqual(release.run_checks(commands, 'darwin'), 1)
            self.assertIn('FAIL first (exit 7)', output.getvalue())
            self.assertIn('FAIL second (missing)', output.getvalue())
            self.assertIn('PASS third', output.getvalue())
            run.assert_called_with(['nice', '-n', '10', 'third'], cwd=release.ROOT)
            with redirect_stdout(io.StringIO()):
                self.assertEqual(release.run_checks(commands, 'darwin'), 0)

    def test_failed_install_skips_only_extension_dependents(self):
        commands = list(release.checks('win32'))
        self.assertIn(['cargo', 'test', '--locked', '--no-fail-fast', '-j4'], commands)
        self.assertEqual(sum('--features' in cmd for cmd in commands), 3)
        output = io.StringIO()
        with patch.object(subprocess, 'BELOW_NORMAL_PRIORITY_CLASS', 16384, create=True), \
                patch('subprocess.run', side_effect=lambda cmd, **kw: subprocess.CompletedProcess(cmd, int('ci' in cmd))) as run, \
                redirect_stdout(output):
            self.assertEqual(release.run_checks(commands, 'win32'), 1)
        self.assertEqual(output.getvalue().count('SKIP npm.cmd'), 2)
        run.assert_called_with(commands[-1], cwd=release.ROOT, creationflags=16384)


if __name__ == '__main__':
    unittest.main()
