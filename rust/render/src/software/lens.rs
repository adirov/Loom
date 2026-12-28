use super::{PaintError, Painter, corners};
use crate::{
    geometry::{Affine, Edges},
    list::Error,
    picture_layer::PictureLayer,
};
use loom_glass::{
    half_round, layout as ul,
    program::{MAGIC, MAX_BYTES, MAX_IMAGES, MAX_SIDE, MAX_STEPS, MAX_TEXTURES},
};
use loom_pixels::{Area, Image, polygon_coverage};
use std::sync::OnceLock;

const MAX_TOTAL_STEPS: usize = 1024;
const MAX_TEXTURE_BYTES: u64 = 1 << 30;
const MAX_BINDINGS: usize = 9;
const MAX_UNIFORM: usize = 16384;
const MAX_STORAGE: usize = 1 << 16;
const MAX_WORKGROUPS: u32 = (MAX_SIDE as u32).div_ceil(8) + 1;
const MAX_COORDINATE: f32 = 1e6;
const MAX_ELEMENTS: f32 = 16.;
const MAX_SEGMENTS: f32 = 2048.;
const MAX_SIGMA: f32 = 32.;
const EPS: f32 = 0.00010001659393310547;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Rgba8,
    Rgba16F,
    R32F,
    R8,
}

impl Format {
    fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Rgba8),
            1 => Some(Self::Rgba16F),
            2 => Some(Self::R32F),
            3 => Some(Self::R8),
            _ => None,
        }
    }

    fn bytes_per_texel(self) -> u64 {
        match self {
            Self::Rgba8 | Self::R32F => 4,
            Self::Rgba16F => 8,
            Self::R8 => 1,
        }
    }
}

#[derive(Clone, Copy)]
struct TextureDesc {
    width: u32,
    height: u32,
    format: Format,
    mips: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Frame,
    Texture(usize, u32),
    Image,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Blend {
    Replace,
    SourceOver,
}

enum Binding {
    Frame,
    Texture(usize),
    TextureMip(usize, u32),
    Image(usize),
    LinearSampler,
    Uniform(Vec<f32>),
    Storage(Vec<f32>),
    Target,
}

enum StepKind {
    Compute { workgroups: [u32; 2] },
    Draw { blend: Blend, area: Option<[f32; 4]> },
}

struct Step {
    entry: u32,
    target: Target,
    kind: StepKind,
    bindings: Vec<Binding>,
}

enum ImageContent {
    Pixels(Vec<u8>),
    Steps {
        textures: Vec<TextureDesc>,
        steps: Vec<Step>,
    },
}

struct ImageDef {
    desc: TextureDesc,
    content: ImageContent,
}

struct Program {
    bounds: [f32; 4],
    textures: Vec<TextureDesc>,
    images: Vec<ImageDef>,
    steps: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Sampled,
    Loaded,
    Sampler,
    Uniform(usize),
    Storage(usize),
    Output(Format),
}

const GLASS_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Sampler,
    Slot::Uniform(332),
    Slot::Uniform(52),
    Slot::Sampled,
    Slot::Uniform(4),
];
const CONTROL_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Sampler,
    Slot::Uniform(332),
    Slot::Uniform(52),
    Slot::Sampled,
    Slot::Uniform(4),
    Slot::Uniform(84),
    Slot::Sampled,
    Slot::Loaded,
];
const PYRAMID8_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Output(Format::Rgba8),
    Slot::Uniform(16),
    Slot::Sampler,
];
const PYRAMID16_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Output(Format::Rgba16F),
    Slot::Uniform(16),
    Slot::Sampler,
];
const OPACITY_SLOTS: &[Slot] = &[Slot::Sampled, Slot::Sampled, Slot::Uniform(4)];

fn entry_spec(shader: u32, entry: u32) -> Option<(bool, &'static [Slot])> {
    use Format::{R32F, Rgba16F, Rgba8};
    use Slot::{Loaded, Output, Storage, Uniform};
    Some(match (shader, entry) {
        (1, 1) | (2, 2) | (2, 3) => (false, GLASS_SLOTS),
        (3, 4..=9) => (false, CONTROL_SLOTS),
        (4, 10..=13) => (true, PYRAMID8_SLOTS),
        (5, 10..=13) => (true, PYRAMID16_SLOTS),
        (6, 14) => (true, &[Storage(8196), Output(R32F)]),
        (6, 15) => (true, &[Uniform(16), Output(R32F), Loaded]),
        (6, 16) => (true, &[Uniform(16), Output(Rgba16F), Loaded, Loaded]),
        (6, 17) | (6, 18) => (true, &[Uniform(16), Output(Rgba16F)]),
        (6, 19) => (true, &[Uniform(16), Output(Rgba16F), Loaded, Loaded]),
        (6, 20) => (true, &[Uniform(16), Output(Rgba16F), Loaded]),
        (7, 21) | (7, 22) => (false, OPACITY_SLOTS),
        (8, 23) => (true, &[Uniform(4), Output(Rgba8), Loaded]),
        (8, 24) => (true, &[Uniform(4), Output(Rgba8), Loaded, Loaded]),
        (8, 25) => (true, &[Uniform(4), Output(R32F), Loaded, Loaded]),
        _ => return None,
    })
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.rest.split_at_checked(len)?;
        self.rest = tail;
        Some(head)
    }

    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn words<const N: usize>(&mut self) -> Option<[u32; N]> {
        let data = self.take(N * 4)?.as_chunks::<4>().0;
        Some(std::array::from_fn(|i| u32::from_le_bytes(data[i])))
    }

    fn wide(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn fits(&self, count: usize, limit: usize, record: usize) -> Option<usize> {
        (count <= limit && count * record <= self.rest.len()).then_some(count)
    }

    fn floats(data: &[u8]) -> Vec<f32> {
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|w| f32::from_le_bytes(*w))
            .collect()
    }
}

#[derive(Default)]
struct Budget {
    steps: usize,
    texture_bytes: u64,
}

impl Budget {
    fn add_texture(&mut self, desc: TextureDesc) -> Option<u64> {
        let (w, h) = (u64::from(desc.width), u64::from(desc.height));
        let texels: u64 = (0..desc.mips)
            .map(|mip| (w >> mip).max(1) * (h >> mip).max(1))
            .sum();
        let bytes = texels * desc.format.bytes_per_texel();
        self.texture_bytes = self.texture_bytes.checked_add(bytes)?;
        (self.texture_bytes <= MAX_TEXTURE_BYTES).then_some(bytes)
    }

    fn add_steps(&mut self, count: usize) -> Option<()> {
        self.steps = self.steps.checked_add(count)?;
        (self.steps <= MAX_TOTAL_STEPS).then_some(())
    }
}

fn read_texture(reader: &mut Reader<'_>, budget: &mut Budget) -> Option<(TextureDesc, u64)> {
    let [width, height, format, mips] = reader.words()?;
    let format = Format::from_u32(format)?;
    let sized = (1..=MAX_SIDE as u32).contains(&width) && (1..=MAX_SIDE as u32).contains(&height);
    let chain = 32 - width.max(height).leading_zeros();
    if !sized || !(1..=chain).contains(&mips) {
        return None;
    }
    let desc = TextureDesc {
        width,
        height,
        format,
        mips,
    };
    let bytes = budget.add_texture(desc)?;
    Some((desc, bytes))
}

fn read_bounds(words: [u32; 4]) -> Option<[f32; 4]> {
    let v = words.map(f32::from_bits);
    let ok = v[0].abs() <= MAX_COORDINATE
        && v[1].abs() <= MAX_COORDINATE
        && (0. ..=MAX_COORDINATE).contains(&v[2])
        && (0. ..=MAX_COORDINATE).contains(&v[3]);
    ok.then_some(v)
}

fn read_steps(
    reader: &mut Reader<'_>,
    count: usize,
    textures: &[TextureDesc],
    images: &[TextureDesc],
    image_format: Option<Format>,
    budget: &mut Budget,
) -> Option<Vec<Step>> {
    budget.add_steps(count)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let [kind, shader, entry, target_kind, target_index, target_mip] = reader.words()?;
        let (is_compute, slots) = entry_spec(shader, entry)?;
        let (target, written) = match (target_kind, target_index, target_mip) {
            (0, 0, 0) if image_format.is_none() => (Target::Frame, None),
            (1, index, mip) => {
                let desc = textures.get(index as usize)?;
                if mip >= desc.mips {
                    return None;
                }
                (Target::Texture(index as usize, mip), Some(desc.format))
            }
            (2, 0, 0) if image_format.is_some() => (Target::Image, image_format),
            _ => return None,
        };
        let (step_kind, binding_count) = match (kind, is_compute) {
            (0, true) => {
                let [wg_x, wg_y, binding_count] = reader.words()?;
                if written.is_none()
                    || !(1..=MAX_WORKGROUPS).contains(&wg_x)
                    || !(1..=MAX_WORKGROUPS).contains(&wg_y)
                {
                    return None;
                }
                (StepKind::Compute { workgroups: [wg_x, wg_y] }, binding_count)
            }
            (1, false) => {
                let [blend, first, count, has_area, x, y, w, h, binding_count] = reader.words()?;
                let blend = match blend {
                    0 => Blend::Replace,
                    1 => Blend::SourceOver,
                    _ => return None,
                };
                let area = match has_area {
                    0 => None,
                    1 => Some(read_bounds([x, y, w, h])?),
                    _ => return None,
                };
                let drawable = matches!(written, None | Some(Format::Rgba8 | Format::Rgba16F));
                if !drawable
                    || first > 4
                    || !(1..=4).contains(&count)
                    || (written.is_none() && area.is_none())
                {
                    return None;
                }
                (StepKind::Draw { blend, area }, binding_count)
            }
            _ => return None,
        };
        if reader.fits(binding_count as usize, MAX_BINDINGS, 4)? != slots.len() {
            return None;
        }
        let mut bindings = Vec::with_capacity(slots.len());
        for (slot_index, &slot) in slots.iter().enumerate() {
            let binding = match slot {
                Slot::Sampled | Slot::Loaded => match reader.word()? {
                    0 if image_format.is_none() => Binding::Frame,
                    1 => {
                        let index = reader.word()? as usize;
                        let desc = textures.get(index)?;
                        if (slot == Slot::Sampled && desc.format == Format::R32F)
                            || matches!(target, Target::Texture(w, _) if w == index)
                        {
                            return None;
                        }
                        Binding::Texture(index)
                    }
                    2 => {
                        let [index, mip] = reader.words()?;
                        let index = index as usize;
                        let desc = textures.get(index)?;
                        if mip >= desc.mips
                            || (slot == Slot::Sampled && desc.format == Format::R32F)
                            || target == Target::Texture(index, mip)
                        {
                            return None;
                        }
                        Binding::TextureMip(index, mip)
                    }
                    3 => {
                        let img = reader.word()? as usize;
                        let desc = images.get(img)?;
                        if slot == Slot::Sampled && desc.format == Format::R32F {
                            return None;
                        }
                        Binding::Image(img)
                    }
                    _ => return None,
                },
                Slot::Sampler => {
                    if reader.word()? != 4 {
                        return None;
                    }
                    Binding::LinearSampler
                }
                Slot::Uniform(min_len) => {
                    let [tag, len] = reader.words()?;
                    let len = len as usize;
                    if tag != 5 || len < min_len || len > MAX_UNIFORM || !len.is_multiple_of(4) {
                        return None;
                    }
                    let data = reader.take(len * 4)?;
                    let floats = Reader::floats(data);
                    if len > ul::ELEMENT_COUNT && !(0. ..=MAX_ELEMENTS).contains(&floats[ul::ELEMENT_COUNT]) {
                        return None;
                    }
                    if entry == 15 && slot_index == 0 && !(0. ..=MAX_SIGMA).contains(&floats[2]) {
                        return None;
                    }
                    Binding::Uniform(floats)
                }
                Slot::Storage(min_len) => {
                    let [tag, len] = reader.words()?;
                    let len = len as usize;
                    if tag != 6 || len == 0 || len < min_len || len > MAX_STORAGE || !len.is_multiple_of(4) {
                        return None;
                    }
                    let data = reader.take(len * 4)?;
                    let floats = Reader::floats(data);
                    if !(0. ..=MAX_SEGMENTS).contains(&floats[0]) {
                        return None;
                    }
                    Binding::Storage(floats)
                }
                Slot::Output(format) => {
                    if reader.word()? != 7 || written != Some(format) {
                        return None;
                    }
                    Binding::Target
                }
            };
            bindings.push(binding);
        }
        out.push(Step {
            entry,
            target,
            kind: step_kind,
            bindings,
        });
    }
    Some(out)
}

