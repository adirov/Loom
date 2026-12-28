use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use crate::number::{max, min};
use crate::spread::{BLOCK, Block, Spread};
use crate::types::ChartKind;

const GROUP: usize = 64;

static REVISION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct Series {
    name: String,
    samples: Arc<Samples>,
}

#[derive(Debug)]
pub struct Samples {
    values: Vec<f64>,
    groups: Vec<OnceLock<Vec<Block>>>,
}

impl Samples {
    pub fn new(values: Vec<f64>) -> Self {
        let groups = vec![OnceLock::new(); values.len().div_ceil(GROUP * BLOCK)];
        Self { values, groups }
    }
}

impl From<Arc<Samples>> for Series {
    fn from(samples: Arc<Samples>) -> Self {
        Self { name: String::new(), samples }
    }
}

impl Series {
    pub fn new(name: impl Into<String>, values: Vec<f64>) -> Self {
        Self { name: name.into(), samples: Arc::new(Samples::new(values)) }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn values(&self) -> &[f64] {
        &self.samples.values
    }

    #[inline]
    pub(crate) fn block(&self, index: usize) -> Block {
        let group = index / GROUP;
        let Samples { values, groups } = &*self.samples;
        let blocks = groups[group].get_or_init(|| {
            let start = group * GROUP * BLOCK;
            values[start..values.len().min(start + GROUP * BLOCK)].chunks(BLOCK).map(Block::new).collect()
        });
        blocks[index % GROUP]
    }

    pub(crate) fn is_positive(&self, range: &Range<usize>) -> bool {
        (range.start / BLOCK..range.end.div_ceil(BLOCK)).all(|index| {
            let block = self.block(index);
            !block.has_gaps && block.spread.low >= 0.0
        })
    }

    pub(crate) fn has_positive(&self, range: &Range<usize>) -> bool {
        (range.start / BLOCK..range.end.div_ceil(BLOCK)).any(|index| self.block(index).spread.high > 0.0)
    }

    pub fn min_max(&self, window: Range<usize>) -> Option<(f64, f64)> {
        let values = self.values();
        let end = window.end.min(values.len());
        let mut index = window.start;
        if index >= end {
            return None;
        }
        let mut spread = Spread::EMPTY;
        while index < end {
            let next = end.min((index / BLOCK + 1) * BLOCK);
            spread.add(if next - index == BLOCK {
                self.block(index / BLOCK).spread
            } else {
                Spread::signed(&values[index..next])
            });
            index = next;
        }
        (spread.low.is_finite() && spread.high.is_finite()).then_some((spread.low, spread.high))
    }
}

#[derive(Clone, Debug)]
pub struct ChartData {
    x: Vec<f64>,
    series: Vec<Series>,
    step_interval: f64,
    ascending: bool,
    revision: u64,
}

impl ChartData {
    pub const SERIES_LIMIT: usize = 256;

    pub fn new(x: Vec<f64>, series: Vec<Series>) -> Self {
        let step_interval = if let [first, second, ..] = x[..] {
            let mean = (x[x.len() - 1] - first) / (x.len() - 1) as f64;
            [second - first, mean].into_iter().find(|step| *step > 0.0 && step.is_finite()).unwrap_or(1.0)
        } else {
            1.0
        };
        let ascending = x.first().is_some_and(|x| x.is_finite())
            && x.last().is_some_and(|x| x.is_finite())
            && x.iter().zip(&x[1..]).fold(true, |ascending, (x, next)| ascending & (x <= next));
        Self { x, series, step_interval, ascending, revision: REVISION.fetch_add(1, Ordering::Relaxed) }
    }

    pub fn from_samples(x: Vec<f64>, series: Vec<(String, Vec<f64>)>) -> Self {
        let mut x: Vec<f64> = x.into_iter().map(sample).collect();
        let mut order = None;
        if x.is_empty() {
            let longest = series.iter().take(Self::SERIES_LIMIT).map(|(_, values)| values.len()).max().unwrap_or(0);
            x = (0..longest).map(|index| index as f64).collect();
        } else if x.windows(2).any(|pair| pair[0] > pair[1]) {
            let mut sorted: Vec<usize> = (0..x.len()).collect();
            sorted.sort_by(|a, b| x[*a].partial_cmp(&x[*b]).unwrap_or(std::cmp::Ordering::Equal));
            x = sorted.iter().map(|index| x[*index]).collect();
            order = Some(sorted);
        }
        let align = |mut values: Vec<f64>| match &order {
            Some(order) => order.iter().map(|index| values.get(*index).map_or(0.0, |value| sample(*value))).collect(),
            None => {
                values.resize(x.len(), 0.0);
                values.iter_mut().for_each(|value| *value = sample(*value));
                values
            }
        };
        let series = series
            .into_iter()
            .take(Self::SERIES_LIMIT)
            .map(|(name, values)| Series::new(name, align(values)))
            .collect();
        Self::new(x, series)
    }

    pub fn x(&self) -> &[f64] {
        &self.x
    }

    pub fn series(&self) -> &[Series] {
        &self.series
    }

    pub fn len(&self) -> usize {
        self.x.len()
    }

    pub fn is_empty(&self) -> bool {
        self.x.is_empty() || self.series.is_empty()
    }

    pub fn step_interval(&self) -> f64 {
        self.step_interval
    }

    pub fn x_min(&self) -> f64 {
        self.x.first().copied().unwrap_or(0.0)
    }

    pub fn x_max(&self) -> f64 {
        self.x.last().copied().unwrap_or(0.0)
    }

    pub fn leading_interval(&self, kind: ChartKind) -> f64 {
        kind.leading_interval(self.step_interval)
    }

    pub(crate) fn is_ascending(&self) -> bool {
        self.ascending
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
}

fn sample(value: f64) -> f64 {
    if value.is_finite() { max(-1e100, min(1e100, value)) } else { 0.0 }
}
