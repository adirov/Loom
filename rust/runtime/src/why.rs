use std::{
    cell::RefCell,
    fs::File,
    io::{BufWriter, Write},
    sync::{Mutex, OnceLock},
    time::Instant,
};

struct Log {
    start: Instant,
    file: Mutex<(BufWriter<File>, ())>,
}

thread_local! { static HOST: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) }; }

fn log() -> Option<&'static Log> {
    static LOG: OnceLock<Option<Log>> = OnceLock::new();
    LOG.get_or_init(|| {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(std::env::var_os("TG_WHY")?).ok()?;
        Some(Log { start: Instant::now(), file: Mutex::new((BufWriter::new(file), ())) })
    })
    .as_ref()
}

pub fn is_on() -> bool {
    log().is_some()
}

pub fn host(line: u32) {
    if is_on() {
        HOST.with_borrow_mut(|lines| if lines.len() < 32 && !lines.contains(&line) { lines.push(line) });
    }
}

pub fn host_if(is: bool, line: u32) -> bool {
    if is {
        host(line);
    }
    is
}

pub fn take_host() -> String {
    HOST.with_borrow_mut(|lines| {
        lines.sort_unstable();
        lines.drain(..).map(|line| format!("L{line}")).collect::<Vec<_>>().join(",")
    })
}

pub fn parts(old: [u64; 5], new: [u64; 5]) -> String {
    ["serial", "revision", "worn", "scroll", "passes"].iter().zip(old.iter().zip(new)).filter(|(_, (a, b))| **a != *b).map(|(name, _)| *name).collect::<Vec<_>>().join("+")
}

pub struct Timed(Option<Instant>);

pub fn timed() -> Timed {
    Timed(is_on().then(Instant::now))
}

impl Timed {
    pub fn note(&self, kind: &str, page: u64, reason: impl FnOnce() -> String) {
        let (Some(from), Some(log)) = (self.0, log()) else { return };
        let spent = from.elapsed().as_secs_f64() * 1000.;
        let mut file = log.file.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(file.0, "{:.3}\t{kind}\t{page}\t{}\t{spent:.4}", log.start.elapsed().as_secs_f64(), reason());
        let _ = file.0.flush();
    }
}
