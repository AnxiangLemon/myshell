"""Isolated Win32 regression for the actual portable executable.

Run on Windows with Python 3.11+. No input is sent to the desktop or to an
existing user window. Use a temporary --data-dir or an isolated portable copy.
"""

import argparse
import ctypes as ct
from ctypes import wintypes as wt
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
# Logical coordinates for the 960 × 620 test window, scaled by Client.mouse.
FIRST_GROUP_Y = 40 + 26 // 2
FIRST_TAB_Y = 40 + 26 + 30 // 2
SIDEBAR_WIDTH = 216
USER = ct.WinDLL("user32", use_last_error=True)
USER.SetProcessDpiAwarenessContext(ct.c_void_p(-4))
ENUM = ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
USER.EnumWindows.argtypes = (ENUM, wt.LPARAM)
USER.GetWindowThreadProcessId.argtypes = (wt.HWND, ct.POINTER(wt.DWORD))
USER.GetClassNameW.argtypes = (wt.HWND, wt.LPWSTR, ct.c_int)
USER.PostMessageW.argtypes = (wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM)
USER.IsWindowEnabled.argtypes = (wt.HWND,)
USER.GetLastActivePopup.argtypes = (wt.HWND,)
USER.GetLastActivePopup.restype = wt.HWND
USER.GetDpiForWindow.argtypes = (wt.HWND,)
USER.GetWindowTextW.argtypes = (wt.HWND, wt.LPWSTR, ct.c_int)
USER.GetClassLongPtrW.argtypes = (wt.HWND, ct.c_int)
USER.GetClassLongPtrW.restype = ct.c_size_t
DWM = ct.WinDLL("dwmapi")
DWM.DwmGetWindowAttribute.argtypes = (wt.HWND, wt.DWORD, ct.c_void_p, wt.DWORD)
DWM.DwmGetWindowAttribute.restype = ct.c_long
USER.GetClientRect.argtypes = (wt.HWND, ct.POINTER(wt.RECT))
USER.SetWindowPos.argtypes = (wt.HWND, wt.HWND, ct.c_int, ct.c_int, ct.c_int, ct.c_int, wt.UINT)
USER.SendMessageTimeoutW.argtypes = (
    wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM, wt.UINT, wt.UINT, ct.POINTER(ct.c_size_t)
)


def wait_for(description, condition, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if result := condition():
            return result
        time.sleep(0.06)
    raise AssertionError(f"Timed out: {description}")


@contextmanager
def private_profile(prefix):
    # Windows can briefly hold the portable working directory after the child
    # exits. Retry only this sharing violation on our own temporary directory.
    profile = tempfile.TemporaryDirectory(prefix=prefix)
    try:
        yield Path(profile.name)
    finally:
        deadline = time.monotonic() + 3
        while True:
            try:
                profile.cleanup()
                break
            except PermissionError as exc:
                if exc.winerror != 32 or time.monotonic() >= deadline:
                    raise
                time.sleep(0.06)


def snapshot(data):
    path = data / "state/workspace.sqlite3"
    if not path.exists():
        return None
    db = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)
    try:
        row = db.execute("SELECT body FROM snapshots ORDER BY revision DESC LIMIT 1").fetchone()
        return json.loads(row[0]) if row else None
    except sqlite3.OperationalError:
        return None
    finally:
        db.close()


def find_window(pid):
    found = []

    @ENUM
    def visit(hwnd, _):
        owner = wt.DWORD()
        USER.GetWindowThreadProcessId(hwnd, ct.byref(owner))
        if owner.value == pid:
            name = ct.create_unicode_buffer(128)
            USER.GetClassNameW(hwnd, name, len(name))
            if name.value.startswith("myshell_"):
                found.append(hwnd)
                return False
        return True

    USER.EnumWindows(visit, 0)
    return found[0] if found else None


def shell_processes(pid):
    # Scope the OS query to our one freshly spawned process.
    script = f"""Get-CimInstance Win32_Process -Filter "ParentProcessId={pid}" | ForEach-Object Name"""
    names = subprocess.check_output(
        ["powershell.exe", "-NonInteractive", "-NoProfile", "-Command", script],
        creationflags=subprocess.CREATE_NO_WINDOW, timeout=15,
    ).lower().splitlines()
    return [name for name in names if name in {b"pwsh.exe", b"powershell.exe", b"cmd.exe", b"bash.exe", b"wsl.exe"}]


