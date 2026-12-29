#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    loom_tools::driver::with_deep_stack(|| loom_tools::run(&args))
}
