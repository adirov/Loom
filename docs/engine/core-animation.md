# LoomCoreAnimation

A frame describes what to draw and when it moves. The engine owns identity, layout, paint, hit testing and animation time. Each host owns native resources, input, accessibility and presentation. A layer is a retained display item or one of its drawing parts. Backends may draw an item directly or retain a native subtree. A one-to-one CA binding means one native object per requested layer, with no second tree of Swift reference wrappers.

The engine and its portable rendering module are Swift on macOS, iOS, Linux and Windows. Core Animation serves both Apple hosts. GPUI supplies rendering and text on Linux and Windows through a thin C interface. The first proof was an animated story ring overlay on CA and on GPUI Metal in macOS Debug builds; it left with the StoryRing view (a story ring is now a host component of gradients and path masks). A native Linux or Windows host, general paths, spring sampling and the rest of the renderer remain to build.

## What Swift uses today

Census at Loom `26a4a552`, before the slice. Count each whole identifier, including repeated mentions on a line, strings and conditional code. Reproduce per directory with `rg --no-filename -o '\b(CA|CG|NS|CT|CI)[A-Z]\w*\b' Sources/LoomUI -g '*.swift' | sort | uniq -c | sort -nr`. Count imports with `rg '^import AppKit' Sources/LoomUI -g '*.swift'`. NS includes Foundation. These are source references, not per-frame costs. Line counts differ, e.g. 338 lines mention NSView and 855 mention CALayer.

| Swift sources | Files | CA | CG | CT | CI | NS | AppKit imports |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| LoomUI | 254 | 3,214 | 7,591 | 464 | 26 | 4,439 | 224 |
| Loom2D | 18 | 100 | 245 | 0 | 0 | 31 | 6 |
| Loom3D | 32 | 52 | 138 | 38 | 2 | 37 | 5 |
| LoomTools | 58 | 34 | 232 | 0 | 0 | 1,132 | 41 |

| Role in LoomUI | Dependencies and behavior |
| --- | --- |
| Retain, place and recycle | `Renderer.swift`, `Layers.swift`, `HostedLayers.swift`. CALayer 941, CALayerDelegate, CAAction 72. Insert, replace, reorder, detach, mask, pool, convert coordinates, inspect presentation. Bounds and origin, position, anchor, z, opacity, hidden, double-sided, clipping, flipped geometry, raster scale, antialiasing, corner mask and curve, border, background, shadow color/path/offset/radius/opacity, contents gravity, center, rect, filtering, minification and magnification. Skip unchanged writes using model fields. |
| Commit and schedule | `FrameCommit.swift`, `FrameClock.swift`, `LayerScroll.swift`. CATransaction 759 occurrences, including begin 244, commit 248, setDisableActions 225, completion 21, flush 10, duration 6, setValue 2, disableActions 2, timing function 1. Flush sites are in capture, shaders, automation, modal and test clock paths. CACurrentMediaTime 193, CADisplayLink 8, CAFrameRateRange 9, timer fallback, target times, pause/resume and speed, timeOffset, beginTime, local time conversion. |
| Motion | CAAnimation 104, CAPropertyAnimation 19, CABasicAnimation 186, CAKeyframeAnimation 57, CASpringAnimation 49, CAAnimationGroup 23, CATransition 7, CAAnimationDelegate 2, CAMediaTimingFunction 192 and its name 19. From/to/by, additive motion, key times, per-segment curves, discrete samples, mass/stiffness/damping/velocity, delay, repeats, autoreverse, fill, cancellation by key, presentation retargets and completion. Includes position axes, bounds and sizes, transform components, opacity, content swaps/crops, paths, colors, corners, stops, trims, filter and emitter key paths. |
| Geometry and transforms | CGFloat 3,130, CGPoint 1,204, CGRect 1,181, CGSize 492, CGAffineTransform 52, CGVector 5. CATransform3D family 391 including identity, make, concatenate, translate, rotate, scale, compare, invert and affine conversion, plus CATransformLayer 2. Parent and sublayer transforms, perspective and inverse hit tests matter as much as pixels. |
| Vector paint | CAShapeLayer 62, CAGradientLayer 23, CAReplicatorLayer 4. CGPath 107, CGMutablePath 49, fill rule, arcs, curves, line cap/join, dash, stroke range, CGGradient 17, stops, gradient space and masks. CGColor 568, CGColorSpace 134 plus RGB/gray factories and extended range checks. CGContext 145 for bitmap creation, clip, blend, fill, stroke, transform, text and image drawing. |
| Media and effects | CGImage 391, CGDataProvider 9, alpha info 25, bitmap info 17, orientation, blend and rendering intent. CAEmitterLayer/Cell 12/11, behaviors, CAMetalLayer 2, CARenderer 7. `VisualEffect.swift`, `Shaders.swift` and glass paths use named filters, backdrop, portal, SDF, displacement, highlights, color matrices, CIFilter, morphology and Gaussian blur. Runtime class names count even when unavailable. |
| Text and images | `CoreTextBackend.swift`, `TextSystem.swift`, `ImagePipeline.swift`. NSFont 211, NSAttributedString 120, NSColor 207, NSImage 31, NSGraphicsContext 23, image reps, font descriptors and paragraphs. CTTypesetter, CTLine 71, CTRun 44, CTFont 18, CGGlyph 8, advances, clusters, baselines, truncation, outlines, offsets and drawing. NSRange, strings and collection boxes include Foundation bookkeeping. |
| Native host | NSView 374, NSWindow 209, NSResponder 44, NSEvent 244, NSScreen 22, NSScrollView/NSClipView, tracking, cursors, drag, pasteboard, menus, sound, haptics, workspace and app lifecycle. NSRect/Point/Size, edge insets, NSAnimationContext, NSVisualEffectView 25, NSGlassEffectView 3, NSAppearance. NSTextView 26, NSTextField 23, text storage, layout manager, field editor, IME, spelling, selection and undo. NSAccessibility, elements, actions, notifications. Screen capture, mouse association and event fields also reach CG here. |

