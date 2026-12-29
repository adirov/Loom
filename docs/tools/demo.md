# Loom Demo tools

The Demo pages in [TelegramMessenger/Loom-demo](https://github.com/TelegramMessenger/Loom-demo), a working page for every developer pane (properties, state, events, tree, journal, profile, preview settings, accessibility, store, sources, timers, bytecode, diagnostics, snapshots, record and replay, agent console). Read it to learn a pane by trying it, or to open the gallery from a host. The pages of examples are listed in [editor.md](editor.md#demo-gallery).

```swift
LoomEditorView.openDemo = {
    LoomDemoCatalog.shared.load { demos in
        if let page = demos.engine.first(where: { $0.id == "state" }) {
            LoomEditorWindow.present(LoomGallery.configuration(page, context: context, prelude: prelude, completion: LoomCompletionData()))
        }
    }
}
```

The catalog code lives in `Sources/LoomTools/Gallery/`; a host opens them from its developer screen, normally in Debug builds only. Setting `LoomEditorView.openDemo` also shows a **Demo** button in the editor's top bar. The preview toolbar has **Inspect**, width, theme, a tool picker, and **Reset state**. The picker displays the current pane’s name.

| Pane | Demo page | Try it |
|---|---|---|
| Properties | Properties | Turn on Inspect and click the colored card. Check its frame and style, and look for the corresponding source selection. |
| State | State | Click Increment, then edit `count` in the pane. Toggle the binding from either the pane or the preview. |
| Events | Events | Click Increment or Clear count to watch the emitted event and arguments. |
| Element tree | Element tree | Expand the tree and select a node. Toggle the details to see a conditional child appear. |
| Journal | Journal | Click Increment and follow the ordered runtime state and event records. |
| Profile | Profile | Click **Measure preview** to profile 500 lazy rows in a separate session. |
| Preview settings | Preview settings | Use the toolbar for Day and Night. Choose a locale, switch RTL, and compare 1× and 2×. **Keys** shows localization keys, **Bounds** outlines rendered elements, and **Perf** shows the display-frame interval, latest update time and layer count plus the main-thread instructions for a sampled forced render. |
| Accessibility | Accessibility | Read the native AX hierarchy and click the star to see its label change. |
| Live store | Live store | Click **Write to store**, then set `tools.count` to a JSON number in the pane. The preview updates through `store.watch`. |
| Sources & network | Sources & network | Change the clock interval and watch the source arguments and last slot value. On host data pages the pane also displays the host’s read limits. |
| Timers & async | Timers & async | Schedule a timer and start an await. The pane shows pending work and can cancel it. |
| Bytecode | Bytecode | Read the expression and action instructions and export or open a `.loomb` file. Reopening the pane reuses the rendered disassembly until the editor compiles another document. |
| Diagnostics | Diagnostics | Select the fixed-frame padding warning and click **Apply quick fix** to replace padding with margin. A uniquely matched single-character view or modifier typo also offers a fix. |
| Snapshots | Snapshots | Capture the card, use that capture as the golden, and change its color. Capture again and compare. Goldens can also be loaded from PNG. |
| Record & replay | Record & replay | Record two increments, stop, and replay. **Export test** writes a `.test.loom` next to the matching `.loom` document. Run it with `loomc test`. |
| Agent console | Agent console | Run `loom_docs` with `{}` to list topics, then try `{"topic":"language"}`. **Use source** fills in the current editor source for commands such as `loom_check`. |

The locale control uses the host’s translations where available. RTL sets native layout direction and the example switches its leading and trailing content explicitly. Other Loom documents can adapt their content with a `loomDemoRTL` Boolean state slot. The raster-scale control changes the preview’s layout and raster scale and the pixel dimensions of snapshots.

Capture includes the Loom preview’s rendered layers and its visible AppKit controls, such as text fields. Compare and Save PNG use the captured image. The comparison skips pixel blocks that already match and reports the number of differing pixels and the largest channel difference. GPU-only and hosted surfaces may need a window capture. Recordings capture identified taps, scrolling, supported keys, and edits to identified nonsecure bound fields. They replay the interaction sequence from its recorded state and scroll offsets. The generated test sets absolute starting offsets before replaying relative scroll gestures. Consecutive scrolls in the same direction can be grouped, while a reversal stays separate so each direction reaches the correct offset at a scroll boundary. Timing-dependent workflows may need explicit scenario data and `advance()` in the exported test.

## Catalog refresh

On macOS 10.15 and later, the default Demo browser resolves the Loom-demo commit before downloading. It fetches manifests and referenced files from that commit and stores the revision and SHA-256 file digests with the staged installation. When the same commit is returned on a later refresh, the browser checks both manifests and all referenced files against the stored digests before reusing the catalog. A missing or changed file triggers a fresh download. A failed or cancelled download leaves the previous catalog available.

If the commit lookup is unavailable, the browser uses the regular branch download. This is also the download path on earlier macOS versions and for custom download URLs. Set `LOOM_DEMOS_DIR` to read demos from a local checkout.

## Rules and pitfalls

- Gallery documents compile at app trust with the host's libraries; an example that works there may need grants or a higher trust than a plugin gets ([security.md](../security.md)).
- Snapshot comparison covers Loom layers only; GPU surfaces and hosted media need a window capture.
- Recordings capture only elements with an `.id`, and never secure fields. Timed flows need scenario data and `advance()` in the exported test.
- A page that is not warm stops its sources, timers and awaits; state that depends on a running source restarts when you return.
