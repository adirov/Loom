# Unsafe code and memory safety

**Rule: no new unsafe code, in any case.** Nothing in this inventory may grow: a change adds no `Unsafe*`, `withUnsafe*`, `unsafeBitCast`, `unsafeDowncast`, `Unmanaged`, memory rebinding, `loadUnaligned`/`copyMemory`, `@exclusivity(unchecked)` or `nonisolated(unsafe)`, whatever the speed gain or bounds checks. Pull requests that do are rejected or reverted.


Where Loom's Swift code still uses raw pointers or other unsafe APIs, why untrusted input cannot drive any of them out of bounds, which check makes that true, and how it is tested. Read it before you add unsafe code, change an admission check, or embed Loom in a host that runs documents, plugins or media it did not ship. What documents may do (trust levels, grants, runtime limits) is in [security.md](security.md).

## Threat model

Untrusted input is anything the host did not build itself:

- `.loom` source from plugins (compiled at `.user` trust), widgets and received files (`.untrusted`), and run-time overrides;
- data that reaches a running document: state the host sets, `source` publications, async replies, tilemaps, sprite sheets and physics commands;
- media and packages: models (glTF, GLB, model payloads), audio, images, plugin archives, plugin metadata and signatures.

The property this page is about is **memory safety**: untrusted input must not cause an out-of-bounds read or write, a use after free or a type confusion in the host process. Resource limits (time, memory, element counts) are in [security.md](security.md#runtime-limits). A Swift runtime trap (a failed precondition, an integer overflow, an invalid numeric conversion) ends the process. That is a crash, not memory corruption: the admission checks on this page reject most malformed input before it reaches a trap, but availability is not part of the guarantee.

Outside the engine's guarantee: the implementations of host library functions; Metal shader code (custom shaders need app trust, [shaders.md](shaders.md)); system frameworks that parse data themselves (Core Text, ImageIO, AVFoundation, the Security framework, Foundation's JSON and property-list parsers); the C atomics in `LoomAtomic`, which operate only on engine-owned words; and the Objective-C in `CLoomMacDisplay`, the display step of the Mac.

## Guarantees