def shells(pid):
    return shell_processes(pid).count(b"cmd.exe")


class Client:
    def __init__(self, exe, data, *, portable=False, wait_for_paint=True):
        si = subprocess.STARTUPINFO()
        si.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        si.wShowWindow = 0
        args = [exe] if portable else [exe, "--data-dir", data]
        self.proc = subprocess.Popen(args, startupinfo=si, cwd=exe.parent if portable else data)
        try:
            self.hwnd = wait_for("native window", self.window)
            self.scale = USER.GetDpiForWindow(self.hwnd) / 96
            if wait_for_paint:
                self.paint()
        except BaseException:
            self.kill()
            raise

    def window(self):
        if self.proc.poll() is not None:
            raise AssertionError(f"Client exited with {self.proc.returncode}")
        return find_window(self.proc.pid)

    def post(self, msg, wp=0, lp=0):
        if not USER.PostMessageW(self.hwnd, msg, wp, lp):
            raise ct.WinError(ct.get_last_error())

    def paint(self):
        # The test window is hidden, so explicitly request the same WM_PAINT
        # used for normal rendering, including its interactive hit targets.
        time.sleep(0.09)
        result = ct.c_size_t()
        if not USER.SendMessageTimeoutW(self.hwnd, 15, 0, 0, 2, 5000, ct.byref(result)):
            raise ct.WinError(ct.get_last_error())

    def resize(self):
        if not USER.SetWindowPos(self.hwnd, None, 0, 0, round(960 * self.scale),
                                 round(620 * self.scale), 0x14):
            raise ct.WinError(ct.get_last_error())
        self.paint()

    def size(self):
        r = wt.RECT()
        USER.GetClientRect(self.hwnd, ct.byref(r))
        return r.right, r.bottom

    def key(self, vk):
        self.post(0x100, vk, 1)
        self.post(0x101, vk, 1)
        self.paint()

    def enter(self, text):
        for char in text:
            self.post(0x102, ord(char), 1)
        self.key(13)

    def mouse(self, x, y, msg, flags=0):
        self.post(msg, flags, round(x * self.scale) | (round(y * self.scale) << 16))

    def click(self, x, y):
        self.mouse(x, y, 0x200)
        self.paint()
        self.mouse(x, y, 0x201, 1)
        self.mouse(x, y, 0x202)
        self.paint()

    def right_click(self, x, y):
        self.mouse(x, y, 0x200)
        self.paint()
        self.mouse(x, y, 0x204, 2)
        self.mouse(x, y, 0x205)
        self.paint()

    def menu_item(self, index):
        self.key(0x24)  # Home
        for _ in range(index):
            self.key(0x28)
        self.key(13)

    def search_sessions(self):
        self.right_click(55, FIRST_GROUP_Y)
        self.menu_item(2)

    def check_frame(self):
        title = ct.create_unicode_buffer(2048)
        USER.GetWindowTextW(self.hwnd, title, len(title))
        assert title.value.endswith("  ·  MyShell"), title.value
        assert USER.GetClassLongPtrW(self.hwnd, -14)  # GCLP_HICON
        assert USER.GetClassLongPtrW(self.hwnd, -34)  # GCLP_HICONSM
        if sys.getwindowsversion().build >= 22000:
            value = ct.c_int()
            hr = DWM.DwmGetWindowAttribute(self.hwnd, 33, ct.byref(value), ct.sizeof(value))
            assert hr == 0 and value.value == 2, (hr, value.value)  # DWMWCP_ROUND

    def drag(self, x, y, end_x, end_y):
        self.mouse(x, y, 0x201, 1)
        self.mouse(end_x, end_y, 0x200, 1)
        self.mouse(end_x, end_y, 0x202)
        self.paint()

    def kill(self):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=5)

    def close(self):
        if self.proc.poll() is None:
            try:
                self.post(0x10)
                assert self.proc.wait(timeout=7) == 0
            except subprocess.TimeoutExpired as exc:
                # Capture the state before killing our isolated process. A
                # pending confirmation and a stalled shutdown look identical
                # to wait(), particularly with a hidden window.
                hwnd = find_window(self.proc.pid)
                if hwnd:
                    result = ct.c_size_t()
                    responsive = USER.SendMessageTimeoutW(hwnd, 0, 0, 0, 2, 200, ct.byref(result))
                    exc.add_note(f"Window exists, responds={bool(responsive)}, "
                                 f"enabled={bool(USER.IsWindowEnabled(hwnd))}, "
                                 f"popup={USER.GetLastActivePopup(hwnd) != hwnd}")
                else:
                    exc.add_note("Main window already destroyed")
                raise
            finally:
                self.kill()


