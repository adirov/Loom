use super::*;

const WIDEST: usize = 16;

impl Kernel {
    pub fn arity(self) -> usize {
        match self {
            Self::Copy | Self::RemainderMask(_) | Self::Unary(..) | Self::Convert(..) | Self::Slope(_) => 1,
            Self::Binary(..) => 2,
            Self::Select => 3,
            Self::Intrinsic(k, _) => k.arity(),
        }
    }
}

impl Op {
    pub fn reads(&self, frames: &[Frame]) -> impl Iterator<Item = Range<usize>> {
        let one = |at: usize| at..at + 1;
        let wide = |at: usize| at..at + WIDEST;
        let mut fixed = [const { 0..0 }; 3];
        let mut steps: &[Index] = &[];
        match self {
            Self::Eval(kernel, _, args) => {
                for (range, &arg) in fixed.iter_mut().zip(&args[..kernel.arity()]) {
                    *range = one(arg)
                }
            }
            Self::Geometry(k, _, args, _) => {
                for (range, &arg) in fixed.iter_mut().zip(&args[..k.arity()]) {
                    *range = wide(arg)
                }
            }
            Self::Product { a, b, .. } => fixed = [wide(*a), wide(*b), 0..0],
            Self::Gather { base, index, .. } => {
                fixed = [*base..base + (index.last + 1) * index.width, one(index.at), 0..0]
            }
            Self::Sample(_, _, uv, lod) => fixed = [*uv..uv + 2, lod.map_or(0..0, one), 0..0],
            Self::Store(_, src, n) => fixed[0] = *src..src + n,
            Self::Scatter(s) => {
                fixed[0] = wide(s.src);
                steps = &s.steps
            }
            Self::Branch { cond, .. } | Self::Gate { cond, .. } => fixed[0] = one(*cond),
            Self::Call { function, .. } => fixed[0] = frames[*function].first..frames[*function].clear,
            Self::Loop { .. } | Self::Result | Self::Exit | Self::Skip => {}
        }
        fixed.into_iter().chain(steps.iter().map(move |step| one(step.at)))
    }

    pub fn writes(&self) -> Option<Range<usize>> {
        match *self {
            Self::Eval(_, dst, _) => Some(dst..dst + 1),
            Self::Geometry(_, dst, ..) | Self::Product { dst, .. } => Some(dst..dst + WIDEST),
            Self::Gather { dst, index, .. } => Some(dst..dst + index.width),
            Self::Sample(_, dst, ..) => Some(dst..dst + 4),
            Self::Store(dst, _, n) => Some(dst..dst + n),
            _ => None,
        }
    }
}

type Set = Vec<u64>;

fn add(set: &mut Set, registers: Range<usize>) {
    for i in registers {
        if let Some(word) = set.get_mut(i / 64) {
            *word |= 1 << (i % 64)
        }
    }
}

fn remove(set: &mut Set, registers: Range<usize>) {
    for i in registers {
        set[i / 64] &= !(1 << (i % 64))
    }
}

fn join(set: &mut [u64], other: &[u64]) -> bool {
    let mut has_more = false;
    for (word, &more) in set.iter_mut().zip(other) {
        has_more |= more & !*word != 0;
        *word |= more
    }
    has_more
}

#[derive(Clone, Copy)]
pub(super) enum Edge {
    Before(usize),
    After(usize),
    Called(usize),
    Start(usize),
    Exit(usize),
}

pub(super) struct Lives<'a> {
    code: &'a [Op],
    frames: &'a [Frame],
    words: usize,
    sets: Vec<u64>,
    places: [Vec<u32>; 5],
    loops: Vec<Set>,
    exit: Set,
    called: Vec<bool>,
}

