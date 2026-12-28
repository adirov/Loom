# Whole-page pixel comparison

Run the existing corpus preparation and projection preparation from FORMAT.md. Keep results.jsonl, bundles, telegram/profile and projection together. Each entry uses its original page.loomb, mock scripts and expected number of checkpoints. Projection supplies input events, strings, host replies and script boundaries to the Rust runtime. Its display transcript never supplies pixels.

Build the Swift recorder target loom-runtime-record with LOOM_PORTABLE=1, LOOM_RUNTIME_PROOF=1 and LOOM_PIXEL_PROOF=1 in Release. Set LOOM_RUST_LIBRARY and LOOM_PHYSICS_LIBRARY to the directories containing the bridge and physics libraries. Add -Xlinker -L/absolute/path/to/gpui/lib -Xlinker -lloom_gpui to the Swift build for the capture-enabled desktop library. On the farm run the Swift build through fw. macOS ImageIO remains the authoritative reference. Supplementary Windows and Linux runs require rebuilding the capture-enabled desktop library from this checkout. Its PNG reader accepts only straight RGBA8 without color conversion. All platforms use the same frame protocol and comparisons. Build the Rust adapter with the installed desktop renderer dependencies and its pinned toolchain.

On Windows, use the Visual Studio build environment and the capture-enabled `loom_gpui.dll` and its import library. Put the library directory on `PATH` (and use it for `LOOM_HOST_LIBRARY`). Replace the Unix linker options above with `-Xlinker /LIBPATH:<library-directory> -Xlinker loom_gpui.lib -Xlinker /STACK:8388608 -Xlinker /MANIFEST:EMBED -Xlinker /MANIFESTINPUT:<absolute-path-to-Devkit/desktop/windows/Tests.manifest>`. The existing manifest selects Common Controls 6 for the recorder and the build-time `loom-plans` host. The installed Swift and native libraries must use the same target architecture. Run `python -B rust/runtime-proof/check_pixel_clock.py <recorder-executable>` to verify rendering and the replay clock at both scales. For an independent comparison after rebuilding a linked desktop library, pass `--no-swift-frames` to `pixels.py`.

    python3 -B rust/runtime-proof/native/build.py /tmp/loom-proof-native
    python3 -B rust/runtime-proof/pixels.py CORPUS/results.jsonl SWIFT_RECORDER /tmp/loom-proof-native/target/release/loom-proof-pixels PIXELS.jsonl

Set LOOM_PROOF_LOCALE_HOST to the absolute path to a recorder implementing the locale command to replay platform formatter calls. The native renderer starts that command on demand. Use --timeout SECONDS to set the per-engine deadline at each scale for long scripts.

Run `python3 -B rust/runtime-proof/theme_names.py CORPUS/results.jsonl` to list the icon and theme names in Swift's projected image properties across all recorded steps. This includes names assembled during interactions. Pass `--missing-from DIRECTORY` to list only names without files in both appearances. Give this list to the application's image exporter. A projected property may be clipped or hidden. The inventory alone cannot establish that an image is visible or that a page matches.

Use --picture-catalog DIRECTORY or LOOM_PROOF_PICTURE_CATALOG to supply the same exported app theme bitmaps to both engines. The directory contains day and night variants. Freeze this catalog for the duration of the run and build both recorders with catalog support.

With `--manifest`, `picture_catalog.py` accepts a list of packets in `images.json`. It matches each name against the recorded page's projected images and inline spans. A shared image for the same key and appearance takes precedence. To add a pack to a page-keyed recording, pass `--samples rust/runtime-proof/samples`.

For missing sample pictures, select the recorded rows in a separate manifest beside the original. Inspect the inventory and keep only names that need samples. The following commands make a small landscape per name, appearance and scale. The name determines the colors so a swap is visible. Pass the resulting directory to both recorders through `pixels.py --picture-catalog CATALOG`.

    python3 -B rust/runtime-proof/picture_requests.py CORPUS/selected.jsonl > requests.jsonl
    python3 -B rust/runtime-proof/sample_pictures.py requests.jsonl PACK
    python3 -B rust/runtime-proof/picture_catalog.py CATALOG PACK PACK/images.json --manifest CORPUS/selected.jsonl

