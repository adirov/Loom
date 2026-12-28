# loom-wire-bytes

Reading of bytes for the other crates: inflate and zlib, Zstandard, Base64, JSON, SHA-256, CRC-32, Adler-32 and xxHash64. No `unsafe`, no other packages.

## How much one unpacking may grow

`inflate_raw`, `inflate_zlib` and `decode_zstandard` take the exact length of the result as `expected`. They give back exactly that many bytes, or `None`. The crate sets only the bound that the format itself has:

- **inflate and zlib:** at most 1,032 bytes for each byte of input
- **Zstandard:** at most 32,768 bytes for each byte of input, the memory grows with the output

So `expected` is the limit, and **the caller has to give a real one**. A small file can name any length it likes. Never pass on a length from a file before it is compared with a limit of your own:

1. Calculate the length from sizes that are checked already, for example width × height × 4.
2. Compare it with the most this kind of file may need, and refuse the file if it is larger.
3. If a file has many packed parts, count them together, not each one alone.

What the callers allow today:

| Caller | Most for one call | Together |
| --- | --- | --- |
| Pictures of Aseprite files | 16 MB | 16 MB for the file |
| Files of asset archives (ZIP) | 16 MB | 16 MB for the archive |
| Layers of Tiled maps | 4 MB, one map has at most 1,048,576 cells | the layers share the same number of cells |
| KTX2 textures in glTF models | one byte for each pixel, at most `source_pixels` | one after another |
| PNG textures in glTF models | up to 8 bytes for each pixel, at most `source_pixels` | one after another |

A new caller adds its line here.

## When the length isn't known

`inflate_raw_bounded` and `inflate_raw_bounded_into` take `InflateBounds` in place of the exact length: the most bytes and blocks, the window, and whether the bytes before damage are kept. They say how much of the input was read, so the caller can check what follows the stream. The memory grows with the output and never past `limit`. `expected` is only a first guess, and it is cut to the bound of the format too.

## From Swift

`LoomInflater` and `LoomZstandard` in `Sources/LoomWireBytes` call this crate through `rust/bridge`. If `expected` is at most 16 bytes for each byte of input and 128 KB more, Swift reserves the whole result at once and Rust writes straight into it: nothing is copied. This buffer is `ROOM` bytes longer than the result, because short copies are always done with full width. For a larger `expected`, Rust checks the bound of the format and keeps the memory itself, and Swift copies the result once.

## A whole JSON document in one call

`LoomJSON.parse` and `LoomJSON.decodeUTF8` in `Sources/LoomCore` call `document::read` once for a document. Swift gives it the bytes and an array of 64-bit words, and Rust writes the values into the words in the order of the text:

- **Every value is one or two words.** The low four bits name the kind. A list has its count, a string its length and its place in the bytes.
- **Text with escapes** is written back into its own place in the bytes. It never gets longer there.
- **Records with the same keys share one layout.** The layouts stand at the end of the words, three words each: the layout without its last key together with the number of keys, and the name of the last key. So Swift looks up the shape of a record once for each layout. A document has at most 1,024 layouts of at most 64 keys, and at most 16 keys may follow the same keys. All other keys stand in front of their value.
- **If the array is too short,** Rust changes no byte and says how many words to give next time. Before it reads, it counts the commas, brackets and colons, so a long document is read once. The count is never above the bytes of the document plus two, or above what the most values can fill. Only a document with very many keys that fit no layout can need a third call.

Swift gives the limits: the most values and the greatest depth. `decodeUTF8` allows at most 2,000,000 values and a depth of 48, `parse` 8,192 values, a depth of 24 and 65,536 bytes. Swift also decides which keys are equal, because `é` and `e` with an accent are one key there.

## Compared with Swift

`python3 -B rust/wire-bytes/compare.py <folder>` gives Swift and Rust the same input, ordinary, damaged and random, and shows every difference. The unpackers and checksums of Swift are this crate now, so for them it compares both sides of the border. With `--swift-tree <folder>` it takes the Swift files of another checkout: ec8a79513 is the last commit with the old Swift unpackers. Their answers are recorded in `tests/recorded.txt` too.
