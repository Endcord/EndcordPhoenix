"""Run on an isolated, signed-in Phoenix test window. No credentials or screenshots are saved."""
import argparse
import ctypes
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from PIL import Image, ImageChops, ImageGrab

import ocr


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


class Window:
    def __init__(self, args):
        self.pid = args.pid
        self.window = args.window
        self.driver = args.driver
        self.windows = sys.platform == "win32"
        if self.windows:
            self.api = ctypes.windll.user32
            self.api.SetProcessDPIAware()
            from ctypes import wintypes
            self.api.GetForegroundWindow.restype = wintypes.HWND
            self.api.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
            self.api.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
            self.api.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
        else:
            require(os.environ.get("WAYLAND_DISPLAY", "").startswith("endcord-"), "Use a dedicated Endcord KWin test socket")
            require(self.driver, "Pass the compiled KWin input driver")
            os.environ["ENDCORD_TEST_WINDOW"] = hex(self.window)
            executable = Path(f"/proc/{self.pid}/exe").resolve()
            require(executable.name == "discord-phoenix", "Target is not Phoenix")
        self.check_focus()

    def check_focus(self):
        if self.windows:
            from ctypes import wintypes
            pid = wintypes.DWORD()
            require(self.api.GetForegroundWindow() == self.window, "Test window lost focus")
            self.api.GetWindowThreadProcessId(self.window, ctypes.byref(pid))
            require(pid.value == self.pid, "Unexpected window owner")
            rect = wintypes.RECT()
            require(self.api.GetClientRect(self.window, ctypes.byref(rect)), "Cannot read client rectangle")
            origin = wintypes.POINT()
            self.api.ClientToScreen(self.window, ctypes.byref(origin))
            self.bounds = (origin.x, origin.y, origin.x + rect.right, origin.y + rect.bottom)
        else:
            active = subprocess.check_output(["xprop", "-root", "_NET_ACTIVE_WINDOW"], text=True)
            require(active.strip().endswith(hex(self.window)), "Test window lost focus")
            owner = subprocess.check_output(["xprop", "-id", hex(self.window), "_NET_WM_PID"], text=True)
            require(re.search(r"= (\d+)$", owner.strip()).group(1) == str(self.pid), "Unexpected window owner")

    def frame(self):
        self.check_focus()
        if self.windows:
            image = ImageGrab.grab(bbox=self.bounds)
        else:
            data = subprocess.check_output(["import", "-window", hex(self.window), "png:-"])
            image = Image.open(io.BytesIO(data))
        require(image.width >= 1280 and image.height >= 800, "Use a window of at least 1280 × 800")
        require(image.size == getattr(self, "size", image.size), "Window resized during the test")
        self.size = image.size
        return image.convert("RGB")

    def click(self, x, y, button=272):
        self.check_focus()
        if self.windows:
            self.api.SetCursorPos(self.bounds[0] + x, self.bounds[1] + y)
            self.api.mouse_event(2, 0, 0, 0, 0)
            self.api.mouse_event(4, 0, 0, 0, 0)
        else:
            subprocess.run([self.driver, str(x), str(y), str(button)], check=True)
        time.sleep(.45)

    def scroll(self, x, y, steps):
        self.check_focus()
        require(not self.windows, "The native history menu is Linux-only")
        subprocess.run([self.driver, str(x), str(y), "160", str(steps)], check=True)
        time.sleep(.35)

    def escape(self):
        self.check_focus()
        if self.windows:
            self.api.keybd_event(27, 0, 0, 0)
            self.api.keybd_event(27, 0, 2, 0)
        else:
            subprocess.run([self.driver, "1"], check=True)
        time.sleep(.45)


def difference(before, after, box):
    delta = ImageChops.difference(before.crop(box), after.crop(box)).convert("L")
    return sum(delta.histogram()[24:]) / (delta.width * delta.height)


def wait_for(window, predicate, reason):
    deadline = time.monotonic() + 5
    while True:
        frame = window.frame()
        if predicate(frame):
            return frame
        require(time.monotonic() < deadline, reason)
        time.sleep(.15)


def changed(window, before, box, label):
    return wait_for(window, lambda frame: difference(before, frame, box) > .05, f"{label} did not appear")


