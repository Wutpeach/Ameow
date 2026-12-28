"""Windows, repository root: python -B scripts/test_format_hops.py

Use the owned phase5 cache, offline extractor and synthetic source. No system proxy
changes. Each invocation keeps a new evidence directory, including failed cases.
"""
import contextlib
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading

ROOT = Path.cwd()
OUT = ROOT / 'evidence/phase5/hops'
WORK = 'http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4'
MEDIA = 'http://v.xhscdn.com/owned.mp4'
AUTH = 'http://www.xiaohongshu.com/owned.mp4'
SECOND = 'http://second.xhscdn.com/owned.mp4'
LAST = 'http://third.xhscdn.com/owned.mp4'
TEST = 'download::queue::tests::hop_tests::managed_format_hops'


def dump(path, data):
    path.write_text(json.dumps(data, indent=2), encoding='utf8')


def sha(data):
    return hashlib.sha256(data).hexdigest()


@contextlib.contextmanager
def listener(handler, role):
    with http.server.HTTPServer(('127.0.0.1', 0), handler) as server:
        server.role = role
        worker = threading.Thread(target=server.serve_forever, args=(0.05,))
        worker.start()
        try:
            yield server.server_port
        finally:
            server.shutdown()
            worker.join()


def exercise(folder, mode, case, runner, env, media, tools):
    folder.mkdir()
    events = []
    first = AUTH if mode == 'authorized' else MEDIA

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def reply(self, status, body=b'', target=None, mime='video/mp4'):
            self.send_response(status)
            if target:
                self.send_header('Location', target)
            self.send_header('Content-Type', mime)
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            role = self.server.role
            if role == 'origin':
                hop = self.path.removeprefix('/')
                via = self.headers.get('X-Owned-Forward', 'direct')
                if hop == 'owned.mp4':
                    hop = 'last'
            else:
                hop = {'http://comparison.example.org/video': 'input', WORK: 'page', first: 'first', SECOND: 'second', last: 'last'}.get(self.path, 'unexpected')
                via = role
            events.append(dict(role=role, via=via, hop=hop,
                               cookie='Cookie' in self.headers,
                               marker='OWNED_SYNTHETIC_ONLY' in str(self.headers),
                               authorization='Authorization' in self.headers or 'Proxy-Authorization' in self.headers))
            if hop not in ('page', 'first', 'second', 'last'):
                return self.reply(400)
            if role != 'origin':
                if hop == 'last' and case in ('fault', 'canary'):
                    return self.reply(407)
                # Never resolve the requested host. Forward only to our own listener.
                with contextlib.closing(http.client.HTTPConnection('127.0.0.1', origin, timeout=5)) as conn:
                    headers = {k: v for k, v in self.headers.items() if k.lower() in ('cookie', 'authorization')}
                    conn.request('GET', '/' + hop, headers={**headers, 'X-Owned-Forward': role})
                    r = conn.getresponse()
                    return self.reply(r.status, r.read(), r.getheader('Location'), r.getheader('Content-Type'))
            if hop == 'page':
                return self.reply(200, (folder / 'document.json').read_bytes(), mime='application/json')
            if hop == 'first':
                return self.reply(302, target=SECOND)
            if hop == 'second':
                return self.reply(307, target=last)
            self.reply(200, media)

    with listener(Handler, 'origin') as origin, listener(Handler, 'A') as a, listener(Handler, 'B') as b:
        last = f'http://127.0.0.1:{origin}/owned.mp4' if case == 'canary' else LAST
        params = dict(HOP_MODE=mode, HOP_CASE=case, HOP_A=str(a), HOP_B=str(b), HOP_OUT=str(folder))
        try:
            with (folder / 'test.log').open('wb') as log:
                proc = subprocess.run([runner, '--ignored', '--exact', TEST, '--test-threads=1'],
                                      env={**env, **params}, stdout=log, stderr=subprocess.STDOUT, timeout=125)
        finally:
            dump(folder / 'hits.json', events)
    if proc.returncode or not (folder / 'queue.json').exists():
        raise RuntimeError('queue harness failed: ' + str(folder))
    row = json.loads((folder / 'queue.json').read_text())
    saved = folder / 'saved.mp4'
    checks = {}
    if saved.exists():
        args = ['-v', 'error', '-protocol_whitelist', 'file,pipe']
        streams = json.loads(subprocess.check_output([tools / 'ffprobe.exe', *args, '-show_entries',
            'stream=codec_name,codec_type,width,height', '-of', 'json', saved]))['streams']
        decode = subprocess.run([tools / 'ffmpeg.exe', *args, '-xerror', '-i', saved, '-map', '0:v:0',
                                 '-map', '0:a:0', '-f', 'null', '-']).returncode
        row.update(streams=streams, full_decode=decode == 0)
        checks['media'] = (decode == 0 and sha(saved.read_bytes()) == sha(media) == row['sha256'].lower()
                           and any(s.get('width') == 1280 and s.get('height') == 720 for s in streams)
                           and any(s['codec_type'] == 'audio' for s in streams))
    proxies = [e for e in events if e['role'] != 'origin']
    origins = [e for e in events if e['role'] == 'origin']
    def chain(entries):
        return [(e['hop'], e['via']) for e in entries]
    prefix = ([('page', 'A')] if mode == 'anonymous' else []) + [('first', 'A'), ('second', 'A')]
    blocked = case in ('deny', 'canary') and mode == 'current'
    expected = prefix if blocked else prefix + [('last', 'B' if case == 'switch' and mode == 'current' else 'A')]
    deliver = not blocked and case not in ('fault', 'canary')
    origin_expected = expected if deliver else prefix
    if mode == 'authorized':
        # Generic resolution and authenticated transfer both open the canonical URL.
        # Keep the full observed request budget separate from the formats experiment.
        expected = (prefix + [('last', 'A')] * 2) * 2 + [('last', 'A')]
        origin_expected = expected
    if mode == 'formats' and case in ('fault', 'canary'):
        # Native re-extraction after 407: the proxy rejects the synthetic input (400).
        expected = expected + [('input', 'A')]
    checks.update(proxy_chain=chain(proxies) == expected,
                  origin_chain=chain(origins) == origin_expected,
                  no_direct=all(e['via'] != 'direct' for e in events),
                  delivery=row['success'] == saved.exists() == deliver,
                  credentials=all(not e['authorization'] and e['cookie'] == e['marker'] ==
                                  (mode == 'authorized' and e['hop'] == 'first') for e in events))
    row.update(case=case, mode=mode, proxies=chain(proxies), origins=chain(origins), checks=checks,
               direct_hits=sum(e['via'] == 'direct' for e in origins),
               input_reopens=sum(e['hop'] == 'input' for e in proxies),
               target_hits=sum(e['hop'] == 'last' for e in origins))
    dump(folder / 'receipt.json', row)
    print(mode, case, row['proxies'], row['target_hits'], row['success'], row['code'],
          [k for k, v in checks.items() if not v], flush=True)
    return row


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix='run-', dir=OUT))
    print(run, flush=True)
    config = json.loads((ROOT / 'evidence/phase5/converge/final/queue-lead.json').read_text())
    env = {**os.environ, **{k: v for k, v in config['env'].items() if k != 'AMEOW_MANAGED_EVIDENCE_ROOT'}}
    media = Path(env['AMEOW_TEST_MEDIA']).read_bytes()
    tools, = Path(env['AMEOW_RUNTIME_TEST_ROOT']).glob('runtime-*')
    if sha(media) != '43e34c8cdceec63f5d953b60ea3162e66fa0e969b846ca7c02ca245da4325c4f':
        raise ValueError('unexpected media')
    cmd = ['cargo', 'test', '--locked', '--offline', '--features', 'dev-tools',
           '--lib', '--jobs', '4', '--no-run', '--message-format=json']
    build = subprocess.run(cmd, env={**env, 'CARGO_TARGET_DIR': str(OUT / 'artifacts')},
                           stdout=subprocess.PIPE, creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS, check=True)
    runner, = [r['executable'] for r in map(json.loads, build.stdout.splitlines())
               if r.get('executable') and r['target']['name'] == 'ameow_next']
    dump(run / 'identity.json', dict(runner=sha(Path(runner).read_bytes()), media=sha(media),
         tools={p.name: sha(p.read_bytes()) for p in tools.glob('*.exe')},
         extractor=env['AMEOW_TEST_EXTRACTOR_SHA256'], build=cmd))
    cases = [(mode, case) for case in ('allow', 'switch', 'deny', 'fault', 'canary')
             for mode in ('current', 'formats')] + [('anonymous', 'allow'), ('authorized', 'allow')]
    if sys.argv[1:]:
        cases = [(m, c) for m, c in cases if f'{c}-{m}' in sys.argv[1:]]
        if len(cases) != len(sys.argv) - 1:
            raise ValueError('unknown or duplicate case-mode')
    rows = []
    for mode, case in cases:
        rows.append(exercise(run / f'{case}-{mode}', mode, case, runner, env, media, tools))
        dump(run / 'results.json', rows)
    # Compare observed policy outcomes separately from characterization assertions.
    by_case = {(r['case'], r['mode']): r for r in rows}
    comparison = {}
    for case, mode in by_case:
        if mode == 'formats' and (case, 'current') in by_case:
            left, right = by_case[case, 'current'], by_case[case, mode]
            comparison[case] = {field: left[field] == right[field] for field in
                                ('proxies', 'origins', 'target_hits', 'direct_hits', 'success', 'sha256')}
    dump(run / 'equivalence.json', comparison)
    print('Differences:', {c: [k for k, v in fields.items() if not v] for c, fields in comparison.items()})
    # Characterization: detect changes to either the control or the known counterexamples.
    if not all(all(r['checks'].values()) for r in rows):
        raise SystemExit('Unexpected observations. Inspect receipts before changing expectations.')


if __name__ == '__main__':
    main()