fn decode(bytes: &[u8]) -> Option<Program> {
    if bytes.len() > MAX_BYTES as usize {
        return None;
    }
    let mut reader = Reader { rest: bytes };
    let [magic, x, y, w, h, tex_count, img_count, step_count] = reader.words()?;
    if magic != MAGIC {
        return None;
    }
    let bounds = read_bounds([x, y, w, h])?;
    if !(bounds[2] > 0. && bounds[2] <= MAX_SIDE as f32 && bounds[3] > 0. && bounds[3] <= MAX_SIDE as f32) {
        return None;
    }
    let tex_count = reader.fits(tex_count as usize, MAX_TEXTURES, 16)?;
    let img_count = reader.fits(img_count as usize, MAX_IMAGES, 32)?;
    let step_count = reader.fits(step_count as usize, MAX_STEPS, 40)?;
    let mut budget = Budget::default();
    let mut textures = Vec::with_capacity(tex_count);
    for _ in 0..tex_count {
        textures.push(read_texture(&mut reader, &mut budget)?.0);
    }
    let mut images = Vec::with_capacity(img_count);
    let mut image_descs = Vec::with_capacity(img_count);
    let mut ids = Vec::with_capacity(img_count);
    for _ in 0..img_count {
        let id = reader.wide()?;
        if ids.contains(&id) {
            return None;
        }
        ids.push(id);
        let (desc, tex_bytes) = read_texture(&mut reader, &mut budget)?;
        let content = match reader.word()? {
            0 => {
                let len = reader.word()? as usize;
                if desc.mips != 1 || len as u64 != tex_bytes {
                    return None;
                }
                let (pixels, _) = reader.take(len.next_multiple_of(4))?.split_at(len);
                ImageContent::Pixels(pixels.to_vec())
            }
            1 => {
                let inner_tex_count = reader.word()? as usize;
                let inner_tex_count = reader.fits(inner_tex_count, MAX_TEXTURES, 16)?;
                let mut inner_textures = Vec::with_capacity(inner_tex_count);
                for _ in 0..inner_tex_count {
                    inner_textures.push(read_texture(&mut reader, &mut budget)?.0);
                }
                let inner_step_count = reader.word()? as usize;
                let inner_step_count = reader.fits(inner_step_count, MAX_STEPS, 40)?;
                let inner_steps = read_steps(
                    &mut reader,
                    inner_step_count,
                    &inner_textures,
                    &image_descs,
                    Some(desc.format),
                    &mut budget,
                )?;
                ImageContent::Steps {
                    textures: inner_textures,
                    steps: inner_steps,
                }
            }
            _ => return None,
        };
        image_descs.push(desc);
        images.push(ImageDef { desc, content });
    }
    let steps = read_steps(&mut reader, step_count, &textures, &image_descs, None, &mut budget)?;
    if !reader.rest.is_empty() {
        return None;
    }
    Some(Program {
        bounds,
        textures,
        images,
        steps,
    })
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = (h >> 10) & 0x1f;
    let frac = u32::from(h & 0x03ff);
    let bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let shift = frac.leading_zeros() - 21;
            let mant = (frac << shift) & 0x03ff;
            let e = 127 - 14 - shift;
            sign | (e << 23) | (mant << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (frac << 13)
    } else {
        sign | ((u32::from(exp) + 127 - 15) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

enum MipData {
    Rgba8(Vec<u8>),
    Rgba16F(Vec<f32>),
    R32F(Vec<f32>),
    R8(Vec<u8>),
}

struct Mip {
    width: usize,
    height: usize,
    data: MipData,
}

impl Mip {
    fn new(width: usize, height: usize, format: Format) -> Self {
        let len = width * height;
        let data = match format {
            Format::Rgba8 => MipData::Rgba8(vec![0; len * 4]),
            Format::Rgba16F => MipData::Rgba16F(vec![0.; len * 4]),
            Format::R32F => MipData::R32F(vec![0.; len]),
            Format::R8 => MipData::R8(vec![0; len]),
        };
        Self { width, height, data }
    }

    fn from_bytes(desc: TextureDesc, bytes: &[u8]) -> Self {
        let (width, height) = (desc.width as usize, desc.height as usize);
        let data = match desc.format {
            Format::Rgba8 => MipData::Rgba8(bytes.to_vec()),
            Format::Rgba16F => MipData::Rgba16F(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| f16_to_f32(u16::from_le_bytes(pair)))
                    .collect(),
            ),
            Format::R32F => MipData::R32F(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&word| f32::from_le_bytes(word))
                    .collect(),
            ),
            Format::R8 => MipData::R8(bytes.to_vec()),
        };
        Self { width, height, data }
    }

    #[inline]
    fn get_unchecked(&self, x: usize, y: usize) -> [f32; 4] {
        let i = y * self.width + x;
        match &self.data {
            MipData::Rgba8(b) => {
                let p = &b[i * 4..i * 4 + 4];
                [
                    f32::from(p[0]) / 255.,
                    f32::from(p[1]) / 255.,
                    f32::from(p[2]) / 255.,
                    f32::from(p[3]) / 255.,
                ]
            }
            MipData::Rgba16F(f) => [f[i * 4], f[i * 4 + 1], f[i * 4 + 2], f[i * 4 + 3]],
            MipData::R32F(f) => [f[i], 0., 0., 1.],
            MipData::R8(b) => [f32::from(b[i]) / 255., 0., 0., 1.],
        }
    }

    #[inline]
    fn load(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return [0.; 4];
        }
        self.get_unchecked(x as usize, y as usize)
    }

    #[inline]
    fn load_clamped(&self, x: i32, y: i32) -> [f32; 4] {
        let cx = x.clamp(0, self.width as i32 - 1) as usize;
        let cy = y.clamp(0, self.height as i32 - 1) as usize;
        self.get_unchecked(cx, cy)
    }

    #[inline]
    fn sample_linear(&self, uv: [f32; 2]) -> [f32; 4] {
        let u = uv[0].clamp(0., 1.) * self.width as f32 - 0.5;
        let v = uv[1].clamp(0., 1.) * self.height as f32 - 0.5;
        let ix = u.floor() as i32;
        let iy = v.floor() as i32;
        let fx = u - ix as f32;
        let fy = v - iy as f32;
        let w = self.width as i32 - 1;
        let h = self.height as i32 - 1;
        let x0 = ix.clamp(0, w) as usize;
        let x1 = (ix + 1).clamp(0, w) as usize;
        let y0 = iy.clamp(0, h) as usize;
        let y1 = (iy + 1).clamp(0, h) as usize;
        let c00 = self.get_unchecked(x0, y0);
        let c10 = self.get_unchecked(x1, y0);
        let c01 = self.get_unchecked(x0, y1);
        let c11 = self.get_unchecked(x1, y1);
        let top = mix4(c00, c10, fx);
        let bot = mix4(c01, c11, fx);
        mix4(top, bot, fy)
    }

    #[inline]
    fn store(&mut self, x: usize, y: usize, v: [f32; 4]) {
        let i = y * self.width + x;
        match &mut self.data {
            MipData::Rgba8(b) => {
                b[i * 4] = to_u8(v[0]);
                b[i * 4 + 1] = to_u8(v[1]);
                b[i * 4 + 2] = to_u8(v[2]);
                b[i * 4 + 3] = to_u8(v[3]);
            }
            MipData::Rgba16F(f) => {
                f[i * 4] = half_round(v[0]);
                f[i * 4 + 1] = half_round(v[1]);
                f[i * 4 + 2] = half_round(v[2]);
                f[i * 4 + 3] = half_round(v[3]);
            }
            MipData::R32F(f) => f[i] = v[0],
            MipData::R8(b) => b[i] = to_u8(v[0]),
        }
    }
}

struct TextureBuf {
    mips: Vec<Mip>,
}

impl TextureBuf {
    fn new(desc: TextureDesc) -> Self {
        let mips = (0..desc.mips)
            .map(|mip| {
                Mip::new(
                    (desc.width >> mip).max(1) as usize,
                    (desc.height >> mip).max(1) as usize,
                    desc.format,
                )
            })
            .collect();
        Self { mips }
    }

    fn from_bytes(desc: TextureDesc, bytes: &[u8]) -> Self {
        Self {
            mips: vec![Mip::from_bytes(desc, bytes)],
        }
    }

    #[inline]
    fn dims(&self) -> [usize; 2] {
        [self.mips[0].width, self.mips[0].height]
    }

    #[inline]
    fn load(&self, x: i32, y: i32, mip: usize) -> [f32; 4] {
        self.mips[mip].load(x, y)
    }

    #[inline]
    fn sample_level(&self, uv: [f32; 2], lod: f32) -> [f32; 4] {
        let count = self.mips.len();
        if count == 1 || lod <= 0. {
            return self.mips[0].sample_linear(uv);
        }
        let max_mip = (count - 1) as f32;
        let l = lod.clamp(0., max_mip);
        let m0 = l.floor() as usize;
        let m1 = (m0 + 1).min(count - 1);
        let f = l - m0 as f32;
        if f == 0. || m0 == m1 {
            self.mips[m0].sample_linear(uv)
        } else {
            mix4(
                self.mips[m0].sample_linear(uv),
                self.mips[m1].sample_linear(uv),
                f,
            )
        }
    }
}

struct FrameBuf {
    full: [usize; 2],
    origin: [i32; 2],
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl FrameBuf {
    #[inline]
    fn get_clamped(&self, x: i32, y: i32) -> [f32; 4] {
        let lx = x.wrapping_sub(self.origin[0]).clamp(0, self.width as i32 - 1) as usize;
        let ly = y.wrapping_sub(self.origin[1]).clamp(0, self.height as i32 - 1) as usize;
        let i = (ly * self.width + lx) * 4;
        [
            f32::from(self.rgba[i]) / 255.,
            f32::from(self.rgba[i + 1]) / 255.,
            f32::from(self.rgba[i + 2]) / 255.,
            f32::from(self.rgba[i + 3]) / 255.,
        ]
    }

    #[inline]
    fn load(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.full[0] as i32 || y >= self.full[1] as i32 {
            return [0.; 4];
        }
        let lx = x - self.origin[0];
        let ly = y - self.origin[1];
        if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
            return [0.; 4];
        }
        let i = (ly as usize * self.width + lx as usize) * 4;
        [
            f32::from(self.rgba[i]) / 255.,
            f32::from(self.rgba[i + 1]) / 255.,
            f32::from(self.rgba[i + 2]) / 255.,
            f32::from(self.rgba[i + 3]) / 255.,
        ]
    }

    #[inline]
    fn sample_linear(&self, uv: [f32; 2]) -> [f32; 4] {
        let u = uv[0].clamp(0., 1.) * self.full[0] as f32 - 0.5;
        let v = uv[1].clamp(0., 1.) * self.full[1] as f32 - 0.5;
        let ix = u.floor() as i32;
        let iy = v.floor() as i32;
        let fx = u - ix as f32;
        let fy = v - iy as f32;
        let w = self.full[0] as i32 - 1;
        let h = self.full[1] as i32 - 1;
        let x0 = ix.clamp(0, w);
        let x1 = (ix + 1).clamp(0, w);
        let y0 = iy.clamp(0, h);
        let y1 = (iy + 1).clamp(0, h);
        let c00 = self.get_clamped(x0, y0);
        let c10 = self.get_clamped(x1, y0);
        let c01 = self.get_clamped(x0, y1);
        let c11 = self.get_clamped(x1, y1);
        mix4(mix4(c00, c10, fx), mix4(c01, c11, fx), fy)
    }

    #[inline]
    fn store(&mut self, x: i32, y: i32, v: [f32; 4], blend: Blend) {
        let lx = x - self.origin[0];
        let ly = y - self.origin[1];
        if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
            return;
        }
        let i = (ly as usize * self.width + lx as usize) * 4;
        let out = match blend {
            Blend::Replace => v,
            Blend::SourceOver => {
                let s = v.map(|c| c.clamp(0., 1.));
                let inv = 1. - s[3];
                [
                    s[0] + f32::from(self.rgba[i]) / 255. * inv,
                    s[1] + f32::from(self.rgba[i + 1]) / 255. * inv,
                    s[2] + f32::from(self.rgba[i + 2]) / 255. * inv,
                    s[3] + f32::from(self.rgba[i + 3]) / 255. * inv,
                ]
            }
        };
        self.rgba[i] = to_u8(out[0]);
        self.rgba[i + 1] = to_u8(out[1]);
        self.rgba[i + 2] = to_u8(out[2]);
        self.rgba[i + 3] = to_u8(out[3]);
    }
}

#[derive(Clone, Copy)]
enum TexRef<'a> {
    Frame(&'a FrameBuf),
    Texture(&'a TextureBuf),
    Mip(&'a Mip),
}

impl TexRef<'_> {
    #[inline]
    fn dims(self) -> [usize; 2] {
        match self {
            Self::Frame(f) => f.full,
            Self::Texture(t) => t.dims(),
            Self::Mip(m) => [m.width, m.height],
        }
    }

    #[inline]
    fn load(self, x: i32, y: i32) -> [f32; 4] {
        match self {
            Self::Frame(f) => f.load(x, y),
            Self::Texture(t) => t.load(x, y, 0),
            Self::Mip(m) => m.load(x, y),
        }
    }

    #[inline]
    fn load_clamped(self, x: i32, y: i32) -> [f32; 4] {
        match self {
            Self::Frame(f) => f.get_clamped(
                x.clamp(0, f.full[0] as i32 - 1),
                y.clamp(0, f.full[1] as i32 - 1),
            ),
            Self::Texture(t) => t.mips[0].load_clamped(x, y),
            Self::Mip(m) => m.load_clamped(x, y),
        }
    }

    #[inline]
    fn sample_level(self, uv: [f32; 2], lod: f32) -> [f32; 4] {
        match self {
            Self::Frame(f) => f.sample_linear(uv),
            Self::Texture(t) => t.sample_level(uv, lod),
            Self::Mip(m) => m.sample_linear(uv),
        }
    }
}

#[inline]
fn saturate(x: f32) -> f32 {
    x.clamp(0., 1.)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn mix2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t)]
}

#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

#[inline]
fn mix4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        mix(a[0], b[0], t),
        mix(a[1], b[1], t),
        mix(a[2], b[2], t),
        mix(a[3], b[3], t),
    ]
}

#[inline]
fn add4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline]
fn scale4(a: [f32; 4], s: f32) -> [f32; 4] {
    [a[0] * s, a[1] * s, a[2] * s, a[3] * s]
}

#[inline]
fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn unit(x: [f32; 2]) -> [f32; 2] {
    let l = dot2(x, x);
    if l > 0. {
        let inv = 1. / l.max(1e-30).sqrt();
        [x[0] * inv, x[1] * inv]
    } else {
        [0., 0.]
    }
}

#[inline]
fn ramp(x: f32, a: f32, b: f32) -> f32 {
    if a == b {
        0.
    } else {
        saturate(x * (1. / (b - a)) - a / (b - a))
    }
}

#[inline]
fn supercircle_sdf(q: [f32; 2], h: [f32; 2], r: f32, s: [f32; 2]) -> [f32; 3] {
    let ra = r.abs();
    let big_r = ra * 1.528665;
    let e = [
        mix(big_r, ra, s[0].max(s[1])) + (q[0] - h[0]),
        mix(big_r, ra, s[0].max(s[1])) + (q[1] - h[1]),
    ];
    let n = unit([e[0].max(0.), e[1].max(0.)]);
    let ax = if e[0] > e[1] { [1., 0.] } else { [0., 1.] };
    let g = if n[0] + n[1] > 0. { n } else { ax };
    if big_r == 0. {
        return [e[0].max(e[1]).min(0.), g[0], g[1]];
    }
    let u = [
        ((q[0] - h[0] + big_r) / big_r).max(0.),
        ((q[1] - h[1] + big_r) / big_r).max(0.),
    ];
    let big_l = dot2(u, u).sqrt();
    let mx = u[0].max(u[1]);
    let t = if mx == 0. {
        0.
    } else {
        saturate(u[0].min(u[1]) / mx.max(1e-30))
    };
    let poly = (((3.15601 - t * 0.926054) * t - 3.64122) * t + 1.26803) * t + 0.268531;
    let a = (big_l + 1.) - 1. / (1. - ((t * t) * saturate(big_l)) * poly);
    let w2 = [
        (u[0] * 1.528665 - 0.528665).max(0.),
        (u[1] * 1.528665 - 0.528665).max(0.),
    ];
    let b = dot2(w2, w2).sqrt() * 0.65416557 + 0.34583443;
    let sg = if u[1] > u[0] { 1. } else { -1. };
    let wb = saturate((0.5 - sg) + sg * t);
    let m = mix(mix(a, b, s[0]), mix(a, b, s[1]), wb) - 1.;
    [e[0].max(e[1]).min(0.) + big_r * m, g[0], g[1]]
}

