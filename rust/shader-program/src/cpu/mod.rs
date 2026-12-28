mod placed;
pub use placed::{Coverage, PlacedLayer, Placement, Quad, Target};
mod build;
mod fast;
mod lives;
mod math;
mod pack;
mod settled;
use crate::*;
use math::Kernel;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

type Lanes<const N: usize> = [f32; N];
pub type Sampler<'a> = dyn FnMut(Image, [f32; 2], Detail) -> [f32; 4] + 'a;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detail {
    Level(f32),
    Step { across: [f32; 2], down: [f32; 2] },
}

impl Detail {
    #[inline]
    fn between<const N: usize>(uv: [&Lanes<N>; 2], lane: usize) -> Self {
        if N % 4 != 0 {
            return Self::Step { across: [0.; 2], down: [0.; 2] };
        }
        let (half, column) = (N / 2, lane % (N / 2));
        Self::Step { across: uv.map(|v| v[lane | 1] - v[lane & !1]), down: uv.map(|v| v[column + half] - v[column]) }
    }
}

#[derive(Clone, Copy, Debug)]
struct Index {
    at: usize,
    last: usize,
    width: usize,
    unsigned: bool,
}
impl Index {
    #[inline]
    fn offset(self, x: f32) -> usize {
        let k = x.to_bits();
        let i = if self.unsigned { k } else { (k as i32).max(0) as u32 };
        (i as usize).min(self.last) * self.width
    }
}

#[derive(Clone, Debug)]
struct Assignment {
    dst: usize,
    src: usize,
    steps: Vec<Index>,
    map: Vec<u8>,
}

#[derive(Clone, Debug)]
enum Op {
    Eval(Kernel, usize, [usize; 3]),
    Product { dst: usize, a: usize, b: usize, size: usize, rows: usize, cols: usize },
    Geometry(Intrinsic, usize, [usize; 3], usize),
    Gather { dst: usize, base: usize, index: Index },
    Sample(Image, usize, usize, Option<usize>),
    Store(usize, usize, usize),
    Scatter(Box<Assignment>),
    Branch { cond: usize, no: usize, end: usize },
    Loop { at: usize, start: i32, count: usize, step: i32, end: usize, price: u64 },
    Gate { cond: usize, yes: bool, skip: usize },
    Call { function: usize, dst: usize },
    Result,
    Exit,
    Skip,
}

#[derive(Clone, Debug)]
struct Frame {
    locals: Vec<usize>,
    first: usize,
    clear: usize,
    zero: Option<usize>,
    result: usize,
    width: usize,
    body: Range<usize>,
    depth: usize,
    cost: f64,
    fast: OnceLock<Option<Arc<[fast::Fast]>>>,
    is_apart: bool,
}

#[derive(Clone, Debug)]
pub struct Machine<const N: usize = 8> {
    kind: Kind,
    code: Arc<[Op]>,
    fast: Option<Arc<[fast::Fast]>>,
    prepare: Arc<[Op]>,
    frames: Arc<[Frame]>,
    registers: Vec<Lanes<N>>,
    inputs: [Option<usize>; Input::ALL.len()],
    arguments: [Option<usize>; 8],
    dirty: bool,
    prepared_mask: u32,
    settled: bool,
    slopes: bool,
    settled_spared: u64,
    prepared_spared: u64,
    spared: u64,
}

#[derive(Clone, Copy, Default)]
struct Flow {
    started: u32,
    active: u32,
    skipped: u32,
    left: u32,
    spared: u64,
}

impl Flow {
    fn new(active: u32) -> Self {
        Self { started: active, active, ..Self::default() }
    }

    fn nested(self) -> Self {
        Self { started: self.started, active: self.active, ..Self::default() }
    }

    fn store_mask<const N: usize>(self) -> u32 {
        if self.active == self.started { u32::MAX >> (32 - N) } else { self.active }
    }
}

impl<const N: usize> Machine<N> {
    pub const MAX_REGISTERS: usize = 262_144;
    pub const MAX_LEVELS: usize = 256;

