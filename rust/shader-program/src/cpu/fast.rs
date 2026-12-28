use super::*;
use crate::{Binary as B, Intrinsic as I, Scalar as S, Unary as U};

const MOST_INLINED: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum FastOp {
    Copy1,
    Copy2,
    Copy3,
    Copy4,
    AddF,
    SubF,
    MulF,
    DivF,
    NegF,
    MinF,
    MaxF,
    ClampF,
    MixF,
    StepF,
    SmoothstepF,
    FmaF,
    SinF,
    CosF,
    SinCosF,
    SqrtF,
    RsqrtF,
    AbsF,
    FloorF,
    FractF,
    ExpF,
    LogF,
    PowF,
    FmodF,
    ModF,
    AddI,
    MulI,
    DivU,
    RemU,
    Dot2,
    Length2,
    Distance2,
    Branch,
    Jump,
    Gate,
    Loop,
    Clear,
    Fallback,
    Eval,
    Sample,
    Return,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Fast {
    op: FastOp,
    dst: u16,
    a: u16,
    b: u16,
    c: u16,
    d: u16,
}

#[inline(always)]
fn least(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

#[inline(always)]
fn most(a: f32, b: f32) -> f32 {
    if b >= a { b } else { a }
}

#[inline(always)]
fn clamp(a: f32, b: f32, c: f32) -> f32 {
    least(most(a, b), c)
}

#[inline(always)]
fn add_f(x: f32, y: f32) -> f32 {
    #[cfg(target_arch = "aarch64")]
    {
        x + y
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        if x.is_nan() { f32::from_bits(x.to_bits() | 0x400000) } else { x + y }
    }
}

#[inline(always)]
fn mul_f(x: f32, y: f32) -> f32 {
    #[cfg(target_arch = "aarch64")]
    {
        x * y
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        if x.is_nan() { f32::from_bits(x.to_bits() | 0x400000) } else { x * y }
    }
}

fn lower_simple(op: &Op, pc: usize) -> Fast {
    let fallback = Fast { op: FastOp::Fallback, dst: 0, a: pc as u16, b: (pc + 1) as u16, c: 0, d: 0 };
    match *op {
        Op::Store(dst, src, 1) => Fast { op: FastOp::Copy1, dst: dst as u16, a: src as u16, b: 0, c: 0, d: 0 },
        Op::Store(dst, src, 2) => Fast { op: FastOp::Copy2, dst: dst as u16, a: src as u16, b: 0, c: 0, d: 0 },
        Op::Store(dst, src, 3) => Fast { op: FastOp::Copy3, dst: dst as u16, a: src as u16, b: 0, c: 0, d: 0 },
        Op::Store(dst, src, 4) => Fast { op: FastOp::Copy4, dst: dst as u16, a: src as u16, b: 0, c: 0, d: 0 },
        Op::Eval(k, dst, [a, b, c]) => {
            let fop = match k {
                Kernel::Copy => FastOp::Copy1,
                Kernel::Unary(U::Negate, S::Float) => FastOp::NegF,
                Kernel::Binary(B::Add, S::Float) => FastOp::AddF,
                Kernel::Binary(B::Subtract, S::Float) => FastOp::SubF,
                Kernel::Binary(B::Multiply, S::Float) => FastOp::MulF,
                Kernel::Binary(B::Divide, S::Float) => FastOp::DivF,
                Kernel::Intrinsic(I::Min, S::Float) => FastOp::MinF,
                Kernel::Intrinsic(I::Max, S::Float) => FastOp::MaxF,
                Kernel::Intrinsic(I::Clamp, S::Float) => FastOp::ClampF,
                Kernel::Intrinsic(I::Mix, S::Float) => FastOp::MixF,
                Kernel::Intrinsic(I::Step, S::Float) => FastOp::StepF,
                Kernel::Intrinsic(I::Smoothstep, S::Float) => FastOp::SmoothstepF,
                Kernel::Intrinsic(I::Fma, S::Float) => FastOp::FmaF,
                Kernel::Intrinsic(I::Sin, S::Float) => FastOp::SinF,
                Kernel::Intrinsic(I::Cos, S::Float) => FastOp::CosF,
                Kernel::Intrinsic(I::Sqrt, S::Float) => FastOp::SqrtF,
                Kernel::Intrinsic(I::Rsqrt, S::Float) => FastOp::RsqrtF,
                Kernel::Intrinsic(I::Abs, S::Float) => FastOp::AbsF,
                Kernel::Intrinsic(I::Floor, S::Float) => FastOp::FloorF,
                Kernel::Intrinsic(I::Fract, S::Float) => FastOp::FractF,
                Kernel::Intrinsic(I::Exp, S::Float) => FastOp::ExpF,
                Kernel::Intrinsic(I::Log, S::Float) => FastOp::LogF,
                Kernel::Intrinsic(I::Pow, S::Float) => FastOp::PowF,
                Kernel::Intrinsic(I::Fmod, S::Float) => FastOp::FmodF,
                Kernel::Intrinsic(I::Mod, S::Float) => FastOp::ModF,
                Kernel::Binary(B::Add, S::Int | S::Uint) => FastOp::AddI,
                Kernel::Binary(B::Multiply, S::Int | S::Uint) => FastOp::MulI,
                Kernel::Binary(B::Divide, S::Uint) => FastOp::DivU,
                Kernel::Binary(B::Remainder, S::Uint) => FastOp::RemU,
                _ => return fallback,
            };
            Fast { op: fop, dst: dst as u16, a: a as u16, b: b as u16, c: c as u16, d: 0 }
        }
        Op::Geometry(I::Dot, dst, [a, b, _], 2) => {
            Fast { op: FastOp::Dot2, dst: dst as u16, a: a as u16, b: (a + 1) as u16, c: b as u16, d: (b + 1) as u16 }
        }
        Op::Geometry(I::Length, dst, [a, _, _], 2) => {
            Fast { op: FastOp::Length2, dst: dst as u16, a: a as u16, b: (a + 1) as u16, c: 0, d: 0 }
        }
        Op::Geometry(I::Distance, dst, [a, b, _], 2) => {
            Fast { op: FastOp::Distance2, dst: dst as u16, a: a as u16, b: (a + 1) as u16, c: b as u16, d: (b + 1) as u16 }
        }
        Op::Result => Fast { op: FastOp::Return, dst: 0, a: 0, b: 0, c: 0, d: 0 },
        _ => fallback,
    }
}

fn input_count(op: FastOp) -> usize {
    match op {
        FastOp::Copy1
        | FastOp::NegF
        | FastOp::SinF
        | FastOp::CosF
        | FastOp::SqrtF
        | FastOp::RsqrtF
        | FastOp::AbsF
        | FastOp::FloorF
        | FastOp::FractF
        | FastOp::ExpF
        | FastOp::LogF => 1,
        FastOp::AddF
        | FastOp::SubF
        | FastOp::MulF
        | FastOp::DivF
        | FastOp::MinF
        | FastOp::MaxF
        | FastOp::StepF
        | FastOp::PowF
        | FastOp::FmodF
        | FastOp::ModF
        | FastOp::AddI
        | FastOp::MulI
        | FastOp::DivU
        | FastOp::RemU
        | FastOp::Length2 => 2,
        FastOp::ClampF | FastOp::MixF | FastOp::SmoothstepF | FastOp::FmaF => 3,
        FastOp::Dot2 | FastOp::Distance2 => 4,
        _ => 0,
    }
}

fn optimize_block(block: &mut Vec<Fast>, num_regs: usize, live_out_result: Option<Range<usize>>) {
    let mut expanded = Vec::with_capacity(block.len() + 8);
    let mut alias: Vec<u16> = (0..num_regs as u16).collect();
    let invalidate = |alias: &mut [u16], target: u16| {
        for slot in alias.iter_mut() {
            if *slot == target {
                *slot = u16::MAX;
            }
        }
        for (idx, slot) in alias.iter_mut().enumerate() {
            if *slot == u16::MAX {
                *slot = idx as u16;
            }
        }
    };
    for &step in block.iter() {
        match step.op {
            FastOp::Copy1 | FastOp::Copy2 | FastOp::Copy3 | FastOp::Copy4 => {
                let n = match step.op {
                    FastOp::Copy1 => 1,
                    FastOp::Copy2 => 2,
                    FastOp::Copy3 => 3,
                    _ => 4,
                };
                let mut srcs = [0u16; 4];
                for k in 0..n {
                    srcs[k] = alias[(step.a as usize) + k];
                }
                if (1..n).any(|k| (step.dst..step.dst + k as u16).contains(&srcs[k])) {
                    srcs = std::array::from_fn(|k| step.a + k as u16);
                }
                for k in 0..n {
                    let dst = step.dst + k as u16;
                    let src = srcs[k];
                    if dst != src {
                        expanded.push(Fast { op: FastOp::Copy1, dst, a: src, b: 0, c: 0, d: 0 });
                    }
                    invalidate(&mut alias, dst);
                    alias[dst as usize] = src;
                }
            }
            FastOp::Fallback => {
                expanded.push(step);
                for (i, slot) in alias.iter_mut().enumerate() {
                    *slot = i as u16;
                }
            }
            _ => {
                let mut s = step;
                let n = input_count(s.op);
                if n >= 1 {
                    s.a = alias[s.a as usize];
                }
                if n >= 2 {
                    s.b = alias[s.b as usize];
                }
                if n >= 3 {
                    s.c = alias[s.c as usize];
                }
                if n >= 4 {
                    s.d = alias[s.d as usize];
                }
                if n > 0 {
                    invalidate(&mut alias, s.dst);
                    alias[s.dst as usize] = s.dst;
                }
                expanded.push(s);
            }
        }
    }

    let mut live = vec![live_out_result.is_none(); num_regs];
    if let Some(ref res) = live_out_result {
        for r in res.clone() {
            live[r] = true;
        }
    }
    let mut kept = Vec::with_capacity(expanded.len());
    for &step in expanded.iter().rev() {
        if step.op == FastOp::Fallback {
            live.fill(true);
            kept.push(step);
            continue;
        }
        if step.op == FastOp::Return {
            kept.push(step);
            continue;
        }
        let n = input_count(step.op);
        if n > 0 {
            if !live[step.dst as usize] {
                continue;
            }
            live[step.dst as usize] = false;
            if n >= 1 {
                live[step.a as usize] = true;
            }
            if n >= 2 {
                live[step.b as usize] = true;
            }
            if n >= 3 {
                live[step.c as usize] = true;
            }
            if n >= 4 {
                live[step.d as usize] = true;
            }
            kept.push(step);
        } else {
            kept.push(step);
        }
    }
    kept.reverse();

    let mut out = if let Some(ref res) = live_out_result {
        let mut use_count = vec![0u32; num_regs];
        for r in res.clone() {
            use_count[r] += 1;
        }
        for &step in &kept {
            let n = input_count(step.op);
            if n >= 1 {
                use_count[step.a as usize] += 1;
            }
            if n >= 2 {
                use_count[step.b as usize] += 1;
            }
            if n >= 3 {
                use_count[step.c as usize] += 1;
            }
            if n >= 4 {
                use_count[step.d as usize] += 1;
            }
        }
        let mut out: Vec<Fast> = Vec::with_capacity(kept.len());
        let last_fallback = kept.iter().rposition(|step| step.op == FastOp::Fallback);
        for (at, step) in kept.into_iter().enumerate() {
            if step.op == FastOp::Copy1
                && last_fallback.is_none_or(|fallback| fallback < at)
                && use_count[step.a as usize] == 1
                && !res.contains(&(step.a as usize))
            {
                let mut fused_copy = false;
                let min_k = out.len().saturating_sub(4);
                for k in (min_k..out.len()).rev() {
                    let prev = out[k];
                    let n = input_count(prev.op);
                    if n == 0 {
                        break;
                    }
                    let reads_dst = (n >= 1 && prev.a == step.dst)
                        || (n >= 2 && prev.b == step.dst)
                        || (n >= 3 && prev.c == step.dst)
                        || (n >= 4 && prev.d == step.dst);
                    if prev.dst == step.a {
                        if !reads_dst {
                            out[k].dst = step.dst;
                            fused_copy = true;
                        }
                        break;
                    }
                    if prev.dst == step.dst || reads_dst {
                        break;
                    }
                }
                if fused_copy {
                    continue;
                }
            }
            out.push(step);
        }
        out
    } else {
        kept
    };

    let mut fused = Vec::with_capacity(out.len());
    let mut i = 0;
    while i < out.len() {
        if i + 1 < out.len()
            && out[i].op == FastOp::SinF
            && out[i + 1].op == FastOp::CosF
            && out[i].a == out[i + 1].a
            && out[i].dst != out[i].a
            && out[i].dst != out[i + 1].dst
        {
            fused.push(Fast {
                op: FastOp::SinCosF,
                dst: out[i].dst,
                a: out[i].a,
                b: out[i + 1].dst,
                c: 0,
                d: 0,
            });
            i += 2;
            continue;
        }
        fused.push(out[i]);
        i += 1;
    }
    out = fused;
    *block = out;
}

fn returns_from_inside(body: &[Op], start: usize) -> bool {
    body.iter().enumerate().any(|(i, op)| {
        matches!(*op, Op::Branch { end, .. } | Op::Loop { end, .. }
            if body[i..end - start].iter().any(|op| matches!(op, Op::Result)))
    })
}

fn leaves(op: &Op) -> bool {
    matches!(op, Op::Result | Op::Exit | Op::Skip)
}

fn flush(block: &mut Vec<Fast>, num_regs: usize, out: &mut Vec<Fast>) {
    if !block.is_empty() {
        optimize_block(block, num_regs, None);
        out.append(block);
    }
}

fn is_plain(code: &[Op], f: &Frame) -> bool {
    match &code[f.body.clone()] {
        [body @ .., Op::Result] => !body.iter().any(leaves),
        _ => false,
    }
}

fn compile_range(
    code: &[Op],
    frames: &[Frame],
    range: Range<usize>,
    num_regs: usize,
    result: Range<usize>,
    out: &mut Vec<Fast>,
) -> bool {
    let mut pc = range.start;
    let mut block = Vec::new();
    while pc < range.end {
        match code[pc] {
            Op::Exit | Op::Skip => return false,
            Op::Gate { cond, yes, skip } => {
                flush(&mut block, num_regs, out);
                let gate = out.len();
                out.push(Fast { op: FastOp::Gate, dst: 0, a: cond as u16, b: yes as u16, c: 0, d: 0 });
                if !compile_range(code, frames, pc + 1..pc + 1 + skip, num_regs, result.clone(), out) {
                    return false;
                }
                out[gate].dst = out.len() as u16;
                pc += 1 + skip;
            }
            Op::Loop { end, .. } if !code[pc + 1..end].iter().any(leaves) => {
                flush(&mut block, num_regs, out);
                let start = out.len();
                out.push(Fast { op: FastOp::Loop, dst: 0, a: pc as u16, b: 0, c: 0, d: 0 });
                if !compile_range(code, frames, pc + 1..end, num_regs, result.clone(), out) {
                    return false;
                }
                out[start].dst = out.len() as u16;
                pc = end;
            }
            Op::Call { function, dst } if is_plain(code, &frames[function]) && out.len() < MOST_INLINED => {
                let f = &frames[function];
                flush(&mut block, num_regs, out);
                let end = (f.result + f.width) as u16;
                out.push(Fast { op: FastOp::Clear, dst: f.clear as u16, a: end, b: 0, c: 0, d: 0 });
                if !compile_range(code, frames, f.body.start..f.body.end - 1, num_regs, result.clone(), out) {
                    return false;
                }
                block.extend((0..f.width).map(|k| lower_simple(&Op::Store(dst + k, f.result + k, 1), pc)));
                pc += 1;
            }
            Op::Loop { end, .. } => {
                flush(&mut block, num_regs, out);
                out.push(Fast { op: FastOp::Fallback, dst: 0, a: pc as u16, b: end as u16, c: 0, d: 0 });
                pc = end;
            }
            Op::Branch { end, .. } if returns_from_inside(&code[pc + 1..end], pc + 1) => {
                flush(&mut block, num_regs, out);
                out.push(Fast { op: FastOp::Fallback, dst: 0, a: pc as u16, b: end as u16, c: 0, d: 0 });
                pc = end;
            }
            Op::Branch { cond, no, end } => {
                flush(&mut block, num_regs, out);
                let branch_pos = out.len();
                out.push(Fast { op: FastOp::Branch, dst: end as u16, a: cond as u16, b: 0, c: 0, d: pc as u16 });
                if !compile_range(code, frames, (pc + 1)..no, num_regs, result.clone(), out) {
                    return false;
                }
                let jump_pos = if no < end {
                    let p = out.len();
                    out.push(Fast { op: FastOp::Jump, dst: 0, a: 0, b: 0, c: 0, d: 0 });
                    Some(p)
                } else {
                    None
                };
                let no_fast = out.len();
                if !compile_range(code, frames, no..end, num_regs, result.clone(), out) {
                    return false;
                }
                let end_fast = out.len();
                if end_fast > u16::MAX as usize {
                    return false;
                }
                out[branch_pos].b = no_fast as u16;
                out[branch_pos].c = end_fast as u16;
                if let Some(jp) = jump_pos {
                    out[jp].dst = end_fast as u16;
                }
                pc = end;
            }
            Op::Result => {
                block.push(Fast { op: FastOp::Return, dst: 0, a: 0, b: 0, c: 0, d: 0 });
                optimize_block(&mut block, num_regs, Some(result.clone()));
                out.extend_from_slice(&block);
                block.clear();
                pc += 1;
            }
            ref op => {
                block.push(lower_simple(op, pc));
                pc += 1;
            }
        }
    }
    flush(&mut block, num_regs, out);
    out.len() <= u16::MAX as usize
}

pub(super) fn compile(code: &[Op], frames: &[Frame], num_regs: usize) -> Option<Arc<[Fast]>> {
    let entry = frames.last()?;
    if num_regs > u16::MAX as usize || code.len() > u16::MAX as usize || entry.body.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(entry.body.len());
    if !compile_range(code, frames, entry.body.clone(), num_regs, entry.result..entry.result + entry.width, &mut out) {
        return None;
    }
    for step in &mut out {
        if step.op == FastOp::Fallback {
            match code[step.a as usize] {
                Op::Sample(..) => step.op = FastOp::Sample,
                Op::Eval(..) => step.op = FastOp::Eval,
                _ => {}
            }
        }
    }
    Some(out.into())
}

#[cold]
#[inline(never)]
fn run_fallback<const N: usize>(
    code: &[Op],
    range: Range<usize>,
    entry_end: usize,
    frames: &[Frame],
    r: &mut [Lanes<N>],
    flow: &mut Flow,
    sample: &mut Sampler<'_>,
) -> bool {
    let active = flow.active;
    let after = range.end;
    run(code, code, range, frames, r, flow, sample);
    if flow.active == active {
        return true;
    }
    if flow.active != 0 && after < entry_end {
        run(code, code, after..entry_end, frames, r, flow, sample);
    }
    false
}

#[inline(never)]
pub(super) fn run_fast<const N: usize>(
    fast: &[Fast],
    range: Range<usize>,
    code: &[Op],
    frames: &[Frame],
    r: &mut [Lanes<N>],
    flow: &mut Flow,
    sample: &mut Sampler<'_>,
) {
    let active = flow.active;
    let entry_end = frames[frames.len() - 1].body.end;
    let mut pc = range.start;
    while pc < range.end {
        let s = fast[pc];
        pc += 1;
        let dst = s.dst as usize;
        let a = s.a as usize;
        let b = s.b as usize;
        let c = s.c as usize;
        match s.op {
            FastOp::Copy1 => r[dst] = r[a],
            FastOp::Copy2 => {
                let v = [r[a], r[a + 1]];
                r[dst] = v[0];
                r[dst + 1] = v[1];
            }
            FastOp::Copy3 => {
                let v = [r[a], r[a + 1], r[a + 2]];
                r[dst] = v[0];
                r[dst + 1] = v[1];
                r[dst + 2] = v[2];
            }
            FastOp::Copy4 => {
                let v = [r[a], r[a + 1], r[a + 2], r[a + 3]];
                r[dst] = v[0];
                r[dst + 1] = v[1];
                r[dst + 2] = v[2];
                r[dst + 3] = v[3];
            }
            FastOp::AddF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| add_f(x[i], y[i]));
            }
            FastOp::SubF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| x[i] - y[i]);
            }
            FastOp::MulF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| mul_f(x[i], y[i]));
            }
            FastOp::DivF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| x[i] / y[i]);
            }
            FastOp::NegF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| -x[i]);
            }
            FastOp::MinF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| least(x[i], y[i]));
            }
            FastOp::MaxF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| most(x[i], y[i]));
            }
            FastOp::ClampF => {
                let (x, y, z) = (r[a], r[b], r[c]);
                r[dst] = std::array::from_fn(|i| clamp(x[i], y[i], z[i]));
            }
            FastOp::MixF => {
                let (x, y, z) = (r[a], r[b], r[c]);
                r[dst] = std::array::from_fn(|i| x[i] + (y[i] - x[i]) * z[i]);
            }
            FastOp::StepF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| if y[i] < x[i] { 0. } else { 1. });
            }
            FastOp::SmoothstepF => {
                let (x, y, z) = (r[a], r[b], r[c]);
                r[dst] = std::array::from_fn(|i| {
                    let t = clamp((z[i] - x[i]) / (y[i] - x[i]), 0., 1.);
                    t * t * (3. - 2. * t)
                });
            }
            FastOp::FmaF => {
                let (x, y, z) = (r[a], r[b], r[c]);
                r[dst] = std::array::from_fn(|i| x[i] * y[i] + z[i]);
            }
            FastOp::SinF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i].sin());
            }
            FastOp::CosF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i].cos());
            }
            FastOp::SinCosF => {
                let x = r[a];
                let mut sv = [0.0f32; N];
                let mut cv = [0.0f32; N];
                for i in 0..N {
                    let (sv_i, cv_i) = x[i].sin_cos();
                    sv[i] = sv_i;
                    cv[i] = cv_i;
                }
                r[dst] = sv;
                r[b] = cv;
            }
            FastOp::SqrtF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i].sqrt());
            }
            FastOp::RsqrtF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| 1. / x[i].sqrt());
            }
            FastOp::AbsF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i].abs());
            }
            FastOp::FloorF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| math::floor(x[i]));
            }
            FastOp::FractF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i] - math::floor(x[i]));
            }
            FastOp::ExpF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i].exp());
            }
            FastOp::LogF => {
                let x = r[a];
                r[dst] = std::array::from_fn(|i| x[i].ln());
            }
            FastOp::PowF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| x[i].powf(y[i]));
            }
            FastOp::FmodF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| x[i] - y[i] * (x[i] / y[i]).trunc());
            }
            FastOp::ModF => {
                let (x, y) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| x[i] - y[i] * math::floor(x[i] / y[i]));
            }
            FastOp::AddI => {
                let (x, y) = (r[a].map(f32::to_bits), r[b].map(f32::to_bits));
                r[dst] = std::array::from_fn(|i| f32::from_bits(x[i].wrapping_add(y[i])));
            }
            FastOp::MulI => {
                let (x, y) = (r[a].map(f32::to_bits), r[b].map(f32::to_bits));
                r[dst] = std::array::from_fn(|i| f32::from_bits(x[i].wrapping_mul(y[i])));
            }
            FastOp::DivU => {
                let (x, y) = (r[a].map(f32::to_bits), r[b].map(f32::to_bits));
                r[dst] = std::array::from_fn(|i| f32::from_bits(x[i].checked_div(y[i]).unwrap_or(x[i])));
            }
            FastOp::RemU => {
                let (x, y) = (r[a].map(f32::to_bits), r[b].map(f32::to_bits));
                r[dst] = std::array::from_fn(|i| f32::from_bits(x[i].checked_rem(y[i]).unwrap_or(0)));
            }
            FastOp::Dot2 => {
                let (ax, ay, bx, by) = (r[a], r[b], r[c], r[s.d as usize]);
                r[dst] = std::array::from_fn(|i| (0. + ax[i] * bx[i]) + ay[i] * by[i]);
            }
            FastOp::Length2 => {
                let (ax, ay) = (r[a], r[b]);
                r[dst] = std::array::from_fn(|i| ((0. + ax[i] * ax[i]) + ay[i] * ay[i]).sqrt());
            }
            FastOp::Distance2 => {
                let (ax, ay, bx, by) = (r[a], r[b], r[c], r[s.d as usize]);
                r[dst] = std::array::from_fn(|i| {
                    let dx = ax[i] - bx[i];
                    let dy = ay[i] - by[i];
                    ((0. + dx * dx) + dy * dy).sqrt()
                });
            }
            FastOp::Branch => {
                let bits = flags(r[a]) & active;
                if bits == 0 {
                    pc = b;
                } else if bits != active {
                    if !run_fallback(code, (s.d as usize)..dst, entry_end, frames, r, flow, sample) {
                        return;
                    }
                    pc = c;
                }
            }
            FastOp::Jump => pc = dst,
            FastOp::Gate => {
                let taken = active & flags(r[a]);
                if if b != 0 { taken == 0 } else { taken == active } {
                    pc = dst
                }
            }
            FastOp::Loop => {
                if let Op::Loop { at, start, count, step, .. } = code[a] {
                    for k in 0..count {
                        let value = start.wrapping_add((k as i32).wrapping_mul(step));
                        r[at] = [f32::from_bits(value as u32); N];
                        run_fast(fast, pc..dst, code, frames, r, flow, sample);
                    }
                }
                pc = dst
            }
            FastOp::Clear => r[dst..a].fill([0.; N]),
            FastOp::Eval => {
                if let Op::Eval(k, dst, args) = code[a] {
                    k.run(r, dst, args);
                    if active != u32::MAX >> (32 - N) {
                        k.masked(r, dst, args, active)
                    }
                }
            }
            FastOp::Fallback => {
                if !run_fallback(code, a..b, entry_end, frames, r, flow, sample) {
                    return;
                }
            }
            FastOp::Sample => {
                if let Op::Sample(tex, dst, uv, lod) = code[a] {
                    read_texture(r, (tex, dst, uv, lod), active, sample)
                }
            }
            FastOp::Return => return,
        }
    }
}
