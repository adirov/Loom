#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_shader_program::{Input, Kind, Machine, Program, Sampler, Value};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, Weak};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomGlyphMeasure {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    advance: f64,
    ascent: f64,
    descent: f64,
    has_ink: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomGlyphCell {
    source: usize,
    x: usize,
    y: usize,
    rect: [f64; 4],
    uv: [f32; 4],
    size: [f32; 2],
    offset: [f32; 2],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomGlyphGrid {
    count: usize,
    columns: usize,
    cell_width: usize,
    cell_height: usize,
    width: usize,
    height: usize,
    scale: f64,
}

pub(crate) fn glyph_plan(
    input: &[LoomGlyphMeasure],
    outlines: bool,
    scale: f64,
    output: &mut [LoomGlyphCell],
) -> Option<LoomGlyphGrid> {
    use loom_render::glyph_atlas::{Measurement, Plan};
    let items = input.iter().map(|m| Measurement {
        ink: (m.has_ink != 0).then_some([m.x, m.y, m.width, m.height]),
        advance: m.advance,
        ascent: m.ascent,
        descent: m.descent,
    });
    let plan = Plan::new(scale, outlines, items.enumerate())?;
    for (i, dst) in output.get_mut(..plan.entries.len())?.iter_mut().enumerate() {
        let entry = &plan.entries[i];
        let [x, y] = plan.position(i);
        let cell = plan.atlas_cell(i);
        *dst = LoomGlyphCell {
            source: entry.value,
            x: x + plan.origin[0],
            y: y + plan.origin[1],
            rect: entry.outline.unwrap_or_default(),
            uv: cell.uv,
            size: cell.size,
            offset: cell.offset,
        };
    }
    Some(LoomGlyphGrid {
        count: plan.entries.len(),
        columns: plan.columns,
        cell_width: plan.cell[0],
        cell_height: plan.cell[1],
        width: plan.width(),
        height: plan.height(),
        scale: plan.scale,
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Grid {
    columns: usize,
    rows: usize,
    block: f64,
}

impl Grid {
    pub(crate) fn new(width: f64, height: f64, block: f64, limit: usize) -> Self {
        let (columns, rows, block) =
            loom_runtime::display::scatter_dimensions(width, height, block, limit)
                .unwrap_or_default();
        Self {
            columns,
            rows,
            block,
        }
    }
}

pub(crate) fn metal_source(build: u64, input: &[u8]) -> LoomBridgeAnswer {
    use loom_compiler::shader;
    use loom_runtime::session::{Input, packet};
    bytes(|| {
        packet::unpacked(input, 1 << 20, |request| {
            let Input::List([Input::Text(file), Input::List(items)]) = request else {
                return None;
            };
            let blocks = items
                .iter()
                .map(|item| match item {
                    Input::List([Input::Int(line), Input::Text(source)]) => Some((*line, *source)),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            let text = shader::metal_source(file, blocks.into_iter())?;
            match build {
                0 => Some(text.into_bytes()),
                1 => {
                    let (tag, mut data) = match shader::build_metal(&text, file) {
                        Ok(bytes) => (1, bytes),
                        Err(reason) => (0, reason.into_bytes()),
                    };
                    data.push(tag);
                    Some(data)
                }
                _ => None,
            }
        })?
    })
}

pub(crate) fn metal_diagnostic(length: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let (file, log) = str::from_utf8(input)
            .ok()?
            .split_at_checked(length.try_into().ok()?)?;
        let (line, column, message) = loom_compiler::shader::diagnostic(log, file)?;
        Some(format!("{line}\n{column}\n{message}").into_bytes())
    })
}

type Shader = Arc<Prepared>;

#[derive(Clone)]
enum Cpu {
    Four(Machine<4>),
    Eight(Machine<8>),
}

impl Cpu {
    fn new(program: &Program) -> Result<Self, String> {
        Ok(match program.kind {
            Kind::Material => Self::Four(Machine::without_steps(program)?),
            _ => Self::Eight(Machine::new(program)?),
        })
    }

    fn eight(&mut self) -> Option<&mut Machine<8>> {
        match self {
            Self::Four(_) => None,
            Self::Eight(m) => Some(m),
        }
    }
}

struct Worker {
    cpu: Mutex<Cpu>,
    _program: Shader,
}
const MAX_WORDS: usize = 2 << 20;
pub(crate) const MAX_PIXELS: usize = 16 << 20;
const MAX_WORK: f64 = 600_000_000.;

struct Prepared {
    program: Program,
    work: OnceLock<Option<f64>>,
    machine: OnceLock<Result<Cpu, String>>,
}

struct Words<'a>(&'a [u64]);

impl Words<'_> {
    fn take(&mut self) -> Option<u64> {
        let (word, tail) = self.0.split_first()?;
        self.0 = tail;
        Some(*word)
    }

    fn value(&mut self, depth: usize) -> Option<Value<'static>> {
        if depth > 264 {
            return None;
        }
        let tag = self.take()?;
        Some(match tag {
            0..=0xffff_ffff => Value::Int(tag as i64),
            0x1_0000_0000..=0x1_0010_0000 => {
                let n = tag as u32 as usize;
                if n > self.0.len() {
                    return None;
                }
                let mut list = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    list.push(self.value(depth + 1)?);
                }
                Value::List(list)
            }
            0x2_0000_0000 => Value::Int(self.take()? as i64),
            0x2_0000_0001 => Value::Double(f64::from_bits(self.take()?)),
            0x2_0000_0002 => Value::Bool(false),
            0x2_0000_0003 => Value::Bool(true),
            0x2_0000_0004 => Value::Null,
            0x2_0000_0005 if depth == 1 => Value::Record(vec![
                ("p", self.value(2)?),
                ("l", self.value(2)?),
                ("r", self.value(2)?),
                ("b", self.value(2)?),
            ]),
            _ => return None,
        })
    }

    fn program(&mut self) -> Option<Value<'static>> {
        let name = Kind::ALL.get(usize::try_from(self.take()?).ok()?)?.name();
        let value = Value::Record(vec![
            ("v", Value::Int(Program::VERSION)),
            ("kind", Value::String(name)),
            ("g", self.value(0)?),
            ("gv", self.value(0)?),
            ("f", self.value(0)?),
        ]);
        self.0.is_empty().then_some(value)
    }
}