Literal animation paths at the same revision, grouped by role. The counts come from matching `keyPath: "…"` in Swift sources. Dynamic property lookup also occurs.

| Role | Paths and occurrences |
| --- | --- |
| Placement | position 40, position.x 4, position.y 1, zPosition 1, bounds 11, bounds.size 1, bounds.size.width 5, bounds.size.height 3 |
| Transform | transform 21, transform.scale 10, transform.translation.x 5, transform.translation.y 2, transform.rotation.z 5, transform.rotation.y 1, sublayerTransform 1 |
| Paint | opacity 53, contents 7, contentsRect 1, cornerRadius 5, backgroundColor 4, path 5, strokeStart 4, strokeEnd 5, locations 3 |
| Effects | birthRate 2, emitterPosition 1, emitterCells.spark.emissionLongitude 1, interpolated falloff and position keys 1 each |

## Swift rendering contract

The existing Element traversal owns layout, scroll, gestures and reuse. Keep that authority in Swift. An update binds values to a stable layer ID and generation. Split a layer into native drawing parts only when its paint needs it. An opaque native handle never becomes a document value. Backends can replay the same frame in a test without a view hierarchy.

| Proposed value | Meaning and CA binding |
| --- | --- |
| Layer | Parent ID and ordered children, bounds, position, fractional anchor, transform, clip, opacity, hidden and mask ID. Retain a CALayer and mutate changed fields. Release a removed subtree after its exit completes. Bump generation on recycle. |
| Paint | Solid color in a declared space, four radii, border edges, shadow, gradient or shape. Use native background, border and shadow fields for uniform styles. Use a shape or mask for unequal radii and compound strokes. |
| Path | Move, line, quadratic, cubic, arc and close commands, winding rule, cap, join, dash phase and trim interval. Use CAShapeLayer. Resolve gradient start and end in unit bounds, keep stable stop order and explicit interpolation space. Use CAGradientLayer with a mask for a gradient stroke. |
| Content | Text layout, validated image, effect or hosted surface by immutable resource key and revision. Keep selection, input, focus, scroll extents and spoken order in Swift and host services. A missing resource retains its bounds. |
| Motion | One explicit track per channel with a common start, duration, curve and repeat policy. Bind scalar tweens and keys to CABasicAnimation and CAKeyframeAnimation. Extend to spring parameters, additive channels, groups and transitions using synchronized tracks. |

