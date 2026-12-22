"""QA-only fixed screen task. Run via gentle-dot-smoke.py in a fresh Xvfb display."""

import json
import os
import subprocess
import time
from pathlib import Path


def build_tile(root):
    source = r"""
#include <X11/Xlib.h>
#include <X11/Xatom.h>
#include <unistd.h>
int main(void) {
    alarm(18);
    Display *d=XOpenDisplay(NULL);
    if(!d) return 1;
    Window w=XCreateSimpleWindow(d, DefaultRootWindow(d),30,40,240,120,0,0,0xff0000);
    XStoreName(d,w,"Gentle Dot test tile");
    unsigned long pid=getpid();
    XChangeProperty(d,w,XInternAtom(d,"_NET_WM_PID",False),XA_CARDINAL,32,PropModeReplace,(unsigned char *)&pid,1);
    XSelectInput(d,w,ButtonPressMask);
    XMapWindow(d,w);
    for(;;){
        XEvent e;
        XNextEvent(d,&e);
        if(e.type==ButtonPress){
            XSetWindowBackground(d,w,0x008000);
            XClearWindow(d,w);
            XFlush(d);
        }
    }
}
"""
    subprocess.run(
        ["cc", "-x", "c", "-", "-o", str(root / "tile"), "-lX11"],
        input=source,
        text=True,
        check=True,
    )


def exercise(root, emit):
    from PIL import Image

    binary = (root / "program").read_text()

    def operation(**command):
        result = subprocess.run(
            [binary, "--screen", "--json", json.dumps(command)],
            capture_output=True,
            timeout=12,
            check=False,
            env={
                **os.environ,
                "TMPDIR": str(root),
                "GENTLE_SHELL_GPUI_DATA_DIR": str(root / "data"),
            },
        )
        data = json.loads(result.stdout)
        if "error" in data:
            raise RuntimeError(data["error"])
        return data["ok"]

    def message(text):
        msg = {
            "role": "assistant",
            "content": [{"type": "text", "text": text}],
            "stopReason": "stop",
        }
        emit(type="message_start", message=msg)
        emit(type="message_end", message=msg)

    message("Checking the test tile")
    browser_fixture(root, binary)
    timings = []
    for attached in (False, True):
        result = operation(op="launch", command=[str(root / "tile")], wait=6)
        pid = result["pid"]
        try:
            target = result["window"]
            if not (
                target["launched"]
                and target["pid"] == pid
                and target["title"] == "Gentle Dot test tile"
            ):
                raise RuntimeError("Unexpected target")
            window = target["window"]
            time.sleep(0.25)
            start = time.monotonic_ns()
            click = operation(
                op="click", window=window, x=100, y=55, screenshot=attached
            )
            if attached:
                shot = click["screenshot"]
            else:
                time.sleep(0.06)
                shot = operation(op="screenshot", window=window)
            captured = time.monotonic_ns()
            path = Path(shot["path"])
            if shot["window"] != window or path.parent.resolve() != root.resolve():
                raise RuntimeError("Unexpected screenshot")
            with Image.open(path) as image:
                red, green, blue = image.getpixel((160, 65))
            path.unlink()
            if not green > max(red, blue) + 50:
                raise RuntimeError("Tile did not change")
            timings.append(
                [(captured - start) / 1e6, (time.monotonic_ns() - captured) / 1e6]
            )
        finally:
            operation(op="quit", pid=pid)
    (root / "metrics").write_text(json.dumps([timings, time.monotonic_ns()]))
    message("Green tile verified")


def prepare(root, app):
    # Never use an interactive desktop. Require a dedicated Xvfb process
    # and check its display number before opening the isolated test app.
    pid = int(os.environ["GENTLE_DOT_XVFB_PID"])
    command = (Path("/proc") / str(pid) / "cmdline").read_bytes().split(b"\0")
    display = os.environ["DISPLAY"]
    if (
        Path(command[0].decode()).name != "Xvfb"
        or display not in (command[1].decode(), "127.0.0.1" + command[1].decode())
        or os.getenv("WAYLAND_DISPLAY")
    ):
        raise RuntimeError("Use a fresh isolated Xvfb display")
    build_tile(root)
    (root / "program").write_text(str(app))