For a 121-point assistant frost mask, use `rust/runtime-proof/samples` as the pack in the last command. It supplies a duck silhouette with a transparent background at both scales.

The output path must be new. Each row identifies the source and bundle. Each backing scale has a result. A differing frame records its step and the first differing pixel with both RGBA values or the two dimensions. An unavailable capture records the error. Equality requires both independently launched engines to exit successfully after emitting the expected number of complete frames at both scales. Nonuniform frame counts distinguish a visible drawing from a uniform window. Unrecorded inputs are identified separately in the corpus manifest.

The Swift recorder plays each script on LoomRenderer.Screen and paints it into the desktop host. Rust plays the prepared commands through the runtime-proof session, builds its own Display with the requested backing scale, and sends the display to the gpui presenter. Unbound drawing resources can prevent a Rust capture. The comparison measures the desktop capture path on the machine running both executables.

Each page and scale runs in a fresh pair of processes. Both engines keep the page and its clock across checkpoints and draw each checkpoint in a fresh headless window. Reusing a window on just one side can change image sampling after a resize even when the image bounds are identical. The runner sets LOOM_CAPTURE_RETAIN_RESOURCES=1 for both. In a gpui capture build this keeps image and text handles alive while a single screen is being replayed across headless windows. Rebuild the desktop library linked to the Swift recorder when this behavior changes.

In both engines the time that `time.media` returns moves on when a checkpoint is drawn. A handler that runs between two checkpoints reads the time of the first, a view that appears reads the time of the second. Swift's desktop page answers it with its own clock, so a value or sequence from the mock file reaches neither engine. Run `python3 -B rust/runtime-proof/check_pixel_media_time.py SWIFT_RECORDER NATIVE_RECORDER` to check this.

The drawing surface publishes the viewport to widthState and heightState on first display. A projection made before this update can lack a measurement the displayed page requests. When Rust reports MissingReply, the runner calls the Swift recorder with `drawing-hosts BUNDLE FILE` to collect a fresh projection with the viewport published. If the reply is missing during scroll motion on a page that measures text, it uses `pixels BUNDLE SCALE FILE` instead. Drawing the scroll reveals labels that publishing the viewport alone can miss. It replays the original commands from checkpoint zero, matching the exact call arguments and comparing all pixels against the same Swift capture. The result retains the first error in `projectionError`. A missing reply on this second pass remains unavailable.

Each native frame is LPX1 followed by four little-endian u32 fields giving the zero-based checkpoint, backing scale, physical width and physical height. Exactly width × height × 4 tightly packed RGBA8 bytes follow in top-to-bottom order. The comparator checks every channel, including alpha. PNG metadata and compression do not participate.

Run first_causes.py RESULTS.jsonl FIRST-CAUSES.tsv after a complete comparison. Each recorded page that failed to match contributes once, at the earliest observed failing checkpoint across the two backing scales. Named picture and hosted-slot errors retain their names in RESULTS.jsonl. Pixel differences include the topmost recorded Swift drawing operation whose bounding rectangle contains the sample, when available. This locates the difference in the reference projection. Overlapping operations, transforms and masks can affect which operation produced the final color.

## Random pages

Run `python3 -B rust/runtime-proof/check_random_pixels.py loom-runtime-random SWIFT_RECORDER NATIVE_RECORDER 1 300` with paths to the three executables. With no range it checks seeds 1 through 300. Give a single seed to repeat it. The generator is the `loom-runtime-random` binary in the `loom-runtime-proof` package. Each page keeps its 24 generated actions. Eight additional actions interrupt a fade on a card with text and a sample picture. Each four consecutive seeds cover both directions in both themes. Every checkpoint runs at 1× and 2×.

Use the same command with `301 600` for the second series. Each page isolates one kind of content. The script generates these pages directly from the seed. Each block covers light and dark, left to right and right to left, at 1× and 2×. Give the first and last seed of a block to check it separately.