- `LoomCoreAnimation` imports only `LoomGeometry`. Geometry owns `LoomPoint`, `LoomSize`, `LoomRect` and `LoomTransform`. Apple adapters convert through `cgPoint`, `cgSize`, `cgRect` and `cgAffineTransform`. Use logical points, top-left origin, positive y down, fractional anchors, radians internally, Double seconds and row-vector `LoomTransform3D`. Convert units at the adapter. Relative to anchor apply matrix, tilt, perspective, z rotation, scale × grow, offset + shift, then restore anchor. Multiply opacity by fade once over the group. Use the same matrix for hit testing, reject singular inverses.
- A proposed `LoomDisplayItem` carries ID, parent, end, frame, kind, style, flags and tracks. A `LoomFrame` carries target time, changes, removals and next wake. Use small value types and references by resource ID for expensive immutable data. Separate optional payloads from hot fields. Borrow buffers only during apply. Keep full snapshots for replay and diff tests. Avoid constructing a second display list on every scroll.
- The first vocabulary is a stroked ellipse mask, a linear gradient with a host palette, phased replicas and explicit scalar tracks for opacity, z rotation and the two stroke endpoints. Small value descriptions go straight to `LoomCoreAnimationCA`. It owns the actionless shape, gradient and replicator subclasses, geometry conversion, property names, boxing and animation construction. Existing native parents remain attachment points. The story ring's static bitmap and theme lookup stay outside this slice.
- A frame has one monotonic target timestamp. Use the display link's target, the timer's sample or a supplied test time. Nested work inherits it. A backend converts once into each animated layer's local clock, accounting for pauses. For GPUI keep time in Swift and send evaluated properties for the requested refresh. Preserve the start when binding late. A missed frame advances elapsed time, never a frame counter. The manual clock must reproduce the same samples without sleeping.
- One owner opens a transaction per dirty frame. Drain retired work, host updates and prepared pixels with `LoomFrameCommit`, apply structural changes in order and only changed fields, install explicit tracks, then submit once. A nested scope joins its parent. Disable implicit actions on engine layers. No flush, drawing, decoding or blocking inside submission. Idle pages request no tick. Standalone updates borrow the host transaction or establish one boundary. Completion scopes may nest without submitting. Release retired objects after submission.
- Keep final model values even during playback. Replace by (item generation, property, component), sample the outgoing track at the shared time, then animate from there. Before first commit read the track start. Keep presentation reads in the Apple adapter while migrating. Normalize finite key times to [0,1], hold the last leaving value until removal, cancel stale completions on reuse and settle to the final model on cancellation. Reduced motion skips optional motion while preserving completion and state. Match springs by sampled distance and settling time, including overshoot.

### Portable layout

Create one `LoomLayoutSession` per displayed document. Supply a host `TextMeasurer` for text and image sizes. The same object can implement `LoomSpanTextLayout` to supply fractional widths, heights and line counts for document calls to `text.measure`, `text.size` and `text.drawingSize`. Return nil to use the registered implementation. To keep the answers between calls, return a `LoomMeasuredTexts` from `loomMeasuredTexts` and pass its `current` a number that changes with your fonts. The session defaults to standard libraries and untrusted execution. Supply the corresponding libraries, environment and trust level when loading a document with host bindings.

```swift
let session = LoomLayoutSession(document: document, state: initialState, measurer: host)
session.engine.scale = backingScale
let root = session.layout(in: viewport)
```

`layout(in:)` flushes pending changes and returns the live root. Traverse `layoutChildren` in order. Frames are relative to the layout parent. Apply scroll offsets and clips during painting. Read `style`, inherited `effectiveFont` and `effectiveForeground`, `textRuns.rich.runs` with UTF-16 ranges into `textRuns.string`, and `style.image` for image references. Each inline image is attached to its run. Dispatch input through `session.runtime`, then call layout again. Keep the session alive and copy any values needed beyond the current frame. This API realizes lists eagerly within runtime limits.

Linux and Windows select the portable SwiftPM targets automatically. On a Mac, use the matching Swift.org toolchain and static Linux SDK with `LOOM_PORTABLE=1 swift build --swift-sdk x86_64-swift-linux-musl`. The manifest runs on the build host. Leave the variable unset for normal Mac builds and `swift test --filter LoomTests`.

