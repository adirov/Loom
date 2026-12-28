//! Port of `LoomTextMerge` (Sources/LoomUI/Portable/OverrideMerge.swift): the line edit script,
//! the unified diff and its reverse, and the three-way merge that keeps each file's line ends.
//!
//! Swift compares and hashes `String`s by canonical equivalence and walks them by `Character`;
//! the same is done here with `loom_strings::{canonical, equal, characters}`.

use loom_strings::{canonical, characters, equal};
use std::collections::HashMap;

pub const MAX_LINES: usize = 40_000;
pub const MAX_EDITS: usize = 1_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub old_start: usize,
    pub old_end: usize,
    pub new_start: usize,
    pub new_end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeResult {
    Merged(String),
    Conflict(usize),
    TooDifferent,
}

/// The lines of a text, split on `\n` only; a trailing `\n` gives a last empty line.
pub fn lines(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_owned).collect()
}

/// The lines without their `\r`, and the end (`\r\n` or `\n`) of every line but the last.
fn ended(text: &str) -> (Vec<String>, Vec<&'static str>) {
    let mut lines = lines(text);
    let mut ends = Vec::new();
    let count = lines.len();
    for line in lines.iter_mut().take(count - 1) {
        if line.ends_with('\r') {
            line.pop();
            ends.push("\r\n");
        } else {
            ends.push("\n");
        }
    }
    (lines, ends)
}

