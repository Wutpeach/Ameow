"""Run scoped pull request checks against the merge base and local edits."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
READINESS = '.agents/skills/ameow-release-prep/scripts'
sys.path.insert(0, str(ROOT / READINESS))
import check_release_readiness as receipts


def changed_paths(base):
    def paths(*args):
        output = subprocess.check_output(['git', *args], cwd=ROOT)
        return set(output.decode('utf-8', 'surrogateescape').split('\0')) - {''}

    return paths('diff', '--merge-base', '--no-renames', '--name-only', '-z', base, '--') | paths(
        'ls-files', '--others', '--exclude-standard', '-z')


def checks(paths):
    core = paths & {'scripts/pr_checks.py', 'scripts/test_pr_checks.py', '.github/workflows/pr-checks.yml'}
    if core:
        yield [sys.executable, '-B', 'scripts/test_pr_checks.py']
    if core or any(receipts.input_change(path) or path.startswith(READINESS + '/') for path in paths):
        yield [sys.executable, '-B', f'{READINESS}/test_release_readiness.py']
    materials = json.loads((ROOT / 'distribution/license-inputs.json').read_bytes())['materials']
    license_inputs = {item['source'] for item in materials} | {
        'Cargo.lock', 'Cargo.toml', 'rust-toolchain.toml', 'distribution/license-inputs.json',
        'scripts/compact_licenses.py', 'scripts/test_compact_licenses.py', '.gitattributes',
    }
    if core or paths & license_inputs or any(path.startswith((
            'distribution/notices/', 'vendor/accesskit_windows/', '.cargo/')) for path in paths):
        yield [sys.executable, '-B', 'scripts/test_compact_licenses.py']
        yield ['cargo', 'fetch', '--locked', '--target', receipts.WINDOWS]
        yield [sys.executable, '-B', 'scripts/compact_licenses.py', '--check-graph']
    if core or any(path.startswith('openspec/') for path in paths):
        yield from spec_checks(paths)


def spec_checks(paths):
    installed = shutil.which('openspec')
    cli = [installed] if installed else [shutil.which('npx') or 'npx', '--yes', '@fission-ai/openspec@2.0.0']
    flags = ['--strict', '--no-interactive']
    yield [*cli, 'validate', '--specs', *flags]
    changes = {path.split('/')[2] for path in paths if path.startswith('openspec/changes/')}
    for change in sorted(changes - {'archive'}):
        if not re.fullmatch('[a-zA-Z0-9][a-zA-Z0-9_-]*', change):
            raise ValueError(f'Unexpected OpenSpec change name: {change!r}')
        if (ROOT / 'openspec/changes' / change).is_dir():
            yield [*cli, 'validate', change, '--type', 'change', *flags]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', default='main')
    args = parser.parse_args()
    commands = list(checks(changed_paths(args.base)))
    if not commands:
        print('No affected checks.')
    for command in commands:
        print('+', *command, flush=True)
        result = subprocess.run(command, cwd=ROOT)
        if result.returncode:
            return result.returncode
    return 0


if __name__ == '__main__':
    sys.exit(main())
