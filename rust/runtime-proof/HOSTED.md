# Still images of hosted children

A host can supply a static child page to both renderers through the existing picture catalog. The host chooses the child document, its mock at the requested point size, the parent binding and the appearance. The mock should describe a complete child state at open. The slot name is the value the parent gives to Media.

Run from the Loom checkout with the same profile, strings, animations, picture catalog and locale host as the parent replay.

    python3 -B rust/runtime-proof/hosted_child.py CHILD_BUNDLE CHILD_MOCK_JSON SWIFT_RECORDER NATIVE_RECORDER OUTPUT --name SLOT

The command makes a temporary opening fixture from the child document and mock. It compares the complete RGBA streams for that opening through pixels.py at 1× and 2×. Either a missing binding, a uniform image, a size disagreement or a single differing byte stops the export. Only after comparison does the exporter convert straight RGBA to premultiplied BGRA. The two LPIB packets and images.json appear together in a new directory.

Include the entries in the parent’s picture_catalog.py input. File paths are relative to the packet directory. Export one pair per distinct requested size and theme. Each host uses the exact point dimensions and the catalog for its scale. An unrelated image with the same name cannot fill the slot. The live host takes precedence.

Run the original scripts for both the parent and the child unchanged. This input tests the parent’s placement, clipping, opacity and movement of a fixed child. The opening comparison adds no pages to the total. Live child updates and input still require the application window. Keep the unboundMedia lists with the results.

## Sample content for empty slots

For pages with matching empty host requests, select their rows from the completed pixel results. Run `python3 -B rust/runtime-proof/hosted_samples.py SELECTED.jsonl PACK`, then pass `--samples PACK` to `picture_catalog.py --manifest` when preparing a separate catalog. Replay the complete scripts with that catalog on both engines.

The pack binds a named landscape only at the projected point sizes of visible Media elements reported unbound on that scale. It skips timed Lottie content. The comparison still checks the slot audit and every pixel. Keep the original results and report these as sample placements. Check for remaining unbound requests, including sizes changed by padding or animation. Use a verified child export instead when testing the child's own appearance.