def verify_fresh(exe, data):
    child = Client(exe, data)
    try:
        child.resize()
        initial = wait_for("first workspace", lambda: snapshot(data))
        tabs = initial["groups"][0]["tabs"]
        assert any(t["root"]["Leaf"]["shell"] == "Cmd" for t in tabs)
        assert initial["active"] == tabs[0]["id"]
        assert len(shell_processes(child.proc.pid)) == 1
        child.check_frame()
        assert initial["settings"]["sidebar_width"] == SIDEBAR_WIDTH
        child.click(55, FIRST_GROUP_Y)  # collapse the first group
        child.click(141, 17)  # new group
        child.enter("本地项目")
        wait_for("create group", lambda: len(snapshot(data)["groups"]) == 2)
        child.key(0x71)
        child.enter("开发窗口")
        child.drag(90, FIRST_TAB_Y + 26 + 6, 90, FIRST_GROUP_Y)  # drop on collapsed first group
        wait_for("move tab", lambda: len(snapshot(data)["groups"][0]["tabs"]) == len(tabs) + 1)
    finally:
        child.close()
    saved = snapshot(data)
    assert saved["groups"][1]["name"] == "本地项目"
    assert not saved["groups"][1]["tabs"]
    assert not saved["groups"][0]["collapsed"]
    assert saved["groups"][0]["tabs"][-1]["name"] == "开发窗口"
    child = Client(exe, data)
    try:
        assert len(shell_processes(child.proc.pid)) == 1
        assert snapshot(data)["active"] == saved["groups"][0]["tabs"][-1]["id"]
        child.search_sessions()
        child.enter("CMD")
        assert shells(child.proc.pid) == 1
    finally:
        child.close()
    final = snapshot(data)
    assert final["active"] == next(t["id"] for t in tabs if t["root"]["Leaf"]["shell"] == "Cmd")
    print(f"PASS: fresh profile with {len(tabs)} shells, rename, drag across groups, restart, CMD activation")


def fixture(exe, data):
    """Seed a large workspace using the schema and defaults written by the app."""
    cwd = data / "Project with spaces"
    (cwd / "中文目录").mkdir(parents=True)
    child = Client(exe, data)
    try:
        wait_for("initial snapshot", lambda: snapshot(data))
    finally:
        child.close()
    ws = snapshot(data)
    tabs = []
    for i in range(1, 25):
        pane = {"id": 200 + i, "shell": "Cmd", "cwd": str(cwd)}
        tabs.append({"id": 100 + i, "name": f"Project {i}", "root": {"Leaf": pane}, "focus": pane["id"]})
    ws["settings"]["shell"] = "Cmd"
    ws["groups"] = [
        {"id": 1, "name": "工作", "tabs": tabs[:3], "collapsed": False},
        {"id": 2, "name": "其他", "tabs": tabs[3:], "collapsed": True},
    ]
    ws["active"] = tabs[0]["id"]
    db = sqlite3.connect(data / "state/workspace.sqlite3")
    try:
        with db:
            db.execute("UPDATE snapshots SET body = ? WHERE revision = (SELECT MAX(revision) FROM snapshots)",
                       [json.dumps(ws, ensure_ascii=False)])
    finally:
        db.close()
    return cwd


