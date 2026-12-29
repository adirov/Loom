# Loom developer CLI

On Linux and Windows, `swift build --product loomc` builds the portable CLI, which compiles `.loom` documents (`-o`, `--dump`, `--skip-modules`, `--profile`, `--prelude`, `--library`), checks screens and sidecars (`check [screen|file|dir]` with `--trust`, `--profile`, `--prelude`, `--library`, `--repo`, `--json`), checks skin components (`contract-test`), exports host profiles (`export-profile`), searches embedded docs (`docs`), runs the agent tools that only read (`tools`, `tool` with `loom_docs`, `loom_strings`, `loom_list_screens`, `loom_read_screen`, `loom_check` and `loom_graph`), and scaffolds files (`new screen|component|plugin`). The generated Swift plugin still needs a macOS LoomView host.

`loomc`: compile, check, test, screenshot, inspect, profile and replay Loom documents without a host app, plus fixture tests and mock scenarios. Read it to verify a document from a terminal or CI, or to write tests for a screen. The editor's matching panes are in [editor.md](editor.md).

```sh
swift build -c release --product loomc
export PATH="$(swift build -c release --show-bin-path):$PATH"
loomc new screen demo.send              # demo.send.loom, demo.send.test.loom, demo.send.mock.json
loomc check demo.send.loom              # compile, lint, validate the sidecars
loomc test demo.send.loom               # run the fixture tests
loomc shot demo.send.loom --scenario dark out.png
loomc shot demo.send.loom --all shots/ --rtl  # screenshot every scenario right to left
loomc tree demo.send.loom               # kind, id, frame and text of every element
loomc profile demo.send.loom
```

Build `loomc` with `swift build -c release --product loomc` and put `$(swift build -c release --show-bin-path)` on `PATH` (the [Devkit](../../Devkit/README.md) shows the setup). The commands use Loom and AppKit without a host app, an account or a preview window. `loomc --help` lists the developer commands; `loomc` with no arguments lists the lower-level ones.

On its own, `loomc` runs the engine's profile: no prelude components, only engine libraries, the engine's default theme. A host adds its prelude, libraries and strings with its own profile, either by wrapping `loomc` in its own executable or through `--profile <dir>`. `loomc export-profile <dir>` writes the active profile (prelude, prelude docs, library manifests, `profile.json`) as data so other tools can load it.

