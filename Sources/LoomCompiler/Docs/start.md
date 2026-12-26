# Start here

What Loom is, the build loop, what works without a host, what a document cannot see, the rules that catch most mistakes, and which topic answers which question. Read it first, then `state`, then the topic for your task.

[Mental model](#mental-model) · [The build loop](#the-build-loop) · [Standalone and host](#standalone-and-host) · [What a document cannot see or do](#what-a-document-cannot-see-or-do) · [SwiftUI names with a Loom form](#swiftui-names-with-a-loom-form) · [Rules and pitfalls](#rules-and-pitfalls) · [Where to look](#where-to-look)

## Drive a screen

Start with the screen driver. After building LoomDesktop, run `python3 tools/drive/drive.py my.loom --steps '[{"press":"save"}]'` from the Loom checkout. In Telegram run `tools/loom/loom drive chatlist.list --steps '[{"press":"chat-1"}]'`. Omit steps to list targets. Use ids or role and text. Never click coordinates. Reserve screenshots for appearance.

## Mental model

Loom is a declarative UI engine for macOS, Linux and Windows. A `.loom` file in a small SwiftUI-like language compiles to a validated, data-only document that renders natively: with Core Animation layers on macOS, through GPUI on Linux and Windows.

1. A document is one `.loom` file: `state` slots, optional `component`s, `func`s, `type`s and `on` handlers, and a root view tree.
2. State slots are the contract with the host. The host sets them; actions change them; `emit("event", …)` sends events out (the `state` topic).
3. Views are a function of state. A change re-evaluates only what reads the changed slot and repaints only the layers that changed.
4. Actions run inside `{ … }` of `Button`, `.onTap`, `.onChange` and `on` handlers. Only actions assign, emit, start timers and `await`.
5. `$slot` binds a control to a whole slot; to change a field of a list item, use the control's plain-value form and an action.
6. Libraries (`import name`, then `name.fn(…)`) are the only way to reach host code; each function has an access level checked against the document's trust (`untrusted` < `user` < `app`).
7. Nothing animates implicitly: use `withAnimation`, a view's `.animation(…)` or `.transition(…)` (the `animation` topic).
8. Overlays (dialogs, sheets, menus, toasts) are `if` branches in a root `ZStack` (the `overlays` topic).
9. Every property is a modifier `.name(value)` or a labelled argument `View(name: value)`.

```loom
state name = "Alex"
state alerts = true

VStack(spacing: 12, alignment: .leading) {
    Text("Hello, \(name)").font(.title)
    HStack { Text("Alerts"); Spacer(); Toggle(isOn: $alerts).accessibilityLabel("Alerts").id("alerts") }
    Button("Save") { emit("save", name, alerts) }.id("save")
    Spacer()
}.padding(16).background(.groupedBackground)
```

## The build loop

```sh
loomc new screen screens/my.screen    # my.screen.loom, .test.loom and .mock.json in screens/
loomc check screens                   # compile and lint; 0 errors and 0 warnings is the goal
loomc check screens --fix             # writes the repairs a check is certain about; --dry-run shows them
loomc test my.screen.loom             # run the tests in my.screen.test.loom
loomc shot my.screen.loom out.png     # render at 2x; --scenario name, --dark, or --all <dir>
loomc tree my.screen.loom             # every element with its kind, id, frame and text
loomc docs Toggle                     # one entry: a view, a modifier or a function
loomc docs search scroll bottom       # lines that mention every word, in any order
```

Pass `--trust user` or `--trust untrusted` to `check` and `test` for plugins and widgets. Look at every PNG you render, in both themes.

## Standalone and host

`loomc` on its own is the engine with no host. A host (an app, or `--profile <dir>` from its `loomc export-profile`) adds components, libraries, theme tokens and images.

| Feature | Standalone `loomc` | With a host |
|---|---|---|
| Built-in views, modifiers, standard library | Yes | Yes |
| Engine libraries (`format`, `text`, `time`, `motion`, `scroll`, `events`, …) | Yes | Yes |
| Prelude components (`SwitchRow`, `Card`, …) | None (`loomc docs prelude` says so) | The host's; `loomc docs prelude --profile <dir>` |
| `ui` library (`ui.confirm`, `ui.menu`, `ui.pass`, `ui.focus`), `store` | No: `unknown library ui` | Yes |
| Dialogs, sheets, menus | Overlays in the document (the `overlays` topic) | The same, or `ui.confirm` and `ui.menu` |
| `meta` keys (`presentation`, `button`, `structuralAnimation`, …) | Accepted, not read | Read by the app's screen host (the `screens` topic) |
| Native text controls in shots | `TextField` with its text or placeholder; `SearchField` without its typed text | Same |
| Host images, media, avatars | Not drawn; any image name is an SF Symbol | Theme images, then SF Symbols |
| Theme tokens and font styles | The engine's defaults (the `theme` topic); unknown names are errors | The host's theme |

## What a document cannot see or do

A document sees only its state slots, its handlers' arguments and its libraries. The host owns the window, so these things never reach a document; each row says what to write instead. `loomc docs <SwiftUI name>` prints the matching row.

| Not in a document (SwiftUI names) | Do this instead |
|---|---|
| Clipboard (`UIPasteboard`, `NSPasteboard`) | `emit("copy", text)`; the host copies. `Text(…).selectable()` copies with Cmd+C. `onDrop` gets dropped text |
| Appear and disappear of the screen (`task`) | The host sets state or calls an `on` handler when it shows the screen. Timers (`after`, `every`) start from actions. A view's own `.onAppear`/`.onDisappear` run when it is created and removed (the `input` topic) |
| Sheets, popovers, alerts, menus (`sheet`, `popover`, `alert`, `confirmationDialog`, `Menu`, `Picker`, `popup`, `dropdown`, `toast`, `modal`) | An `if open { … }` overlay in the root `ZStack` (the `overlays` topic); in a host, also `ui.confirm` and `ui.menu` |
| Navigation (`NavigationStack`, `NavigationLink`, `navigationDestination`) | `emit("open", id)`; the host pushes the next screen. Inside one screen, swap the page with `if` (the `layout` topic, Responsive layouts) |

An unknown action modifier with a block, such as `.onKeyPress { … }`, does not compile and names the action modifiers that exist.

## SwiftUI names with a Loom form

These reach a document under other names. `loomc docs <SwiftUI name>` prints the matching row.

| SwiftUI names | In Loom |
|---|---|
| Bindings and state (`@State`, `@Binding`, `Binding`) | `state x = …` and `$x` for a whole slot (the `state` topic). A field of a list item: `Toggle(value: item.on).onTap { … }` |
| Scroll offset and scroll events (`onScrollGeometryChange`, `onScrollPhaseChange`, `scrollPosition`) | `ScrollView(offset: $y)` writes the offset into a state slot in the same update as the scroll, `.onScroll { dx, dy, phase … }` for raw wheel events; `.geometry($g)` on it adds the extents and `g.fromBottom` (the `lists` topic, ScrollView). Tests `scroll(70, id: "list")` and read the slot |
| Scrolling to a row or an edge (`ScrollViewReader`, `scrollTo`, `defaultScrollAnchor`) | `import scroll`, then `scroll.to("list", "bottom")`, `scroll.to("row-42", "center")` or `scroll.toOffset("list", 0)`; `ScrollView(anchor: .bottom)` opens at the bottom and stays there (the `lists` topic, ScrollView) |
| Viewport and container size (`GeometryReader`, `containerRelativeFrame`, `onGeometryChange`) | `.geometry($size)` writes a view's width and height into a slot (the `layout` topic, geometry); `ViewThatFits` picks among alternatives. The mock's `width` and `height` set the viewport for tests and shots |
| Pointer position (`contextMenu` at the cursor) | `.onMenu { … }` gets `x`, `y` in the view and `rootX`, `rootY` in the root (the `overlays` topic, Menu at the pointer); in a host, `ui.menu` opens at the click. Tests `menu("id", x: 20, y: 10)` |
| Keyboard keys (`onKeyPress`, `keyboardShortcut`, `focusable`) | `on key(name, modifiers)`: arrows, `escape`, `pageUp`, `pageDown`, `home`, `end`, `return`, `delete`, `space` (the `input` topic); tests send `key("shift+left")`. `.focusable(false)` keeps a tappable view, button, slider or field out of the Tab order (the `input` topic, focusable) |
| A growing multi-line text field (`TextEditor`, `TextField(axis: .vertical)`, multiline) | `TextField(…).lineLimit(5)` wraps and grows up to five lines, then scrolls (the `controls` topic, TextField) |
| Reordering (`onMove`, `ForEach(…).onMove`) | `.onMove { … }` on the `for` gets `from` and `to` (the `lists` topic, Reordering) |

## Rules and pitfalls

- **Key every loop over records** (`for item in list key item.id`): rows keep their state and moves animate (the `lists` topic).
- **Data-sized collections go in a `List` inside a `ScrollView`.** A `for` outside one builds every row and needs a compile-time bound such as `slice(items, 0, 50)`.
- **Large data comes from the host or the mock file**, not from a `state` initialiser (the `state` topic, Slots).
- **Rows animate only with an animated update and a `.transition`** on the row (the `animation` topic).
- **A root view shorter than the viewport is centred vertically.** End the root `VStack` with `Spacer()`, or use a `ScrollView`.
- **Native text fields paint over Loom's layers.** An overlay that covers one takes `.aboveNatives()` (the `overlays` topic).
- **Label controls for accessibility** and **give everything a test touches an `.id`**, inside the viewport (400 × 700 pt unless the mock sets `width` and `height`).
- **Do not add state for tests or screenshots.** State slots are the host contract.
- **Use theme tokens and `l10n` keys**, not literal colours or user-visible strings, and keep geometry on whole points.

## Where to look

| Task | Topic |
|---|---|
| Slots, `$` bindings, controls over list items, assignments, functions, handlers, events, timers | `state` |
| Components, modules, types, libraries, expressions, functions, lambdas, `await` | `language` |
| Size and placement, containers, responsive layouts, `geometry`, `offset`, `zIndex` | `layout` |
| Lazy lists, scroll offset, `scroll.to`, sections, sticky headers, paging, swipe actions, reordering, grids | `lists` |
| Dialogs, sheets, toasts, drop-downs, menus | `overlays` |
| Taps, gestures, hover, keys, focus, text input, drag and drop | `input` |
| VoiceOver labels, values, actions, rows | `accessibility` |
| Buttons, switches, sliders, segments, text fields, pickers | `controls` |
| Find a view; text, images, shapes, SVG, hosted media | `views` |
| Fonts, markdown, spans, highlights, counters | `text` |
| Colour tokens and font styles; corners, borders, shadows, gradients, blur, glass | `theme`, `surface` |
| Restyle a host's screens without changing their logic: skins, contract components, `BuiltIn()`, protected screens, making a skin live with an agent | `skins` |
| Animate a change, transitions, lists, expand and collapse, text morph, keyframes | `animation` |
| Tests, mock files, scenarios, screenshots, the element tree | `testing` |
| A message from `loomc` you don't understand | `troubleshooting` |
| Built-in functions | `stdlib` |
| Complex screens that combine the primitives: a chat thread, a media grid with a viewer, a profile with a collapsing header | `recipes` |
| Host screens, overrides, `meta` keys; the `loom_*` agent tools | `screens`, `agents` |
| Every name the running engine knows; library functions with their access | `reference`, `libraries` |
| Exact sizes, timings and formulas; host-side switches and hosted views; product views | `metrics`, `effect-metrics`, `hosting`, `specialised` |
| Shaders, physics, 3D, games, audio | `shaders`, `physics`, `scene3d`, `game`, `audio` |