#[inline]
fn signs(q: [f32; 2]) -> [f32; 2] {
    [
        if q[0] >= 0. { 1. } else { -1. },
        if q[1] >= 0. { 1. } else { -1. },
    ]
}

#[inline]
fn sdf_finish(d: f32, g: [f32; 2], q: [f32; 2], arg: [f32; 4], tr: [f32; 4]) -> [f32; 4] {
    let ne = unit([q[0], (arg[0] * q[1]) / arg[1]]);
    let n = unit(mix2(g, ne, arg[3]));
    [d, tr[0] * n[0] + tr[1] * n[1], tr[2] * n[0] + tr[3] * n[1], 1.]
}

#[inline]
fn u2(u: &[f32], i: usize) -> [f32; 2] {
    [u[i], u[i + 1]]
}

#[inline]
fn u4(u: &[f32], i: usize) -> [f32; 4] {
    [u[i], u[i + 1], u[i + 2], u[i + 3]]
}

#[inline]
fn shape_sdf(u: &[f32], q: [f32; 2], b: usize, rounded: bool) -> [f32; 4] {
    let arg = u4(u, b + 4);
    let arg2 = u4(u, b + 8);
    let tr = u4(u, ul::SDF_TR);
    let mut mode = arg[2] as i32;
    if rounded {
        mode = mode.wrapping_abs() | 4;
    }
    let sg = signs(q);
    if mode < 4 {
        let e = [q[0].abs() - arg[0], q[1].abs() - arg[1]];
        let ax = if e[0] > e[1] { [1., 0.] } else { [0., 1.] };
        return sdf_finish(e[0].max(e[1]), [ax[0] * sg[0], ax[1] * sg[1]], q, arg, tr);
    }
    let r = supercircle_sdf([q[0].abs(), q[1].abs()], [arg[0], arg[1]], arg2[2], [arg2[0], arg2[1]]);
    sdf_finish(r[0], [r[1] * sg[0], r[2] * sg[1]], q, arg, tr)
}

#[inline]
fn element_sdf(u: &[f32], pt: [f32; 2], i: usize, rounded: bool) -> [f32; 4] {
    let b = ul::ELEMENTS + i * ul::ELEMENT_STRIDE;
    let center = u2(u, b);
    let diff = [pt[0] - center[0], pt[1] - center[1]];
    let stretch = u2(u, b + 2);
    if stretch[0] <= 0. {
        return shape_sdf(u, diff, b, rounded);
    }
    let shape = shape_sdf(u, [diff[0] / stretch[0], diff[1] / stretch[1]], b, rounded);
    let normal = [shape[1] / stretch[0], shape[2] / stretch[1]];
    let size = dot2(normal, normal).sqrt();
    if size < 0.25 {
        return shape;
    }
    [shape[0] / size, normal[0] / size, normal[1] / size, 1.]
}

#[inline]
fn sdf_union(a: [f32; 4], b: [f32; 4], k0: f32) -> [f32; 4] {
    let k = k0 * saturate(0.5 - 0.5 * (a[1] * b[1] + a[2] * b[2]));
    if k <= 0. {
        return if a[0] <= b[0] { a } else { b };
    }
    let t = saturate((b[0] - a[0]) * 0.5 / k + 0.5);
    [
        mix(b[0], a[0], t) - k * t * (1. - t),
        mix(b[1], a[1], t),
        mix(b[2], a[2], t),
        1.,
    ]
}

#[inline]
fn covered(sdf: TexRef<'_>, q: [f32; 4], pt: [f32; 2]) -> bool {
    let dims = sdf.dims();
    let px = [q[2] / dims[0] as f32, q[3] / dims[1] as f32];
    pt[0] >= q[0] + px[0]
        && pt[1] >= q[1] + px[1]
        && pt[0] < q[0] + q[2] - px[0]
        && pt[1] < q[1] + q[3] - px[1]
}

#[inline]
fn scene_sdf(u: &[f32], sdf: TexRef<'_>, q: [f32; 4], point: [f32; 2], rounded: bool) -> [f32; 4] {
    if sdf.dims()[0] > 1 {
        let uv = [(point[0] - q[0]) / q[2], 1. - (point[1] - q[1]) / q[3]];
        return sdf.sample_level(uv, 0.);
    }
    let mut pt = point;
    let xform = u4(u, ul::SHAPE_XFORM);
    if xform[2] > 0. {
        pt = [
            xform[0] + (pt[0] - xform[0]) / xform[2],
            xform[1] + (pt[1] - xform[1]) / xform[3],
        ];
    }
    let a = element_sdf(u, pt, 0, rounded);
    let n = u[ul::ELEMENT_COUNT] as usize;
    if n < 2 {
        return a;
    }
    let mut f = a;
    for i in 1..n {
        f = sdf_union(f, element_sdf(u, pt, i, rounded), u[ul::SMOOTHNESS]);
    }
    f
}

#[inline]
fn lod(r: f32) -> f32 {
    let rr = if r < 2. { r * 0.5 + 1. } else { r };
    rr.log2().max(0.)
}

#[inline]
fn bevel(amount: f32, inv_height: f32, x: f32) -> f32 {
    let h = saturate(inv_height * x);
    amount - saturate(((2. - h) * h).sqrt()) * amount
}

#[inline]
fn gauss_cdf(x: f32, k: f32) -> f32 {
    let t = saturate(x * k + 0.5) * 4. - 2.;
    let t2 = t * t;
    let q = (((0.0029544830322265625 * t2 - 0.034454345703125) * t2 + 0.168212890625) * t2)
        - 0.560546875;
    q * t + 0.5
}

#[inline]
fn flush3(x: [f32; 3]) -> [f32; 3] {
    [
        if x[0].abs() < EPS { 0. } else { x[0] },
        if x[1].abs() < EPS { 0. } else { x[1] },
        if x[2].abs() < EPS { 0. } else { x[2] },
    ]
}

#[inline]
fn unpremul(c: [f32; 4]) -> [f32; 3] {
    let d = c[3].max(EPS);
    flush3([c[0] / d, c[1] / d, c[2] / d])
}

struct FastPow {
    exponent: f64,
    scales: [f64; 16],
    places: [(f64, f64); 32],
    series: [f64; 5],
}

impl FastPow {
    fn new(exponent: f64) -> Self {
        let mut series = [exponent; 5];
        for i in 1..5 {
            series[i] = series[i - 1] * (exponent - i as f64) / (i + 1) as f64;
        }
        Self {
            exponent,
            scales: std::array::from_fn(|h| (-(h as f64) * exponent).exp2()),
            places: std::array::from_fn(|i| {
                let mid = 1. + (i as f64 + 0.5) / 32.;
                (1. / mid, mid.powf(exponent))
            }),
            series,
        }
    }

    #[inline(always)]
    fn of(&self, value: f32) -> f32 {
        let v = f64::from(value);
        let bits = v.to_bits();
        let exp = 1023_u64.wrapping_sub(bits >> 52) as usize;
        if let Some(&scale) = self.scales.get(exp) {
            let (inv, pow) = self.places[(bits >> 47) as usize & 31];
            let part = f64::from_bits((bits << 12 >> 12) | (1023 << 52)) * inv - 1.;
            let mut sum = 0.0;
            for &factor in self.series.iter().rev() {
                sum = (sum + factor) * part;
            }
            return (scale * pow * (1. + sum)) as f32;
        }
        value.powf(self.exponent as f32)
    }
}

fn srgb_powers() -> &'static (FastPow, FastPow) {
    static POWERS: OnceLock<(FastPow, FastPow)> = OnceLock::new();
    POWERS.get_or_init(|| (FastPow::new(2.4), FastPow::new(1. / 2.4)))
}

#[inline]
fn lin_ch(c: f32) -> f32 {
    let a = c.abs();
    if a <= 0.04045 {
        c / 12.92
    } else {
        srgb_powers().0.of((a + 0.055) / 1.055) * c.signum()
    }
}

#[inline]
fn enc_ch(c: f32) -> f32 {
    let a = c.abs();
    if a <= 0.0031308 {
        c * 12.92
    } else {
        c.signum() * (1.055 * srgb_powers().1.of(a) - 0.055)
    }
}

#[inline]
fn linear_light(u: &[f32]) -> bool {
    u[ul::BLUR_FILL_LIGHTEN_OPACITY] > u[ul::BLUR_FILL_DARKEN_OPACITY]
}

#[inline]
fn lin4p(u: &[f32], t: [f32; 4]) -> [f32; 4] {
    if !linear_light(u) {
        return t;
    }
    let a = t[3].max(1e-6);
    [
        lin_ch(t[0] / a) * t[3],
        lin_ch(t[1] / a) * t[3],
        lin_ch(t[2] / a) * t[3],
        t[3],
    ]
}

#[inline]
fn enc4p(u: &[f32], t: [f32; 4]) -> [f32; 4] {
    if !linear_light(u) {
        return t;
    }
    let a = t[3].max(1e-6);
    [
        enc_ch(t[0] / a) * t[3],
        enc_ch(t[1] / a) * t[3],
        enc_ch(t[2] / a) * t[3],
        t[3],
    ]
}

#[inline]
fn sample_glass(u: &[f32], tex: TexRef<'_>, uv: [f32; 2], l: f32) -> [f32; 4] {
    lin4p(u, tex.sample_level(uv, l))
}

#[inline]
fn rows(u: &[f32], base: usize, x: [f32; 3]) -> [f32; 3] {
    [
        dot3(x, [u[base], u[base + 1], u[base + 2]]),
        dot3(x, [u[base + 4], u[base + 5], u[base + 6]]),
        dot3(x, [u[base + 8], u[base + 9], u[base + 10]]),
    ]
}

#[inline]
fn bias(u: &[f32], base: usize) -> [f32; 3] {
    [u[base + 3], u[base + 7], u[base + 11]]
}

#[inline]
fn face_matrix(u: &[f32], x0: [f32; 3]) -> [f32; 3] {
    let mut x = x0;
    let mlc = u[ul::FACE_COLOR_MATRIX_MAX_LUMA_COMPLEMENT];
    if mlc > 0. {
        let luma = dot3([0.2126, 0.7152, 0.0722], x);
        let k = saturate(1. - luma * mlc);
        let t = (1. - k) * 0.3 + 1.;
        x = mix3([k * luma; 3], [k * x[0], k * x[1], k * x[2]], t);
    }
    let r = rows(u, ul::FACE_CM0, x);
    let b = bias(u, ul::FACE_CM0);
    [r[0] + b[0], r[1] + b[1], r[2] + b[2]]
}

#[inline]
fn blur_radius(u: &[f32], x: f32) -> f32 {
    let d = u4(u, ul::BLUR_DIST0);
    let s0 = u[ul::BLUR_ALPHA0 + 1] * ramp(x, d[0], d[1]);
    let s1 = u[ul::BLUR_ALPHA0 + 2] * ramp(x, d[1], d[2]);
    let s2 = u[ul::BLUR_ALPHA0 + 3] * ramp(x, d[2], d[3]);
    u[ul::BLUR_RADIUS] * (u[ul::BLUR_ALPHA0] - ((s0 + s1) + s2))
}

#[inline]
fn disp_scale(u: &[f32]) -> [f32; 2] {
    let x = u4(u, ul::SHAPE_XFORM);
    if x[2] > 0. { [x[2], x[3]] } else { [1., 1.] }
}

#[inline]
fn tap4(u: &[f32], tex: TexRef<'_>, p: [f32; 2], o: [f32; 2], l: f32) -> [f32; 4] {
    if o[0] == 0. && o[1] == 0. {
        return sample_glass(u, tex, p, l);
    }
    let a = sample_glass(u, tex, [p[0] + o[0], p[1] + o[1]], l);
    let b = sample_glass(u, tex, [p[0] + o[0], p[1] - o[1]], l);
    let c = sample_glass(u, tex, [p[0] - o[0], p[1] + o[1]], l);
    let d = sample_glass(u, tex, [p[0] - o[0], p[1] - o[1]], l);
    scale4(add4(add4(add4(b, a), c), d), 0.25)
}

fn aberrate(u: &[f32], tex: TexRef<'_>, uv: [f32; 2], off: [f32; 2], r: f32, texel4: [f32; 2]) -> [f32; 4] {
    let l = lod(r);
    let o = [l * texel4[0], l * texel4[1]];
    if off[0] == 0. && off[1] == 0. {
        let s = tap4(u, tex, uv, o, l);
        let denom = s[3].max(EPS);
        let qr = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
        let qg = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
        let qb = if s[2].abs() < EPS { 0. } else { s[2] } / denom;
        let a = (s[3] * 7.) * 0.14285715;
        let rgb = [qr, qg * 0.999755859375, qb];
        return [rgb[0] * a, rgb[1] * a, rgb[2], a * a];
    }
    let mut acc = [0.0f32; 4];
    let mut w = 1.0f32;
    for _ in 0..3 {
        let s = tap4(u, tex, [w * off[0] + uv[0], w * off[1] + uv[1]], o, l);
        let denom = s[3].max(EPS);
        let q0 = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
        let q1 = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
        acc[0] += w * q0;
        acc[1] += (1. - w) * q1;
        acc[3] += s[3];
        w -= 0.33333334;
    }
    w = 0.0;
    for _ in 0..4 {
        let s = tap4(u, tex, [uv[0] - w * off[0], uv[1] - w * off[1]], o, l);
        let denom = s[3].max(EPS);
        let q0 = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
        let q1 = if s[2].abs() < EPS { 0. } else { s[2] } / denom;
        acc[1] += (1. - w) * q0;
        acc[2] += w * q1;
        acc[3] += s[3];
        w += 0.33333334;
    }
    let a = acc[3] * 0.14285715;
    let rgb = [acc[0] * 0.5, acc[1] * 0.333251953125, acc[2] * 0.5];
    [rgb[0] * a, rgb[1] * a, rgb[2], a * a]
}

