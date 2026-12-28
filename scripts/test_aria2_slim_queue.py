"""Windows: one ignored dev-tools libtest, one isolated proxy, no build or internet.

python -B scripts/test_aria2_slim_queue.py --runner PATH --rig PATH --out PATH \
    --zip PATH --zip-sha256 HEX --exe-sha256 HEX --case range

Repeat separately for upgrade, rollback, corrupt, missing, rate and cancel.
Every case performs first installation and a fresh cache-only open. The rate
case submits two independent pages against one shared queue bandwidth limit.
"""
import argparse
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import threading
import time
import zipfile

from test_lean_transport import ProcessSampler, digest, dump, listener

ROOT = Path(__file__).resolve().parents[1]
TEST = 'download::queue::tests::hop_tests::aria2_slim::managed_queue'
MEDIA = '6ee6d82e3f15463937ebcc6ab6805ec4a08a33d7612135de1d66b18431e99d64'
OLD = 'be2099c214f63a3cb4954b09a0becd6e2e34660b886d4c898d260febfe9d70c2'
ENGINE = 'd31440e11b6c086695ffc2e60561dafc95082766ad36d8ee3ee63ec2c63f2329'
ORIGIN = 'http://owned.example.invalid'
CASES = ('range', 'upgrade', 'rollback', 'corrupt', 'missing', 'rate', 'cancel')


def check_copy(source, target, expected):
    # With a long handoff root the deepest _internal entries exceed MAX_PATH.
    if len(str(target)) >= 248 and not str(target).startswith('\\\\'):
        target = Path('\\\\?\\' + str(target))
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    if digest(target) != expected.lower():
        raise ValueError(f'untrusted fixture: {source}')