def verify(exe, data):
    cwd = fixture(exe, data)
    child = Client(exe, data)
    try:
        child.resize()
        initial = snapshot(data)
        assert [len(g["tabs"]) for g in initial["groups"]] == [3, 21]
        assert initial["settings"]["software_rendering"] is True
        assert initial["groups"][1]["collapsed"]
        assert shells(child.proc.pid) == 1, "inactive tabs must not start a shell"
        print("PASS: 24 saved tabs, two groups, one live shell")
        child.enter('cd "中文目录"')
        child.enter("echo once>>before.txt")
        first = cwd / "中文目录" / "before.txt"
        wait_for("working directory changed", first.is_file)
        child.key(0x71)  # F2
        child.enter("工具")
        child.right_click(505, 445)  # empty row, independent of prompt and link menu entries
        child.menu_item(7)  # split right
        child.key(13)  # same shell
        divider = (SIDEBAR_WIDTH + 960) // 2
        child.drag(divider, 210, divider + 60, 210)
        child.click(40, 608)  # settings
        child.click(290, 150)  # light
        child.click(600, 240)  # choose the last light theme, Tokyo Day
        child.key(0x23)  # End
        child.key(13)
        child.click(400, 150)  # dark
        child.click(600, 240)
        child.key(0x24)  # Home
        child.key(0x28)  # GitHub Dark
        child.key(0x28)  # Catppuccin Mocha
        child.key(13)
        child.click(495, 320)  # preset-specific accent
        child.enter("#9BA6FF")
        child.click(768, 378)  # stronger contrast
        child.click(810, 442)  # font size +
        child.click(348, 53)  # ANSI palette
        child.click(558, 184)  # normal blue, SGR 34 / 44
        child.enter("#7BA4FE")
        child.click(244, 53)  # appearance
        child.click(176, 146)  # follow system, retaining both presets
        child.click(465, 53)  # terminal and workspace
        child.click(650, 245)  # scrollback rows per pane
        child.menu_item(1)  # 1000
        child.click(650, 310)  # combined background scrollback budget
        child.menu_item(2)  # 64 MiB
        forced_software = "MYSHELL_SOFTWARE" in os.environ
        if not forced_software:
            child.click(580, 375)  # switch to automatic without restarting the shell
        child.key(27)

        def settings_saved():
            settings = (snapshot(data) or {}).get("settings", {})
            return (settings.get("background_mib") == 64
                    and settings.get("software_rendering") == forced_software)

        wait_for("settings persisted", settings_saved)
        saved = snapshot(data)
        tab = saved["groups"][0]["tabs"][0]
        settings = saved["settings"]
        assert tab["name"] == "工具" and settings["theme"] == "Catppuccin"
        assert settings["alternate_theme"] == "TokyoDay"
        assert settings["font_size"] == 16
        assert settings["follow_system"] is True
        assert settings["history_lines"] == 1000 and settings["background_mib"] == 64
        assert settings["colors"]["Catppuccin"]["accent"] == 0x9BA6FF
        assert settings["colors"]["Catppuccin"]["ansi"][4] == 0x7BA4FE
        assert settings["contrast"] == "Strong"
        split = tab["root"]["Split"]
        assert 0.56 < split["ratio"] < 0.60
        assert split["second"]["Leaf"]["cwd"] == str(first.parent)
        assert tab["focus"] == split["second"]["Leaf"]["id"]
        assert shells(child.proc.pid) == 2
        dimensions = child.size()
        child.kill()  # simulate a crash in this test-only process
    finally:
        child.close()
    child = Client(exe, data)
    try:
        assert child.size() == dimensions
        assert shells(child.proc.pid) == 2
        child.enter("echo restored>after.txt")
        wait_for("restored shell running in the saved directory", (first.parent / "after.txt").is_file)
        assert first.read_bytes().strip() == b"once"
        restored = snapshot(data)
        assert restored["groups"] == saved["groups"]
        assert restored["settings"] == settings
        print("PASS: forced restart, system mode, dark/light presets, accent, ANSI, contrast, font, history, rendering, size, focus, split and cwd")
        child.click(102, FIRST_TAB_Y + 30)  # second tab
        assert shells(child.proc.pid) == 3
        child.enter("echo switched>second.txt")
        wait_for("second tab in its original cwd", (cwd / "second.txt").is_file)
        child.search_sessions()
        child.enter("Project 24")
        assert shells(child.proc.pid) == 4
    finally:
        child.close()
    final = snapshot(data)
    assert final["active"] == final["groups"][1]["tabs"][-1]["id"]
    assert not final["groups"][1]["collapsed"]
    print("PASS: lazy tab and search activation, normal close")