| Seeds | What to look for |
| --- | --- |
| 301–324 | Text fields with initial text, typing, a placeholder when cleared and a disabled state |
| 325–348 | A document menu opened by `.onMenu`, held open and closed by tapping an item |
| 349–372 | Sliders at a fractional value and at the minimum, zero and maximum |
| 373–396 | Toggles reversing partway through a change |
| 397–420 | Segments switching between the first and last title |
| 421–444 | Linear, radial and conic gradients with three stops |
| 445–468 | Rotation |
| 469–492 | Uniform or horizontal scaling |
| 493–516 | A path mask with a triangular hole under the even-odd rule |
| 517–540 | A change of tint on the transparent duck sample |
| 541–564 | Multiline text with mixed span styles |
| 565–600 | Keyed rows entering, leaving and swapping places in a list |

The script samples rotation, scaling and each list change at the start, during motion and after it settles. The shared input commands cannot set field selection or IME marked text. Host menus and native editing menus are outside the document capture.

The control changes a rectangle's color on the Swift side after recording the Rust inputs. Exactly 48 pixels at 1× and 192 at 2× must change at steps 1 and 2 only. The runner prints one JSON line per differing frame with seed, scale, step, pixel count and the first differing pixel. The first differing frame at each scale also records the most frequent pair of differing colors in commonRGBA. This keeps an isolated edge from obscuring a larger difference.

For each page the runner replays the prefix up to the first difference, then removes actions, views, modifiers and rows while the same pair remains most frequent at that scale. For a difference at open, it also tests the static labels. If clearing a label makes the opening match and that label alone differs at a width of 16 to 32 points, it reduces the isolated label with its own color pair and host. If the result is a single Segments control, it also compares the page without that control and its selection commands to find other differences. Only the original page contributes to the per-frame counts. A seed can appear in more than one group.

The final JSON groups contain the seeds and a reduced example for each combination of remaining view structure and actions. Check these examples against the renderers to confirm the cause. When the white host reveals a difference in an otherwise uniform capture, the report includes the host and reduction keeps it. Unavailable captures and failures to repeat are reported separately. Any difference or error gives a nonzero exit.

## Pointer tilt

Run `python3 -B rust/runtime-proof/check_pixel_tilt.py SWIFT_RECORDER NATIVE_RECORDER` to compare a card that follows the pointer. Its test block uses `hover(x, y)`, which the recorder delivers to the desktop surface as a pointer move and the Rust runtime takes as `PageLayout::point_at`. Each page is hovered at six points and then far outside, with frame steps between, so the lean, the settling and the return to rest are compared at both scales. The pages cover pitch, yaw, perspective, origin, scale, depth, fit, thickness, shift, rotate, the return spring, raw, the colors of a tint along both axes, clips, shadows and two layers of one card.

## Tooltips

Run `python3 -B rust/runtime-proof/check_pixel_tooltips.py SWIFT_RECORDER NATIVE_RECORDER` to compare the tooltip of a view at the backing scales 1, 1.25, 1.5 and 2. The pointer rests at the middle and near the edges of the window until the tooltip is open, then until it has closed. The pages cover one word, wrapped text, lines of their own, more than twenty lines, Hebrew, Arabic, emoji, light and dark, a window smaller than the tooltip, a right-to-left page and a tooltip that moves on to its neighbour. An LPX1 header carries a scale of 1 or 2 as it is and any other scale in hundredths.

## Zoomed pictures

Run `python3 -B rust/runtime-proof/check_pixel_zoomed_pictures.py SWIFT_RECORDER NATIVE_RECORDER` to compare pictures that a transform makes larger, smaller, turned, mirrored or uneven, at the backing scales 1, 1.25, 1.5 and 2. Every picture is drawn with the samplings `linear`, `nearest` and `trilinear`, with its own transform and inside a group that has it. A box and a word go through the same transforms.

## Hosted media