| Command | What it runs |
|---|---|
| `loomc new screen demo.send` | Writes a document, test and mock JSON in the current directory, or in the folder of a path (`screens/demo.send`). `component` writes a reusable component with a preview. `plugin` also writes a Swift `LoomViewPlugin` skeleton with an `install` property for the host to call during startup. |
| `loomc check [screen\|file\|dir]` | Compiles sources, reports compiler lint warnings, checks literal localization keys against the host's English strings when its profile has them (including the `_other` catalog key for `l10nPlural`), and validates sidecars. Valid viewless modules count as checked files and contribute zero view nodes. A directory is recursive. With no path and a `--repo`, it checks every screen of that repository. |
| `loomc test <screen\|file\|dir> [--filter text] [--scenario name]` | Runs matching cases in isolated views. A directory is recursive. A file can be the test fixture or its screen. A filter is a case-insensitive substring of the test name. |
| `loomc shot <screen> [--scenario name] [--dark] [--rtl] out.png` | Renders the view at 2× and reports the path, dimensions, scenario and theme. `--rtl` lays out the screenshot right to left. Use `loomc shot <screen> --all <dir> [--rtl]` to render the default and every named scenario. A scenario that sets a theme is rendered once; the others are rendered in light and dark. Files are named `<screen>-<scenario>[-dark][-rtl].png`; only the automatic dark variant gets `-dark`. |
| `loomc tree <screen> [--scenario name]` | Prints every element after the scenario's actions: kind, id, frame in viewport points and text, indented by depth, and `tappable` when a tap reaches it. With `--json`, the same as records. |
| `loomc profile <screen> [--scenario name] [--top N]` | Measures synchronous opening, updating and eight fixed 37 pt scroll steps with a main-thread instruction counter, then prints the functions that took the evaluation time in each phase and any runtime errors with their Loom stack. `--json` exports everything. See [Profiling a document](#profiling-a-document). |
| `loomc run <screen> [--scenario name] --journal out.json` | Opens the view, replays the scenario's actions, and writes a bounded, ordered runtime journal. Runtime errors are journal `error` entries with their Loom stack, and the command prints them. It needs a build with runtime hooks: a Debug build (`swift build --product loomc`) or `-Xswiftc -DLOOM_DIAGNOSTICS`. |
| `loomc find <visible text> --repo <path>` | Matches the host's English strings and localization keys, then shows referring Loom files, Swift hosts and library candidates. The search ranks prefix matches first, then matches with all words in the key, then matches that also need the value. Within each group shorter keys come first, with ties sorted by key. It needs a repository and a host profile whose tooling names the strings file and host sources. |
| `loomc docs [topic]` | Lists topics or prints the requested topic. `loomc docs Toggle` prints one entry, `loomc docs lists sticky` one section, `loomc docs search scroll bottom` the lines that contain every word, in any order. With `--repo`, `loomc docs cli` prints that checkout's copy of this guide. |

Syntax errors in imported modules report the module file and its own line and column. A failure to resolve an import is reported at the import declaration.

Scaffolding a screen and looking up developer CLI documentation (including `docs --json` and `docs cli`) do not load the host localization catalog or build the runtime library registry.

When a generated component name matches a built-in view, `loomc new component` adds `Component` to the declaration and preview call. For example, `loomc new component text` puts `TextComponent` in `text.loom`.

When a line is longer than a documentation page, follow the next part to read the rest. The pager prefers a space between words and keeps each character intact. A single character larger than the page budget gets a page of its own.

`loomc docs grep` limits result text to 4,000 UTF-8 bytes, including any truncation notice. Truncation keeps characters intact.

Lower-level commands:

| Command | What it runs |
|---|---|
| `loomc input.loom [-o output.loomb] [--dump]` | Compiles one document at app trust to its binary form and checks that it decodes with the bundled limits; `--dump` prints the decoded document. `--host-prelude` adds the active profile's prelude and libraries, and `--profile <dir>`, `--prelude <file.loom>` and `--library <manifest.json>` (repeatable) supply them explicitly. With `--skip-modules`, a module file (no views) reports `module` instead of failing. |
| `loomc export-profile <dir>` | Writes the active host profile as data, including its component catalog and reference prelude when available. |
| `loomc contract-test [component]` | Exercises one or all skin component contracts. On Windows and Linux, see [Portable contract tests](#portable-contract-tests) for the input options. |
| `loomc tools` / `loomc tool <name> ['<json>']` | Lists the `loom_*` agent tools as JSON schemas, or runs one and prints its JSON result ([agents.md](../../Sources/LoomCompiler/Docs/agents.md)). `--repo <path>`, `--overrides <dir>` and `--out <dir>` set the repository, the overrides folder and where renders go. On Linux and Windows only `loom_docs`, `loom_strings`, `loom_list_screens`, `loom_read_screen`, `loom_check` and `loom_graph` run, and `--out` is macOS only. |
| `loomc lsp` | A language server for `.loom` files in VS Code, Zed, Neovim and other editors ([lsp.md](lsp.md)). |
| `loomc fuzz [--seconds N] [--seed S] [--targets …] [--out dir]` | Fuzzes the decoder, compiler, VM, runtime and payload parsers in child processes and saves the input of every crash or hang. `loomc fuzz-run <target> <seed> <iteration> 1` replays one case. |

Pass `-o` once with a nonempty output path. Use a relative path such as `./-screen.loomb` for a filename that begins with a dash.

Each `loomc tool` invocation discovers bundled screen IDs and paths once, on its first screen lookup. It reads source, bytecode, and override files when needed.

When several screens match a localization query, `find` scans each shared package source directory once. Each screen lists references from its own package first, followed by references from the configured host source directories.

A screen argument can be a filename, or with `--repo <path>` the id of a screen in that repository (`packages/<package>/Sources/<target>/Loom/<id>.loom`, such as `settings.main`). Each developer command accepts `--json` and exits nonzero on failure. JSON output is one object with an `ok` field. A compiler warning is reported without failing the command. `check`, `test`, `shot`, `tree`, `profile` and `run` also take:

| Flag | Meaning |
|---|---|
| `--trust untrusted\|user\|app` | The trust the document compiles and runs at; default `app`. Use the trust your host will give the document (plugins `user`, widgets `untrusted`). |
| `--profile <dir>` | A host profile written by `loomc export-profile`: its prelude, libraries and strings. |
| `--library <manifest.json>` | Extra library declarations, for offline mocks of host functions (`{"name", "summary", "functions": [{"name", "parameters", "optional", "kind", "access", "summary"}]}`; the [Devkit widget template](../../Devkit/Templates/widget) has one). |

Repeat `--library <manifest.json>` to load separate libraries into the same developer command. The active profile takes precedence, followed by the first manifest for each library name.

## Tests, mock files and screenshots

The Rust screenshot command can use desktop fonts without opening a window. From the repository root, run

```sh
cargo run --manifest-path Devkit/gpui/Cargo.toml --features desktop-tools --bin loom-tools -- shot screen.loom out.png
```

This build uses the same scenario and output arguments as the standalone Rust command. It draws boxes, text and static images up to 512×512 pixels supplied by the proof picture catalog (`LOOM_PROOF_PICTURE_CATALOG`). The command reports an error for unsupported drawing operations. See the [proof picture catalog format](../../rust/runtime-proof/PIXELS.md).

In this build `drive <file>`, `<file> --drive`, `tree`, `query`, `validate`, `inspect`, `run`, `budget` and `test` measure text with the same fonts, and so do `text.measure`, `text.size`, `text.drawingSize`, `text.lines`, `text.clusters`, `text.frames`, `text.containerSize`, `text.font` and `text.ink` in a page. In these commands a page's `symbolAvailable` is true for the symbols this build can draw.

Commands that open a page show it in the project's exported theme. The folder is the `tooling.themeDirectory` of the profile, or `tools/loom/theme` for a profile named Telegram, inside `--repo` (a Telegram profile also finds the checkout around the current folder). They take the colors of the theme named Day or Light, or Night or Dark in a scenario with `theme("dark")`. The desktop-tools build also lays out and measures text in the theme's text styles; the plain build only reports their fonts. A color the theme doesn't name keeps its standard value. `<file> --drive` doesn't read the project's theme, only the one given with `--theme`. The agent tools `loom_tree`, `loom_query`, `loom_why` and `loom_diff` take the first theme of the overrides folder or of the project, `loom_task` the first light and the first dark one, and `loom_budget` the standard theme.

Set `LOOM_SHOT_TREE=1` to write the captured element tree to `<output>.json` and its layout findings to `<output>.layout`. This also works with `--all`, with two reports beside each PNG.

A desktop-tools build of `loom-tools` can put several variants on one labeled PNG sheet. Pass a screen path, or a component like `@Badge` from the catalog in `--profile`, followed by a variant array or JSON file and a PNG destination.

```bash
loom-tools previews screen.loom '[{"label":"Comparison","theme":"both"}]' sheet.png --json
```

Variant fields include `label`, `scenario`, `theme`, `width`, `height`, `scale`, and `edits`. Each variant starts from the original source. The JSON report gives the sheet path and size and compares every tile with the first. The desktop CLI uses the base profile for `builtin`. It has no named skins supplied by an embedded host, so `all` yields the base profile.

A screenshot batch requires unique PNG names on the destination volume. If a scenario named `checkout-dark` would share a filename with the automatic dark shot for `checkout`, rename one of the scenarios. The command reports the conflict before writing screenshots.

`loomc test` runs `<screen>.test.loom`; `loomc shot`, `loomc tree` and `loomc run` use the scenarios of `<screen>.mock.json`. The test commands (`tap`, `menu`, `key`, `scroll`, `swipe`, `move`, `advance`, …), what a test body may contain, the mock file format and what headless screenshots draw are in the `testing` topic: `loomc docs testing` ([testing.md](../../Sources/LoomCompiler/Docs/testing.md)). The [Devkit widget template](../../Devkit/Templates/widget) has a complete document with a test and a scenario file, and the [recipes](../../Sources/LoomCompiler/Docs/recipes) folder has three complete screens with tests and mock files.

`loomc test` and `loomc check` use a companion `<screen>.libraries.json` only for that screen and its fixtures. Declarations from the active profile and `--library` take precedence over a companion declaration of the same library.

`loomc check --fix` writes the repairs that a check is certain about: a value that is the same for every row moves in front of the loop, keyframes that end away from the view get the missing modifier, and a clock that nothing reads goes. Every other byte of the file stays. The result is compiled and checked again, with its test and mock files, and nothing is written when it has an error or no fewer findings. A file that already has an error is left alone, and so is a link that leads out of the checked folder. `--fix --dry-run` prints the difference and writes nothing. The report says how many findings `--fix` can repair and how many need a person. In JSON, such a finding has `"repairable": true`, and `repaired` and `diff` tell what was written.

`loomc check` reports unknown test commands at the fixture line and requires `scenario(…)` or its alias `fixture(…)` to come first in a test. Use `loomc test` to execute the commands and evaluate expectations.

## Portable contract tests

On Windows and Linux, run a host's exported profile or supply the files directly. These commands use the portable Loom view without opening a window.

```sh
loomc contract-test --profile ./host --json
loomc contract-test Button --profile ./host --prelude ./candidate.loom --json
loomc contract-test --contracts ./contracts.json --prelude ./candidate.loom --reference ./builtin.loom
```

Use a complete prelude with all the components needed by the samples. Each explicit file overrides the corresponding profile entry. The catalog can be a JSON dictionary of component contracts or a version 1 registry with a `contracts` dictionary. Select by dictionary key even when the registry's `component` field points to a different implementation.

The report counts checked components and fired events. It lists failures by component, including missing IDs, accessibility roles, event mismatches and unexpected dimensions. A reference prelude lets the runner mark matching event failures as conditional. Other failures still exit with status 1. With `--json`, stdout includes `ok` even for input errors.

## Profiling a document

`loomc profile` runs the scenario three times: once with diagnostics (element evaluation counts, dirty and render causes), once with the main-thread instruction counter (the timing lines), and once with the function profiler. The function profiler prints one table per phase:

```text
update: 12 evaluations, 1176 function calls, 2.353 ms evaluating
      self ms   total ms    calls  evals  name
      0.780      0.780      576      0  height  terrain.loom:1:6
      0.747      2.181       12      0  map lambda in row  terrain.loom:3:23
      0.655      0.655      576      0  glyph  terrain.loom:2:6
      0.153      2.334       12      0  row  terrain.loom:3:6
      0.018      2.353       12     12  text.text in Field  farm.loom:8:13
```

- **self ms** is time spent in the function's own instructions; **total ms** includes the functions it called (recursive calls are counted once). Sort by self time to find the hot function, by total time to find the expensive call tree.
- **calls** counts calls of a `func`, or runs of a lambda (`map`, `filter`, `reduce`, … count one run per collection, not per item). **evals** counts top-level evaluations: a view property (`text.text in Field` is the `text` of a `Text` inside the component `Field`) re-evaluated because its state changed. A row with many evals in the `update` phase is a property that depends on more state than it needs.
- The location is `file:line:column` of the declaration, through imported modules (paths relative to the screen) and the prelude.
- Small functions the compiler inlines into their caller do not appear on their own; their time is part of the caller.
- The profiler runs every expression in the bytecode interpreter, so function boundaries stay visible; the optimized tiers (expression trees, kernels, fused code) are off while it records. Absolute times are higher than in a normal run: compare shares and counts, and use the instruction-counter lines for the real cost.
- `--top N` sets how many rows each table prints (default 15). `--json` prints the whole report, with every row, as JSON (`functions[].rows[]` with `name`, `kind`, `site`, `calls`, `evaluations`, `selfMs`, `totalMs`).

In code, attach a `LoomProfiler` to a runtime: `LoomRustSession(document:…, profiler:)`, `LoomUIContext.profiler` for a `LoomView`, or set `runtime.profiler` at any time. `profiler.report(document, label:)` returns the table, `reset()` starts a new interval and `runtime.profiler = nil` detaches it. A detached profiler costs one branch per evaluation and per function call and allocates nothing.

## Runtime errors and Loom stacks

Expressions don't throw: when one runs past the instruction limit, the value stack limit or the call depth limit (32 nested calls), it evaluates to `null`. With a profiler attached (`loomc profile`, `loomc run`, the editor's **Record live**), the runtime records each such error with the Loom stack at the moment it happened, innermost first:

```text
call depth limit
    at deep (farm.loom:4:6) with 8
    at deep (farm.loom:4:6) with 9
    … 31 more calls of deep
    at text.text (farm.loom:14:5)
```

Each frame is a function or lambda with its declaration site and its first four arguments, then the view property that started the evaluation and the component calls that produced that view (`at Field (farm.loom:13:5)`), outermost last. Argument values that match a secure field are redacted. Frame, action and state limits (`frame instruction limit`, `action instruction limit`) are reported with the expression that hit them. `LoomProfiler.faults` keeps the last 64; `onFault` is called for each.

Compile errors in `loomc check` and `loomc <file.loom>` print the line with a caret under the column. A long line, such as a long one-line expression, is cut to a window around the column:

```text
long.loom:2:769 unknown function bogus
    2 | … y) % 7 + (x * 38 + y) % 7 + (x * 39 + y) % 7 + bogus(x) + (y * 0) % 3 + (y * 1) % 3 + (y * 2) %…
      |                                                  ^
```

`CompileError.excerpt(in:)` builds the same excerpt for other tools.

## Profile and journal in the editor

Choose a scenario from the preview toolbar. **Live state** restores the editor's initial host state. **Profile → Measure preview** produces the same open, update, and scroll report as the CLI, at the current preview size, with the function tables. **Record live** attaches a profiler to the live preview: interact with it (play the game, scroll, type), then press **Stop recording** to see which functions and properties took the time while you used it. Runtime errors during a recording go to the **Journal** with their Loom stack. **Export JSON…** saves the last report. A profile uses the scenario's `update` patch, or changes the first eligible scalar slot if no patch is supplied. A zero scroll distance means there was no visible scrollable range. Diagnostics are collected in a separate pass from instruction counts and elapsed time. Element counts group repeated instances by ID or document node when an ID is absent. The memory delta is process physical footprint. Milliseconds and memory can vary with system load.

The editor **Journal** tab shows calls, replies, state changes, events and errors as they happen. `loomc run --journal` writes the same records as JSON, with a sequence and per-call durations in milliseconds. Source emissions have their own result rows. The journal uses the runtime's secure-slot redactor. The editor keeps the rendered text for overlapping entries in its latest 500-record window and formats new entries on refresh. Runtime hooks compile into Debug builds and builds with `LOOM_DIAGNOSTICS`; a normal Release build omits them.

## Rules and pitfalls

- Default trust is `app`. Check and test plugins with `--trust user` and widgets with `--trust untrusted`, or calls the host will reject pass locally.
- Give every element a test or a shot touches an `.id`; tests address elements only by id.
- Lazy rows that are not realised do not exist for `element(…)`; `scroll(…)` them into range first.
- Without a host profile only engine libraries are declared. Pass `--library <manifest.json>` (or the host's `--profile <dir>`) when a document imports host libraries, or check, test and mocks fail with `unknown library` or `unknown mocked library function`.
- Use `advance(ms)` for anything timed (timers, async replies, `delayMs`); tests never wait on the wall clock.
- Headless shots draw native text fields with their text or placeholder (a search field without its typed text), above Loom's layers as a host does; give an overlay that must cover them `.aboveNatives()`. Host images and media are missing, and glass is drawn in software.
- AppKit may print `Connection Invalid error for service com.apple.hiservices-xpcservice` on stderr during `test`; it is harmless when the exit code is 0.
- `profile` numbers vary with machine load; compare runs of the same build side by side rather than against a fixed number.