struct Entry {
    words: Box<[u64]>,
    mode: u8,
    shader: Weak<Prepared>,
}

fn share(words: &[u64], mode: u8, new: Option<Shader>) -> Option<Shader> {
    static RECENT: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    if words.len() > 4096 || mode > 1 {
        return new;
    }
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    recent.retain(|e| e.shader.strong_count() != 0);
    for entry in recent.iter().rev() {
        if entry.mode == mode
            && entry.words.as_ref() == words
            && let Some(shader) = entry.shader.upgrade()
        {
            return Some(shader);
        }
    }
    new.inspect(|shader| {
        if recent.len() == 8 {
            recent.remove(0);
        }
        recent.push(Entry {
            words: words.into(),
            mode,
            shader: Arc::downgrade(shader),
        });
    })
}

pub(crate) fn program(words: Option<&[u64]>, mode: u8) -> LoomBridgeAnswer {
    let Some(words) = words.filter(|w| w.len() <= MAX_WORDS) else {
        return bytes(|| None);
    };
    if let Some(shader) = share(words, mode, None) {
        return keep(|_| 0, || Some(shader));
    }
    let Some(value) = Words(words).program() else {
        return bytes(|| None);
    };
    let made = match mode {
        0 => Program::from_value(&value),
        1 | 2 => Program::from_typed_value(&value, mode == 2),
        _ => return bytes(|| None),
    };
    match made {
        Ok(program) => keep(
            |_| 0,
            || {
                let shader = Prepared {
                    program,
                    work: OnceLock::new(),
                    machine: OnceLock::new(),
                };
                share(words, mode, Some(Arc::new(shader)))
            },
        ),
        Err(reason) => bytes(|| Some(reason.into_bytes())),
    }
}

pub(crate) fn work(id: u64) -> Option<f64> {
    let shader = find::<Shader>(id)?;
    *shader.work.get_or_init(|| shader.program.work().ok())
}

pub(crate) fn words(id: u64) -> LoomBridgeAnswer {
    bytes(|| {
        let words = find::<Shader>(id)?.program.words();
        let words = words.unwrap_or_else(|reason| {
            std::iter::once(0)
                .chain(reason.bytes().map(u32::from))
                .collect()
        });
        Some(words.into_iter().flat_map(u32::to_le_bytes).collect())
    })
}

