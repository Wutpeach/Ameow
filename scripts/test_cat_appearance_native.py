"""Save, restart and capture all cats through the owned native settings transport.

Requires the app-update-fixture,screen-tools-fixture,notes-fixture debug build.
All rendering is GPUI on an owned, unfocused window. No system input or network.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import time

from PIL import Image, ImageChops
import psutil

from test_full_corner_native import Fixture, corner, fan_settled


CHOICES = ("classic", "ameow_blue", "apricot", "milk", "ginger", "soot", "huajuan", "waipi")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    os.environ["AMEOW_CAT_APPEARANCE_FIXTURE"] = "1"
    os.environ["AMEOW_CAT_APPEARANCE_TRAY"] = "1"
    report = {
        "exe": str(exe), "exe_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
        "method": "owned unfocused GPUI window and real isolated settings owner; actual position in captures",
        "limits": "Synthetic native input and empty queue. No physical input, real browser bridge, macOS or user experience acceptance.",
        "checks": [], "captures": [], "status": "running",
    }
    preferences = output / "preferences"
    fixture = None

    def save():
        (output / "receipt.json").write_text(json.dumps(report, indent=2), encoding="utf-8")

    def check(name, predicate):
        state = fixture.wait(predicate)
        report["checks"].append({"name": name, "state": state})
        save()
        return state

    def capture(name):
        time.sleep(.18)
        fixture.capture(name)
        path = fixture.root / (name + ".png")
        with Image.open(path) as frame:
            assert frame.getbbox(), "native capture was empty"
            size = list(frame.size)
        report["captures"].append({"path": str(path), "size": size,
                                    "state": fixture.state(),
                                    "sha256": hashlib.sha256(path.read_bytes()).hexdigest()})
        save()
        return path

    def movie(name, seconds):
        frames, samples = [], []
        started = time.monotonic()
        for index in range(round(seconds * 8)):
            time.sleep(max(0, started + index / 8 - time.monotonic()))
            frame_name = name + "-" + str(index).zfill(3)
            fixture.capture(frame_name)
            path = fixture.root / (frame_name + ".png")
            with Image.open(path) as frame:
                frames.append(frame.convert("RGB"))
            samples.append({"elapsed": time.monotonic() - started, "path": str(path), "state": fixture.state()})
        assert len({hashlib.sha256(frame.tobytes()).hexdigest() for frame in frames}) > 1, "native movie stayed frozen"
        assert len({sample["state"]["mascot_pose"] for sample in samples}) > 1, "native pose did not advance"
        durations = [max(1, round((b["elapsed"] - a["elapsed"]) * 1000)) for a, b in zip(samples, samples[1:])]
        durations.append(durations[-1])
        output_path = fixture.root / (name + ".gif")
        frames[0].save(output_path, save_all=True, append_images=frames[1:], duration=durations, loop=0)
        report.setdefault("movies", []).append({"path": str(output_path), "samples": samples,
                                                 "scope": "Actual GPUI window readback at configured 8fps sampling; not monitor cadence or physical input."})
        save()

    try:
        for choice in CHOICES:
            fixture = Fixture(exe, output / (choice + "-save"), preferences)
            fixture.command("pointer", x=500, y=500)
            check(choice + "-settings-ready", lambda s: bool(s["settings"]) and not s["settings_pending"])
            fixture.command("appearance", value=choice)
            check(choice + "-saved", lambda s: s["settings"]["cat_appearance"] == choice
                  and not s["settings_pending"] and corner(s)["cat_appearance"] == choice)
            for night in (False, True):
                fixture.command("theme", night=night)
                check(choice + ("-dark" if night else "-light"),
                      lambda s: s["night"] == night and not s["settings_pending"])
                expected_resource = {"classic": 102 if night else 101, "ameow_blue": 103,
                                     "apricot": 104, "milk": 105, "ginger": 106, "soot": 107, "huajuan": 108, "waipi": 109}[choice]
                check(choice + "-registered-shell-tray", lambda s: bool(s["tray"]) and
                      s["tray"]["resource"] == expected_resource and not s["tray"]["retry"] and s["tray"]["icon_loaded"])
                if choice in ("classic", "waipi"):
                    fixture.command("appearance-settings")
                    for stem in ("settings-appearance", "cat-menu"):
                        settings_path = fixture.root / (stem + ("-dark.png" if night else "-light.png"))
                        fixture.wait(lambda _: settings_path.exists())
                        if stem == "cat-menu":
                            state = json.loads(settings_path.with_suffix(".json").read_text(encoding="utf-8"))
                            menu = next(s for s in state["selects"] if s["id"] == "tray-icon-menu")
                            assert menu["open"] and state["cat_appearance"] == choice
                            assert menu["value"] == CHOICES.index(choice)
                            controls = {c["id"]: c["bounds"] for c in state["controls"]}
                            with Image.open(settings_path) as shot:
                                width, height = (v / state["scale_factor"] for v in shot.size)
                            for i in range(len(CHOICES)):
                                x, y, w, h = controls[f"tray-icon-menu-option-{i}"]
                                assert 0 <= x < x + w <= width and 0 <= y < y + h <= height
                                assert y + h <= controls["tray-icon-menu"][1]
                            trace = json.loads(settings_path.with_suffix(".trace.json").read_text(encoding="utf-8"))
                            initial = CHOICES.index(choice)
                            following = (initial + 1) % len(CHOICES)
                            assert trace[0]["menu"]["cursor"] == following, trace
                            assert trace[6]["menu"]["focused"], trace
                            assert [(step["menu"]["open"], step["menu"]["value"]) for step in trace] == [
                                (True, initial), (False, initial), (True, initial), (False, initial),
                                (True, initial), (True, initial), (False, following), (True, following), (False, len(CHOICES) - 1),
                            ], trace
                        report["captures"].append({"path": str(settings_path),
                                                   "sha256": hashlib.sha256(settings_path.read_bytes()).hexdigest()})
                    save()
                fixture.command("pointer", x=10, y=10)
                fixture.command("full")
                check(choice + "-full-settled", lambda s: s["fullness"] == 1 and corner(s)["visible"] and corner(s)["entry_progress"] == 1)
                capture(choice + ("-full-dark" if night else "-full-light"))
                fixture.command("pointer", x=500, y=500)
                fixture.command("compact")
                check(choice + "-compact-settled", lambda s: s["fullness"] == 0)
                first = capture(choice + ("-compact-dark" if night else "-compact-light"))
                if choice in ("classic", "ameow_blue", "apricot"):
                    for state in ("mascot-drowsy@3500", "mascot-knead@600", "mascot-knead@1020",
                                  "mascot-hide@1000", "mascot-slow-blink@1000", "mascot-observe@1000",
                                  "mascot-ears@260", "mascot-pass@300", "mascot-welcome@500"):
                        fixture.command("pose", state=state)
                        capture(choice + ("-dark-" if night else "-light-") + state.replace("mascot-", "").replace("@", "-"))
                    fixture.command("pose", state=None)
                if choice in ("milk", "ginger", "soot", "huajuan", "waipi"):
                    before = fixture.state()["mascot_pose"]
                    time.sleep(1.25)
                    second = capture(choice + ("-still-dark" if night else "-still-light"))
                    assert fixture.state()["mascot_pose"] == before, "crayon idle pose moved"
                    with Image.open(first) as a, Image.open(second) as b:
                        assert a.size == b.size and ImageChops.difference(a, b).getbbox() is None, "crayon pixels moved"
                    check(choice + "-static", lambda s: s["mascot_pose"] == before)
            fixture.close()
            fixture = Fixture(exe, output / (choice + "-restart"), preferences)
            check(choice + "-restarted", lambda s: bool(s["settings"])
                  and s["settings"]["cat_appearance"] == choice
                  and corner(s)["cat_appearance"] == choice)
            fixture.close()
            fixture = None

        fixture = Fixture(exe, output / "fan-and-idle", preferences)
        check("fan-settings-ready", lambda s: bool(s["settings"]) and not s["settings_pending"])
        fixture.command("appearance", value="soot")
        check("fan-soot-confirmed", lambda s: not s["settings_pending"] and corner(s)["cat_appearance"] == "soot")
        fixture.command("pointer", x=178, y=178)
        check("inward-fan-opens", fan_settled)
        capture("soot-inward-fan")
        fixture.command("window-drag", active=True)
        check("drag-keeps-cat", lambda s: corner(s)["visible"] and not corner(s)["available"])
        capture("soot-during-drag")
        fixture.command("window-drag", active=False)
        fixture.command("pointer", x=500, y=500)
        time.sleep(.8)
        check("crayon-full-idle-no-animation-wake", lambda s: s["next_corner_wake_ms"] is None)
        process = psutil.Process(fixture.process.pid)
        start_cpu = sum(process.cpu_times()[:2])
        start = time.monotonic()
        time.sleep(3)
        report["idle_sample"] = {"wall_seconds": time.monotonic() - start,
                                  "process_cpu_seconds": sum(process.cpu_times()[:2]) - start_cpu,
                                  "scope": "whole debug fixture, including its 25ms evidence loop; not production idle CPU"}
        fixture.command("compact")
        check("compact-before-reduced", lambda s: s["fullness"] <= .001)
        fixture.command("appearance", value="classic")
        check("classic-before-reduced", lambda s: s["settings"]["cat_appearance"] == "classic" and not s["settings_pending"])
        fixture.command("reduced", value=True)
        check("reduced-classic-has-no-mascot-animation-wake", lambda s: s["reduced"] and s["mascot_next_wake_ms"] is None)
        fixture.command("reduced", value=False)
        fixture.command("visible", value=False)
        check("hidden-classic-has-no-mascot-animation-wake", lambda s: not s["visible"] and s["mascot_next_wake_ms"] is None)
        frozen = fixture.state()["mascot_pose"]
        time.sleep(1.2)
        check("hidden-pose-clock-stays-paused", lambda s: not s["visible"] and s["mascot_pose"] == frozen)
        fixture.command("visible", value=True)
        check("owned-window-restores-without-activation", lambda s: s["visible"] and not s["window_focused"])
        capture("classic-restored")
        fixture.command("pose", state=None)
        movie("classic-natural-idle", 8)
        fixture.command("performance", name="knead")
        movie("classic-knead-replay", 3.5)
        fixture.command("pose", state=None)
        report["status"] = "passed"
        save()
    except BaseException as error:
        report["status"] = "failed"
        report["error"] = repr(error)
        save()
        raise
    finally:
        if fixture is not None:
            fixture.close()
    print(json.dumps({"status": report["status"], "receipt": str(output / "receipt.json")}))


if __name__ == "__main__":
    main()