def icon_y(frame, x, top, bottom, heights):
    """Locate a light icon in a dark control column, allowing for wrapped headers and status lines."""
    column = frame.crop((x - 12, top, x + 13, bottom)).convert("L")
    mask = column.point(lambda light: 255 if light > 90 else 0)
    rows = [y for y in range(mask.height) if mask.crop((0, y, mask.width, y + 1)).getbbox()]
    groups = []
    for y in rows:
        if not groups or y > groups[-1][1] + 1:
            groups.append([y, y])
        groups[-1][1] = y
    matches = [top + (a + b + 1) // 2 for a, b in groups if b - a + 1 in heights]
    require(len(matches) == 1, "Missing or ambiguous settings icon")
    return matches[0]


def overlay(window, label, position, box, expected):
    before = window.frame()
    window.click(*position)
    opened = changed(window, before, box, label)
    change = difference(before, opened, box)
    require(expected in ocr.read(opened.crop(box)).casefold(), f"{label} text missing")
    window.escape()
    wait_for(window, lambda frame: difference(before, frame, box) < change * .35, f"{label} did not dismiss")
    print(f"PASS {label} opened and dismissed", flush=True)


def logger(window, home, row):
    require(not window.windows, "The native history menu is Linux-only")
    require(window.frame().size == (1280, 800), "Use 1280 × 800 for the menu test")
    fixture = json.loads((home / "message-menu-fixture.json").read_text())
    text = fixture["content"]
    require(re.fullmatch(r"Endcord (stable|ptb|canary) local logger test", text), "Expected a disposable local test message")
    require(fixture["author"]["username"] == "Endcord Test" and fixture["author"]["id"] == "0", "Unexpected test author")
    identifier = fixture["id"]

    def saved():
        entries = json.loads((home / "storage/message-logger.json").read_text())["deleted"]
        return any(entry["id"] == identifier and entry["channelId"] == fixture["channel_id"] and entry["content"] == text for entry in entries)

    def verify_row(frame):
        require(text.casefold() in ocr.read(frame.crop((435, row - 17, 850, row + 17))).casefold(), "Local test text not at the expected row")

    def red_pixels(frame):
        return sum(r > 140 and r > 1.7 * g and r > 1.7 * b for r, g, b in frame.crop((440, row - 12, 700, row + 12)).get_flattened_data())

    def action(label, y):
        verify_row(window.frame())
        window.click(530, row, 273)
        window.scroll(620, 620, 14)
        menu = window.frame()
        require(label in ocr.read(menu.crop((535, y - 15, 750, y + 15))).casefold(), f"Missing menu action: {label}")
        window.click(620, y)

    require(saved(), "No matching local history record")
    before = window.frame()
    verify_row(before)
    red = red_pixels(before)
    require(red > 50, "Test row is missing its initial red highlight")
    action("toggle deleted highlight", 731)
    after = wait_for(window, lambda frame: red_pixels(frame) < red * .2, "Red highlight did not clear")
    verify_row(after)
    print("PASS deleted highlight", flush=True)
    action("remove message history", 765)
    wait_for(window, lambda frame: not saved() and difference(after, frame, (440, row - 15, 700, row + 15)) > .03,
             "Test row or local history record remained")
    print("PASS history removal", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--window", type=lambda value: int(value, 0), required=True)
    parser.add_argument("--driver")
    parser.add_argument("--from-settings", action="store_true", help="Start on the Account settings page")
    parser.add_argument("--expect-bio", help="Check the test bio with Tesseract")
    parser.add_argument("--logger-home", type=Path, help="Test only the disposable local Message Logger fixture")
    parser.add_argument("--row", type=int, help="Vertical center of the test message text in the client window")
    args = parser.parse_args()
    window = Window(args)
    if args.logger_home:
        require(args.row is not None and 100 <= args.row <= 710, "Pass the test text's row with --row")
        return logger(window, args.logger_home, args.row)
    account = window.frame()
    width, height = account.size
    center = (width - 1280) // 2

    def panel(x, y, right, bottom):
        return (x + center, y, right + center, bottom)

    if not args.from_settings:
        window.click(338, height - 36)
        account = changed(window, account, panel(420, 120, 1100, 690), "Settings")
    window.click(123, 550)
    settings = changed(window, account, panel(420, 120, 1100, 690), "Endcord page")
    require("endcord phoenix" in ocr.read(settings.crop(panel(410, 145, 820, 225))).casefold(), "Endcord heading absent")
    print("PASS Endcord settings", flush=True)
    arrow = icon_y(settings, 1071 + center, 355, 445, range(5, 13))
    overlay(window, "sidebar position dropdown", (1071 + center, arrow), panel(815, arrow + 25, 1090, arrow + 220),
            "above the nitro section")
    window.click(120, 446)
    plugins = changed(window, settings, panel(420, 120, 1100, 690), "Plugins page")
    gear = icon_y(plugins, 642 + center, 275, 360, range(16, 25))
    overlay(window, "CustomProfile settings", (642 + center, gear), panel(495, 205, 1020, 670), "custom profile")
    window.click(width - 65, 64)
    before = window.frame()
    window.click(70, height - 40)
    time.sleep(.8)
    profile = changed(window, before, (12, 75, 295, height - 150), "Profile card")
    if args.expect_bio:
        text = ocr.read(profile.crop((12, 70, 310, height - 140)))
        require(args.expect_bio.casefold() in text.casefold(), "Expected profile text missing")
        print("PASS custom biography", flush=True)
    print("PASS profile card opened", flush=True)
    window.escape()


if __name__ == "__main__":
    main()