pub(crate) fn source(id: u64, name: Option<&[u8]>) -> LoomBridgeAnswer {
    bytes(|| {
        let shader = find::<Shader>(id)?;
        let source = match name {
            Some(name) => shader.program.metal_source(std::str::from_utf8(name).ok()?),
            None => shader.program.wgsl_source(),
        };
        source.ok().map(String::into_bytes)
    })
}

pub(crate) fn fields(id: u64) -> LoomBridgeAnswer {
    fn write(v: &Value<'_>, out: &mut Vec<u8>) -> Option<()> {
        let word = match v {
            Value::Bool(b) => u32::from(*b),
            Value::Int(i) => *i as u32,
            Value::Double(x) => (*x as f32).to_bits(),
            Value::Record(fields) => {
                for (_, value) in fields {
                    write(value, out)?;
                }
                return Some(());
            }
            Value::List(items) => {
                out.extend((items.len() as u32).to_le_bytes());
                for item in items {
                    write(item, out)?;
                }
                return Some(());
            }
            Value::String(_) => return Some(()),
            Value::Null => return None,
        };
        out.extend(word.to_le_bytes());
        Some(())
    }
    bytes(|| {
        let mut out = Vec::new();
        write(&find::<Shader>(id)?.program.value().ok()?, &mut out)?;
        Some(out)
    })
}

pub(crate) fn machine(id: u64) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let shader = find::<Shader>(id)?;
            let prototype = shader
                .machine
                .get_or_init(|| Cpu::new(&shader.program))
                .as_ref()
                .ok()?;
            Some(Worker {
                cpu: Mutex::new(prototype.clone()),
                _program: Arc::clone(&shader),
            })
        },
    )
}

pub(crate) fn info(id: u64, out: &mut [u64]) -> bool {
    let Some(worker) = find::<Worker>(id) else {
        return false;
    };
    let Ok(m) = worker.cpu.try_lock() else {
        return false;
    };
    match &*m {
        Cpu::Four(m) => describe(m, out),
        Cpu::Eight(m) => describe(m, out),
    }
}

fn describe<const N: usize>(m: &Machine<N>, out: &mut [u64]) -> bool {
    let [cost, used, size] = out else {
        return false;
    };
    *cost = m.cost().to_bits();
    *used = Input::ALL
        .iter()
        .fold(0, |mask, &i| mask | (u64::from(m.uses(i)) << (i as u8)));
    *size = m.register_bytes() as u64;
    true
}

fn set<const N: usize>(m: &mut Machine<N>, mut changes: u64, values: &[f32]) -> bool {
    let (slots, tail) = values.as_chunks::<4>();
    if slots.len() != 8 + Input::ALL.len() * 4 + 5
        || !tail.is_empty()
        || changes >> (8 + Input::ALL.len()) != 0
    {
        return false;
    }
    while changes != 0 {
        let bit = changes.trailing_zeros() as usize;
        changes &= changes - 1;
        if bit < 8 {
            m.set_argument(bit, slots[bit]);
        } else {
            let i = bit - 8;
            let input = Input::ALL[i];
            let at = 8 + 4 * i;
            m.set_fours(input, &slots[at..]);
        }
    }
    true
}

fn recent_worker(id: u64) -> Option<Arc<Worker>> {
    thread_local! {
        static RECENT: RefCell<[(u64, Weak<Worker>); 8]> = const { RefCell::new([const { (0, Weak::new()) }; 8]) };
    }
    let slot = id as usize % 8;
    let known = RECENT.try_with(|recent| {
        let recent = recent.borrow();
        let (known, worker) = &recent[slot];
        (*known == id).then(|| worker.upgrade()).flatten()
    });
    if let Ok(Some(worker)) = known {
        return Some(worker);
    }
    let worker = find::<Worker>(id)?;
    let _ = RECENT.try_with(|recent| recent.borrow_mut()[slot] = (id, Arc::downgrade(&worker)));
    Some(worker)
}

pub(crate) fn run(
    id: u64,
    changes: u64,
    slots: &[f32],
    mode: u32,
    out: &mut [f32],
    sample: &mut Sampler<'_>,
) -> bool {
    let Some(worker) = recent_worker(id) else {
        return false;
    };
    let Ok(mut m) = worker.cpu.try_lock() else {
        return false;
    };
    match &mut *m {
        Cpu::Four(m) => evaluate(m, changes, slots, mode, out, sample),
        Cpu::Eight(m) => evaluate(m, changes, slots, mode, out, sample),
    }
}