fn glass_pixel(
    u: &[f32],
    tex: TexRef<'_>,
    sdf: TexRef<'_>,
    q: [f32; 4],
    pt: [f32; 2],
    s: [f32; 4],
    fw: f32,
) -> [f32; 4] {
    if sdf.dims()[0] > 1 && !covered(sdf, q, pt) {
        return [0.; 4];
    }
    let has_c = u[ul::FLAG_C] > 0.5;
    let has_r = u[ul::FLAG_R] > 0.5;
    let has_e = u[ul::FLAG_E] > 0.5;
    let dims = tex.dims();
    let size = [dims[0] as f32, dims[1] as f32];
    let uv = [
        (pt[0] - u[ul::CAPTURE_ORIGIN]) * u[ul::POINTS_TO_TEXELS] / size[0],
        (pt[1] - u[ul::CAPTURE_ORIGIN + 1]) * u[ul::POINTS_TO_TEXELS] / size[1],
    ];
    let d = s[0];
    let n = [s[1], s[2]];
    let alpha = s[3] * saturate(-d / fw + 0.5);
    let outside = alpha < 1.;
    let sh2 = if outside {
        scene_sdf(u, sdf, q, [pt[0] + u[ul::SHADOW_OFFSET], pt[1] + u[ul::SHADOW_OFFSET + 1]], true)
    } else {
        [0.; 4]
    };
    let ring_op = if has_c { u[ul::RING_SHADOW_OPACITY] } else { 0. };
    let ring_mask = u[ul::RING_SHADOW_MASK];
    let dm = u4(u, ul::DISPLACEMENT_MAT);
    let mut big_n = [dot2(n, [dm[0], dm[1]]), dot2(n, [dm[2], dm[3]])];
    if u[ul::SHAPE_XFORM + 2] > 0. {
        big_n[0] *= u[ul::SHAPE_XFORM + 2];
        big_n[1] *= u[ul::SHAPE_XFORM + 3];
    }
    let stroke = u[ul::STROKE_MODE] > 0.5;

    let mut hl = 0.0f32;
    let kh = u[ul::KEY_FILL_HIGHLIGHT_HEIGHT];
    if has_c && kh > 0. {
        let eo = u[ul::KEY_FILL_HIGHLIGHT_EFFECT_OFFSET] + d;
        let neo = -eo;
        let hw = fw * 0.5;
        let skip = (eo >= hw) || if stroke { alpha >= 1. } else { kh + hw <= neo };
        if !skip {
            let ifw = 1. / fw;
            let (f, gate) = if stroke {
                (1., 1. - alpha)
            } else {
                let t = 1. - saturate(neo / kh);
                (
                    mix(if t != 0. { 1. } else { 0. }, t, 0.75),
                    saturate((eo + kh) * ifw + 0.5),
                )
            };
            let m = (f * gate) * saturate(neo * ifw + 0.5);
            let sp = u[ul::KEY_FILL_HIGHLIGHT_SPREAD];
            let isp = 1. / (1. - sp).max(EPS);
            let dd = dot2(u2(u, ul::KEY_FILL_HIGHLIGHT_DIR), n);
            let amt = u[ul::KEY_FILL_HIGHLIGHT_AMOUNT];
            let kx = saturate((dd - sp) * isp) * m;
            let ky = saturate((-dd - sp) * isp) * m;
            let kx = kx / (amt * (1. - kx) + 1.).max(EPS);
            let ky = ky / (amt * (1. - ky) + 1.).max(EPS);
            hl = kx + ky;
        }
    }

    let mut ring = 0.0f32;
    if ring_op > 0. && (alpha > 0. || ring_mask < 1.) {
        let rs = scene_sdf(
            u,
            sdf,
            q,
            [pt[0] + u[ul::RING_SHADOW_OFFSET], pt[1] + u[ul::RING_SHADOW_OFFSET + 1]],
            true,
        );
        let ir = 1. / u[ul::RING_SHADOW_RADIUS].max(EPS);
        let a = ir * rs[0];
        let b = a + u[ul::RING_SHADOW_STROKE_WIDTH] * ir;
        let g = saturate(gauss_cdf(a, 0.1767578125) - gauss_cdf(b, 0.1767578125));
        ring = ((ring_op * rs[3]) * g) * mix(1., alpha, ring_mask);
    }

    let mut shadow = [0.0f32; 4];
    if outside {
        let sh = (gauss_cdf(u[ul::SHADOW_INV_RADIUS] * sh2[0], 0.25) * sh2[3]) * u[ul::SHADOW_OPACITY];
        if alpha == 0. && sh < EPS && hl < EPS && ring < EPS {
            return [0.; 4];
        }
        let k = u[ul::SHADOW_CONTRIBUTION];
        let sb = bias(u, ul::SHADOW_CM0);
        let mut sc = [sb[0], sb[1], sb[2], u[ul::SHADOW_FACE_OPACITY]];
        if has_e && k > EPS {
            let off = bevel(u[ul::SHADOW_AMOUNT], u[ul::SHADOW_INV_HEIGHT], -(u[ul::SHADOW_DIST_OFFSET] + d));
            let x = unpremul(sample_glass(
                u,
                tex,
                [off * big_n[0] + uv[0], off * big_n[1] + uv[1]],
                lod(u[ul::SHADOW_BLUR_RADIUS]),
            ));
            let r = rows(u, ul::SHADOW_CM0, x);
            sc = [
                r[0] * k + sb[0],
                r[1] * k + sb[1],
                r[2] * k + sb[2],
                mix(u[ul::SHADOW_FACE_OPACITY], 1., k),
            ];
        }
        shadow = scale4(sc, sh);
    }

    let mut body = [0.0f32; 4];
    if alpha > 0. {
        let negd = -d;
        let mut r = u[ul::BLUR_ALPHA0] * u[ul::BLUR_RADIUS];
        let mut uv_i = uv;
        if has_r {
            let off = bevel(u[ul::INNER_REFRACTION_AMOUNT], u[ul::INNER_REFRACTION_INV_HEIGHT], negd);
            r = blur_radius(u, off + d);
            if has_e {
                let qx = half_round(off * big_n[0] + uv[0]);
                let qy = half_round(off * -big_n[1] + (1. - uv[1]));
                uv_i = [qx, 1. - qy];
            } else {
                uv_i = [off * big_n[0] + uv[0], off * big_n[1] + uv[1]];
            }
        }
        let aberr = u[ul::ABERRATION_AMOUNT];
        let c0 = if has_r && has_e && aberr != 0. {
            let a = u2(u, ul::ABERRATION_DIR);
            let r1 = [dot2([dm[0], dm[1]], a), a[0] * dm[1] - a[1] * dm[0]];
            let r2 = [dot2([dm[2], dm[3]], a), a[0] * dm[3] - a[1] * dm[2]];
            let ds = disp_scale(u);
            let big_v = [dot2(r2, n) * ds[1], dot2(r1, n) * ds[0]];
            let off_a = bevel(aberr, u[ul::INV_ABERRATION_HEIGHT], negd - u[ul::ABERRATION_OFFSET]);
            aberrate(
                u,
                tex,
                uv_i,
                [off_a * big_v[0], off_a * big_v[1]],
                r,
                [0.25 / size[0], 0.25 / size[1]],
            )
        } else {
            let s0 = sample_glass(u, tex, uv_i, lod(r));
            let f = flush3([s0[0], s0[1], s0[2]]);
            [f[0], f[1], f[2], s0[3]]
        };
        let denom = c0[3].max(EPS);
        let base = [c0[0] / denom, c0[1] / denom, c0[2] / denom];
        let mut c = [base[0], base[1], base[2], 1.];

        if has_c && u[ul::BLUR_FILL_ENABLED] > 0.5 {
            let l = lod(u[ul::BLUR_FILL_BLUR_RADIUS]);
            let ox = (l * 0.25) / size[0];
            let oy = -((l * 0.25) / size[1]);
            let fb = unpremul(scale4(
                add4(
                    sample_glass(u, tex, [uv[0] - ox, uv[1] - oy], l),
                    sample_glass(u, tex, [uv[0] + ox, uv[1] + oy], l),
                ),
                0.5,
            ));
            let dk = u[ul::BLUR_FILL_DARKEN_OPACITY];
            let lt = u[ul::BLUR_FILL_LIGHTEN_OPACITY];
            let no = u[ul::BLUR_FILL_NORMAL_OPACITY];
            let rem = 1. - (dk + lt);
            let t = [
                lt * base[0].max(fb[0]) + dk * base[0].min(fb[0]) + rem * base[0],
                lt * base[1].max(fb[1]) + dk * base[1].min(fb[1]) + rem * base[1],
                lt * base[2].max(fb[2]) + dk * base[2].min(fb[2]) + rem * base[2],
            ];
            let m = mix3(t, fb, no);
            c = [m[0], m[1], m[2], 1.];
        }
        let refr_op = u[ul::REFRACTION_OPACITY];
        if has_r && refr_op > 0. {
            let t = ramp(d, u[ul::REFRACTION_THRESHOLD0], u[ul::REFRACTION_THRESHOLD1]);
            if t > 0. {
                let off = bevel(u[ul::OUTER_REFRACTION_AMOUNT], u[ul::OUTER_REFRACTION_INV_HEIGHT], negd);
                let rr = sample_glass(
                    u,
                    tex,
                    [off * big_n[0] + uv[0], off * big_n[1] + uv[1]],
                    lod(blur_radius(u, off + d)),
                );
                let rf = flush3([rr[0], rr[1], rr[2]]);
                c = mix4(c, [rf[0], rf[1], rf[2], rr[3]], refr_op * t);
            }
        }
        let face_op = u[ul::FACE_OPACITY];
        if face_op > 0. {
            let fm = face_matrix(u, [c[0], c[1], c[2]]);
            let m = mix3([c[0], c[1], c[2]], fm, face_op);
            c = [m[0], m[1], m[2], c[3]];
        }
        if has_e {
            let t = ramp(d, u[ul::EDGE_BLEED_DIST0], u[ul::EDGE_BLEED_DIST1]);
            let bleed_op = u[ul::EDGE_BLEED_OPACITY];
            if t > 0. && bleed_op != 0. {
                let off = bevel(u[ul::EDGE_BLEED_AMOUNT], u[ul::EDGE_BLEED_INV_HEIGHT], negd);
                let bb = unpremul(sample_glass(
                    u,
                    tex,
                    [off * big_n[0] + uv[0], off * big_n[1] + uv[1]],
                    lod(u[ul::EDGE_BLEED_BLUR_RADIUS]),
                ));
                let br = rows(u, ul::BLEED_CM0, bb);
                let bbias = bias(u, ul::BLEED_CM0);
                let bc = [br[0] + bbias[0], br[1] + bbias[1], br[2] + bbias[2]];
                let luma = saturate(dot3([c[0], c[1], c[2]], [0.2125, 0.7154, 0.0721]));
                let bd = u2(u, ul::BLEED_DARKEN);
                let mut k = bd[0] * luma + bd[1];
                k = (k * k) * t;
                let m = mix3([c[0], c[1], c[2]], bc, (k * k) * bleed_op);
                c = [m[0], m[1], m[2], c[3]];
            }
        }
        body = c;
    }

    let mut col = mix4(shadow, body, alpha);
    col = [
        col[0] * (1. - ring),
        col[1] * (1. - ring),
        col[2] * (1. - ring),
        col[3] * (1. - ring) + ring,
    ];

    if hl > EPS {
        let a = col[3];
        let mut rgb = [col[0], col[1], col[2]];
        let mut src = [0.; 3];
        if a < 1. {
            src = unpremul(sample_glass(u, tex, uv, 0.));
            let mut sp = src;
            let face_op = u[ul::FACE_OPACITY];
            if face_op > 0. {
                let mut f = face_matrix(u, src);
                if u[ul::WANTS_HIGHLIGHT_BIAS_CORRECTION] > 0.5 {
                    let neg = u[ul::KEY_FILL_HIGHLIGHT_COLOR_BIAS] < 0.;
                    for c in 0..3 {
                        f[c] = if neg { f[c].min(src[c]) } else { f[c].max(src[c]) };
                    }
                }
                sp = mix3(src, f, face_op * hl);
            }
            for c in 0..3 {
                rgb[c] = sp[c] * (1. - a) + rgb[c];
            }
        }
        let b = u[ul::KEY_FILL_HIGHLIGHT_COLOR_BIAS] * hl;
        let cc = [
            (b * (-2. * rgb[0] + 3.) + 1.) * rgb[0],
            (b * (-2. * rgb[1] + 3.) + 1.) * rgb[1],
            (b * (-2. * rgb[2] + 3.) + 1.) * rgb[2],
        ];
        let na = (1. - a) * (u[ul::HIGHLIGHT_EXTENSION] * hl) + a;
        col = [
            cc[0] - (1. - na) * src[0],
            cc[1] - (1. - na) * src[1],
            cc[2] - (1. - na) * src[2],
            na,
        ];
    }

    let hold = u[ul::HOLDING_TONE_OPACITY];
    if hold > 0. {
        let t = 1. - saturate((d - u[ul::SDR_SHADOW_DIST0]) * u[ul::SDR_SHADOW_INV]);
        let sa = saturate(col[3]);
        let denom = col[3].max(EPS);
        let sw = u[ul::SDR_WHITE_VALUE];
        col = mix4(
            col,
            [
                sw * col[0] * sa / denom,
                sw * col[1] * sa / denom,
                sw * col[2] * sa / denom,
                sa,
            ],
            t * hold,
        );
    }

    let cl = u[ul::CLAMP_LIMIT];
    if cl > 0. {
        let denom = col[3].max(EPS);
        let mut x = [col[0] / denom, col[1] / denom, col[2] / denom];
        if u[ul::PRESERVE_HUE] > 0.5 {
            let m = x[0].max(x[1]).max(x[2]);
            if m > cl {
                let s = cl / m;
                x = [x[0] * s, x[1] * s, x[2] * s];
            }
        } else {
            x = [x[0].clamp(-0.75, cl), x[1].clamp(-0.75, cl), x[2].clamp(-0.75, cl)];
        }
        col = [x[0] * col[3], x[1] * col[3], x[2] * col[3], col[3]];
    }

    let edr = u[ul::EDR_SCALE];
    enc4p(u, [edr * col[0], edr * col[1], edr * col[2], col[3]])
}

#[inline]
fn matrix_row(v: &[f32], i: usize, x: [f32; 3], a: f32) -> f32 {
    x[0] * v[i] + x[1] * v[i + 1] + x[2] * v[i + 2] + a * v[i + 3] + v[i + 4]
}

#[inline]
fn vibrant(v: &[f32], src_a: f32, dst: [f32; 4], clampv: f32, eight_bit: bool) -> [f32; 4] {
    let denom = dst[3].max(1e-6);
    let x = [dst[0] / denom, dst[1] / denom, dst[2] / denom];
    let da = dst[3];
    let mut u = [
        matrix_row(v, 0, x, da),
        matrix_row(v, 5, x, da),
        matrix_row(v, 10, x, da),
    ];
    let a = saturate(matrix_row(v, 15, x, da));
    if clampv > 0. {
        u = [
            u[0].clamp(-0.75, clampv),
            u[1].clamp(-0.75, clampv),
            u[2].clamp(-0.75, clampv),
        ];
    }
    let mut c = [u[0] * a * src_a, u[1] * a * src_a, u[2] * a * src_a, a * src_a];
    if eight_bit {
        c = quantize4(c);
    }
    over4(dst, c)
}