    pub fn new(program: &Program) -> Result<Self> {
        Self::compiled(program, &[])
    }
    fn compiled(program: &Program, prices: &[u64]) -> Result<Self> {
        if !(1..=32).contains(&N) {
            return Err("expected 1 to 32 shader lanes".into());
        }
        program.validate()?;
        build::compile(program, prices)
    }
    pub fn without_steps(program: &Program) -> Result<Self> {
        let mut machine = Self::new(program)?;
        machine.settled = settled::is_settled(program);
        Ok(machine)
    }
    pub fn with_slopes(program: &Program) -> Result<Self> {
        Self::with_priced_loops(program, &[])
    }
    pub fn with_priced_loops(program: &Program, prices: &[u64]) -> Result<Self> {
        if N % 4 != 0 {
            return Err("expected two rows of an even number of shader lanes".into());
        }
        let mut machine = Self::compiled(program, prices)?;
        for code in [&mut machine.code, &mut machine.prepare] {
            for op in Arc::make_mut(code) {
                if let Op::Eval(kernel, ..) = op
                    && let Kernel::Intrinsic(k @ (Intrinsic::Fwidth | Intrinsic::Dfdx | Intrinsic::Dfdy), _) = *kernel
                {
                    *kernel = Kernel::Slope(k);
                    machine.slopes = true;
                    machine.settled = false;
                }
            }
        }
        if machine.slopes {
            for frame in Arc::make_mut(&mut machine.frames) {
                frame.is_apart = false;
            }
        }
        Ok(machine)
    }
    pub fn with_lanes<const M: usize>(&self) -> Machine<M> {
        Machine {
            kind: self.kind,
            code: Arc::clone(&self.code),
            fast: self.fast.clone(),
            prepare: Arc::clone(&self.prepare),
            frames: Arc::clone(&self.frames),
            registers: self.registers.iter().map(|lanes| [lanes[0]; M]).collect(),
            inputs: self.inputs,
            arguments: self.arguments,
            dirty: true,
            prepared_mask: 0,
            settled: self.settled,
            slopes: self.slopes,
            settled_spared: self.settled_spared,
            prepared_spared: 0,
            spared: 0,
        }
    }
    pub fn spared(&self) -> u64 {
        self.spared
    }
    pub fn has_slopes(&self) -> bool {
        self.slopes
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn cost(&self) -> f64 {
        self.entry().cost
    }
    pub fn register_bytes(&self) -> usize {
        self.registers.len() * size_of::<Lanes<N>>()
    }
    fn entry(&self) -> &Frame {
        &self.frames[self.frames.len() - 1]
    }
    pub fn uses(&self, i: Input) -> bool {
        self.inputs[i as usize].is_some()
    }
    pub fn set(&mut self, i: Input, values: &[f32]) {
        if let Some(at) = self.inputs[i as usize] {
            for (k, &x) in values.iter().take(i.ty().components()).enumerate() {
                self.registers[at + k] = [x; N]
            }
            self.dirty |= !varying(i)
        }
    }
    pub fn set_lanes(&mut self, i: Input, values: &[Lanes<N>]) {
        if let Some(at) = self.inputs[i as usize] {
            let n = values.len().min(i.ty().components());
            self.registers[at..at + n].copy_from_slice(&values[..n]);
            let count = i.ty().components().min(4);
            if n < count {
                self.registers[at + n..at + count].fill([0.; N]);
            }
            self.dirty |= !varying(i);
        }
    }
    pub fn set_fours(&mut self, i: Input, values: &[[f32; 4]]) {
        if let Some(at) = self.inputs[i as usize] {
            for (lanes, v) in self.registers[at..at + i.ty().components()].iter_mut().zip(values) {
                for four in lanes.as_chunks_mut().0 {
                    *four = *v
                }
            }
            self.dirty |= !varying(i)
        }
    }
    pub fn set_argument(&mut self, i: usize, value: [f32; 4]) {
        if let Some(&Some(at)) = self.arguments.get(i) {
            for (k, x) in value.into_iter().enumerate() {
                self.registers[at + k] = [x; N]
            }
            self.dirty = true;
        }
    }
    fn execute(&mut self, mask: u32, sampler: &mut Sampler<'_>) {
        let full = u32::MAX >> (32 - N);
        let active = mask & full;
        if active == 0 {
            return;
        }
        let lanes = if self.settled { full } else { active };
        if self.dirty || self.prepared_mask != lanes {
            let mut flow = Flow { spared: self.settled_spared, ..Flow::new(lanes) };
            run(&self.prepare, &self.code, 0..self.prepare.len(), &self.frames, &mut self.registers, &mut flow, sampler);
            self.dirty = false;
            self.prepared_mask = lanes;
            self.prepared_spared = flow.spared;
        }
        let body = self.entry().body.clone();
        let mut flow = Flow::new(active);
        match &self.fast {
            Some(fast) if lanes == full => {
                fast::run_fast(fast, 0..fast.len(), &self.code, &self.frames, &mut self.registers, &mut flow, sampler)
            }
            _ => run(&self.code, &self.code, body, &self.frames, &mut self.registers, &mut flow, sampler),
        }
        self.spared += self.prepared_spared + flow.spared;
    }
    pub fn run_with(&mut self, mask: u32, sampler: &mut Sampler<'_>) -> [Lanes<N>; 4] {
        self.execute(mask, sampler);
        let result = self.entry().result;
        std::array::from_fn(|i| if i >= self.entry().width { [0.; N] } else { self.registers[result + i] })
    }
    pub fn run(&mut self, mask: u32) -> [Lanes<N>; 4] {
        self.run_with(mask, &mut |_, _, _| [0.; 4])
    }
    pub fn place(&mut self) -> Option<[f32; 16]> {
        if self.kind != Kind::Place {
            return None;
        }
        self.execute(1, &mut |_, _, _| [0.; 4]);
        Some(std::array::from_fn(|i| self.registers[self.entry().result + i][0]))
    }
    fn places(&mut self, range: Range<usize>) -> [[f32; 16]; N] {
        if !self.settled {
            let mut places = [[0.; 16]; N];
            for (place, index) in places.iter_mut().zip(range) {
                self.set(Input::InstanceIndex, &[index as f32]);
                *place = self.place().unwrap_or_default();
            }
            return places;
        }
        self.set_lanes(Input::InstanceIndex, &[std::array::from_fn(|i| (range.start + i) as f32)]);
        self.execute(u32::MAX, &mut |_, _, _| [0.; 4]);
        let result = self.entry().result;
        std::array::from_fn(|i| std::array::from_fn(|k| self.registers[result + k][i]))
    }
    pub fn row(&mut self, x: f32, y: f32, step: f32, out: &mut [[f32; 4]], sampler: &mut Sampler<'_>) {
        for (j, chunk) in out.chunks_mut(N).enumerate() {
            let px = std::array::from_fn(|i| x + (j * N + i) as f32 * step);
            self.set_lanes(Input::Position, &[px, [y; N]]);
            let v = self.run_with(u32::MAX >> (32 - chunk.len()), sampler);
            for (i, pixel) in chunk.iter_mut().enumerate() {
                *pixel = [v[0][i], v[1][i], v[2][i], v[3][i]]
            }
        }
    }
}

fn varying(i: Input) -> bool {
    matches!(
        i,
        Input::Position
            | Input::Color
            | Input::InstanceUv
            | Input::InstanceCellUv
            | Input::SurfaceWorld
            | Input::SurfaceNormal
            | Input::SurfaceColor
            | Input::SurfaceView
            | Input::SurfaceScreen
            | Input::SurfaceLocal
            | Input::SurfaceLocalNormal
            | Input::SurfaceLocalView
    )
}

#[inline]
fn flags<const N: usize>(x: Lanes<N>) -> u32 {
    let mut bits = 0;
    for (i, v) in x.into_iter().enumerate() {
        bits |= ((v != 0.) as u32) << i
    }
    bits
}
#[inline]
fn store<const N: usize>(r: &mut [Lanes<N>], dst: usize, src: usize, n: usize, mask: u32) {
    if mask == u32::MAX >> (32 - N) {
        match n {
            1 => r[dst] = r[src],
            2 => {
                let v = [r[src], r[src + 1]];
                r[dst..dst + 2].copy_from_slice(&v)
            }
            _ => r.copy_within(src..src + n, dst),
        }
    } else {
        for k in 0..n {
            let v = r[src + k];
            for (i, x) in v.into_iter().enumerate() {
                if mask & (1 << i) != 0 {
                    r[dst + k][i] = x
                }
            }
        }
    }
}

fn read_texture<const N: usize>(
    r: &mut [Lanes<N>],
    (tex, dst, uv, lod): (Image, usize, usize, Option<usize>),
    mut mask: u32,
    sample: &mut Sampler<'_>,
) {
    let (x, y, level) = (r[uv], r[uv + 1], lod.map(|at| r[at]));
    while mask != 0 {
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        let detail = level.map_or_else(|| Detail::between([&x, &y], i), |level| Detail::Level(level[i]));
        let v = sample(tex, [x[i], y[i]], detail);
        for (j, x) in v.into_iter().enumerate() {
            r[dst + j][i] = x
        }
    }
}

fn run<const N: usize>(
    code: &[Op],
    functions: &[Op],
    range: Range<usize>,
    frames: &[Frame],
    r: &mut [Lanes<N>],
    flow: &mut Flow,
    sample: &mut Sampler<'_>,
) {
    let mut pc = range.start;
    while pc < range.end && flow.active != 0 {
        let op = &code[pc];
        pc += 1;
        match *op {
            Op::Eval(k, dst, args) => {
                k.run(r, dst, args);
                if flow.active != u32::MAX >> (32 - N) {
                    k.masked(r, dst, args, flow.active)
                }
            }
            Op::Product { dst, a, b, size, rows, cols } => math::product(r, dst, a, b, size, rows, cols),
            Op::Geometry(k, dst, args, n) => math::geometry(r, dst, k, args, n),
            Op::Gather { dst, base, index } => {
                let indices = r[index.at];
                if flow.started == 1 || indices.iter().all(|x| x.to_bits() == indices[0].to_bits()) {
                    let start = base + index.offset(indices[0]);
                    r.copy_within(start..start + index.width, dst);
                    continue;
                }
                let offsets = indices.map(|v| base + index.offset(v));
                for k in 0..index.width {
                    r[dst + k] = std::array::from_fn(|i| r[offsets[i] + k][i])
                }
            }
            Op::Sample(tex, dst, uv, lod) => read_texture(r, (tex, dst, uv, lod), flow.active, sample),
            Op::Store(dst, src, n) => store(r, dst, src, n, flow.store_mask::<N>()),
            Op::Scatter(ref assignment) => {
                let offsets: [usize; N] = std::array::from_fn(|i| {
                    let lane = if flow.started == 1 { 0 } else { i };
                    assignment.steps.iter().fold(assignment.dst, |at, step| at + step.offset(r[step.at][lane]))
                });
                let mut mask =
                    if offsets.iter().all(|&at| at == offsets[0]) { flow.store_mask::<N>() } else { flow.active };
                while mask != 0 {
                    let i = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let at = offsets[i];
                    let mut values = [0.; 16];
                    for (k, v) in values.iter_mut().take(assignment.map.len()).enumerate() {
                        *v = r[assignment.src + k][i]
                    }
                    for (k, &lane) in assignment.map.iter().enumerate() {
                        r[at + lane as usize][i] = values[k]
                    }
                }
            }
            Op::Branch { cond, no, end } => {
                let entered = flow.active;
                flow.active &= flags(r[cond]);
                let other = entered ^ flow.active;
                if flow.active != 0 && pc < no {
                    run(code, functions, pc..no, frames, r, flow, sample);
                }
                let after = flow.active;
                flow.active = other;
                if flow.active != 0 && no < end {
                    run(code, functions, no..end, frames, r, flow, sample);
                }
                flow.active |= after;
                pc = end;
            }
            Op::Loop { at, start, count, step, end, price } => {
                let mut inner = flow.nested();
                for k in 0..count {
                    let value = f32::from_bits(start.wrapping_add((k as i32).wrapping_mul(step)) as u32);
                    if inner.active == inner.started {
                        r[at] = [value; N]
                    } else {
                        for (i, lane) in r[at].iter_mut().enumerate() {
                            if inner.active & (1 << i) != 0 {
                                *lane = value
                            }
                        }
                    }
                    inner.skipped = 0;
                    run(code, functions, pc..end, frames, r, &mut inner, sample);
                    inner.active |= inner.skipped;
                    if inner.active == 0 {
                        inner.spared += (count - k - 1) as u64 * price;
                        break;
                    }
                }
                flow.spared += inner.spared;
                flow.active = inner.active | inner.left;
                pc = end;
            }
            Op::Gate { cond, yes, skip } => {
                let taken = flow.active & flags(r[cond]);
                if if yes { taken == 0 } else { taken == flow.active } {
                    pc += skip
                }
            }
            Op::Call { function, dst } => {
                let f = &frames[function];
                r[f.clear..f.result + f.width].fill([0.; N]);
                let mut called = flow.nested();
                let is_whole = f.is_apart || flow.active == u32::MAX >> (32 - N);
                let get = || fast::compile(functions, &frames[..=function], r.len(), false);
                match is_whole.then(|| f.fast.get_or_init(get).as_ref()).flatten() {
                    Some(fast) => {
                        let code = &functions[..f.body.end];
                        fast::run_fast(fast, 0..fast.len(), code, frames, r, &mut called, sample)
                    }
                    _ => run(functions, functions, f.body.clone(), frames, r, &mut called, sample),
                }
                flow.spared += called.spared;
                r.copy_within(f.result..f.result + f.width, dst);
            }
            Op::Result => flow.active = 0,
            Op::Exit => {
                flow.left |= flow.active;
                flow.active = 0
            }
            Op::Skip => {
                flow.skipped |= flow.active;
                flow.active = 0
            }
        }
    }
}
