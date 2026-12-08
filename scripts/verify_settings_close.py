"""Finite Windows settings-close regression using owned GPUI events and native hit tests."""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import traceback


def read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8-sig"))
    except (OSError, ValueError):
        return None


def wait(read_value, predicate, seconds=10):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = read_value()
        if value is not None and predicate(value):
            return value
        time.sleep(.025)
    raise TimeoutError("Owned fixture did not reach the expected state")


class Fixture:
    def __init__(self, exe, evidence):
        self.root = evidence / "owned"
        self.step = 0
        self.commands = []
        env = os.environ.copy()
        for name in ["AMEOW_NATIVE_SHORTCUT", "AMEOW_NATIVE_ACCEPTANCE_REOPEN",
                     "AMEOW_NATIVE_POINTER_SUMMON", "AMEOW_FULL_TOOLBAR_FIXTURE",
                     "AMEOW_NATIVE_REGISTRATION_ONLY", "AMEOW_SETTINGS_ANCHOR_FIXTURE"]:
            env.pop(name, None)
        env.update(AMEOW_NATIVE_ACCEPTANCE_DIR=str(self.root),
                   AMEOW_SETTINGS_V34_FIXTURE="1", AMEOW_SETTINGS_CLOSE_TRACE=str(evidence))
        self.log = (evidence / "native.log").open("wb")
        self.process = subprocess.Popen([str(exe), "--shortcut-native-acceptance"], env=env,
            stdout=self.log, stderr=self.log, creationflags=subprocess.CREATE_NO_WINDOW)
        self.state(lambda s: s.get("settings") is not None)

    def state(self, predicate=lambda s: True):
        return wait(lambda: read(self.root / "state.json"), predicate)

    def command(self, action, **fields):
        self.step += 1
        data = dict(step=self.step, action=action, **fields)
        temporary = self.root / "settings-command.tmp"
        temporary.write_text(json.dumps(data), encoding="utf-8")
        deadline = time.monotonic() + 2
        while True:
            try:
                temporary.replace(self.root / "settings-command.json")
                break
            except PermissionError:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(.01)
        receipt = wait(lambda: read(self.root / "settings-receipt.json"),
                       lambda value: value.get("step") == self.step)
        self.commands.append(dict(command=data, receipt=receipt))
        if "Err" in receipt["result"]:
            raise RuntimeError(receipt["result"]["Err"])
        return receipt["result"]["Ok"]

    def stop(self):
        (self.root / "quit").write_text("quit", encoding="utf-8")
        self.process.wait(timeout=10)
        self.log.close()
        assert self.process.returncode == 0