fn evaluate<const N: usize>(
    m: &mut Machine<N>,
    changes: u64,
    slots: &[f32],
    mode: u32,
    out: &mut [f32],
    sample: &mut Sampler<'_>,
) -> bool {
    let Some(result) = out.first_chunk_mut::<16>() else {
        return false;
    };
    if mode > 16
        || !allowed(m.cost(), mode.count_ones() as usize, MAX_WORK)
        || !set(m, changes, slots)
    {
        return false;
    }
    if mode == 16 {
        let Some(v) = m.place() else { return false };
        *result = v;
    } else {
        for (channel, v) in result
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(m.run_with(mode, sample))
        {
            channel.copy_from_slice(&v[..4]);
        }
    }
    true
}

fn allowed(cost: f64, pixels: usize, budget: f64) -> bool {
    budget.is_finite() && cost.is_finite() && cost * pixels as f64 <= budget.min(MAX_WORK)
}

pub(crate) fn draw(
    id: u64,
    changes: u64,
    slots: &[f32],
    width: usize,
    out: &mut [f32],
    budget: f64,
    sample: &mut Sampler<'_>,
) -> bool {
    let Some(worker) = find::<Worker>(id) else {
        return false;
    };
    let Ok(mut m) = worker.cpu.try_lock() else {
        return false;
    };
    let Some(m) = m.eight() else {
        return false;
    };
    let (pixels, tail) = out.as_chunks_mut::<4>();
    if !(1..=16384).contains(&width)
        || pixels.is_empty()
        || !tail.is_empty()
        || pixels.len() > MAX_PIXELS
        || !pixels.len().is_multiple_of(width)
        || pixels.len() / width > 16384
        || m.kind() != Kind::Fill
        || !allowed(m.cost(), pixels.len(), budget)
        || !set(m, changes, slots)
    {
        return false;
    }
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        m.row(0.5, y as f32 + 0.5, 1., row, sample)
    }
    true
}

use loom_shader_program::{Coverage, PlacedLayer, Placement, Target};

type Layer = Mutex<PlacedLayer>;
type Check = Mutex<Coverage<8>>;

pub(crate) fn layer(width: usize, height: usize) -> LoomBridgeAnswer {
    keep(|_| 0, || PlacedLayer::new(width, height).map(Mutex::new))
}

pub(crate) fn tile(id: u64, index: usize, out: &mut [f32]) -> Option<(usize, usize, usize)> {
    let layer = find::<Layer>(id)?;
    let layer = layer.try_lock().ok()?;
    let (start, width, pixels) = layer.tile(index)?;
    let values = pixels.as_flattened();
    out.get_mut(..values.len())?.copy_from_slice(values);
    Some((start, width, pixels.len()))
}

pub(crate) fn allocated(id: u64) -> Option<usize> {
    Some(find::<Layer>(id)?.try_lock().ok()?.allocated_pixels())
}

pub(crate) fn coverage(width: usize, height: usize, size: [f32; 2]) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || Coverage::<8>::new(width, height, size).map(Mutex::new),
    )
}

pub(crate) fn add(id: u64, placer: u64, count: usize, time: f32, args: &[f32]) -> bool {
    let Some((check, worker)) = find::<Check>(id).zip(find::<Worker>(placer)) else {
        return false;
    };
    let (Ok(mut coverage), Ok(mut placer)) = (check.try_lock(), worker.cpu.try_lock()) else {
        return false;
    };
    let Some(placer) = placer.eight() else {
        return false;
    };
    let (args, tail) = args.as_chunks::<4>();
    tail.is_empty()
        && allowed(placer.cost(), count, MAX_WORK)
        && coverage.add(placer, count, time, args)
}

pub(crate) struct Sprites {
    pub(crate) fragment: u64,
    pub(crate) placer: u64,
    pub(crate) count: usize,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) size: [f32; 2],
    pub(crate) time: f32,
}

