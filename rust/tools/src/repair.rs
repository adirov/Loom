use std::{borrow::Cow, ops::Range};

pub use loom_compiler::{Edit, Fix};

pub fn apply<'a>(source: &'a str, fixes: &[&Fix]) -> (Cow<'a, str>, Vec<usize>) {
    let mut applied: Vec<usize> = Vec::new();
    let mut chosen: Vec<(Range<usize>, &str)> = Vec::new();
    let mut offsets: Vec<_> = fixes
        .iter()
        .flat_map(|fix| fix.0.iter().map(|edit| edit.offset))
        .collect();
    offsets.sort_unstable();
    offsets.dedup();
    let mut units = 0;
    let mut byte = 0;
    let positions: Vec<_> = offsets
        .iter()
        .map(|&offset| {
            while units < offset && byte < source.len() {
                let c = source[byte..].chars().next().unwrap();
                units += c.len_utf16();
                byte += c.len_utf8();
            }
            (units == offset).then_some(byte)
        })
        .collect();
    for (i, &fix) in fixes.iter().enumerate() {
        if fix.0.is_empty() || applied.iter().any(|&n| fixes[n] == fix) {
            continue;
        }
        let batch: Option<Vec<_>> = fix
            .0
            .iter()
            .map(|edit| {
                let start = positions[offsets.binary_search(&edit.offset).ok()?]?;
                (!edit.old.is_empty() && source[start..].starts_with(&edit.old))
                    .then(|| (start..start + edit.old.len(), edit.new.as_str()))
            })
            .collect();
        let Some(mut batch) = batch else { continue };
        batch.sort_by_key(|(r, _)| r.start);
        if batch.windows(2).any(|p| p[0].0.end > p[1].0.start)
            || batch.iter().any(|(r, _)| {
                chosen
                    .iter()
                    .any(|(other, _)| r.start < other.end && other.start < r.end)
            })
        {
            continue;
        }
        chosen.extend(batch);
        applied.push(i);
    }
    if chosen.is_empty() {
        return (Cow::Borrowed(source), applied);
    }
    chosen.sort_by_key(|(r, _)| r.start);
    let mut text = String::with_capacity(source.len());
    let mut last = 0;
    for (r, new) in chosen {
        text.push_str(&source[last..r.start]);
        text.push_str(new);
        last = r.end
    }
    text.push_str(&source[last..]);
    (Cow::Owned(text), applied)
}

pub trait Findings {
    fn total(&self) -> usize;
    fn has_error(&self) -> bool;
    fn fixes(&self) -> Vec<&Fix>;
}

pub fn repair<'a, R: Findings>(
    source: &'a str,
    report: R,
    check: impl FnMut(&str) -> R,
) -> (Cow<'a, str>, R, Vec<Fix>) {
    let mut repaired = Vec::new();
    let (text, report) = repair_with(source, report, check, |_, fixes| {
        repaired.extend(fixes.iter().copied().cloned());
    });
    (text, report, repaired)
}

