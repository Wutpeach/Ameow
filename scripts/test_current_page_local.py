"""Run one authorized in-memory capture through an isolated finite development queue."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

LIMIT = 384 * 1024

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", required=True, type=Path)
    parser.add_argument("--extractor", required=True, type=Path)
    parser.add_argument("--extractor-sha256", required=True)
    parser.add_argument("--root", required=True, type=Path)
    args = parser.parse_args()
    evidence = Path(__file__).resolve().parents[1] / "evidence"
    root = args.root.resolve()
    if not root.is_relative_to(evidence.resolve()) or len(args.extractor_sha256) != 64 or any(c not in "0123456789abcdefABCDEF" for c in args.extractor_sha256):
        print(json.dumps({"ok": False, "code": "E_DEV_INPUT"}))
        return 2
    capture = sys.stdin.buffer.read(LIMIT + 1)
    if not capture or len(capture) > LIMIT:
        print(json.dumps({"ok": False, "code": "E_DEV_INPUT"}))
        return 2
    command = [str(args.cli.resolve()), "dev", "current-page", "--root", str(root), "--extractor", str(args.extractor.resolve()), "--extractor-sha256", args.extractor_sha256]
    # The finite CLI owns cancellation, timeout and cleanup. Do not kill its owner on a Python timer.
    result = subprocess.run(command, input=capture, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    capture = b""
    try:
        raw = json.loads(result.stdout)
        files = raw.get("files", [])
        receipt = {"ok": raw.get("ok") is True, "exit_code": result.returncode, "owner_settled": raw.get("owner_settled") is True,
                   "file_count": len(files), "files_verified": bool(files) and all(f.get("verified_on_disk") is True for f in files)}
    except (ValueError, AttributeError, TypeError):
        receipt = {"ok": False, "exit_code": result.returncode, "code": "E_DEV_RECEIPT"}
    print(json.dumps(receipt))
    return 0 if receipt.get("ok") and receipt.get("owner_settled") and receipt.get("files_verified") else 4

if __name__ == "__main__":
    raise SystemExit(main())
