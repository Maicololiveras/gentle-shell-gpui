"""Run the debug Kit driver against a temporary profile and synthetic RPC peer."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def fixture():
    if "--mode" not in sys.argv:
        if any("printf %s" in x and "$HOME" in x for x in sys.argv):
            # The simulated command host speaks POSIX, even on a Windows desktop.
            # Its virtual filesystem is never accessed on the real machine.
            print("/fixture")
            return
        print(
            "/fixture/gentle-shell"
            if "command -v gentle-shell" in sys.argv
            else "5.3.0"
        )
        return
    root = Path(__file__).parent

    def trace(name):
        with (root / "events").open("a", encoding="utf-8") as log:
            print(os.getpid(), name, file=log)

    def emit(**values):
        print(json.dumps(values), flush=True)

    screen = (root / "program").exists()
    waiting = None
    attempt = 0
    cancellable = False
    trace("started")
    for line in sys.stdin:
        request = json.loads(line)
        command = request["type"]
        if command in {
            "set_model",
            "set_thinking_level",
            "login",
            "auth",
            "apply_profile",
            "voice_start",
            "voice_toggle",
        } or command.startswith("voice_"):
            trace("unexpected-" + command)
        if command == "extension_ui_response":
            if screen:
                if not waiting or request.get("id") != waiting:
                    raise RuntimeError("Stale fixture request")
                waiting = None
                if request.get("confirmed") is not True:
                    trace("denied")
                    emit(type="agent_end", messages=[])
                    emit(type="agent_settled")
                    continue
                trace("approved")
                import gentle_dot_screen

                gentle_dot_screen.exercise(root, emit)
                trace("verified")
                continue
            assert request["id"] == "question" and request["confirmed"] is False
            trace("declined")
            emit(type="agent_end", messages=[])
            emit(type="agent_settled")
            for i in range(64):
                emit(type="queue_update", steering=[f"waiting-{i}"], followUp=["later"])
            for _ in range(500):
                if (root / "drain").exists():
                    break
                time.sleep(0.02)
            (root / "drained").write_text(str(time.monotonic_ns()))
            emit(type="queue_update", steering=[], followUp=[])
            continue
        data = {
            "get_state": {
                "sessionId": "dot-fixture",
                "sessionFile": str(root / "session.jsonl"),
                "isStreaming": False,
                "model": {
                    "id": "simulated",
                    "provider": "test-connector",
                    "name": "Fixture",
                },
                "thinkingLevel": "high",
            },
            "get_messages": {"messages": []},
            "get_available_models": {"models": []},
            "get_commands": {"commands": []},
        }.get(command, {})
        emit(
            type="response",
            id=request.get("id"),
            command=command,
            success=True,
            data=data,
        )
        if command in {"abort", "clear_queue", "abort_bash"}:
            if cancellable and command == "clear_queue":
                trace("clear_queue")
            elif cancellable and command == "abort":
                cancellable = False
                trace("aborted")
                emit(type="agent_end", messages=[])
                emit(type="agent_settled")
            elif screen:
                trace(command)
                if command == "abort":
                    emit(type="agent_end", messages=[])
                    emit(type="agent_settled")
            else:
                trace("unexpected-stop")
        if (
            screen
            and command == "prompt"
            and request.get("message") == "Check the test tile"
        ):
            trace("requested")
            attempt += 1
            waiting = f"tile-{attempt}"
            emit(type="agent_start")
            emit(
                type="extension_ui_request",
                id=waiting,
                method="confirm",
                title="Fixture only",
                message="Check a local test page and click two temporary tiles in Xvfb?",
            )
            continue
        if command == "prompt" and request.get("message") == "assist":
            trace("assist")
            emit(type="agent_start")
            emit(type="agent_end", messages=[])
            emit(type="agent_settled")
        elif command == "prompt" and request.get("message") == "hello":
            trace("hello")
            (root / "asked").write_text(str(time.monotonic_ns()))
            emit(type="agent_start")
            emit(
                type="extension_ui_request",
                id="question",
                method="confirm",
                title="Fixture",
                message="Continue fixture?",
            )
        elif command == "prompt" and request.get("message") == "cancel fixture":
            cancellable = True
            trace("cancellable")
            emit(type="agent_start")
        elif command == "prompt" and request.get("message") == "draft":
            trace("draft")
        elif command == "prompt" and request.get("message") == "dot-test":
            emit(type="agent_start")
            trace("working")
            for _ in range(1200):
                if (root / "release").exists():
                    break
                time.sleep(0.1)
            emit(type="agent_end", messages=[])
            emit(type="agent_settled")
            trace("finished")
        elif command == "prompt" and request.get("message") == "mainB\nsecond":
            trace("multiline")
            emit(type="agent_start")
            emit(type="agent_end", messages=[])
            emit(type="agent_settled")
        elif command == "prompt":
            trace("unexpected-prompt")


def windows_dot_bounds(pid, move_to=None, *, drag_to=None):
    import ctypes as c
    from ctypes import wintypes as w

    class Monitor(c.Structure):
        _fields_ = [("size", w.DWORD), ("bounds", w.RECT), ("work", w.RECT), ("flags", w.DWORD)]

    user = c.WinDLL("user32", use_last_error=True)
    user.MonitorFromWindow.restype = w.HANDLE
    user.SetThreadDpiAwarenessContext.restype = w.HANDLE
    previous = user.SetThreadDpiAwarenessContext(w.HANDLE(-4))
    matches = []

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(handle, _):
        owner = w.DWORD()
        hwnd = w.HWND(handle)
        user.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd):
            title = c.create_unicode_buffer(64)
            user.GetWindowTextW(hwnd, title, len(title))
            if title.value == "Gentle Dot":
                matches.append(hwnd)
        return True

    try:
        assert user.EnumWindows(collect, 0)
        hwnd, = matches
        if drag_to is not None:
            # Target only this fixture. Move beyond the hitbox without touching the physical cursor.
            start = w.RECT()
            assert user.GetWindowRect(hwnd, c.byref(start))
            center = (start.right - start.left) // 2
            dx, dy = drag_to[0] - start.left, drag_to[1] - start.top
            for message, buttons, x, y in (
                (0x0200, 0, center, center),  # hover
                (0x0201, 1, center, center),  # left down
                (0x0200, 1, center + dx, center + dy),
                (0x0202, 0, center, center),  # left up
            ):
                assert user.PostMessageW(hwnd, message, buttons, (x & 0xffff) | ((y & 0xffff) << 16))
        if move_to is not None:
            # Exercise WM_MOVE on this isolated fixture without moving the user's mouse.
            assert user.SetWindowPos(hwnd, None, *move_to, 0, 0, 0x0015)
        bounds = w.RECT()
        assert user.GetWindowRect(hwnd, c.byref(bounds))
        monitor = Monitor(c.sizeof(Monitor))
        screen = w.HANDLE(user.MonitorFromWindow(hwnd, 2))
        assert user.GetMonitorInfoW(screen, c.byref(monitor))
        inset = (12 * user.GetDpiForWindow(hwnd) + 48) // 96
        return bounds.left, bounds.top, bounds.right, bounds.bottom, monitor.work, inset
    finally:
        user.SetThreadDpiAwarenessContext(w.HANDLE(previous))


def smoke(root):
    exe = ".exe" if os.name == "nt" else ""
    target = Path(os.environ.get("DOT_TEST_BIN", "target/debug")).resolve()
    app = target / ("gentle-shell-gpui" + exe)
    server = target / ("gentle-shell-server" + exe)
    assert app.is_file() and server.is_file()
    peer = root / "fixture.py"
    shutil.copyfile(__file__, peer)
    if "--screen-fixture" in sys.argv:
        if "--command" not in sys.argv or not __debug__:
            raise RuntimeError("Use the command fixture with assertions enabled")
        import gentle_dot_screen

        gentle_dot_screen.prepare(root, app)
        shutil.copyfile(gentle_dot_screen.__file__, root / "gentle_dot_screen.py")
    folder = root / "workspace"
    folder.mkdir()
    if "--command" in sys.argv:
        (root / "data").mkdir()
        (root / "data/settings.json").write_text(
            json.dumps(
                {
                    "backend": {
                        "kind": "command",
                        "prefix": [sys.executable, str(peer), "--fixture"],
                    }
                }
            )
        )
    env = {
        k: v
        for k, v in os.environ.items()
        if k
        in {
            "PATH",
            "SystemRoot",
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "PATHEXT",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XAUTHORITY",
            "XDG_RUNTIME_DIR",
            "XDG_DATA_DIRS",
            "VK_DRIVER_FILES",
            "LD_LIBRARY_PATH",
            "LANG",
            "DOT_TEST_ROOT",
            "TMPDIR",
            "TEMP",
            "TMP",
        }
    }
    env.update(
        HOME=str(root),
        APPDATA=str(root),
        LOCALAPPDATA=str(root),
        USERPROFILE=str(root),
        GENTLE_SHELL_BIN=sys.executable,
        GENTLE_SHELL_ARGS=f'"{peer}" --fixture',
        GENTLE_SHELL_HOME=str(root / "agent"),
        GENTLE_SHELL_NO_AUTO_SETUP="1",
        GENTLE_SHELL_GPUI_DATA_DIR=str(root / "data"),
        GENTLE_SHELL_SERVER_DIR=str(root / "data/server"),
        GPUI_KIT_DRIVER="stdin",
        GPUI_KIT_DRIVER_FOREGROUND="1",
    )
    if "--theme" in sys.argv:
        import base64

        # Seed an already approved thumbnail in this disposable profile.
        sample = Path(__file__).resolve().parents[1] / "docs/examples/rose.themedot"
        subprocess.run([app, "--themedot", "validate", sample], env=env, check=True)
        avatar = base64.b64decode(
            json.loads(sample.read_text())["avatar"], validate=True
        )
        (root / "data/gentle-dot-v1.png").write_bytes(avatar)
    started = time.monotonic_ns()
    process = subprocess.Popen(
        [app, folder, "-p", "dot-test"],
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        encoding="utf-8",
    )

    def drive(command):
        print(">", command, flush=True)
        print(command, file=process.stdin, flush=True)
        line = process.stdout.readline()
        print(line[:320], flush=True)
        result = json.loads(line)
        assert result.get("ok"), result
        return result

    def select_local(index, count, *, log_inventory=False):
        labels = drive("find role:button")["elements"]
        targets = [
            el for el in labels if (el.get("label") or "").startswith("Local · ")
        ]
        if log_inventory:
            print("INVENTORY", [(el["label"], el["bounds"]) for el in targets])
        assert len(targets) == count
        row = targets[index]["bounds"]
        drive(f"click {row['x'] + 10} {row['y'] + 10}")
        drive("wait 450")

    def assert_no_target():
        for label in ["Open", "Stop", "Message", "Send message", "Review request"]:
            assert drive(f'find label:"{label}"')["count"] == 0

    try:
        if "--idle" in sys.argv:
            for _ in range(120):
                if drive("windows")["windows"]:
                    break
                drive("wait 20")
            else:
                raise AssertionError("No main window")
            startup = (time.monotonic_ns() - started) / 1e6
        drive("wait 1800")
        initial = drive("windows")["windows"]
        assert len(initial) == 1
        main = initial[0]["id"]
        if drive('find label:"Skip for now"').get("count"):
            drive('click label:"Skip for now"')
        drive("wait 3000")
        if drive('find label:"Open agent"').get("count"):
            drive('click label:"Open agent"')
            drive("wait 4000")
        for _ in range(30):
            if (root / "events").exists() and "working" in (
                root / "events"
            ).read_text():
                break
            drive("wait 500")
        else:
            print([e.get("label") for e in drive("find role:button")["elements"]])
            raise AssertionError("The isolated agent did not start its turn")
        if "--idle" in sys.argv:
            (root / "release").touch()
            drive("wait 2500")
            proc = Path("/proc") / str(process.pid)

            def cpu():
                values = (proc / "stat").read_text().split()
                return (int(values[13]) + int(values[14])) / os.sysconf("SC_CLK_TCK")

            t0 = time.monotonic()
            before = cpu()
            time.sleep(5)
            usage = (cpu() - before) * 100 / (time.monotonic() - t0)
            rss = (
                int((proc / "statm").read_text().split()[1])
                * os.sysconf("SC_PAGE_SIZE")
                / 1048576
            )
            print(
                "IDLE",
                target,
                round(startup, 1),
                round(usage, 2),
                round(rss, 1),
                len(list((proc / "fd").iterdir())),
                len(list((proc / "task").iterdir())),
            )
            assert len(drive("windows")["windows"]) == 1
            if "--active" in sys.argv:
                drive("key ctrl-,")
                drive("wait 500")
                drive('click label:"Gentle Dot"')
                drive('click label:"Both windows"')
                drive("wait 850")
                dot = next(w for w in drive("windows")["windows"] if w["id"] != main)
                drive(f"target {dot['id']}")
                for phase in ["ORB", "PANEL"]:
                    if phase == "PANEL":
                        drive("click 33 33")
                        drive("wait 800")
                    t0 = time.monotonic()
                    before = cpu()
                    time.sleep(5)
                    print(
                        phase,
                        round((cpu() - before) * 100 / (time.monotonic() - t0), 2),
                        round(
                            int((proc / "statm").read_text().split()[1])
                            * os.sysconf("SC_PAGE_SIZE")
                            / 1048576,
                            1,
                        ),
                        len(list((proc / "fd").iterdir())),
                        len(list((proc / "task").iterdir())),
                    )
            drive("quit")
            return
        drive("key ctrl-," if sys.platform != "darwin" else "key cmd-,")
        drive("wait 400")
        drive("key escape")
        drive("wait 600")
        for _ in range(3):
            drive("click role:multilinetextinput")
            drive("wait 600")
            field = drive("find role:multilinetextinput")["elements"][0]
            if not field["focused"]:
                continue
            if field["value"] == "":
                drive("type draft")
                drive("wait 800")
            if drive("find role:multilinetextinput")["elements"][0]["value"] == "draft":
                break
        else:
            raise AssertionError("Could not seed the composer draft")
        if "--pin" in sys.argv:
            drive("key ctrl-," if sys.platform != "darwin" else "key cmd-,")
            drive("wait 500")
            drive('click label:"Gentle Dot"')
            drive("click id:dot-privacy")
            drive("wait 400")
            drive("key escape")
            drive("wait 500")
            assert drive("find role:tab")["count"] == 1
            drive("click role:tab right")
            drive("wait 400")
            drive('click label:"Convert this session to Gentle Dot"')
            drive("wait 800")
            windows = drive("windows")["windows"]
            assert len(windows) == 2 and all(w["visible"] for w in windows)
            dot = next(w for w in windows if w["id"] != main)
            assert dot["width"] == dot["height"] == 66
            if sys.platform == "win32":
                orb = windows_dot_bounds(process.pid)
                left, top, right, bottom, work, inset = orb
                assert right == work.right - inset, (left, right, work.right, inset)
                assert abs(top + bottom - work.top - work.bottom) <= 1
                windows_dot_bounds(process.pid, drag_to=(work.left + 4 * inset, top))
                drive("wait 700")
                saved = windows_dot_bounds(process.pid)[:4]
                assert saved[:2] == (work.left + inset, top), saved
                settings = json.loads((root / "data/settings.json").read_text(encoding="utf-8"))
                assert settings["gentleDotPosition"] == list(saved[:2])
                print("DOCK", right, saved, inset)
            drive(f"target {main}")
            drive("key cmd-t" if sys.platform == "darwin" else "key ctrl-t")
            drive("wait 3500")
            assert drive("find role:tab")["count"] == 2

            def records():
                return (root / "events").read_text().splitlines()

            for _ in range(30):
                if len(records()) >= 3:
                    break
                drive("wait 200")
            a, working, b = records()
            a, b = a.split()[0], b.split()[0]
            assert a != b and working == a + " working"
            drive("click role:multilinetextinput")
            drive("wait 300")
            drive("type mainB")
            drive("wait 500")
            assert (
                drive("find role:multilinetextinput")["elements"][0]["value"] == "mainB"
            )
            drive(f"target {dot['id']}")
            if sys.platform == "win32":
                # Expand before the 300 ms settle timer, then reopen from that edge.
                windows_dot_bounds(process.pid, (left - 4 * inset, top))
                saved = (left, top, right, bottom)
            drive("click 33 33 right")
            drive("wait 800")
            drive("windows")
            assert all(w["visible"] for w in drive("windows")["windows"])
            assert drive('find label:"Stop"')["count"] == 1
            assert drive('find id:dot-files')["count"] == 0
            assert drive('find id:dot-quick-chat')["count"] == 1
            assert drive('find id:dot-quick-settings')["count"] == 1
            assert drive('find id:dot-roster-assistant')["count"] == 1
            if sys.platform == "win32":
                x, y, r, btm, work, inset = windows_dot_bounds(process.pid)
                assert work.left <= x < r <= work.right and work.top <= y < btm <= work.bottom
            drive("click id:restore-main")
            drive(f"target {main}")
            drive("wait 600")
            drive("key ctrl-," if sys.platform != "darwin" else "key cmd-,")
            drive("wait 500")
            drive('click label:"Gentle Dot"')
            drive('click label:"Bubble only"')
            drive("wait 900")
            windows = drive("windows")["windows"]
            assert not next(w for w in windows if w["id"] == main)["visible"]
            dot = next(w for w in windows if w["id"] != main)
            drive(f"target {dot['id']}")
            if sys.platform == "win32":
                assert windows_dot_bounds(process.pid)[:4] == saved
            drive("click 33 33 right")
            drive("wait 700")
            assert records() == [a + " started", a + " working", b + " started"]
            assert_no_target()
            if sys.platform == "win32":
                settings = json.loads((root / "data/settings.json").read_text(encoding="utf-8"))
                assert settings["gentleDotPosition"] == list(saved[:2])
            # Configuration is already open behind the bubble. Never toggle it closed.
            drive("click id:dot-quick-settings")
            drive("wait 700")
            drive(f"target {main}")
            assert next(w for w in drive("windows")["windows"] if w["id"] == main)["visible"]
            assert drive('find label:"Bubble only"')["count"] == 1
            for choice in ("Always ask", "Always allow", "Deny"):
                assert drive(f'find label:"{choice}"')["count"] == 9
            drive(f"target {dot['id']}")
            drive("click 33 33 right")
            drive("wait 600")
            assert_no_target()
            select_local(1, 2)  # B is the second tab; A is still working.
            drive("click role:multilinetextinput")
            drive("wait 300")
            editor = "find role:multilinetextinput"
            first, = drive(editor)["elements"]
            recipient, = drive("find id:dot-recipient")["elements"]
            assert recipient["bounds"]["y"] < first["bounds"]["y"]
            drive("click id:dot-quick-chat")
            drive("wait 950")
            chat, = (w for w in drive("windows")["windows"] if w["id"] not in (main, dot["id"]))
            drive(f"target {chat['id']}")
            assert drive(editor)["elements"][0]["value"] == "mainB"
            assert records() == [a + " started", a + " working", b + " started"]
            drive(f"target {dot['id']}")
            drive("click 33 33 right")
            drive("wait 600")
            drive("click role:multilinetextinput")
            drive("wait 300")
            drive("key shift-enter")
            drive("wait 300")
            second, = drive(editor)["elements"]
            assert second["value"] == "\n"
            assert second["bounds"]["height"] > first["bounds"]["height"]
            drive("key backspace")
            drive("wait 300")
            restored, = drive(editor)["elements"]
            assert restored["value"] == "" and restored["bounds"] == first["bounds"]
            drive("wait 400")
            drive("type assist")
            drive("wait 500")
            drive('click label:"Toggle activity"')
            drive("wait 500")
            drive("click 33 33 right")
            drive("wait 600")
            drive('click label:"Send message"')
            drive("wait 900")
            assert records()[-1] == b + " assist"
            select_local(0, 2, log_inventory=True)
            assert drive('find label:"Stop"')["count"] == 1
            (root / "release").touch()
            drive("wait 900")
            drive("click id:restore-main")
            drive(f"target {main}")
            drive("wait 600")
            drive("key escape")
            drive("wait 500")
            assert (
                drive("find role:multilinetextinput")["elements"][0]["value"] == "mainB"
            )
            drive("click id:sidebar-tab-0-0 right")
            drive("wait 450")
            drive('click label:"Convert this session to Gentle Dot"')
            drive("wait 900")
            windows = drive("windows")["windows"]
            assert all(w["visible"] for w in windows)
            dot = next(w for w in windows if w["id"] != main)
            drive(f"target {dot['id']}")
            drive("click 33 33 right")
            drive("wait 650")
            drive("click role:multilinetextinput")
            drive("wait 350")
            drive("type hello")
            drive("wait 300")
            drive('click label:"Toggle activity"')
            drive("wait 550")
            drive("click 33 33 right")
            drive("wait 650")
            drive('click label:"Send message"')
            drive("wait 700")
            assert drive('find label:"Review request"')["count"] == 1
            assert records() == [
                a + " started",
                a + " working",
                b + " started",
                b + " assist",
                a + " finished",
                a + " hello",
            ]
            drive("click id:restore-main")
            drive(f"target {main}")
            drive("wait 500")
            drive("key escape")
            drive("wait 500")
            assert drive("windows")["windows"][0]["visible"]
            assert (
                drive("find role:multilinetextinput")["elements"][0]["value"] == "mainB"
            )
            drive("click id:sidebar-tab-0-0")
            drive("wait 800")
            assert (
                drive("find role:multilinetextinput")["elements"][0]["value"] == "draft"
            )
            # Pin B without selecting it. The rose must move B's real editor,
            # not open a fresh session or reuse the compact message field.
            before = records()
            drive("click id:sidebar-tab-0-1 right")
            drive("wait 450")
            drive('click label:"Convert this session to Gentle Dot"')
            drive("wait 900")
            windows = drive("windows")["windows"]
            assert len(windows) == 2 and all(w["visible"] for w in windows)
            dot = next(w for w in windows if w["id"] != main)
            drive(f"target {dot['id']}")
            drive("click 33 33")
            drive("wait 900")
            windows = drive("windows")["windows"]
            assert len(windows) == 3 and all(w["visible"] for w in windows)
            chat, = (w for w in windows if w["id"] not in {main, dot["id"]})
            assert chat["width"] == 400 and chat["height"] == 700, chat
            drive(f"target {chat['id']}")
            field, = drive("find role:multilinetextinput")["elements"]
            assert field["value"] == "mainB" and field["focused"]
            buttons = drive("find role:button")["elements"]
            assert not any(btn["label"].startswith(("Toggle Configuration", "Read the latest completed reply"))
                           for btn in buttons if btn.get("label")), "Unexpected extra Dot toolbar"
            drive("key end")
            drive("key shift-enter")
            drive("type second")
            drive("wait 400")
            field, = drive("find role:multilinetextinput")["elements"]
            assert field["value"] == "mainB\nsecond"
            assert records() == before
            drive("key enter")
            drive("wait 900")
            delivered = before + [b + " multiline"]
            assert records() == delivered
            assert drive("find role:multilinetextinput")["elements"][0]["value"] == ""
            drive("type returning")
            drive("wait 400")

            def check_appearance(percent, theme):
                drive("wait 700")
                settings = json.loads((root / "data/settings.json").read_text(encoding="utf-8"))
                assert settings["interfaceScale"] == percent / 100
                assert settings.get("theme", "Gentleman-Cute") == theme
                live = drive("windows")["windows"]
                assert {w["id"] for w in live} == {main, dot["id"], chat["id"]}
                assert all(w["visible"] for w in live)
                window = next(w for w in live if w["id"] == chat["id"])
                drive(f"target {chat['id']}")
                editor, = drive("find role:multilinetextinput")["elements"]
                assert editor["value"] == "returning"
                bounds = editor["bounds"]
                print("APPEARANCE", percent, theme, bounds)
                # Room for the unsent word and one 14px line at 1.5 line height.
                em = 14 * percent / 100
                assert bounds["width"] >= len(editor["value"]) * em
                assert bounds["height"] >= int(1.5 * em)
                assert 0 <= bounds["x"] <= window["width"] - bounds["width"]
                assert 0 <= bounds["y"] <= window["height"] - bounds["height"]
                assert records() == delivered
                drive(f"target {main}")
                return bounds

            drive(f"target {main}")
            drive("key cmd-," if sys.platform == "darwin" else "key ctrl-,")
            drive("wait 500")
            drive('click label:"Appearance"')
            drive("wait 500")
            drive('click label:"Typography"')
            drive("wait 500")
            for _ in range(2):
                drive("click id:interface-smaller")
                drive("wait 300")
            small = check_appearance(80, "Gentleman-Cute")
            for _ in range(7):
                drive("click id:interface-bigger")
                drive("wait 300")
            large = check_appearance(150, "Gentleman-Cute")
            assert small != large, "Detached editor did not respond to interface size"
            drive("click id:interface-reset")
            check_appearance(100, "Gentleman-Cute")
            drive('click label:"Themes"')
            drive("wait 700")
            for theme in ("Studio Light", "Gentleman-Cute"):
                drive(f'click label:"{theme}"')
                check_appearance(100, theme)
            drive("key escape")
            drive("wait 500")
            drive(f"target {dot['id']}")
            drive("click 33 33 right")
            drive("wait 650")
            drive("click id:restore-main")
            drive(f"target {main}")
            drive("wait 900")
            restored, = drive("windows")["windows"]
            assert restored["id"] == main and restored["visible"]
            assert drive("find role:multilinetextinput")["elements"][0]["value"] == "draft"
            drive("click id:sidebar-tab-0-1")
            drive("wait 800")
            assert (
                drive("find role:multilinetextinput")["elements"][0]["value"] == "returning"
            )
            assert records() == delivered
            print(
                "PASS: right-click pinned A over B, global B chatted while A ran, drafts and separate deliveries",
                records(),
            )
            drive("quit")
            return
        drive("key ctrl-," if sys.platform != "darwin" else "key cmd-,")
        drive("wait 500")

        drive('click label:"Gentle Dot"')
        assert len(drive("windows")["windows"]) == 1
        if "--theme" in sys.argv:
            drive("click id:dot-privacy")
            drive("wait 400")
        drive('click label:"Both windows"')
        drive("wait 700")
        both = drive("windows")["windows"]
        if "--geometry" in sys.argv:
            # Only the dedicated Xvfb started by this test or the hosted CI job.
            if "GENTLE_DOT_XVFB_PID" in os.environ:
                pid = int(os.environ["GENTLE_DOT_XVFB_PID"])
            elif (
                os.environ.get("GITHUB_ACTIONS") == "true"
                and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            ):
                pid = next(
                    int(p)
                    for p in subprocess.check_output(
                        ["pgrep", "-x", "Xvfb"], text=True
                    ).split()
                    if (Path("/proc") / p / "cmdline")
                    .read_bytes()
                    .split(b"\0")[1]
                    .decode()
                    == os.environ["DISPLAY"]
                )
            else:
                raise RuntimeError("Use a dedicated disposable Xvfb")
            cmd = (Path("/proc") / str(pid) / "cmdline").read_bytes().split(b"\0")
            assert Path(cmd[0].decode()).name == "Xvfb" and os.environ["DISPLAY"] in (
                cmd[1].decode(),
                "127.0.0.1" + cmd[1].decode(),
            )
            tree = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
            handle = next(
                line.split()[0]
                for line in tree.splitlines()
                if "66x66" in line and "Gentle Dot" in line
            )
            info = subprocess.check_output(
                ["xwininfo", "-id", handle, "-shape"], text=True
            )
            assert "Window shape extents:  66x66" in info and "Border width: 0" in info
            assert "_NET_WM_STATE_ABOVE" in subprocess.check_output(
                ["xprop", "-id", handle, "_NET_WM_STATE"], text=True
            )

            def mouse(*args):
                return subprocess.check_output(["xdotool", *map(str, args)], text=True)

            def geometry():
                return dict(
                    v.split("=")
                    for v in mouse("getwindowgeometry", "--shell", handle).splitlines()
                )

            def root_pixel():
                return subprocess.check_output(
                    [
                        "import",
                        "-window",
                        "root",
                        "-crop",
                        "66x66+550+405",
                        "-depth",
                        "8",
                        "rgb:-",
                    ]
                )

            # Give both pixel samples a stationary, separate app underneath.
            # A hovered GPUI button or blinking caret would otherwise be part of the diff.
            underneath = subprocess.Popen(
                [
                    "xmessage",
                    "-title",
                    "Dot fixture",
                    "-geometry",
                    "490x280+400+300",
                    "Synthetic window",
                ]
            )
            drive("wait 600")
            assert underneath.poll() is None
            mouse("windowmove", handle, 550, 405)
            drive("wait 700")
            print("BEFORE", geometry())

            def hit(x, y):
                mouse("mousemove", x, y)
                return mouse("getmouselocation", "--shell").split("WINDOW=")[-1].strip()

            corner = hit(551, 406)
            center = hit(583, 438)
            assert center != corner
            print("HIT TEST", corner, center)
            mouse("mousemove", 1100, 900)
            drive("wait 300")
            shot = root_pixel()
            subprocess.run(
                [
                    "import",
                    "-window",
                    "root",
                    str(Path(os.environ.get("DOT_TEST_ROOT", root)) / "desktop.png"),
                ],
                check=True,
            )
            mouse(
                "mousemove",
                583,
                438,
                "mousedown",
                1,
                "sleep",
                "0.15",
                "mousemove",
                597,
                450,
                "sleep",
                "0.25",
                "mousemove",
                728,
                604,
                "sleep",
                "0.2",
                "mouseup",
                1,
            )
            drive("wait 500")
            moved = geometry()
            print("AFTER", moved)
            assert moved["WIDTH"] == moved["HEIGHT"] == "66" and int(moved["X"]) > 600
            assert hit(551, 406) == hit(583, 438) == corner
            mouse("mousemove", 1100, 900)
            drive("wait 300")
            beneath = root_pixel()
            underneath.terminate()
            underneath.wait(timeout=5)
            drive("wait 400")
            changed = {
                (i % 66, i // 66)
                for i in range(66 * 66)
                if shot[i * 3 : i * 3 + 3] != beneath[i * 3 : i * 3 + 3]
            }
            print("SILHOUETTE", len(changed))
            assert 2750 < len(changed) < 3600 and all(
                (x - 32.5) ** 2 + (y - 32.5) ** 2 < 35**2 for x, y in changed
            )
            print(
                "PASS: circular silhouette, drag without opening, borderless and above"
            )
        assert len(both) == 2 and all(w["visible"] for w in both)
        drive(f"target {main}")
        drive('click label:"Compact panel"')
        drive("wait 600")
        assert (
            next(w for w in drive("windows")["windows"] if w["id"] != main)["height"]
            > 300
        )
        if "--theme" in sys.argv:
            # Only in an isolated Xvfb display. Sample a background pixel in each
            # sandbox window, never the root window or a user desktop.
            def pixel(size, point, area="1x1"):
                tree = subprocess.check_output(
                    ["xwininfo", "-root", "-tree"], text=True
                )
                matches = [
                    line.split()[0]
                    for line in tree.splitlines()
                    if size in line and '"dev.gentle-shell.gpui"' in line
                ]
                assert len(matches) == 1
                return subprocess.check_output(
                    [
                        "import",
                        "-window",
                        matches[0],
                        "-crop",
                        area + point,
                        "-depth",
                        "8",
                        "rgb:-",
                    ]
                )

            def colors():
                return pixel("1280x820", "+1050+150"), pixel("360x440", "+15+300")

            drive('click label:"Appearance"')
            drive("wait 500")
            drive('click label:"Themes"')
            drive("wait 700")

            def mark():
                return pixel("360x440", "+126+12", "32x32")

            before = colors()
            first_mark = mark()
            drive("click 461 673")
            drive("wait 900")
            after = colors()
            assert (root / "data/gentle-dot-v1.png").read_bytes() == avatar
            print("THEME", before, after)
            assert all(
                len(a) == len(b) == 3 and min(b) > max(a) + 80
                for a, b in zip(before, after)
            )
            assert {w["id"] for w in drive("windows")["windows"]} == {
                w["id"] for w in both
            }
            second_mark = mark()

            def highlights(mark):
                return sum(
                    1
                    for r, g, b in zip(mark[::3], mark[1::3], mark[2::3])
                    if r - g > 70 and r - b > 30
                )

            assert min(highlights(first_mark), highlights(second_mark)) > 50
            if not drive('find label:"Gentle Dot"')["count"]:
                drive('click label:"General"')
                drive("wait 400")
            drive('click label:"Gentle Dot"')
            drive("wait 500")
            baseline = colors()
            drive("click id:dot-reset")
            drive("wait 700")
            assert not (root / "data/gentle-dot-v1.png").exists()
            restored = mark()
            print(
                "AVATAR",
                highlights(first_mark),
                highlights(second_mark),
                highlights(restored),
            )
            assert highlights(restored) < 20 and baseline == colors()
            print("PASS: same avatar on two themes, two avatars on one theme")
            drive("quit")
            return
        drive('click label:"Bubble"')
        drive("wait 600")
        assert (
            next(w for w in drive("windows")["windows"] if w["id"] != main)["height"]
            < 200
        )
        for cycle in range(2):
            if cycle:
                drive("click id:dot-privacy")
                drive("wait 350")
            drive('click label:"Bubble only"')
            drive("wait 900")
            windows = drive("windows")["windows"]
            assert len(windows) == 2
            assert not next(w for w in windows if w["id"] == main)["visible"]
            dot = next(w for w in windows if w["id"] != main)
            if cycle == 0:
                assert dot["id"] in {w["id"] for w in both}
            assert dot["visible"]
            drive(f"target {dot['id']}")
            if cycle == 0 and "--geometry" in sys.argv:
                import gentle_dot_screen

                gentle_dot_screen.build_tile(root)
                tile = subprocess.Popen([root / "tile"])
                try:
                    drive("wait 700")
                    xid = mouse(
                        "search", "--name", "^Gentle Dot test tile$"
                    ).splitlines()[0]
                    mouse("windowmove", xid, 500, 380)
                    mouse("windowmove", handle, 550, 405)
                    mouse("windowactivate", "--sync", xid)
                    drive("wait 500")
                    assert mouse("getactivewindow").strip() == xid
                    assert geometry()["WIDTH"] == "66"
                    red = root_pixel()
                    assert (
                        red[:3] == bytes([255, 0, 0])
                        and red[(33 * 66 + 33) * 3 : (33 * 66 + 33) * 3 + 3] != red[:3]
                    )
                    mouse("mousemove", 551, 406, "click", 1)
                    drive("wait 400")
                    green = root_pixel()
                    assert green[:3] == bytes([0, 128, 0])
                    assert geometry()["WIDTH"] == "66"
                    subprocess.run(
                        [
                            "import",
                            "-window",
                            "root",
                            str(
                                Path(os.environ.get("DOT_TEST_ROOT", root))
                                / "over-tile.png"
                            ),
                        ],
                        check=True,
                    )
                    mouse("mousemove", 583, 438, "click", 1)
                    drive("wait 700")
                    assert int(geometry()["WIDTH"]) >= 350
                    print(
                        "PASS: minimized main, foreground tile took corner click, center opened chat"
                    )
                finally:
                    tile.terminate()
                    tile.wait(timeout=4)
            else:
                drive("click 33 33" if cycle == 0 else "click 33 33 right")
            drive("wait 500")
            assert_no_target()
            if cycle == 0:
                assert drive("find id:dot-files")["count"] == 0
                assert drive("find id:dot-voice")["count"] == 0
                assert drive("find id:dot-quick-chat")["count"] == 0
                assert drive("find id:dot-roster-assistant")["count"] == 0
                assert drive("find role:multilinetextinput")["count"] == 0
                for label in ["Open", "Stop", "Send message", "Review request"]:
                    assert drive(f'find label:"{label}"')["count"] == 0
            else:
                select_local(0, 1)
                # Arm, then restore without confirming. The worker must finish normally.
                assert drive('find id:dot-files')["count"] == 0
                drive('click label:"Stop"')
                assert drive('find label:"Confirm stop"')["count"] == 1
            drive("click id:restore-main")
            drive(f"target {main}")
            drive("wait 700")
            restored = drive("windows")["windows"]
            assert (
                len(restored) == 1
                and restored[0]["id"] == main
                and restored[0]["visible"]
            )
            drive(f"target {main}")
        drive("key escape")
        drive("wait 600")
        assert drive("find role:multilinetextinput")["elements"][0]["value"] == "draft"
        events = (root / "events").read_text().splitlines()
        print(events)
        assert events == [
            events[0].split()[0] + " started",
            events[0].split()[0] + " working",
        ]
        (root / "release").touch()
        drive("wait 800")
        assert (root / "events").read_text().splitlines() == events + [
            events[0].split()[0] + " finished"
        ]
        drive("key cmd-," if sys.platform == "darwin" else "key ctrl-,")
        drive("wait 500")
        drive('click label:"Gentle Dot"')
        drive('click label:"Both windows"' if "--screen-fixture" in sys.argv else 'click label:"Bubble only"')
        drive("wait 900")
        dot = next(w for w in drive("windows")["windows"] if w["id"] != main)
        drive(f"target {dot['id']}")
        drive("click 33 33 right")
        drive("wait 500")
        assert_no_target()
        select_local(0, 1)
        assert drive("find id:dot-files")["count"] == 1
        assert drive("find id:dot-voice")["count"] == 0
        drive("click role:multilinetextinput")
        drive("wait 500")
        if "--screen-fixture" in sys.argv:
            gentle_dot_screen.check_panel(drive, root, main, events)
            return
        drive("type hello")
        drive("wait 400")
        send_start = time.monotonic_ns()
        drive('click label:"Send message"')
        for _ in range(100):
            if drive('find label:"Review request"')["count"]:
                break
            drive("wait 25")
        else:
            raise AssertionError("No confirmation")
        visible = time.monotonic_ns()
        asked = int((root / "asked").read_text())
        print(
            "LATENCY_MS click_to_worker",
            (asked - send_start) / 1e6,
            "worker_to_review",
            (visible - asked) / 1e6,
        )
        drive('click label:"Review request"')
        drive("wait 400")
        drive('click label:"no"')
        drive("wait 800")
        assert drive('find label:"Review request"')["count"] == 0
        assert drive('find id:dot-files')["count"] == 0
        (root / "drain").touch()
        for _ in range(100):
            if drive('find id:dot-files')["count"]:
                break
            drive("wait 25")
        else:
            raise AssertionError("Queue did not drain")
        print(
            "QUEUE_MS drained_to_ready",
            (time.monotonic_ns() - int((root / "drained").read_text())) / 1e6,
        )
        # Use a separate turn so the prior unconfirmed Stop still has to finish normally.
        drive("click role:multilinetextinput")
        drive("type cancel fixture")
        drive('click label:"Send message"')
        drive("wait 700")
        drive('click label:"Stop"')
        drive("wait 300")
        assert (root / "events").read_text().splitlines()[-1].endswith(" cancellable")
        drive('click label:"Confirm stop"')
        drive("wait 800")
        assert drive('find label:"Confirm stop"')["count"] == 0
        assert (root / "events").read_text().splitlines()[-1].endswith(" aborted")
        drive("click id:restore-main")
        drive(f"target {main}")
        drive("wait 600")
        drive("key escape")
        drive("wait 600")
        assert drive("find role:multilinetextinput")["elements"][0]["value"] == "draft"
        drive("click role:multilinetextinput")

        drive('click label:"Send"')
        drive("wait 1200")
        assert (root / "events").read_text().splitlines() == events + [
            events[0].split()[0] + " finished",
            events[0].split()[0] + " hello",
            events[0].split()[0] + " declined",
            events[0].split()[0] + " cancellable",
            events[0].split()[0] + " clear_queue",
            events[0].split()[0] + " aborted",
            events[0].split()[0] + " draft",
        ]
        drive("quit")
        print(
            "PASS: three restorations, quick message and decline, same window, one worker, draft delivered once"
        )
    finally:
        if (root / "events").exists():
            print((root / "events").read_text(), flush=True)
        (root / "release").touch()
        (root / "drain").touch()
        if process.poll() is None:
            process.stdin.close()
            try:
                process.wait(timeout=4)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait(timeout=10)
        subprocess.run([server, "stop"], check=False, env=env, timeout=15)


if __name__ == "__main__":
    if "--fixture" in sys.argv:
        fixture()
    else:
        with tempfile.TemporaryDirectory(
            prefix="dot-", dir=os.environ.get("DOT_TEST_ROOT")
        ) as directory:
            smoke(Path(directory))