Run `python3 -B rust/runtime-proof/check_hosted_resize.py SWIFT_RECORDER NATIVE_RECORDER` to check requested sizes, padding and sampling during a resize. The test supplies stripes at the two layout sizes and checks every intermediate checkpoint on both scales. It is separate from the page corpus.

With a Telegram checkout, the runner supplies Resources/tgs to both captures. Set LOOM_PROOF_SLOT_ROOT to the equivalent directory for a standalone checkout. The generated layout scenarios use the desktop benchmark’s sticker and emoji frames. Both hosts use the recorded clock. An undecodable bundled animation fails the capture.

The fixture host has no account, camera, web browser or attached child view. When the Swift painter exhausts its sources and the empty fixture host has no content, the recorder reports the unbound request. The Rust recorder independently reports its unresolved slots. With LOOM_PROOF_SLOT_AUDIT=1, each request precedes its LPX1 frame as SLT1, a little-endian u32 byte count and the UTF-8 source. The runner compares the multiset at every checkpoint before comparing every RGBA byte. An unmatched request, including a difference in multiplicity, fails capture. Matched empty requests are listed in unboundMedia for completed scales. They prove the fixture’s empty state only. Live content needs a separate run with the host attached.

A visible match requires a nonuniform checkpoint at each backing scale. If a matching scale is uniform and the projection contains drawing operations, the runner repeats the complete pair of scripts over white. Both passes must agree. The additional streams identify themselves with LPXW and use the same frame format as LPX1. The white pass exposes black ink on the headless window's default black surface. The JSON keeps each scale's original result and its whiteHost comparison.

To replay a group, append `--previous FULL.jsonl --cause 'hosted slot'` to the pixels.py invocation. Use an exact first-causes.tsv label and repeat --cause for a union. The previous results select source paths. Each replay uses the local bundles, projection and renderer binaries.

Run `python3 -B rust/runtime-proof/pixel_content.py CORPUS/results.jsonl FULL.jsonl SWIFT_RECORDER OUTPUT` to exercise empty state inputs on uniform pages. OUTPUT must be a new directory. Use OUTPUT/drawing.jsonl for the next comparison. It keeps every manifest row and every original script. For eligible views without authored mocks it adds a scenario with concrete dimensions, text or visibility and records its projection. OUTPUT/content.json lists the supplied inputs. Logic modules with no top-level drawing still require a visible host.

For a uniform page that needs specific state or elapsed time, pass `--scenarios FILE` to `pixel_content.py`. FILE maps relative page paths to mock scenario objects. For example, `{"generated/lights.loom":{"state":{"playing":true},"actions":[{"advance":500}]}}` opens the active state and advances half a second. The tool appends the scenario as `pixelSample` after the existing scripts in the new bundle. It keeps existing JSON mocks, skips Loom mocks, and refuses a duplicate scenario name.

Set `LOOM_PROOF_ACTIVE=1` for scripts that need an active window, such as particle emitters. Both recorders then paint at every explicit checkpoint, including steps between scheduled animation frames. The default remains inactive. Run `python3 -B rust/runtime-proof/check_pixel_active.py SWIFT_RECORDER NATIVE_RECORDER` to verify both states and both scales.

Add `--reveal-taps` to that command to retry taps blocked by an animated horizontal strip instead of filling empty states. Both scales must report the same offscreen or clipped Swift tap. The preceding projection must place the target in a horizontal scroll view with a reveal target. In a separate bundle the tool inserts 60 Hz frame steps up to the first frame past `LoomSlideMotion.stripDuration` before that tap. The extra frame avoids stopping short when the clock rounds down. The tool records the modified script and lists each original tap checkpoint in OUTPUT/content.json. Compare OUTPUT/drawing.jsonl at both scales. Every original command, assertion and added frame counts. Keep the original result alongside the timed replay.

