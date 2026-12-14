"""Minimal XTEST input driver (xdotool is not installed here): real server-side key/pointer events for Xvfb gates.
Used as a module; `Drive(display)` then move/click/drag/key/type."""
import ctypes
import time

x11 = ctypes.CDLL("libX11.so.6")
xtst = ctypes.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XStringToKeysym.restype = ctypes.c_ulong
x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XkbKeycodeToKeysym.restype = ctypes.c_ulong
x11.XkbKeycodeToKeysym.argtypes = [ctypes.c_void_p, ctypes.c_ubyte, ctypes.c_int, ctypes.c_int]
x11.XFlush.argtypes = [ctypes.c_void_p]
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong] + [ctypes.c_void_p] * 4
x11.XGetGeometry.argtypes = [ctypes.c_void_p, ctypes.c_ulong] + [ctypes.c_void_p] * 7
x11.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]

NAMES = {" ": "space", ".": "period", "/": "slash", ":": "colon", "-": "minus", "_": "underscore"}


class Drive:
    def __init__(self, display):
        self.d = x11.XOpenDisplay(display.encode())
        if not self.d:
            raise SystemExit(f"cannot open display {display}")

    def focus_top(self):
        """No window manager under Xvfb, so nobody gives the app keyboard focus: give it to the largest
        top-level window (winit drops keys until it has seen FocusIn)."""
        root = x11.XDefaultRootWindow(self.d)
        r, parent, kids, n = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
        x11.XQueryTree(self.d, root, ctypes.byref(r), ctypes.byref(parent), ctypes.byref(kids), ctypes.byref(n))
        best, area = None, 0
        for i in range(n.value):
            g = [ctypes.c_ulong(), ctypes.c_int(), ctypes.c_int()] + [ctypes.c_uint() for _ in range(4)]
            x11.XGetGeometry(self.d, kids[i], *[ctypes.byref(v) for v in g])
            if g[3].value * g[4].value > area:
                best, area = kids[i], g[3].value * g[4].value
        if best is None:
            raise SystemExit("no window to focus")
        x11.XSetInputFocus(self.d, best, 1, 0)
        x11.XFlush(self.d)

    def _code(self, name):
        sym = x11.XStringToKeysym(name.encode())
        code = x11.XKeysymToKeycode(self.d, sym)
        if not code:
            raise SystemExit(f"no keycode for {name!r}")
        shifted = x11.XkbKeycodeToKeysym(self.d, code, 0, 0) != sym and x11.XkbKeycodeToKeysym(self.d, code, 0, 1) == sym
        return code, shifted

    def _ev(self, code, down):
        xtst.XTestFakeKeyEvent(self.d, code, int(down), 0)
        x11.XFlush(self.d)

    def key(self, name, *mods):
        """key("Return"), key("f", "Control_L"), key("Left", "Alt_L")."""
        code, shifted = self._code(name)
        held = [self._code(m)[0] for m in mods] + ([self._code("Shift_L")[0]] if shifted else [])
        for h in held:
            self._ev(h, True)
        self._ev(code, True)
        self._ev(code, False)
        for h in reversed(held):
            self._ev(h, False)

    def type(self, text, gap=0.03):
        for c in text:
            self.key(NAMES.get(c, c))
            time.sleep(gap)

    def move(self, x, y):
        xtst.XTestFakeMotionEvent(self.d, -1, int(x), int(y), 0)
        x11.XFlush(self.d)

    def button(self, down, button=1):
        xtst.XTestFakeButtonEvent(self.d, button, int(down), 0)
        x11.XFlush(self.d)

    def click(self, x, y):
        self.move(x, y)
        time.sleep(0.1)
        self.button(True)
        time.sleep(0.05)
        self.button(False)

    def drag(self, x0, y0, x1, y1):
        self.move(x0, y0)
        time.sleep(0.1)
        self.button(True)
        for i in range(1, 6):
            time.sleep(0.05)
            self.move(x0 + (x1 - x0) * i / 5, y0 + (y1 - y0) * i / 5)
        time.sleep(0.1)
        self.button(False)