impl Sprites {
    pub(crate) fn draw(&self, args: &[f32], target: Target<'_>, sample: &mut Sampler<'_>) -> bool {
        let Some((f, p)) = find::<Worker>(self.fragment).zip(find::<Worker>(self.placer)) else {
            return false;
        };
        let (Ok(mut fragment), Ok(mut placer)) = (f.cpu.try_lock(), p.cpu.try_lock()) else {
            return false;
        };
        let Some((fragment, placer)) = fragment.eight().zip(placer.eight()) else {
            return false;
        };
        let (arguments, tail) = args.as_chunks::<4>();
        let Self {
            width,
            height,
            count,
            time,
            size,
            ..
        } = *self;
        if !tail.is_empty()
            || fragment.kind() != Kind::Instance
            || count > 16_384
            || !allowed(placer.cost(), count * 2, MAX_WORK)
            || !fragment.cost().is_finite()
        {
            return false;
        }
        let budget = MAX_WORK - placer.cost() * (count * 2) as f64;
        let coverage_limit = width.saturating_mul(height).saturating_mul(512);
        let limit = ((budget / fragment.cost().max(1.)) as usize).min(coverage_limit);
        let Some(mut coverage) = Coverage::for_draw(width, height, size, limit) else {
            return false;
        };
        if let Target::Layer(layer) = &target
            && !coverage.limit_layer(layer, MAX_PIXELS)
        {
            return false;
        }
        if !coverage.add(placer, count, time, arguments) {
            return false;
        }
        let job = Placement {
            width,
            height,
            count,
            time,
            size,
            arguments,
        };
        job.draw(fragment, placer, target, sample);
        true
    }

    pub(crate) fn layer(&self, args: &[f32], id: u64, sample: &mut Sampler<'_>) -> bool {
        let Some(layer) = find::<Layer>(id) else {
            return false;
        };
        let Ok(mut layer) = layer.try_lock() else {
            return false;
        };
        self.draw(args, Target::Layer(&mut layer), sample)
    }
}

fn quads(packed: &[f32], allow_nonfinite_args: bool) -> impl Iterator<Item = loom_shader_program::Quad> + '_ {
    (0..packed.len() / 20).filter_map(move |i| loom_shader_program::Quad::record(packed, i, allow_nonfinite_args))
}

pub(crate) fn workload(
    packed: &[f32],
    width: usize,
    height: usize,
    size: [f32; 2],
) -> (usize, f64, f64) {
    loom_shader_program::Quad::workload(quads(packed, false), width, height, size)
}

pub(crate) struct Atlas<'a> {
    pub allow_nonfinite_args: bool,
    pub pixels: &'a [u8],
    pub width: usize,
    pub linear: bool,
}

impl Atlas<'_> {
    fn valid(&self) -> bool {
        (1..=2048).contains(&self.width)
            && self.pixels.len().is_multiple_of(4 * self.width)
            && (1..=2048).contains(&(self.pixels.len() / (4 * self.width)))
            && self.pixels.len() <= (4 << 20)
    }

    fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        if !uv.iter().all(|x| x.is_finite()) {
            return [0.; 4];
        }
        let (width, height) = (self.width, self.pixels.len() / (self.width * 4));
        let [x, y] = [
            uv[0].clamp(0., 1.) * width as f32,
            uv[1].clamp(0., 1.) * height as f32,
        ];
        let texel = |at: usize| {
            let i = at * 4;
            [
                self.pixels[i + 2],
                self.pixels[i + 1],
                self.pixels[i],
                self.pixels[i + 3],
            ]
            .map(|ch| f32::from(ch) / 255.)
        };
        if !self.linear {
            return texel((y as usize).min(height - 1) * width + (x as usize).min(width - 1));
        }
        let (i, j) = ((x - 0.5).floor(), (y - 0.5).floor());
        let (fx, fy) = (x - 0.5 - i, y - 0.5 - j);
        let (left, right) = (i as usize, ((i + 1.) as usize).min(width - 1));
        let (top, bottom) = (
            j as usize * width,
            ((j + 1.) as usize).min(height - 1) * width,
        );
        let a = texel(top + left);
        let b = texel(top + right);
        let c = texel(bottom + left);
        let d = texel(bottom + right);
        std::array::from_fn(|k| {
            let upper = a[k] * (1. - fx) + b[k] * fx;
            let lower = c[k] * (1. - fx) + d[k] * fx;
            upper * (1. - fy) + lower * fy
        })
    }
}

