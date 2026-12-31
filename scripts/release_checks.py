"""Run local pre-tag source checks serially, using the configured Cargo and npm caches."""
import argparse
import subprocess
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def checks(platform):
    yield ['cargo', 'check', '--locked', '--all-targets', '-j4']
    test = ['cargo', 'test', '--locked', '--no-fail-fast', '-j4']
    yield test
    dev = test + ['--features', 'dev-tools']
    yield dev + ['--lib', 'control::dev::tests']
    yield dev + ['--lib', 'inspection_']
    yield dev + ['--test', 'developer_cli']

    npm = ['npm.cmd' if platform == 'win32' else 'npm', '--prefix', 'browser-extension']
    yield npm + ['ci', '--prefer-offline', '--no-audit', '--no-fund']
    yield npm + ['run', 'build']
    yield npm + ['test']

    for script in (
        'scripts/test_release_checks.py',
        'scripts/test_pr_checks.py',
        'scripts/test_downloader_updates.py',
        'scripts/test_compact_licenses.py',
        'scripts/test_stage_offline.py',
        '.agents/skills/ameow-release-prep/scripts/test_release_readiness.py',
    ):
        yield [sys.executable, '-B', script]
    if platform == 'darwin':
        yield ['bash', '-n', 'scripts/package_macos.sh']


def run_checks(commands, platform):
    summary = []
    failures = 0
    dependencies_failed = False
    for command in commands:
        label = ' '.join(command)
        if dependencies_failed and command[0] in ('npm', 'npm.cmd'):
            summary.append(f'SKIP {label} (npm ci failed)')
            continue
        print('+', label, flush=True)
        try:
            if platform == 'win32':
                result = subprocess.run(command, cwd=ROOT, creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS)
            else:
                result = subprocess.run(['nice', '-n', '10', *command], cwd=ROOT)
            error = f'exit {result.returncode}' if result.returncode else None
        except OSError as exc:
            error = str(exc)
        if error:
            failures += 1
            summary.append(f'FAIL {label} ({error})')
            if 'ci' in command:
                dependencies_failed = True
        else:
            summary.append(f'PASS {label}')

    print(f'\nLocal source checks ({platform}): {failures} failed')
    print(*summary, sep='\n')
    if platform != 'darwin':
        print('SKIP package_macos.sh syntax (macOS only)')
    print('SKIP test_release_preparation.ps1 and test_windows_delivery.ps1 (require Windows package inputs and fixtures)')
    print('SKIP ignored runtime tests, packaging and native acceptance (separate runs)')
    return 1 if failures else 0


if __name__ == '__main__':
    argparse.ArgumentParser(description=__doc__).parse_args()
    sys.exit(run_checks(checks(sys.platform), sys.platform))