### Implemented slice

The [animation timeline](animation-timeline.md) samples position and opacity for dedicated layers. Its `LoomAnimationTimeline.Transaction` batches property changes separately from the frame clock's `LoomAnimationTransaction`. The guide includes an interruptible slide and fade and a Metal comparison with native playback.

`LoomLinearGradient<Palette>` takes fractional endpoints and an opaque palette. The CA host can pass an existing color array without rebuilding it. `LoomStrokeLayer` combines local bounds, a `LoomEllipseStroke`, a normalized end and optional `LoomReplication` with count, initial rotation, angle step and delay in seconds.

`LoomScalarTrack` accepts a tween or strictly increasing keys from zero through one. `sample(elapsed:)` evaluates the three supported timing curves and wraps repeats. Invalid tracks produce no sample or native animation. `LoomAnimationTransaction` carries the clock target and computes delayed replica time. The existing frame clock sets the target once for a delivery and restores it on return. Outside delivery CA chooses the commit time. The CA extension brackets the existing frame drain, converts explicit starts to layer time and scopes removal completions. These changes cover StoryRing and the frame boundary. They do not replace unrelated native transactions, the static ring rasterizer or the rest of LoomUI.

### Capabilities and degradation

Resolve support once per device, scale, appearance and accessibility configuration. Invalidate affected resources on change. Capability selection must preserve layout, clipping, input and spoken content.

| Capability | Native path | Fallback and lifetime |
| --- | --- | --- |
| Text layout and draw | Core Text or the GPUI text system shapes the same runs used to measure and hit test. | Cache by layout ID, width, scale, font metrics and direction. Reuse a prepared glyph surface if the compositor lacks text. Preserve cluster maps and links. Use host fallback fonts and remeasure on font change. |
| Images and media | Resolve immutable IDs to validated, off-main decoded native surfaces. | Use a sized placeholder, poster or transparent bounds until ready. Key by revision, scale and color space, budget by bytes, drop stale deliveries on recycle. Telegram keeps untrusted decode in XPC. |
| Blur, backdrop, glass | Distinguish item blur from backdrop sampling and named materials. Host decides availability and reduced transparency. | Fall back from glass to supported backdrop blur plus tint, then an opaque theme fill. For content blur use a prepared filtered surface. For concealed content use an opaque cover if filtering fails. Never expose the original. |
| Other effects | Native masks, paths, gradients, shadows, shaders, particles, portals or scene surfaces. | Expand simple geometry, pre-render complex paint off-thread within a pixel budget, or use a poster/static color. Omit decorative motion first. No dependency on private classes in the model. |

## Test both renderers on a Mac

Every migrated primitive needs a Mac comparison before replacing its old implementation. Use the same Debug app, document, theme, scale, viewport, animation time and input trace for both backends. Select once at launch. With `LOOM_BACKEND` unset or set to `ca`, the app uses Core Animation. `LOOM_BACKEND=gpui` selects GPUI for the mirrored window content. The switch and loader compile only on macOS in Debug builds and in benchmark builds (`LOOM_BENCH=1`), which the [layout bench](../../Benchmarks/LoomLayoutBench/README.md) uses to time both. Any other Release build ignores both variables. iOS uses CA.

From the Loom root, with rustup and Xcode's Metal toolchain installed, build the optional development bundle and run the mirror tests.

```sh
bash Devkit/gpui/build.sh
export LOOM_GPUI_BUNDLE="$PWD/Devkit/gpui/target/LoomGPUI.bundle"
LOOM_BACKEND=gpui swift test --filter 'GPUIMirrorTests'
```

Launch the Debug Telegram executable directly or set the same variables in its scheme. Supply an absolute path to the locally built bundle. The app never discovers plug-ins in documents or skins.

```sh
export TG_ISOLATED_PROFILE=loom-ca
LOOM_BACKEND=gpui "$TELEGRAM_DEBUG_APP/Contents/MacOS/Telegram"
```

