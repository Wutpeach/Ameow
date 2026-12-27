"""Exercise the owned Full corner fixture without system input.

Build ameow with app-update-fixture,screen-tools-fixture,notes-fixture first.
This proves synthetic native rendering and host state, not physical pointer or touch.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import time


class Fixture:
    def __init__(self, exe, root, preferences):
        self.root = root
        self.step = 0
        env = dict(os.environ, AMEOW_FULL_CORNER_FIXTURE=str(root),
                   AMEOW_CORNER_PREFS_ROOT=str(preferences))
        self.process = subprocess.Popen([str(exe), "--shortcut-native-acceptance"], env=env,
                                        creationflags=subprocess.CREATE_NO_WINDOW | subprocess.NORMAL_PRIORITY_CLASS)
        try:
            self.wait(lambda s: s["full_ui"]["corner"]["visible"])
        except BaseException:
            if self.process.poll() is None:
                self.process.terminate()
                self.process.wait(timeout=15)
            raise

    def state(self):
        try:
            return json.loads((self.root / "state.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return None

    def wait(self, predicate, timeout=12):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise AssertionError(f"fixture exited {self.process.returncode}")
            state = self.state()
            if state and state["step"] >= self.step and predicate(state):
                return state
            time.sleep(.025)
        raise AssertionError(f"fixture did not reach state at step {self.step}: {self.state()}")

    def command(self, action, **values):
        self.step += 1
        path = self.root / "command.tmp"
        path.write_text(json.dumps(dict(step=self.step, action=action, **values)), encoding="utf-8")
        self.replace_command(path)
        return self.wait(lambda _: True)

    def replace_command(self, path):
        deadline = time.monotonic() + 2
        while True:
            try:
                path.replace(self.root / "command.json")
                return
            except PermissionError:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(.01)

    def capture(self, name):
        self.command("capture")
        source = self.root / f"frame-{self.step}.png"
        self.wait(lambda _: source.exists())
        source.replace(self.root / f"{name}.png")

    def close(self):
        if self.process.poll() is None:
            self.step += 1
            path = self.root / "command.tmp"
            path.write_text(json.dumps(dict(step=self.step, action="quit")), encoding="utf-8")
            self.replace_command(path)
            self.process.wait(timeout=15)
        assert self.process.returncode == 0


def corner(state):
    return state["full_ui"]["corner"]


def fan_settled(state):
    buttons = corner(state)["buttons"]
    reach = 48 if len(buttons) == 3 else 45
    return corner(state)["open"] and all(
        b["alpha"] == 1 and abs(math.dist(b["center"], (178, 178)) - reach) < .01
        for b in buttons
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    preferences = output / "preferences"
    fixture = Fixture(exe, output / "first-run", preferences)
    results = []
    identity = dict(executable=str(exe), sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                    appearance_source="explicit legacy fixture seed, not the production default",
                    method="owned native fixture; no system input; actual position in snapshots")

    def check(name, predicate):
        state = fixture.wait(predicate)
        results.append(dict(name=name, state=state))
        (output / "receipt.json").write_text(json.dumps(dict(identity, status="running", checks=results), indent=2), encoding="utf-8")
        return state

    try:
        check("fixture-seeded-soot-duo", lambda s: corner(s)["cat_appearance"] == "soot" and
              [b["action"] for b in corner(s)["buttons"]] == ["Screenshot", "Notes"])
        fixture.capture("soot-idle")
        fixture.command("pointer", x=178, y=178)
        fixture.command("pointer", x=10, y=10)
        time.sleep(.2)
        check("fast-pass-does-not-open", lambda s: not corner(s)["open"])
        fixture.command("pointer", x=178, y=178)
        check("hover-duo-opens", fan_settled)
        fixture.capture("soot-duo")
        fixture.command("pointer", x=167, y=134)
        check("screenshot-ink-settles", lambda s: corner(s)["buttons"][0]["ink"] == 1)
        fixture.capture("soot-shot-hover")
        fixture.command("pointer", x=134, y=167)
        check("ink-follows-notes", lambda s: [b["ink"] for b in corner(s)["buttons"]] == [0, 1])
        fixture.capture("soot-notes-hover")
        fixture.command("window-drag", active=True)
        fixture.command("pointer", x=178, y=178)
        fixture.wait(lambda s: not corner(s)["available"] and not corner(s)["open"])
        time.sleep(.2)  # Keep the pointer over the cat longer than its hover delay.
        fixture.capture("soot-drag")
        dragged = fixture.state()
        assert "corner-cat" in dragged["full_ui"]["painted_bounds_local_xywh"], "cat vanished during window drag"
        check("drag-keeps-cat-without-tools", lambda s: corner(s)["visible"] and not corner(s)["available"]
              and not corner(s)["open"] and not any(s["focused"]) and s["next_corner_wake_ms"] is None
              and not any(k.startswith("corner-tool-") for k in s["full_ui"]["painted_bounds_local_xywh"]))
        fixture.command("window-drag", active=False)
        check("release-restores-cat-only", lambda s: corner(s)["available"] and not corner(s)["open"])
        fixture.command("pointer", x=90, y=90)
        fixture.command("pointer", x=178, y=178)
        check("hover-after-drag-opens", fan_settled)
        fixture.command("scene", name="full.downloading")
        check("download-interrupts-open-fan", lambda s: not corner(s)["visible"] and not corner(s)["open"])
        fixture.capture("download-no-corner")
        fixture.command("scene", name="full.idle")
        time.sleep(.4)
        check("idle-restores-cat-only", lambda s: corner(s)["visible"] and not corner(s)["open"])
        fixture.command("menu", open=True)
        check("menu-suppresses-corner", lambda s: not corner(s)["visible"])
        fixture.command("menu", open=False)
        check("menu-close-restores-cat", lambda s: corner(s)["visible"] and not corner(s)["open"])
        fixture.command("info", open=True)
        check("information-suppresses-corner", lambda s: not corner(s)["visible"])
        fixture.command("info", open=False)
        check("information-close-restores-cat", lambda s: corner(s)["visible"] and not corner(s)["open"])
        for cat, name in [(0, "milk"), (1, "ginger"), (2, "soot")]:
            fixture.command("preferences", preferences=dict(cat=cat, reduced_motion=False,
                            corner_tools=["screenshot", "notes", "recording"]))
            check(f"{name}-applies-live", lambda s, name=name: corner(s)["cat_appearance"] == name and len(corner(s)["buttons"]) == 3)
            fixture.command("toggle")
            check(f"{name}-trio", fan_settled)
            fixture.capture(f"{name}-trio")
        fixture.command("focus", index=0)
        fixture.command("key", key="escape")
        check("escape-closes-to-trigger", lambda s: not corner(s)["open"] and s["focused"][0])
        fixture.command("key", key="right")
        check("keyboard-opens-first-action", lambda s: corner(s)["open"] and s["focused"][1])
        fixture.command("blur")
        check("blur-closes-fan", lambda s: not corner(s)["open"])
        fixture.command("theme", night=True)
        check("dark-theme-applies", lambda s: s["night"])
        fixture.capture("soot-dark")
        fixture.command("reduced", value=True)
        fixture.command("toggle")
        check("reduced-motion-opens-without-frame-loop", lambda s: corner(s)["open"] and s["next_corner_wake_ms"] is None)
        fixture.capture("soot-dark-reduced-trio")
        fixture.command("settings")
        fixture.wait(lambda _: (fixture.root / "settings-corner.png").exists())
        fixture.command("compact")
        check("compact-hides-corner", lambda s: s["fullness"] < .001 and not corner(s)["visible"])
        fixture.capture("compact-unchanged")
        fixture.command("full")
        check("full-returns-cat-only", lambda s: corner(s)["visible"] and not corner(s)["open"])
        state = fixture.state()
        assert state["viewport"][0] == state["viewport"][1], state
        assert state["full_ui"]["presented_geometry"]["surface"] == 200, state
    finally:
        if fixture.process.poll() is None:
            fixture.close()
    fixture = Fixture(exe, output / "restart", preferences)
    try:
        check("restart-retains-cat-and-trio", lambda s: corner(s)["cat_appearance"] == "soot" and len(corner(s)["buttons"]) == 3)
    finally:
        if fixture.process.poll() is None:
            fixture.close()
    (output / "receipt.json").write_text(json.dumps(dict(identity, status="complete", checks=results),
        indent=2), encoding="utf-8")
    print(json.dumps(dict(checks=len(results), receipt=str(output / "receipt.json"))))


if __name__ == "__main__":
    main()
