# Runtime proof v1

From the checkout on macOS or Linux, build one tool at a time.

```sh
CARGO_TARGET_DIR=../out/rust cargo build --offline --release -j 6 --manifest-path rust/Cargo.toml -p loom-bridge
LOOM_RUST_LIBRARY="$PWD/../out/rust/release" LOOM_PORTABLE=1 LOOM_RUNTIME_PROOF=1 CLANG_MODULE_CACHE_PATH="$PWD/../out/clang" swift build -j 6 -c release --disable-sandbox --scratch-path ../out/swift --cache-path ../out/cache --config-path ../out/config --security-path ../out/security -Xswiftc -num-threads -Xswiftc 1 --product loom-runtime-record
CARGO_TARGET_DIR=../out/rust cargo build --release -j 6 --manifest-path rust/Cargo.toml -p loom-runtime-proof
python3 rust/runtime-proof/corpus.py smoke
```

The executable is development-only. The corpus driver runs two independent processes. Pass `--candidate /path/to/rust-recorder` to substitute an executable backed by loom-runtime. Each engine takes `record BUNDLE` and writes only the transcript to stdout. Diagnostics go to stderr and failures return nonzero. Compare individual bundles with `loom-runtime-proof REFERENCE CANDIDATE BUNDLE...`.

## Replay inputs

`loom-runtime-record prepare PAGE BUNDLE` accepts a source page with its sibling files or a binary. Use a fresh output directory. Binary inputs retain their original bytes. The bundle contains page.loomb, optional page.mock.json or page.mock.loom, page.libraries.json and page.test.loom, script.json, the decimal expected step count in steps, and the original path in name. LOOM_PROOF_PROFILE selects a host profile directory including optional modules. Use UTC and the C locale.

Read script.json in array order. Version 1 has a functions array of document function symbols for fixture expressions and a scripts array. Each script opens a fresh page with its named scenario. Use scenario dimensions, then document metadata, then 400 × 700 points. Use one pixel per point for paint. Measure UTF-16 units in 8 × 16 cells, wrapping at the integral column count (minimum one), splitting LF and respecting line limits. Images measure 16 × 16. Use the scenario theme and writing direction. The clock starts at zero, with wall epoch 1700000000. LoomMockSession supplies the recorded libraries, pending replies, timers and await timeouts.

Record open after immediate deliveries, then every step. Indices are zero-based. `mock` executes scenario.actions[index], `update` sets scenario.update, `fixture` executes step index in the original test block named by source (including setup in the indexing). `handle` sends source with args null parameters. `scrollIfPresent` moves the first visible scrollable by 240 points. A `hover(x, y)` step in a test block moves the pointer to that point of the page in pixel runs. `frame` advances 1000/60 ms and updates motion and layout. `idle` updates without advancing time. Tests run after scenarios with fresh state. The fixture parser evaluates each assertion. A failed fixture assertion adds an assertion row after that step and a diagnostic on stderr. Replay continues so subsequent states can be compared. The corpus command reports assertion failures separately and returns a failure status for them. Other execution errors end the recording.

A logical replay plan may contain `{"op":"resize","width":160,"height":360}`.
Both dimensions are finite points in 1…2048. The operation resizes the existing view without advancing the clock, reopening the document, or changing script. The project host header retains the initial size. The binary command argument is a list of two binary64 values; later projections use the new viewport until the next resize or open. An actual size change uses the Rust host presentation path, so document-bound width and height receive the new size in whole points. Repeating the same size does not publish again. Use `project` for checks involving layout-bound state: the standalone `core` command does not present a page. This is a logical proof, not a device pixel capture.

To check a live adaptive layout, build the Swift recorder and Rust proof-session and run `python3 -B rust/runtime-proof/check_resize.py path/to/loom-runtime-record path/to/proof-session`. The test checks all four channels on every frame: adaptive choice and retained state, nested clipping, and viewport-bound slots. Negative controls change one dimension, supply an invalid value, or change its wire type without changing the observations.

## Transcript

Each UTF-8 row has four fields separated by ASCII TAB and ends with LF. The fields are decimal step (starting at 0 across the whole bundle), element path or section, property, and payload. Compare bytes in order. The last row of each script repeats the last step with fields `- complete t` separated by tabs. Exit status, completion and step count must all agree.

