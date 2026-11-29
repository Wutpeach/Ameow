"""Run with the pinned yt-dlp package on PYTHONPATH. No network or browser data."""
import http.cookiejar
import importlib.util
import os
from pathlib import Path
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
from yt_dlp import YoutubeDL
from yt_dlp.downloader import get_suitable_downloader
from yt_dlp.downloader.external import Aria2cFD, FFmpegFD
from yt_dlp.downloader.http import HttpFD
from yt_dlp.downloader.hls import HlsFD
from yt_dlp.downloader.dash import DashSegmentsFD

spec = importlib.util.spec_from_file_location("ameow_aria2", Path(__file__).with_name("aria2.py"))
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)


def media(**extra):
    return dict(id="owned", format_id="v", url="https://media.invalid/video",
                protocol="https", ext="mp4", vcodec="h264", acodec="none", **extra)


class AriaBridgeTests(unittest.TestCase):
    def setUp(self):
        self.ydl = YoutubeDL(dict(quiet=True, no_warnings=True, noprogress=True, cachedir=False, proxy="",
                                 external_downloader={"http": "C:/owned/aria2c.exe"},
                                 concurrent_fragment_downloads=4, js_runtimes={}))
        self.registry = patch.dict(bridge.external._BY_NAME)
        self.registry.start()
        self.addCleanup(self.registry.stop)
        self.addCleanup(self.ydl.close)

    def apply(self, info):
        return bridge.AmeowAria2PP(self.ydl).run(info)[1]

    def test_actual_dispatch_keeps_native_protocols_and_sections(self):
        for protocol, expected in [("m3u8_native", HlsFD),
                                   ("http_dash_segments", DashSegmentsFD)]:
            with self.subTest(protocol=protocol):
                self.ydl.params["external_downloader"]["http"] = "C:/owned/aria2c.exe"
                info = media()
                info["protocol"] = protocol
                self.apply(info)
                self.assertIs(get_suitable_downloader(info, self.ydl.params), expected)
        for precise in (False, True):
            self.ydl.params["external_downloader"]["http"] = "C:/owned/aria2c.exe"
            self.ydl.params["force_keyframes_at_cuts"] = precise
            info = media(section_start=0, section_end=3)
            self.apply(info)
            with patch.object(FFmpegFD, "can_download", return_value=True):
                self.assertIs(get_suitable_downloader(info, self.ydl.params), FFmpegFD)

    def test_whole_file_and_both_selected_streams_use_official_downloader(self):
        info = media()
        audio = media()
        audio.update(format_id="a", vcodec="none", acodec="aac")
        info["requested_formats"] = [media(), audio]
        self.apply(info)
        with patch.object(Aria2cFD, "available", return_value=True):
            for selected in info["requested_formats"]:
                downloader = get_suitable_downloader(selected, self.ydl.params)
                self.assertTrue(issubclass(downloader, Aria2cFD))
                self.assertEqual(downloader.get_basename(), "aria2c")

    def test_incompatible_selected_or_root_request_conditions_use_native(self):
        for extra in [dict(request_data=b"owned"), dict(request_data=b""),
                      dict(impersonate=""), dict(fragments=[]),
                      dict(downloader_options={"http_chunk_size": 10 << 20}),
                      dict(http_headers={"rAnGe": "bytes=10-20"})]:
            for nested in (False, True):
                with self.subTest(extra=extra, nested=nested):
                    self.ydl.params["external_downloader"]["http"] = "C:/owned/aria2c.exe"
                    info = media()
                    if nested:
                        info["requested_formats"] = [media(), dict(media(), **extra)]
                    else:
                        info.update(extra)
                    self.apply(info)
                    self.assertEqual(self.ydl.params["external_downloader"]["http"], "native")
                    self.assertIs(get_suitable_downloader(media(), self.ydl.params), HttpFD)

    def test_https_to_proxy_falls_back_but_http_proxy_preserves_official_option(self):
        self.ydl.params["proxy"] = "https://proxy.invalid:443"
        self.apply(media())
        self.assertEqual(self.ydl.params["external_downloader"]["http"], "native")
        self.ydl.params["external_downloader"]["http"] = "C:/owned/aria2c.exe"
        self.ydl.params["proxy"] = "http://proxy.invalid:8080"
        self.apply(media())
        self.assertNotEqual(self.ydl.params["external_downloader"]["http"], "native")

    def test_cookie_jar_and_authorization_use_official_command_semantics(self):
        cookie = http.cookiejar.Cookie(0, "owned", "fixture", None, False,
            "media.invalid", False, False, "/", True, True, None, True, None, None, {})
        self.ydl.cookiejar.set_cookie(cookie)
        info = media(http_headers={"Authorization": "Bearer invented",
                                   "User-Agent": "owned-agent", "Referer": "https://site.invalid/"})
        self.ydl.params["proxy"] = "http://proxy.invalid:8080"
        self.apply(info)
        cls = bridge.external._BY_NAME["aria2c"]
        self.assertNotEqual(self.ydl.params["external_downloader"]["http"], "native")
        with tempfile.TemporaryDirectory() as directory:
            self.ydl.cookiejar.filename = os.path.join(directory, "session.cookies")
            fd = cls(self.ydl, self.ydl.params)
            fd._cookies_tempfile = None
            cmd = fd._make_cmd(os.path.join(directory, "media.part"), info)
            self.assertIn("Authorization: Bearer invented", cmd)
            self.assertIn("User-Agent: owned-agent", cmd)
            self.assertIn("Referer: https://site.invalid/", cmd)
            self.assertIn("http://proxy.invalid:8080", cmd)
            self.assertTrue(any(arg.startswith("--load-cookies=") for arg in cmd))
            self.assertIn("media.invalid", Path(self.ydl.cookiejar.filename).read_text())

    def test_unknown_engine_or_missing_private_contract_uses_native(self):
        with patch.object(bridge, "__version__", "2099.01.01"):
            self.apply(media())
            self.assertEqual(self.ydl.params["external_downloader"]["http"], "native")
        self.ydl.params["external_downloader"]["http"] = "C:/owned/aria2c.exe"
        with patch.object(bridge.external, "_BY_NAME", None):
            self.apply(media())
            self.assertEqual(self.ydl.params["external_downloader"]["http"], "native")

    def test_progress_is_bounded_and_unknown_total_stays_unknown(self):
        for invalid in ["invented 50%", "[#aa 200B/100B(100%) CN:1 DL:10B]",
                        "[#aa 9007199254740993B/0B(0%) CN:1 DL:10B]",
                        "[#aa 10B/100B(10%) CN:1 DL:9007199254740993B]"]:
            self.assertIsNone(bridge._progress(invalid))
        gid, sample = bridge._progress("[#aa 1024B/0B(0%) CN:1 DL:512B]\n")
        self.assertEqual(gid, "aa")
        self.assertEqual(sample["downloaded_bytes"], 1024)
        self.assertIsNone(sample["total_bytes"])

    def test_real_child_output_emits_native_hook_and_preserves_exit(self):
        self.apply(media())
        fd = bridge.external._BY_NAME["aria2c"](self.ydl, self.ydl.params)
        samples = []
        fd.add_progress_hook(samples.append)
        code = "\n".join([
            "import sys",
            "sys.stderr.write(\"e\" * 100000)",
            "print(\"x\" * 3000 + \"[#aa 99B/100B(99%) CN:1 DL:1B]\")",
            "print(\"[#aa 10B/100B(10%) CN:1 DL:5B ETA:18s]\")",
            "print(\"[#bb 90B/100B(90%) CN:1 DL:5B]\")",
            "print(\"[#aa 60B/100B(60%) CN:1 DL:10B]\")",
            "print(\"errorCode=22 HTTP response status=403\")",
            "sys.exit(7)",
        ])
        info = media()
        stdout, stderr, status = fd._call_process([sys.executable, "-c", code], info)
        self.assertEqual((stdout, status), ("", 7))
        self.assertEqual(len(stderr), 65536)
        self.assertIn("HTTP response status=403", stderr)
        self.assertEqual([sample["downloaded_bytes"] for sample in samples], [10, 60])
        self.assertTrue(all(sample["info_dict"]["format_id"] == "v" for sample in samples))
        self.assertTrue(all(sample["status"] == "downloading" for sample in samples))
        self.assertFalse(any(thread.name == "ameow-aria2-stderr" for thread in threading.enumerate()))

    def test_hook_interruption_waits_for_child_and_joins_reader(self):
        self.apply(media())
        fd = bridge.external._BY_NAME["aria2c"](self.ydl, self.ydl.params)
        def interrupt(sample):
            raise KeyboardInterrupt
        fd.add_progress_hook(interrupt)
        children = []
        real_popen = bridge.Popen
        def record_child(*args, **kwargs):
            child = real_popen(*args, **kwargs)
            children.append(child)
            return child
        with patch.object(bridge, "Popen", side_effect=record_child):
            with self.assertRaises(KeyboardInterrupt):
                fd._call_process([sys.executable, "-u", "-c",
                    "import time; print('[ #ignored ]'); print('[#aa 10B/100B(10%) CN:1 DL:5B]'); time.sleep(30)"], media())
        self.assertEqual(len(children), 1)
        self.assertIsNotNone(children[0].poll())
        self.assertTrue(children[0].stdout.closed)
        self.assertTrue(children[0].stderr.closed)
        self.assertFalse(any(thread.name == "ameow-aria2-stderr" for thread in threading.enumerate()))


if __name__ == "__main__":
    unittest.main(verbosity=2)
