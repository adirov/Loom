use super::{
    shade::Content,
    shader::{Arguments, Color},
    shader_texture::{Inputs, Texture},
};
use std::{array::from_fn, mem::take, sync::atomic::{AtomicU64, Ordering::Relaxed}};

const VERSION: u32 = 1;
const SURFACE_VERSION: u32 = 2;
const MAX_WORDS: usize = 1 << 20;
const MAX_REGISTERS: usize = 1 << 14;
const MAX_FUNCTIONS: usize = 128;
const MAX_DEPTH: usize = 80;
const MAX_LEVELS: usize = 256;
const MAX_ITERATIONS: u32 = 1024;
const INPUTS: usize = 44;
const SETTINGS: usize = 53;
const FIELDS: usize = 25;
const SPREAD: usize = SETTINGS + FIELDS - 1;
const ACROSS: usize = 8;
const LANES: usize = 16;
const ALL: u16 = u16::MAX;
const PARALLEL_WORK: u64 = 200_000;
const MAX_THREADS: usize = 4;

type Lane = [u32; LANES];

macro_rules! ops {
    ($($name:ident,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Op {
            $($name,)*
        }

        impl Op {
            const EVERY: &[Self] = &[$(Self::$name,)*];
        }
    };
}

ops! {
    Const, Copy, Put, Load, Store, Offset, Select, Branch, Loop, Call, Exit, Skip, Done, End, Sample,
    Negate, NegateInt, Not, BitNot, FloatToInt, FloatToUint, IntToFloat, UintToFloat, BoolToInt,
    Add, Subtract, Multiply, Divide, AddInt, SubtractInt, MultiplyInt, DivideInt, DivideUint, RemainderInt, RemainderUint,
    Less, LessEqual, Equal, NotEqual, LessInt, LessEqualInt, LessUint, LessEqualUint, BitEqual, BitNotEqual, And, Or,
    BitAnd, BitOr, BitXor, ShiftLeft, ShiftRightInt, ShiftRightUint,
    Min, Max, MinInt, MaxInt, MinUint, MaxUint, AbsInt, Abs, Sign, Floor, Ceil, Round, Trunc, Sqrt,
    Exp, Exp2, Log, Log2, Sin, Cos, Tan, Asin, Acos, Atan, Sinh, Cosh, Tanh, Pow, Atan2,
    Clamp, Mix, Fma, Dot, Dfdx, Dfdy, Smoothstep,
}

impl Op {
    fn new(code: u32) -> Option<Self> {
        Self::EVERY.get(code as usize).copied()
    }

    fn operands(self) -> usize {
        use Op::*;
        match self {
            Copy | Put | Negate | NegateInt | Not | BitNot | FloatToInt | FloatToUint | IntToFloat | UintToFloat | BoolToInt => 1,
            AbsInt | Abs | Sign | Floor | Ceil | Round | Trunc | Sqrt | Exp | Exp2 | Log | Log2 | Sin | Cos | Tan => 1,
            Asin | Acos | Atan | Sinh | Cosh | Tanh | Dfdx | Dfdy => 1,
            Select | Clamp | Mix | Fma | Smoothstep => 3,
            Const | Load | Store | Offset | Branch | Loop | Call | Exit | Skip | Done | End | Sample => 0,
            _ => 2,
        }
    }

    fn cost(self) -> u64 {
        use Op::*;
        match self {
            Exp | Exp2 | Log | Log2 | Sin | Cos | Tan | Asin | Acos | Atan | Sinh | Cosh | Tanh | Pow | Atan2 => 16,
            Sample => 24,
            DivideInt | DivideUint | RemainderInt | RemainderUint | Load | Store => 4,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Step {
    op: Op,
    strides: [usize; 3],
    count: usize,
    target: usize,
    from: [usize; 3],
}

#[derive(Debug)]
enum Part {
    Plain(Step),
    Branch { test: usize, yes: Vec<Part>, no: Vec<Part> },
    Loop { slot: usize, start: i32, count: u32, step: i32, body: Vec<Part>, once: u64 },
    Call(usize),
    Exit,
    Skip,
    Done,
}

struct Demand {
    cost: u64,
    levels: usize,
}

struct Reader<'a> {
    words: &'a [u32],
    inputs: usize,
    registers: usize,
    demands: Vec<Demand>,
}

impl Reader<'_> {
    fn word(&mut self) -> Option<u32> {
        let (first, rest) = self.words.split_first()?;
        self.words = rest;
        Some(*first)
    }

    fn holds(&self, at: usize, count: usize) -> bool {
        count > 0 && at.checked_add(count).is_some_and(|end| end <= self.registers)
    }

    fn step(&mut self, op: Op, word: u32) -> Option<Step> {
        let count = (word >> 16) as usize;
        let strides = from_fn(|i| (word >> (8 + i) & 1) as usize);
        let target = self.word()? as usize;
        let from = [self.word()? as usize, self.word()? as usize, self.word()? as usize];
        let step = Step { op, strides, count, target, from };
        let span = |i: usize| if strides[i] == 1 { count } else { 1 };
        let fits = match op {
            Op::Const => count == 1 && self.holds(target, 1),
            Op::Load => self.holds(target, count) && self.holds(from[1], 1) && self.holds(from[0], count.checked_add(from[2])?),
            Op::Store => self.holds(target, count.checked_add(from[2])?) && self.holds(from[1], 1) && self.holds(from[0], count),
            Op::Offset => count == 1 && self.holds(target, 1) && self.holds(from[0], 1) && (1..=256).contains(&from[1]) && from[2] <= 16,
            Op::Sample => count == 4 && self.holds(target, 4) && self.holds(from[0], 2) && from[1] < 4 && (from[2] == 0 || from[1] > 1 && self.holds(from[2] - 1, 1)),
            Op::Dot => self.holds(target, 1) && self.holds(from[0], count) && self.holds(from[1], count),
            _ => op.operands() > 0 && self.holds(target, count) && (0..op.operands()).all(|i| self.holds(from[i], span(i))),
        };
        (fits && target >= self.inputs).then_some(step)
    }

    fn block(&mut self, depth: usize, loops: bool) -> Option<(Vec<Part>, Demand)> {
        let (mut parts, mut cost, mut inner) = (Vec::new(), 1_u64, 0);
        if depth > MAX_DEPTH {
            return None;
        }
        loop {
            let word = self.word()?;
            let part = match Op::new(word & 0xff)? {
                Op::End => return Some((parts, Demand { cost, levels: inner + 1 })),
                Op::Branch => {
                    let test = self.word()? as usize;
                    let ((yes, one), (no, other)) = (self.block(depth + 1, loops)?, self.block(depth + 1, loops)?);
                    cost = cost.saturating_add(one.cost).saturating_add(other.cost);
                    inner = inner.max(one.levels).max(other.levels);
                    self.holds(test, 1).then_some(Part::Branch { test, yes, no })?
                }
                Op::Loop => {
                    let (slot, start, count, step) = (self.word()? as usize, self.word()? as i32, self.word()?, self.word()? as i32);
                    let (body, once) = self.block(depth + 1, true)?;
                    cost = cost.saturating_add(once.cost.saturating_mul(u64::from(count)));
                    inner = inner.max(once.levels);
                    let fits = slot >= self.inputs && self.holds(slot, 1) && count <= MAX_ITERATIONS;
                    fits.then_some(Part::Loop { slot, start, count, step, body, once: once.cost })?
                }
                Op::Call => {
                    let index = self.word()? as usize;
                    let callee = self.demands.get(index)?;
                    cost = cost.saturating_add(callee.cost);
                    inner = inner.max(callee.levels + 1);
                    Part::Call(index)
                }
                Op::Exit => loops.then_some(Part::Exit)?,
                Op::Skip => loops.then_some(Part::Skip)?,
                Op::Done => Part::Done,
                op => {
                    let step = self.step(op, word)?;
                    cost = cost.saturating_add(op.cost() * step.count as u64);
                    Part::Plain(step)
                }
            };
            parts.push(part);
        }
    }
}

pub struct Frame {
    pub size: [f32; 2],
    pub time: f32,
    pub arguments: Arguments,
}

pub struct Grid {
    pub columns: usize,
    pub rows: usize,
    pub origin: [f32; 2],
    pub density: [f32; 2],
}

pub struct Program {
    pub is_surface: bool,
    registers: usize,
    result: usize,
    width: usize,
    setup: Vec<Part>,
    functions: Vec<Vec<Part>>,
    pub cost: u64,
    spared: AtomicU64,
}

#[derive(Clone, Copy, Default)]
pub struct Pictures<'a> {
    pub content: Option<&'a Content<'a>>,
    pub source: Option<&'a Content<'a>>,
    pub inputs: [Option<&'a Texture>; 2],
}

impl Pictures<'_> {
    fn sample(&self, picture: usize, at: [f32; 2], level: f32) -> Color {
        match picture {
            0 => self.content.map(|content| content.sample(at)),
            1 => self.source.map(|source| source.sample(at)),
            _ => self.inputs[picture - 2].map(|input| input.sample(at, level)),
        }
        .unwrap_or_default()
    }

    fn reduced(&self, picture: usize) -> Option<&Texture> {
        self.inputs.get(picture.checked_sub(2)?).copied().flatten().filter(|input| input.is_reduced())
    }
}

struct Machine<'a> {
    program: &'a Program,
    pictures: Pictures<'a>,
    registers: Vec<Lane>,
    spared: u64,
}