fn bezier_y(x: f32, b: [f32; 4]) -> f32 {
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut t = x;
    for _ in 0..24 {
        t = 0.5 * (lo + hi);
        let u = 1. - t;
        if 3. * u * u * t * b[0] + 3. * u * t * t * b[2] + t * t * t < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    let u = 1. - t;
    3. * u * u * t * b[1] + 3. * u * t * t * b[3] + t * t * t
}

#[inline]
fn band(big_d: f32, fw: f32, height: f32, curvature: f32, spread: f32, dir: f32) -> f32 {
    let t = saturate(big_d / height);
    saturate(big_d / fw + 0.5)
        * mix(if t < 1. { 1. } else { 0. }, 1. - t, curvature)
        * saturate((height - big_d) / fw + 0.5)
        * saturate((dir - spread) / (1. - spread).max(1e-6))
}

#[inline]
fn gain(i: f32, k: f32) -> f32 {
    i / (-k * i + k + 1.).max(1e-6)
}

#[inline]
fn squircle_coverage(pt: [f32; 2], r: [f32; 4], radius: f32, scale: f32) -> f32 {
    let h = [r[2] * 0.5, r[3] * 0.5];
    let rr = radius.max(0.01).min(h[0].min(h[1]));
    let s = [
        saturate((-1.528665 + h[0] / rr) * -1.8915572),
        saturate((-1.528665 + h[1] / rr) * -1.8915572),
    ];
    let q = [(pt[0] - (r[0] + h[0])).abs(), (pt[1] - (r[1] + h[1])).abs()];
    saturate(0.5 - supercircle_sdf(q, h, rr, s)[0] * scale)
}

#[inline]
fn stretched_coverage(p: &[f32], pt: [f32; 2], r: [f32; 4], radius: f32) -> f32 {
    if p[37] <= 0. {
        return squircle_coverage(pt, r, radius, p[22]);
    }
    let stretch = [p[37], p[38]];
    let centre = [r[0] + r[2] * 0.5, r[1] + r[3] * 0.5];
    let size = [r[2] / stretch[0], r[3] / stretch[1]];
    let mapped = [
        centre[0] + (pt[0] - centre[0]) / stretch[0],
        centre[1] + (pt[1] - centre[1]) / stretch[1],
    ];
    squircle_coverage(
        mapped,
        [centre[0] - size[0] * 0.5, centre[1] - size[1] * 0.5, size[0], size[1]],
        radius,
        p[22],
    )
}

#[inline]
fn erf_approx(x: f32) -> f32 {
    let s = if x < 0. { -1. } else { 1. };
    let a = x.abs();
    let t = 1. / (1. + 0.3275911 * a);
    let y = 1.
        - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t)
            * (-a * a).exp();
    s * y
}

#[inline]
fn control_box_shadow(at: [f32; 2], centre: [f32; 2], half_side: f32, sigma: f32) -> f32 {
    let k = 1. / (sigma * 1.41421356);
    let u = [at[0] - centre[0], at[1] - centre[1]];
    let fx = 0.5 * (erf_approx((u[0] + half_side) * k) - erf_approx((u[0] - half_side) * k));
    let fy = 0.5 * (erf_approx((u[1] + half_side) * k) - erf_approx((u[1] - half_side) * k));
    fx * fy
}

fn sampled_shadow(p: &[f32], aux: TexRef<'_>, pt: [f32; 2], centre: [f32; 2], half_side: f32, pitch: f32) -> f32 {
    let rt = half_side / pitch;
    let sigma = 0.9153 * rt + 0.1518;
    let k = 1. / (sigma * 1.41421356);
    let reach = 3.05 * sigma;
    let uv = [
        (pt[0] - (centre[0] - half_side)) / pitch - 0.5,
        (pt[1] - (centre[1] - half_side)) / pitch - 0.5,
    ];
    let i0 = [uv[0].floor(), uv[1].floor()];
    let fr = [uv[0] - i0[0], uv[1] - i0[1]];
    let tt = [i0[0] + 0.5, i0[0] + 1.5, i0[1] + 0.5, i0[1] + 1.5];
    let mut f = [0.0f32; 4];
    for q in 0..4 {
        let t = tt[q];
        if !(t + reach < 0. || t - 2. * rt > reach) {
            f[q] = 0.5 * (erf_approx(t.min(reach) * k) - erf_approx((t - 2. * rt).max(-reach) * k));
        }
    }
    let big_a = 0.7783 * 255.;
    let (mut t00, mut t10, mut t01, mut t11) = (
        (big_a * f[0] * f[2]).round(),
        (big_a * f[1] * f[2]).round(),
        (big_a * f[0] * f[3]).round(),
        (big_a * f[1] * f[3]).round(),
    );
    if p[73] > 0.5 {
        let texel = |i: i32, j: i32| {
            let at_x = i.wrapping_add(p[82] as i32);
            let at_y = (p[83] as i32).wrapping_sub(j);
            let dims = aux.dims();
            if at_x < 0 || at_y < 0 || at_x >= dims[0] as i32 || at_y >= dims[1] as i32 {
                0.
            } else {
                (aux.load(at_x, at_y)[0] * 255.).round()
            }
        };
        let (ix, iy) = (i0[0] as i32, i0[1] as i32);
        t00 = texel(ix, iy);
        t10 = texel(ix.wrapping_add(1), iy);
        t01 = texel(ix, iy.wrapping_add(1));
        t11 = texel(ix.wrapping_add(1), iy.wrapping_add(1));
    }
    mix(mix(t00, t10, fr[0]), mix(t01, t11, fr[0]), fr[1]) / 255.
}

#[inline]
fn vibrant_source(p: &[f32], coverage: f32, dst: [f32; 4], clampv: f32) -> [f32; 4] {
    let denom = dst[3].max(EPS);
    let x = [dst[0] / denom, dst[1] / denom, dst[2] / denom];
    let da = dst[3];
    let v = [
        x[0] * p[0] + x[1] * p[1] + x[2] * p[2] + p[3] * da + p[4],
        x[0] * p[5] + x[1] * p[6] + x[2] * p[7] + p[8] * da + p[9],
        x[0] * p[10] + x[1] * p[11] + x[2] * p[12] + p[13] * da + p[14],
        x[0] * p[15] + x[1] * p[16] + x[2] * p[17] + p[18] * da + p[19],
    ];
    let a = saturate(v[3]);
    let mut c = [
        v[0] * a * coverage,
        v[1] * a * coverage,
        v[2] * a * coverage,
        a * coverage,
    ];
    if clampv > 0. {
        let cd = c[3].max(EPS);
        let u = [
            (c[0] / cd).clamp(-0.75, clampv),
            (c[1] / cd).clamp(-0.75, clampv),
            (c[2] / cd).clamp(-0.75, clampv),
        ];
        c = [u[0] * c[3], u[1] * c[3], u[2] * c[3], c[3]];
    }
    c
}

#[inline]
fn over4(dst: [f32; 4], c: [f32; 4]) -> [f32; 4] {
    let inv = 1. - c[3];
    [
        dst[0] * inv + c[0],
        dst[1] * inv + c[1],
        dst[2] * inv + c[2],
        dst[3] * inv + c[3],
    ]
}

#[inline]
fn quantize4(c: [f32; 4]) -> [f32; 4] {
    c.map(|v| (saturate(v) * 255.).round() / 255.)
}

#[inline]
fn quad_fwidth(d: [f32; 4], floor: f32) -> [f32; 4] {
    [
        ((d[1] - d[0]).abs() + (d[2] - d[0]).abs()).max(floor),
        ((d[1] - d[0]).abs() + (d[3] - d[1]).abs()).max(floor),
        ((d[3] - d[2]).abs() + (d[2] - d[0]).abs()).max(floor),
        ((d[3] - d[2]).abs() + (d[3] - d[1]).abs()).max(floor),
    ]
}

#[inline]
fn flood_alpha(mask: TexRef<'_>, x: i32, y: i32) -> f32 {
    let dims = mask.dims();
    if x < 0 || y < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 {
        0.
    } else {
        half_round(mask.load(x, y)[0])
    }
}

#[inline]
fn flood_seed(seeds: TexRef<'_>, x: i32, y: i32) -> [u32; 2] {
    let dims = seeds.dims();
    if x < 0 || y < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 {
        [0, 0]
    } else {
        let v = seeds.load(x, y).map(|c| (c * 255.).round() as u32);
        [v[0] + (v[1] << 8), v[2] + (v[3] << 8)]
    }
}

#[inline]
fn flood_pack(s: [u32; 2]) -> [f32; 4] {
    [
        (s[0] & 255) as f32 / 255.,
        (s[0] >> 8) as f32 / 255.,
        (s[1] & 255) as f32 / 255.,
        (s[1] >> 8) as f32 / 255.,
    ]
}

fn diamond(c: [f32; 4], ax1: [f32; 4], dg: [f32; 4], ax2: [f32; 4]) -> [f32; 4] {
    let mut r = [0.0f32; 4];
    for i in 0..4 {
        r[i] = ax2[i] * 0.05633544921875
            + ax1[i] * 0.0902099609375
            + dg[i] * 0.07708740234375
            + c[i] * 0.10546875;
    }
    for ch in &mut r[..3] {
        if ch.abs() < 0.0001 {
            *ch = 0.;
        }
    }
    r
}

fn resolve_tex<'a>(
    binding: &Binding,
    frame: Option<&'a FrameBuf>,
    textures: &'a [TextureBuf],
    images: &'a [TextureBuf],
) -> Option<TexRef<'a>> {
    match *binding {
        Binding::Frame => Some(TexRef::Frame(frame?)),
        Binding::Texture(i) => Some(TexRef::Texture(textures.get(i)?)),
        Binding::TextureMip(i, mip) => Some(TexRef::Mip(textures.get(i)?.mips.get(mip as usize)?)),
        Binding::Image(i) => Some(TexRef::Texture(images.get(i)?)),
        _ => None,
    }
}

fn resolve_uniform(binding: &Binding) -> Option<&[f32]> {
    match binding {
        Binding::Uniform(v) => Some(v),
        _ => None,
    }
}

fn resolve_storage(binding: &Binding) -> Option<&[f32]> {
    match binding {
        Binding::Storage(v) => Some(v),
        _ => None,
    }
}

