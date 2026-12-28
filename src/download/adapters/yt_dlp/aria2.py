"""Observe the pinned official aria2 downloader without replacing its transfer policy."""
import re
import subprocess
import sys
import threading
import time
from urllib.parse import urlsplit

from yt_dlp.postprocessor.common import PostProcessor
from yt_dlp.version import __version__

try:
    from yt_dlp.downloader import external
    from yt_dlp.utils import Popen
except ImportError:
    external = None

_SUMMARY = re.compile(
    r"\[#([0-9a-f]+) (\d{1,16})B/(\d{1,16})B\(\d{1,3}%\) "
    r"CN:\d+ DL:(\d{1,16})B(?: ETA:[^\]]+)?\]\s*")
_MAX_BYTES = 1 << 53
_MAX_LINE = 1024
_STDERR_LIMIT = 65536
# Exact releases reviewed independently on Windows and Apple Silicon macOS.
# Unknown engines keep their native HTTP path.
_WINDOWS_VERSIONS = ("2026.11.23", "2026.12.12")
_MACOS_VERSIONS = ("2026.11.23", "2026.12.12")


def _eligible(info, params):
    if (info.get("section_start") is not None or info.get("section_end") is not None
            or info.get("is_live") or params.get("http_chunk_size")):
        return False
    proxy = params.get("proxy")
    if proxy and urlsplit(proxy).scheme.lower() != "http":
        return False
    formats = info.get("requested_formats") or [info]
    if not isinstance(formats, list) or not formats:
        return False
    for stream in [info, *formats]:
        if not isinstance(stream, dict):
            return False
        if ("fragments" in stream or stream.get("request_data") is not None
                or stream.get("impersonate") is not None):
            return False
        if (stream.get("downloader_options") or {}).get("http_chunk_size"):
            return False
        if any(key.lower() == "range" for key in (stream.get("http_headers") or {})):
            return False
    return all(stream.get("protocol") in ("http", "https") for stream in formats)


def _progress(line):
    match = _SUMMARY.fullmatch(line)
    if match is None:
        return None
    complete, total, speed = map(int, match.group(2, 3, 4))
    if not 0 <= complete <= _MAX_BYTES or not 0 <= total <= _MAX_BYTES or speed > _MAX_BYTES:
        return None
    if total and complete > total:
        return None
    return match[1], dict(status="downloading", downloaded_bytes=complete,
                         total_bytes=total or None, speed=speed)


def _observed_downloader(base):
    class AmeowAria2cFD(base):
        @classmethod
        def get_basename(cls):
            return "aria2c"

        def _call_process(self, cmd, info_dict):
            errors = []
            output_errors = []
            remaining_output = _STDERR_LIMIT

            def drain(stream):
                remaining = _STDERR_LIMIT
                while chunk := stream.read(4096):
                    if remaining:
                        errors.append(chunk[:remaining])
                        remaining -= len(chunk[:remaining])

            started = time.monotonic()
            with Popen(cmd, text=True, encoding="utf-8", errors="replace",
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
                reader = threading.Thread(target=drain, args=(proc.stderr,),
                                          name="ameow-aria2-stderr")
                reader.start()
                gid = None
                discard = False
                try:
                    while line := proc.stdout.readline(_MAX_LINE + 1):
                        complete_line = line.endswith("\n")
                        if len(line) > _MAX_LINE or discard or not complete_line:
                            discard = not complete_line
                            continue
                        sample = _progress(line)
                        if sample is None:
                            if remaining_output:
                                output_errors.append(line[:remaining_output])
                                remaining_output -= len(line[:remaining_output])
                            continue
                        observed_gid, status = sample
                        if gid is None:
                            gid = observed_gid
                        if gid != observed_gid:
                            continue
                        status["elapsed"] = time.monotonic() - started
                        self._hook_progress(status, info_dict)
                    code = proc.wait()
                finally:
                    if proc.poll() is None:
                        proc.kill()
                    proc.wait()
                    reader.join()
            return "", "".join(output_errors + errors)[:_STDERR_LIMIT], code

    return AmeowAria2cFD


class AmeowAria2PP(PostProcessor):
    def run(self, info):
        params = self._downloader.params
        configured = params.get("external_downloader")
        if not isinstance(configured, dict) or not configured.get("http"):
            return [], info
        # An updated engine may change these private hooks. Keep its native path
        # until this bridge has been verified against that version.
        base = getattr(external, "Aria2cFD", None)
        registry = getattr(external, "_BY_NAME", None)
        approved = (__version__ in _WINDOWS_VERSIONS if sys.platform == "win32"
                    else __version__ in _MACOS_VERSIONS if sys.platform == "darwin"
                    else __version__ == "2026.11.23")
        compatible = (approved and base is not None
                      and isinstance(registry, dict) and registry.get("aria2c") is not None
                      and callable(getattr(base, "_call_process", None))
                      and callable(getattr(base, "_hook_progress", None)))
        if not compatible or not _eligible(info, params):
            configured["http"] = "native"
            return [], info
        registry["aria2c"] = _observed_downloader(base)
        return [], info
