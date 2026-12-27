"""Controlled cover samples through the real queue and managed yt-dlp, without public media.

Build session_media_fixture with app-update-fixture and seed a task-owned instance cache.
The existing three fixed example.com fixture URLs are served by an owned local proxy.
"""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import subprocess
import threading
from urllib.parse import urlsplit

from PIL import Image


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--driver", required=True, type=Path)
    parser.add_argument("--instance-root", required=True, type=Path)
    parser.add_argument("--ffmpeg", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=False)
    saved = root / "saved"
    saved.mkdir()
    flags = (subprocess.CREATE_NO_WINDOW | subprocess.NORMAL_PRIORITY_CLASS) if hasattr(subprocess, "CREATE_NO_WINDOW") else 0
    video = root / "silent-fixture.mp4"
    subprocess.run([str(args.ffmpeg.resolve()), "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                    "color=c=gray:s=64x48:r=1", "-t", "1", "-an", "-c:v", "libx264", "-preset",
                    "ultrafast", "-pix_fmt", "yuv420p", str(video)],
                   check=True, capture_output=True, creationflags=flags, timeout=20)
    picture = Image.new("RGB", (64, 48), (30, 100, 180))
    for x in range(16, 48):
        for y in range(12, 36):
            picture.putpixel((x, y), (230, 180, 70))
    buffer = io.BytesIO()
    picture.save(buffer, format="PNG")
    png = buffer.getvalue()
    existing = saved / "Controlled cover.png"
    existing.write_bytes(b"existing file must remain untouched")
    requests = []
    case = ""

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_HEAD(self):
            self.serve(False)

        def do_GET(self):
            self.serve(True)

        def serve(self, body):
            target = urlsplit(self.path)
            if target.hostname != "example.com" or target.query:
                self.send_error(403)
                return
            requests.append({"case": case, "method": self.command, "path": target.path})
            if target.path == "/ameow-issue33-1.mp4":
                poster = ' poster="http://example.com/ameow-issue33-3.mp4"' if case != "no-cover" else ""
                data = ('<!doctype html><title>Controlled cover</title><meta property="og:title" content="Controlled cover">'
                        '<video src="http://example.com/ameow-issue33-2.mp4"' + poster + '></video>').encode()
                content_type = "text/html"
            elif target.path == "/ameow-issue33-2.mp4":
                data = video.read_bytes()
                content_type = "video/mp4"
            elif target.path == "/ameow-issue33-3.mp4":
                if case == "failed-cover":
                    self.send_error(404)
                    return
                data, content_type = png, "image/png"
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            if body:
                try:
                    self.wfile.write(data)
                except (BrokenPipeError, ConnectionResetError):
                    pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    report = {"driver": str(args.driver.resolve()), "driver_sha256": hashlib.sha256(args.driver.read_bytes()).hexdigest(),
              "expected_image_sha256": hashlib.sha256(png).hexdigest(), "checks": [], "status": "running",
              "scope": "Controlled GenericIE video page, real managed extractor/decoder/queue/publication. No real-site coverage or browser UI acceptance."}

    def run(name):
        nonlocal case
        case = name
        before = set(saved.iterdir())
        result = subprocess.run([str(args.driver.resolve()), "--runtime-root", str(args.instance_root.resolve() / "runtime"),
                                 "--output", str(saved), "--url", "http://example.com/ameow-issue33-1.mp4", "--cover",
                                 "--app-update-fixture-dir", str(root), "--app-update-fixture-media-port",
                                 str(server.server_port), "--timeout-seconds", "90"],
                                capture_output=True, creationflags=flags, timeout=125)
        (root / (name + ".stdout.jsonl")).write_bytes(result.stdout)
        (root / (name + ".stderr.log")).write_bytes(result.stderr)
        snapshots = [json.loads(line) for line in result.stdout.splitlines() if line.startswith(b"{")]
        assert snapshots and snapshots[-1]["stopped"], "queue did not settle"
        job = snapshots[-1]["jobs"][0]
        added = set(saved.iterdir()) - before
        if name in ("success", "collision"):
            assert result.returncode == 0 and job["phase"] == "Success", job
            assert len(added) == 1, "cover must publish exactly one file"
            image = next(iter(added))
            assert image.suffix == ".png" and image.read_bytes() == png, "saved cover content differs"
            with Image.open(image) as actual:
                assert actual.size == picture.size and actual.convert("RGB").tobytes() == picture.tobytes()
            assert job["delivered"]["sha256"].lower() == report["expected_image_sha256"]
        else:
            assert result.returncode != 0 and job["phase"] == "Failure", job
            assert not added and job["delivered"] is None, "failed cover saved media"
            if name == "no-cover":
                assert job["failure"]["code"] == "E_COVER_MISSING", job
            else:
                assert job["failure"]["code"] and job["failure"]["code"] != "E_COVER_MISSING", job
        assert existing.read_bytes() == b"existing file must remain untouched"
        assert all(path.suffix == ".png" for path in saved.iterdir()), "video was published"
        report["checks"].append({"case": name, "exit_code": result.returncode, "job": job,
                                  "added_files": [str(path) for path in added],
                                  "runtime_versions": next((snapshot["verified_runtime_versions"] for snapshot in reversed(snapshots)
                                                            if snapshot.get("verified_runtime_versions")), [])})
        (root / "receipt.json").write_text(json.dumps(report, indent=2), encoding="utf-8")

    try:
        for name in ("success", "collision", "no-cover", "failed-cover"):
            run(name)
        report["status"] = "passed"
    except BaseException as error:
        report["status"] = "failed"
        report["error"] = repr(error)
        raise
    finally:
        server.shutdown()
        server.server_close()
        report["requests"] = requests
        (root / "receipt.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({"status": report["status"], "receipt": str(root / "receipt.json")}))


if __name__ == "__main__":
    main()
