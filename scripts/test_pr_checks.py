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
            ({'openspec/specs/floating-notes/spec.md'}, {'specs'}),
            ({'openspec/changes/archive/old/tasks.md'}, {'specs'}),
            ({'Cargo.toml', 'openspec/config.yaml', 'docs/notes.md'}, {'receipt', 'licenses', 'specs'}),
            ({'.github/workflows/pr-checks.yml'}, {'receipt', 'licenses', 'specs', 'routing'}),
        ]
        for paths, expected in cases:
            with self.subTest(paths=paths):
                commands = list(pr_checks.checks(paths))
                arguments = [arg for command in commands for arg in command]
                markers = {'receipt': 'test_release_readiness.py', 'licenses': '--check-graph',
                           'specs': '--specs', 'routing': 'test_pr_checks.py'}
                self.assertEqual({key for key, marker in markers.items()
                                  if any(arg.endswith(marker) for arg in arguments)}, expected)
                self.assertEqual('fetch' in arguments, 'licenses' in expected)
                self.assertEqual(len(commands), len(expected) + 2 * ('licenses' in expected))

    def test_only_changed_active_changes_are_validated(self):
        with patch.object(pr_checks.Path, 'is_dir', return_value=True):
            commands = list(pr_checks.checks({'openspec/changes/sample/tasks.md',
                                              'openspec/changes/sample/proposal.md'}))
        self.assertEqual(len(commands), 2)
        self.assertIn('sample', commands[1])
        self.assertIn('--strict', commands[1])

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
