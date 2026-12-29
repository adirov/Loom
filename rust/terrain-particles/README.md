# Terrain, particles and character rigs

This crate builds terrain and primitive meshes, simulates particles and updates a skeleton pose. The caller supplies resolved scene data, animation samples and ground queries. Scene parsing, trust policy, animation playback and rendering stay with the host. The crate has no external dependencies and starts no threads.

## Comparing with Swift

From the Loom root, build the [shared bridge](../bridge/README.md) before running SwiftPM. The layout plans tool also uses LoomCore.

```sh
cargo build --manifest-path rust/Cargo.toml --release --locked -p loom-bridge
cargo test --manifest-path rust/Cargo.toml --locked -p loom-terrain-particles -p loom-bridge --all-targets
swift test -c release
```

For a full comparison, pass the directory containing the built modules and object files as `--swift-products`. Set `LOOM_RUST_LIBRARY` if the bridge is outside `rust/target/release`. On Linux, set both `LOOM_HOST_LIBRARY` and `LD_LIBRARY_PATH` to the directory containing the desktop build of `libloom_gpui.so` to measure the bridge inside the app library. External tools that use LoomCore without GPUI must link `loom_bridge` themselves. For older checkouts, `LOOM_PHYSICS_LIBRARY` selects the separate physics library and `--swift-module-map` overrides the discovered `Loom2DAtomics.modulemap`. Use `--swift` to run a prebuilt driver.

To save a baseline from a separate Swift tree at `bf7dd02`, run from the current Loom root with `baseline` and `products` pointing to the old tree and its release products, and `output` pointing to an existing scratch directory outside the repository.

```sh
python3 rust/terrain-particles/compare.py --swift-tree "$baseline" --swift-products "$products" \
  --build-dir "$output/before" --build-bench --save "$output/before.ltp1"
python3 rust/terrain-particles/compare.py --swift-products "$(swift build -c release --show-bin-path)" \
  --build-dir "$output/after" --build-bench --save "$output/after.ltp1"
cmp "$output/before.ltp1" "$output/after.ltp1"
python3 rust/terrain-particles/bench.py "$output/after/swift-bench" --against "$output/before/swift-bench" \
  --warmup 10 --samples 101
```

For a tree with the terrain bridge, the benchmark driver comes from that tree so its thread limits match the linked implementation. For a pre-switch Swift tree, the current driver uses the original Swift calls. The comparison driver always comes from the current tree. Saving a verified reference requires a file system that supports hard links. Cargo needs the workspace dependencies cached for offline builds.

Run `python3 rust/terrain-particles/compare.py --replay <file>` to repeat the comparison without compiling Swift. Regenerate the reference when the Swift code, test cases, platform or math library changes. Both drivers must use the same domain selection. The comparison checks the expected field count of each selected domain and the order, lengths and bits of the fields. Update the expected counts if the comparison fixtures intentionally change. It has no floating-point tolerance.

### Differences on the Mac

With Loom's own SIMD types, as Swift used them on Linux and Windows, one of 4.5 million words differs, in its last bit (`particles.limit.cards.centre.z[3049]`). With Apple's `simd` more words differ, because it rounds a few operations differently. This is expected on a Mac. Both results drawn with `rust/raster-3d` at 2880×1800, rigs as a small box on each joint:

| Part | Words that differ | Largest difference | Pixels that differ |
| --- | ---: | ---: | ---: |
| Terrain | 49 of 1,435,633 | the last bit | 3 of 19.4 million, by 1 of 255 |
| Particles | 6,723 of 593,413 | 0.0000005 | 2 of 30.7 million |
| Rigs | 7,889 of 32,461 | 0.001 | 1,079 of 3.4 million, on edges |
| Smoke | 2 of 74 | the sign of zero | not drawn |
| Primitives and rules | 0 | | |

## Edge cases

- A successful direct `Heights::rebuild` invalidates the last update's center and timestamp. Swift can reuse the old metadata after a manual rebuild and leave the grid at the wrong position. A failed rebuild preserves the previous grid.
- Horizontal obstacle bounds are compared after conversion to cell indices, as in Swift. Rust skips individual obstacles with non-finite coordinates, a coordinate magnitude above `1e15` or inverted vertical bounds. Swift can still raise a cell to 4 when the lower Y bound is 5 and the upper bound is 4.
- A zero scale on one axis can make the instance transform singular. Look targets, spring directions and ground normals use the same fallback directions as Swift. If foot placement would translate the pelvis through a singular inverse, Swift can write a non-finite local translation. Rust returns `InvalidData` and restores the previous pose in that case.
- A displacement of two units over a frame interval of `1e-20` seconds can overflow the squared speed in Swift and leave acceleration as NaN. Rust discards the overflowing motion estimate and retains the last finite acceleration.
- The voxel decoder keeps Swift's acceptance of a trailing run count. On a 1×1×1 grid with a two-color palette, `B2` and `B` both produce one voxel with index 1.

`Rig::new` checks the format limit of 65,535 joints and the rig limits of four feet, four look joints, two eyes and eight spring chains of up to twelve joints each. The host still applies the tighter joint budget associated with the document's trust level.

## Measuring the kernels

The bridge divides a height map above 65,536 samples or a batch of at least 8,192 particles with a collision grid between the caller and one scoped worker. Page building starts after height generation and keeps the existing Swift limit of four builders. Each particle range writes the cards it emits. The bridge joins both ranges in system order, and Swift reads and frees the answer before visiting the cards. Each card occupies 50 bytes, including twelve little-endian floats, the glyph and the flags for its width and lighting. Small scenes and particle batches without a collision grid stay on the calling thread.

Build the Release examples for this package and add `--build-bench --build-dir <dir>` to the comparison command to create `<dir>/swift-bench`. Use separate build directories for the baseline and current tree. Run `python3 rust/terrain-particles/bench.py <rust-bench> --against <swift-bench> --warmup 10 --samples 101`. Use `LOOM_BENCH_THREADS` to compare 1, 2 and 4 Rust workers, and `LOOM_BENCH_SMALL=1` for the smaller scenes. The drivers compare output sizes and checksums outside the timed interval. Peak RSS is available on Linux. The current Swift benchmark includes calls across the Rust bridge in the timed interval. The benchmarks exclude rendering.
