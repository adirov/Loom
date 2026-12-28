# Loom in other editors: `loomc lsp`

`loomc lsp` is a language server for `.loom` files on Linux, Windows and macOS. It speaks the [Language Server Protocol](https://microsoft.github.io/language-server-protocol/) over standard input and output, so every editor that knows the protocol can use it. Read this page to set up VS Code, Zed or Neovim, or to change the server.

| In the editor | Where the answer comes from |
|---|---|
| Errors and warnings while typing | The compiler, with the same messages as `loomc check` for screens and modules |
| Completion, argument help, documentation of a name | `rust/tools/src/lsp/completion.rs`, a port of `LoomCompletion`, which the Loom editor uses |
| Go to definition, find references | `lsp/names.rs`: names in the document, its modules and the host prelude |
| Outline, formatting | `lsp/names.rs`, `formatter.rs` |

```sh
swift build -c release --product loomc
loomc lsp [--repo <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--trust untrusted|user|app]
```

The options mean the same as in [`loomc check`](cli.md). Without them the server knows only the engine's own views and libraries. For the screens of an app, write its profile once with that app's `loomc export-profile <dir>` and pass `--profile <dir>`, or pass its prelude and library manifests. With `--repo` and a host profile that names a strings file, unknown localization keys are reported, too.

## Neovim

Neovim 0.11 or later, in `init.lua`:

```lua
vim.filetype.add({ extension = { loom = "loom" } })
vim.lsp.config("loomc", { cmd = { "loomc", "lsp" }, filetypes = { "loom" }, root_markers = { ".git" } })
vim.lsp.enable("loomc")
```

Older versions start it for each file:

```lua
vim.filetype.add({ extension = { loom = "loom" } })
vim.api.nvim_create_autocmd("FileType", { pattern = "loom", callback = function(event)
    vim.lsp.start({ name = "loomc", cmd = { "loomc", "lsp" }, root_dir = vim.fs.dirname(event.file) })
end })
```

`tools/lsp/neovim.lua` runs a whole session in Neovim without a window: `LOOMC=.build/release/loomc nvim --headless --clean -l tools/lsp/neovim.lua`.

## VS Code

VS Code starts a language server from an extension. Put these two files into a folder `loom`, run `npm install` in it, and link the folder into `~/.vscode/extensions`:

```json
{
    "name": "loom", "publisher": "local", "version": "0.1.0", "engines": { "vscode": "^1.82.0" }, "main": "./extension.js",
    "activationEvents": ["onLanguage:loom"],
    "contributes": { "languages": [{ "id": "loom", "extensions": [".loom"], "configuration": "./language.json" }] },
    "dependencies": { "vscode-languageclient": "^9.0.1" }
}
```

```js
const { LanguageClient } = require("vscode-languageclient/node");
let client;
exports.activate = () => {
    client = new LanguageClient("loomc", "Loom", { command: "loomc", args: ["lsp"] }, { documentSelector: [{ language: "loom" }] });
    return client.start();
};
exports.deactivate = () => client?.stop();
```

`language.json` tells the editor about brackets and comments: `{ "comments": { "lineComment": "//", "blockComment": ["/*", "*/"] }, "brackets": [["{", "}"], ["(", ")"], ["[", "]"]] }`.

## Zed

This configuration follows the documentation of Zed and hasn't been run yet. Zed also needs an extension. Install the folder with **zed: install dev extension**. `extension.toml`:

```toml
id = "loom"
name = "Loom"
version = "0.1.0"
schema_version = 1

[language_servers.loomc]
name = "loomc"
languages = ["Loom"]
```

`languages/loom/config.toml`:

```toml
name = "Loom"
path_suffixes = ["loom"]
line_comments = ["// "]
```

`Cargo.toml` names a library of the type `cdylib` with the dependency `zed_extension_api`, and `src/lib.rs` starts the server:

```rust
use zed_extension_api::{self as zed, Command, LanguageServerId, Result, Worktree};

struct Loom;

impl zed::Extension for Loom {
    fn new() -> Self { Loom }

    fn language_server_command(&mut self, _: &LanguageServerId, worktree: &Worktree) -> Result<Command> {
        let command = worktree.which("loomc").ok_or("loomc is not on the PATH")?;
        Ok(Command { command, args: vec!["lsp".into()], env: Default::default() })
    }
}

zed::register_extension!(Loom);
```

## How the server works

The server in `rust/tools/src/lsp` uses the compiler in `rust/compiler`. Only the command line programs link `LoomLanguageServer`, which passes arguments and the host profile to `loom_cli_run` in `rust/bridge`. `LanguageServerProgramTests` compares the answers with the Swift recording in `Tests/Fixtures/language-server.json.zst`. Run `python3 rust/tools/proof/lsp.py <path-to-loomc>` to check the decoded messages, exit status and standard error of 76 recorded protocol sessions, including malformed frames. Use `rust/tools/proof/lsp_documents.py <one server> <other server> <folder>...` to compare two binaries on real documents.

Build the library for a command line program with the `language-server` feature of `loom-bridge`. Both `Scripts/build-rust.sh` and `Scripts/build-rust.ps1` enable it. A host can leave the feature off when building its app library.

`Names` in `lsp/names.rs` finds where a name is declared. The Mac editor’s `sourceLocation` does this inside one document that parses, and `loomc graph` finds uses by name only. An editor also needs imported modules, the scope of a name, and text that is broken because someone is typing.

- One thread reads messages, one answers them in order. Errors are looked for only while no message waits, so completion waits for one running check at most. A request that is cancelled while it waits is answered with "Cancelled".
- Edits arrive as ranges or as the whole text. Positions count UTF-16 units, as the protocol says.
- An open document replaces the file on disk for every document that imports it. A module that isn't open and changes on disk is read again at the next edit or save.
- The body of a component is checked through the documents that use it, as in `loomc check`. A mistake in a module without a view of its own shows while one of those documents is open. While such a document has an error of its own, the last known mistakes of its modules stay, even if one was corrected on disk.
- `.test.loom` and `.mock.loom` files get fewer checks than from `loomc check`: the commands and the syntax. An app's own `loomc` may also check theme names, which the server doesn't.
- Go to definition in the host prelude opens the file of `--prelude`, or the one in the folder of `--profile`. A prelude that is built into the program has no file, so there is only its documentation.
- References look at the open documents and at the `.loom` files in the document's folder, up to 4,000 files and 5,000 places. If a folder above is named `Loom`, imports may use all of it, so references search all of it, too.
- The server never writes a file. It reads the files that you name in its options, and in the document's folder (or the `Loom` folder above): imported modules, SVG pictures, the document's `.libraries.json`, and other documents for references. Nothing goes over the network.
- Limits: 8 MB for one message, 4 million UTF-16 units in one document and 32 million in all open ones, 256 open documents, 300 completions, 500 errors in one document. A document above a limit gets one error that says so. After an edit that can't be applied, the server says so and leaves the document alone until its whole text arrives again. A message that can't be read may have been an edit of any document, so then all open documents wait. A longer message is skipped and answered with an error. A header without a valid length ends the server.
- The server ends with code 0 after `shutdown` and `exit`, and with 1 if the editor goes away without them.

**Not supported yet:** renaming, highlighting, code actions, and completion or errors in `.mock.json` files.