Capture the same window from Telegram with each backend (`tools/tgdev/tgdev windows`, then `tools/tgdev/tgdev shot --window "$ID" -o gpui.png`, relaunch with `LOOM_BACKEND=ca` for `ca.png`) and compare crops as well as the whole window. A blank or fallback frame fails even if most pixels match. Keep the Release before/after gate separate from this Debug backend comparison.

When the bundle is missing or a window gets no GPUI surface, `LoomGPUIHost.returnToPictures` turns GPUI text and flat scenes off and the window goes back to Core Animation.

First engine task is a Linux or Windows prototype. Submit a two-stop gradient and trimmed ellipse from Swift through the C surface, paint at two fixed phases and compare bounds, direction, coverage and close/reopen resource counts with CA. Use a real window or the pinned headless renderer on the target OS. The macOS lane has neither target runtime.

## Landing order and the iOS rebase

1. Prove typed paint and explicit tracks on an animated gradient mask (done on the story ring before it became a component). Compare native layer counts, timing, animation keys, resets, geometry and memory. Keep the document language and host API stable.
2. Move shared time and transaction ownership to the existing frame driver. Convert basic transforms, paintMotion, masks and gradients, then keyframes, springs, retargeting and removal. Compare fixed-time traces against the original renderer and verify one submission on list, modal and multi-view frames.
3. Emit stable IDs, order and change flags from the current traversal, first into a test recorder. Validate replay against full frames on reorder, clipping, recycle and scroll. Feed the CA adapter directly before extending the second renderer beyond the ring.
4. Add resource, text, effect and hosted-surface capabilities. Migrate tools, Loom2D and Loom3D through the same surface contract. Compare pixels, input, accessibility and Release performance before deleting each native path.
5. Replay common Swift fixtures through CA and both GPUI hosts. Require equal tree order, endpoints, change sets, sampled transforms and trim fractions. Test fractional scale, RTL, pause, dropped frames and disabling each capability. Measure alternating Release runs in Telegram for preparation, commits, hitches, live and post-close footprint. Reject regressions.

The [iOS plan](https://github.com/TelegramMessenger/Loom/blob/76e25eac8e7fff22255050cb96f335b6415e2de3/docs/porting.md) separates shared models from Apple view compatibility. Keep that split. At `76e25eac` the port has 160 unique commits against 1,227 on main since `5db2bcf2`. The branch diff is 537 files, +67,528/−6,385. Comparing both sides' `git diff --no-renames --name-only` from that base gives 253 overlapping paths, including 114 in LoomUI, 20 in LoomCore and 22 in Loom3D. This measures review exposure, not merge conflicts.

Rebase estimate for one engineer familiar with both hosts, in engineer-days, excluding device availability and GPUI work.

| Work | Days | Exit check |
| --- | ---: | --- |
| Reconcile manifest, portable targets and names | 2–3 | Start from current main, drop superseded SIMD/geometry/compiler work. Restore iOS 15 products and exclude Mac tools, XPC and editor. Build portable modules and a public client. |
| Replay the 15 LoomPlatform files and paired host files | 3–5 | Keep ViewCompat, WindowCompat, ColorCompat, FontCompat, BackingScale, InputEvent, TextFieldCompat, AccessibilityCompat and value/string/inset helpers at the Apple edge. BackingLayer attaches the common CA subtree. AnimationCompat submits explicit frame tracks. UIKit animates position and bounds size without overwriting scroll origin. |
| Reconcile renderer, text, lists, navigation and gestures | 6–10 | Replay by subsystem on current files. Drop duplicate CA shims on migrated paths. Share portable physics, motion and hit testing as proposed for LoomUICore. Retain UIKit touch, keyboard, IME, VoiceOver, lifecycle and GPU storage differences in the host. Recheck new main APIs and theme/resource lifetimes. |
| Restore tests, re-run apps and profile | 4–7 | Replay the 58 Swift UIKit test files and six touch traces. Check frame animation, keyed fade, rotated ancestors, glide, interrupted scroll, accessibility, memory warnings and background/resume. Run Mac tests, Telegram Release and simulator/device traces at 60 and 120 Hz. |

Total 15–25 engineer-days. Budget a further 3–5 if changes to native hosting or text selection require new fixtures. Keep the replay separate from this slice. Recheck the overlap and drop already landed changes before starting.