def prepare(args, folder):
    archive = folder / 'candidate.zip'
    check_copy(args.zip, archive, args.zip_sha256)
    with zipfile.ZipFile(archive) as package:
        member, = [f for f in package.infolist() if f.filename.split('/')[-1] == 'aria2c.exe']
        with package.open(member) as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != args.exe_sha256.lower():
                raise ValueError('untrusted candidate executable')
    if args.case in ('upgrade', 'rollback'):
        check_copy(args.rig / 'official/aria2c.exe', folder / 'official.exe', OLD)
    manifest = json.loads((ROOT / 'assets/runtime-manifest.json').read_text(encoding='utf8'))
    manifest['components'] = [c for c in manifest['components'] if c['name'] in ('yt-dlp', 'ffmpeg')]
    marker = json.dumps(manifest, separators=(',', ':'), ensure_ascii=False).encode()
    tools = folder / 'cache' / ('runtime-' + hashlib.sha256(marker).hexdigest().upper())
    for component in manifest['components']:
        src = args.rig / ('runtime' if component['name'] == 'yt-dlp' else 'ffmpeg')
        for file in component['files']:
            check_copy(src / file['name'], tools / file['name'], file['sha256'])
    (tools / 'complete.json').write_bytes(marker)
    if digest(tools / 'yt-dlp.exe') != ENGINE:
        raise ValueError('expected #183 directory build')
    payload = (args.rig / 'sample.mp4').read_bytes()
    if hashlib.sha256(payload).hexdigest() != MEDIA:
        raise ValueError('untrusted media')
    env = {k.upper(): v for k, v in os.environ.items() if k.upper() in (
        'SYSTEMROOT', 'WINDIR', 'SYSTEMDRIVE', 'COMSPEC', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE')}
    env['PATH'] = os.path.join(env['SYSTEMROOT'], 'System32')
    for key in ('TEMP', 'TMP', 'HOME', 'USERPROFILE', 'LOCALAPPDATA', 'APPDATA'):
        path = folder / key.lower()
        path.mkdir(exist_ok=True)
        env[key] = str(path)
    env.update(HTTP_PROXY='http://127.0.0.1:1', HTTPS_PROXY='http://127.0.0.1:1',
               ALL_PROXY='http://127.0.0.1:1', NO_PROXY='', SLIM_OUT=str(folder), SLIM_CASE=args.case,
               SLIM_ZIP_SHA=args.zip_sha256.upper(), SLIM_MEMBER=member.filename,
               SLIM_EXE_SHA=args.exe_sha256.upper(), SLIM_BYTES=str(member.file_size),
               AMEOW_PROCESS_EVIDENCE_ROOT=str(folder / 'process-evidence'))
    dump(folder / 'inputs.json', dict(case=args.case, runner=digest(args.runner), zip=env['SLIM_ZIP_SHA'],
         exe=env['SLIM_EXE_SHA'], member=member.filename, media=MEDIA, engine=ENGINE, old=OLD))
    return env, payload, tools


def handler(payload, events):
    # A real Generic extractor reads one HTML5 video. No injected metadata.
    started = time.monotonic()
    class Proxy(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_HEAD(self):
            self.do_GET()

        def do_GET(self):
            row = dict(ms=int((time.monotonic() - started) * 1000), path=self.path,
                       method=self.command, referer=self.headers.get('Referer'),
                       ua=self.headers.get('User-Agent'), range=self.headers.get('Range'),
                       credentials=any(k in self.headers for k in ('Authorization', 'Proxy-Authorization', 'Cookie')),
                       sent=0, closed=False)
            events.append(row)
            match = re.fullmatch(re.escape(ORIGIN) + r'/(page|media)-([01])(\.mp4)?', self.path)
            if not match or row['credentials'] or not row['ua']:
                return self.send_error(403)
            kind, index, _ = match.groups()
            if kind == 'page':
                body = (f'<html><head><title>Owned {index}</title></head><body>'
                        f'<video controls src="{ORIGIN}/media-{index}.mp4"></video></body></html>').encode()
                self.send_response(200)
                self.send_header('Content-Type', 'text/html; charset=utf-8')
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                if self.command != 'HEAD':
                    self.wfile.write(body)
                return
            if row['referer'] != f'{ORIGIN}/page-{index}':
                return self.send_error(403)
            size = len(payload)
            span = re.fullmatch(r'bytes=(\d+)-(\d*)', row['range'] or '')
            lo = int(span[1]) if span else 0
            hi = min(size - 1, int(span[2])) if span and span[2] else size - 1
            if lo > hi or (row['range'] and not span):
                return self.send_error(416)
            row.update(offset=lo, status=206 if span else 200)
            self.send_response(row['status'])
            self.send_header('Content-Type', 'video/mp4')
            self.send_header('Accept-Ranges', 'bytes')
            self.send_header('Content-Length', str(hi - lo + 1))
            if span:
                self.send_header('Content-Range', f'bytes {lo}-{hi}/{size}')
            self.end_headers()
            try:
                if self.command == 'HEAD':
                    return
                for offset in range(lo, hi + 1, 65536):
                    chunk = memoryview(payload)[offset:min(offset + 65536, hi + 1)]
                    self.wfile.write(chunk)
                    row['sent'] += len(chunk)
                    time.sleep(0.009)
            except OSError as error:
                row['disconnect'] = type(error).__name__
            finally:
                row.update(closed=True, end_ms=int((time.monotonic() - started) * 1000))
    return Proxy


class TransferSampler(ProcessSampler):
    @staticmethod
    def command_line(handle):
        # Ignore probes, including aria2c -v. Store only the inherited classification.
        command = ProcessSampler.command_line(handle)
        if '--load-info-json' in command or '--summary-interval=1' in command:
            return command
        return ''


def verify(folder, args, tools, env, events, processes, size):
    queue = json.loads((folder / 'queue.json').read_text(encoding='utf8'))
    runtime = json.loads((folder / 'runtime.json').read_text(encoding='utf8'))
    jobs = queue['jobs']
    native = args.case in ('corrupt', 'missing')
    expected = None if native else OLD if args.case == 'rollback' else args.exe_sha256.lower()
    media = [e for e in events if e['sent']]
    checks = dict(
        stopped=queue['stopped'],
        selected=runtime['selected_sha'] == (expected.upper() if expected else None),
        no_credentials=all(not e['credentials'] for e in events),
        closed=bool(media) and all(e['closed'] for e in media),
        headers=bool(media) and all(e['referer'] and e['ua'] for e in media),
        tools_exited=all(p.get('alive_after_runner') is False for p in processes
                         if p['name'].lower() in ('aria2c.exe', 'yt-dlp.exe', 'ffprobe.exe', 'ffmpeg.exe')),
    )
    for name, sha in [('yt-dlp.exe', ENGINE), ('aria2c.exe', expected)]:
        used = [p for p in processes if p['name'].lower() == name and p['transfer_invocation']]
        for p in used:
            path = Path(p['path']).resolve()
            if path.is_relative_to(folder / 'cache') and path.is_file():
                p['sha256'] = digest(path)
        checks[name] = (len(used) == len(jobs) and all(p.get('sha256') == sha for p in used)) if sha else not used
        if name == 'yt-dlp.exe':
            checks['production_load_info'] = all(p['load_info_json'] for p in used)
    dump(folder / 'processes.json', processes)
    intervals = []
    for i, job in enumerate(jobs):
        hits = [e for e in media if e['path'] == f'{ORIGIN}/media-{i}.mp4']
        checks[f'media_{i}'] = bool(hits)
        if not native:
            checks[f'range_{i}'] = any(e['offset'] > 0 and e['status'] == 206 for e in hits)
        samples = [s for s in queue['samples'] if s['job'] == job['job'] and s['phase'] == 'Downloading'
                   and 0 < s['bytes'] < size]
        checks[f'progress_{i}'] = bool(samples)
        if samples:
            intervals.append((samples[0]['ms'], samples[-1]['ms']))
        if args.case == 'cancel':
            checks['cancel'] = queue['cancel'] and not job['delivered'] and any(e.get('disconnect') for e in hits)
            continue
        saved = Path(job['delivered']['path']).resolve()
        if not saved.parent.samefile(folder / 'state'):
            raise ValueError('unexpected delivery location')
        checks[f'media_sha_{i}'] = digest(saved) == MEDIA == job['delivered']['sha256'].lower()
        with (folder / f'decode-{i}.log').open('wb') as log:
            decode = subprocess.run([tools / 'ffmpeg.exe', '-nostdin', '-v', 'error', '-xerror',
                '-protocol_whitelist', 'file,pipe', '-i', saved, '-map', '0:v:0', '-map', '0:a:0',
                '-f', 'null', '-'], env=env, cwd=folder, timeout=90, stdout=log, stderr=subprocess.STDOUT)
        checks[f'decode_{i}'] = decode.returncode == 0
    if args.case == 'rate':
        checks['overlap'] = len(intervals) == 2 and max(a for a, b in intervals) < min(b for a, b in intervals)
        # Use proxy body times so startup/processing cannot mask two independent limits.
        elapsed = max((e.get('end_ms', 0) for e in media), default=0) - min((e['ms'] for e in media), default=0)
        checks['shared_limit'] = elapsed >= 1000 * (2 * size / queue['limit'] - 2)
    residue = [str(p.relative_to(folder)) for p in folder.rglob('*') if p.is_file()
               and (p.name.endswith(('.part', '.aria2', '.ytdl')) or
                    (args.case == 'cancel' and p.suffix.lower() in ('.mp4', '.mkv', '.webm')))]
    checks['clean'] = not residue
    return dict(checks=checks, residue=residue, progress_ms=intervals)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('runner', 'rig', 'out', 'zip'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--zip-sha256', required=True)
    parser.add_argument('--exe-sha256', required=True)
    parser.add_argument('--case', choices=CASES, required=True)
    args = parser.parse_args()
    args.runner = args.runner.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(prefix='slim-', dir=args.out.resolve()))
    print(folder, flush=True)
    env, payload, tools = prepare(args, folder)
    events = []
    with listener(handler(payload, events), 'owned') as port, (folder / 'test.log').open('wb') as log:
        env['SLIM_PROXY'] = str(port)
        proc = subprocess.Popen([args.runner, '--ignored', '--exact', TEST, '--nocapture', '--test-threads=1'],
                                env=env, cwd=folder, stdout=log, stderr=subprocess.STDOUT)
        sampler = TransferSampler(proc.pid, folder)
        try:
            code = proc.wait(timeout=210)
        except subprocess.TimeoutExpired:
            subprocess.run(['taskkill', '/PID', str(proc.pid), '/T', '/F'], capture_output=True)
            code = proc.wait(timeout=10)
        finally:
            processes = sampler.stop()
            dump(folder / 'processes.json', processes)
        until = time.monotonic() + 4
        while any('offset' in e and not e['closed'] for e in events) and time.monotonic() < until:
            time.sleep(0.02)
    dump(folder / 'hits.json', events)
    if code or sampler.error or not (folder / 'queue.json').exists():
        raise SystemExit(f'queue test failed ({code}, sampler={sampler.error}); see {folder}/test.log')
    result = verify(folder, args, tools, env, events, processes, len(payload))
    dump(folder / 'receipt.json', result)
    failed = [key for key, passed in result['checks'].items() if not passed]
    if failed:
        raise SystemExit(f'failed {failed} in {folder}')
    print('PASS', args.case, folder)


if __name__ == '__main__':
    main()
