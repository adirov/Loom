use crate::{
    display::Rgba,
    layout::box_model::Size,
    model::{Frame, Value},
    session::EvaluatedProperty,
    values::Values,
};
use std::collections::{HashMap, HashSet};

pub const MAX_ENTRIES: usize = 512;
pub const MAX_STEPS: usize = 16_384;
pub const MAX_NAME_BYTES: usize = 4_096;
pub const MAX_FAMILY_BYTES: usize = 256;
pub const MAX_FEATURES_BYTES: usize = 256;
pub const MAX_PIECE_BYTES: usize = 65_536;
pub const MAX_TEXT_BYTES: usize = 1 << 20;
pub const MAX_LINES: u32 = 65_536;
pub const MAX_BATCH: usize = 512;
const MAX_COORD: f64 = 1e7;
const MAX_FONT_SIZE: f64 = 400.;
const MAX_FONT_WEIGHT: f64 = 1000.;
const MAX_KERN: f64 = 100.;

#[derive(Clone, Debug, PartialEq)]
pub struct HostTextFont {
    pub family: String,
    pub size: f64,
    pub weight: f64,
    pub features: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostTextPiece {
    pub text: String,
    pub font: HostTextFont,
    pub kern: f64,
    pub flags: u32,
    pub color: Option<Rgba>,
    pub x: f64,
    pub baseline: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HostTextStep {
    Fill { rect: Frame, color: Option<Rgba> },
    Letters(HostTextPiece),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostTextLayout {
    pub size: Size,
    pub baseline: Option<f64>,
    pub lines: u32,
    pub steps: Vec<HostTextStep>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HostTextEntry {
    Ready(HostTextLayout),
    Complex,
    Plain,
}

fn finite(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORD
}

fn nonneg(v: f64) -> bool {
    v.is_finite() && (0.0..=MAX_COORD).contains(&v)
}

pub fn valid_rgba(color: Rgba) -> bool {
    color.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
}

impl HostTextLayout {
    pub fn validate(&self) -> bool {
        if !nonneg(self.size.width)
            || !nonneg(self.size.height)
            || !self.baseline.is_none_or(finite)
            || self.lines > MAX_LINES
            || self.steps.len() > MAX_STEPS
        {
            return false;
        }
        let mut total_text = 0usize;
        for step in &self.steps {
            match step {
                HostTextStep::Fill { rect, color } => {
                    if !finite(rect.x)
                        || !finite(rect.y)
                        || !nonneg(rect.width)
                        || !nonneg(rect.height)
                        || !color.is_none_or(valid_rgba)
                    {
                        return false;
                    }
                }
                HostTextStep::Letters(piece) => {
                    if piece.text.len() > MAX_PIECE_BYTES
                        || piece.font.family.len() > MAX_FAMILY_BYTES
                        || piece.font.features.len() > MAX_FEATURES_BYTES
                        || !piece.font.size.is_finite()
                        || !(1.0..=MAX_FONT_SIZE).contains(&piece.font.size)
                        || !piece.font.weight.is_finite()
                        || !(1.0..=MAX_FONT_WEIGHT).contains(&piece.font.weight)
                        || !piece.kern.is_finite()
                        || !(-MAX_KERN..=MAX_KERN).contains(&piece.kern)
                        || piece.flags & !0xF != 0
                        || !piece.color.is_none_or(valid_rgba)
                        || !finite(piece.x)
                        || !finite(piece.baseline)
                    {
                        return false;
                    }
                    let Some(next) = total_text.checked_add(piece.text.len()) else {
                        return false;
                    };
                    if next > MAX_TEXT_BYTES {
                        return false;
                    }
                    total_text = next;
                }
            }
        }
        true
    }

    pub fn drawn_bounds(&self) -> Frame {
        let (mut min_x, mut min_y) = (0.0_f64, 0.0_f64);
        let (mut max_x, mut max_y) = (self.size.width, self.size.height);
        for step in &self.steps {
            if let HostTextStep::Fill { rect, .. } = *step {
                min_x = min_x.min(rect.x);
                min_y = min_y.min(rect.y);
                max_x = max_x.max(rect.x + rect.width);
                max_y = max_y.max(rect.y + rect.height);
            }
        }
        Frame {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.),
            height: (max_y - min_y).max(0.),
        }
    }
}

struct Stored {
    generation: i64,
    stamp: u64,
    entry: HostTextEntry,
}

pub struct HostTextCache {
    limit: usize,
    clock: u64,
    count: usize,
    entries: HashMap<String, Vec<Stored>>,
}

impl Default for HostTextCache {
    fn default() -> Self {
        Self::with_limit(MAX_ENTRIES)
    }
}

impl HostTextCache {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            clock: 0,
            count: 0,
            entries: HashMap::new(),
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, name: &str, generation: i64) -> Option<&HostTextEntry> {
        self.entries
            .get(name)?
            .iter()
            .find(|stored| stored.generation == generation)
            .map(|stored| &stored.entry)
    }

    pub fn touch(&mut self, name: &str, generation: i64) -> bool {
        if let Some(stored) = self
            .entries
            .get_mut(name)
            .and_then(|list| list.iter_mut().find(|stored| stored.generation == generation))
        {
            self.clock = self.clock.wrapping_add(1);
            stored.stamp = self.clock;
            return true;
        }
        false
    }

    pub fn insert(&mut self, name: String, generation: i64, entry: HostTextEntry) -> bool {
        if self.limit == 0 {
            return false;
        }
        if let Some(stored) = self
            .entries
            .get_mut(&name)
            .and_then(|list| list.iter_mut().find(|stored| stored.generation == generation))
        {
            self.clock = self.clock.wrapping_add(1);
            stored.stamp = self.clock;
            stored.entry = entry;
            return true;
        }
        if self.count >= self.limit {
            let oldest = self
                .entries
                .iter()
                .flat_map(|(key, list)| {
                    list.iter()
                        .enumerate()
                        .map(move |(index, stored)| (stored.stamp, key, index))
                })
                .min_by_key(|(stamp, _, _)| *stamp)
                .map(|(_, key, index)| (key.clone(), index));
            if let Some((key, index)) = oldest
                && let Some(list) = self.entries.get_mut(&key)
            {
                list.swap_remove(index);
                self.count -= 1;
                if list.is_empty() {
                    self.entries.remove(&key);
                }
            }
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.entry(name).or_default().push(Stored {
            generation,
            stamp: self.clock,
            entry,
        });
        self.count += 1;
        false
    }

    pub fn retain_names(&mut self, names: &HashSet<String>) -> bool {
        let before = self.count;
        self.entries.retain(|name, list| {
            let keep = names.contains(name);
            if !keep {
                self.count -= list.len();
            }
            keep
        });
        self.count != before
    }

    pub fn remove(&mut self, name: &str) -> bool {
        if let Some(list) = self.entries.remove(name) {
            self.count -= list.len();
            return true;
        }
        false
    }

    pub fn clear(&mut self) -> bool {
        if self.count == 0 {
            return false;
        }
        self.entries.clear();
        self.count = 0;
        true
    }
}

pub fn host_text_ref<'a>(props: &[EvaluatedProperty], values: Values<'a>) -> Option<(&'a str, i64)> {
    let spans = props
        .iter()
        .rev()
        .find(|p| p.key == 125 && p.action.is_none())?
        .value;
    host_text_ref_from_spans(spans, values)
}

pub fn host_text_ref_from_spans<'a>(spans: Value, values: Values<'a>) -> Option<(&'a str, i64)> {
    let Value::List(range) = spans else {
        return None;
    };
    if range.count != 1 {
        return None;
    }
    let &[item] = values.list(range).ok()? else {
        return None;
    };
    if !matches!(item, Value::Record(_)) {
        return None;
    }
    let Value::String(id) = values.lookup(item, "host").ok()? else {
        return None;
    };
    let name = values.string(id).ok()?;
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return None;
    }
    let generation = match values.lookup(item, "gen").ok()? {
        Value::Int(n) => n,
        Value::Double(n) if n.is_finite() => n as i64,
        _ => 0,
    };
    Some((name, generation))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(text: &str) -> HostTextLayout {
        HostTextLayout {
            size: Size { width: 42.5, height: 18. },
            baseline: Some(13.5),
            lines: 1,
            steps: vec![HostTextStep::Letters(HostTextPiece {
                text: text.to_owned(),
                font: HostTextFont {
                    family: ".SystemUIFont".to_owned(),
                    size: 13.,
                    weight: 400.,
                    features: String::new(),
                },
                kern: 0.,
                flags: 0,
                color: None,
                x: 0.,
                baseline: 13.5,
            })],
        }
    }

