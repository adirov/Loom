use super::deliveries::{self, Queue};
pub(crate) use super::deliveries::{Envelope, envelope, sleep};
use std::sync::{Mutex, PoisonError};

#[derive(Default)]
struct Clock {
    queue: Queue<()>,
    cursors: std::collections::HashMap<String, usize>,
    reports: std::collections::HashSet<String>,
    live: Vec<(u64, f64)>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Due {
    token: u64,
    time: f64,
}

pub fn open() -> crate::LoomBridgeAnswer {
    crate::keep(|_| 0, || Some(Mutex::<Clock>::default()))
}

fn access<T: Default>(id: u64, body: impl FnOnce(&mut Clock) -> T) -> T {
    crate::with::<Mutex<Clock>, _>(id, |clock| {
        body(&mut clock.lock().unwrap_or_else(PoisonError::into_inner))
    })
    .unwrap_or_default()
}

pub fn schedule(id: u64, time: f64) -> u64 {
    access(id, |clock| clock.queue.push(time, 0, ()))
}

pub fn cancel(id: u64, token: u64) {
    access(id, |clock| clock.queue.cancel(token))
}

pub fn end(time: f64, millis: f64) -> f64 {
    deliveries::end(time, millis).unwrap_or(f64::NAN)
}

pub fn next(id: u64, end: f64, delivered: usize) -> Due {
    access(id, |clock| {
        let queue = &mut clock.queue;
        let Some((time, _)) = queue.due(end) else {
            return Due {
                token: 0,
                time: end,
            };
        };
        let token = if delivered >= deliveries::LIMIT {
            u64::MAX
        } else {
            queue.pop().unwrap().0
        };
        Due { token, time }
    })
}

pub fn live(id: u64) -> Due {
    access(id, |clock| {
        if clock.live.is_empty() {
            clock.live = clock.queue.drain()
        }
        clock
            .live
            .pop()
            .map(|(token, time)| Due { token, time })
            .unwrap_or_default()
    })
}

pub fn pick(id: u64, key: &str, count: usize, repeat: bool) -> usize {
    access(id, |clock| {
        let cursor = clock.cursors.entry(key.to_owned()).or_default();
        deliveries::select(cursor, count, repeat).map_or(0, |i| i + 1)
    })
}

pub fn reset(id: u64, scripts: bool) {
    access(id, |clock| {
        if scripts {
            clock.cursors.clear()
        }
        clock.reports.clear()
    })
}

pub fn report(id: u64, key: &str) -> bool {
    access(id, |clock| clock.reports.insert(key.to_owned()))
}

pub fn empty(kind: &str) -> u8 {
    let kind = kind.trim_matches(|c: char| c.is_whitespace() && !matches!(c, '\n' | '\r'));
    if kind.ends_with('?') {
        return 0;
    }
    match kind.to_ascii_lowercase().as_str() {
        "string" | "text" => 1,
        "int" | "integer" => 2,
        "double" | "number" | "float" => 3,
        "bool" | "boolean" => 4,
        "list" | "array" => 5,
        "record" | "object" | "map" => 6,
        _ if kind.starts_with('[') => 5,
        _ if kind.starts_with('{') => 6,
        _ => 0,
    }
}
