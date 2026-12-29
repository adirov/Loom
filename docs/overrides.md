# Screens, overrides and signing

How a host ships compiled screens, how a `.loom` override replaces one at run time, how a user prelude recompiles the rest, and how overrides are signed. Read it when you embed Loom screens in a host, edit a screen live, or decide which files a running app may load. The types are in LoomUI: `LoomScreenResolver`, `LoomOverrideWatcher`, `LoomOverrideCompileCache`, `LoomUserPrelude` and `LoomOverrideSigner`. All of them work on Linux and Windows too, except the watcher: a host there calls `componentsChanged()` or `refresh(ids:)` itself.

## Bundled screens

A host compiles its screens from `.loom` source when it builds and ships the resulting `.loomb` documents as resources, so nothing compiles at run time. The `.loom` source is read only to write the override template (`<id>.default.loom`).

## The contract

The `state` slots a screen declares are its contract with the host:
- the host writes them (`LoomRustSession.set(_:_:)`, or its screen controller's setter);
- the screen's `emit(...)` events come back to the host (`LoomView.onEmit`, or `LoomRuntimeDelegate.loomRuntime(_:emitted:args:)`).

An override must declare every state slot of the bundled screen (`LoomScreenResolver.contractViolation(_:against:)`); otherwise it is rejected with `missing state: …` and the bundled screen is shown. It may add slots of its own.

## Overrides

An override is `<overrides>/<id>.loom` in a folder the host chooses, normally only in Debug builds. Ids match `LoomScreenResolver.isValidScreenId(_:)`. A `components.loom` file in the same folder is appended to the prelude of every screen, so shared components can be changed in one place.

```swift
var resolver = LoomScreenResolver(directory: overridesFolder, prelude: prelude, signer: signer, requireSignatures: !isDebug)
resolver.libraries = hostLibraries
resolver.overrideTrust = .user
let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundledDocument)
```

`resolve(id:bundled:)` returns the document to show and its `LoomScreenOrigin`: `.bundled`, `.override(url)`, `.rejectedOverride(url, reason)`, or, with a [user prelude](#user-prelude), `.userPrelude(url)` and `.userPreludeFallback(url, reason)`. `isUserChange` is true for `.override` and `.userPrelude`: such a document runs with `overrideLibraries` and the override's trust. An override is rejected, and the bundled document returned, when:
- the file is not `.loom` source (`only .loom source files are accepted`; a `<id>.loomb` in the folder is always rejected);
- `requireSignatures` is on and the signature is missing, wrong or cannot be checked;
- it does not compile, or calls a library function above `overrideTrust` (default `.user`);
- it breaks the state contract.

`writeOverride(id:source:)`, `removeOverride(id:)`, `writeComponents(_:)` and `removeComponents()` write and remove files (and their signatures). `writeOverride(id:binary:)` always throws. `exportDefault(id:source:)` writes `<id>.default.loom` only when its content differs from what is there.

## User prelude

`components.loom` follows the host prelude, so a later definition wins: `let pageInset = 24` changes a prelude constant for everything that compiles with it, and a component of the same name replaces the prelude's. Overrides always compile with it. A host that sets `resolver.userPrelude` (the watcher's `userPrelude`) and installs it shows every other screen compiled from its served source with it too:

```swift
let prelude = LoomOverrideWatcher.shared(overridesFolder).userPrelude
resolver.userPrelude = prelude
prelude.install(resolver: resolver, abi: hostABI, cacheDirectory: cachesFolder, servedKey: { id in servedRevision(id) }) { completion in
    completion(servedScreens().map { screen in
        LoomUserPrelude.Screen(id: screen.id, servedKey: servedRevision(screen.id), sourceID: screen.path, modules: LoomModules.fileResolver(root: screen.folder)) {
            try? Data(contentsOf: screen.sourceURL)
        }
    })
}
```

- **Eligible screens.** Every screen the host lists, except locked ones (`LoomScreenResolver.lockedScreen`), ones the bundled document marks `meta sensitive` (they may compile, but `resolve` refuses them), and ones with an override: an override, valid or rejected, still wins.
- **Same pipeline as an override.** Each source compiles with `effectivePrelude`, `overrideLibraries` and `documentTrust` through `LoomCompilation.encoded`, which returns the compiled bytes (an out-of-process compiler installs `compileEncoded`, so the host never decodes them during a warm-up). The warm-up reads only the header (`Document.summary(of:)`, which interns no record shapes) and refuses sensitive functions with `violation(functionNames:trust:)`; `resolve` runs the full `libraries.violation` and `contractViolation(_:against:)` against the served document before it uses the copy. A failure is remembered with its reason, and `resolve` returns the served document with `.userPreludeFallback(url, reason)`; `status(id:)` reports the same for tools (`loom_list_screens`).
- **Nothing compiles in `resolve`.** `install` and `refresh(ids:)` warm screens on a background queue, `maxConcurrent` (2) at a time, screens with a watcher subscription first. `resolve` only looks the screen up and decodes its compiled copy (at most 4 stay decoded, within 1 MB at 16 × their encoded size); until it is warm it returns the served document with a waiting reason, and when the copy is ready the watcher notifies the screen's subscribers, so open screens reload in place and keep their state. A `components.loom` change clears the results before the watcher notifies anyone and warms again; deleting it returns every screen to `.bundled` and drops the index and the decoded documents. When `servedKey(id)` no longer matches the key a screen was warmed for, `resolve` shows the served document and warms that screen again. Hosts call `refresh()` after anything that changes served screens (an account becoming ready, a new update revision).
- **Cache.** With a `cacheDirectory`, every result (failures too) is written as `<key>.loomc` with a signature sidecar, signed by the resolver's `signer`, or, when it has no key, by a random key that lives only as long as the `LoomUserPrelude`; only the index stays in memory. The key covers the source bytes, the effective prelude, the trust and the host's ABI, and the entry records the SHA-256 of every module the compile read, checked before reuse. An entry whose signature doesn't verify is compiled again and never decoded, and one that no longer decodes is deleted and compiled again. A restart reuses the entries; a full warm-up deletes the ones nothing refers to.
- **Zero cost without it.** Without a valid `components.loom` the warm-up stops before asking the host for screens: no source reads, no compiles, nothing cached, and `resolve` returns what it would without a user prelude.

## History

Every override id, and `components`, keeps its versions in `<overrides>/<id>.loom.history` (`LoomOverrideHistory`, `LoomOverrideHistoryStore`), signed like an override, so a strict host rejects a history another program wrote or changed.
- Version 0 is the bundled screen and is never stored. Every installed change (`loom_write_screen`, `loom_edit_screen`, `loom_write_components`) adds a version with the request, the date, a short summary, the full source, and the base and diff it was made against. The last 50 are kept.
- `loom_undo`, `loom_redo` and `loom_goto` move a cursor and install that version through `writeOverride` (with its record) or `writeComponents`. Version 0 removes the override and keeps the history, so redo still works. A new change after an undo drops the versions ahead of it.
- A version made for an older base is merged onto the current base (`LoomTextMerge`) and checked with `validate(id:source:bundled:)` before it is installed. A re-applied override keeps its version number.
- An override that existed before its history becomes version 1 the first time the history is read or a change is made.

## Live reload

- `LoomOverrideWatcher.shared(folder)` is one watcher per folder for the whole process; there is no per-view watcher or polling. Every screen host subscribes to its id (`subscribe(id:_:)`) when it is created, so screens reload whether or not they are on screen.
- The watcher ignores `*.default.loom`, coalesces bursts of file events (`coalescing`, 0.15 s) and compares file contents, so only screens whose override changed are notified. A `components.loom` change notifies every screen. `notify(_:)` notifies the subscribers of some ids without a file change; the user prelude uses it when a screen's compiled copy is ready.
- Overrides compile off the main thread into `LoomOverrideCompileCache`, keyed by the file's path and bytes, the prelude, the trust and the declared libraries. Each opening checks the imports again for each importer. The cache keeps up to 128 screens and 16 MiB of source data, with at most 4 MiB of imports per screen. It skips transient failures and removes the oldest entries first. `start(warm:)` compiles overrides in the background at launch.
- A screen applies a new document on the main thread and keeps its state. An edit that fails to compile or is rejected keeps the document on screen; deleting the override brings back the bundled screen.
- Release builds should create no override folder and no watcher.
- `LoomReloadState` (`LoomUI/Portable`) holds what a new document takes over: the slots that are not secret, the first visible row of the first list and the offsets of the other scroll views with an `id`. `LoomView.reload` uses it, and so does `--watch` of [LoomDesktop](../Devkit/desktop/README.md#live-reload), which follows the files of a screen on Linux and Windows.

## Signing

- **Sidecars.** Every override written through `LoomScreenResolver` with a `signer` gets a `<file>.sig` sidecar: the hex HMAC-SHA256, with the tag `loom-override-v1`, of the file name (id and extension) and the file's exact bytes. This covers `<id>.loom` and `components.loom`. A writer without a key removes any stale sidecar.
- **Key.** `LoomOverrideSigner(key:)` takes a closure that returns the install's key (at least 32 bytes, `LoomOverrideSigner.keyLength`), for example from the Keychain. It is called only when an override is read or written, and the key is then kept in memory.
- **Strict mode.** With `requireSignatures = true`, an unsigned file, a changed file, a signature copied from another screen or a missing key is rejected, and the bundled screen is shown, so no other process can swap the UI. Hosts should require signatures outside Debug.
- **Debug default.** With `requireSignatures = false`, unsigned files load, so hand edits and `loomc tool loom_write_screen` keep working. `signature(of:)` returns `.signed`, `.unsigned`, `.mismatch` or `.noKey`, so an editor can label an unsigned override.
- A signature never makes a `.loomb` loadable.

## Rules and pitfalls

- Keep every state slot of the bundled screen when you edit an override, or it will not load. Renaming a slot is removing one.
- Overrides run at `overrideTrust` (`.user` by default), not at the bundled screen's app trust: app-only library calls and custom `shader` blocks are rejected unless the host raises the trust for its own developer folder ([security.md](security.md)).
- Only `.loom` source is accepted from the override folder; compiled `.loomb` files are never read from there.
- Below app trust a runtime that exceeds a limit sets `LoomRustSession.exceeded`. A host should then drop the override and show the bundled screen until the file changes ([security.md](security.md#runtime-limits)).
