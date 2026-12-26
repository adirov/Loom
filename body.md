In a Wayland session on Linux, a click on a first-person game now captures the mouse, so the camera turns with it. Before, the click did nothing. It works by the same rules as on the Mac, on Windows (#2840) and in an X11 session (#2989).

## Architecture

- **Nothing new in Swift.** What starts and ends the lock, the notice, Escape, menus and other pages stay in `PointerLock.swift` and `LoomPointerLockPolicy`. Only the host was missing, behind the same four functions.
- **The lock** (`pointer_lock/wayland.rs`) belongs to the connection that made the window. The host already gets that connection from GPUI, so it asks for `pointer-constraints` and `relative-pointer` there, with an event queue of its own. The way of the mouse is multiplied by the scale of the window, so a game turns as far as in X11.
- **Frames:** a locked mouse sends no moves to GPUI. While the lock lasts, the host looks once per frame for a way or an end and passes it on as a mouse move, as the X server does.
- **The cursor** is hidden with the serial of the pointer's entry. GPUI sends a cursor only when its style changes, so the page gets a style that no page uses (`CONCEALED`) while the mouse is locked, and the change back makes GPUI show the real cursor again. The host draws that one frame itself and hides the cursor right behind it in the same batch of messages, so the odd style isn't seen.
- **A slow desktop** holds a click up for half a second at most, for the whole lock.
- **The place:** Wayland holds a locked pointer where it is, so it is at the place of the click afterwards and no position has to be sent.
- **The end:** Escape, a right click and a window that loses focus end the lock as before. When the desktop ends it or the mouse is unplugged, the game still gets the last movement and `locked` false.
- **Without the protocols,** or when the desktop refuses, the click does nothing, as today.
- The first commit only moves the waiting with a time limit out of `activation/wayland.rs` into `wayland_queue.rs`. Both use it now, and their tests share the messages of the fake desktop.

No new crate and no unsafe code.

## What ran where

- **Mac:** 270 Rust tests with `pointer` or `stage` in their name and 24 LoomDesktop tests for the pointer lock and the cursor pass. The Wayland code and its tests only got a type check for Linux here (`cargo check`), for each of the two commits.
- **Linux:** RESULTS_LINUX
- **Windows:** not checked.

If the game's keys were typed during the lock, GPUI hides the cursor for typing, and it shows again with the first move after the lock.
