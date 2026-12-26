#!/usr/bin/env python3
"""Real input for the native checks, on a private X display only.

press [--group N] CHORD...   e.g. press --group 1 Control+Shift+n Escape
click BUTTON X Y             in the window of Readero
drag X Y X Y                 from one place in it to another, with the first button
drop FILE X Y                drags a file there from another window
"""
import ctypes
import os
import sys
import time

from Xlib import X, XK, display
from Xlib.ext import xtest

if os.environ.get('READERO_SMOKE_PRIVATE_X11') != '1':
    sys.exit('This sends input to whatever has the focus. It is for a private display.')
connection = display.Display()


def application():
    """The main window, not one of its popovers."""
    for window in connection.screen().root.query_tree().children:
        attributes = window.get_attributes()
        names = window.get_wm_class() or ()
        if (attributes.map_state == X.IsViewable and not attributes.override_redirect
                and any('readero' in name.lower() for name in names)):
            return window
    sys.exit('The window of Readero was not found.')


def key(name, event):
    symbol = f'{name}_L' if name in ('Control', 'Shift', 'Alt') else name
    code = connection.keysym_to_keycode(XK.string_to_keysym(symbol))
    if not code:
        sys.exit(f'Unknown key: {name}')
    xtest.fake_input(connection, event, code)


def use_group(number):
    """Switches between the layouts of the keyboard, as its shortcut would."""
    x11 = ctypes.CDLL('libX11.so.6')
    x11.XOpenDisplay.restype = ctypes.c_void_p
    pointer = ctypes.c_void_p(x11.XOpenDisplay(None))
    x11.XkbLockGroup(pointer, 0x100, number)  # XkbUseCoreKbd
    x11.XSync(pointer, 0)
    x11.XCloseDisplay(pointer)


def move(x, y):
    xtest.fake_input(connection, X.MotionNotify, x=x, y=y)
    connection.sync()
    time.sleep(.04)


def press(arguments):
    application().set_input_focus(X.RevertToParent, X.CurrentTime)
    connection.sync()
    if arguments[0] == '--group':
        use_group(int(arguments[1]))
        arguments = arguments[2:]
    for chord in arguments:
        names = chord.split('+')
        for name in names:
            key(name, X.KeyPress)
        for name in reversed(names):
            key(name, X.KeyRelease)
        connection.sync()
        time.sleep(.12)
    use_group(0)


def click(button, x, y):
    origin = application().get_geometry()
    move(origin.x + x, origin.y + y)
    xtest.fake_input(connection, X.ButtonPress, button)
    xtest.fake_input(connection, X.ButtonRelease, button)
    connection.sync()


def drag(from_x, from_y, to_x, to_y):
    origin = application().get_geometry()
    move(origin.x + from_x, origin.y + from_y)
    xtest.fake_input(connection, X.ButtonPress, 1)
    for step in range(1, 11):
        move(origin.x + from_x + (to_x - from_x) * step // 10,
             origin.y + from_y + (to_y - from_y) * step // 10)
    xtest.fake_input(connection, X.ButtonRelease, 1)
    connection.sync()


def drop(path, x, y):
    import gi
    gi.require_version('Gdk', '4.0')
    gi.require_version('Gtk', '4.0')
    from gi.repository import Gdk, Gio, GLib, Gtk
    target = application().get_geometry()
    screen = connection.screen()
    corner = (screen.width_in_pixels - 60, screen.height_in_pixels - 40)

    def drag():
        """In steps, between which the other window answers."""
        for window in screen.root.query_tree().children:
            if window.get_wm_name() == 'readero check source':
                window.configure(x=corner[0], y=corner[1], stack_mode=X.Above)
        yield 300
        start = (corner[0] + 20, corner[1] + 15)
        end = (target.x + x, target.y + y)
        move(*start)
        xtest.fake_input(connection, X.ButtonPress, 1)
        connection.sync()
        for step in range(1, 21):
            move(*(int(a + (b - a) * step / 20) for a, b in zip(start, end)))
            yield 20
        for step in range(4):
            move(end[0] + step, end[1])
            yield 60
        xtest.fake_input(connection, X.ButtonRelease, 1)
        connection.sync()
        yield 700
        app.quit()

    steps = drag()

    def advance():
        delay = next(steps, None)
        if delay is not None:
            GLib.timeout_add(delay, advance)
        return False

    def activate(application):
        window = Gtk.ApplicationWindow(application=application, title='readero check source',
                                       default_width=60, default_height=40, decorated=False)
        source = Gtk.DragSource(actions=Gdk.DragAction.COPY)
        files = Gdk.FileList.new_from_list([Gio.File.new_for_path(path)])
        source.connect('prepare', lambda *_: Gdk.ContentProvider.new_for_value(files))
        label = Gtk.Label(label='file', hexpand=True, vexpand=True)
        label.add_controller(source)
        window.set_child(label)
        window.present()
        GLib.timeout_add(500, advance)

    app = Gtk.Application(flags=Gio.ApplicationFlags.NON_UNIQUE)
    app.connect('activate', activate)
    app.run([])


command, arguments = sys.argv[1], sys.argv[2:]
if command == 'press':
    press(arguments)
elif command == 'click':
    click(*map(int, arguments))
elif command == 'drag':
    drag(*map(int, arguments))
elif command == 'drop':
    drop(arguments[0], int(arguments[1]), int(arguments[2]))
else:
    sys.exit(__doc__)
