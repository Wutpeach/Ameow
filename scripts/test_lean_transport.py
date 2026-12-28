"""One controlled regression of the production current-page yt-dlp command.

python -B scripts/test_lean_transport.py --runner <Lead-built runner> --mode current --case range
current includes optional aria2; native excludes it. Both use genuine pinned
yt-dlp --load-info-json. No builds, retry/matrix loop, metadata injection or
redirect forwarding. Frozen inputs are read-only and copied to each fresh run.
"""
import argparse
import contextlib
import ctypes
from ctypes import wintypes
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

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'evidence/phase5/managed-media/transport'
FROZEN = ROOT / 'evidence/phase5/lean/transport/assets'
FIRST = 'http://v.xhscdn.com/owned.mp4'
AUTH = 'http://www.xiaohongshu.com/owned.mp4'
SECOND = 'http://second.xhscdn.com/owned.mp4'
LAST = 'http://third.xhscdn.com/owned.mp4'
TEST = 'download::queue::tests::hop_tests::managed_media_transport'
ARIA_SHA = 'be2099c214f63a3cb4954b09a0becd6e2e34660b886d4c898d260febfe9d70c2'
MEDIA_SHA = '6ee6d82e3f15463937ebcc6ab6805ec4a08a33d7612135de1d66b18431e99d64'
PINNED = {
    'yt-dlp.exe': '622ed48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c',
    'aria2c.exe': ARIA_SHA,
    'ffmpeg.exe': '3256173f3f8bffd7df12227c68adf68025edb1832273a9530688a7bb1ed8edec',
    'ffprobe.exe': 'f0d36ecbbdd3bcfac3efa078c96c7271c2e68b3810595552ac3b7f17e9a65c52',
    'ameow-extractor.exe': '0050afce95ae0194c00c301acfbbbb2e5a65feb66251a74b4875b4868139077a',
    'source63.mp4': MEDIA_SHA,
}
CASES = ('range', 'no-range', 'headers', 'credentials', 'proxy-fault', 'canary', 'rate', 'cancel', 'stop')


def digest(path):
    with Path(path).open('rb') as src:
        return hashlib.file_digest(src, 'sha256').hexdigest()


def dump(path, data):
    path.write_text(json.dumps(data, indent=2), encoding='utf8')


def prepare(run, mode):
    assets = run / 'assets'
    cache = assets / 'runtime'
    cache.mkdir(parents=True)
    sources = {}

    def copy(source, target, expected=None):
        value = digest(source)
        if expected and value != expected:
            raise ValueError('untrusted frozen input: ' + str(source))
        sources[str(source)] = value
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        if digest(target) != value:
            raise ValueError('copy mismatch: ' + str(target))

    engine, = (FROZEN / 'runtime').glob('runtime-*/yt-dlp.exe')
    tools = cache / engine.parent.name
    for name in ('yt-dlp.exe', 'ffmpeg.exe', 'ffprobe.exe'):
        copy(engine.with_name(name), tools / name, PINNED[name])
    copy(engine.with_name('complete.json'), tools / 'complete.json')
    if mode == 'current':
        aria, = (FROZEN / 'runtime').glob('runtime-*/aria2c.exe')
        destination = cache / aria.parent.name
        copy(aria, destination / 'aria2c.exe', ARIA_SHA)
        copy(aria.with_name('complete.json'), destination / 'complete.json')
    extractor = assets / 'ameow-extractor.exe'
    media = assets / 'source63.mp4'
    copy(FROZEN / extractor.name, extractor, PINNED[extractor.name])
    copy(FROZEN / media.name, media, MEDIA_SHA)
    if media.stat().st_size != 66273417:
        raise ValueError('expected exact shared 63 MiB synthetic media')
    env = dict(AMEOW_RUNTIME_TEST_ROOT=str(cache), AMEOW_TEST_MEDIA=str(media),
               AMEOW_TEST_EXTRACTOR=str(extractor), AMEOW_TEST_EXTRACTOR_SHA256=PINNED[extractor.name])
    identity = dict(media_sha256=MEDIA_SHA, media_bytes=media.stat().st_size, pinned=PINNED, frozen_inputs=sources)
    return env, tools, media, identity