1. **External input is source.** Hosts compile `.loom` text; compiled `.loomb` bytes are loaded only when the host built them. The decoder validates every index, jump, size and depth it reads ([security.md](security.md#decoding)).
2. **Document execution is bounds-checked Swift.** The compiler, the `.loomb` decoder, the interpreter, the kernel tier, actions, values, records, the standard library and the data parsers documents reach (JSON, regex, dates, rich text) use checked storage. See [Document execution](#document-execution) for the field cache and identity comparisons.
3. **No unchecked exclusivity or unchecked builds.** No module uses `@exclusivity(unchecked)`, `-enforce-exclusivity=unchecked`, `unsafeFlags` or `-Ounchecked`.
4. **Raw pointers left in the engine address engine-owned storage.** Every index they use is produced by the engine; every value from a document, a payload or a public API is checked or clamped where it enters (the admission point), not inside the loop.
5. **Untrusted file formats are read by checked Swift or in a sandboxed helper.** Payload decoders use checked byte readers; archives, metadata and signatures are parsed by service modules meant to run in an App Sandbox helper, and the host re-checks their bounded replies.

## Inventory

Lines of Swift in `Sources/` that use an unsafe API or touch a raw base address, counted by `scripts/unsafe-inventory.sh` ([Reproducing the inventory](#reproducing-the-inventory)). A line is one use site; a site with separate Swift 6.2 and 6.4 forms counts twice. The counts are pinned in `docs/unsafe-inventory.json`, and `UnsafeInventoryTests` fails when a module grows, when a new module appears, or when a module shrinks without this table and the JSON being lowered too.

| Module | Lines | What they are |
|---|---:|---|
| `Loom3D` | 6 | Mapped instances, uniforms and bone matrices, RGBA model texture uploads and locked IOSurface panel rasterization |
| `LoomUI` | 3 | The synchronous window capture bridge ([below](#loomui)) |
| `LoomTools` | 1 | FSEvents path array. The queue owns the weak registry context. |
| `LoomBenchSupport` | 2 | Debug and benchmark builds only: the thread instruction and cycle counters ([below](#benchmark-counters)) |

All other Swift modules in `Sources/` have zero matches. The scan covers Swift; the only C in `Sources/` is the atomics in `LoomAtomic` and the display step of the Mac in `CLoomMacDisplay`, and `UnsafeInventoryTests` fails when another module adds C, C++ or Objective-C sources.

`CLoomMacDisplay` puts the commands of a page that `rust/runtime` has already drawn onto Core Animation layers. It reads no document, picture file or other bytes of a stranger: pictures arrive decoded, with sizes the Rust side has checked, and paths, colors and matrices arrive as numbers. It must stay that way. Parsing, layout and rules belong in Rust.

### Benchmark counters

`LoomBenchSupport` ships in hosts that link `LoomTools`, whose Developer profile and demo overlay show instruction counts. Its unsafe lines are in `DarwinCounters.swift`, which compiles only when `DEBUG` or `LOOM_BENCH` is defined (`LOOM_BENCH=1` in the environment when the package is resolved, as the labs and benchmark commands set it). Release builds of a host compile none of it and do not look up the private symbol. There `counters()` returns nil, `processInstructions()` returns 0, `unavailableReason` says why, the profile prints `n/a` with that reason, and the benchmark tools warn on stderr. Wall time, footprint and power still come from checked Mach word arrays decoded at the SDK's field offsets.

- `thread_selfcounts` is private, so it is looked up at run time with `dlsym` and called through `unsafeBitCast` to its C signature. It writes two 64-bit words into a two-element array, sized by the byte count passed with it.

The call receives no document input. `proc_pid_rusage` (instructions, cycles, energy, peak footprint) fills a word array of the size of `rusage_info_v6`, decoded at the SDK's field offsets.

## Document execution

The interpreter keeps its operand stack, frames and locals in `ContiguousArray` storage behind `SafeBuffer` and `VMValues` (`Sources/LoomCore/VMStack.swift`). Every access is range-checked, and an out-of-range stack, local or operand read yields `null` instead of touching memory. Calls are limited to depth 32 (96 for tail calls), and every evaluation has a step budget (100,000 steps; 4,000,000 in app documents) after which it returns `null`. The kernel tier compiles expressions to register code over `ContiguousArray` registers; `Kernel.build` returns nil for any expression it does not support, and that expression runs in the interpreter.

The field cache packs a shape id and index into one Swift atomic word on macOS 15 and later. Older systems look up the field by name. Record and list identity use checked span identity on macOS 10.14.4 and later. On older systems nonempty arrays skip this shortcut. Value comparisons check the enum case and payload, including floating-point bit patterns and exact UTF-8 for strings.

The keyframe parse memo is protected by a lock. Chart extrema and decimation use checked array indices. SHA-256 passes an array of UTF-8 bytes and a fixed-size digest array to CommonCrypto for one call.

`VMSafetyTests` runs about 230,000 random programs per run through the interpreter, the kernel tier and loop actions, with random jumps, slots, locals, operand counts and frame sizes, and checks that each one finishes or is rejected.

## Physics, 2D, game and 3D

The worlds of 2D and 3D are Rust crates (`rust/physics-2d`, `rust/physics`). The 2D crate forbids `unsafe`: indices are checked, the threads share the bodies through atomics, and its storage is plain vectors. Swift reaches both through `rust/bridge`, where every pointer is checked in `src/border.rs` ([README](../rust/bridge/README.md)). `P2World` keeps its copy of the bodies in checked arrays.

`LoomGame` uses checked arrays for the A* heap, cell records, tile colliders and blocked grids. `LoomTiledImport` supplies sized byte arrays to zlib and checks both the compressed byte count consumed and the decompressed length. It reads zstd layers with `LoomZstandard`, which unpacks in `rust/wire-bytes` without `unsafe` and never gives back more than the size the caller expects. The renderers still write directly to mapped Metal buffers for instances, uniforms and bones. Particle instances are copied by Metal from a checked array.

Untrusted values reach these loops only through admission points that check or clamp them, and the structures the loops read are built only by the engine:

- **Ids.** Every public call that takes a body, shape or joint id checks it before touching storage: getters with one unsigned compare against the slot count (storage never shrinks and every slot below the count stays initialised), mutating calls with `isValid` (in range and alive), shapes with `isLiveShape`, joints in range and alive. Ids stored inside a world are written by the world from live objects, and destroying a body unlinks its joints, contacts and tree proxies first.
- **Numbers.** Positions, rotations, velocities, impulses, forces, anchors, axes, shape sizes, densities, joint parameters, query shapes and transforms must be finite and within ±10¹² (`p2Valid`, `p3Valid` in `Admission.swift`). World settings are clamped (`P2WorldDef.validated`, `P3WorldDef.validated`, `P3Limits.validated`; workers 1…64). `step` takes `dt` in [10⁻⁷, 1] and 1…16 substeps. A rejected create returns -1 and sets `lastAdmissionError`; the 2D plugin reports it as a document diagnostic.
- **Geometry.** 2D polygons take at most 256 points and are reduced to at most 8 hull vertices, the fixed per-shape storage the narrow phase uses. 3D hulls are verified in `addPoly` (3…64 vertices, at most 128 faces, every face, plane and edge index in range) before any row is appended. Meshes need `indices.count % 3 == 0` and every index inside the vertex list. Heightfields need exactly `rows × columns` samples (at most 2M), and heights that are not finite or exceed ±10¹² become 0. Shape, contact and geometry-row totals are capped (2²², 2²² and 2²⁴) so `Int32` ids cannot overflow.
- **Collision scratch.** Clipping stops at 128 points, inside the 256-entry scratch; SAT reads at most 64 vertices and 128 faces; traversal stacks push only while two more entries fit in 256.
- **Game data.** Tilemaps are used only with 1…4096 tiles per side, at most 1M cells, 16 layers and 32 tilesets, and only layers whose gid count equals `width × height`; regions are clipped to the map. `LoomGridPathfinder` requires `blocked.count == width × height` and range-checks both ends. Gid streams are decoded with plain `Data` indexing. Atlas rects are computed with overflow checks and checked against the image before cropping.
- **Rendering.** Mesh uploads check every index against the vertex count and index counts against the buffer length (`MeshData.isValidForUpload`, `ModelPreviewPayload.validate`). Panel textures and drawables are limited to 1…16,384 pixels per side and the trust's texture cap before any conversion to `Int`. Each frame checks instance and bone counts against the actual `MTLBuffer` lengths before writing. Particle buffers are made for the live instance count of each frame. Model uploads check that the source contains exactly four bytes per pixel. Panels check width, height, stride and allocation size and keep the surface locked during drawing.
- **No escaping pointers.** Contact-event lists are returned as arrays. `visitTouching` and `visitContactImpulses` re-read the contact count on every iteration, so a callback that destroys bodies cannot make the loop read past the end.

`AdmissionFuzzTests` in `Loom3DPhysicsTests`, `Loom2DTests`, `LoomGameTests` and `Loom3DTests` generate about 1.67 million cases per run: random worlds, limits and geometry with malformed counts; extreme ids and numbers (`Int32.min`, ±0, subnormals, ±10¹²…10³⁸, ±∞, NaN); invalid queries; callbacks that destroy bodies mid-iteration; random tilemaps, Tiled documents, gid streams, sprite sheets, grids and navmeshes; and real documents driven with random state and `p2d.*`/`g3d.*` commands at every trust level.

## LoomUI

`LoomUI` talks to AppKit, Core Animation, Core Text, Core Graphics, vImage, CommonCrypto and Metal. Core Text fills glyph and position arrays sized for the current run. The ink cache and scratch arrays share one lock. Text morphing compares at most 256 UTF-16 units per chunk. Corner masks are read from Core Graphics images. The destination context is copied into owned `Data` for checked pixel updates. The blur keeps both bitmaps alive through the three vImage calls.

Small bitmap snapshots copy the context's known byte count into owned data. The pool retains up to 64 small contexts, keyed by dimensions, colour space and format. Only the scoped text and emoji drawing calls return contexts to the pool. They restore the graphics state and clear the bitmap after copying the snapshot. Raster jobs write independent slots, and host text filters receive a checked array whose size is validated before and after filtering. AppKit tooltip regions retain their string owners.

`LoomModalMorph.capture` is the remaining Swift bridge in the UI. It resolves the synchronous window image function dynamically, uses its C signature, and consumes the retained image once. Both modal capture and the window benchmark use this bridge.

## Parsers and helper processes

| Input | Where it is parsed | What the host gets |
|---|---|---|
| `.loomb` from the host's compiler | `Document(data:)` in the host process, checked Swift | A validated document |
| JSON, regex, dates and rich text in documents | `LoomJSON` (checked Swift: 64 KiB, 8,192 values and depth 24 by default; duplicate keys refused on request), a bounded regex automaton in safe Rust (`rust/regex`), fixed-width date fields | Values within the runtime limits |
| Model, audio and GID payloads; asset replies | `ModelPreviewPayload.decode`, `LoomAudioPayload.decode`, `LoomAssetValuePayload.decode`, `LoomAssetArchivePayload`, all on `LoomWireBytes`: checked `Span` loads on macOS 10.14.4 and later, checked `Data` indexing on 10.13 | Typed payloads whose counts, ranges and lengths are verified (`validate(limits:)`) |
| Plugin archives (ZIP, deflate, CRC), legacy plist packages, JSON and plist metadata, legacy store records, localization tables | `LoomAssetCore`, run by `LoomAssetService` (`LoomAssetServer`) in an XPC helper | Files, or a flat value record |
| CMS signatures | `LoomCMSVerifierServer`, for an XPC helper: checked Swift for the message, the certificate and the RSA or ECDSA signature | Only the signer's signature, algorithm and signed attributes (`LoomCMSSignerRecord`, bounded); the host verifies the signature against its pinned leaf key itself |
| glTF and GLB | `LoomGLTF`: a nesting-depth scan, Foundation JSON, then checked buffer reads; positions must be finite and within ±10⁹ (`ModelPreviewPayload.maxPositionMagnitude`, the bound Loom3D applies when it loads a payload) | A `ModelPreviewPayload` the host validates again |
| Hunspell dictionaries | `LoomSpelling`: checked Swift over `[UInt8]`; at most 16 MiB of rules and 32 MiB of words, 400,000 affix rules and 128 letters for a word (64 for corrections), and a fixed amount of work for one answer | Yes or no for a word, and a list of corrections |
| M4A, AAC (ADTS), CAF, FLAC, MP3, Ogg Vorbis and AIFF sounds | `LoomAudioPayload.decodeFile`, for a host's decode service: checked Swift for the containers, AAC-LC, Apple Lossless, FLAC, MP3 and Vorbis. The file size, length and payload limits of `LoomAudioLimits` apply to what is decoded, not to what the file declares; the silence before a sound counts too, and packets may not overlap | A `LoomAudioPayload` within the limits, with finite samples of at most ±4 |
| Tiled maps in `tilemap(tiled:)` | The compiler: Foundation JSON, at most 8 MiB | Tilemap values, checked as in [Game data](#physics-2d-game-and-3d) |

The ZIP reader checks header and name ranges, disallows gaps and overlaps, and enforces the per-file and aggregate limits before decompression. For ZIP32 entries written to a non-seekable stream (bit 3), the local CRC and sizes must be zero. The 12-byte data descriptor, optionally preceded by the four-byte marker, must fill the exact space from the end of the declared payload to the next local header or central directory and match the directory CRC and sizes. The reader validates all entry boundaries in physical order before decoding any file. A bounded raw deflate decode supplies the Adler checksum for a zlib wrapper (on Linux, where Compression does not exist, zlib does that first decode too). The second decode requires the entire wrapper to be consumed and exactly the declared length to be produced. The reused output array has space for one extra byte so an overrun of the declared length is detectable. The archive CRC must match the returned bytes.

The service refuses to answer unless it runs in an App Sandbox that cannot open the user's home directory (`LoomServiceSandbox.isActive`). Each operation has an input cap and a reply cap, at most two operations parse at a time, and a watchdog exits the helper when an operation overruns its deadline (2 s for values, 10 s for archives). `LoomAssetClient` refuses calls from the main thread, reserves the reply budget before sending, checks the reply's status, shape and size, every file path (at most 200 bytes, components of `A–Z a–z 0–9 - . _` that do not start with `.`, unique ignoring case), the file count (at most 128), per-file caps (128 KiB per source) and the 16 MiB total, and every value limit, and drops the connection after a malformed reply. Compile third-party source in a sandboxed process too (install the compiler through `LoomCompilation.compile`): the compiler is where Tiled JSON is parsed.

`LoomAudioClip(name:payload:)` accepts a payload built in code as well as one from `LoomAudioPayload.decode`: before it keeps the samples it checks 1 or 2 channels, a positive frame count that fits `UInt32` (the range of `AVAudioFrameCount`), a positive sample rate, and exactly `channels × frames` samples (the product checked for overflow), and throws `badFormat` otherwise. Clips loaded by name or from data go through `LoomAudioPayload.pcm`, which checks the header, the payload's limits and every sample value without copying, and the clip keeps the payload `Data` itself. Voices read it with checked `Data` or `Span` loads and clamp every sample to ±4 (non-finite values become 0), so bytes that change under a mapped file still cannot reach an out-of-range value. The one write into an `AVAudioPCMBuffer` (`LoomAudioBufferWriter.store`) checks the channel, the offset and the count against the buffer's capacity before its loop.

## What a host still parses in its own process

A host has inputs of its own that never reach the engine's parsers: its own JSON and property lists, network responses, media files outside Loom documents. They are outside this page's guarantee. A host that runs documents, plugins or media it did not ship should, for each such input:

- read structured data that came from outside with `LoomJSON` (checked Swift, bounded) or in a sandboxed helper, rather than with Foundation's parsers in the app process;
- decode images, models and compressed audio for plugins in a sandboxed helper and accept only the bounded payloads the engine validates again (`ModelPreviewPayload.decode`, `LoomAudioPayload.decode`);
- keep a list of what it still parses in its own process, with the size bound of each.

## Testing

| Test | What it covers |
|---|---|
| `loomc fuzz` | Child-process fuzzing of `decoder`, `compiler`, `vm`, `runtime`, `json`, `regex`, `date`, `modelPayload`, `audioPayload`, `gltf`, `shader`, `spelling`, `zstandard`, `soundFile` and `aseprite`; the input and seed of every crash or hang are saved ([security.md](security.md#fuzzing)) |
| `FuzzTests`; `ModelWireTests`, `GLTFImportTests`, `AudioPayloadTests` | Fixed slices of the decoder, compiler, VM, runtime, JSON, regex and date targets plus saved regressions; mutation fuzzing of the model, glTF and audio decoders |
| `VMSafetyTests` | About 230,000 random programs per run through the interpreter, the kernel tier and loop actions |
| `AdmissionFuzzTests` | About 1.67 million physics, 2D, game and 3D boundary cases per run |
| `LoomAssetTests` | Archive, metadata, CMS record and flat-value round trips; CMS messages with wrong parts, Wycheproof signature vectors and, on macOS, a comparison with the system CMS decoder; mutation fuzzing of the archive reader, the JSON parser and the reply decoders; duplicate paths and keys; main-thread and missing-connection refusal; watchdog termination |

The test suites in this table and the list-stability fuzzer (`ListStabilityFuzzTests`) pass under AddressSanitizer without diagnostics. `loomc fuzz` runs on a Release build; a ten-minute run generates about 3.8 million cases across the ten targets.

```sh
swift test --sanitize=address --scratch-path .build-asan --filter 'FuzzTests|VMSafetyTests|LoomAssetTests|LoomGLTFTests|ModelWireTests|AudioPayloadTests'
loomc fuzz --seconds 600 --seed 12345 --out /tmp/loom-fuzz
```

Fuzzing is evidence, not proof: the boundary is the Swift code of the checks on this page.

## Rules for new code

- Keep document execution free of unsafe APIs: the compiler, the decoder, the interpreter, kernels, the runtime, the standard library and anything that indexes with a document value. Use arrays, `ContiguousArray`, `Span` and checked subscripts.
- Use raw pointers only over storage the engine allocates and indexes, with an admission check at every public entry, a fuzz case that targets that entry, and an AddressSanitizer run.
- Never add `@exclusivity(unchecked)`, `-enforce-exclusivity=unchecked`, `unsafeFlags` or `-Ounchecked`.
- Parse a new untrusted format in a sandboxed helper that returns a bounded, flat record, and validate the record again in the host.
- `Span`, `MutableSpan` and `RawSpan` back-deploy to macOS 10.14.4 (`ContiguousArray.span`, `ArraySlice.span`, `Data.span`); `Array.span` and `InlineArray` need macOS 26. Keep a checked fallback for 10.13.
- A span must never need its type metadata. Below macOS 26 that metadata lives in `libswiftCompatibilitySpan.dylib`, whose x86_64 slice needs 10.14.4, so one reference makes a host that supports 10.13 fail to load there. Inlined, specialised span code needs no metadata; a span captured in a closure context or a heap box does. Check new span code with `nm -u <object> | grep SpanV` on Release builds for `x86_64-apple-macosx10.13` and `arm64-apple-macosx11.0`; it must print nothing.

## Reproducing the inventory

```sh
scripts/unsafe-inventory.sh
swift test --filter UnsafeInventoryTests
```

The script counts every line that matches `Unsafe*Pointer`, `withUnsafe`, `unsafeBitCast`, `unsafeDowncast`, `Unmanaged`, memory rebinding, `unsafeAddress`, `unsafelyUnwrapped`, `.allocate(`, `ManagedBuffer`, `nonisolated(unsafe)`, `@exclusivity(unchecked)`, `loadUnaligned`, `storeBytes`, `copyMemory`, `withContiguous(Mutable)StorageIfAvailable` and `.baseAddress`, then checks that no module uses unchecked exclusivity, `unsafeFlags` or `-Ounchecked`, and prints the line counts of C, C++ and Objective-C sources, which only `LoomAtomic` and `CLoomMacDisplay` may have.
