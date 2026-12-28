use super::{
    passes,
    shader::Arguments,
    shader_fill,
    shader_texture::{Inputs, Texture},
    silhouette,
};
pub use loom_render::shade::Content;
use loom_render::shade::{Builtin, BuiltinShade};

const FIRST_PROGRAM: u32 = 1 << 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Grayscale,
    Tint,
    Shimmer,
    Noise,
    Wave,
    Ripple,
    Pixellate,
    Mosaic,
    Glow,
    Silhouette,
    Identity,
    Scatter,
    Program(u32),
}

impl Kind {
    const EVERY: [Self; 12] = {
        use Kind::*;
        [Grayscale, Tint, Shimmer, Noise, Wave, Ripple, Pixellate, Mosaic, Glow, Silhouette, Identity, Scatter]
    };

    pub fn new(index: u32) -> Option<Self> {
        match index.checked_sub(FIRST_PROGRAM) {
            Some(program) => Some(Self::Program(program)),
            None => Self::EVERY.get(index as usize).copied(),
        }
    }

    fn index(self) -> u32 {
        match self {
            Self::Program(program) => FIRST_PROGRAM + program,
            kind => Self::EVERY.iter().position(|other| *other == kind).unwrap_or_default() as u32,
        }
    }

    fn builtin(self) -> Option<Builtin> {
        Some(match self {
            Self::Grayscale => Builtin::Grayscale,
            Self::Tint => Builtin::Tint,
            Self::Shimmer => Builtin::Shimmer,
            Self::Noise => Builtin::Noise,
            Self::Wave => Builtin::Wave,
            Self::Ripple => Builtin::Ripple,
            Self::Pixellate => Builtin::Pixellate,
            Self::Mosaic => Builtin::Mosaic,
            Self::Glow => Builtin::Glow,
            Self::Identity => Builtin::Identity,
            Self::Scatter => Builtin::Scatter,
            Self::Silhouette | Self::Program(_) => return None,
        })
    }
}

pub struct Shade<'a> {
    pub kind: Kind,
    pub time: f32,
    pub size: [f32; 2],
    pub arguments: Arguments,
    pub starts: &'a [f32],
    pub columns: usize,
    pub passes: &'a [f32],
    pub inputs: Inputs,
}

impl Shade<'_> {
    fn tick(&self) -> f32 {
        (self.time * 24.).floor()
    }

    pub fn sign(&self, key: &mut Vec<u32>) {
        let time = if self.kind == Kind::Noise { self.tick() } else { self.time };
        key.extend([self.kind.index(), time.to_bits(), self.columns as u32, self.starts.len() as u32, self.passes.len() as u32]);
        key.extend(self.size.iter().chain(self.arguments.as_flattened()).chain(self.starts).chain(self.passes).map(|v| v.to_bits()));
        key.extend(self.inputs.iter().flat_map(|input| input.as_ref().map_or([0; 3], Texture::sign)));
    }

    pub fn moves(&self) -> bool {
        self.time != 0.
    }

    pub fn moves_in_steps(&self) -> bool {
        self.moves() && self.kind == Kind::Noise
    }

    pub fn finest(&self) -> f32 {
        let blurred = passes::finest(&passes::read(self.passes), self.kind != Kind::Identity);
        match self.kind {
            Kind::Silhouette => silhouette::finest(&self.arguments),
            Kind::Program(program) => blurred.min(shader_fill::finest(program, self.size, self.moves())),
            _ => blurred,
        }
    }

    pub fn draw(&self, content: &Content<'_>) -> Option<Vec<u8>> {
        if let Some(kind) = self.kind.builtin() {
            return BuiltinShade {
                kind,
                time: self.time,
                size: self.size,
                arguments: self.arguments,
                starts: self.starts,
                columns: self.columns,
                passes: self.passes,
            }
            .draw(content);
        }
        let usable = content.columns > 0 && content.pixels.len() == content.columns * content.rows;
        if !usable || !content.density.iter().chain(&self.size).all(|v| v.is_finite() && *v > 0.) || !content.origin.iter().all(|v| v.is_finite()) {
            return None;
        }
        let shaded = match self.kind {
            Kind::Silhouette => silhouette::draw(content, &self.arguments),
            Kind::Program(program) => shader_fill::effect(program, self, content)?,
            _ => unreachable!(),
        };
        let passes = passes::read(self.passes);
        if passes.is_empty() {
            return Some(shaded);
        }
        Some(passes::draw(shaded.as_chunks().0, content.columns, content.origin, content.density, self.size, &passes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::array::from_fn;

    const RED: [u8; 4] = [200, 0, 0, 255];

    fn arguments(given: &[[f32; 4]]) -> Arguments {
        from_fn(|i| given.get(i).copied().unwrap_or_default())
    }

    fn draw(kind: Kind, time: f32, given: &[[f32; 4]], starts: &[f32], side: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<[u8; 4]> {
        let pixels: Vec<_> = (0..side * side).map(|i| pixel(i % side, i / side)).collect();
        let content = Content { pixels: &pixels, columns: side, rows: side, origin: [0.; 2], density: [1.; 2] };
        let shade = Shade { kind, time, size: [side as f32; 2], arguments: arguments(given), starts, columns: starts.len(), passes: &[], inputs: Inputs::default() };
        shade.draw(&content).unwrap().as_chunks::<4>().0.to_vec()
    }
    #[test]
    fn hostile_arguments_are_drawn() {
        for value in [-1e6, -1., 1e-38, 1e6] {
            for index in 0..12 {
                let shown = draw(Kind::new(index).unwrap(), value, &[[value; 4]; 8], &[value], 8, |_, _| RED);
                assert!(shown.iter().all(|[r, g, b, a]| r.max(g).max(b) <= a), "{index} {value}");
            }
        }
        assert!(Kind::new(12).is_none());
    }

    #[test]
    fn unusable_content_is_refused() {
        let pixels = [RED; 4];
        let shade = Shade { kind: Kind::Tint, time: 0., size: [2.; 2], arguments: arguments(&[]), starts: &[], columns: 0, passes: &[], inputs: Inputs::default() };
        let content = |columns, density: f32, origin: f32| Content { pixels: &pixels, columns, rows: 2, origin: [origin; 2], density: [density; 2] };
        assert!(shade.draw(&content(2, 1., 0.)).is_some());
        for (columns, density, origin) in [(0, 1., 0.), (3, 1., 0.), (2, 0., 0.), (2, f32::NAN, 0.), (2, 1., f32::INFINITY)] {
            assert!(shade.draw(&content(columns, density, origin)).is_none());
        }
    }
}