impl<'a> Lives<'a> {
    pub fn new(code: &'a [Op], frames: &'a [Frame], registers: usize, is_entry: bool) -> Self {
        let words = registers.div_ceil(64);
        let mut lives = Self {
            code,
            frames,
            words,
            sets: vec![0; words],
            places: [code.len() + 1, code.len() + 1, code.len(), frames.len(), frames.len()].map(|n| vec![0; n]),
            loops: Vec::new(),
            exit: Set::new(),
            called: vec![false; frames.len()],
        };
        for (i, f) in frames.iter().enumerate().rev() {
            let is_last = i + 1 == frames.len();
            if !is_last && !lives.called[i] {
                continue;
            }
            lives.exit = vec![0; words];
            add(&mut lives.exit, f.result..f.result + f.width);
            loop {
                let mut live = lives.exit.clone();
                lives.trace(f.body.clone(), &mut live);
                lives.save(Edge::Start(i), &live);
                if !(is_last && is_entry) || !join(&mut lives.exit, &live) {
                    break;
                }
            }
            lives.save(Edge::Exit(i), &lives.exit.clone());
        }
        lives
    }

    fn place(&self, edge: Edge) -> (usize, usize) {
        match edge {
            Edge::Before(pc) => (0, pc),
            Edge::After(pc) => (1, pc),
            Edge::Called(pc) => (2, pc),
            Edge::Start(function) => (3, function),
            Edge::Exit(function) => (4, function),
        }
    }

    fn save(&mut self, edge: Edge, live: &[u64]) {
        let (kind, i) = self.place(edge);
        let at = &mut self.places[kind][i];
        if *at == 0 {
            *at = (self.sets.len() / self.words) as u32;
            self.sets.extend_from_slice(live);
        } else {
            let start = *at as usize * self.words;
            join(&mut self.sets[start..start + self.words], live);
        }
    }

    pub fn has(&self, edge: Edge, register: usize) -> bool {
        let (kind, i) = self.place(edge);
        match self.places[kind][i] as usize {
            0 => true,
            at => self.sets[at * self.words + register / 64] >> (register % 64) & 1 != 0,
        }
    }

    fn trace(&mut self, range: Range<usize>, live: &mut Set) {
        self.save(Edge::After(range.end), live);
        let mut starts = Vec::new();
        let mut pc = range.start;
        while pc < range.end {
            starts.push(pc);
            pc = match self.code[pc] {
                Op::Branch { end, .. } | Op::Loop { end, .. } => end,
                Op::Gate { skip, .. } => pc + 1 + skip,
                _ => pc + 1,
            };
        }
        for pc in starts.into_iter().rev() {
            let op = &self.code[pc];
            match *op {
                Op::Branch { no, end, .. } => {
                    let mut other = live.clone();
                    self.trace(no..end, &mut other);
                    self.trace(pc + 1..no, live);
                    join(live, &other);
                }
                Op::Gate { skip, .. } => {
                    let mut inner = live.clone();
                    self.trace(pc + 1..pc + 1 + skip, &mut inner);
                    join(live, &inner);
                }
                Op::Loop { at, end, .. } => loop {
                    self.loops.push(live.clone());
                    let mut inner = live.clone();
                    self.trace(pc + 1..end, &mut inner);
                    self.loops.pop();
                    remove(&mut inner, at..at + 1);
                    if !join(live, &inner) {
                        break;
                    }
                },
                Op::Exit | Op::Skip => {
                    if let Some(after) = self.loops.last() {
                        live.clone_from(after)
                    }
                }
                Op::Result => live.clone_from(&self.exit),
                Op::Eval(_, dst, _) => remove(live, dst..dst + 1),
                Op::Store(dst, _, n) => remove(live, dst..dst + n),
                Op::Call { function, dst } => {
                    self.called[function] = true;
                    self.save(Edge::Called(pc), live);
                    remove(live, dst..dst + self.frames[function].width);
                }
                _ => {}
            }
            op.reads(self.frames).for_each(|range| add(live, range));
            if matches!(op, Op::Branch { .. } | Op::Gate { .. } | Op::Loop { .. }) {
                self.save(Edge::Before(pc), live);
            }
        }
    }
}