/// Report accepted fixes with the diagnostics that proposed them, before advancing a round.
pub(crate) fn repair_with<'a, R: Findings>(
    source: &'a str,
    mut report: R,
    mut check: impl FnMut(&str) -> R,
    mut on_repair: impl FnMut(&R, &[&Fix]),
) -> (Cow<'a, str>, R) {
    let mut text = Cow::Borrowed(source);
    for _ in 0..20 {
        let fixes = report.fixes();
        if fixes.is_empty() || report.has_error() {
            break;
        }
        let total = report.total();
        let mut accepted = None;
        let singles = if fixes.len() > 1 { fixes.len() } else { 0 };
        for attempt in 0..=singles {
            let batch = if attempt == 0 {
                fixes.as_slice()
            } else {
                &fixes[attempt - 1..attempt]
            };
            let (next, applied) = apply(text.as_ref(), batch);
            if next == text {
                continue;
            }
            let checked = check(&next);
            if checked.has_error() || checked.total() >= total {
                continue;
            }
            let repaired: Vec<_> = batch
                .iter()
                .copied()
                .filter(|fix| applied.iter().any(|&index| batch[index] == *fix))
                .collect();
            on_repair(&report, &repaired);
            accepted = Some((next.into_owned(), checked));
            break;
        }
        let Some((next, checked)) = accepted else {
            break;
        };
        text = Cow::Owned(next);
        report = checked;
    }
    (text, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(offset: usize, old: &str, new: &str) -> Edit {
        Edit {
            offset,
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn only_matching_edits_that_do_not_overlap_are_applied() {
        let one = Fix(vec![edit(3, "keyframes", "X.keyframes")]);
        let overlapping = Fix(vec![edit(0, "a", "X"), edit(5, "yfram", "Y")]);
        let stale = Fix(vec![edit(0, "zz", "X")]);
        let outside = Fix(vec![edit(40, "a", "X")]);
        let empty = Fix(vec![edit(0, "", "X")]);
        let (text, indices) = apply(
            "ab keyframes cd",
            &[&one, &one, &overlapping, &stale, &outside, &empty],
        );
        assert_eq!(text, "ab X.keyframes cd");
        assert_eq!(indices, [0]);
    }

    #[test]
    fn invalid_utf16_offsets_reject_the_whole_fix() {
        let valid = Fix(vec![edit(4, "z", "k")]);
        let invalid = Fix(vec![edit(0, "é", "e"), edit(2, "😀", "x")]);
        assert_eq!(
            apply("é😀 z", &[&invalid, &valid]),
            (Cow::Owned("é😀 k".into()), vec![1])
        );
    }

    #[test]
    fn change_new_keeps_single_bom_when_after_strips_it() {
        let path = std::path::Path::new("card.loom");
        let before = "\u{feff}VStack {\n    Text(\"Hello\")\n}\n".to_string();
        let after = "VStack {\n    Text(\"World\")\n}\n".to_string();
        let change = Change::new(path, before.clone(), after);
        assert_eq!(change.before, before);
        assert_eq!(change.after, "\u{feff}VStack {\n    Text(\"World\")\n}\n");
        assert!(!change.after.starts_with("\u{feff}\u{feff}"));
        assert!(!change.diff.contains('\u{feff}'));
        assert!(change.diff.contains("-    Text(\"Hello\")"));
        assert!(change.diff.contains("+    Text(\"World\")"));
        assert!(!change.diff.contains("-VStack {"));
    }

    #[test]
    fn change_new_avoids_double_bom_when_after_preserves_it() {
        let path = std::path::Path::new("card.loom");
        let before = "\u{feff}VStack {\n    Text(\"Hello\")\n}\n".to_string();
        let after = "\u{feff}VStack {\n    Text(\"World\")\n}\n".to_string();
        let change = Change::new(path, before.clone(), after.clone());
        assert_eq!(change.before, before);
        assert_eq!(change.after, after);
        assert!(!change.after.starts_with("\u{feff}\u{feff}"));
        assert!(!change.diff.contains('\u{feff}'));
        assert!(change.diff.contains("-    Text(\"Hello\")"));
        assert!(change.diff.contains("+    Text(\"World\")"));
        assert!(!change.diff.contains("-VStack {"));
    }

    #[test]
    fn change_new_leaves_non_bom_input_unchanged() {
        let path = std::path::Path::new("card.loom");
        let before = "VStack {\n    Text(\"Hello\")\n}\n".to_string();
        let after = "VStack {\n    Text(\"World\")\n}\n".to_string();
        let change = Change::new(path, before.clone(), after.clone());
        assert_eq!(change.before, before);
        assert_eq!(change.after, after);
        assert!(!change.after.starts_with('\u{feff}'));
        assert!(!change.diff.contains('\u{feff}'));
        assert!(change.diff.contains("-    Text(\"Hello\")"));
        assert!(change.diff.contains("+    Text(\"World\")"));
    }
}

pub struct Change {
    pub path: std::path::PathBuf,
    pub before: String,
    pub after: String,
    pub diff: String,
}

impl Change {
    pub fn new(path: &std::path::Path, before: String, after: String) -> Self {
        let has_bom = before.starts_with('\u{feff}');
        let old = before.strip_prefix('\u{feff}').unwrap_or(&before);
        let new = if has_bom {
            after.strip_prefix('\u{feff}').unwrap_or(&after)
        } else {
            &after
        };
        let diff = crate::diff::short(
            old,
            new,
            &path.file_name().unwrap_or_default().to_string_lossy(),
        );
        let after = if has_bom {
            format!("\u{feff}{new}")
        } else {
            after
        };
        Self {
            path: path.into(),
            before,
            after,
            diff,
        }
    }

    pub fn write(&self, folder: &std::path::Path) -> Result<(), String> {
        use std::{
            fs,
            io::Write,
            sync::atomic::{AtomicU64, Ordering},
        };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let target = self.path.canonicalize().map_err(|e| e.to_string())?;
        let root = folder.canonicalize().map_err(|e| e.to_string())?;
        if !target.starts_with(&root) || target == root {
            return Err(format!(
                "it is a link that leads out of {}",
                folder.display()
            ));
        }
        let parent = target.parent().ok_or("missing target directory")?;
        if fs::metadata(parent)
            .map_err(|e| e.to_string())?
            .permissions()
            .readonly()
        {
            return Err(format!("{} is read-only", parent.display()));
        }
        let stale = "it changed during the check";
        let same = || fs::read(&target).is_ok_and(|v| v == self.before.as_bytes());
        if !same() {
            return Err(stale.into());
        }
        let permissions = fs::metadata(&target)
            .map_err(|e| e.to_string())?
            .permissions();
        let (tmp, mut file) = loop {
            let temp = target.with_file_name(format!(
                ".loom-fix-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => break (temp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let result = (|| {
            file.write_all(self.after.as_bytes())
                .map_err(|e| e.to_string())?;
            file.set_permissions(permissions)
                .map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            if !same() || self.path.canonicalize().ok().as_ref() != Some(&target) {
                return Err(stale.into());
            }
            fs::rename(&tmp, &target).map_err(|e| e.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}
