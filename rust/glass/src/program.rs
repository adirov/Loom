pub const MAGIC: u32 = 0x4c47_4c31;
pub const MAX_SIDE: i64 = 16384;
pub const MAX_TEXTURES: usize = 64;
pub const MAX_IMAGES: usize = 64;
pub const MAX_STEPS: usize = 256;
pub const MAX_BYTES: i64 = 64 << 20;
pub const MAX_BINDINGS: usize = 16;
pub const MAX_VALUES: usize = 1 << 16;
const MAX_DRAW: i64 = 1024;

macro_rules! tagged {
    ($name:ident, $initial:literal, $first:ident, $($rest:ident,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u32)]
        pub enum $name {
            $first = $initial,
            $($rest,)*
        }

        impl $name {
            pub fn read(tag: u64) -> Option<Self> {
                let index = usize::try_from(tag.checked_sub($initial)?).ok()?;
                [Self::$first, $(Self::$rest,)*].get(index).copied()
            }
        }
    };
}

tagged!(Shader, 1,
    Body, Overlay, Controls, Pyramid8, Pyramid16, Sdf, Opacity, Flood,
);

tagged!(Entry, 1,
    GlassFrag, TintFrag, RimFrag, VibrantFrag, GroupFrag, OverFrag, ClipFrag, DisplaceFrag, ForegroundFrag, Capture, CopyBase, CopyBlur, Downsample, PathCS, BlurCS, GradientsCS, RoundedCS, ClearCS, UnionCS, BorderCS, KeepFrag, MixFrag, FloodInitCS, FloodJumpCS, FloodFieldCS, SoftenCS, NormalsCS,
);

impl Entry {
    pub fn name(self) -> &'static str {
        match self {
            Self::GlassFrag => "glass_frag",
            Self::TintFrag => "tint_frag",
            Self::RimFrag => "rim_frag",
            Self::VibrantFrag => "vibrant_frag",
            Self::GroupFrag => "group_frag",
            Self::OverFrag => "over_frag",
            Self::ClipFrag => "clip_frag",
            Self::DisplaceFrag => "displace_frag",
            Self::ForegroundFrag => "foreground_frag",
            Self::Capture => "lg_capture",
            Self::CopyBase => "lg_copy_base",
            Self::CopyBlur => "lg_copy_blur",
            Self::Downsample => "lg_downsample",
            Self::PathCS => "path_cs",
            Self::BlurCS => "blur_cs",
            Self::GradientsCS => "gradients_cs",
            Self::RoundedCS => "rounded_cs",
            Self::ClearCS => "clear_cs",
            Self::UnionCS => "union_cs",
            Self::BorderCS => "border_cs",
            Self::KeepFrag => "keep_frag",
            Self::MixFrag => "mix_frag",
            Self::FloodInitCS => "flood_init_cs",
            Self::FloodJumpCS => "flood_jump_cs",
            Self::FloodFieldCS => "flood_field_cs",
            Self::SoftenCS => "soften_cs",
            Self::NormalsCS => "normals_cs",
        }
    }
}

tagged!(Format, 0,
    Rgba8Unorm, Rgba16Float, R32Float, R8Unorm,
);