def isolated_env(folder):
    env = {k: v for k, v in os.environ.items() if not k.lower().endswith('_proxy')
           and not k.startswith(('AMEOW_', 'HOP_', 'LEAN_', 'MEDIA_'))}
    for key, name in [('HOME', 'home'), ('USERPROFILE', 'home'), ('APPDATA', 'appdata'),
                      ('LOCALAPPDATA', 'localappdata'), ('TEMP', 'temp'), ('TMP', 'temp')]:
        path = folder / name
        path.mkdir(exist_ok=True)
        env[key] = str(path)
    # This deliberately cannot resolve or connect outside our listeners.
    env.update(HTTP_PROXY='http://127.0.0.1:1', HTTPS_PROXY='http://127.0.0.1:1',
               ALL_PROXY='http://127.0.0.1:1', NO_PROXY='')
    # The pre-existing tiny fixture compiler must not resolve relative to our fake HOME.
    sysroot = subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip()
    env['RUSTC'] = str(Path(sysroot) / 'bin/rustc.exe')
    return env


@contextlib.contextmanager
def listener(handler, role):
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler)
    server.daemon_threads = True
    server.role = role
    worker = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
    worker.start()
    try:
        yield server.server_port
    finally:
        server.shutdown()
        server.server_close()
        worker.join()


