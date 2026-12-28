use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

impl Op {
    fn visit(&mut self, mut reg: impl FnMut(&mut usize)) {
        match self {
            Self::Eval(kernel, dst, args) => {
                reg(dst);
                for arg in &mut args[..kernel.arity()] {
                    reg(arg)
                }
            }
            Self::Geometry(k, dst, args, _) => {
                reg(dst);
                for arg in &mut args[..k.arity()] {
                    reg(arg)
                }
            }
            Self::Product { dst, a, b, .. } => {
                reg(dst);
                reg(a);
                reg(b)
            }
            Self::Gather { dst, base, index } => {
                reg(dst);
                reg(base);
                reg(&mut index.at)
            }
            Self::Sample(_, dst, uv, lod) => {
                reg(dst);
                reg(uv);
                if let Some(at) = lod {
                    reg(at)
                }
            }
            Self::Store(dst, src, _) => {
                reg(dst);
                reg(src)
            }
            Self::Scatter(s) => {
                reg(&mut s.dst);
                reg(&mut s.src);
                for i in &mut s.steps {
                    reg(&mut i.at)
                }
            }
            Self::Branch { cond, .. } | Self::Gate { cond, .. } => reg(cond),
            Self::Loop { at, .. } => reg(at),
            Self::Call { dst, .. } => reg(dst),
            Self::Result | Self::Exit | Self::Skip => {}
        }
    }
}

pub(super) fn pack(
    widths: &[usize],
    values: &mut Vec<f32>,
    (prepare, settled): (&mut [Op], usize),
    code: &mut [Op],
    frames: &mut [Frame],
    (inputs, zero): (&mut [Option<usize>], Option<usize>),
    arguments: &mut [Option<usize>],
) {
    let mut owners = vec![0; values.len()];
    let mut fixed = vec![false; values.len()];
    let mut at = 0;
    for &width in widths {
        owners[at..at + width].fill(at);
        at += width;
    }
    if let Some(at) = zero {
        fixed[at] = true
    }
    for &i in inputs.iter().chain(arguments.iter()).flatten() {
        fixed[i] = true
    }
    for f in frames.iter() {
        for &i in &f.locals {
            fixed[i] = true
        }
        fixed[f.result] = true;
    }
    let mut first = vec![usize::MAX; values.len()];
    let mut last = vec![0; values.len()];
    for (pc, op) in prepare.iter_mut().chain(code.iter_mut()).enumerate() {
        if let Op::Sample(_, dst, ..) = op {
            fixed[*dst] = true;
        }
        op.visit(|i| {
            let group = owners[*i];
            first[group] = first[group].min(pc);
            last[group] = pc;
        })
    }
    let mut remap = vec![0; values.len()];
    let mut packed = Vec::new();
    let mut ranges = Vec::new();
    at = 0;
    for &width in widths {
        let start = first[at];
        let end = last[at];
        if start != usize::MAX || fixed[at] {
            if fixed[at]
                || width > 16
                || start < settled && end >= settled
                || start < prepare.len() && end >= prepare.len()
                || values[at].to_bits() != 0
                || start == usize::MAX
            {
                for i in at..at + width {
                    remap[i] = packed.len();
                    packed.push(values[i])
                }
            } else {
                ranges.push((start, end, at, width))
            }
        }
        at += width;
    }
    ranges.sort_unstable();
    let mut live: BinaryHeap<Reverse<(usize, usize, usize)>> = BinaryHeap::new();
    let mut available: [Vec<usize>; 17] = std::array::from_fn(|_| vec![]);
    let mut frame = 0;
    let mut boundary = prepare.len();
    for (start, end, at, width) in ranges {
        while start >= boundary && frame < frames.len() {
            live.clear();
            for free in &mut available {
                free.clear()
            }
            boundary = prepare.len() + frames[frame].body.end;
            frame += 1;
        }
        while let Some(&Reverse((until, base, n))) = live.peek() {
            if until >= start {
                break;
            }
            available[n].push(base);
            live.pop();
        }
        let base = available[width].pop().unwrap_or_else(|| {
            let base = packed.len();
            packed.resize(base + width, 0.);
            base
        });
        for i in 0..width {
            remap[at + i] = base + i
        }
        live.push(Reverse((end, base, width)));
    }
    for op in prepare.iter_mut().chain(code) {
        op.visit(|i| *i = remap[*i])
    }
    for f in frames {
        f.first = f.locals.first().map_or(remap[f.clear], |&at| remap[at]);
        f.locals = vec![];
        f.zero = zero.map(|at| remap[at]);
        f.result = remap[f.result];
        f.clear = remap[f.clear];
    }
    for i in inputs.iter_mut().chain(arguments).flatten() {
        *i = remap[*i]
    }
    *values = packed;
}