    #[test]
    fn cache_drops_replaced_generations_removed_names_and_evicts_least_recently_seen() {
        let mut cache = HostTextCache::with_limit(3);
        cache.insert("a".into(), 1, HostTextEntry::Ready(sample("a1")));
        cache.insert("b".into(), 1, HostTextEntry::Ready(sample("b1")));
        cache.insert("c".into(), 1, HostTextEntry::Ready(sample("c1")));
        assert!(cache.touch("a", 1));
        cache.insert("d".into(), 1, HostTextEntry::Ready(sample("d1")));
        assert_eq!(cache.len(), 3);
        assert!(cache.get("b", 1).is_none());
        assert!(cache.get("a", 1).is_some());
        cache.insert("a".into(), 2, HostTextEntry::Ready(sample("a2")));
        assert_eq!(cache.len(), 3);
        assert!(cache.get("a", 1).is_some());
        assert!(cache.get("a", 2).is_some());
        assert!(cache.touch("a", 1));
        assert!(cache.touch("a", 2));
        let kept: HashSet<String> = ["a".into()].into_iter().collect();
        assert!(cache.retain_names(&kept));
        assert_eq!(cache.len(), 2);
        assert!(cache.remove("a"));
        assert!(cache.is_empty());
        assert!(!cache.clear());

        let mut capped = HostTextCache::default();
        for i in 0..(MAX_ENTRIES + 10) {
            capped.insert(format!("m/{i}"), 1, HostTextEntry::Ready(sample("x")));
        }
        assert_eq!(capped.len(), MAX_ENTRIES);
        assert!(capped.get("m/0", 1).is_none());
        assert!(capped.get(&format!("m/{}", MAX_ENTRIES + 9), 1).is_some());
        assert!(capped.clear());
        assert!(capped.is_empty());
    }

