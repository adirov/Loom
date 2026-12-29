use loom_strings::{canonical, order};
use std::collections::HashMap;

pub fn matching<'a>(
    query: &str,
    table: &'a HashMap<String, String>,
    limit: usize,
) -> Vec<(&'a str, &'a str)> {
    let compact = canonical(&query.to_lowercase()).into_owned();
    let words: Vec<_> = compact
        .split([' ', '.'])
        .filter(|s| !s.is_empty())
        .collect();
    if words.is_empty() || limit == 0 {
        return vec![];
    }
    let mut strong = 0;
    let mut matches = vec![];
    'entry: for (name, text) in table {
        let lower = name.to_lowercase();
        let key = canonical(&lower);
        let prefix = key.starts_with(&compact);
        let mut value = None;
        for &word in &words {
            if !key.contains(word) {
                if strong >= limit && !prefix {
                    continue 'entry;
                }
                let body =
                    value.get_or_insert_with(|| canonical(&text.to_lowercase()).into_owned());
                if !body.contains(word) {
                    continue 'entry;
                }
            }
        }
        let rank = if prefix {
            0
        } else if value.is_none() {
            1
        } else {
            2
        };
        if rank < 2 {
            strong += 1
        }
        matches.push((
            rank,
            canonical(name).chars().count(),
            name.as_str(),
            text.as_str(),
        ))
    }
    let by_rank = |a: &(usize, usize, &str, &str), b: &(usize, usize, &str, &str)| {
        (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| order(a.2, b.2))
    };
    if matches.len() > limit {
        matches.select_nth_unstable_by(limit, by_rank);
        matches.truncate(limit)
    }
    matches.sort_unstable_by(by_rank);
    matches.into_iter().map(|(_, _, k, v)| (k, v)).collect()
}
