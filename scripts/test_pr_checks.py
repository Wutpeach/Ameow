import subprocess
import sys
import unittest
from unittest.mock import patch

import pr_checks


class PullRequestChecks(unittest.TestCase):
    def test_paths_select_only_affected_checks(self):
        cases = [
            ({'docs/notes.md', 'site/index.html'}, set()),
            ({'distribution/legacy-windows-0.5.1.json'}, {'receipt'}),
            ({'src/main.rs'}, {'receipt'}),
            ({'scripts/compact_licenses.py'}, {'licenses'}),
            ({'Cargo.lock'}, {'receipt', 'licenses'}),
            ({'Cargo.toml', 'docs/notes.md'}, {'receipt', 'licenses'}),
            ({'.github/workflows/pr-checks.yml'}, {'receipt', 'licenses', 'routing'}),
        ]
        for paths, expected in cases:
            with self.subTest(paths=paths):
                commands = list(pr_checks.checks(paths))
                arguments = [arg for command in commands for arg in command]
                markers = {'receipt': 'test_release_readiness.py', 'licenses': '--check-graph',
                           'routing': 'test_pr_checks.py'}
                self.assertEqual({key for key, marker in markers.items()
                                  if any(arg.endswith(marker) for arg in arguments)}, expected)
                self.assertEqual('fetch' in arguments, 'licenses' in expected)
                self.assertEqual(len(commands), len(expected) + 2 * ('licenses' in expected))

    def test_failure_reaches_the_caller(self):
        with (
            patch.object(sys, 'argv', ['pr_checks.py']),
            patch.object(pr_checks, 'changed_paths', return_value={'Cargo.lock'}),
            patch.object(subprocess, 'run', return_value=subprocess.CompletedProcess([], 7)) as run,
            patch('builtins.print'),
        ):
            self.assertEqual(pr_checks.main(), 7)
            run.assert_called_once()


if __name__ == '__main__':
    unittest.main()
