use super::Words;
use crate::{LoomBridgeAnswer, bytes};
use loom_glass::program::{
    Action, Binding, Blend, Content, Entry, Format, Image, MAX_BYTES, MAX_IMAGES, MAX_STEPS,
    MAX_TEXTURES, Program, Shader, Step, Target, Texture,
};

struct Vector {
    binding: Binding<'static>,
    values: Vec<f32>,
}

impl Vector {
    fn binding(&self) -> Binding<'_> {
        match self.binding {
            Binding::Uniform(_) => Binding::Uniform(&self.values),
            Binding::Storage(_) => Binding::Storage(&self.values),
            other => other,
        }
    }
}

impl Words<'_> {
    fn scalar(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.next()?.try_into().ok()?))
    }
    fn four(&mut self) -> Option<[f32; 4]> {
        if self.next()? != 4 {
            return None;
        }
        Some([
            self.scalar()?,
            self.scalar()?,
            self.scalar()?,
            self.scalar()?,
        ])
    }
    fn texture(&mut self) -> Option<Texture> {
        Some(Texture {
            width: self.integer()?,
            height: self.integer()?,
            format: Format::read(self.next()?)?,
            mips: self.integer()?,
        })
    }
    fn binding(&mut self) -> Option<Vector> {
        let mut values = Vec::new();
        let binding = match self.next()? {
            0 => Binding::Frame,
            1 => Binding::Texture(self.integer()?),
            2 => Binding::TextureMip(self.integer()?, self.integer()?),
            3 => Binding::Image(self.integer()?),
            4 => Binding::LinearSampler,
            kind @ (5 | 6) => {
                values = self.list(loom_glass::program::MAX_VALUES, Self::scalar)?;
                if kind == 5 {
                    Binding::Uniform(&[])
                } else {
                    Binding::Storage(&[])
                }
            }
            7 => Binding::Target,
            _ => return None,
        };
        Some(Vector { binding, values })
    }
    fn passes(&mut self, program: &mut Program) -> Option<Vec<Step>> {
        (0..self.count(MAX_STEPS)?)
            .map(|_| {
                let shader = Shader::read(self.next()?)?;
                let entry = Entry::read(self.next()?)?;
                let target = match self.next()? {
                    0 => Target::Frame,
                    1 => Target::Texture(self.integer()?, self.integer()?),
                    2 => Target::Image,
                    _ => return None,
                };
                let action = if self.flag()? {
                    Action::Draw {
                        blend: Blend::read(self.next()?)?,
                        first: self.integer()?,
                        count: self.integer()?,
                        area: self.optional(Self::four)?,
                    }
                } else {
                    Action::Compute {
                        x: self.integer()?,
                        y: self.integer()?,
                    }
                };
                let raw = self.list(loom_glass::program::MAX_BINDINGS, Self::binding)?;
                let bindings: Vec<_> = raw.iter().map(Vector::binding).collect();
                Some(program.step(shader, entry, target, action, &bindings))
            })
            .collect()
    }
    fn model(&mut self) -> Option<Program> {
        let mut program = Program::default();
        program.bounds = self.four()?;
        program.textures = self.list(MAX_TEXTURES, Self::texture)?;
        for _ in 0..self.count(MAX_IMAGES)? {
            let id = self.next()?;
            let texture = self.texture()?;
            let content = if self.flag()? {
                let own = self.list(MAX_TEXTURES, Self::texture)?;
                let steps = self.passes(&mut program)?;
                program.add_inner(&own, &steps)
            } else {
                let count = usize::try_from(self.next()?).ok()?;
                let (data, rest) = self.pixels.split_at_checked(count)?;
                self.pixels = rest;
                Content::Pixels(program.add_pixels(data))
            };
            program.images.push(Image {
                id,
                texture,
                content,
            });
        }
        program.steps = self.passes(&mut program)?;
        (self.words.is_empty() && self.pixels.is_empty()).then_some(program)
    }
}

pub fn read(words: Option<&[u64]>, pixels: Option<&[u8]>) -> LoomBridgeAnswer {
    bytes(|| {
        let mut source = Words {
            words: words?,
            pixels: pixels?,
        };
        if source.words.len() > MAX_BYTES as usize / 4 || source.pixels.len() > MAX_BYTES as usize {
            return None;
        }
        match source.next()? {
            0 => source.model()?.encoded(),
            4 => Some(vec![u8::from(source.model()?.is_valid())]),
            1 => Some(source.model()?.byte_count().to_le_bytes().to_vec()),
            2 => Some(Entry::read(source.next()?)?.name().as_bytes().to_vec()),
            3 => Some(vec![Format::read(source.next()?)?.bytes_per_texel() as u8]),
            _ => None,
        }
    })
}
