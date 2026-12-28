# Android font tests

Run from the Loom root on macOS, Linux or Windows with Rust 1.100.0. No phone is needed.

```sh
cargo +1.100.0 test --locked --manifest-path Devkit/android/test/fonts/Cargo.toml
```

The tests compile `platform/src/fonts.rs` directly and give it folders of small fonts, which they make from IBM Plex Sans with other names and letters.
