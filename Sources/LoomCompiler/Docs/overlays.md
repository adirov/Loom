# Overlays

Dialogs, sheets, toasts, drop-downs and menus drawn by the document: one model, then a short example of each. Read it before you show anything above the page.

[Rules](#rules) · [Confirmation](#confirmation) · [Sheet](#sheet) · [Toast with a timer](#toast-with-a-timer) · [Popover or drop-down at its control](#popover-or-drop-down-at-its-control) · [Menu at the pointer](#menu-at-the-pointer) · [Host equivalents](#host-equivalents)

## Rules

1. An overlay is an `if open { … }` branch in a `ZStack` over the page: `ZStack { Page(); if open { Overlay() } }`. Later branches draw above earlier ones, so a confirmation declared after a sheet covers the sheet.
2. A modal overlay starts with a scrim, `Rect().fill(.overlay).fillWidth().fillHeight()`, which takes the clicks the page must not get; give it `.onTap { close() }` to dismiss on a click outside.
3. Escape closes the topmost overlay: `on key(name) { if name == "escape" && open { close() } }`, checking the topmost first.
4. Open and close inside `withAnimation` and give the overlay a `.transition(.fade)` (or `.slide`, `.pop`), so it fades in and out.
5. Native text fields paint above Loom's layers. An overlay that covers a text field outside it takes `.aboveNatives()`; an overlay that holds its own fields does not need it.
6. Text fields inside an overlay work as anywhere else; the overlay's state is ordinary slots, so a draft can be compared with the saved value.
7. An overlay anchored to a control lives next to that control in a `ZStack(alignment: .topLeading)` with a fixed size, an `.offset` and `.zIndex(1)`; one at the pointer uses the `rootX`, `rootY` of `.onMenu`.
8. Tests tap the overlay's buttons by id, send `key("escape")`, and check `element("dialog").exists`; shots draw overlays in their scenarios.

## Confirmation

```loom
state name = "Casey"
state confirming = false
func close() { withAnimation(0.2) { confirming = false } }
on key(k) { if k == "escape" && confirming { close() } }
ZStack {
    VStack(spacing: 12) {
        TextField("Name", text: $name).accessibilityLabel("Name").id("name")
        Button("Reset") { withAnimation(0.2) { confirming = true } }.background(.red).id("reset")
        Spacer()
    }.padding(16)
    if confirming {
        ZStack {
            Rect().fill(.overlay).fillWidth().fillHeight().onTap { close() }
            VStack(spacing: 12) {
                Text("Reset all settings?").font(.headline)
                HStack(spacing: 12) {
                    Button("Cancel") { close() }.background(.surface).color(.text).id("cancel")
                    Button("Reset") { withAnimation(0.2) { name = "Alex"; confirming = false } }.background(.red).id("confirm")
                }
            }.padding(20).frame(width: 280).background(.card).cornerRadius(14)
        }.fillWidth().fillHeight().aboveNatives().transition(.fade).id("dialog")
    }
}
```

`.aboveNatives()` keeps the dialog above the name field. A test: `tap("reset")`, `expect(element("dialog").exists)`, `tap("confirm")`, `expect(state("name") == "Alex")`.

## Sheet

A sheet is the same overlay with a card that holds fields. Edit a draft, not the saved value, and guard Cancel when the draft changed:

<!-- fragment -->
```loom
func edit() { draftName = name; withAnimation(0.25) { editing = true } }
func cancel() { if draftName != name { withAnimation(0.2) { discarding = true } } else { withAnimation(0.25) { editing = false } } }
if editing {
    ZStack {
        Rect().fill(.overlay).fillWidth().fillHeight()
        VStack(spacing: 12) { TextField("Name", text: $draftName).id("edit-name"); Button("Cancel") { cancel() }.id("edit-cancel") }.padding(16).frame(width: 340).background(.card).cornerRadius(14)
    }.fillWidth().fillHeight().transition(.fade).id("sheet")
}
if discarding { DiscardDialog().aboveNatives() }
```

The sheet needs no `.aboveNatives()` because its fields are inside it; the discard dialog that covers those fields does. The `recipes` topic (Profile) has the whole screen with its tests.

## Toast with a timer

A toast is a non-modal overlay with no scrim, aligned by its `ZStack`, hidden by a timer whose handle is kept so a new toast or an Undo cancels it:

<!-- fragment -->
```loom
state toast = ""
state job = nil
func show(text) { job.cancel(); toast = text; job = after(5) { withAnimation(0.2) { toast = "" } } }
ZStack(alignment: .bottom) {
    Page()
    if toast != "" { Text(toast).padding(h: 14, v: 8).background(.card).cornerRadius(16).margin(bottom: 24).transition(.fade).id("toast") }
}
```

Tests run the timer with `advance`: the toast exists after `advance(4999)` and is gone after `advance(1)`. A toast with Undo: the `state` topic, Timers.

## Popover or drop-down at its control

A popover, drop-down or picker list anchored under the control that opens it:

```loom
state sound = "Note"
state open = false
func pick(s) { withAnimation(0.2) { sound = s; open = false } }
on key(name) { if name == "escape" && open { withAnimation(0.2) { open = false } } }
VStack(spacing: 12, alignment: .leading) {
    ZStack(alignment: .topLeading) {
        Button("Sound: \(sound)") { withAnimation(0.2) { open.toggle() } }.id("sound")
        if open {
            VStack(spacing: 0, alignment: .leading) {
                for s in ["Note", "Chime", "Pulse"] key s { Text(s).padding(h: 12, v: 8).fillWidth().onTap { pick(s) }.id("opt-\(s)") }
            }.frame(width: 160).background(.card).cornerRadius(8).shadow(8).offset(y: 34).transition(.fade).id("menu")
        }
    }.frame(height: 28).zIndex(1)
    Text("Below").padding(12).fillWidth().background(.surface)
    Spacer()
}.padding(16)
```

- The `ZStack` has the button's height, so the open list does not push the views below; `.offset(y: 34)` puts it under the button, and `.zIndex(1)` draws it above the later siblings. Clicks reach it where it is drawn.
- No ancestor between the list and the page may `clip()` or scroll, or the list is cut at its edge.
  Inside a scroll view, put the list in the page's top-leading `ZStack` and open it at the control from the tap: `.onTap { menu = ["open": true, "x": rootX - x, "y": rootY - y + 34] }` with `.offset(x: menu.x, y: menu.y)`. `.geometry($g)` also gives a view's `rootX`, `rootY`, as laid out (scrolling does not change them).
- To close it on a click outside, wrap the page in a `ZStack` and add a clear full-size `Rect` with `.onTap { open = false }` before the list while it is open.

## Menu at the pointer

`.onMenu` runs on right click and Control-click with `x`, `y` in the view and `rootX`, `rootY` in the whole document. Store them and offset the menu card in a top-leading `ZStack` that fills the root; clamp it with the root's size from `.geometry`:

<!-- fragment -->
```loom
state menu = ["id": 0, "x": 0, "y": 0]
state screen = ["width": 400, "height": 640]
ZStack {
    Page()   // a bubble: .onMenu { withAnimation(0.2) { menu = ["id": m.id, "x": rootX, "y": rootY] } }
    if menu.id != 0 {
        ZStack(alignment: .topLeading) {
            Rect().fill(.clear).fillWidth().fillHeight().onTap { menu.id = 0 }
            MenuCard().frame(width: 220).offset(x: clamp(menu.x, 8, screen.width - 228), y: clamp(menu.y, 8, screen.height - 140)).id("menu")
        }.fillWidth().fillHeight().transition(.fade).aboveNatives()
    }
}.geometry($screen)
```

Tests open it with `menu("bubble-1", x: 20, y: 10)`. A tap gives no pointer position, so a menu opened by a button is a popover at its control. The `recipes` topic (Chat) has the whole screen.

## Host equivalents

| In the document | In a host |
|---|---|
| Confirmation overlay | `await ui.confirm(…)`, or `ui.confirm("event", …)` that runs `on event()` |
| Menu overlay | `ui.menu(…)` from `.onMenu`, `.onLongPress` or a bar button; it opens at the click |
| Sheet overlay | `meta presentation = "modal"` or `"popover"` on a screen of its own; `emit("open", …)` asks the host to show it |
| Escape in `on key` | The same; call `ui.pass()` for keys the screen does not take |

The `ui` library exists only with a host; standalone `loomc` reports `unknown library ui`, so build the overlay in the document when it must work everywhere.

## One-shot effects and flights

`import effects`, then call it from an action. Both draw a picture from the host's overlay effect factory above the document and its native views, never take clicks, remove it when done and call the `on` handler named `then:`. Without a factory, or for a name it doesn't know, nothing is drawn and `then` still runs.

```loom
import effects
state flying = false
state statusId = 5
on statusChanged(origin) {
    flying = true
    effects.fly("sticker:\(statusId)", origin, "status", ["then": "landed"])
}
on landed() {
    flying = false
    effects.play("effect:\(statusId)", "status", ["size": 160])
}
Image("status:\(statusId)").frame(width: 20, height: 20).opacity(flying ? 0 : 1).id("status")
```

- `effects.play(name, at, options)` centres the effect on the element `at`, or with `"anchor": "leading" | "trailing" | "top" | "bottom"` puts its centre `"inset"` points in from that edge (leading and trailing follow right-to-left layout).
  `"size"` is a number or `[w, h]` (default the element's size). It is removed when the host reports the animation finished, or after `"duration"` seconds (default 3).
- `effects.fly(name, from, to, options)` flies the picture from `from` (a rect `[x, y, w, h]` in the view's points, or an element id) to the centre of the element `to` in `"duration"` seconds (default 0.2, linear).
  The path is the parabola of a reaction flight: through the midpoint `"elevation"` points (default 50) below the start when the target is above it, above the start otherwise. It grows to `"scale"` (default 2) at half time and back. `"size"` defaults to the target's size.
- A name `frames:KEY:loop|once|still` is drawn by the engine itself from the frame source (`LoomFrames.source`), the same on the Mac, Linux and Windows, and the factory is not asked. `once` ends with its last frame; `loop` and `still` end only by `"duration"`, so a played effect is usually `frames:KEY:once`. Without one of the three modes, or with a key the source doesn't know, nothing is drawn and `then` still runs.
- The flight is Core Animation only, so the main thread does nothing per frame; under the test animation clock it is sampled frame by frame and lands on the clock. With Reduce Motion `fly` draws nothing and calls `then` at once. Lite modes and per-screen switches stay in the document: skip the call.
- At most 8 overlays run at once in user and untrusted documents (64 in app documents); a call past the limit draws nothing and calls `then` at once. The overlay lives in the view's own layer, so a flight that starts outside the view is clipped where the view clips.
- Hide the target while the picture flies (`.opacity(flying ? 0 : 1)`) and show it in the `then` handler, as above.
- The host supplies pictures with `LoomView.overlayEffects = { name, size in … }`, returning a `LoomOverlayEffect`: its `layer`, and `play(finished:)`, which starts the animation and calls `finished` when a one-shot effect ends.