    #[test]
    fn layout_validation_rejects_bad_numbers_flags_and_limits() {
        let ok = sample("12:34");
        assert!(ok.validate());

        let mut bad = ok.clone();
        bad.size.width = f64::NAN;
        assert!(!bad.validate());

        let mut bad = ok.clone();
        bad.size.height = -1.;
        assert!(!bad.validate());

        let mut bad = ok.clone();
        bad.baseline = Some(f64::INFINITY);
        assert!(!bad.validate());

        let mut bad = ok.clone();
        if let HostTextStep::Letters(piece) = &mut bad.steps[0] {
            piece.flags = 0x10;
        }
        assert!(!bad.validate());

        let mut bad = ok.clone();
        if let HostTextStep::Letters(piece) = &mut bad.steps[0] {
            piece.font.size = 0.;
        }
        assert!(!bad.validate());

        let mut bad = ok.clone();
        if let HostTextStep::Letters(piece) = &mut bad.steps[0] {
            piece.color = Some([1.2, 0., 0., 1.]);
        }
        assert!(!bad.validate());

        let mut bad = ok.clone();
        bad.steps = vec![
            HostTextStep::Fill {
                rect: Frame { x: 0., y: 0., width: 1., height: 1. },
                color: Some([1., 0., 0., 1.]),
            };
            MAX_STEPS + 1
        ];
        assert!(!bad.validate());

        let mut bad = ok.clone();
        if let HostTextStep::Letters(piece) = &mut bad.steps[0] {
            piece.text = "a".repeat(MAX_PIECE_BYTES + 1);
        }
        assert!(!bad.validate());
    }
}
