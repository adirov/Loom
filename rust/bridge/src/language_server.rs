#![forbid(unsafe_code)]

#[cfg(not(feature = "language-server"))]
pub(crate) fn run(_: u64, _: &[u8], _: &mut [u8]) -> bool {
    eprintln!("The CLI needs loom-bridge built with the language-server feature.");
    false
}

#[cfg(feature = "language-server")]
pub(crate) fn run(_: u64, launch: &[u8], output: &mut [u8]) -> bool {
    let (Some(launch), [code]) = (loom_tools::lsp::launch::Launch::read(launch), output) else {
        return false;
    };
    *code = launch.run_command();
    true
}
