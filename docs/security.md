# Security model

What a Loom document can and cannot do, the three trust levels, how hosts grant capabilities, and the limits that bound untrusted work. Read it before you load documents you did not ship (plugins, widgets, attachments, overrides) or implement a host library that such documents call.

## The model in one paragraph

External documents enter as UTF-8 `.loom` source and are compiled by the host; compiled `.loomb` bytes are trusted only when the host built them itself (bundled resources, the reply of its own compiler, or its own cache of those replies signed with a key only the host holds, such as `LoomUserPrelude`'s). A document is data plus bytecode for a VM with no I/O: it can change its own state, call host library functions it was granted, and `emit` events the host decides how to handle. A file name, a plugin or override signature, or membership in a plugin package never grants the right to load bytecode.

## Trust levels

`LoomTrust` is `.untrusted`, `.user` or `.app`. Every library function declares a `LoomAccess` (`.public`, `.user`, `.app`), and a document may call only functions whose access is at or below its trust, checked at compile time and again at load.

| Trust | Typical input | What changes |
|---|---|---|
| `.untrusted` | A widget or a file received from someone else | Public library functions only; built-in shaders only, numeric shader arguments clamped to ±64; lowest async, source and work limits |
| `.user` | A plugin, a user override | Adds `user` functions the host grants; still bounded by every runtime limit |
| `.app` | Screens the host compiled and ships | All declared functions, custom Metal `shader` blocks, named SVG files; element, layer and time limits do not apply |

| Input | How a host should load it |
|---|---|
| Bundled screen | Compile at app trust when building; load the shipped `.loomb`. |
| Plugin source | Check the extension and UTF-8, compile at user trust (ideally in a sandboxed compiler process) and create a runtime in the plugin's `LoomDocumentScope`. |
| Received file or attachment | `LoomFile.load(_:fileName:)`: `.loom` only, at most 1 MiB of UTF-8, compiled at untrusted. No save action, module resolver or user components; the file name has no effect on trust or on which screen it could replace. |
| Override | `LoomScreenResolver` at `overrideTrust` (`.user` by default), with the state contract and optional signatures ([overrides.md](overrides.md)). |
| User prelude | The override folder's `components.loom`, appended to the prelude. `LoomUserPrelude` recompiles the host's served screens with it off the calling thread, at the override's trust and libraries, with the same library and contract checks; locked and sensitive screens are skipped. Its disk cache is signed with the override signer and keyed by source, prelude, trust and ABI, and an entry that doesn't verify is never decoded ([overrides.md](overrides.md#user-prelude)). |

## Grants and scopes

- A plugin runtime binds only the exact host function names in its grant set (`LoomDocumentScope.libraries(from:grants:)`), plus the scoped `events` and `journal` libraries. Calling an ungranted async function fails with `"denied"`.
- The host creates one `LoomDocumentScope` per plugin instance and attaches every runtime of that instance to it (`attach(_:)`, `detach(_:)`). Documents cannot construct a scope or address another plugin. A scope holds its runtimes weakly.
- To revoke a grant from a running part, cancel its outstanding work and replace its runtime with one built from the new grant set.
- Granted implementations are part of the security boundary: treat every argument as untrusted data, enforce operation-specific checks, release resources on cancellation (`call.onCancel`), never open untrusted URLs as commands and never hand out native handles.

## What a document cannot reach

- Values are data. Closures are compile-time expression frames with no run-time value. No language construct reaches Swift reflection, Objective-C dispatch, dynamic loading, native code, files, processes, the network or the pasteboard.
- Images come from the theme registry, SF Symbols, plain bundle names (no `/`, `\`, `..`, `~` or leading `.`, at most 128 bytes) or host image sources.
- Inline SVG is compiled with trust-specific vector limits; named SVG files need app trust.
- Custom Metal (`shader` blocks) needs app trust at compile time and at render time ([shaders.md](shaders.md)).

## Decoding

`Document(data:)` validates the magic and version, every index (strings, state, expressions, actions, nodes, shapes), jump targets, that the node graph is a tree, depth, and every collection and string size against `DecodeLimits`. The decoder accepts format versions 1 to `Document.formatVersion` (9); the encoder writes the oldest version that can hold the features a document uses, so documents that do not use newer features keep the same bytes ([format versions](architecture.md#format-versions)). These checks bound malformed input; they are not a bytecode verifier, which is why external input must be source.

## Runtime limits

`LoomRuntimeLimits` (LoomCore) bounds what a document can make the process do. A runtime below app trust that crosses a limit records it in `LoomRustSession.exceeded`; a host should then stop showing that document (and, for an override, fall back to the bundled screen). Hosts commonly add a frame-time policy of their own, such as dropping a document after 3 frames in a row over 250 ms (`LoomRuntimeLimits.longFrameMilliseconds`, `longFramesInARow`).

| What | Limit |
|---|---|
| Expression work | 100,000 VM steps per evaluation (4,000,000 in app documents); collection builtins, string and list `+`, comparisons and literals charge their size |
| Action work | 100,000 action steps per synchronous turn at every trust; below app trust also 1,000,000 work units per action turn and 4,000,000 per frame outside actions |
| Strings | 1 MiB per string; `+`, interpolation, `join`, `l10n`, `plural` and conversions stop there |
| Values | 1,048,576 nodes counted through shared subvalues, depth 32, so `x = [x, x]` cannot grow exponentially |
| State | 16 MiB of logical values below app trust, including repeated references, keys and strings |
| Sources | 32 live `source` subscriptions below app trust |
| Elements | 100,000 live elements; eager `for` rows past it are not built, lazy rows are not realised |
| Layout | One pass measures at most 64 times per view, or 16,384 times if that is more, at every trust level; past that a measured view keeps its last size, so the layout is approximate until a later pass stays below the limit |
| Time | 2 s of continuous evaluation in one burst; after that every expression is `nil` |
| Native views | 256 text fields and native controls per view |
| Bitmaps | 8,192 px per side and 16,777,216 px in total for text, symbols and flattened rows |
| Geometry | Lengths clamped to ±10⁷ pt, NaN ignored, infinity only where it means fill; font sizes up to 1,000 pt |
| Action locals | 255 per action |
| Source files | 1 MiB of UTF-8 |
| Compiled views | 200,000 per document at every trust, checked as each component, slot and `inline for` row expands; past it the document does not compile |
| Compile work | 10,000,000 steps per document at every trust, counted for the items that the compiler reads, copies or searches: views and their parts, expressions, types, closures, steps and results of constant calculations, and the source, elements and points of an `Svg`; past it the document does not compile |

Element, layer and time limits apply below app trust. Bundled screens are bounded by the VM, value and layout limits only. A budget error stops the current turn (`LoomRustSession.lastActionError`); changes made before it stay applied.

Async calls and timers have their own limits per trust level ([async.md](async.md#limits)): pending calls, a rate bucket, and a maximum timeout. A group charges each branch. Timeout, cancellation and runtime retirement fire the host's cancellation hooks, and a reply after cancellation cannot resume the action.

Data parsers are bounded too:
- JSON in and out: 64 KiB, nesting 24, 8,192 values. Input is read by Loom's own checked parser, not Foundation.
- Regular expressions: patterns up to 128 bytes and inputs up to 4,096 bytes, run on a bounded state machine without backtracking.
- Dates: fixed-width ISO timestamps with a bounded time zone identifier.
- A document scope queues at most 32 messages, attaches up to 16 runtimes, accepts payloads up to 16 KiB with topics up to 128 bytes, keeps 128 journal entries and rate-limits sends.
- Plugin archives, package metadata, stored values, localization tables and CMS signatures are parsed by `LoomAssetServer` and `LoomCMSVerifierServer`, which answer only inside an App Sandbox helper process (`LoomServiceSandbox`) and run each operation under input and reply caps and a watchdog. `LoomCMSSignature` checks a CMS signature without a system framework and is also in the Linux and Windows package. It accepts one signer, a 32-byte content, SHA-256, and RSA (1,024 to 8,192 bits) or ECDSA (P-256, P-384, P-521) keys. It doesn't check a certificate chain, an expiry date or a revocation: the caller pins the certificate. The asset parsers and their limits are in `LoomAssetCore`, which has no XPC and also builds on Linux; it does not check for a sandbox, so only a sandboxed helper may link it. `LoomAssetClient` checks every reply again in the app. Model and audio files are imported by the host in a sandboxed process; the app accepts only the payloads, which `ModelPreviewPayload.decode` and `LoomAudioPayload.decode` validate again ([3d-models.md](3d-models.md), [audio.md](audio.md)). The glTF importer rejects positions that are not finite or beyond ±10⁹, and `LoomAudioClip(name:payload:)` checks a payload's channel, frame and sample counts again before it copies samples.

## Threats and controls

| Threat | Control |
|---|---|
| Malformed or forged bytecode | External input is source only; the decoder's bounds apply to compiler output and bundled files |
| Privilege escalation through file names or imports | Trust is chosen by the host, not by the file; library access is declared per function and granted per scope |
| Native code through a shader | Custom Metal needs app trust to compile and to render |
| Reaching processes, files or runtime objects through a value | Native objects are outside the value model; capabilities are resolved by the host |
| Unbounded parser, interpreter or async work | Bounded inputs, expression and action budgets, scoped quotas and timeouts |
| Cross-instance events or stale async replies | Per-instance scopes, weak destinations, single-completion call tokens |
| A plugin surface imitating host or system UI | Host responsibility: open plugin windows only from a fresh user gesture, one at a time, with host-drawn provenance outside the plugin view, and expose no system alert API to plugins |

These controls are Swift code in the compiler, decoder, runtime, renderer and host implementations, and their correctness is the boundary. Fuzzing is regression evidence for that code, not proof that it has no exploitable defects.

## Fuzzing

```sh
loomc fuzz --seconds 600 --seed 42 --targets compiler,runtime,json,regex,date --out /tmp/loom-fuzz
loomc fuzz-run runtime 42 1234 1
```

The Rust fuzzer in `rust/tools/src/fuzz` supports `decoder`, `compiler`, `vm`, `runtime`, `json`, `regex`, `date`, `modelPayload`, `audioPayload`, `gltf`, `shader`, `spelling`, `zstandard`, `soundFile` and `aseprite`. Each runs in a child process. The driver stops a child after 10 seconds without progress and saves inputs for crashes and hangs under `--out`. Run `cargo test -p loom-tools --lib fuzz::` in `rust` for regression cases. Run `python3 rust/tools/proof/fuzz.py <path-to-loomc>` from the package root to check generated inputs and VM descriptions against the recorded Swift batch digests. `ModelWireTests`, `AudioPayloadTests` and `GLTFImportTests` also test mutations of payloads and glTF files.

## Rules and pitfalls

- Never decode `.loomb` bytes you did not produce. Compile external `.loom` source at the trust you intend; a signature or a file name does not change that.
- Pick trust from where the input came from, not from what it claims to be. A file named like a bundled screen is still untrusted.
- Below app trust, limits fail closed and quietly: a string stops at 1 MiB, rows past 100,000 elements are not built, expressions become `nil` after 2 s. Check `LoomRustSession.exceeded` and `lastActionError` when a document behaves oddly.
- A host library is only as safe as its implementation. Validate arguments, bound your own work and honour cancellation.

Independent shader texture inputs require app trust at compilation and at rendering. Each record selects exactly one host registry image, generated noise field, element ID in the same view or glyph atlas (at most 256 distinct glyphs drawn with the theme's fonts). The renderer checks dimensions and pixel budgets before allocating. A protected ancestor or descendant suppresses capture of the source. Input names do not resolve filesystem paths. The memory and GPU limits are described in [Shaders](shaders.md#independent-samples).