#[derive(Clone, Copy)]
struct Line {
    id: usize,
    end: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Table {
    ids: HashMap<String, usize>,
    strings: Vec<String>,
}

impl Table {
    pub(crate) fn encode(&mut self, lines: &[String]) -> Vec<usize> {
        lines
            .iter()
            .map(|line| {
                let key = canonical(line);
                if let Some(&id) = self.ids.get(key.as_ref()) {
                    return id;
                }
                let id = self.strings.len();
                self.ids.insert(key.into_owned(), id);
                self.strings.push(line.clone());
                id
            })
            .collect()
    }
}

/// The changed line ranges from `old` to `new`; nil when the texts are too different to compare.
pub fn changes_between(old: &str, new: &str) -> Option<Vec<Change>> {
    let mut table = Table::default();
    let a = table.encode(&lines(old));
    let b = table.encode(&lines(new));
    changes(&a, &b, false)
}

pub(crate) fn changes(
    a: &[usize],
    b: &[usize],
    record_full_replacement: bool,
) -> Option<Vec<Change>> {
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let x = &a[prefix..a.len() - suffix];
    let y = &b[prefix..b.len() - suffix];
    if x.is_empty() && y.is_empty() {
        return Some(vec![]);
    }
    let replacement = Change {
        old_start: prefix,
        old_end: prefix + x.len(),
        new_start: prefix,
        new_end: prefix + y.len(),
    };
    if x.is_empty() || y.is_empty() {
        return Some(vec![replacement]);
    }
    let script =
        if x.len() <= MAX_LINES && y.len() <= MAX_LINES && x.len().abs_diff(y.len()) <= MAX_EDITS {
            edit_script(x, y)
        } else {
            None
        };
    let Some(script) = script else {
        return (record_full_replacement || prefix > 0 || suffix > 0).then(|| vec![replacement]);
    };
    let mut result = Vec::new();
    let (mut i, mut j, mut index) = (0, 0, 0);
    while index < script.len() {
        if script[index] == Edit::Equal {
            i += 1;
            j += 1;
            index += 1;
            continue;
        }
        let (start_i, start_j) = (i, j);
        while index < script.len() && script[index] != Edit::Equal {
            if script[index] == Edit::Delete {
                i += 1;
            } else {
                j += 1;
            }
            index += 1;
        }
        result.push(Change {
            old_start: prefix + start_i,
            old_end: prefix + i,
            new_start: prefix + start_j,
            new_end: prefix + j,
        });
    }
    Some(result)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Edit {
    Equal,
    Delete,
    Insert,
}

/// Myers' shortest edit script, given up after `MAX_EDITS` edits.
pub(crate) fn edit_script(a: &[usize], b: &[usize]) -> Option<Vec<Edit>> {
    let (n, m) = (a.len(), b.len());
    let limit = (n + m).min(MAX_EDITS);
    let offset = limit + 1;
    let mut v = vec![0i32; 2 * limit + 3];
    let mut trace: Vec<i32> = Vec::new();
    let mut distance = None;
    'search: for d in 0..=limit {
        let mut k = -(d as isize);
        while k <= d as isize {
            let at = |k: isize| (offset as isize + k) as usize;
            let mut x = if k == -(d as isize) || (k != d as isize && v[at(k - 1)] < v[at(k + 1)]) {
                v[at(k + 1)] as usize
            } else {
                v[at(k - 1)] as usize + 1
            };
            let mut y = (x as isize - k) as usize;
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x as i32;
            trace.push(x as i32);
            if x >= n && y >= m {
                distance = Some(d);
                break 'search;
            }
            k += 2;
        }
    }
    let distance = distance?;
    let mut script = Vec::with_capacity(n + m);
    let (mut x, mut y) = (n as isize, m as isize);
    for d in (0..=distance as isize).rev() {
        let previous_row = d * (d - 1) / 2;
        let value =
            |diagonal: isize| trace[(previous_row + (diagonal + d - 1) / 2) as usize] as isize;
        let k = x - y;
        let previous_k = if k == -d || (k != d && value(k - 1) < value(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let previous_x = if d == 0 { 0 } else { value(previous_k) };
        let previous_y = if d == 0 { 0 } else { previous_x - previous_k };
        while x > previous_x && y > previous_y {
            script.push(Edit::Equal);
            x -= 1;
            y -= 1;
        }
        if d > 0 {
            script.push(if x == previous_x {
                Edit::Insert
            } else {
                Edit::Delete
            });
        }
        x = previous_x;
        y = previous_y;
    }
    script.reverse();
    Some(script)
}

/// A unified diff of `old` to `new` named `name` ("" when equal); nil when the texts can't be compared.
pub fn unified_diff(old: &str, new: &str, name: &str, context: usize) -> Option<String> {
    let old_lines = lines(old);
    let new_lines = lines(new);
    let mut table = Table::default();
    let a = table.encode(&old_lines);
    let b = table.encode(&new_lines);
    let changes = changes(&a, &b, true)?;
    if changes.is_empty() {
        return Some(String::new());
    }
    let mut groups: Vec<Vec<Change>> = Vec::new();
    for change in changes {
        match groups.last_mut() {
            Some(group) if change.old_start - group[group.len() - 1].old_end <= 2 * context => {
                group.push(change)
            }
            _ => groups.push(vec![change]),
        }
    }
    let mut out = format!("--- a/{name}\n+++ b/{name}\n");
    for group in &groups {
        let (first, last) = (group[0], group[group.len() - 1]);
        let old_lo = first.old_start.saturating_sub(context);
        let old_hi = old_lines.len().min(last.old_end + context);
        let new_lo = first.new_start - (first.old_start - old_lo);
        let new_hi = last.new_end + (old_hi - last.old_end);
        let mut body: Vec<String> = Vec::new();
        let mut position = old_lo;
        for change in group {
            for line in &old_lines[position..change.old_start] {
                body.push(format!(" {line}"));
            }
            for line in &old_lines[change.old_start..change.old_end] {
                body.push(format!("-{line}"));
            }
            for line in &new_lines[change.new_start..change.new_end] {
                body.push(format!("+{line}"));
            }
            position = change.old_end;
        }
        for line in &old_lines[position..old_hi] {
            body.push(format!(" {line}"));
        }
        out += &format!(
            "@@ -{} +{} @@\n",
            header(old_lo, old_hi - old_lo),
            header(new_lo, new_hi - new_lo)
        );
        out += &body.join("\n");
        out.push('\n');
    }
    Some(out)
}

fn header(start: usize, count: usize) -> String {
    format!("{},{count}", if count == 0 { start } else { start + 1 })
}

pub(crate) struct Hunk {
    pub(crate) new_start: usize,
    pub(crate) lines: Vec<(char, String)>,
}

/// Swift's `hasPrefix` for an ASCII prefix: the line's first Characters must be exactly the prefix.
fn has_prefix(line: &str, prefix: &str) -> bool {
    let mut characters = characters(line);
    prefix
        .chars()
        .all(|c| characters.next().is_some_and(|ch| ch.chars().eq([c])))
}

pub(crate) fn hunks(diff: &str) -> Option<Vec<Hunk>> {
    struct Open {
        old_start: usize,
        new_start: usize,
        old_count: usize,
        new_count: usize,
        lines: Vec<(char, String)>,
    }
    fn close(current: &mut Option<Open>, result: &mut Vec<Hunk>) -> bool {
        let Some(hunk) = current.take() else {
            return true;
        };
        let old = hunk.lines.iter().filter(|l| l.0 != '+').count();
        let new = hunk.lines.iter().filter(|l| l.0 != '-').count();
        if old != hunk.old_count || new != hunk.new_count {
            return false;
        }
        let _ = hunk.old_start;
        result.push(Hunk {
            new_start: hunk.new_start,
            lines: hunk.lines,
        });
        true
    }
    let mut result = Vec::new();
    let mut current: Option<Open> = None;
    let mut all = lines(diff);
    if all.last().is_some_and(String::is_empty) {
        all.pop();
    }
    for line in &all {
        if (has_prefix(line, "--- ") || has_prefix(line, "+++ ")) && current.is_none() {
            continue;
        }
        if has_prefix(line, "@@ ") {
            if !close(&mut current, &mut result) {
                return None;
            }
            let mut parts: Vec<String> = vec![String::new()];
            for ch in characters(line) {
                if ch == " " {
                    parts.push(String::new());
                } else {
                    parts.last_mut()?.push_str(ch);
                }
            }
            parts.retain(|p| !p.is_empty());
            if parts.len() < 4 {
                return None;
            }
            let old = range(&parts[1])?;
            let new = range(&parts[2])?;
            let old_start = if old.1 == 0 { old.0 } else { old.0 - 1 };
            let new_start = if new.1 == 0 { new.0 } else { new.0 - 1 };
            if old_start < 0 || new_start < 0 {
                return None;
            }
            current = Some(Open {
                old_start: old_start as usize,
                new_start: new_start as usize,
                old_count: old.1,
                new_count: new.1,
                lines: vec![],
            });
            continue;
        }
        let open = current.as_mut()?;
        let mut chars = characters(line);
        let kind = match chars.next()? {
            " " => ' ',
            "-" => '-',
            "+" => '+',
            _ => return None,
        };
        open.lines.push((kind, chars.collect::<String>()));
    }
    close(&mut current, &mut result).then_some(result)
}

/// `-start,count` or `-start` of a hunk header, without its first character.
fn range(text: &str) -> Option<(i64, usize)> {
    let text = text.chars().skip(1).collect::<String>();
    let parts: Vec<&str> = text.split(',').collect();
    let start = parts[0].parse::<i64>().ok()?;
    match parts.len() {
        1 => Some((start, 1)),
        2 => {
            let count = parts[1].parse::<i64>().ok()?;
            (count >= 0).then_some((start, count as usize))
        }
        _ => None,
    }
}

/// The text a unified diff was made from, given the text it produced; nil when it doesn't fit.
pub fn reverse(diff: &str, applied_to: &str) -> Option<String> {
    if diff.is_empty() {
        return Some(applied_to.to_owned());
    }
    let hunks = hunks(diff)?;
    let source = lines(applied_to);
    let mut out: Vec<&str> = Vec::new();
    let mut position = 0;
    for hunk in &hunks {
        if hunk.new_start < position || hunk.new_start > source.len() {
            return None;
        }
        out.extend(source[position..hunk.new_start].iter().map(String::as_str));
        position = hunk.new_start;
        for (kind, text) in &hunk.lines {
            if *kind == '-' {
                out.push(text);
            } else {
                if position >= source.len() || !equal(&source[position], text) {
                    return None;
                }
                if *kind == ' ' {
                    out.push(text);
                }
                position += 1;
            }
        }
    }
    out.extend(source[position..].iter().map(String::as_str));
    Some(out.join("\n"))
}

/// Merges `ours` and `theirs`, both made from `base`, keeping the line ends of `ours`.
pub fn merge(base: &str, ours: &str, theirs: &str) -> MergeResult {
    if ours == theirs {
        return MergeResult::Merged(ours.to_owned());
    }
    if ours == base {
        return MergeResult::Merged(theirs.to_owned());
    }
    if theirs == base {
        return MergeResult::Merged(ours.to_owned());
    }
    let mut table = Table::default();
    let (mine_lines, mine_ends) = ended(ours);
    let (new_text, new_ends) = ended(theirs);
    let ends = if mine_ends.is_empty() {
        &new_ends
    } else {
        &mine_ends
    };
    let usual_end = if ends.iter().filter(|e| **e == "\r\n").count() * 2 > ends.len() {
        "\r\n"
    } else {
        "\n"
    };
    let o = table.encode(&ended(base).0);
    let a = table.encode(&mine_lines);
    let b = table.encode(&new_text);
    let (Some(changes_a), Some(changes_b)) = (changes(&o, &a, false), changes(&o, &b, false))
    else {
        return MergeResult::TooDifferent;
    };
    let mut tagged: Vec<(u8, Change)> = changes_a
        .iter()
        .map(|c| (0, *c))
        .chain(changes_b.iter().map(|c| (1, *c)))
        .collect();
    tagged.sort_by(|l, r| (l.1.old_start, l.1.old_end).cmp(&(r.1.old_start, r.1.old_end)));
    let mut kept_ends: Vec<Option<&'static str>> = vec![None; o.len()];
    let (mut kept_old, mut kept_new) = (0, 0);
    let sentinel = Change {
        old_start: o.len(),
        old_end: o.len(),
        new_start: a.len(),
        new_end: a.len(),
    };
    for change in changes_a.iter().chain([&sentinel]) {
        for (step, old) in (kept_old..change.old_start).enumerate() {
            let kept = kept_new + step;
            if kept < mine_ends.len() {
                kept_ends[old] = Some(mine_ends[kept]);
            }
        }
        kept_old = change.old_end;
        kept_new = change.new_end;
    }
    let base_lines: Vec<Line> = o
        .iter()
        .zip(&kept_ends)
        .map(|(&id, &end)| Line { id, end })
        .collect();
    let mine: Vec<Line> = (0..a.len())
        .map(|i| Line {
            id: a[i],
            end: mine_ends.get(i).copied(),
        })
        .collect();
    let new: Vec<Line> = b.iter().map(|&id| Line { id, end: None }).collect();
    let mut out: Vec<Line> = Vec::new();
    let (mut position, mut conflicts, mut index) = (0, 0, 0);
    while index < tagged.len() {
        let mut lo = tagged[index].1.old_start;
        let mut hi = tagged[index].1.old_end;
        let mut region = vec![tagged[index]];
        index += 1;
        while index < tagged.len() && tagged[index].1.old_start <= hi {
            lo = lo.min(tagged[index].1.old_start);
            hi = hi.max(tagged[index].1.old_end);
            region.push(tagged[index]);
            index += 1;
        }
        out.extend_from_slice(&base_lines[position..lo]);
        position = hi;
        let from_a: Vec<Change> = region.iter().filter(|r| r.0 == 0).map(|r| r.1).collect();
        let from_b: Vec<Change> = region.iter().filter(|r| r.0 == 1).map(|r| r.1).collect();
        let version_a = render(&from_a, &base_lines, &mine, lo, hi);
        let version_b = render(&from_b, &base_lines, &new, lo, hi);
        let same = version_a.len() == version_b.len()
            && version_a.iter().zip(&version_b).all(|(x, y)| x.id == y.id);
        if from_b.is_empty() || same {
            out.extend(version_a);
        } else if from_a.is_empty() {
            out.extend(version_b);
        } else {
            conflicts += 1;
        }
    }
    out.extend_from_slice(&base_lines[position..]);
    if conflicts > 0 {
        return MergeResult::Conflict(conflicts);
    }
    let mut text = String::new();
    for (index, line) in out.iter().enumerate() {
        if index > 0 {
            text.push_str(out[index - 1].end.unwrap_or(usual_end));
        }
        text.push_str(&table.strings[line.id]);
    }
    MergeResult::Merged(text)
}

fn render(changes: &[Change], base: &[Line], side: &[Line], lo: usize, hi: usize) -> Vec<Line> {
    let mut out = Vec::new();
    let mut position = lo;
    for change in changes {
        out.extend_from_slice(&base[position..change.old_start]);
        out.extend_from_slice(&side[change.new_start..change.new_end]);
        position = change.old_end;
    }
    out.extend_from_slice(&base[position..hi]);
    out
}
