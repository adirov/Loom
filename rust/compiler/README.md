# Loom compiler port

This standalone experimental crate is for differential testing on trusted development inputs. No application or helper links it. Trust enforcement, resource limits and bytecode compatibility are incomplete. Keep external documents in the existing isolated Swift service.

Based on [TelegramMessenger/loom-rs](https://github.com/TelegramMessenger/loom-rs/tree/3be0da5c051b1b218c969a055e43598ff28368ed) at 3be0da5c051b1b218c969a055e43598ff28368ed, MIT (see LICENSE). Includes the compiler, standard declarations, modules, feature catalog, selected front-end tests and the page types and expression evaluator needed for constant folding. There is no renderer, runtime session or third-party crate dependency. FEATURES.md is the imported catalog used by build.rs.

## Development

From rust/ run `cargo test --release -p loom-compiler` and `cargo build --release -p loom-compiler`. No network is required. The comparison uses an existing Swift executable and the newly built Rust executable.

```sh
python3 -B compiler/compare.py --swift /path/to/loomc-telegram --rust target/release/loom-compile --telegram /path/to/telegram --out /tmp/loom-results
```

Use a new output directory. The driver exports the expanded host profile, includes modules from the Telegram checkout, and runs both compilers over the same ordered inputs. Pass explicit source paths for a subset. Omit --telegram and use plain loomc for standalone files. Both compilers' diagnostics include the same absolute input path. A failure on both sides counts as a diagnostic comparison only. Missing output, a crash or a mismatch fails the run. The binary fixtures in tests/bytecode.rs cover successive format versions and come from the Swift CLI. The AST fixtures are historical parser cases from the import.

This checks compilation and diagnostics only. The host module resolver in the comparison runner restricts relative files to the input directory. Do not use this development executable on external input.
