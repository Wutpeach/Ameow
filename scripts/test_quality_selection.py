"""Offline regression: python -B scripts/test_quality_selection.py /path/to/yt-dlp[.exe]"""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ADAPTER = Path(__file__).resolve().parents[1] / 'src/download/adapters/yt_dlp'


def arguments(mode):
    source = (ADAPTER / 'selection.rs').read_text(encoding='utf-8')
    engine = (ADAPTER / 'mod.rs').read_text(encoding='utf-8')
    if isinstance(mode, int):
        expression = re.search(r'format!\("(bv\*[^"\n]*\{edge\}[^"\n]*)"', source)[1].format(edge=mode)
        order = re.search(r'args\[index\+1\]="([^"]+)"', source)[1]
    else:
        pattern = rf'Quality::{mode}\s*=>\s*"([^"]+)"'
        expression = re.search(pattern, source)[1]
        order = re.search(pattern, engine)[1]
    return ['--format', expression, '--format-sort', order, '--format-sort-force']


def video(name, width=None, height=None, audio='aac'):
    return dict(format_id=name, width=width, height=height, acodec=audio, vcodec='avc1',
                url=f'http://127.0.0.1:1/{name}.mp4', ext='mp4')


def run(executable, root):
    plugins = root / 'plugins'
    folder = plugins / 'ameow/yt_dlp_plugins/postprocessor'
    folder.mkdir(parents=True)
    shutil.copyfile(ADAPTER / 'quality.py', folder / 'ameow_quality.py')
    info = root / 'info.json'
    env = os.environ.copy()
    for key in ('HOME', 'TEMP', 'TMP', 'APPDATA', 'LOCALAPPDATA', 'USERPROFILE', 'XDG_CONFIG_HOME'):
        env[key] = str(root)
    version = subprocess.check_output([executable, '--ignore-config', '--no-plugin-dirs', '--version'],
                                      env=env, cwd=root, timeout=30).decode().strip()
    print('yt-dlp', version, flush=True)
    command = [executable, '--ignore-config', '--no-plugin-dirs', '--no-js-runtimes', '--no-cache-dir',
               '--no-playlist', '--proxy', 'http://127.0.0.1:1', '--abort-on-unavailable-fragments',
               '--plugin-dirs', plugins, '--use-postprocessor', 'AmeowQuality:when=pre_process',
               '--simulate', '--load-info-json', info, '--dump-single-json']
    def check(mode, rows, expected):
        info.write_text(json.dumps(dict(id='owned', title='owned', extractor='generic', extractor_key='Generic',
                                        webpage_url='https://example.invalid/owned', formats=rows)), encoding='utf-8')
        result = subprocess.run(command + arguments(mode), cwd=root, env=env, capture_output=True, timeout=30)
        if expected is None:
            assert result.returncode and b'Requested format is not available' in result.stderr, result.stderr
        else:
            assert result.returncode == 0, result.stderr
            data = json.loads(result.stdout)
            assert data['format_id'] == expected, (mode, expected, data['format_id'], data['formats'])
        print(mode, expected, 'OK', flush=True)

    hi = video('high', 3840, 2160)
    normal = video('normal', 1920, 1080)
    portrait = video('portrait', 1080, 1920)
    low = video('low', 480, 854)
    unknown = video('unknown')
    silent = video('silent', 1920, 1080, 'none')
    audio = dict(video('audio'), vcodec='none', ext='m4a')
    check('Balanced', [hi, normal, low], 'normal')
    check('Balanced', [video('over', 1081, 1920), portrait, low], 'portrait')
    check('Saver', [video('over', 854, 481), low], 'low')
    check('Saver', [video('landscape', 854, 480), normal], 'landscape')
    check('Highest', [normal, hi], 'high')
    for mode in ('Balanced', 'Saver'):
        check(mode, [unknown, hi], 'unknown')
        check(mode, [hi], None)
    check(480, [low, normal, unknown], 'low')
    check(1080, [portrait, hi], 'portrait')
    check(720, [unknown, hi, low], None)
    check('Balanced', [silent, low], 'low')
    check(1080, [silent, low], None)
    check('Balanced', [silent, audio, low], 'silent+audio')
    check(1080, [silent, audio], 'silent+audio')
    check('Balanced', [silent], 'silent')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(strict=True), Path(directory))