def check_panel(drive, root, main, events):
    drive("type Check the test tile")
    drive("wait 350")
    drive('click label:"Send message"')
    drive("wait 700")
    for _ in range(3):
        if drive('find label:"yes"')["count"]:
            break
        drive('click label:"Review request"')
        drive("wait 500")
    drive('click label:"no"')
    drive("wait 800")
    assert (root / "events").read_text().splitlines()[-1].endswith(" denied")
    assert not (root / "metrics").exists()
    drive('click label:"Message"')
    drive("wait 500")
    drive("type Check the test tile")
    drive("wait 350")
    drive('click label:"Send message"')
    drive("wait 700")
    for _ in range(3):
        if drive('find label:"yes"')["count"]:
            break
        drive('click label:"Review request"')
        drive("wait 500")
    assert not (root / "metrics").exists()
    drive('click label:"yes"')
    for _ in range(160):
        if (root / "metrics").exists():
            break
        drive("wait 100")
    timings, stamp = json.loads((root / "metrics").read_text())
    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
    windows = [
        l.split()[0]
        for l in tree.splitlines()
        if "360x440" in l and '"dev.gentle-shell.gpui"' in l
    ]
    if len(windows) != 1:
        raise RuntimeError("Expected the synthetic profile's Dot")
    for _ in range(4):
        drive("wait 100")
        png = subprocess.check_output(
            ["import", "-window", windows[0], "-resize", "300%", "png:-"]
        )
        captured = time.monotonic_ns()
        result = (
            subprocess.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "6"], input=png
            )
            .decode()
            .lower()
        )
        print("DOT TEXT", result, flush=True)
        if "green" in result and "verified" in result and "checking" in result:
            break
    else:
        raise AssertionError("Missing progress or result")
    print(
        "SCREEN_MS separate, attached [action_to_capture, capture_to_check]",
        timings,
        "result_to_sample",
        (captured - stamp) / 1e6,
    )
    drive('click label:"Stop"')
    drive('click label:"Confirm stop"')
    drive("wait 1000")
    drive("click id:restore-main")
    drive(f"target {main}")
    drive("wait 700")
    drive("key escape")
    drive("wait 600")
    assert drive("find role:multilinetextinput")["elements"][0]["value"] == "draft"
    pid = events[0].split()[0]
    assert (root / "events").read_text().splitlines() == [
        pid + " " + label
        for label in [
            "started",
            "working",
            "finished",
            "requested",
            "denied",
            "requested",
            "approved",
            "verified",
            "clear_queue",
            "abort",
        ]
    ]
    print(
        "PASS: approved screen fixture, progress and result, one stop, main draft preserved"
    )
    drive("quit")


def browser_fixture(root, binary):
    """Only a local synthetic page. No profile selection or account access."""
    import re
    from http.server import BaseHTTPRequestHandler, HTTPServer
    from threading import Thread

    class Page(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-type", "text/html")
            self.end_headers()
            self.wfile.write(
                b"""<button onclick="this.textContent='Checked'">Check</button>"""
            )

    with HTTPServer(("127.0.0.1", 0), Page) as server:
        url = f"http://127.0.0.1:{server.server_port}/"
        tab = "dot-test"

        def browser(**params):
            result = subprocess.run(
                [binary, "--browser", "--json", json.dumps(params)],
                capture_output=True,
                check=True,
                timeout=15,
                env={**os.environ, "GENTLE_SHELL_GPUI_DATA_DIR": str(root / "data")},
            )
            return json.loads(result.stdout)["ok"]

        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            browser(op="open", name=tab, url=url)
            try:
                for _ in range(12):
                    time.sleep(0.25)
                    tree = browser(op="snapshot", tab=tab)
                    button = re.search(
                        r'button "Check" \[ref=(e[0-9]+)\]', tree["tree"]
                    )
                    if tree.get("url") == url and button:
                        break
                else:
                    raise RuntimeError("Missing fixture button")
                browser(op="act", action="click", tab=tab, target=button[1])
                updated = browser(op="snapshot", tab=tab)
                if (
                    updated.get("url") != url
                    or 'button "Checked"' not in updated["tree"]
                ):
                    raise RuntimeError("Local browser check failed")
            finally:
                browser(op="close", tab=tab)
        finally:
            server.shutdown()
            worker.join()