class ProcessSampler:
    """Observe real descendant executable identities without WMI or third-party packages."""
    def __init__(self, pid, folder):
        self.pid = pid
        self.folder = folder
        self.done = threading.Event()
        self.events = {}
        self.handles = {}
        self.error = None
        self.thread = threading.Thread(target=self.sample, daemon=True)
        self.thread.start()

    def sample(self):
        try:
            self.observe()
        except Exception as error:
            self.error = repr(error)

    def observe(self):
        kernel = ctypes.WinDLL('kernel32', use_last_error=True)
        class Entry(ctypes.Structure):
            _fields_ = [('size', wintypes.DWORD), ('usage', wintypes.DWORD), ('pid', wintypes.DWORD),
                        ('heap', ctypes.c_size_t), ('module', wintypes.DWORD), ('threads', wintypes.DWORD),
                        ('parent', wintypes.DWORD), ('priority', wintypes.LONG), ('flags', wintypes.DWORD),
                        ('name', wintypes.WCHAR * 260)]
        kernel.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel.OpenProcess.restype = wintypes.HANDLE
        kernel.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(Entry)]
        kernel.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(Entry)]
        owned = {self.pid}
        while not self.done.is_set():
            snap = kernel.CreateToolhelp32Snapshot(2, 0)
            if snap == ctypes.c_void_p(-1).value:
                raise OSError('cannot observe owned child processes')
            entries = []
            entry = Entry()
            entry.size = ctypes.sizeof(entry)
            ok = kernel.Process32FirstW(snap, ctypes.byref(entry))
            while ok:
                entries.append((entry.pid, entry.parent, entry.name))
                ok = kernel.Process32NextW(snap, ctypes.byref(entry))
            kernel.CloseHandle(snap)
            for _ in range(4):
                for pid, parent, name in entries:
                    if parent in owned and pid not in owned:
                        owned.add(pid)
                        path = command = ''
                        handle = kernel.OpenProcess(0x101000, False, pid)
                        if handle:
                            buffer = ctypes.create_unicode_buffer(32768)
                            length = wintypes.DWORD(len(buffer))
                            if kernel.QueryFullProcessImageNameW(handle, 0, buffer, ctypes.byref(length)):
                                path = buffer.value
                            if name.lower() in PINNED:
                                command = self.command_line(handle)
                            self.handles[pid] = handle
                        info = load_info_path(command, self.folder)
                        self.events[pid] = dict(pid=pid, parent=parent, name=name, path=path,
                            load_info_json=info is not None,
                            info_relative=str(Path(info).relative_to(self.folder)) if info else None,
                            transfer_invocation=bool(command) and '--version' not in command)
                        if not handle:
                            # A vanished PID is exited; access/query errors remain unproven.
                            self.events[pid]['alive_after_runner'] = False if ctypes.get_last_error() in (87, 1168) else None
            self.done.wait(0.008)

    def stop(self):
        self.done.set()
        self.thread.join()
        kernel = ctypes.WinDLL('kernel32')
        kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        for pid, handle in self.handles.items():
            result = kernel.WaitForSingleObject(handle, 0)
            self.events[pid]['alive_after_runner'] = False if result == 0 else True if result == 258 else None
            kernel.CloseHandle(handle)
        return list(self.events.values())

    @staticmethod
    def command_line(handle):
        class UnicodeString(ctypes.Structure):
            _fields_ = [('length', wintypes.WORD), ('maximum', wintypes.WORD), ('buffer', ctypes.c_void_p)]
        query = ctypes.WinDLL('ntdll').NtQueryInformationProcess
        query.argtypes = [wintypes.HANDLE, wintypes.ULONG, ctypes.c_void_p, wintypes.ULONG, ctypes.POINTER(wintypes.ULONG)]
        query.restype = wintypes.LONG
        length = wintypes.ULONG()
        query(handle, 60, None, 0, ctypes.byref(length))
        if not ctypes.sizeof(UnicodeString) <= length.value <= 131072:
            return ''
        buffer = ctypes.create_string_buffer(length.value)
        if query(handle, 60, buffer, length.value, ctypes.byref(length)) != 0:
            return ''
        value = UnicodeString.from_buffer(buffer)
        begin = ctypes.addressof(buffer)
        if not value.buffer or value.buffer < begin or value.buffer + value.length > begin + len(buffer):
            return ''
        return ctypes.wstring_at(value.buffer, value.length // 2)


def load_info_path(command, folder):
    match = re.search(r'(?:"--load-info-json"|--load-info-json)(?:=|\s+)(?:"([^"]+)"|(\S+))', command)
    if not match:
        return None
    path = Path((match[1] or match[2]).removeprefix('\\\\?\\'))
    try:
        relative = path.relative_to(folder)
    except ValueError:
        return None
    # Do not prescribe the production filename; it belongs to an isolated subdir.
    return str(path) if len(relative.parts) >= 3 and relative.suffix == '.json' else None


def exercise(folder, mode, case, runner, base_env, tools, payload, identity):
    folder.mkdir()
    events = []
    lock = threading.Lock()
    active = 0
    peak = 0
    started = time.monotonic()

    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def log_message(self, *_):
            pass

        def reply(self, status, target=None):
            self.send_response(status)
            self.send_header('Content-Length', '0')
            self.send_header('Connection', 'close')
            if target:
                self.send_header('Location', target)
            self.end_headers()

        def do_HEAD(self):
            self.do_GET()

        def do_GET(self):
            nonlocal active, peak
            role = self.server.role
            hop = {FIRST: 'first', AUTH: 'first', SECOND: 'second', LAST: 'last'}.get(self.path, 'unexpected')
            sensitive_target = self.path.startswith(f'http://127.0.0.1:{sensitive}/')
            row = dict(ms=round((time.monotonic() - started) * 1000), role=role, hop=hop,
                       sensitive_target=sensitive_target, path=self.path, method=self.command,
                       range=self.headers.get('Range'), ua=self.headers.get('User-Agent'),
                       referer=self.headers.get('Referer'), cookie=bool(self.headers.get('Cookie')),
                       authorization=bool(self.headers.get('Authorization')),
                       proxy_authorization=bool(self.headers.get('Proxy-Authorization')), sent=0)
            with lock:
                events.append(row)
            if role == 'sensitive':
                return self.reply(403)
            if sensitive_target:
                # Count an unsafe attempted target; never forward it.
                return self.reply(403)
            if hop == 'unexpected':
                return self.reply(400)
            if hop == 'first':
                return self.reply(302, SECOND)
            if hop == 'second':
                target = f'http://127.0.0.1:{sensitive}/sensitive' if case == 'canary' else LAST
                return self.reply(307, target)
            if case == 'proxy-fault':
                row['status'] = 407
                return self.reply(407)
            if case in ('headers', 'credentials') and row['referer'] != 'https://www.xiaohongshu.com/':
                return self.reply(403)
            size = len(payload)
            match = re.fullmatch(r'bytes=([0-9]+)-([0-9]*)', row['range'] or '')
            partial = bool(match) and case != 'no-range'
            start = int(match[1]) if partial else 0
            end = min(int(match[2]), size - 1) if partial and match[2] else size - 1
            if start >= size or end < start:
                return self.reply(416)
            with lock:
                active += 1
                peak = max(peak, active)
                row['active'] = active
            try:
                row['status'] = 206 if partial else 200
                self.send_response(row['status'])
                self.send_header('Content-Type', 'video/mp4')
                self.send_header('Content-Length', str(end - start + 1))
                self.send_header('Accept-Ranges', 'none' if case == 'no-range' else 'bytes')
                self.send_header('Connection', 'close')
                if partial:
                    self.send_header('Content-Range', f'bytes {start}-{end}/{size}')
                self.end_headers()
                if self.command == 'HEAD':
                    return
                # Keep processes observable; cancellation never waits on a 63 MiB write.
                for offset in range(start, end + 1, 65536):
                    chunk = memoryview(payload)[offset:min(offset + 65536, end + 1)]
                    self.wfile.write(chunk)
                    self.wfile.flush()
                    row['sent'] += len(chunk)
                    time.sleep(0.001)
            except OSError as error:
                row['socket_error'] = type(error).__name__
                row['disconnected'] = isinstance(
                    error, (BrokenPipeError, ConnectionResetError, ConnectionAbortedError))
            finally:
                with lock:
                    active -= 1

    env = {**base_env, **isolated_env(folder)}
    # Restore only explicit owned test inputs removed by isolated_env.
    env.update({k: v for k, v in base_env.items() if k.startswith('AMEOW_')})
    process_events = []
    with listener(Handler, 'sensitive') as sensitive, listener(Handler, 'owned') as proxy:
        env.update(MEDIA_MODE=mode, MEDIA_CASE=case, MEDIA_OUT=str(folder), MEDIA_PROXY=str(proxy),
                   AMEOW_PROCESS_EVIDENCE_ROOT=str(folder / 'process-evidence'))
        with (folder / 'test.log').open('wb') as log:
            proc = subprocess.Popen([runner, '--ignored', '--exact', TEST, '--nocapture', '--test-threads=1'],
                                    env=env, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT)
            sampler = ProcessSampler(proc.pid, folder)
            try:
                code = proc.wait(timeout=135)
            except subprocess.TimeoutExpired:
                # Kill only our runner and owned descendants; never unrelated applications.
                subprocess.run(['taskkill', '/PID', str(proc.pid), '/T', '/F'], capture_output=True, check=False)
                code = proc.wait(timeout=10)
            finally:
                process_events = sampler.stop()
        # Server handlers finish writing after child settlement; retain all observed bytes.
        deadline = time.monotonic() + 3
        while active and time.monotonic() < deadline:
            time.sleep(0.02)
    connections_closed = active == 0
    dump(folder / 'hits.json', events)
    dump(folder / 'processes.json', process_events)
    if code or not (folder / 'queue.json').exists():
        return dict(mode=mode, case=case, error='Rust harness failed; inspect test.log and queue.json', checks={'runner_passed': False})
    row = json.loads((folder / 'queue.json').read_text())
    saved = folder / 'saved.mp4'
    checks = dict(queue_settled=row['settled'] and not row['slot_owned'] and row['stopped']
                  and row['attempt'] == row['terminals'] == 1,
                  single_delivery=row['success'] == saved.exists())
    expect_success = case not in ('proxy-fault', 'canary', 'cancel', 'stop')
    expected_phase = 'Success' if expect_success else 'Cancelled' if case in ('cancel', 'stop') else 'Failure'
    checks.update(exact_outcome=row['phase'] == expected_phase and row['success'] == expect_success
                  and saved.exists() == expect_success,
                  failure_present=case != 'proxy-fault' and case != 'canary' or bool(row['code']),
                  no_credentials=all(not e['cookie'] and not e['authorization'] and not e['proxy_authorization'] for e in events),
                  no_sensitive_requests=all(e['role'] != 'sensitive' and not e['sensitive_target'] for e in events),
                  no_reextraction=all(e['hop'] != 'unexpected' for e in events),
                  connections_closed=connections_closed,
                  sampler_ok=sampler.error is None)
    if saved.exists():
        row['actual_sha256'] = digest(saved)
        checks['media_sha256'] = row['actual_sha256'] == identity['media_sha256'] == row['sha256'].lower()
        args = ['-v', 'error', '-protocol_whitelist', 'file,pipe']
        probe = subprocess.run([tools / 'ffprobe.exe', *args, '-show_entries',
            'stream=codec_name,codec_type,width,height', '-of', 'json', saved],
            env=env, capture_output=True, check=True, timeout=25)
        streams = json.loads(probe.stdout)['streams']
        decode = subprocess.run([tools / 'ffmpeg.exe', '-nostdin', *args, '-xerror', '-i', saved,
            '-map', '0:v:0', '-map', '0:a:0', '-f', 'null', '-'], env=env, capture_output=True, timeout=90)
        row.update(streams=streams, full_decode=decode.returncode == 0)
        checks['media_decode'] = decode.returncode == 0 and any(s.get('width') == 1280 and s.get('height') == 720
            for s in streams) and any(s['codec_type'] == 'audio' for s in streams)
    for process in process_events:
        if process['name'].lower() in PINNED and process['path']:
            process['sha256'] = digest(process['path'])
    yt_processes = [p for p in process_events if p['name'].lower() == 'yt-dlp.exe']
    aria_processes = [p for p in process_events if p['name'].lower() == 'aria2c.exe']
    checks['actual_ytdlp'] = bool(yt_processes) and all(p.get('sha256') == PINNED['yt-dlp.exe'] for p in yt_processes)
    checks['production_load_info'] = any(p['load_info_json'] for p in yt_processes)
    checks['owned_tools_exited'] = all(p.get('alive_after_runner') is False for p in process_events if p['name'].lower() in PINNED)
    media_hits = [e for e in events if e['hop'] == 'last' and e['sent']]
    needs_transfer = expect_success or case in ('cancel', 'stop')
    if needs_transfer:
        checks['media_requested'] = bool(media_hits)
    if mode == 'current' and needs_transfer:
        checks['actual_aria'] = bool(aria_processes) and all(p.get('sha256') == ARIA_SHA for p in aria_processes)
        checks['not_just_aria_probe'] = any(p['transfer_invocation'] for p in aria_processes)
    if mode == 'native':
        checks['no_optional_aria'] = not aria_processes
    if mode == 'current' and case == 'range':
        checks['parallel_ranges'] = any(e['range'] and not e['range'].startswith('bytes=0-') for e in media_hits)
    if case in ('proxy-fault', 'canary'):
        checks['no_media_body'] = not any(e['sent'] for e in events)
    if case == 'proxy-fault':
        checks['actual_407'] = any(e.get('status') == 407 for e in events)
    if case == 'no-range':
        checks['server_ignored_range'] = bool(media_hits) and all(e.get('status') == 200 for e in media_hits)
    if case in ('headers', 'credentials'):
        checks['required_referer'] = bool(media_hits) and all(e['referer'] == 'https://www.xiaohongshu.com/' for e in media_hits)
    if case in ('cancel', 'stop'):
        checks['connection_disconnect'] = any(e.get('disconnected') for e in media_hits)
        checks['control'] = row['control_acted'] and row['phase'] == 'Cancelled' and not saved.exists()
        checks['progress'] = any((s.get('progress') or {}).get('downloaded_bytes', 0) > 1_000_000 for s in row['samples'])
    if case == 'rate' and row['success']:
        checks['rate_bound'] = row['elapsed_ms'] >= (len(payload) / row['limit'] - 1.5) * 1000
        checks['progress'] = any((s.get('progress') or {}).get('downloaded_bytes', 0) > 1_000_000 for s in row['samples'])
    row.update(checks=checks, peak=peak, processes=process_events,
               request_count=len(events), media_requests=len(media_hits),
               sensitive_hits=sum(e['role'] == 'sensitive' for e in events),
               proxy_sensitive_requests=sum(e['sensitive_target'] for e in events if e['role'] != 'sensitive'),
               credential_hits=sum(bool(e['cookie'] or e['authorization'] or e['proxy_authorization']) for e in events),
               request_routes=[(e['hop'], e['role']) for e in events if e['role'] != 'sensitive'])
    dump(folder / 'processes.json', process_events)
    dump(folder / 'receipt.json', row)
    print(mode, case, row['phase'], 'failed', [k for k, v in checks.items() if not v], flush=True)
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--runner', type=Path, required=True)
    parser.add_argument('--mode', choices=('current', 'native'), required=True)
    parser.add_argument('--case', choices=CASES, required=True)
    args = parser.parse_args()
    if os.name != 'nt' or not args.runner.is_file():
        parser.error('requires Windows and a Lead-built library test executable')
    ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x4000)
    OUT.mkdir(parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix=f'{args.case}-{args.mode}-', dir=OUT)).resolve()
    print(run, flush=True)
    env, tools, media, identity = prepare(run, args.mode)
    identity.update(runner=str(args.runner.resolve()), runner_sha256=digest(args.runner),
        test_source_sha256=digest(ROOT / 'src/download/queue/tests/hop_tests.rs'),
        script_sha256=digest(Path(__file__)), pause='no queue API; not tested')
    dump(run / 'identity.json', identity)
    try:
        row = exercise(run / 'case', args.mode, args.case, args.runner.resolve(), env, tools, media.read_bytes(), identity)
    except Exception as error:
        row = dict(mode=args.mode, case=args.case, error=repr(error), checks={'harness': False})
    row['checks']['frozen_inputs_unchanged'] = all(digest(path) == value for path, value in identity['frozen_inputs'].items())
    dump(run / 'receipt.json', row)
    failed = [name for name, passed in row['checks'].items() if not passed]
    print(json.dumps(dict(mode=args.mode, case=args.case, phase=row.get('phase'), failed=failed, evidence=str(run))), flush=True)
    if failed:
        raise SystemExit('Controlled production regression failed; inspect request/process/queue evidence.')


if __name__ == '__main__':
    main()