pub(crate) fn bgra(rgba: &[f32], covers: bool, out: &mut [u8]) -> bool {
    if !rgba.len().is_multiple_of(4) || rgba.len() != out.len() {
        return false;
    }
    let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
    for (&[r, g, b, a], dst) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0)
    {
        let a = a.min(1.);
        let most = if covers { a } else { 1. };
        *dst = [
            byte(b.min(most)),
            byte(g.min(most)),
            byte(r.min(most)),
            byte(a),
        ];
    }
    true
}

pub(crate) fn records(
    id: u64,
    size: [f32; 2],
    width: usize,
    params: &[f32],
    packed: &[f32],
    atlas: Atlas<'_>,
    out: &mut [f32],
    sample: &mut Sampler<'_>,
) -> bool {
    let Some((&time, args)) = params.split_first() else {
        return false;
    };
    let (arguments, tail) = args.as_chunks::<4>();
    let (pixels, remainder) = out.as_chunks_mut::<4>();
    if !tail.is_empty()
        || !remainder.is_empty()
        || !(1..=16384).contains(&width)
        || !pixels.len().is_multiple_of(width)
        || arguments.len() > 8
        || !packed.len().is_multiple_of(20)
        || packed.len() > 20 * 16384
    {
        return false;
    }
    let height = pixels.len() / width;
    let count = packed.len() / 20;
    let scale = [width as f32 / size[0], height as f32 / size[1]];
    if !(1..=16384).contains(&height) || !scale.iter().all(|x| x.is_finite() && *x > 0.) {
        return false;
    }
    let records = || quads(packed, atlas.allow_nonfinite_args);
    let (_, boxes, covered) = loom_shader_program::Quad::workload(records(), width, height, size);
    if boxes > MAX_PIXELS as f64 || (!atlas.pixels.is_empty() && !atlas.valid()) {
        return false;
    }
    if id == 0 {
        return !atlas.pixels.is_empty()
            && loom_shader_program::Quad::textured(
                records(),
                width,
                size,
                arguments.first().copied().unwrap_or_default(),
                pixels,
                |uv| atlas.sample(uv),
            );
    }
    let Some(worker) = find::<Worker>(id) else {
        return false;
    };
    let Ok(mut fragment) = worker.cpu.try_lock() else {
        return false;
    };
    let Some(fragment) = fragment.eight() else {
        return false;
    };
    let work = fragment.cost() * covered;
    if !work.is_finite() || work > MAX_WORK {
        return false;
    }
    let mut read = |image, uv, detail| {
        if !atlas.pixels.is_empty() && image == loom_shader_program::Image::Input0 {
            atlas.sample(uv)
        } else {
            sample(image, uv, detail)
        }
    };
    Placement {
        width,
        height,
        count,
        time,
        size,
        arguments,
    }
    .draw_records(fragment, packed, pixels, &mut read, atlas.allow_nonfinite_args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::free;
    use loom_shader_program::{Binary, Expr, Function, Intrinsic, Stmt, Type};

    #[test]
    fn atlas_rejects_nonfinite_coordinates() {
        let atlas = Atlas { pixels: &[0, 0, 255, 255], width: 1, linear: true, allow_nonfinite_args: false };
        assert_eq!(atlas.sample([f32::NAN, 0.]), [0.; 4]);
        assert_eq!(atlas.sample([0., f32::INFINITY]), [0.; 4]);
    }

    #[test]
    fn glyph_plan_returns_original_indices_after_skipping_empty_paths() {
        use crate::border::loom_shader_glyph_plan;
        let mut output = [LoomGlyphCell::default(); 2];
        let input = [
            LoomGlyphMeasure::default(),
            LoomGlyphMeasure {
                x: -1.25,
                y: -3.25,
                width: 2.25,
                height: 3.75,
                has_ink: 1,
                ..Default::default()
            },
        ];
        let grid = loom_shader_glyph_plan(input.as_ptr(), 2, true, 2., output.as_mut_ptr(), 2);
        assert_eq!([grid.count, grid.columns], [1, 1]);
        assert_eq!([grid.width, grid.height], [12, 15]);
        let cell = &output[0];
        assert_eq!([cell.source, cell.x, cell.y], [1, 1, 1]);
        assert_eq!(cell.rect, [-2.5, -4.5, 5., 6.5]);
        assert_eq!(cell.uv, [1. / 12., 1. / 15., 10. / 12., 13. / 15.]);
        assert_eq!(cell.size, [5., 6.5]);
        assert_eq!(cell.offset, [0., -1.25]);

        let grid = loom_shader_glyph_plan(input.as_ptr(), 2, false, 1., output.as_mut_ptr(), 2);
        assert_eq!(grid.count, 2);
        assert_eq!([grid.cell_width, grid.cell_height], [5, 7]);
        assert_eq!([output[1].source, output[1].x, output[1].y], [1, 8, 2]);
        let out = output.as_mut_ptr();
        assert_eq!(
            loom_shader_glyph_plan(input.as_ptr(), 2, true, 2., out, 1).count,
            0
        );
        assert_eq!(
            loom_shader_glyph_plan(std::ptr::null(), 2, true, 2., out, 2).count,
            0
        );
        assert_eq!(
            loom_shader_glyph_plan(out.cast(), 2, true, 2., out, 2).count,
            0
        );
    }

    fn material() -> Program {
        let call = |k, x| Expr::Intrinsic(k, vec![x]);
        let op = |k, a, b| Expr::Binary(k, Box::new(a), Box::new(b));
        let part = |i, k| Expr::Swizzle(Box::new(Expr::Input(i)), vec![k]);
        let x = part(Input::SurfaceWorld, 0);
        let sum = op(
            Binary::Add,
            Expr::Local(0),
            call(
                Intrinsic::Sin,
                op(Binary::Multiply, x.clone(), Expr::Local(0)),
            ),
        );
        let far = op(
            Binary::Greater,
            Expr::Local(0),
            part(Input::SurfaceNormal, 1),
        );
        let color = [
            Expr::Local(0),
            call(Intrinsic::Fract, x.clone()),
            op(
                Binary::Divide,
                Expr::Input(Input::Time),
                part(Input::SurfaceColor, 3),
            ),
            Expr::Swizzle(Box::new(Expr::Argument(Box::new(Expr::Int(3)))), vec![2]),
        ];
        let body = vec![
            Stmt::Assign(0, vec![], part(Input::SurfaceScreen, 1)),
            Stmt::Loop {
                slot: 1,
                start: 0,
                count: 6,
                step: 1,
                body: vec![
                    Stmt::Branch(far, vec![Stmt::Exit], vec![]),
                    Stmt::Assign(0, vec![], sum),
                ],
            },
            Stmt::Branch(
                op(Binary::Less, x.clone(), Expr::Float(-2.)),
                vec![Stmt::Result(Some(Expr::Construct(
                    Type::FLOAT4,
                    vec![call(Intrinsic::Floor, x)],
                )))],
                vec![],
            ),
            Stmt::Result(Some(Expr::Construct(Type::FLOAT4, color.into()))),
        ];
        Program {
            kind: Kind::Material,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![Type::FLOAT, Type::INT],
                returns: Type::FLOAT4,
                body,
            }],
        }
    }

    #[test]
    fn four_points_of_a_material_get_the_colors_of_single_points() {
        let program = material();
        let mut single = Machine::<1>::new(&program).unwrap();
        let shader = Prepared {
            program,
            work: OnceLock::new(),
            machine: OnceLock::new(),
        };
        let shader = keep(|_| 0, || Some(Arc::new(shader)));
        let worker = machine(shader.id);
        let mut about = [0; 3];
        assert!(info(worker.id, &mut about));
        assert_eq!(about[2], 4 * single.register_bytes() as u64);
        let mut slots = vec![[0f32; 4]; 8 + Input::ALL.len() * 4 + 5];
        let mut seed = 7u32;
        let mut hits = [0; 3];
        for round in 0..2000 {
            for v in slots.as_flattened_mut() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = (seed >> 8) as f32 / 1_048_576. - 8.;
            }
            let mask = round % 15 + 1;
            let mut out = [0.; 16];
            let changes = (1 << (8 + Input::ALL.len())) - 1;
            assert!(run(
                worker.id,
                changes,
                slots.as_flattened(),
                mask,
                &mut out,
                &mut |_, _, _| [0.; 4]
            ));
            for lane in (0..4).filter(|lane| mask >> lane & 1 != 0) {
                for (i, &input) in Input::ALL.iter().enumerate() {
                    let rows = &slots[8 + 4 * i..][..input.ty().components()];
                    let values: Vec<_> = rows.iter().map(|row| [row[lane]]).collect();
                    single.set_lanes(input, &values);
                }
                (0..8).for_each(|i| single.set_argument(i, slots[i]));
                let expected = single.run(1).map(|v| v[0].to_bits());
                assert_eq!(
                    expected,
                    std::array::from_fn(|k| out[4 * k + lane].to_bits()),
                    "{round} {lane}"
                );
                let place = 8 + 4 * Input::SurfaceWorld as usize;
                hits[if slots[place][lane] < -2. {
                    0
                } else {
                    1 + usize::from(out[lane] > 1.)
                }] += 1;
            }
        }
        assert!(hits.iter().all(|&n| n > 300), "{hits:?}");
        assert!(!run(
            worker.id,
            0,
            slots.as_flattened(),
            16,
            &mut [0.; 16],
            &mut |_, _, _| [0.; 4]
        ));
        assert!(!draw(
            worker.id,
            0,
            slots.as_flattened(),
            2,
            &mut [0.; 16],
            1e6,
            &mut |_, _, _| [0.; 4]
        ));
        assert!(free(worker.id) && free(shader.id));
    }

    #[test]
    fn identical_live_records_share_code_but_never_own_the_last_reference() {
        const L: u64 = 1 << 32;
        let words = [
            3,
            L,
            L,
            L + 1,
            2 * L + 5,
            0,
            L,
            48,
            L + 1,
            L + 2,
            3,
            L + 3,
            13,
            48,
            L + 2,
            0,
            22,
        ];
        let first = program(Some(&words), 0);
        let second = program(Some(&words), 0);
        let typed = program(Some(&words), 1);
        let a = find::<Shader>(first.id).unwrap();
        let b = find::<Shader>(second.id).unwrap();
        assert!(Arc::ptr_eq(a.as_ref(), b.as_ref()));
        assert!(!Arc::ptr_eq(
            a.as_ref(),
            find::<Shader>(typed.id).unwrap().as_ref()
        ));
        let weak = Arc::downgrade(a.as_ref());
        let worker = machine(first.id);
        drop((a, b));
        for id in [first.id, second.id, typed.id] {
            assert!(free(id));
        }
        assert!(weak.upgrade().is_some());
        assert!(free(worker.id));
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn each_thread_finds_its_machines_until_they_are_freed() {
        let shader = Prepared {
            program: material(),
            work: OnceLock::new(),
            machine: OnceLock::new(),
        };
        let shader = keep(|_| 0, || Some(Arc::new(shader)));
        let workers: [u64; 40] = std::array::from_fn(|_| machine(shader.id).id);
        let slots = vec![[0.5f32; 4]; 8 + Input::ALL.len() * 4 + 5];
        let call = |id, y: f32, changes| {
            let mut slots = slots.clone();
            slots[8 + 4 * Input::SurfaceScreen as usize + 1] = [y; 4];
            let mut out = [0.; 16];
            run(
                id,
                changes,
                slots.as_flattened(),
                15,
                &mut out,
                &mut |_, _, _| [0.; 4],
            )
            .then(|| out.map(f32::to_bits))
        };
        let all = (1 << (8 + Input::ALL.len())) - 1;
        let pass = |changes| {
            std::thread::scope(|scope| {
                let threads: Vec<_> = workers
                    .chunks(10)
                    .enumerate()
                    .map(|(t, ids)| {
                        scope.spawn(move || {
                            ids.iter()
                                .enumerate()
                                .map(|(i, &id)| call(id, (t * 10 + i) as f32 / 64., changes))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                threads
                    .into_iter()
                    .flat_map(|t| t.join().unwrap())
                    .collect::<Vec<_>>()
            })
        };
        let first = pass(all);
        assert!(first.iter().all(Option::is_some));
        assert!((1..first.len()).all(|i| first[i] != first[i - 1]));
        assert_eq!(pass(0), first);
        for (i, &id) in workers.iter().enumerate() {
            assert_eq!(call(id, 0., 0), first[i]);
            assert_eq!(call(id, 0., 0), first[i]);
            let held = recent_worker(id).unwrap();
            assert!(free(id));
            assert_eq!(Arc::strong_count(&held), 1);
            drop(held);
            assert_eq!(call(id, 0., all), None);
        }
        assert!(free(shader.id));
    }
}