fn run_compute(
    step: &Step,
    frame: Option<&FrameBuf>,
    textures: &mut [TextureBuf],
    images: &[TextureBuf],
    image_out: Option<&mut TextureBuf>,
) -> Option<()> {
    let target_mip = match step.target {
        Target::Texture(i, mip) => textures.get(i)?.mips.get(mip as usize)?,
        Target::Image => image_out.as_ref()?.mips.first()?,
        Target::Frame => return None,
    };
    let target_dims = [target_mip.width, target_mip.height];
    let target_format = match target_mip.data {
        MipData::Rgba8(_) => Format::Rgba8,
        MipData::Rgba16F(_) => Format::Rgba16F,
        MipData::R32F(_) => Format::R32F,
        MipData::R8(_) => Format::R8,
    };
    let StepKind::Compute { workgroups } = step.kind else {
        return None;
    };
    let max_x = ((workgroups[0] as usize) * 8).min(target_dims[0]);
    let max_y = ((workgroups[1] as usize) * 8).min(target_dims[1]);
    let mut dst = Mip::new(target_dims[0], target_dims[1], target_format);
    match step.entry {
        10 => {
            let src = resolve_tex(&step.bindings[0], frame, textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let lim_x = (p[2] as usize).min(max_x);
            let lim_y = (p[3] as usize).min(max_y);
            let cpx = p[4];
            let u0 = [p[0], p[1]];
            let dims = src.dims();
            let size = [dims[0] as f32, dims[1] as f32];
            let corner = [p[9], p[10]];
            let low = [(u0[0] * cpx).max(0.) + 0.5, (u0[1] * cpx).max(0.) + 0.5];
            let hi = [p[6] - 0.5, p[7] - 0.5];
            let o = if cpx == 3. { 0.81649658 } else { 0.25 * cpx };
            let oy = if p[8] > 0.5 { -o } else { o };
            for y in 0..lim_y {
                let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                for x in 0..lim_x {
                    let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                    let val = if p[5] < 0.5 {
                        let q = [
                            (px.max(low[0]).min(hi[0]) - corner[0]) / size[0],
                            (py.max(low[1]).min(hi[1]) - corner[1]) / size[1],
                        ];
                        src.sample_level(q, 0.)
                    } else {
                        let bx = px - corner[0];
                        let by = py - corner[1];
                        let a = src.sample_level([(bx - o) / size[0], (by + oy) / size[1]], 0.);
                        let b = src.sample_level([(bx + o) / size[0], (by + oy) / size[1]], 0.);
                        let c = src.sample_level([(bx - o) / size[0], (by - oy) / size[1]], 0.);
                        let d = src.sample_level([(bx + o) / size[0], (by - oy) / size[1]], 0.);
                        scale4(add4(add4(a, b), add4(c, d)), 0.25)
                    };
                    dst.store(x, y, val);
                }
            }
        }
        11 | 12 => {
            let src = resolve_tex(&step.bindings[0], frame, textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let (p0, p1) = (p[0] as i32, p[1] as i32);
            let (hi_x, hi_y) = (p[2] as i32, p[3] as i32);
            let (w, h) = (p[4] as i32, p[5] as i32);
            let mode = p[6] as i32;
            let flip = p[7] as i32 != 0;
            let src_h = p[8] as i32;
            let fetch = |tx: i32, ty: i32| -> [f32; 4] {
                let (qx, qy) = (tx.wrapping_add(p0), ty.wrapping_add(p1));
                if mode == 0 && (qx < 0 || qy < 0 || qx > hi_x || qy > hi_y) {
                    return [0.; 4];
                }
                let at_x = if mode == 2 {
                    let lx = qx.wrapping_abs();
                    (if lx > hi_x {
                        hi_x.wrapping_mul(2).wrapping_sub(lx)
                    } else {
                        lx
                    })
                    .max(0)
                    .min(hi_x)
                } else {
                    qx.max(0).min(hi_x)
                };
                let at_y = if mode == 2 {
                    let ly = qy.wrapping_abs();
                    (if ly > hi_y {
                        hi_y.wrapping_mul(2).wrapping_sub(ly)
                    } else {
                        ly
                    })
                    .max(0)
                    .min(hi_y)
                } else {
                    qy.max(0).min(hi_y)
                };
                let sy = if flip {
                    src_h.wrapping_sub(1).wrapping_sub(at_y)
                } else {
                    at_y
                };
                src.load(at_x, sy)
            };
            let lim_x = (w.max(0) as usize).min(max_x);
            let lim_y = (h.max(0) as usize).min(max_y);
            if step.entry == 11 {
                for y in 0..lim_y {
                    let sy = if flip {
                        h.wrapping_sub(1).wrapping_sub(y as i32)
                    } else {
                        y as i32
                    };
                    for x in 0..lim_x {
                        dst.store(x, y, fetch(x as i32, sy));
                    }
                }
            } else {
                const RINGS: [[i32; 2]; 12] = [
                    [-1, 0], [0, -1], [1, 0], [0, 1],
                    [1, -1], [-1, -1], [-1, 1], [1, 1],
                    [-2, 0], [0, -2], [2, 0], [0, 2],
                ];
                let box_tap = |sx: i32, sy: i32| {
                    let (tx, ty) = (sx.wrapping_mul(2), sy.wrapping_mul(2));
                    scale4(
                        add4(
                            add4(
                                add4(fetch(tx, ty.wrapping_add(1)), fetch(tx.wrapping_add(1), ty.wrapping_add(1))),
                                fetch(tx.wrapping_add(1), ty),
                            ),
                            fetch(tx, ty),
                        ),
                        0.25,
                    )
                };
                let bw = lim_x + 4;
                let bh = lim_y + 4;
                let mut boxes = vec![[0.0f32; 4]; bw * bh];
                for by in 0..bh {
                    let sy = by as i32 - 2;
                    let row = by * bw;
                    for bx in 0..bw {
                        boxes[row + bx] = box_tap(bx as i32 - 2, sy);
                    }
                }
                let taps = if w > 0 { 12 } else { 0 };
                for y in 0..lim_y {
                    let sy = if flip {
                        h.wrapping_sub(1).wrapping_sub(y as i32)
                    } else {
                        y as i32
                    };
                    for x in 0..lim_x {
                        let sx = x as i32;
                        let at = |qx: i32, qy: i32| {
                            if qx >= -2 && qy >= -2 && qx < lim_x as i32 + 2 && qy < lim_y as i32 + 2 {
                                boxes[(qy + 2) as usize * bw + (qx + 2) as usize]
                            } else {
                                box_tap(qx, qy)
                            }
                        };
                        let mut rings = [[0.0f32; 4]; 3];
                        for (i, &[ox, oy]) in RINGS[..taps].iter().enumerate() {
                            rings[i >> 2] = add4(rings[i >> 2], at(sx.wrapping_add(ox), sy.wrapping_add(oy)));
                        }
                        dst.store(x, y, diamond(at(sx, sy), rings[0], rings[1], rings[2]));
                    }
                }
            }
        }
        13 => {
            let src = resolve_tex(&step.bindings[0], frame, textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let lim_x = (p[0] as usize).min(max_x);
            let lim_y = (p[1] as usize).min(max_y);
            let flip = p[4] > 0.5;
            let tap = |bx: f32, by: f32, ox: f32, oy: f32| {
                let ux = bx + ox * p[2];
                let mut uy = by + oy * p[3];
                if flip {
                    uy = 1. - uy;
                }
                src.sample_level([ux, uy], 0.)
            };
            for y in 0..lim_y {
                let gy = if flip { p[1] - 1. - y as f32 } else { y as f32 };
                let by = p[3] * (gy + 0.5);
                for x in 0..lim_x {
                    let bx = p[2] * (x as f32 + 0.5);
                    let dg = add4(
                        add4(add4(tap(bx, by, 1., -1.), tap(bx, by, -1., -1.)), tap(bx, by, -1., 1.)),
                        tap(bx, by, 1., 1.),
                    );
                    let ax1 = add4(
                        add4(add4(tap(bx, by, -1., 0.), tap(bx, by, 0., -1.)), tap(bx, by, 1., 0.)),
                        tap(bx, by, 0., 1.),
                    );
                    let ax2 = add4(
                        add4(add4(tap(bx, by, -2., 0.), tap(bx, by, 0., -2.)), tap(bx, by, 2., 0.)),
                        tap(bx, by, 0., 2.),
                    );
                    dst.store(x, y, diamond(tap(bx, by, 0., 0.), ax1, dg, ax2));
                }
            }
        }
        14 => {
            let segments = resolve_storage(&step.bindings[0])?;
            let count = (segments[0] as usize).min((segments.len() / 4).saturating_sub(1));
            let pixel = segments[1];
            for y in 0..max_y {
                let py = (y as f32 + 0.5) * pixel;
                for x in 0..max_x {
                    let px = (x as f32 + 0.5) * pixel;
                    let mut best = 1e30_f32;
                    let mut winding = 0i32;
                    for i in 1..=count {
                        let base = i * 4;
                        let (sx, sy, sz, sw) = (
                            segments[base],
                            segments[base + 1],
                            segments[base + 2],
                            segments[base + 3],
                        );
                        let (ex, ey) = (sz - sx, sw - sy);
                        let (wx, wy) = (px - sx, py - sy);
                        let t = saturate((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-12));
                        let (qx, qy) = (wx - t * ex, wy - t * ey);
                        best = best.min(qx * qx + qy * qy);
                        let below = sy <= py;
                        if below == (sw > py) {
                            let side = ex * wy - ey * wx;
                            if below && side > 0. {
                                winding += 1;
                            }
                            if !below && side < 0. {
                                winding -= 1;
                            }
                        }
                    }
                    let d = best.sqrt();
                    dst.store(x, y, [if winding != 0 { -d } else { d }, 0., 0., 1.]);
                }
            }
        }
        15 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
            let (dx, dy) = (p[0] as i32, p[1] as i32);
            let sigma = p[2];
            let radius = (sigma * 3.).ceil() as i32;
            let weights: Vec<f32> = (-radius..=radius)
                .map(|k| (-0.5 * (k * k) as f32 / (sigma * sigma)).exp())
                .collect();
            let total: f32 = weights.iter().sum();
            for y in 0..max_y {
                for x in 0..max_x {
                    let mut sum = 0.0f32;
                    for (idx, k) in (-radius..=radius).enumerate() {
                        let sx = (x as i32).wrapping_add(dx.wrapping_mul(k));
                        let sy = (y as i32).wrapping_add(dy.wrapping_mul(k));
                        let s = half_round(in_a.load_clamped(sx, sy)[0]);
                        sum += weights[idx] * s;
                    }
                    dst.store(x, y, [half_round(sum / total), 0., 0., 1.]);
                }
            }
        }
        16 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
            let in_b = resolve_tex(&step.bindings[3], frame, textures, images)?;
            let (zero, one) = (p[0], p[1]);
            for y in 0..max_y {
                let yi = y as i32;
                for x in 0..max_x {
                    let xi = x as i32;
                    let n = unit([
                        in_b.load_clamped(xi + 1, yi)[0] - in_b.load_clamped(xi - 1, yi)[0],
                        in_b.load_clamped(xi, yi - 1)[0] - in_b.load_clamped(xi, yi + 1)[0],
                    ]);
                    let d = zero
                        + half_round(saturate((zero - in_a.load_clamped(xi, yi)[0]) / (zero - one)))
                            * (one - zero);
                    dst.store(x, y, [half_round(d), half_round(n[0]), half_round(n[1]), 1.]);
                }
            }
        }
        17 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let arg = [p[4], p[5], p[6], p[7]];
            let arg2 = [p[8], p[9], p[10]];
            for y in 0..max_y {
                let qy = p[1] - (y as f32 + 0.5) * p[2];
                for x in 0..max_x {
                    let qx = p[0] + (x as f32 + 0.5) * p[2];
                    let q = [qx, qy];
                    let r = supercircle_sdf([qx.abs(), qy.abs()], [arg[0], arg[1]], arg2[2], [arg2[0], arg2[1]]);
                    let sg = signs(q);
                    let oval = unit([qx, arg[0] * qy / arg[1]]);
                    let n = unit(mix2([r[1] * sg[0], r[2] * sg[1]], oval, arg[3]));
                    dst.store(x, y, [half_round(r[0]), half_round(n[0]), half_round(n[1]), 1.]);
                }
            }
        }
        18 => {
            let p = resolve_uniform(&step.bindings[0])?;
            for y in 0..max_y {
                for x in 0..max_x {
                    dst.store(x, y, [p[0], 0., 0., 0.]);
                }
            }
        }
        19 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
            let in_b = resolve_tex(&step.bindings[3], frame, textures, images)?;
            let (ox, oy) = (p[0] as i32, p[1] as i32);
            let (smooth, clamp) = (p[2], p[3]);
            let b_dims = in_b.dims();
            for y in 0..max_y {
                let qy = (y as i32).wrapping_sub(oy);
                for x in 0..max_x {
                    let qx = (x as i32).wrapping_sub(ox);
                    let mut a = in_a.load(x as i32, y as i32);
                    if qx >= 0 && qy >= 0 && qx < b_dims[0] as i32 && qy < b_dims[1] as i32 {
                        let e = in_b.load(qx, qy);
                        let db = e[0].min(clamp);
                        if a[3] <= 0. {
                            a = [db, e[1], e[2], 1.];
                        } else {
                            let k = smooth * saturate(0.5 - 0.5 * (a[1] * e[1] + a[2] * e[2]));
                            let h = if k > 0. {
                                saturate(0.5 + 0.5 * (db - a[0]) / k)
                            } else if a[0] <= db {
                                1.
                            } else {
                                0.
                            };
                            let d = mix(db, a[0], h) - k * h * (1. - h);
                            let nx = mix(e[1], a[1], h);
                            let ny = mix(e[2], a[2], h);
                            a = [half_round(d), half_round(nx), half_round(ny), 1.];
                        }
                    }
                    dst.store(x, y, a);
                }
            }
        }
        20 => {
            let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
            let a_dims = in_a.dims();
            for y in 0..max_y {
                let ay = y as i32 - 1;
                for x in 0..max_x {
                    let ax = x as i32 - 1;
                    let val = if ax >= 0 && ay >= 0 && ax < a_dims[0] as i32 && ay < a_dims[1] as i32 {
                        in_a.load(ax, ay)
                    } else {
                        [0.; 4]
                    };
                    dst.store(x, y, val);
                }
            }
        }
        23 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let mask = resolve_tex(&step.bindings[2], frame, textures, images)?;
            for y in 0..max_y {
                let yi = y as i32;
                for x in 0..max_x {
                    let xi = x as i32;
                    let c = flood_alpha(mask, xi, yi);
                    let low = flood_alpha(mask, xi - 1, yi)
                        .min(flood_alpha(mask, xi + 1, yi))
                        .min(flood_alpha(mask, xi, yi - 1).min(flood_alpha(mask, xi, yi + 1)));
                    let seed = if low <= p[0] && c > p[0] {
                        [x as u32, y as u32]
                    } else {
                        [0, 0]
                    };
                    dst.store(x, y, flood_pack(seed));
                }
            }
        }
        24 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let mask = resolve_tex(&step.bindings[2], frame, textures, images)?;
            let seeds = resolve_tex(&step.bindings[3], frame, textures, images)?;
            let jump = p[0] as i32;
            let thresh = p[1];
            for y in 0..max_y {
                let yi = y as i32;
                for x in 0..max_x {
                    let xi = x as i32;
                    let inside = flood_alpha(mask, xi, yi) > thresh;
                    let mut best = 1e30_f32;
                    let mut found = false;
                    let mut seed = [x as u32, y as u32];
                    for i in -1i32..=1 {
                        for j in -1i32..=1 {
                            let s = flood_seed(
                                seeds,
                                xi.wrapping_add(i.wrapping_mul(jump)),
                                yi.wrapping_add(j.wrapping_mul(jump)),
                            );
                            if s[0] == 0 {
                                continue;
                            }
                            let dx = xi as f32 - s[0] as f32;
                            let dy = yi as f32 - s[1] as f32;
                            let a = flood_alpha(mask, s[0] as i32, s[1] as i32);
                            let cand = if inside { a } else { 1. - a } + (dx * dx + dy * dy).sqrt();
                            if cand < best {
                                seed = s;
                                best = half_round(cand.min(65504.));
                                found = true;
                            }
                        }
                    }
                    if !found {
                        seed = [0, 0];
                    }
                    dst.store(x, y, flood_pack(seed));
                }
            }
        }
        25 => {
            let p = resolve_uniform(&step.bindings[0])?;
            let mask = resolve_tex(&step.bindings[2], frame, textures, images)?;
            let seeds = resolve_tex(&step.bindings[3], frame, textures, images)?;
            for y in 0..max_y {
                let yi = y as i32;
                for x in 0..max_x {
                    let xi = x as i32;
                    let s = flood_seed(seeds, xi, yi);
                    let inside = p[0] < flood_alpha(mask, xi, yi);
                    let dx = xi as f32 - s[0] as f32;
                    let dy = yi as f32 - s[1] as f32;
                    let big_l = (dx * dx + dy * dy).sqrt();
                    let d = (if inside { -big_l } else { big_l }
                        + 0.5
                        - flood_alpha(mask, s[0] as i32, s[1] as i32))
                        * p[1];
                    dst.store(x, y, [half_round(d), 0., 0., 1.]);
                }
            }
        }
        _ => return None,
    }
    match step.target {
        Target::Texture(i, mip) => *textures.get_mut(i)?.mips.get_mut(mip as usize)? = dst,
        Target::Image => *image_out?.mips.first_mut()? = dst,
        Target::Frame => return None,
    }
    Some(())
}

fn draw_rect(area: Option<[f32; 4]>, dims: [usize; 2]) -> [i32; 4] {
    match area {
        Some([x, y, w, h]) => {
            let x0 = (x.floor() as i32).clamp(0, dims[0] as i32);
            let y0 = (y.floor() as i32).clamp(0, dims[1] as i32);
            let x1 = ((x + w).ceil() as i32).clamp(x0, dims[0] as i32);
            let y1 = ((y + h).ceil() as i32).clamp(y0, dims[1] as i32);
            [x0, y0, x1, y1]
        }
        None => [0, 0, dims[0] as i32, dims[1] as i32],
    }
}

fn tint_pixel(v: &[f32], b: [f32; 4], di: f32, fwi: f32) -> [f32; 4] {
    let bz = [v[29], v[30], v[31], v[32]];
    let g = if di <= v[22] {
        v[25]
    } else if di <= v[23] {
        mix(v[25], v[26], (di - v[22]) / (v[23] - v[22]).max(1e-6))
    } else if di <= v[24] {
        mix(
            v[26],
            v[27],
            bezier_y((di - v[23]) / (v[24] - v[23]).max(1e-6), bz),
        )
    } else {
        v[27]
    };
    let cov = g * saturate(0.5 - (di + v[28]) / fwi);
    if cov <= 0. {
        b
    } else {
        vibrant(v, cov, b, v[20], v[33] > 0.)
    }
}

