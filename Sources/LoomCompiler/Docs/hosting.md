# Hosting

How a host embeds documents: native views over and under Loom's layers, click routing, the text menu, pointer lock, hosted media that follows animations, host switches on `LoomView`, the particles engine and layer hosts (`LoomLayerHost`).
Host text, native fonts, hosted glass and glass groups, several ScrollViews in one view, rendered-text find, the visible-rect hook, gradient spaces and the other host hooks are in `hosting-surfaces`. Read it when you write the Swift side of a host; a document author needs only the reference topics.

[Native views and click routing](#native-views-and-click-routing) · [Hosted media](#hosted-media) · more in `hosting-surfaces`: Host text, Glass, Other host hooks; in `hosting-windows`: Native renderers, Windows, Child documents, Layer hosts

## Native views and click routing

### aboveNatives details

`aboveNatives()` (or `aboveNatives(cond)`) draws the view and its subtree above every native view of the screen (hosted `Media`, text fields, search fields, native scroll hosts). Without it, Loom layers always draw under native views, so a bottom panel over a hosted native block is hidden.
Inside a horizontal `ScrollView` or `HList` the modifier is ignored unless it says `.aboveNatives(inScroll: true)`. In a `LoomLayerHost` it draws in place unless the owner takes the host's `foreground` plane (the `hosting-windows` topic, Layer hosts).
With it (not in a `Pager`, and not inside a vertical `ScrollView`) the raised part follows the scrolled tile, is clipped to its clipping ancestor (`.cornerRadius(6).clip()` on the tile) and to the strip's viewport, and keeps the tile's taps, hover and wheel: a caption over a hosted video tile is ordinary markup.
A hosted playback control whose `clipsToScrollViewport` is true (default false) stops once its tile leaves the strip's viewport (no slack), within one visibility scan.
A layer-hosting native view (a Metal capture surface whose layer is the view's own) is hosted as is: Loom attaches it to the `LoomView` (window, superview, frame from the slot, a non-empty `visibleRect` while on screen), never adds subviews to it or replaces its layer, masks it to the tile and the strip, and stacks raised siblings above it;
give its control `hitPolicy = .none` to keep clicks for the tile.
- **How it draws.** The subtree's layers move into one extra layer-backed view that the screen keeps above its native subviews, created only while such a view is shown. Native views inside the subtree move into that view too.
  The nearest `clip()` ancestor still clips it (with its corner radius), and the view goes away when the subtree is removed or hidden (an animated removal fades it out first). Ancestors' opacity, transforms and masks don't apply to it.
- **Text fields.** A sheet that holds its own fields does not need the modifier; a dialog that must cover a sheet's fields does.
- **Clicks.** Clicks over the subtree's painted parts (anything with a background, border, shadow, effect or `onTap`, and every leaf view) go to the screen; clicks anywhere else, including the subtree's transparent stacks and spacers, reach the native views below.
- **In scrolls.** Inside a `ScrollView` or `List` the modifier is ignored: scrolled content keeps drawing under natives, so put the panel outside the scroll: `ZStack(alignment: .bottom) { ScrollView { … }; SelectPanel().aboveNatives() }`.
  A host whose page scrolls natively (a view with `nativeScrolling` and responsive scrolling, or `mediaFollowsScroll`) can opt in with `LoomView.aboveNativesInScrolls = true`: then an `aboveNatives()` subtree inside one vertical `ScrollView` (not a `List`, a horizontal scroll or a scroll inside another scroll,
  which still ignore it) draws in a raised view inside that scroll's native container, above the scroll's hosted views, and scrolls with the rows: `ScrollView { ZStack(alignment: .topLeading) { Media("avatar").frame(width: 100, height: 100); EditButton().aboveNatives() } … }` keeps Loom buttons and pills over a hosted view in the same page. Clicks follow the same painted rule;
  the nearest `clip()` inside the scroll clips it, and the scroll's viewport clips it like the rows.
- **Document-order lifting over media.** When the screen opts in with `LoomView.liftsContentOverMedia` and `LoomView.mediaFollowsScroll`, document order works without the modifier inside a vertical `ScrollView`: a view declared after a hosted `Media` in the same row (a later sibling of the media or of one of its ancestors,
  below the lazy row) whose frame overlaps the media's frame draws above it, for example a time pill in `ZStack(alignment: .bottomTrailing) { Media(…); TimePill() }`. A later `if` or non-lazy `for` counts by the views it shows, so `if selecting { Checkbox(…) }` after the media lifts the checkbox.
  It draws in its own layer-backed view inside the scroll's media container, above the hosted views and below the host's `mediaScrollOverlay`, at content coordinates. Not lifted: content declared before the media;
  content that doesn't overlap it; siblings up to and including the last later sibling that is or holds a `Media` (only content after the last media at a level is lifted, and that media lifts it too where it overlaps); content under an ancestor in the row with `pressScale`, opacity below 1, scale, rotation or a transform (those would not apply to the lifted copy);
  rows that are a single `Media`. A lifted view moves like the hosted views (snapped, or eased over the update's animation), and its ancestors' opacity, transforms and masks don't apply to it; the nearest `clip()` ancestor inside the scroll still clips it.
  There are two planes only: a `Media` declared after lifted content still draws under it, and a `Media` inside a lifted subtree stays with the scroll's other hosted views. The environment variable `TG_LOOM_SCROLL_MEDIA_ORDER=0` turns document-order lifting off.
- **Click-through.** With `LoomView.passesThroughUnpainted` (opt-in; give the view a clear `backgroundToken`) a click over no painted and no interactive element reaches the view under the `LoomView` (the same painted rule, plus any `onTap`, `onDrag`, `onPress`, `onScroll`, `onMagnify`, `onRotate`, `onDoubleTap`, `onMenu`, drop handler, scroll or list;
  `Media` slots and spacers don't count), so a row-wide document over a native view does not take that view's clicks or context menu. Drag-and-drop destinations are not guaranteed to follow this hit test. A `ScrollView` or `List` keeps every click in its frame, so a scroll-rooted page passes nothing through.

### belowNatives details

`belowNatives()` (or `belowNatives(cond)`) is the mirror of `aboveNatives()`: the view and its subtree draw in a layer plane under every hosted native view, including natives the host sank below the document with a negative `zPosition`.
Use it for a backdrop under native video or host-added subviews; an ordinary first child draws over them.
- **How it draws.** Each subtree has an anchor layer in a shared background host. The host exists only while it has anchors. Switching between `aboveNatives` and `belowNatives` releases the old anchor in the same render pass. `LoomView.belowPlaneZ` (-1000) puts the layer below the document and any higher host `zPosition`. Without the modifier nothing is created.
- **Clipping and motion.** The nearest `clip()` ancestor clips it (with its corner radius), as for `aboveNatives()`. Ancestors' opacity, transforms and masks don't apply to it, and its frame follows the view's laid-out frame.
- **Clicks.** A click over the plane reaches the `LoomView`, so `onTap`, hover and menus of the subtree work as usual, and natives above it keep theirs.
- **Where it is ignored.** Inside a `ScrollView`, `List`, `HList` or lazy container, and inside an `aboveNatives()` or `belowNatives()` ancestor, the view draws in place. A view with both modifiers keeps `aboveNatives()`. Hosted native views inside a `belowNatives()` subtree are not lowered: they stay in the screen's native stack above the plane.
- **Glass.** A `.glass(...)` view in the plane draws its material there, under the natives.

### hitThrough details

`hitThrough()` (or `hitThrough(cond)`) makes the view and everything under it event-less for the click routing of raised and pass-through views: a click over its painted parts reaches the native views below an `aboveNatives()` subtree, and a `passesThroughUnpainted` view lets it through (for example an edge fade drawn over a native list).
Taps, hover and menus of Loom elements are not affected, so give the view no handlers.
Hosted natives keep taking the clicks over them.
The host makes a native click-transparent per control with `LoomNativeControl.hitPolicy`. `LoomHostedControl(view)` wraps an existing view; `keepsSize:` keeps its size.
Without AppKit, adopt `LoomHostProvider` (`nativeHost`) or `LoomLayerProvider` (`nativeContent`).
`.view` (default) lets the whole view take clicks. `.none` makes it click-transparent: `ZStack { Media("video") }.onTap { … }` then delivers the click, hover, menu and wheel to the document under the video, whatever the native view's own `hitTest` does, inside scrolled containers and raised planes too.
A native or Loom view under a `.none` native still takes the click. `.subviews` lets only the view's subviews take clicks, so a control that spans a whole card but draws one opaque part takes clicks on that part and the rest reaches the card's `onTap`.

### Text interaction overlays

In an app-trusted document, `meta textInteractionOccluder = "overlay-id"` blocks pointer text selection, links, spoilers and implicit text menus when the element with that ID comes first in pointer hit order. Use it on an overlay with its own pointer action. Explicit `.onMenu` targets keep their pointer order.
A container whose pointer ordering must honour its children's z-index can use `meta hitTestDepthContainer`.

### Native paragraph clicks

With `LoomView.nativeParagraphAttributedText` a click on a link opens it, a click on a spoiler reveals it, and a click on the text itself never takes focus.
A plain click on such a text (no link, no spoiler, no selection) reaches the nearest tappable view under it, so `ZStack { Text(spans: section) }.onTap { … }` unfolds a caption section while its links keep opening; a click with no tappable view under it does nothing.

### Text menu

Right click or Control-click on a `Text` shows the host's text menu (`LoomUIContext.textMenu`).
- **Which texts:** a text with its own `onLink` (headers, footers, linked texts) gets it anywhere in its text box. A `selectable()` text without one gets it only over a link or while it holds a selection; elsewhere its `onMenu` container's menu shows. Other texts never get it.
- **What it acts on:** with no selection in the text, the word under the pointer (the whole link over a link) is what the menu copies. A selectable text also selects and draws it. Past the end of a line the whole text is used.
- **Precedence:** a text's own `onMenu` wins over the text menu, and the text menu wins over its containers' `onMenu`.
- **Copy:** the menu's Copy and Cmd+C go through `LoomUIContext.copyText` when the host sets it.

### Menus and drags in the host

`onMenu { actions }`: runs on right click, Control-click and VoiceOver "show menu" over the view; the nearest one under the pointer wins, and Control-click never taps. While it runs, `LoomView.menuEvent` holds the triggering event, so the host can show a menu at it.

Menu pointer tracking resolves `menu.<index>` rows from the current view tree once per movement. Hover uses the row bounds, and the highlight uses the inset bounds.

For a native Return shortcut, set `LoomMenuEntry.key` with `LoomMenuNavigation.returnKeyEquivalent(key:modifiers:)`, passing the native `NSMenuItem.keyEquivalent` and modifier mask. It accepts Return (`"\r"`) and keypad Enter (`"\u{3}"`), formats the control/option/shift/command symbols in that order, and returns `nil` for other keys. Pass the same string in the menu's display record.

Return and keypad Enter match either Return label with exactly those modifiers; Caps Lock, numeric-pad and function flags are ignored. The first enabled, selectable item without a submenu in the active level wins. A repeated match is consumed without invoking it again.
Without a match, plain Return activates the selected item or opens its submenu, and a modified Return is consumed without activating anything. Hosts should omit hidden native items and refresh entries when availability or shortcuts change.

`LoomView.dragThreshold` (default 3) sets the drag threshold: `0` starts the drag on the first moved pixel, so a 1 pt press-move-release is a drag, not a tap. A document sets it for one view with `.dragThreshold(points)` (the input topic); the view-wide value stays the slop of every other tap.

### Open animations from an element

`LoomView.interactionView(id:)` hands the host a view of one element to start an open animation from: a Loom `Image`, or the host's own view such as an avatar. Start it from the picture, never from a ring or frame around it.
`.morphRadius()` rounds that proxy with the element's `cornerRadius` or glass radius (`.morphRadius(12.5)`: that radius), at most half the shorter side; without it the proxy keeps the clipped layer's radius.

### Pointer lock and input capture

A document with `onLook` locks the pointer by itself on a click (see `onLook` in input); the host only adds what the engine can't know:
- **Notice.** Set `LoomView.inputCaptureHint` to the localized "Press Esc to exit" text. The engine shows it as a pill at the top of the view when the lock starts and fades it after 2.5 s; `showInputCaptureHint()` shows it again, for example when the host gives a game keyboard focus, and losing focus hides it. Without a text the pointer never locks.
- **Window routing.** If the window routes events before the view (a chat list's swipe-to-reply or back navigation), offer the view mouse moves, drags, scrolls, magnify, rotate and swipe while it is first responder: `routeCapturedPointer(event)` takes them while the pointer is locked.
  Without a lock, `capturesGesture(event)` says whether the document has an `onScroll`, `onSwipe`, `onMagnify` or `onRotate` under the event; latch that answer at a gesture's first event and send the gesture with `deliverCapturedGesture(event)`, which reaches only those handlers and never scrolls anything.
- **Release.** The engine releases on Esc, focus loss, key, occlusion, sheet, app and window changes, menus and modals, and when the view leaves the window or stops playback. `releasePointerLock()` and `LoomView.releaseActivePointerLock()` release it from the host; `pointerLocked` tells whether this view holds it. Only one view holds the lock at a time.

## Hosted media

### Media hosting

Content the host draws: the host's media factory (`LoomView.media`) turns the name into a native view, for example an animation or a sticker player; the name's format (schemes, suffixes) is the host's. Without a factory, or for a name the factory doesn't know, the box stays empty. The element's `.color(...)` reaches the factory, so a host can tint with it.
The name can follow state (`Media(playing ? "\(id):play" : "\(id):still")` with `.onHover { playing = hovering }`), and the factory updates the view in place. Rigid; the size comes from `.frame`. Never flattened into a row bitmap.
Inside a rounded clipping container (`.cornerRadius(r).clip()`) the view is masked to the container's rounded rect when it reaches a corner, unless the host view has its own layer mask;
a control that returns true from `clipsToScrollViewport` (default false) is also masked to a horizontal `ScrollView`'s viewport when it crosses its edge, and a click on a masked-away part doesn't reach it.
A control that draws outside its own frame (an effect that expands over the whole card) returns true from `drawsOutsideFrame` (default false): it is always masked to every clipping ancestor, square ones included, with the container's `curve: "continuous"` corners on macOS 10.15 and later, so whatever it draws stays inside the card's shape;
combine it with `hitPolicy = .subviews` so only its opaque part takes clicks.
`.padding` insets the hosted view (and the host's measured width) from the element's frame.
A host control that returns true from `followsAncestorMotion` (default false; every other hosted view is left as it is) follows the animations that its ancestors' layers run while it is placed at the final frame: `x`/`y` and scale keyframes (with their `since:` start), a spring or eased `offset`/`scale` change (not a press scale or a swipe reveal, which have their own handling,
and a rotation or blur: `rotation` keyframes and changes become an additive transform about the ancestor's centre sampled along their curve, `blur` keyframes and changes run on a blur filter the view's layer gets for as long as they run), the settle spring of a `Pager` or horizontal `ScrollView`, and, with `followsAncestorOpacity` (also default false), opacity keyframes and changes.
So `ZStack { Media("diamond") }.keyframes(scale: [1, 1.2, 1], rotation: [0, 12, 0], blur: [0, 4, 0], duration: 0.42)` pulses the hosted view with the drawn siblings; to know when a run ends, set the state that started it back in `after(0.42) { … }`.
Loom copies them (additively, scale pivoting on the ancestor's centre) onto the view's own layer, or onto the scroll container for the scroll view's own and its ancestors' animations, when they start, so hosted content fades, slides and springs with its drawn row, with no per-frame work;
when several ancestors animate opacity at once only the innermost is followed, and a view that is moving on its own frame animation ignores the ancestors' translation and scale while it moves.
Opacity contract: a control with `followsAncestorOpacity` follows every later change too, not only the value at creation:
a plain `.opacity(x)` change on the `Media` or any ancestor sets the view's layer opacity in the same update, and a `withAnimation(d) { … }` change or `.keyframes(opacity:)` runs on the view with the document's curve and duration, so a host never animates the view's alpha itself.
A control with `followsAncestorOpacity` also takes the static `.opacity` of itself and its ancestors (the host view's layer opacity, and the scroll container's for the scroll view and its ancestors), and, inside a scrolled container,
an `"in|out"` transition on it or an ancestor appears the view when the drawn row appears (not for rows realized by scrolling) and fades it out when the row leaves; its moves in a container stay immediate.
Every hosted view, opted in or not, also follows the moves its element and its ancestors make on their own `.animation`: the view is placed at its final frame,
and the move of each animated layer above it (its position, and its size about the layer's anchor; the `Media`'s own layer about its centre, since the view keeps its final size) is copied onto the view's layer as an additive animation with the same curve, duration and start, in the same commit,
so a reaction chip's emoji stays on its pill while the chip slides or grows, and a custom emoji stays in its row through the row's spring.
Nothing is walked until such a move starts. A view that is moving on its own curve, a pressed one and a `LoomHostFramedControl` don't follow.

### Runtime media data

A host can hand media bytes to a document at run time instead of naming a bundled asset, for example Lottie JSON it downloaded or generated.
- **Registering.** `LoomMediaData.register(json, kind: "lottie", id: "welcome")` (main thread) stores the bytes and returns the source `"lottie:data:welcome"`; a library function returns that string and the document shows it with `Media(source)`.
  Registering the id again replaces the bytes with a new `revision` and calls `update(_:theme:animated:)` on every hosted control showing it, and `update(_:size:scale:space:theme:)` on every `LoomHostedLayer` showing it (in a `LoomView` or a `LoomLayerHost`), so a host that resolves `Media` to a layer needs no view per row; `LoomMediaData.remove(id:)` drops them.
- **Resolving.** The host's media factory resolves the source on the path it already uses for that kind: `LoomMediaSource(element.style.image)` parses `<kind>:<name>` or `<kind>:data:<id>`, and its `payload` returns the registered bytes (only when the kinds match). The engine draws nothing itself; a factory that doesn't know the source leaves the box empty, as for any name.
- **Playback.** Flags after the name (they can follow state): `loop`, `once`, `still`, `last` (hold the range's last frame), `paused` (hold the frame), `manual` (no autoplay: wait for `play=`), `from=N` and `to=N` (a frame range;
  `frameRange(count:)` clamps it), `play=<token>` (a new token restarts from `from`), `at=N` (frame triggers: comma-separated or repeated, `frameTriggers` sorted, `frameTriggers(count:)` keeps those inside the animation).
  Other flags (`tint`, host-specific ones) stay in `flags`.
  A hosted control, or a hosted layer that adopts `LoomHostedPlaybackLayer`, is kept when only the flags change (same kind and name or data id, `LoomMediaSource.identity`) and gets `update` with the new source; other hosted layers are re-created for any change of the source string.
  `Media("lottie:data:\(anim):from=0:to=59:play=\(taps)").onChange { if newValue.event == "end" { done = true } }`
- **Events.** A control that adopts `LoomMediaPlaybackControl`, or a hosted layer that adopts `LoomHostedPlaybackLayer`, gets `onPlaybackEvent`.
  Calling it with `LoomMediaPlaybackEvent.ended(frame:)` (`["event": "end", "frame": n]`), `.looped(frame:)`, `.reached(frame:)` (`["event": "frame", "frame": n]`, once per `at=` trigger the player passes) or `.loaded(frames:)` (`["event": "load", "frames": count]`, the animation's frame count once the player has parsed it) runs the element's own `onChange`.
  Unlike the `changed` callback, a playback event never falls through to an ancestor's `onTap`.

### Host switches and control protocols

- **Hosted media.** Hosted `Media` views take the same appear, exit and move from the nearest view at or above them with an `"in|out"` transition: with `Media(m).transition("springGrow|springShrink").animation(duration: 0.2)` the native view springs in, shrinks about its centre and fades before it is removed, and slides to its new frame.
  A media view re-created by a theme or document change doesn't animate.
- **Handing a view to another element.** When the media factory returns a view that an element of the same update already hosts (one renderer view per call endpoint shared by `if paused { Media("v").id("a") } else { Media("v").id("b") }`), the view moves to the new element's frame and stays attached:
  the retired element neither removes it nor runs its exit on it, and the new element doesn't run its appear on it.
- **Host switches for hosted views (opt-in).** `LoomView.nativesFollowPaintOrder` keeps the screen's own hosted views stacked in the document's paint order (keyed siblings that swap places swap their views too, without re-creating them; a new view goes under a later sibling). Views inside a `LoomPresentationHost` always follow it.
  `LoomView.nativeMovesFollowCurve` moves a hosted `Media` view on the curve of its `"in|out"` owner: a spring `animation(mass:stiffness:damping:springDuration:duration:)` becomes Core Animation spring animations on the view's position and bounds; a zero duration and drag-tracking updates move it at once.
  A host that starts a flush with `LoomRustSession.animateNextFlush(_ duration:, curve:)` makes every structural move of that flush (siblings sliding to their new place, hosted `Media` views) use the given `LoomCurve` instead of the default easeOut, stretched to the longest duration requested for that flush.
- **Artwork layers.** Subclass `LoomHostedArtwork` for a layer in a `Media` element and override `arrange`, `hostChanged` or `playbackChanged`.
- **Playback in a window that is not key.** A `LoomNativePlaybackControl` or a playing `LoomHostedLayer` is paused while its window is not the key window (or is occluded).
  One that returns true from `playsInBackgroundWindow` (default false) keeps `setPlayable(true)` while its window is on screen and not occluded even when another window is key (a screen-share picker's live previews while the user clicks the window to share); the viewport scan is unchanged, and the other playback of the view still pauses.
- **Content slots.** A `LoomNativeSlot` wraps one hosted child. Its wrapper follows the Media frame and continuous corners, leaving child sizing to the host.
  The Media modifier `.mask(["verticalFade": [top, bottom], "duration": seconds, "curve": "easeOut"])` fades the child from clear to opaque at the top fraction and back to clear after the bottom fraction.
  Call `applySlot(element)` after attaching or resizing the child outside a document update. Removing the mask leaves unrelated child masks alone.
- **Host control protocols.** A host control that conforms to `LoomNativeMotionControl` gets every move as `move(to:curve:)` (the owner's curve, the structural easeOut, or nil for an immediate move) and lays out its own layers on it.
  A host control that conforms to `LoomHostFramedControl` (opt-in per hosted view: the screen's media factory returns such a control for the `Media` names it wants to own) keeps the frame its host gives it: Loom never sets its frame, never animates its appear, move or exit and never masks it to a rounded ancestor, so the host's own frame code and transitions stay as they are.
  Loom still creates it, updates it, stacks it (with `nativesFollowPaintOrder`) and removes it at once with its element, and calls `slotChanged(_ frame:)` with the rect its layout gives the `Media` (after `.padding`, in the `LoomView`'s coordinates, or the scroll document's inside a natively hosted `ScrollView`) when the view is created and whenever that rect changes;
  the default implementation ignores it.
- **Animated parameters.** A host control that conforms to `LoomNativeAnimatedControl` gets `.keyframes(params:events:…)` of its `Media` as `apply(_ values: [String: Double])` once per display frame while they run, and `handle(event:arguments:)` for their timed events (the `animation` topic, keyframes); use it for a Metal renderer's width, speed or progress that a layer transform can't express.
- **Handing a live view to another document.** `releaseNativeControl(id:)` takes a hosted control out of one `LoomView` (as `releaseNative(id:)`, which returns only its view) and `adoptNative(_ control:, forElementId:)` places it at the `Media` of that id in another, in the same call: the view moves to its new superview and frame without being re-created, without the factory,
  without an appear animation, and then follows that document's scrolling, clipping and motion like its own.
  Adopted before the element exists, it is used when the element appears. `LoomWindowOverlay.handOff(elementId:to:elementId:)` does both for a flight that ends in the presenter (a diamond that flew in an overlay and keeps spinning in its row). The control keeps the change callback of its first document.
- **Element snapshots for a hosted renderer.** `Media(m).snapshotSource(["amount", "currency"], padding: 2)` hands a host control that conforms to `LoomNativeSnapshotControl` a bitmap of those elements of the same document.
  `snapshotChanged(_ snapshot: LoomElementSnapshot?)` gets one premultiplied sRGB `CGImage` at the backing `scale` with every listed element drawn at its place, and its `rect` (the union of their frames grown by `padding`) in points from the `Media`'s top-left corner.
  Use it where a native renderer refracts, blurs or reflects text the document lays out, instead of shaping the same text again in Swift. The listed stacks are kept as layers.
  The capture runs after an update that changed a listed element (text, colour, frame, a loaded image), and only then; while one of them animates it runs on the frame clock, at most 60 times a second, and stops when they settle.
  An element that is hidden, under `preventsCapture`, or contains the `Media` itself is left out; with nothing left the control gets `nil`. Native views above the document and Metal drawables are not in the bitmap. Controls that don't conform pay nothing.

### Particles engine

An emitter fills its frame and takes the arguments of `particles(…)`. The default Core Animation emitter (CAEmitterLayer) runs on the render server and freezes when its window is occluded, miniaturized or not key. A window that cannot become key counts as key.
On Apple systems, `Particles("name.sks")` (an Xcode file in the host bundle) selects a hosted SpriteKit view. It pauses when hidden, culled or occluded and is released on removal. The page itself draws `engine: "spritekit"` with other images. Give both a `.frame`.
- **Colour over life on Core Animation.** `colors: […]` with `times: […]` keyframes every particle's colour over its life (`colors: ["#FFFFFF00", "#FFFFFF94", "#FFFFFF00"]` fades each speck in to 0.58 and out again).
  `times` are fractions of the life, one per colour, rising and clamped to 0…1; without them, or with another count, the colours are evenly spaced. Each channel is linear between keyframes and holds before the first and after the last.
  The keyframes run on the render server through the emitter's per-life value behaviours, replace the cell's `color` (set to opaque white, which they multiply), `colorRange`, `alphaRange` and `alphaSpeed`, and apply to every cell of the emitter (give the top-level `colors:`, not a `cells` record's).
  A fully transparent keyframe takes its nearest visible neighbour's RGB, so a fade to clear changes alpha only. Where the system has no emitter behaviours the cells fall back to a linear ramp to the last colour from the most opaque one (or the first, when the last is the most opaque).
