import ctypes, sys, time
from ctypes import c_int, c_long, c_ulong, c_void_p, c_char_p, c_ubyte, byref, POINTER

X = ctypes.CDLL("libX11.so.6")
for name, result in {"XOpenDisplay": c_void_p, "XDefaultRootWindow": c_ulong, "XCreateSimpleWindow": c_ulong, "XInternAtom": c_ulong}.items():
    getattr(X, name).restype = result


class Client(ctypes.Structure):
    _fields_ = [("type", c_int), ("serial", c_ulong), ("send_event", c_int), ("display", c_void_p), ("window", c_ulong),
                ("message_type", c_ulong), ("format", c_int), ("l", c_long * 5)]


class Selection(ctypes.Structure):
    _fields_ = [("type", c_int), ("serial", c_ulong), ("send_event", c_int), ("display", c_void_p), ("requestor", c_ulong),
                ("selection", c_ulong), ("target", c_ulong), ("property", c_ulong), ("time", c_ulong)]


class Event(ctypes.Union):
    _fields_ = [("type", c_int), ("client", Client), ("selection", Selection), ("pad", c_long * 24)]


display = c_void_p(X.XOpenDisplay(None))
assert display, "no display"
X.XDefaultRootWindow.argtypes = [c_void_p]
root = X.XDefaultRootWindow(display)
x, y, width, height = map(int, sys.argv[1:5])
X.XCreateSimpleWindow.argtypes = [c_void_p, c_ulong, c_int, c_int, c_int, c_int, c_int, c_ulong, c_ulong]
window = X.XCreateSimpleWindow(display, root, x, y, width, height, 0, 0, 0x88AA88)
X.XInternAtom.argtypes = [c_void_p, c_char_p, c_int]
X.XChangeProperty.argtypes = [c_void_p, c_ulong, c_ulong, c_ulong, c_int, c_int, c_void_p, c_int]
X.XMapRaised.argtypes = [c_void_p, c_ulong]
X.XFlush.argtypes = [c_void_p]
X.XNextEvent.argtypes = [c_void_p, c_void_p]
X.XSendEvent.argtypes = [c_void_p, c_ulong, c_int, c_long, c_void_p]
X.XConvertSelection.argtypes = [c_void_p, c_ulong, c_ulong, c_ulong, c_ulong, c_ulong]
X.XGetWindowProperty.argtypes = [c_void_p, c_ulong, c_ulong, c_long, c_long, c_int, c_ulong, POINTER(c_ulong), POINTER(c_int),
                                 POINTER(c_ulong), POINTER(c_ulong), POINTER(c_void_p)]


def atom(name):
    return X.XInternAtom(display, name.encode(), 0)


def tell(source, kind, *data):
    event = Event()
    event.client.type, event.client.display, event.client.window = 33, display, source
    event.client.message_type, event.client.format = atom(kind), 32
    for index, value in enumerate(data):
        event.client.l[index] = value
    X.XSendEvent(display, source, 0, 0, byref(event))
    X.XFlush(display)


def read(name):
    kind, form, count, rest, data = c_ulong(), c_int(), c_ulong(), c_ulong(), c_void_p()
    X.XGetWindowProperty(display, window, name, 0, 1 << 20, 1, 0, byref(kind), byref(form), byref(count), byref(rest), byref(data))
    return ctypes.string_at(data.value, count.value) if data.value and form.value == 8 else b""


version = c_ulong(5)
X.XChangeProperty(display, window, atom("XdndAware"), 4, 32, 0, byref(version), 1)
X.XMapRaised(display, window)
X.XFlush(display)
print("ready", flush=True)
copy, source = atom("XdndActionCopy"), 0
wanted = atom("text/plain;charset=utf-8")
kinds = {atom("Xdnd" + name): name for name in ("Enter", "Position", "Leave", "Drop")}
while True:
    event = Event()
    X.XNextEvent(display, byref(event))
    if event.type == 33:
        kind, source = kinds.get(event.client.message_type), event.client.l[0]
        if kind in ("Enter", "Leave"):
            print(kind.lower(), flush=True)
        elif kind == "Position":
            tell(source, "XdndStatus", window, 1, 0, 0, copy)
        elif kind == "Drop":
            print("drop", flush=True)
            X.XConvertSelection(display, atom("XdndSelection"), wanted, atom("TEXT_DRAG"), window, event.client.l[2])
            X.XFlush(display)
    elif event.type == 31:
        print("text", repr(read(atom("TEXT_DRAG")).decode()) if event.selection.property else None, flush=True)
        tell(source, "XdndFinished", window, 1, copy)
