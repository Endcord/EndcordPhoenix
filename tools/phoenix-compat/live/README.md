# Phoenix live checks

Use a disposable Endcord home and a signed-in test account. Use a dark theme,
a client window of at least 1280 × 800 and the default sidebar position. The menu scenario requires 1280 × 800. Enable CustomProfile
and Message Logger. Set a distinctive local bio in the test home's `settings/custom-profile.json`,
for example `{"bio":"Endcord live test","showOthers":false}`. Use a clear Friends screen with the
test window in front. The driver checks focus and window ownership before each operation.
Screenshots and recognized text stay in memory.

Install Python 3.10+, Pillow 12.3+ and Tesseract with English data. On Windows run
`python smoke.py --pid PID --window HWND --expect-bio "Endcord live test"` using the active Phoenix
window handle. Use `--from-settings` if the Account page is already open. This checks the Endcord
heading, dropdown, modal, dismissal with Escape and rendered profile text. The native Message Logger
menu is Linux-only.

On Linux use a dedicated virtual KWin session with Xwayland, a socket named `endcord-*`, and
ImageMagick, xprop, a C compiler, Wayland development files and Xlib. Compile the input driver from
KDE's [fake-input protocol](https://github.com/KDE/plasma-wayland-protocols/blob/master/src/protocols/fake-input.xml)
using the local protocol file:

```sh
wayland-scanner client-header fake-input.xml fake-input.h
wayland-scanner private-code fake-input.xml fake-input.c
cc -I. kwin-input.c fake-input.c -lwayland-client -lX11 -o kwin-input
xprop -root _NET_ACTIVE_WINDOW
xprop -id "$WINDOW" _NET_WM_PID
python3 -B smoke.py --pid "$PID" --window "$WINDOW" --driver ./kwin-input --expect-bio "Endcord live test"
```

For the menu, run `python3 -B fixture.py build` and use the printed library with
`endcord-launch --dll` in the disposable home. The tool builds a separate temporary checkout.
The normal loader and release archives have no fixture code. Open a test channel and, within
75 seconds of startup, run the following commands. Use the channel's actual IDs and the vertical
center of the test text in the window. Keep the row visible with room for a scrollable menu.

```sh
python3 -B fixture.py seed --home "$HOME_DIR" --guild "$GUILD" --channel "$CHANNEL" --flavor stable
python3 -B smoke.py --pid "$PID" --window "$WINDOW" --driver ./kwin-input --logger-home "$HOME_DIR" --row "$ROW"
```

The test confirms the local author, message text, stored ID, red highlight and both menu labels.
It checks that the highlight clears and that the row and its stored history disappear. The fixture
uses local receive events only. Move the fixture file aside before reusing the test home.