#[derive(Default)]
struct Loops {
    left: u16,
    next: u16,
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

fn truth(yes: bool) -> u32 {
    if yes { 1_f32.to_bits() } else { 0 }
}

fn low(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

fn high(a: f32, b: f32) -> f32 {
    if b >= a { b } else { a }
}

impl Program {
    pub fn new(words: &[u32]) -> Option<Self> {
        let [version, registers, result, width, functions, rest @ ..] = words else { return None };
        let (registers, result, width) = (*registers as usize, *result as usize, *width as usize);
        let is_surface = *version == SURFACE_VERSION;
        let inputs = if is_surface { SETTINGS + FIELDS } else { INPUTS };
        let fits = (is_surface || *version == VERSION)
            && words.len() <= MAX_WORDS
            && (inputs..=MAX_REGISTERS).contains(&registers)
            && (1..=MAX_FUNCTIONS).contains(&(*functions as usize))
            && matches!(width, 2 | 4);
        let mut reader = Reader { words: rest, inputs, registers, demands: Vec::new() };
        if !fits || !reader.holds(result, width) {
            return None;
        }
        let (setup, _) = reader.block(0, false)?;
        if !setup.iter().all(|part| matches!(part, Part::Plain(step) if step.op != Op::Sample)) {
            return None;
        }
        let mut made = Vec::new();
        for _ in 0..*functions {
            let (body, demand) = reader.block(0, false)?;
            if demand.levels > MAX_LEVELS {
                return None;
            }
            made.push(body);
            reader.demands.push(demand);
        }
        let cost = reader.demands.last()?.cost;
        reader.words.is_empty().then_some(Self { is_surface, registers, result, width, setup, functions: made, cost, spared: AtomicU64::new(0) })
    }

    pub fn moves_pixels(&self) -> bool {
        self.width == 2
    }

    pub fn work_per_pixel(&self) -> f32 {
        self.cost as f32 / LANES as f32
    }

    pub fn work(&self, columns: usize, rows: usize) -> u64 {
        self.cost.saturating_mul((columns.div_ceil(ACROSS) * rows.div_ceil(LANES / ACROSS)) as u64)
    }

    pub fn work_done(&self, columns: usize, rows: usize) -> f32 {
        self.work(columns, rows).saturating_sub(self.spared.load(Relaxed)) as f32 / LANES as f32
    }

    fn machine<'a>(&'a self, frame: &Frame, grid: &Grid, pictures: Pictures<'a>) -> Machine<'a> {
        let mut machine = Machine { program: self, pictures, registers: vec![[0; LANES]; self.registers], spared: 0 };
        let target: [f32; 2] = from_fn(|i| (frame.size[i] * grid.density[i]).ceil());
        let steady = frame.size.into_iter().chain([frame.time, grid.density[0]]).chain(target).chain(frame.arguments.into_iter().flatten());
        for (register, value) in machine.registers[6..INPUTS].iter_mut().zip(steady) {
            *register = [value.to_bits(); LANES];
        }
        machine.block(&self.setup, ALL, &mut Loops::default());
        machine
    }

    pub fn surface(&self, inputs: &Inputs, settings: &[f32], values: &[f32], out: &mut [f32]) -> bool {
        let points = out.len() / 3;
        let fits = self.is_surface && self.width == 4 && settings.len() == SETTINGS && points.is_multiple_of(LANES) && out.len() == points * 3 && values.len() == points * FIELDS;
        if !fits || points == 0 {
            return false;
        }
        let mut machine = Machine { program: self, pictures: Pictures { inputs: inputs.each_ref().map(Option::as_ref), ..Pictures::default() }, registers: vec![[0; LANES]; self.registers], spared: 0 };
        for (register, value) in machine.registers.iter_mut().zip(settings) {
            *register = [value.to_bits(); LANES];
        }
        machine.block(&self.setup, ALL, &mut Loops::default());
        for (group, out) in out.chunks_mut(LANES * 3).enumerate() {
            for (field, register) in machine.registers[SETTINGS..SETTINGS + FIELDS].iter_mut().enumerate() {
                *register = from_fn(|lane| values[field * points + group * LANES + lane].to_bits());
            }
            machine.call(self.functions.len() - 1, ALL);
            for (lane, color) in out.chunks_mut(3).enumerate() {
                color.copy_from_slice(&from_fn::<_, 3, _>(|i| f(machine.registers[self.result + i][lane])));
            }
        }
        true
    }

    pub fn draw(&self, frame: &Frame, grid: &Grid, pictures: Pictures<'_>, each: impl Fn(Color) -> [u8; 4] + Sync) -> Vec<u8> {
        let mut out = vec![0; grid.columns * grid.rows * 4];
        if out.is_empty() {
            return out;
        }
        self.spared.store(0, Relaxed);
        let pair = grid.columns * 2;
        in_parts(out.as_chunks_mut().0, pair, self.work(grid.columns, grid.rows) >= PARALLEL_WORK, |first, out| {
            let mut machine = self.machine(frame, grid, pictures);
            for (i, rows) in out.chunks_mut(pair).enumerate() {
                machine.rows(grid, (first + i) * 2, rows, &each);
            }
            self.spared.fetch_add(machine.spared, Relaxed);
        });
        out
    }
}

pub fn in_parts(out: &mut [[u8; 4]], row: usize, is_large: bool, paint: impl Fn(usize, &mut [[u8; 4]]) + Sync) {
    let threads = if is_large { std::thread::available_parallelism().map_or(1, usize::from).min(MAX_THREADS) } else { 1 };
    let share = out.len().div_ceil(row).div_ceil(threads);
    std::thread::scope(|scope| {
        let mut parts = out.chunks_mut(row * share).enumerate();
        let own = parts.next();
        for (i, part) in parts {
            let paint = &paint;
            scope.spawn(move || paint(i * share, part));
        }
        if let Some((_, part)) = own {
            paint(0, part);
        }
    });
}

impl Machine<'_> {
    fn rows(&mut self, grid: &Grid, top: usize, out: &mut [[u8; 4]], each: &impl Fn(Color) -> [u8; 4]) {
        let place = |index: usize, axis: usize| (index as f32 + 0.5 - grid.origin[axis]) / grid.density[axis];
        for left in (0..grid.columns).step_by(ACROSS) {
            self.registers[0] = from_fn(|lane| place(left + lane % ACROSS, 0).to_bits());
            self.registers[1] = from_fn(|lane| place(top + lane / ACROSS, 1).to_bits());
            if let Some(content) = self.pictures.content {
                let skipped = content.origin[1] - grid.origin[1];
                let same = content.columns == grid.columns && content.density == grid.density && content.origin[0] == grid.origin[0] && skipped >= 0. && skipped.fract() == 0.;
                let colors: [Color; LANES] = from_fn(|lane| {
                    if same { content.pixel(left + lane % ACROSS, top + skipped as usize + lane / ACROSS) } else { content.sample([0, 1].map(|axis: usize| f(self.registers[axis][lane]))) }
                });
                for (i, register) in self.registers[2..6].iter_mut().enumerate() {
                    *register = from_fn(|lane| colors[lane][i].to_bits());
                }
            }
            self.call(self.program.functions.len() - 1, ALL);
            let result: [Lane; 4] = from_fn(|i| if i < self.program.width { self.registers[self.program.result + i] } else { [0; LANES] });
            for lane in 0..LANES {
                let (x, y) = (left + lane % ACROSS, lane / ACROSS);
                if x < grid.columns && let Some(pixel) = out.get_mut(y * grid.columns + x) {
                    *pixel = each(from_fn(|i| f(result[i][lane])));
                }
            }
        }
    }

    fn call(&mut self, index: usize, active: u16) {
        let program = self.program;
        self.block(&program.functions[index], active, &mut Loops::default());
    }

    fn mask(&self, register: usize) -> u16 {
        self.registers[register].iter().enumerate().fold(0, |mask, (lane, v)| mask | u16::from(f(*v) != 0.) << lane)
    }

    fn put(&mut self, target: usize, value: Lane, active: u16) {
        let held = &mut self.registers[target];
        if active == ALL {
            *held = value;
        } else {
            for lane in 0..LANES {
                if active >> lane & 1 == 1 {
                    held[lane] = value[lane];
                }
            }
        }
    }

    fn block(&mut self, parts: &[Part], mut active: u16, loops: &mut Loops) -> u16 {
        for part in parts {
            if active == 0 {
                return 0;
            }
            match part {
                Part::Plain(step) => self.step(step, active),
                Part::Branch { test, yes, no } => {
                    let chosen = self.mask(*test) & active;
                    active = self.block(yes, chosen, loops) | self.block(no, active & !chosen, loops);
                }
                Part::Loop { slot, start, count, step, body, once } => {
                    let mut own = Loops::default();
                    for i in 0..*count {
                        if active == 0 {
                            self.spared += u64::from(count - i) * once;
                            break;
                        }
                        self.put(*slot, [start.wrapping_add((i as i32).wrapping_mul(*step)) as u32; LANES], active);
                        active = self.block(body, active, &mut own) | take(&mut own.next);
                    }
                    active |= own.left;
                }
                Part::Call(index) => self.call(*index, active),
                Part::Exit => {
                    loops.left |= active;
                    return 0;
                }
                Part::Skip => {
                    loops.next |= active;
                    return 0;
                }
                Part::Done => return 0,
            }
        }
        active
    }

    fn one(&mut self, step: &Step, change: impl Fn(u32) -> u32) {
        for i in 0..step.count {
            let a = self.registers[step.from[0] + i * step.strides[0]];
            self.registers[step.target + i] = a.map(&change);
        }
    }

    fn two(&mut self, step: &Step, change: impl Fn(u32, u32) -> u32) {
        for i in 0..step.count {
            let [a, b]: [Lane; 2] = from_fn(|k| self.registers[step.from[k] + i * step.strides[k]]);
            self.registers[step.target + i] = from_fn(|lane| change(a[lane], b[lane]));
        }
    }

    fn three(&mut self, step: &Step, change: impl Fn(u32, u32, u32) -> u32) {
        for i in 0..step.count {
            let [a, b, c]: [Lane; 3] = from_fn(|k| self.registers[step.from[k] + i * step.strides[k]]);
            self.registers[step.target + i] = from_fn(|lane| change(a[lane], b[lane], c[lane]));
        }
    }

    fn float(&mut self, step: &Step, change: impl Fn(f32) -> f32) {
        self.one(step, |a| change(f(a)).to_bits());
    }

    fn floats(&mut self, step: &Step, change: impl Fn(f32, f32) -> f32) {
        self.two(step, |a, b| change(f(a), f(b)).to_bits());
    }

    fn step(&mut self, step: &Step, active: u16) {
        let Step { count, target, from: [a, b, c], .. } = *step;
        match step.op {
            Op::Const => self.registers[target] = [a as u32; LANES],
            Op::Copy => self.one(step, |a| a),
            Op::Put => {
                for i in 0..count {
                    self.put(target + i, self.registers[a + i * step.strides[0]], active);
                }
            }
            Op::Offset => {
                let (last, width, unsigned) = (b as u32 - 1, c as u32, step.strides[0] == 1);
                self.registers[target] = self.registers[a].map(|v| if unsigned { v.min(last) } else { (v as i32).clamp(0, last as i32) as u32 } * width);
            }
            Op::Load => {
                let places = self.registers[b].map(|v| (v as usize).min(c));
                for i in 0..count {
                    self.registers[target + i] = from_fn(|lane| self.registers[a + places[lane] + i][lane]);
                }
            }
            Op::Store => {
                let places = self.registers[b].map(|v| (v as usize).min(c));
                for i in 0..count {
                    let value = self.registers[a + i];
                    for lane in 0..LANES {
                        if active >> lane & 1 == 1 {
                            self.registers[target + places[lane] + i][lane] = value[lane];
                        }
                    }
                }
            }
            Op::Sample => {
                let [x, y] = [self.registers[a], self.registers[a + 1]];
                let reduced = self.pictures.reduced(b);
                let place = |lane: usize| [f(x[lane]), f(y[lane])];
                let change = |from: usize, to: usize| -> [f32; 2] { from_fn(|axis| place(to)[axis] - place(from)[axis]) };
                let level = |lane: usize| match (reduced, c.checked_sub(1)) {
                    (None, _) => 0.,
                    (Some(_), None) if self.program.is_surface => 0.,
                    (Some(_), Some(level)) => f(self.registers[level][lane]),
                    (Some(input), None) => input.level(change(lane & !1, lane | 1), change(lane % ACROSS, lane % ACROSS + ACROSS)),
                };
                let colors: [Color; LANES] = from_fn(|lane| {
                    if active >> lane & 1 == 1 { self.pictures.sample(b, place(lane), level(lane)) } else { [0.; 4] }
                });
                for i in 0..4 {
                    self.registers[target + i] = from_fn(|lane| colors[lane][i].to_bits());
                }
            }
            Op::Select => self.three(step, |a, b, test| if f(test) != 0. { a } else { b }),
            Op::Negate => self.float(step, |a| -a),
            Op::NegateInt => self.one(step, u32::wrapping_neg),
            Op::Not => self.one(step, |a| truth(f(a) == 0.)),
            Op::BitNot => self.one(step, |a| !a),
            Op::FloatToInt => self.one(step, |a| f(a).min(2_147_483_520.) as i32 as u32 & if f(a).is_nan() { 0 } else { u32::MAX }),
            Op::FloatToUint => self.one(step, |a| f(a).min(4_294_967_040.) as u32 & if f(a).is_nan() { 0 } else { u32::MAX }),
            Op::IntToFloat => self.one(step, |a| (a as i32 as f32).to_bits()),
            Op::UintToFloat => self.one(step, |a| (a as f32).to_bits()),
            Op::BoolToInt => self.one(step, |a| u32::from(f(a) != 0.)),
            Op::Add => self.floats(step, |a, b| a + b),
            Op::Subtract => self.floats(step, |a, b| a - b),
            Op::Multiply => self.floats(step, |a, b| a * b),
            Op::Divide => self.floats(step, |a, b| a / b),
            Op::AddInt => self.two(step, u32::wrapping_add),
            Op::SubtractInt => self.two(step, u32::wrapping_sub),
            Op::MultiplyInt => self.two(step, u32::wrapping_mul),
            Op::DivideInt => self.two(step, |a, b| (a as i32).checked_div(b as i32).map_or(a, |v| v as u32)),
            Op::DivideUint => self.two(step, |a, b| a.checked_div(b).unwrap_or(a)),
            Op::RemainderInt => self.two(step, |a, b| (a as i32).checked_rem(b as i32).unwrap_or(0) as u32),
            Op::RemainderUint => self.two(step, |a, b| a.checked_rem(b).unwrap_or(0)),
            Op::Less => self.two(step, |a, b| truth(f(a) < f(b))),
            Op::LessEqual => self.two(step, |a, b| truth(f(a) <= f(b))),
            Op::Equal => self.two(step, |a, b| truth(f(a) == f(b))),
            Op::NotEqual => self.two(step, |a, b| truth(f(a) != f(b))),
            Op::LessInt => self.two(step, |a, b| truth((a as i32) < b as i32)),
            Op::LessEqualInt => self.two(step, |a, b| truth(a as i32 <= b as i32)),
            Op::LessUint => self.two(step, |a, b| truth(a < b)),
            Op::LessEqualUint => self.two(step, |a, b| truth(a <= b)),
            Op::BitEqual => self.two(step, |a, b| truth(a == b)),
            Op::BitNotEqual => self.two(step, |a, b| truth(a != b)),
            Op::And => self.two(step, |a, b| truth(f(a) != 0. && f(b) != 0.)),
            Op::Or => self.two(step, |a, b| truth(f(a) != 0. || f(b) != 0.)),
            Op::BitAnd => self.two(step, |a, b| a & b),
            Op::BitOr => self.two(step, |a, b| a | b),
            Op::BitXor => self.two(step, |a, b| a ^ b),
            Op::ShiftLeft => self.two(step, u32::wrapping_shl),
            Op::ShiftRightInt => self.two(step, |a, b| (a as i32).wrapping_shr(b) as u32),
            Op::ShiftRightUint => self.two(step, u32::wrapping_shr),
            Op::Min => self.floats(step, low),
            Op::Max => self.floats(step, high),
            Op::MinInt => self.two(step, |a, b| (a as i32).min(b as i32) as u32),
            Op::MaxInt => self.two(step, |a, b| (a as i32).max(b as i32) as u32),
            Op::MinUint => self.two(step, u32::min),
            Op::MaxUint => self.two(step, u32::max),
            Op::AbsInt => self.one(step, |a| (a as i32).wrapping_abs() as u32),
            Op::Abs => self.float(step, f32::abs),
            Op::Sign => self.float(step, |a| if a > 0. { 1. } else if a < 0. { -1. } else { 0. }),
            Op::Floor => self.float(step, f32::floor),
            Op::Ceil => self.float(step, f32::ceil),
            Op::Round => self.float(step, f32::round),
            Op::Trunc => self.float(step, f32::trunc),
            Op::Sqrt => self.float(step, f32::sqrt),
            Op::Exp => self.float(step, f32::exp),
            Op::Exp2 => self.float(step, f32::exp2),
            Op::Log => self.float(step, f32::ln),
            Op::Log2 => self.float(step, f32::log2),
            Op::Sin => self.float(step, f32::sin),
            Op::Cos => self.float(step, f32::cos),
            Op::Tan => self.float(step, f32::tan),
            Op::Asin => self.float(step, f32::asin),
            Op::Acos => self.float(step, f32::acos),
            Op::Atan => self.float(step, f32::atan),
            Op::Sinh => self.float(step, f32::sinh),
            Op::Cosh => self.float(step, f32::cosh),
            Op::Tanh => self.float(step, f32::tanh),
            Op::Pow => self.floats(step, f32::powf),
            Op::Atan2 => self.floats(step, f32::atan2),
            Op::Clamp => self.three(step, |v, from, to| low(high(f(v), f(from)), f(to)).to_bits()),
            Op::Mix => self.three(step, |a, b, share| (f(a) + (f(b) - f(a)) * f(share)).to_bits()),
            Op::Fma => self.three(step, |a, b, c| (f(a) * f(b) + f(c)).to_bits()),
            Op::Smoothstep => self.three(step, |from, to, v| {
                let t = low(high((f(v) - f(from)) / (f(to) - f(from)), 0.), 1.);
                (t * t * (3. - 2. * t)).to_bits()
            }),
            Op::Dot => {
                let mut sum = [0_f32; LANES];
                for i in 0..count {
                    let (x, y) = (self.registers[a + i], self.registers[b + i]);
                    for lane in 0..LANES {
                        sum[lane] += f(x[lane]) * f(y[lane]);
                    }
                }
                self.registers[target] = sum.map(f32::to_bits);
            }
            Op::Dfdx if self.program.is_surface => self.beside(step, 1),
            Op::Dfdy if self.program.is_surface => self.beside(step, 2),
            Op::Dfdx => self.across(step, |lane| (lane & !1, lane | 1)),
            Op::Dfdy => self.across(step, |lane| (lane % ACROSS, lane % ACROSS + ACROSS)),
            Op::Branch | Op::Loop | Op::Call | Op::Exit | Op::Skip | Op::Done | Op::End => {}
        }
    }

    fn beside(&mut self, step: &Step, bit: usize) {
        let spread = self.registers[SPREAD].map(f);
        self.across(step, |lane| (lane & !bit, lane | bit));
        for register in &mut self.registers[step.target..step.target + step.count] {
            *register = from_fn(|lane| if spread[lane] == 0. { 0 } else { (f(register[lane]) * spread[lane]).to_bits() });
        }
    }

    fn across(&mut self, step: &Step, pair: impl Fn(usize) -> (usize, usize)) {
        for i in 0..step.count {
            let a = self.registers[step.from[0] + i * step.strides[0]];
            self.registers[step.target + i] = from_fn(|lane| {
                let (from, to) = pair(lane);
                (f(a[to]) - f(a[from])).to_bits()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSITION: u32 = 0;
    const FIRST: u32 = INPUTS as u32;

    fn step(op: Op, count: u32, strides: u32, operands: [u32; 4]) -> Vec<u32> {
        [vec![op as u32 | strides << 8 | count << 16], operands.to_vec()].concat()
    }

    fn constant(register: u32, value: f32) -> Vec<u32> {
        step(Op::Const, 1, 0, [register, value.to_bits(), 0, 0])
    }

    fn words(setup: &[Vec<u32>], functions: &[Vec<Vec<u32>>]) -> Vec<u32> {
        let end = vec![Op::End as u32];
        let mut words = vec![VERSION, 64, FIRST, 4, functions.len() as u32];
        words.extend([setup.concat(), end.clone()].concat());
        for function in functions {
            words.extend([function.concat(), end.clone()].concat());
        }
        words
    }

    fn grid(columns: usize, rows: usize) -> Grid {
        Grid { columns, rows, origin: [0.; 2], density: [1.; 2] }
    }

    fn frame() -> Frame {
        Frame { size: [20., 5.], time: 0., arguments: Arguments::default() }
    }

    fn draw(words: &[u32], columns: usize, rows: usize) -> Vec<[u8; 4]> {
        let program = Program::new(words).unwrap();
        program.draw(&frame(), &grid(columns, rows), Pictures::default(), |color| color.map(|v| v as u8)).as_chunks::<4>().0.to_vec()
    }

    fn counting() -> Vec<u32> {
        let (slot, limit, test, one) = (FIRST + 4, FIRST + 5, FIRST + 6, FIRST + 7);
        let body = [
            step(Op::Less, 1, 0, [test, POSITION, limit, 0]),
            vec![Op::Branch as u32, test, Op::Exit as u32, Op::End as u32, Op::End as u32],
            step(Op::Add, 1, 0, [limit, limit, one, 0]),
            step(Op::Put, 1, 0, [FIRST, limit, 0, 0]),
        ];
        let entry = vec![step(Op::Const, 1, 0, [limit, 0, 0, 0]), vec![Op::Loop as u32, slot, 0, 12, 1], body.concat(), vec![Op::End as u32], step(Op::Put, 2, 1, [FIRST + 1, POSITION, 0, 0])];
        words(&[constant(one, 1.)], &[entry])
    }

    #[test]
    fn a_surface_takes_its_points_in_quads_and_a_lone_point_has_no_slope() {
        let first = (SETTINGS + FIELDS) as u32;
        let entry = vec![
            step(Op::Copy, 1, 0, [first, SETTINGS as u32, 0, 0]),
            step(Op::Dfdx, 1, 0, [first + 1, SETTINGS as u32, 0, 0]),
            step(Op::Dfdy, 1, 0, [first + 2, SETTINGS as u32, 0, 0]),
        ];
        let mut code = words(&[], &[entry]);
        code[..3].copy_from_slice(&[SURFACE_VERSION, first + 4, first]);
        let program = Program::new(&code).unwrap();
        let mut values = vec![0.; LANES * FIELDS];
        for lane in 0..LANES {
            values[lane] = (lane * lane) as f32;
            values[(FIELDS - 1) * LANES + lane] = [0.5, 0.][lane / 8];
        }
        let mut shown = [0.; LANES * 3];
        assert!(program.surface(&Inputs::default(), &[0.; SETTINGS], &values, &mut shown));
        assert_eq!(shown[..12], [0., 0.5, 2., 1., 0.5, 4., 4., 2.5, 2., 9., 2.5, 4.]);
        assert_eq!(shown[24..30], [64., 0., 0., 81., 0., 0.]);
        assert!(!program.surface(&Inputs::default(), &[0.; SETTINGS - 1], &values, &mut shown));
        assert!(!program.surface(&Inputs::default(), &[0.; SETTINGS], &values[1..], &mut shown));
        assert!(!Program::new(&counting()).unwrap().surface(&Inputs::default(), &[0.; SETTINGS], &values, &mut shown));
        code[2] = 0;
        code[7] = 0;
        assert!(Program::new(&code).is_none());
    }

    #[test]
    fn each_pixel_leaves_a_loop_on_its_own() {
        let shown = draw(&counting(), 20, 5);
        for (i, pixel) in shown.iter().enumerate() {
            let (x, y) = ((i % 20) as u8, (i / 20) as u8);
            assert_eq!(*pixel, [(x + 1).min(12), x, y, 0], "{x} {y}");
        }
    }

    #[test]
    fn a_large_picture_is_the_same_on_every_thread() {
        let program = Program::new(&counting()).unwrap();
        assert!(program.work(200, 400) > PARALLEL_WORK);
        let whole = draw(&counting(), 200, 400);
        assert!(whole.iter().enumerate().all(|(i, pixel)| pixel[1] == (i % 200) as u8 && pixel[2] == (i / 200).min(255) as u8));
    }

    #[test]
    fn work_done_leaves_out_the_rounds_a_loop_did_not_run() {
        let program = Program::new(&counting()).unwrap();
        let [short, long] = [8, 200].map(|columns| {
            program.draw(&frame(), &grid(columns, 2), Pictures::default(), |_| [0; 4]);
            program.work_done(columns, 2) * LANES as f32 / program.work(columns, 2) as f32
        });
        assert!(0. < short && short < long && long < 1., "{short} {long}");
    }

    #[test]
    fn a_table_is_read_inside_its_bounds() {
        let (table, place) = (FIRST + 4, FIRST + 9);
        let setup: Vec<_> = (0..4).map(|i| constant(table + i, 10. * (i + 1) as f32)).collect();
        let entry = vec![
            step(Op::Subtract, 1, 0, [place, POSITION, table, 0]),
            step(Op::FloatToInt, 1, 0, [place, place, 0, 0]),
            step(Op::Offset, 1, 0, [place, place, 4, 1]),
            step(Op::Load, 1, 0, [FIRST, table, place, 3]),
        ];
        let shown = draw(&words(&setup, &[entry]), 20, 1);
        assert_eq!([shown[0][0], shown[10][0], shown[11][0], shown[12][0], shown[19][0]], [10, 10, 20, 30, 40]);
    }

    #[test]
    fn slopes_are_taken_inside_a_block_of_four_pixels() {
        let entry = vec![step(Op::Multiply, 2, 3, [FIRST + 4, POSITION, POSITION, 0]), step(Op::Dfdx, 1, 0, [FIRST, FIRST + 4, 0, 0]), step(Op::Dfdy, 1, 0, [FIRST + 1, FIRST + 5, 0, 0])];
        let shown = draw(&words(&[], &[entry]), 4, 4);
        assert_eq!([shown[0], shown[1], shown[2], shown[8]].map(|pixel| [pixel[0], pixel[1]]), [[2, 2], [2, 2], [6, 2], [2, 6]]);
    }

    #[test]
    fn whole_number_division_never_stops_the_program() {
        let min = i32::MIN as u32;
        for (op, a, b, expected) in [
            (Op::DivideInt, 7, 0, 7),
            (Op::DivideInt, min, u32::MAX, min),
            (Op::RemainderInt, min, u32::MAX, 0),
            (Op::RemainderInt, 7, 0, 0),
            (Op::DivideUint, 9, 0, 9),
            (Op::RemainderUint, 9, 0, 0),
            (Op::ShiftLeft, 1, 33, 2),
        ] {
            let setup = [step(Op::Const, 1, 0, [FIRST + 4, a, 0, 0]), step(Op::Const, 1, 0, [FIRST + 5, b, 0, 0])];
            let program = Program::new(&words(&setup, &[vec![step(op, 1, 0, [FIRST, FIRST + 4, FIRST + 5, 0])]])).unwrap();
            let mut machine = program.machine(&frame(), &grid(1, 1), Pictures::default());
            machine.call(0, ALL);
            assert_eq!(machine.registers[INPUTS][0], expected, "{op:?} {a} {b}");
        }
    }

    #[test]
    fn unusable_programs_are_refused() {
        let good = counting();
        assert!(Program::new(&good).is_some());
        for length in 0..good.len() {
            assert!(Program::new(&good[..length]).is_none(), "{length}");
        }
        assert!(Program::new(&[good.as_slice(), &[0]].concat()).is_none());
        let end = Op::End as u32;
        let entry = |parts: Vec<Vec<u32>>| words(&[], &[parts]);
        for bad in [
            entry(vec![step(Op::Copy, 1, 0, [64, 0, 0, 0])]),
            entry(vec![step(Op::Copy, 1, 0, [0, FIRST, 0, 0])]),
            entry(vec![step(Op::Copy, 0, 0, [FIRST, 0, 0, 0])]),
            entry(vec![step(Op::Copy, 4, 1, [FIRST, 61, 0, 0])]),
            entry(vec![step(Op::Add, 2, 3, [FIRST, 0, u32::MAX, 0])]),
            entry(vec![step(Op::Load, 1, 0, [FIRST, 60, 0, 4])]),
            entry(vec![step(Op::Store, 2, 0, [60, 0, 0, u32::MAX])]),
            entry(vec![step(Op::Sample, 4, 0, [FIRST, 0, 4, 0])]),
            entry(vec![step(Op::Sample, 4, 0, [FIRST, 0, 0, 1])]),
            entry(vec![step(Op::Sample, 4, 0, [FIRST, 0, 2, 65])]),
            entry(vec![vec![Op::Call as u32, 0]]),
            entry(vec![vec![Op::Exit as u32]]),
            entry(vec![vec![Op::Loop as u32, FIRST, 0, 1025, 1, end]]),
            entry(vec![vec![Op::Loop as u32, POSITION, 0, 2, 1, end]]),
            entry(vec![vec![Op::EVERY.len() as u32]]),
            entry(vec![[Op::Branch as u32, 0].repeat(100)]),
            words(&[vec![Op::Done as u32]], &[vec![]]),
            words(&[step(Op::Sample, 4, 0, [FIRST, 0, 0, 0])], &[vec![]]),
        ] {
            assert!(Program::new(&bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_sample_reads_the_picture_it_names() {
        let (before, own) = ([[51, 0, 0, 255]; 4], [[102, 0, 0, 255]; 4]);
        let [before, own] = [&before, &own].map(|pixels| Content { pixels, columns: 2, rows: 2, origin: [0.; 2], density: [1.; 2] });
        let shown = |picture: u32, pictures: Pictures<'_>| {
            let program = Program::new(&words(&[], &[vec![step(Op::Sample, 4, 0, [FIRST, POSITION, picture, 0])]])).unwrap();
            program.draw(&frame(), &grid(2, 2), pictures, |color| color.map(|v| (v * 255.).round() as u8))
        };
        let pictures = Pictures { content: Some(&before), source: Some(&own), inputs: [None; 2] };
        assert_eq!(shown(0, pictures), [51, 0, 0, 255].repeat(4));
        assert_eq!(shown(1, pictures), [102, 0, 0, 255].repeat(4));
        assert_eq!([shown(2, pictures), shown(3, pictures), shown(0, Pictures::default())], [vec![0; 16], vec![0; 16], vec![0; 16]]);
    }

    fn chain(branches: &[usize]) -> Vec<u32> {
        let (test, one) = (FIRST + 4, constant(FIRST + 4, 7.));
        let functions: Vec<_> = branches
            .iter()
            .enumerate()
            .map(|(i, &count)| {
                let inner = if i == 0 { step(Op::Copy, 1, 0, [FIRST, test, 0, 0]) } else { vec![Op::Call as u32, i as u32 - 1] };
                vec![[Op::Branch as u32, test].repeat(count), inner, vec![Op::End as u32; count * 2]]
            })
            .collect();
        words(&[one], &functions)
    }

    #[test]
    fn a_chain_of_calls_inside_branches_is_refused() {
        assert!(Program::new(&chain(&[40; 128])).is_none());
        assert!(Program::new(&chain(&[0; 128])).is_some());
        assert!(Program::new(&chain(&[0; 129])).is_none());
    }

    #[test]
    fn the_deepest_program_draws_in_half_the_stack_of_a_worker() {
        let deepest = chain(&[40, 40, 40, 40, 40, MAX_LEVELS - 211]);
        assert!(Program::new(&chain(&[40, 40, 40, 40, 40, MAX_LEVELS - 210])).is_none());
        let small = deepest.clone();
        let shown = std::thread::Builder::new().stack_size(1 << 20).spawn(move || draw(&small, 4, 4)).unwrap().join().unwrap();
        assert_eq!(shown, [[7, 0, 0, 0]; 16]);
        assert!(Program::new(&deepest).unwrap().work(400, 400) > PARALLEL_WORK);
        assert!(draw(&deepest, 400, 400).iter().all(|pixel| *pixel == [7, 0, 0, 0]));
    }

    #[test]
    fn damaged_programs_are_refused_or_drawn() {
        let good = counting();
        let (mut state, mut drawn) = (2728_u32, 0);
        let mut random = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        };
        for _ in 0..20_000 {
            let mut words = good.clone();
            for _ in 0..=random() % 3 {
                let at = random() as usize % words.len();
                words[at] = match random() % 4 {
                    0 => random() % 96,
                    1 => words[at] ^ 1 << (random() % 32),
                    2 => u32::MAX - random() % 4,
                    _ => random() << 8 | random() % 256,
                };
            }
            if let Some(program) = Program::new(&words)
                && program.work(5, 3) < 1_000_000
            {
                drawn += 1;
                assert_eq!(program.draw(&frame(), &grid(5, 3), Pictures::default(), |color| color.map(|v| v as u8)).len(), 60);
            }
        }
        assert!(drawn > 1000, "{drawn}");
    }
}