def verify_quick_close(exe, data, count=6):
    # Close during startup as well as just after the first render. Query only
    # the PIDs we started, so other consoles on the desktop never affect this.
    fixture(exe, data)
    # Keep the Popen handles until the query, so Windows cannot recycle
    # these PIDs for unrelated processes (e.g. a concurrent compiler).
    parents = []
    for n in range(count):
        child = Client(exe, data, wait_for_paint=n % 2 == 0)
        parents.append(child.proc)
        try:
            child.close()
        except subprocess.TimeoutExpired as exc:
            exc.add_note(f"Quick close {n + 1}/{count}, waited for paint={n % 2 == 0}")
            raise
    ids = " OR ".join(f"ParentProcessId={p.pid}" for p in parents)
    condition = f"({ids}) AND (Name='cmd.exe' OR Name='conhost.exe')"
    script = f'Get-CimInstance Win32_Process -Filter "{condition}" | Select-Object Name,ProcessId,ParentProcessId'
    residual = subprocess.check_output(
        ["powershell.exe", "-NonInteractive", "-NoProfile", "-Command", script],
        creationflags=subprocess.CREATE_NO_WINDOW, timeout=15,
    )
    assert not residual.strip(), residual
    print(f"PASS: {count} quick restarts, no leftover CMD or ConPTY hosts")


def verify_wsl(exe, data):
    """Optional end-to-end Bash test on a WSL machine using standard drive mounts."""
    directory = data / "项目 & spaces"
    directory.mkdir()
    linux = f"/mnt/{directory.drive[0].lower()}{directory.as_posix()[2:]}"
    location = shlex.quote(linux)
    marker = directory / "restored.txt"

    def selected_wsl():
        workspace = snapshot(data)
        if workspace:
            for group in workspace["groups"]:
                for tab in group["tabs"]:
                    if tab["id"] == workspace["active"]:
                        leaf = tab["root"]["Leaf"]
                        if isinstance(leaf["shell"], dict) and "Wsl" in leaf["shell"]:
                            return leaf

    child = Client(exe, data)
    try:
        child.resize()
        child.search_sessions()
        child.enter("WSL")
        wait_for("live WSL prompt", lambda: (selected_wsl() or {}).get("cwd", "").startswith("/"))
        child.enter(f" cd -- {location}")
        wait_for("WSL directory marker", lambda: (selected_wsl() or {}).get("cwd") == linux)
        shell = selected_wsl()["shell"]
    finally:
        child.close()
    child = Client(exe, data)
    try:
        assert shell_processes(child.proc.pid) == [b"wsl.exe"]
        assert selected_wsl()["shell"] == shell and selected_wsl()["cwd"] == linux
        child.enter(f' [ "$PWD" = {location} ] && printf restored > {location}/restored.txt')
        wait_for("WSL restored real cwd", lambda: marker.exists() and marker.read_bytes() == b"restored")
        child.enter(" cd /tmp")
        wait_for("native WSL path", lambda: (selected_wsl() or {}).get("cwd") == "/tmp")
    finally:
        child.close()
    assert selected_wsl()["cwd"] == "/tmp"
    print("PASS: WSL activation, mounted drive with Unicode, real cwd after restart, Linux directory")


def verify_portable(exe, root):
    """Check automatic storage beside the EXE and --data-dir isolation."""
    portable = root / "myshell.exe"
    shutil.copyfile(exe, portable)
    data = root / "data"
    child = Client(portable, data, portable=True)
    try:
        wait_for("portable data directory", lambda: snapshot(data))
        child.key(0x71)
        child.enter("便携工作区")
    finally:
        child.close()
    db = data / "state/workspace.sqlite3"
    digest = hashlib.sha256(db.read_bytes()).digest()
    custom = root / "独立工作区"
    custom.mkdir()
    child = Client(portable, custom)
    try:
        state = wait_for("custom data directory", lambda: snapshot(custom))
        assert state["groups"][0]["tabs"][0]["name"] != "便携工作区"
    finally:
        child.close()
    assert hashlib.sha256(db.read_bytes()).digest() == digest
    child = Client(portable, data, portable=True)
    try:
        assert snapshot(data)["groups"][0]["tabs"][0]["name"] == "便携工作区"
    finally:
        child.close()
    print("PASS: portable startup, separate --data-dir, original workspace restored")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=ROOT / "dist/myshell/myshell.exe")
    parser.add_argument("--wsl", action="store_true", help="Also verify an installed WSL Bash distro")
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    with private_profile("myshell-fresh-") as directory:
        verify_fresh(exe, directory)
    with private_profile("myshell-restart-") as directory:
        verify(exe, directory)
    with private_profile("myshell-portable-") as directory:
        verify_portable(exe, directory)
    with private_profile("myshell-close-") as directory:
        verify_quick_close(exe, directory)
    if args.wsl:
        with private_profile("myshell-wsl-") as directory:
            verify_wsl(exe, directory)