def verify(exe, evidence):
    evidence.mkdir(parents=True, exist_ok=False)
    user = ctypes.WinDLL("user32", use_last_error=True)
    user.SendMessageTimeoutW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t,
        ctypes.c_ssize_t, ctypes.c_uint, ctypes.c_uint, ctypes.POINTER(ctypes.c_size_t)]
    user.SendMessageTimeoutW.restype = ctypes.c_ssize_t
    user.GetForegroundWindow.restype = ctypes.c_void_p
    point = ctypes.wintypes.POINT()
    user.GetCursorPos(ctypes.byref(point))
    original = dict(foreground=user.GetForegroundWindow(), cursor=[point.x, point.y])

    def message(hwnd, code, wparam=0, lparam=0):
        answer = ctypes.c_size_t()
        if not user.SendMessageTimeoutW(hwnd, code, wparam, lparam, 2, 2000, ctypes.byref(answer)):
            raise OSError(ctypes.get_last_error(), "Owned window message failed")
        return answer.value

    result = dict(exe=str(exe), sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                  cases=[], failures=[], boundary="Local GPUI move/down/up plus native WM_NCHITTEST."
                  " WM_ACTIVATE is a local notification, not actual foreground activation or physical input.")
    fixture = None
    try:
        fixture = Fixture(exe, evidence)
        saved = None
        for index in range(8):
            fixture.command("menu-open-settings")
            state = fixture.state(lambda s: s["controls"]["window_visible"]
                                  and s["controls"]["refresh_running"])
            if saved is None or index == 4:
                reduced = index == 4
                fixture.command("reduced", value=reduced)
                state = fixture.state(lambda s: s["controls"]["desktop"]["reduced_motion"] == reduced)
                saved = state["controls"]["desktop"]
            assert state["controls"]["desktop"] == saved
            page = ["general", "capture", "shortcuts", "general"][index % 4]
            fixture.command("page", page=page)
            if page == "capture":
                fixture.state(lambda s: s["controls"]["radial_mounted"])
            time.sleep(.25)
            placement = fixture.command("placement-state")
            hwnd = placement["hwnd"]
            if index >= 4:
                message(hwnd, 0x6, 1)  # Local WM_ACTIVATE(WA_ACTIVE), no SetForegroundWindow.
                fixture.state(lambda s: s["controls"]["window_active"])
            tooltip_capture = None
            if page == "general" and index % 4 == 3:
                fixture.command("pointer-control", id="reduced-motion-help", operation="move")
                time.sleep(.8)
                fixture.command("capture")
                tooltip_capture = wait(lambda: read(fixture.root / f"settings-{fixture.step}.capture.json"), lambda _: True)
                assert "Ok" in tooltip_capture, tooltip_capture
            hit_tests = []
            for dx, dy in [(12, 12), (2, 2), (21, 2), (2, 21), (21, 21)]:
                fixture.command("pointer-control", id="close-settings", operation="move", dx=dx, dy=dy)
                time.sleep(.05)
                state = fixture.state()
                bounds = next(c["bounds"] for c in state["controls"]["controls"] if c["id"] == "close-settings")
                x, y = placement["settings"][:2]
                scale = state["controls"]["scale_factor"]
                sx, sy = round(x+(bounds[0]+dx)*scale), round(y+(bounds[1]+dy)*scale)
                hit = message(hwnd, 0x84, lparam=((sy & 65535) << 16) | (sx & 65535))
                hit_tests.append(dict(dx=dx, dy=dy, result=hit))
                assert hit == 1, hit_tests  # HTCLIENT, never underlying HTCAPTION.
            fixture.command("pointer-control", id="close-settings", operation="move")
            time.sleep(.75 if index % 2 else .05)
            fixture.command("pointer-control", id="close-settings", operation="down")
            time.sleep(.08)
            fixture.command("pointer-control", id="close-settings", operation="up")
            state = fixture.state(lambda s: not s["controls"]["window_visible"]
                and not s["controls"]["refresh_running"] and not s["controls"]["radial_mounted"])
            result["cases"].append(dict(page=page, activation_notification=index >= 4,
                reduced_motion=saved["reduced_motion"], tooltip_capture=tooltip_capture,
                hit_tests=hit_tests, closed_after_one_down_up=True, confirmed_desktop_preserved=True))
        fixture.command("menu-open-settings")
        fixture.state(lambda s: s["controls"]["window_visible"] and s["controls"]["refresh_running"])
        fixture.command("page", page="capture")
        fixture.state(lambda s: s["controls"]["radial_mounted"])
        fixture.command("capture")
        capture = wait(lambda: read(fixture.root / f"settings-{fixture.step}.capture.json"), lambda _: True)
        assert "Ok" in capture, capture
        result["reopened_capture"] = capture["Ok"]
    except Exception:
        result["failures"].append(traceback.format_exc())
    finally:
        if fixture:
            (evidence / "commands.json").write_text(json.dumps(fixture.commands, indent=2), encoding="utf-8")
            try:
                fixture.stop()
            except Exception:
                result["failures"].append(traceback.format_exc())
        user.GetCursorPos(ctypes.byref(point))
        result["system_input_before"] = original
        result["system_input_after"] = dict(foreground=user.GetForegroundWindow(), cursor=[point.x, point.y])
        (evidence / "verification.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    return int(bool(result["failures"]))


if __name__ == "__main__":
    import ctypes.wintypes
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    arguments = parser.parse_args()
    raise SystemExit(verify(arguments.exe.resolve(), arguments.evidence.resolve()))