impl Format {
    pub fn bytes_per_texel(self) -> i64 {
        match self {
            Self::Rgba8Unorm | Self::R32Float => 4,
            Self::Rgba16Float => 8,
            Self::R8Unorm => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture {
    pub width: i64,
    pub height: i64,
    pub format: Format,
    pub mips: i64,
}

impl Texture {
    pub const fn new(width: i64, height: i64, format: Format) -> Self {
        Self {
            width,
            height,
            format,
            mips: 1,
        }
    }

    pub fn is_usable(&self) -> bool {
        self.width >= 1
            && self.height >= 1
            && self.width <= MAX_SIDE
            && self.height <= MAX_SIDE
            && self.mips >= 1
            && self.mips <= 15
            && self.width.max(self.height) >> (self.mips - 1) >= 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Frame,
    Texture(i64, i64),
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Span {
    start: u32,
    len: u32,
}

impl Span {
    pub fn new(start: usize, len: usize) -> Self {
        Self {
            start: start as u32,
            len: len as u32,
        }
    }

    pub fn range(self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Binding<'a> {
    Frame,
    Texture(i64),
    TextureMip(i64, i64),
    Image(i64),
    LinearSampler,
    Uniform(&'a [f32]),
    Storage(&'a [f32]),
    PaddedStorage(&'a [f32], u16),
    Target,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bound {
    Frame,
    Texture(i64),
    TextureMip(i64, i64),
    Image(i64),
    LinearSampler,
    Uniform(Span),
    Storage(Span, u32),
    Target,
}

tagged!(Blend, 0,
    Replace, SourceOver,
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Compute {
        x: i64,
        y: i64,
    },
    Draw {
        blend: Blend,
        first: i64,
        count: i64,
        area: Option<[f32; 4]>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub shader: Shader,
    pub entry: Entry,
    pub target: Target,
    pub action: Action,
    bindings: Span,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Content {
    Pixels(Span),
    Steps { textures: Span, steps: Span },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Image {
    pub id: u64,
    pub texture: Texture,
    pub content: Content,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub bounds: [f32; 4],
    pub textures: Vec<Texture>,
    pub images: Vec<Image>,
    pub steps: Vec<Step>,
    inner_textures: Vec<Texture>,
    inner_steps: Vec<Step>,
    floats: Vec<f32>,
    bound: Vec<Bound>,
    bytes: Vec<u8>,
}

fn span_of(len: usize, added: usize) -> Span {
    Span::new(len - added, added)
}

impl Program {
    pub fn clear(&mut self) {
        self.textures.clear();
        self.images.clear();
        self.steps.clear();
        self.inner_textures.clear();
        self.inner_steps.clear();
        self.floats.clear();
        self.bound.clear();
        self.bytes.clear();
    }

    pub fn step(
        &mut self,
        shader: Shader,
        entry: Entry,
        target: Target,
        action: Action,
        bindings: &[Binding],
    ) -> Step {
        let start = self.bound.len();
        for binding in bindings {
            let bound = match *binding {
                Binding::Frame => Bound::Frame,
                Binding::Texture(i) => Bound::Texture(i),
                Binding::TextureMip(i, mip) => Bound::TextureMip(i, mip),
                Binding::Image(i) => Bound::Image(i),
                Binding::LinearSampler => Bound::LinearSampler,
                Binding::Target => Bound::Target,
                Binding::Uniform(v) => Bound::Uniform(self.add_floats(v)),
                Binding::Storage(v) => Bound::Storage(self.add_floats(v), v.len() as u32),
                Binding::PaddedStorage(v, min) => {
                    let data = self.add_floats(v);
                    Bound::Storage(data, data.len.max(u32::from(min)))
                }
            };
            self.bound.push(bound);
        }
        Step {
            shader,
            entry,
            target,
            action,
            bindings: span_of(self.bound.len(), self.bound.len() - start),
        }
    }

    fn add_floats(&mut self, values: &[f32]) -> Span {
        self.floats.extend_from_slice(values);
        span_of(self.floats.len(), values.len())
    }

    pub fn add_pixels(&mut self, data: &[u8]) -> Span {
        self.bytes.extend_from_slice(data);
        span_of(self.bytes.len(), data.len())
    }

    pub fn pixels(&self, span: Span) -> &[u8] {
        &self.bytes[span.range()]
    }

    pub fn add_inner(&mut self, textures: &[Texture], steps: &[Step]) -> Content {
        self.inner_textures.extend_from_slice(textures);
        self.inner_steps.extend_from_slice(steps);
        Content::Steps {
            textures: span_of(self.inner_textures.len(), textures.len()),
            steps: span_of(self.inner_steps.len(), steps.len()),
        }
    }

    fn bindings_of(&self, s: &Step) -> &[Bound] {
        &self.bound[s.bindings.range()]
    }

    fn is_valid_step(&self, s: &Step, textures: &[Texture], images: usize, in_image: bool) -> bool {
        let texture = |i: i64| usize::try_from(i).ok().and_then(|i| textures.get(i));
        let level = |i: i64, mip: i64| texture(i).is_some_and(|t| mip >= 0 && mip < t.mips);
        match s.target {
            Target::Frame => {
                if in_image || !matches!(s.action, Action::Draw { area: Some(_), .. }) {
                    return false;
                }
            }
            Target::Texture(i, mip) => {
                if !level(i, mip) || texture(i).is_some_and(|t| t.format == Format::R8Unorm) {
                    return false;
                }
            }
            Target::Image => {
                if !in_image {
                    return false;
                }
            }
        }
        match s.action {
            Action::Compute { x, y } => {
                if !(1..=MAX_SIDE).contains(&x) || !(1..=MAX_SIDE).contains(&y) {
                    return false;
                }
            }
            Action::Draw {
                first, count, area, ..
            } => {
                if !(0..=MAX_DRAW).contains(&first) || !(1..=MAX_DRAW).contains(&count) {
                    return false;
                }
                if let Some(area) = area
                    && !area
                        .iter()
                        .all(|v| v.is_finite() && *v >= 0.0 && *v <= MAX_SIDE as f32)
                {
                    return false;
                }
            }
        }
        s.bindings.len as usize <= MAX_BINDINGS
            && self.bindings_of(s).iter().all(|b| match *b {
                Bound::Frame => !in_image,
                Bound::Texture(i) => usize::try_from(i).is_ok_and(|i| i < textures.len()),
                Bound::TextureMip(i, mip) => level(i, mip),
                Bound::Image(i) => usize::try_from(i).is_ok_and(|i| i < images),
                Bound::LinearSampler | Bound::Target => true,
                Bound::Uniform(Span { len, .. }) | Bound::Storage(_, len) => len != 0 && len as usize <= MAX_VALUES,
            })
    }

    fn step_bytes(&self, s: &Step) -> i64 {
        let mut n =
            24 + if matches!(s.action, Action::Compute { .. }) {
                8
            } else {
                32
            } + 4;
        for b in self.bindings_of(s) {
            n += match b {
                Bound::Frame | Bound::LinearSampler | Bound::Target => 4,
                Bound::Texture(_) | Bound::Image(_) => 8,
                Bound::TextureMip(..) => 12,
                Bound::Uniform(Span { len, .. }) | Bound::Storage(_, len) => 8 + i64::from(*len) * 4,
            };
        }
        n
    }

    pub fn is_valid(&self) -> bool {
        self.checked_length().is_some()
    }

    fn checked_length(&self) -> Option<usize> {
        if !self.valid_steps() {
            return None;
        }
        let n = self.byte_count();
        (0..=MAX_BYTES).contains(&n).then_some(n as usize)
    }

    fn valid_steps(&self) -> bool {
        if !self.bounds.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
            || self.textures.len() > MAX_TEXTURES
            || self.images.len() > MAX_IMAGES
            || self.steps.len() > MAX_STEPS
            || !self.textures.iter().all(Texture::is_usable)
        {
            return false;
        }
        for (i, image) in self.images.iter().enumerate() {
            let t = &image.texture;
            if !t.is_usable() || t.mips != 1 {
                return false;
            }
            match image.content {
                Content::Pixels(p) => {
                    if i64::from(p.len) != t.width * t.height * t.format.bytes_per_texel() {
                        return false;
                    }
                }
                Content::Steps { textures, steps } => {
                    let (textures, steps) = (
                        &self.inner_textures[textures.range()],
                        &self.inner_steps[steps.range()],
                    );
                    if textures.len() > MAX_TEXTURES
                        || steps.len() > MAX_STEPS
                        || !textures.iter().all(Texture::is_usable)
                        || !steps
                            .iter()
                            .all(|s| self.is_valid_step(s, textures, i, true))
                    {
                        return false;
                    }
                }
            }
        }
        self.steps
            .iter()
            .all(|s| self.is_valid_step(s, &self.textures, self.images.len(), false))
    }

    pub fn byte_count(&self) -> i64 {
        let mut n = 32 + self.textures.len() as i64 * 16;
        for image in &self.images {
            n += 28;
            n += match image.content {
                Content::Pixels(p) => 4 + (i64::from(p.len) + 3) / 4 * 4,
                Content::Steps { textures, steps } => {
                    8 + i64::from(textures.len) * 16
                        + self.inner_steps[steps.range()]
                            .iter()
                            .map(|s| self.step_bytes(s))
                            .sum::<i64>()
                }
            };
        }
        n + self.steps.iter().map(|s| self.step_bytes(s)).sum::<i64>()
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) -> bool {
        let Some(length) = self.checked_length() else {
            return false;
        };
        out.reserve(length);
        let mut w = Writer::new(out);
        w.word(MAGIC);
        for v in self.bounds {
            w.float(v);
        }
        w.int(self.textures.len() as i64);
        w.int(self.images.len() as i64);
        w.int(self.steps.len() as i64);
        for t in &self.textures {
            w.texture(t);
        }
        for image in &self.images {
            w.word(image.id as u32);
            w.word((image.id >> 32) as u32);
            w.texture(&image.texture);
            match image.content {
                Content::Pixels(p) => {
                    w.int(0);
                    w.int(i64::from(p.len));
                    w.bytes(self.pixels(p));
                    w.align();
                }
                Content::Steps { textures, steps } => {
                    w.int(1);
                    w.int(i64::from(textures.len));
                    for t in &self.inner_textures[textures.range()] {
                        w.texture(t);
                    }
                    w.int(i64::from(steps.len));
                    for s in &self.inner_steps[steps.range()] {
                        w.step(self, s, None);
                    }
                }
            }
        }
        for s in &self.steps {
            w.step(self, s, None);
        }
        true
    }

    pub fn encoded(&self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        self.encode_into(&mut out).then_some(out)
    }

    pub fn write_image_key(
        &self,
        w: &mut Writer,
        texture: &Texture,
        own: &[Texture],
        inner: &[Step],
    ) {
        w.texture(texture);
        w.int(1);
        for t in own {
            w.texture(t);
        }
        let name = |i: i64| self.images[i as usize].id;
        for s in inner {
            w.step(self, s, Some(&name));
        }
    }
}

pub struct Writer<'a> {
    out: &'a mut Vec<u8>,
    base: usize,
}

impl<'a> Writer<'a> {
    pub fn new(out: &'a mut Vec<u8>) -> Self {
        let base = out.len();
        Self { out, base }
    }

    pub fn word(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }

    pub fn int(&mut self, v: i64) {
        self.word(v as u32);
    }

    pub fn float(&mut self, v: f32) {
        self.word(v.to_bits());
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.out.extend_from_slice(v);
    }

    pub fn align(&mut self) {
        let padding = (4 - (self.out.len() - self.base) % 4) % 4;
        self.out.resize(self.out.len() + padding, 0);
    }

    fn floats(&mut self, values: &[f32], len: u32) {
        self.int(i64::from(len));
        let at = self.out.len();
        self.out.resize(at + len as usize * 4, 0);
        for (bytes, v) in self.out[at..].as_chunks_mut::<4>().0.iter_mut().zip(values) {
            *bytes = v.to_le_bytes();
        }
    }

    pub fn texture(&mut self, t: &Texture) {
        self.int(t.width);
        self.int(t.height);
        self.word(t.format as u32);
        self.int(t.mips);
    }

    pub fn step(&mut self, program: &Program, s: &Step, image_name: Option<&dyn Fn(i64) -> u64>) {
        self.int(i64::from(!matches!(s.action, Action::Compute { .. })));
        self.word(s.shader as u32);
        self.word(s.entry as u32);
        let (kind, a, b) = match s.target {
            Target::Frame => (0, 0, 0),
            Target::Texture(i, mip) => (1, i, mip),
            Target::Image => (2, 0, 0),
        };
        self.int(kind);
        self.int(a);
        self.int(b);
        match s.action {
            Action::Compute { x, y } => {
                self.int(x);
                self.int(y);
            }
            Action::Draw {
                blend,
                first,
                count,
                area,
            } => {
                self.word(blend as u32);
                self.int(first);
                self.int(count);
                self.int(i64::from(area.is_some()));
                for v in area.unwrap_or([0.0; 4]) {
                    self.float(v);
                }
            }
        }
        self.int(i64::from(s.bindings.len));
        for b in program.bindings_of(s) {
            match *b {
                Bound::Frame => self.int(0),
                Bound::Texture(i) => {
                    self.int(1);
                    self.int(i);
                }
                Bound::TextureMip(i, mip) => {
                    self.int(2);
                    self.int(i);
                    self.int(mip);
                }
                Bound::Image(i) => {
                    self.int(3);
                    match image_name {
                        Some(name) => {
                            let id = name(i);
                            self.word(id as u32);
                            self.word((id >> 32) as u32);
                        }
                        None => self.int(i),
                    }
                }
                Bound::LinearSampler => self.int(4),
                Bound::Uniform(v) => {
                    self.int(5);
                    self.floats(&program.floats[v.range()], v.len);
                }
                Bound::Storage(v, len) => {
                    self.int(6);
                    self.floats(&program.floats[v.range()], len);
                }
                Bound::Target => self.int(7),
            }
        }
    }
}
