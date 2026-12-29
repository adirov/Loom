# Async and await

How `await`, `try`/`catch`, timeouts, `exclusive`, await groups and cancellation behave in Loom actions, and how a host implements an async library function. Read it when an action has to wait for a dialog, a timer or host work, or when you add an async function to a host library. The syntax summary is the [Await](../Sources/LoomCompiler/Docs/language.md#await) section of the `language` topic; this page is the precise behaviour.

```loom
import time

state status = "Idle"
state loading = false

async func fetch(delayMs) {
    await time.sleep(delayMs)
    return "Loaded"
}

async func confirmDelete() {
    await time.sleep(300)
    return true
}

VStack(spacing: 10) {
    Button("Delete Draft", exclusive: true) {
        let ok = await confirmDelete()
        status = ok ? "Deleted" : "Cancelled"
    }
    Button("Fetch", exclusive: true) {
        loading = true
        try {
            let result = await fetch(500)
            status = result
        } catch err {
            status = "Failed: \(err)"
        }
        loading = false
    }.disabled(loading)
    Button("Time Out", exclusive: true) {
        try {
            let _ = await(timeout: 0.2) time.sleep(2000)
        } catch err {
            status = "Caught: \(err)"
        }
    }
    Text(status)
}
```

`time.sleep` is part of the engine; `confirmDelete` stands for any async function a host library declares, such as a confirmation dialog (`await ui.confirm(…)` in a host with a `ui` library).

## Where `await` may appear

- Inside action bodies only: action modifiers (`.onTap`, `.onChange`, `.onMenu`, `.onLink`, `.onDrag`, `.onMove`, `.onReveal`, `.onLongPress`, `.onSwipe`, `.onHover`, `.onRemove`, `.onFocus`, `.onScrub`, `.onPage`, `.onDrop`, `.onDropHover`, `.onDoubleTap`, `.onZoom`, `.onZoomOut`, `.accessibilityAction`, `.onAccessibilityPress`), `Button("…") { … }`, `on name(params) { … }` handlers, and action functions.
- Anywhere else (view expressions, modifiers, `state` and `meta` initialisers, `source` arguments, view `let`, pure `func f(x) = …`, a timer's delay, key or body) it is a compile error at the `await` token.
- As a statement, on the right of `let`, `var`, `=` and compound assignment, or nested in an expression: `if await ui.confirm(…)`, `list.append(await api.next())`, `(await a()) + (await b())`. Short-circuit operators (`&&`, `||`, `??`, `?:`) evaluate and suspend only on the branch that runs.
- `await` on a function that is not `.async`, or a call to an async-only function without `await`, is a compile error.

## Semantics

- **Timeouts.** `await(timeout: seconds) lib.fn(…)` sets a per-call timeout; `nil` uses the default (60 s). A non-positive or non-finite value fails at once with `"timeout"`. The maximum depends on trust (see [Limits](#limits)).
- **Locals survive awaits.** Every `let` and `var` in scope (including the enclosing view `for` item and index, view `let` bindings and handler parameters) is captured when the action suspends and restored when it resumes.
- **State reads are live.** A `state` slot read after an `await` returns its value when the action resumes, including changes made meanwhile by sources, the host or other actions. Copy it into a `let` before the `await` to keep the old value.
- **Control flow.** `await` works inside `if`/`else`, nested blocks, `withAnimation(duration) { … }` (the duration is re-applied on resume) and action `for item in list` / `for item, i in list` loops. An action loop snapshots its list once and runs iterations one after another, awaiting each before the next.
- **Action functions.** `async func name(params) { … }` (or `func name(params) { statements }`) may contain `await`, state writes and `return expr`. Call it from an action as `await name(args)`, or `name(args)` when the result is unused. Action functions are inlined at compile time, up to depth 32; calling one from a view or pure expression is a compile error.
- **Errors.** `try { … } catch err { … }` (or `catch { … }`) catches a failed await: `call.fail(value)` from the host, `"timeout"`, `"limit"`, `"rate"`, `"denied"` or `"unimplemented"`. Control jumps to the innermost `catch` with `err` bound to the failure value, then continues after the `try`/`catch`. Blocks nest and may contain loops and several awaits. An uncaught failure ends that invocation cleanly: no later statements run and any `exclusive` guard is released.
- **`exclusive`.** `exclusive on name() { … }`, `.onTap(exclusive: true) { … }` and `Button("…", exclusive: true) { … }` ignore (do not queue) a new invocation of the same action on the same element while an earlier one is suspended. The guard is held across every await of that invocation and released when it finishes, fails, times out or is cancelled. Without `exclusive`, invocations overlap, each with its own locals.
- **Await groups.** `await all(a(), b())` starts two to eight library async calls and returns their results in argument order; `await race(a(), b())` returns the first completion, success or failure. Access, pending capacity and rate are checked for every branch before any starts. A failure, a race winner, a timeout or a cancellation cancels the unfinished branches. If a host cancels an await group during dispatch, its remaining host functions are skipped. A group has one timeout: `await(timeout: 2) all(…)`.
- **Explicit cancellation.** `time.cancelAwaits()` cancels every suspended invocation in the runtime. Neither the continuation nor its `catch` runs; invoking the action again starts fresh.

## Implementing an async function

Declare the function with `kind: .async` and implement it with `implementAsync`:

```swift
let lib = LoomLibrary(name: "api", summary: "Example host calls.", functions: [
    LoomFunction("fetch", ["id"], parameterTypes: ["string"], kind: .async, access: .user, summary: "Loads one item.")
])
libraries.declare(lib)
libraries.implementAsync("api.fetch") { args, call in
    let task = store.load(args[0].text) { result in
        switch result {
        case .success(let item): call.reply(item)
        case .failure: call.fail(.string("unavailable"))
        }
    }
    call.onCancel { task.cancel() }
}
```

- Complete exactly once with `call.reply(value)` (default `.null`) or `call.fail(value)`. Both are thread-safe and may be called from any thread, even before the closure returns. A second completion, or one after a timeout or cancellation, is ignored.
- `call.onCancel { … }` runs when the await is cancelled or times out; release work there.
- `call.trust` is the calling document's trust; validate arguments as untrusted data ([security.md](security.md#grants-and-scopes)).
- A library may declare an event-style `.action` overload and an `.async` overload under one name (for example `ui.confirm(event, title, text)` and `ui.confirm(title, text)`). The compiler picks `.async` under `await` and `.action` without it, checking arity and access for each.

Engine functions: `time.sleep(ms)` (async, `public`, resolves to `true`; `ms` is clamped to 0…3,600,000) and `time.cancelAwaits()` (action).

## Runtime behaviour

- Actions without `await`, action loops or `exclusive` run on the plain synchronous interpreter, with no continuation cost. Async actions run on a non-recursive trampoline of at most 100,000 action steps per synchronous turn.
- Completions are queued in the order they arrive and resumed on the main thread in that order. Each resume restores the locals, writes the result or error, continues the action and schedules a flush if state changed.
- Pending calls are cancelled (timers stopped, `onCancel` hooks run, `exclusive` guards released) by `LoomRustSession.cancelPendingAwaits()`, by the runtime's deinit, when `LoomView.update(context:document:)` replaces the document, when `runtime.replacement` is set, and, for user and untrusted runtimes, when the view leaves its window. A host's screen controller should call `cancelPendingAwaits()` when its screen closes.
- A late `reply` or `fail` after cancellation, timeout or deallocation is dropped. Call tokens and timeout timers never retain the runtime or any element.
- Await and action loops compile to continuation actions (binary format 7; groups need format 8). Documents without them keep their previous format and bytes. The decoder validates every function, expression, action and local index, at most 16 arguments and 255 locals.

The compiler interns action blocks in declaration order. On larger screens it uses an index and includes completed continuations in each lookup, so repeated blocks keep their first action index.

## Limits

| Limit | `.untrusted` | `.user` | `.app` |
|---|---|---|---|
| Pending awaits | 8 | 32 | 256 |
| Rate | 10 per second, burst 16 | 30 per second, burst 40 | none |
| Default timeout | 60 s | 60 s | 60 s |
| Maximum timeout | 60 s | 60 s | 3,600 s |

Past the pending cap an await fails with `"limit"`, past the rate with `"rate"`. A function above the document's trust is rejected at compile and load time, and fails with `"denied"` if it is reached at run time (for example an ungranted plugin call). A timeout fails with `"timeout"` and any later reply is ignored. A group counts each branch.

## Tooling

- The editor highlights `async`, `await`, `try`, `catch` and `exclusive`, completes async functions after `await lib.`, and underlines an `await` outside an action.
- The Demo gallery's **Async & Await** page shows a confirmation, a fetch with a spinner and a timeout, and sequential awaits in a loop ([tools/demo.md](tools/demo.md)).
- In fixture tests, a mocked async function answers on the next `advance(ms)` ([testing.md](../Sources/LoomCompiler/Docs/testing.md#mock-files-and-scenarios)).

## Rules and pitfalls

- `await` only in actions. Compute view values from state that an action fills in.
- Re-read nothing you depend on after an `await` without expecting it to have changed; capture it in a `let` first.
- Use `exclusive: true` on buttons that start a dialog or a request, or a double click starts two.
- Wrap awaits on host work in `try`/`catch`; an uncaught failure silently ends the action, so state such as `loading = true` stays set.
- Cancellation runs no `catch`. Reset in-progress state from the code that cancels (or on the next start), not in the `catch`.
- Untrusted documents get 8 pending awaits and 10 per second; a loop of awaits on host calls hits `"rate"` quickly.
