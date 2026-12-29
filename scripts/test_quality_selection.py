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
               '--plugin-dirs', plugins,
               '--simulate', '--load-info-json', info, '--dump-single-json']
    def check(mode, rows, expected, precise=False):
        info.write_text(json.dumps(dict(id='owned', title='owned', extractor='generic', extractor_key='Generic',
                                        webpage_url='https://example.invalid/owned', formats=rows)), encoding='utf-8')
        plugin = 'AmeowQuality:when=pre_process' + (';precise=yes' if precise else '')
        result = subprocess.run(command + ['--use-postprocessor', plugin] + arguments(mode),
                                cwd=root, env=env, capture_output=True, timeout=30)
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

    aac720 = video('known720', 1280, 720, 'mp4a.40.2')
    missing720 = dict(video('unknown720', 1280, 720, ''), abr=0, tbr=4000)
    missing4k = dict(video('unknown4k', 3840, 2160, ''), abr=0, vcodec='vp9')
    check('Highest', [aac720, missing720, missing4k], 'unknown4k')
    check(720, [aac720, missing720, missing4k], 'known720')
    check('Highest', [aac720, normal], 'normal')

    main = dict(video('main', 3840, 2160, 'mp4a.40.2'), vcodec='hvc1.1.6.L153.B0',
                dynamic_range='SDR', pix_fmt='yuv420p')
    vp9 = dict(hi, format_id='vp9', vcodec='vp9', tbr=18000)
    check('Highest', [normal, main, vp9], 'main')
    check(2160, [main, dict(hi, vcodec='avc1.6e0033')], 'main')
    check(2160, [main, dict(hi, dynamic_range='HDR10')], 'high')
    check(2160, [main, dict(hi, pix_fmt='yuv422p')], 'main')
    check(2160, [dict(main, fps=30), dict(hi, fps=60, acodec='')], 'high')
    check(2160, [main, dict(hi, width=4096, acodec='opus')], 'high')
    check(2160, [main, dict(hi, acodec='opus')], 'main')
    check(2160, [main, dict(hi, acodec='opus')], 'high', precise=True)
    lc = dict(audio, format_id='lc', acodec='mp4a.40.2', abr=128)
    opus = dict(audio, format_id='opus-track', acodec='opus', abr=192)
    check('Balanced', [silent, lc, opus], 'silent+lc')
    check('Balanced', [silent, lc, opus, dict(normal, vcodec='vp9')], 'normal')
    check('Balanced', [silent, dict(lc, audio_channels=2), dict(opus, audio_channels=6)], 'silent+opus-track')
    check('Highest', [silent, dict(lc, language='fr'), dict(opus, language='en', language_preference=10)], 'silent+opus-track')
    check(1080, [normal, dict(normal, format_id='he-aac', acodec='mp4a.40.5', tbr=5000)], 'normal')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(strict=True), Path(directory))