* Values use n for null, t/f for booleans, i followed by a signed decimal integer, d followed by 16 lowercase hex digits of the binary64 bit pattern, and s followed by RFC 4648 padded base64 of the original UTF-8. b denotes base64 bytes. Lists are comma-separated in square brackets without spaces. Records are r followed by a list of key/value pairs sorted by key UTF-8 bytes. p prefixes the span run value list. A dash means absent.
* Step name and time in seconds come first, followed by state in slot order (encoded name as property), then all elements in child preorder. @0 is root, .N appends the child index. Each element gives kind, id, key, node, local frame (x,y,width,height), scroll (x,y,content width,height) and hidden flag.
* display.N is the back-to-front, depth-stable paint sequence starting at 0. A layer carries kind, absolute frame, clip and opacity. Each portable FlatDrawing operation carries its tag and operands in FlatOp order. Colors are sRGB RGBA. Text carries rect, color, text, spans, measured width and height, four insets and alignment. Vector carries rect, encoded bytes, current color and tint. Paint properties supply transform (x,y,scale,scaleX,scaleY,rotation), content and control inputs. This is a logical display list before device compositing.
* access properties form the logical LoomAccessibilityReader tree in reading order with explicit parent paths, role, label, value, number, on, help, enabled and actions, a list of [index, name] pairs, and offered, the names of all actions a screen reader lists: moving the row, its swipe options and the named actions. A dash denotes the root parent.
* call and event rows have separate per-step indices and contain name, arguments and the selected mock answer or pure result. Only new entries appear. A scripted async answer includes its delay and replies.

## Corpus and Release measurements

Run the following from the checkout after the Swift build. The decoder is the existing example in the runtime crate. Its six fields check slot, function, expression, action and node counts and the root index against model.tsv. Full step comparison requires an executable implementing the record protocol.

    CARGO_TARGET_DIR=../out/rust cargo build --release -j 6 --manifest-path rust/Cargo.toml -p loom-runtime --example decode --example proof-session
    python3 -B rust/runtime-proof/corpus.py all --telegram /path/to/prland --rust-decoder ../out/rust/release/examples/decode --rust-session ../out/rust/release/examples/proof-session
    python3 -B rust/runtime-proof/bench.py

