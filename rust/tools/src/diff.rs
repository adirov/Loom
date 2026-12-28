use crate::overrides::merge::unified_diff;
use std::fmt::Write;

pub fn short(old: &str, new: &str, name: &str) -> String {
    if old == new {
        return String::new();
    }
    let Some(mut out) = unified_diff(old, new, name, 3) else {
        return "the change is too large to diff".into();
    };
    let count = out.split('\n').count();
    if count > 80 {
        let end = out.match_indices('\n').nth(79).unwrap().0;
        out.truncate(end);
        write!(out, "\n… {} more diff lines", count - 80).unwrap();
    }
    out
}