On the farm, pixels.py shares completed Swift streams in ~/farm/handover/loom-rust-tools/swift-frames. Set --swift-frames DIR or LOOM_SWIFT_FRAMES elsewhere. Use --no-swift-frames to measure independent Swift repeats. Use the same recorder executable and frozen catalog for all lanes. Keep input directories, the recorder, and its library search paths immutable during a run. Each new pixels.py command resolves the libraries again. On Windows, the Swift toolchain’s `llvm-readobj` reads the recorder’s PE imports without loading it; the key conservatively fingerprints the existing candidates for each directly imported Loom DLL in the executable directory, standard Windows locations, working directory and PATH. A missing reader or unresolved imported Loom DLL fails the cache lookup; use `--no-swift-frames` for an independent replay. The key includes the bundle contents, scale, backing, recorder and linked Loom libraries on macOS, Linux ELF and Windows PE recorders, profile and selected resources. Only the selected day and night directories contribute catalog bytes. A writer validates every Swift frame and the process exit before atomically publishing a compressed stream. The comparison still checks the current Rust stream against each byte, including the hosted slot audit.

## Component modules

A file that exports components without mounting them needs a parent. Place a small calling document under HOSTS at the module's relative path, for example `HOSTS/Devkit/desktop/fixtures/row.loom` starting with `import "./row.loom"` and a call with sample arguments. Run `python3 -B rust/runtime-proof/component_samples.py MANIFEST HOSTS SWIFT_RECORDER OUTPUT`. It stages each host alongside the selected source and its sibling Loom modules, preserving the host profile and bundle number. Compare `OUTPUT/drawing.jsonl` with the same catalog and both recorders. Keep the original comparison and record these additional results separately. A host exercises only the components and inputs it calls.

When the missing input is a host palette, supply a sibling path ending in `.tokens.json` in HOSTS in place of the `.loom` host. For example, `HOSTS/generated/caret.tokens.json` containing `{"cursor":"accent"}` binds a color for `generated/caret.loom`. The sample compiles a separate copy with the token declaration and reuses the original bundle's scripts and mocks. It refuses pages that already declare tokens.

## Static host samples

Run `python3 -B rust/runtime-proof/hosted_samples.py RESULTS.jsonl OUTPUT` on selected matching pages with empty Media slots. It binds named samples to projected point sizes for each scale with a matching empty request. Use `--missing-pictures` instead for a named picture that stopped capture before a complete frame. That mode takes the exact resource error for each scale. Both modes leave Lottie to the animation host.

Use `OUTPUT/page-keys.json` as a page index with `picture_catalog.py --manifest`. Include the existing resources for those bundles. Run both recorders against the same new catalog and retain the original results. This tests placement of a static sample. It cannot verify the appearance of a live child view.

## Model host

A recording bundle can include a trusted `sample.tgm` model payload for `Model("sample")`. Both pixel hosts register it before the first checkpoint. Use a separate bundle with the original scripts and an additional scenario that selects the model. Run `python3 -B rust/runtime-proof/check_pixel_model.py SWIFT_RECORDER NATIVE_RECORDER` to compare a triangle with ambient light at both scales. The test fails if both hosts omit the mesh.

When a replay using fresh drawing replies reaches an archived move without a destination index, the recorder obtains fresh events with `project` and keeps the drawing replies. It repeats the comparison from the beginning. The scale result retains the stale move diagnostic in `eventError` alongside any first `projectionError`.

When a view-size retry encounters an unrecorded action, the recorder collects the calls made while drawing at that scale. It compares again from the first checkpoint and keeps the action failure in `drawingError`.

The pixel host includes the source replies for `theme.scale` and `theme.components` when recording drawing calls. Run `python3 -B rust/runtime-proof/check_pixel_theme.py SWIFT_RECORDER` to check both replies and compare the traced and untraced pixels at both scales.

While drawing, `theme.scale` is recorded at the backing scale being drawn, and every `effects.fly` and `effects.play` call with the handlers it sends and when. Run `python3 -B rust/runtime-proof/check_pixel_drawing_answers.py SWIFT_RECORDER NATIVE_RECORDER` to compare a page that measures text, reads both theme sources beside a bound host source and flies a sticker. Recording swaps the libraries of the open page, which binds its sources again. A source call the swap repeats with the same arguments is recorded once.