The `local` and `all` selections take the gallery pages from a checkout of [TelegramMessenger/Loom-demo](https://github.com/TelegramMessenger/Loom-demo): set `LOOM_DEMOS_DIR` to it. Its commit is written to `generated/loom-demo-commit`.

Results go to ../out/proof. The corpus includes Telegram modules, English localization, tests and mocks, gallery sources and their modules, runtime fuzz samples and seeded layout benchmark pages. Paths identify source and binary inputs independently. results.jsonl records each page and bundle, preparation or playback error, observed parity, failed assertions and optional Rust decoder result.

The proof host assigns consecutive timer-handle suffixes starting at 1 within each script. Unmocked theme.key yields 1 for light and 2 for dark. Unmocked time.media returns the script clock in seconds. Generated layout benchmark dimensions are capped at the test host's 2,048-point limit. paint.scenePixels contains the current portable 3D raster bytes. Host windows, native resources and device compositor output are outside this projection.

The benchmark uses five fresh processes per page. bench BUNDLE returns four tab-separated fields per step (index, operation, elapsed nanoseconds, current whole-process resident bytes). Timings exclude transcript formatting. The list workload uses the seeded 3,000-chat benchmark and changes the connection string once. The game bundle uses the g3d-lighting gallery scene with orbiting point lights and shadows. The frame step synchronizes the portable scene, advances its clock and draws the next frame. Replay the same bundles with bench.py --prepared --recorder PATH.

## Comparing Rust session state

The advance operation carries the absolute script time in seconds as binary64. This includes frame steps and explicit fixture advances. Rust passes that time to Event::Clock.

`loom-runtime-record core BUNDLE | proof-session BUNDLE` replays resolved fixture inputs in the Rust crate. Swift sends one frame after each script step. Rust decodes the original page.loomb, opens a fresh Session per script and compares every named slot with the expected state. Open uses scenario overrides. Set and handler inputs go through Session::step. The values of one set go in the order of their names, each in a step of its own, and element onChange actions run after the last one, as in Swift; `check_set_turns.py RECORDER PROOF_SESSION` checks it. Idle and observation steps use an empty event batch. Unsupported events and state differences invalidate that script until its next open. results.jsonl records the first affected step and property or operation. The corpus reports state matches separately from full transcript matches and exits nonzero for gaps in either comparison.

Each frame begins with its little-endian UInt32 payload size, followed by three values in order: operation string, arguments and expected state record. One byte selects the value type: 0 null, 1 false, 2 true, 3 signed Int64, 4 binary64, 5 UTF-8 string, 6 list, 7 record, 8 span run list. Numbers are little-endian. Strings, lists and records carry a UInt32 byte, element or pair count respectively. Records contain alternating string keys and values sorted by UTF-8 key bytes. The argument to open or set is a record. A handler receives a list beginning with its name. The Swift reference supplies only the inputs to Rust operations. Expected state is read for comparison after Rust executes the operation.

## Full Rust comparison

Use the same Release builds and the existing corpus manifest. Run from the checkout.

    python3 -B rust/runtime-proof/replay.py
    python3 -B rust/runtime-proof/bench.py --prepared --rust ../out/rust/release/examples/proof-session

The replay driver selects only completed Swift recordings. It stages references beneath the manifest's projection directory. Use --prepare-only to refresh them and --prepared to reuse them with a new runtime build. results.jsonl lists the first failing step, channel and property or error, plus matching step counts per channel. The command exits nonzero for any gap. An incomplete script resumes at its next open. A page matches when all scheduled steps agree in all four channels.

The project command takes a bundle and an empty host file. Each script writes a length-prefixed core value to that file containing step count, width, height, dark mode, host calls, right-to-left direction and an optional record of scenario translations. Each call carries name, kind, arguments, answer presence, value and optionally the raw mock response for delayed deliveries. For pure calls, the optional final field marks a scripted sequence, the live media clock or a fixed media reply with the strings `sequence`, `clock` and `fixed`. Stdout alternates a framed core command and a framed UTF-8 transcript for each step. Length prefixes are little-endian UInt32. The driver stores this stream in steps.gz. To replay one page, decompress it into the standard input of proof-session BUNDLE project HOSTS. The driver supplies the English strings table for profile pages and Swift grapheme offsets for non-ASCII initials in seeded chat lists.

Rust receives the resolved inputs and mock responses. It executes Session events, matches subscription and await arguments, runs scheduled replies on the script clock and lays out with the portable cell measurer. Without CoreText the Swift recorder answers text.measure, text.size and text.drawingSize with the same cells. `check_text_sizes.py SWIFT_RECORDER PROOF_SESSION` checks these answers. The layout engine uses two pixels per point. The paint grid uses one. Comparison uses typed slots, element paths with kind, node, frame and scroll geometry, ordered logical paint rows and ordered access rows. Element kind names follow Rust's lowercase variant spelling. Coordinates and paint values retain their original binary64 bits. Device pixels and scene rasters are outside the comparison. The fifth one is described under Comparing the calls.

The Rust benchmark uses five fresh processes for the same prepared chat list. It calls Page::open and Page::step with the decoded event inputs, checks the scroll offset and samples process RSS immediately after opening. The driver reads the benchmark commands outside timed sections. Raw results go to rust-samples.json beside Swift's samples.json. Scene3D layout can replay through the runtime. Measuring the 3D frame requires a connected scene driver that produces raster pixels.

### Native locale service

The replay driver starts its Release Swift recorder in `locale` mode on the first unresolved locale query. The process serves batches for the lifetime of the projection. An explicit `--locale-host PATH` or `LOOM_PROOF_LOCALE_HOST` selects another installation of the same service. The host inherits the recorder's locale and time zone.

Each request is one JSON line containing an array of queries. A query is an array beginning with the numeric opcode and followed by its arguments. Strings have an s prefix, signed decimal integers an i prefix and hexadecimal IEEE binary64 bit patterns a d prefix. Record keys, booleans and null use their JSON representations. The reply uses the existing length-prefixed CoreValue encoding. It contains one array of scalar Foundation fields per query, in the same order. The service receives only the arguments supplied by Rust.

## Comparing the calls

The full Rust comparison has a fifth channel, calls. After every step it compares, between the two engines:

* the action and async calls, in order, with name, arguments and count;
* the events, in order, with name, arguments and the number of action and async calls made before each one in the script;
* the source subscriptions, with name, arguments and count. Their order within a step is not compared.

Pure functions are left out, and so are theme.scale, theme.components and time.cancelAwaits, which the Swift recorder answers itself. A cancelled await is the call await.cancel with the name and the arguments of the call that was cancelled. A call without a reply is in the list as any other call. A difference doesn't end the script, so the other four channels are still compared.

    python3 -B rust/runtime-proof/check_calls.py ../out/swift/release/loom-runtime-record ../out/rust/release/examples/proof-session

The check records one page in Swift and replays it on changed pages that draw the same: another flag, a lost call or event, a call made twice, two calls or a call and an event swapped, and an await that isn't cancelled. Each has to fail in calls while every frame and drawing stays equal.

## Keys and the focus

`rust/runtime/tests/fixtures/focus-keys.txt` is recorded in the real LoomView of a Mac. The first line is the compiled page of `focus-keys.loom` in hex. After it come the cases, each on a freshly opened page of 400 × 400 points. A line is a step and what follows it, separated by ` | `: the id of the control with the focus, the frame of its ring and the events that the step sent. A dash means none. The steps are `key` with the name of a key, `set` with a state slot and its value, and `width` with the new width of the window.

`FocusRecordingTests` plays the steps in Swift and `focus_keys` plays them in Rust. Both compare every line and count them. Swift opens the page from `focus-keys.loom`, Rust from the first line, so record the file again after every change of the page. A difference that is waiting for its repair stands in `KNOWN` of `focus_keys`, and the test asks to take it out as soon as it is gone. To add a case, write its steps without the results, record the file again and change the numbers in both tests:

    bash Scripts/build-rust.sh
    LOOM_RECORD=1 swift test --filter FocusRecordingTests
    cargo test --manifest-path rust/Cargo.toml -p loom-runtime --test focus_keys