fn rim_pixel(u: &[f32], v: &[f32], b0: [f32; 4], s: [f32; 4], dd: f32, fwi: f32) -> [f32; 4] {
    let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
    let dk = v[25] * (il * s[1]) + v[26] * (il * s[2]);
    let i1 = band(dd, fwi, v[22], v[32], v[23], dk);
    let i2 = band(dd, fwi, v[27], v[32], v[28], -dk);
    let i3 = band(dd, fwi, v[34], 1., v[35], dk);
    let i4 = band(dd, fwi, v[37], 1., v[38], -dk);
    if ((i2 + i1) + i3) + i4 < 1e-6 || dd < -5. {
        b0
    } else {
        let b = lin4p(u, b0);
        let a = (gain(i3, v[36]) + gain(i1, v[24])) * v[45]
            + (gain(i4, v[39]) + gain(i2, v[29])) * v[49];
        enc4p(u, vibrant(v, a * v[50], b, v[20], false))
    }
}

fn run_draw(
    step: &Step,
    frame: &mut FrameBuf,
    textures: &mut [TextureBuf],
    images: &[TextureBuf],
) -> Option<()> {
    let StepKind::Draw { blend, area } = step.kind else {
        return None;
    };
    let target_dims = match step.target {
        Target::Frame => frame.full,
        Target::Texture(i, mip) => {
            let m = textures.get(i)?.mips.get(mip as usize)?;
            [m.width, m.height]
        }
        Target::Image => return None,
    };
    let [x0, y0, x1, y1] = draw_rect(area, target_dims);
    if x1 <= x0 || y1 <= y0 {
        return Some(());
    }
    let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if step.target == Target::Frame
        && step.entry == 1
        && !matches!(step.bindings[0], Binding::Frame)
        && !matches!(step.bindings[4], Binding::Frame)
    {
        let tex = resolve_tex(&step.bindings[0], None, textures, images)?;
        let u = resolve_uniform(&step.bindings[2])?;
        let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
        let q = u4(resolve_uniform(&step.bindings[5])?, 0);
        let inv_scale = 1. / u[ul::DEVICE_SCALE];
        let ox = u[ul::ORIGIN_PX];
        let oy = u[ul::ORIGIN_PX + 1];
        let eval_pt = |px: i32, py: i32| {
            [
                (px as f32 + 0.5 + ox) * inv_scale,
                (py as f32 + 0.5 + oy) * inv_scale,
            ]
        };
        let mut qy = y0 & !1;
        while qy < y1 {
            let mut qx = x0 & !1;
            while qx < x1 {
                let pts = [
                    eval_pt(qx, qy),
                    eval_pt(qx + 1, qy),
                    eval_pt(qx, qy + 1),
                    eval_pt(qx + 1, qy + 1),
                ];
                let ss = pts.map(|pt| scene_sdf(u, sdf, q, pt, false));
                let fw = quad_fwidth(ss.map(|s| s[0]), EPS);
                for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    let (px, py) = (qx + dx, qy + dy);
                    if px >= x0 && px < x1 && py >= y0 && py < y1 {
                        frame.store(px, py, glass_pixel(u, tex, sdf, q, pts[idx], ss[idx], fw[idx]), blend);
                    }
                }
                qx += 2;
            }
            qy += 2;
        }
        return Some(());
    }
    if step.target == Target::Frame
        && matches!(step.entry, 2 | 3)
        && !matches!(step.bindings[4], Binding::Frame)
    {
        let u = resolve_uniform(&step.bindings[2])?;
        let v = resolve_uniform(&step.bindings[3])?;
        let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
        let q = u4(resolve_uniform(&step.bindings[5])?, 0);
        let inv_scale = 1. / u[ul::DEVICE_SCALE];
        let ox = u[ul::ORIGIN_PX];
        let oy = u[ul::ORIGIN_PX + 1];
        let is_tex = sdf.dims()[0] > 1;
        let eval_pt = |px: i32, py: i32| {
            [
                (px as f32 + 0.5 + ox) * inv_scale,
                (py as f32 + 0.5 + oy) * inv_scale,
            ]
        };
        let mut strip = vec![[0.0f32; 4]; rw * 2];
        let mut qy = y0 & !1;
        while qy < y1 {
            {
                let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let mut qx = x0 & !1;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    if step.entry == 2 {
                        let d = pts.map(|pt| scene_sdf(u, sdf, q, pt, false)[0]);
                        let fw = quad_fwidth(d, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px < x0 || px >= x1 || py < y0 || py >= y1 {
                                continue;
                            }
                            let b = tex.load(px, py);
                            let out = if is_tex && !covered(sdf, q, pts[idx]) {
                                b
                            } else {
                                tint_pixel(v, b, d[idx], fw[idx])
                            };
                            strip[(dy as usize) * rw + (px - x0) as usize] = out;
                        }
                    } else {
                        let ss = pts.map(|pt| scene_sdf(u, sdf, q, pt, false));
                        let big_d = ss.map(|s| {
                            let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
                            let d0 = -(v[33] + s[0]);
                            if v[40] != 0. { il * d0 } else { d0 }
                        });
                        let fw = quad_fwidth(big_d, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px < x0 || px >= x1 || py < y0 || py >= y1 {
                                continue;
                            }
                            let b0 = tex.load(px, py);
                            let out = if is_tex && !covered(sdf, q, pts[idx]) {
                                b0
                            } else {
                                rim_pixel(u, v, b0, ss[idx], big_d[idx], fw[idx])
                            };
                            strip[(dy as usize) * rw + (px - x0) as usize] = out;
                        }
                    }
                    qx += 2;
                }
            }
            for dy in 0..2 {
                let py = qy + dy;
                if py >= y0 && py < y1 {
                    let row = dy as usize * rw;
                    for px in x0..x1 {
                        frame.store(px, py, strip[row + (px - x0) as usize], blend);
                    }
                }
            }
            qy += 2;
        }
        return Some(());
    }
    let mut staged = vec![[0.0f32; 4]; rw * rh];
    match step.entry {
        1 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let qy0 = y0 & !1;
            let qx0 = x0 & !1;
            let mut qy = qy0;
            while qy < y1 {
                let mut qx = qx0;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let ss = pts.map(|pt| scene_sdf(u, sdf, q, pt, false));
                    let fw = quad_fwidth(ss.map(|s| s[0]), EPS);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px >= x0 && px < x1 && py >= y0 && py < y1 {
                            staged[(py - y0) as usize * rw + (px - x0) as usize] =
                                glass_pixel(u, tex, sdf, q, pts[idx], ss[idx], fw[idx]);
                        }
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
        2 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let is_tex = sdf.dims()[0] > 1;
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let mut qy = y0 & !1;
            while qy < y1 {
                let mut qx = x0 & !1;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let d = pts.map(|pt| scene_sdf(u, sdf, q, pt, false)[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px < x0 || px >= x1 || py < y0 || py >= y1 {
                            continue;
                        }
                        let b = tex.load(px, py);
                        let out = if is_tex && !covered(sdf, q, pts[idx]) {
                            b
                        } else {
                            tint_pixel(v, b, d[idx], fw[idx])
                        };
                        staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
        3 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let is_tex = sdf.dims()[0] > 1;
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let mut qy = y0 & !1;
            while qy < y1 {
                let mut qx = x0 & !1;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let ss = pts.map(|pt| scene_sdf(u, sdf, q, pt, false));
                    let big_d = ss.map(|s| {
                        let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
                        let d0 = -(v[33] + s[0]);
                        if v[40] != 0. { il * d0 } else { d0 }
                    });
                    let fw = quad_fwidth(big_d, 0.0001);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px < x0 || px >= x1 || py < y0 || py >= y1 {
                            continue;
                        }
                        let b0 = tex.load(px, py);
                        let out = if is_tex && !covered(sdf, q, pts[idx]) {
                            b0
                        } else {
                            rim_pixel(u, v, b0, ss[idx], big_d[idx], fw[idx])
                        };
                        staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
        4 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let p = resolve_uniform(&step.bindings[6])?;
            let aux = resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
            let noise = resolve_tex(&step.bindings[8], Some(frame), textures, images)?;
            let off = p[69] > 0.5;
            for py in y0..y1 {
                for px in x0..x1 {
                    let fpx = px as f32 + 0.5 + p[80];
                    let fpy = py as f32 + 0.5 + p[81];
                    let dst = lin4p(u, tex.load(fpx as i32, fpy as i32));
                    let root = [fpx + p[76], fpy + p[77]];
                    let pt = [root[0] / p[22], root[1] / p[22]];
                    let mut cov = p[21];
                    let mut clipped = 1.0f32;
                    if p[29] > 0.5 {
                        cov *= stretched_coverage(p, pt, [p[24], p[25], p[26], p[27]], p[28]);
                    }
                    if p[36] > 0.5 {
                        cov *= aux.sample_level([(pt[0] - p[32]) / p[34], (pt[1] - p[33]) / p[35]], 0.)[0];
                    }
                    if p[45] > 0.5 {
                        clipped = stretched_coverage(p, pt, [p[40], p[41], p[42], p[43]], p[44]);
                    }
                    if !off {
                        cov *= clipped;
                    }
                    if p[53] > 0.5 {
                        cov *= 1. - squircle_coverage(pt, [p[48], p[49], p[50], p[51]], p[52], p[22]);
                    }
                    if p[56] > 0.5 {
                        let centre = [p[57], p[58]];
                        if p[70] > 0. {
                            cov *= sampled_shadow(p, aux, pt, centre, p[59], p[70]);
                        } else {
                            let mut sh = p[61] * control_box_shadow(pt, centre, p[59], p[60]);
                            if off {
                                sh = (sh * 255.).round() / 255.;
                            }
                            cov *= sh;
                        }
                    }
                    let res = if cov <= 0. || clipped <= 0. {
                        if p[47] > 1.5 { [0.; 4] } else { dst }
                    } else {
                        let mut dither = false;
                        let mut amount = 0.0f32;
                        if p[63] > 0.5 {
                            let rpx = root[0].floor();
                            let up = p[68] - 1. - root[1].floor();
                            if rpx >= p[64] && rpx < p[66] && up >= p[65] && up < p[67] {
                                let ax = ((rpx - p[64]) as u32 & 31) as i32;
                                let ay = ((up - p[65]) as u32 & 31) as i32;
                                amount = (noise.load(ax, ay)[0] * 255.).round() / 255. - 0.5;
                                dither = true;
                            }
                        }
                        if off {
                            let mut a = cov;
                            if dither && a > 0. && a < 1. {
                                a = saturate(a + amount * p[71]);
                            }
                            let source = vibrant_source(p, a, dst, p[20]);
                            if p[69] > 1.5 {
                                mix4(dst, over4(dst, source), clipped)
                            } else {
                                let c = scale4(quantize4(source), clipped);
                                if p[47] > 1.5 { c } else { over4(dst, c) }
                            }
                        } else {
                            let source = vibrant_source(p, cov, dst, p[20]);
                            let c = if p[62] > 0.5 { quantize4(source) } else { source };
                            over4(dst, c)
                        }
                    };
                    staged[(py - y0) as usize * rw + (px - x0) as usize] = enc4p(u, res);
                }
            }
        }
        5 | 6 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let p = resolve_uniform(&step.bindings[6])?;
            let aux = resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
            let adims = aux.dims();
            for py in y0..y1 {
                for px in x0..x1 {
                    let fpx = px as f32 + 0.5 + p[80];
                    let fpy = py as f32 + 0.5 + p[81];
                    let ax = (fpx - p[78]) as i32;
                    let ay = (fpy - p[79]) as i32;
                    let a_val = if ax >= 0 && ay >= 0 && ax < adims[0] as i32 && ay < adims[1] as i32 {
                        aux.load(ax, ay)
                    } else {
                        [0.; 4]
                    };
                    let c = scale4(a_val, p[0]);
                    let out = if step.entry == 5 {
                        over4(tex.load(fpx as i32, fpy as i32), c)
                    } else {
                        c
                    };
                    staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                }
            }
        }
        7 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let p = resolve_uniform(&step.bindings[6])?;
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX] + p[80];
            let oy = u[ul::ORIGIN_PX + 1] + p[81];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let mut qy = y0 & !1;
            while qy < y1 {
                let mut qx = x0 & !1;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let d = pts.map(|pt| scene_sdf(u, sdf, q, pt, false)[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px < x0 || px >= x1 || py < y0 || py >= y1 {
                            continue;
                        }
                        let cov = saturate(0.5 - d[idx] / fw[idx]);
                        let fpx = (px as f32 + 0.5 + p[80]) as i32;
                        let fpy = (py as f32 + 0.5 + p[81]) as i32;
                        staged[(py - y0) as usize * rw + (px - x0) as usize] =
                            scale4(tex.load(fpx, fpy), cov);
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
        8 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let p = resolve_uniform(&step.bindings[6])?;
            let aux = resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
            let tdims = tex.dims();
            let adims = aux.dims();
            let ds = disp_scale(u);
            let inv_k = 1. / (p[22] * p[6]);
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + p[80] + p[76]) * inv_k,
                    (py as f32 + 0.5 + p[81] + p[77]) * inv_k,
                ]
            };
            let mut qy = y0 & !1;
            while qy < y1 {
                let mut qx = x0 & !1;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let ss = pts.map(|pt| scene_sdf(u, sdf, q, pt, false));
                    let e = ss.map(|s| -s[0]);
                    let fw = quad_fwidth(e, 0.0001);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px < x0 || px >= x1 || py < y0 || py >= y1 {
                            continue;
                        }
                        let fpx = px as f32 + 0.5 + p[80];
                        let fpy = py as f32 + 0.5 + p[81];
                        let whole = [fpx + p[76], fpy + p[77]];
                        let dst = scale4(tex.load(fpx as i32, fpy as i32), 1. - p[8]);
                        let out = if !(whole[0] >= p[0]
                            && whole[0] < p[2]
                            && whole[1] >= p[1]
                            && whole[1] < p[3])
                        {
                            dst
                        } else {
                            let s = ss[idx];
                            let ei = e[idx];
                            let fwi = fw[idx];
                            let cov = if ei < -5. {
                                0.
                            } else {
                                saturate(ei / fwi + 0.5) * s[3]
                            };
                            if cov < 0.003921569 {
                                dst
                            } else {
                                let height = p[4];
                                let h = saturate(ei / height);
                                let m = (1. - (1. - h) * (1. - h)).sqrt();
                                let gate = saturate((height - ei) / fwi + 0.5);
                                let vx = (1. - m) * s[1] * gate * ds[0];
                                let vy = (1. - m) * s[2] * gate * ds[1];
                                let mut bend = [p[5] * vx, p[5] * vy];
                                let ax = (fpx - p[78]) as i32;
                                let ay = (fpy - p[79]) as i32;
                                let aux_a = if ax >= 0
                                    && ay >= 0
                                    && ax < adims[0] as i32
                                    && ay < adims[1] as i32
                                {
                                    aux.load(ax, ay)[3]
                                } else {
                                    0.
                                };
                                let mut k = aux_a.max(p[7].max(p[8]));
                                if p[7] > 0. {
                                    let lo_x = (p[0] - 0.001).ceil() + 0.5;
                                    let lo_y = (p[1] - 0.001).ceil() + 0.5;
                                    let hi_x = (p[2] + 0.001).floor() - 0.5;
                                    let hi_y = (p[3] + 0.001).floor() - 0.5;
                                    bend = [
                                        (whole[0] + bend[0]).max(lo_x).min(hi_x) - whole[0],
                                        (whole[1] + bend[1]).max(lo_y).min(hi_y) - whole[1],
                                    ];
                                    let min_side = ((p[2] - p[0]) / ds[0]).min((p[3] - p[1]) / ds[1]);
                                    let corner = [0.5 * min_side * ds[0], 0.5 * min_side * ds[1]];
                                    if (whole[0] < p[0] + corner[0] || whole[0] >= p[2] - corner[0])
                                        && (whole[1] < p[1] + corner[1] || whole[1] >= p[3] - corner[1])
                                    {
                                        k = cov;
                                    }
                                }
                                let sampled = tex.sample_level(
                                    [
                                        (fpx + bend[0]) / tdims[0] as f32,
                                        (fpy + bend[1]) / tdims[1] as f32,
                                    ],
                                    0.,
                                );
                                let c = quantize4(scale4(sampled, cov));
                                let inv = 1. - k * c[3];
                                [
                                    dst[0] * inv + k * c[0],
                                    dst[1] * inv + k * c[1],
                                    dst[2] * inv + k * c[2],
                                    dst[3] * inv + k * c[3],
                                ]
                            }
                        };
                        staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
        9 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let tdims = tex.dims();
            let size = [tdims[0] as f32, tdims[1] as f32];
            let ds = disp_scale(u);
            let m = [v[0], v[1], v[2], v[3]];
            let rd = [v[16], v[17]];
            let ad = [v[10], v[11]];
            let r1r = [dot2([m[0], m[1]], rd), rd[0] * m[1] - rd[1] * m[0]];
            let r2r = [dot2([m[2], m[3]], rd), rd[0] * m[3] - rd[1] * m[2]];
            let r1a = [dot2([m[0], m[1]], ad), ad[0] * m[1] - ad[1] * m[0]];
            let r2a = [dot2([m[2], m[3]], ad), ad[0] * m[3] - ad[1] * m[2]];
            let rect = [v[18], v[19], v[20], v[21]];
            let content = rect[2] > 0.;
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let mut qy = y0 & !1;
            while qy < y1 {
                let mut qx = x0 & !1;
                while qx < x1 {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let ss = pts.map(|pt| scene_sdf(u, sdf, q, pt, false));
                    let d = ss.map(|s| s[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px < x0 || px >= x1 || py < y0 || py >= y1 {
                            continue;
                        }
                        let s = ss[idx];
                        let out = if s[3] < 0.001 {
                            [0.; 4]
                        } else {
                            let di = d[idx];
                            let n = [s[1], s[2]];
                            let cov = saturate(0.5 - di / fw[idx]);
                            let vr = [dot2(r1r, n) * ds[0], dot2(r2r, n) * ds[1]];
                            let va = [dot2(r2a, n) * ds[1], dot2(r1a, n) * ds[0]];
                            let (uv, pixels, corner) = if content {
                                (
                                    [(pts[idx][0] - rect[0]) / rect[2], (pts[idx][1] - rect[1]) / rect[3]],
                                    size,
                                    [0., 0.],
                                )
                            } else {
                                (
                                    [pts[idx][0] / u[ul::CANVAS_SIZE], pts[idx][1] / u[ul::CANVAS_SIZE + 1]],
                                    [
                                        u[ul::CANVAS_SIZE] * u[ul::DEVICE_SCALE],
                                        u[ul::CANVAS_SIZE + 1] * u[ul::DEVICE_SCALE],
                                    ],
                                    [v[22], v[23]],
                                )
                            };
                            let b_r = bevel(v[4], v[5], -di - v[6]);
                            let b_a = bevel(v[7], v[8], -di - v[9]);
                            let base = [uv[0] + b_r * vr[0], uv[1] + b_r * vr[1]];
                            let o = [b_a * va[0], b_a * va[1]];
                            let mut acc = [0.0f32; 3];
                            let mut sum = 0.0f32;
                            for k in 0..3 {
                                let w = 1. - k as f32 * 0.33333334;
                                let c = tex.sample_level(
                                    [
                                        ((base[0] + w * o[0]) * pixels[0] - corner[0]) / size[0],
                                        ((base[1] + w * o[1]) * pixels[1] - corner[1]) / size[1],
                                    ],
                                    0.,
                                );
                                let ia = 1. / c[3].max(1e-6);
                                acc[0] += c[0] * ia * w;
                                acc[1] += c[1] * ia * (1. - w);
                                sum += c[3];
                            }
                            for k in 0..4 {
                                let w = k as f32 * 0.33333334;
                                let c = tex.sample_level(
                                    [
                                        ((base[0] - w * o[0]) * pixels[0] - corner[0]) / size[0],
                                        ((base[1] - w * o[1]) * pixels[1] - corner[1]) / size[1],
                                    ],
                                    0.,
                                );
                                let ia = 1. / c[3].max(1e-6);
                                acc[1] += c[1] * ia * (1. - w);
                                acc[2] += c[2] * ia * w;
                                sum += c[3];
                            }
                            let a = ((s[3] * 0.14285715) * cov) * sum;
                            let rgb = [acc[0] * 0.5, acc[1] * 0.33333334, acc[2] * 0.5];
                            let edr = u[ul::EDR_SCALE];
                            let res = [rgb[0] * a * edr, rgb[1] * a * edr, rgb[2] * a * edr, a];
                            let (es, ee) = (v[12], v[13]);
                            let t = if ee != es {
                                saturate((di - es) / (ee - es))
                            } else if di > es {
                                1.
                            } else {
                                0.
                            };
                            scale4(res, 1. - mix(v[14], v[15], t))
                        };
                        staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
        21 => {
            let src = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let (ox, oy) = (p[0] as i32, p[1] as i32);
            for py in y0..y1 {
                for px in x0..x1 {
                    staged[(py - y0) as usize * rw + (px - x0) as usize] =
                        src.load(px.wrapping_add(ox), py.wrapping_add(oy));
                }
            }
        }
        22 => {
            let src = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let kept = resolve_tex(&step.bindings[1], Some(frame), textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let (ox, oy, alpha) = (p[0] as i32, p[1] as i32, p[2]);
            for py in y0..y1 {
                for px in x0..x1 {
                    staged[(py - y0) as usize * rw + (px - x0) as usize] = mix4(
                        kept.load(px.wrapping_sub(ox), py.wrapping_sub(oy)),
                        src.load(px, py),
                        alpha,
                    );
                }
            }
        }
        _ => return None,
    }

    match step.target {
        Target::Frame => {
            for py in y0..y1 {
                let row = (py - y0) as usize * rw;
                for px in x0..x1 {
                    frame.store(px, py, staged[row + (px - x0) as usize], blend);
                }
            }
        }
        Target::Texture(i, mip) => {
            let dst = textures.get_mut(i)?.mips.get_mut(mip as usize)?;
            let clamp_src = matches!(dst.data, MipData::Rgba8(_));
            for py in y0..y1 {
                let row = (py - y0) as usize * rw;
                for px in x0..x1 {
                    let s = staged[row + (px - x0) as usize];
                    let out = match blend {
                        Blend::Replace => s,
                        Blend::SourceOver => over4(
                            dst.get_unchecked(px as usize, py as usize),
                            if clamp_src { s.map(|v| v.clamp(0., 1.)) } else { s },
                        ),
                    };
                    dst.store(px as usize, py as usize, out);
                }
            }
        }
        Target::Image => return None,
    }
    Some(())
}

impl Painter<'_> {
    pub(super) fn lens(
        &self,
        image: &mut PictureLayer,
        bytes: &[u8],
        clip: Edges,
    ) -> Result<bool, PaintError> {
        let program = decode(bytes).ok_or(Error::Effect)?;
        if self.flat_frost {
            return Ok(false);
        }
        if !clip.positive() {
            return Ok(true);
        }
        let full_edges = self.screen().unwrap_or_else(|| super::glass::edges(image.area()));
        let full = [
            (full_edges.right - full_edges.left).max(0.) as usize,
            (full_edges.bottom - full_edges.top).max(0.) as usize,
        ];
        if full[0] == 0 || full[1] == 0 {
            return Ok(true);
        }
        let mut draw_bounds: Option<Edges> = None;
        for step in &program.steps {
            if step.target == Target::Frame
                && let StepKind::Draw { area: Some([x, y, w, h]), .. } = step.kind
            {
                let rect = Edges {
                    left: f64::from(x.floor()),
                    top: f64::from(y.floor()),
                    right: f64::from((x + w).ceil()),
                    bottom: f64::from((y + h).ceil()),
                };
                draw_bounds = Some(match draw_bounds {
                    Some(old) => Edges {
                        left: old.left.min(rect.left),
                        top: old.top.min(rect.top),
                        right: old.right.max(rect.right),
                        bottom: old.bottom.max(rect.bottom),
                    },
                    None => rect,
                });
            }
        }
        let Some(draw_bounds) = draw_bounds else {
            return Ok(true);
        };
        let draw_part = draw_bounds
            .intersect(super::glass::edges(image.area()))
            .intersect(full_edges)
            .intersect(clip);
        if !draw_part.positive() {
            return Ok(true);
        }
        let work_rect = Edges {
            left: (f64::from(program.bounds[0]).floor() - 2.).min(draw_bounds.left),
            top: (f64::from(program.bounds[1]).floor() - 2.).min(draw_bounds.top),
            right: (f64::from(program.bounds[0] + program.bounds[2]).ceil() + 2.).max(draw_bounds.right),
            bottom: (f64::from(program.bounds[1] + program.bounds[3]).ceil() + 2.).max(draw_bounds.bottom),
        }
        .intersect(full_edges);
        if !work_rect.positive() {
            return Ok(true);
        }
        let merged;
        let backdrop = if self.behind.is_some() {
            let Some(layer) = self.below(image, work_rect)? else {
                return Ok(false);
            };
            merged = layer;
            &merged
        } else {
            &*image
        };
        let src_area = backdrop.area();
        let left = work_rect.left as i64;
        let top = work_rect.top as i64;
        let width = (work_rect.right as i64 - left) as usize;
        let height = (work_rect.bottom as i64 - top) as usize;
        let stride = (src_area.columns.end - src_area.columns.start) as usize;
        let src = backdrop.bgra().as_chunks::<4>().0;
        let mut rgba = vec![0u8; width * height * 4];
        for y in 0..height {
            let sy = top + y as i64 - src_area.rows.start;
            if sy < 0 || sy >= src_area.rows.end - src_area.rows.start {
                continue;
            }
            let src_row = sy as usize * stride;
            let dst_row = y * width * 4;
            for x in 0..width {
                let sx = left + x as i64 - src_area.columns.start;
                if sx < 0 || sx >= stride as i64 {
                    continue;
                }
                let [b, g, r, a] = src[src_row + sx as usize];
                let out = dst_row + x * 4;
                rgba[out] = r;
                rgba[out + 1] = g;
                rgba[out + 2] = b;
                rgba[out + 3] = a;
            }
        }
        let mut frame = FrameBuf {
            full,
            origin: [left as i32, top as i32],
            width,
            height,
            rgba,
        };
        let mut images = Vec::with_capacity(program.images.len());
        for def in &program.images {
            let buf = match &def.content {
                ImageContent::Pixels(bytes) => TextureBuf::from_bytes(def.desc, bytes),
                ImageContent::Steps { textures, steps } => {
                    let mut inner_textures: Vec<_> =
                        textures.iter().copied().map(TextureBuf::new).collect();
                    let mut out = TextureBuf::new(def.desc);
                    for step in steps {
                        run_compute(step, None, &mut inner_textures, &images, Some(&mut out))
                            .ok_or(Error::Effect)?;
                    }
                    out
                }
            };
            images.push(buf);
        }
        let mut textures: Vec<_> = program.textures.iter().copied().map(TextureBuf::new).collect();
        for step in &program.steps {
            match step.kind {
                StepKind::Compute { .. } => {
                    run_compute(step, Some(&frame), &mut textures, &images, None)
                        .ok_or(Error::Effect)?;
                }
                StepKind::Draw { .. } => {
                    run_draw(step, &mut frame, &mut textures, &images).ok_or(Error::Effect)?;
                }
            }
        }
        let write_rect = Edges {
            left: draw_part.left.floor(),
            top: draw_part.top.floor(),
            right: draw_part.right.ceil(),
            bottom: draw_part.bottom.ceil(),
        };
        let wl = write_rect.left as i64;
        let wt = write_rect.top as i64;
        let ww = (write_rect.right as i64 - wl) as usize;
        let wh = (write_rect.bottom as i64 - wt) as usize;
        let mut bgra = vec![0u8; ww * wh * 4];
        for y in 0..wh {
            let fy = (wt + y as i64 - top) as usize;
            let src_row = fy * width * 4;
            let dst_row = y * ww * 4;
            for x in 0..ww {
                let fx = (wl + x as i64 - left) as usize;
                let s = src_row + fx * 4;
                let d = dst_row + x * 4;
                bgra[d] = frame.rgba[s + 2];
                bgra[d + 1] = frame.rgba[s + 1];
                bgra[d + 2] = frame.rgba[s];
                bgra[d + 3] = frame.rgba[s + 3];
            }
        }
        let source = Image::new(&bgra, ww, wh, ww * 4).ok_or(Error::Geometry)?;
        let mut layer = PictureLayer::covering(write_rect.points(1.))?;
        layer.draw_pixels(source, write_rect.points(1.), Affine::IDENTITY, true, None, None)?;
        if draw_part != write_rect {
            let coverage = polygon_coverage(&[corners(draw_part)], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
            image.composite(&layer, 1.)?;
        } else {
            let area = Area {
                columns: wl..wl + ww as i64,
                rows: wt..wt + wh as i64,
            };
            image.ink().canvas_mut().replace(&area, layer.ink().canvas());
        }
        Ok(true)
    }
}
