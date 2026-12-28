use crate::scene::Element;
use crate::sdf::{self, NORMAL_SIGMA_PIXELS, SEGMENT_LIMIT, Step};
use crate::{Rect, Size, pack, swift_min};

pub fn distances(side: f64, dark: bool) -> (f64, f64) {
    (sdf::margin(side, dark), -side / 2.0)
}

pub fn exact_segments(steps: &[Step], width: i64, height: i64) -> Option<Vec<f32>> {
    let outline = sdf::segments(steps, 0.02, SEGMENT_LIMIT)?;
    sdf::affordable(width, height, (outline.len() / 4) as i64).then_some(outline)
}

pub fn rounded_parameters(element: &Element, rect: Rect, pixel: f32) -> [f32; 12] {
    let (arg, _, arg2) = pack::sdf_args(element);
    let x = rect.x - element.frame.x - element.frame.width / 2.0;
    let y = rect.y + rect.height - element.frame.y - element.frame.height / 2.0;
    let mut out = [0.0; 12];
    out[..4].copy_from_slice(&[x as f32, y as f32, pixel, 0.0]);
    out[4..8].copy_from_slice(&arg);
    out[8..].copy_from_slice(&arg2);
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldImage {
    Distance,
    Seeds,
    SpareSeeds,
    Across,
    Blurred,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldPass {
    Exact(Vec<f32>),
    Edges {
        into: FieldImage,
    },
    Jump {
        jump: i64,
        from: FieldImage,
        into: FieldImage,
    },
    Nearest {
        from: FieldImage,
    },
    Blur {
        parameters: [f32; 3],
        from: FieldImage,
        into: FieldImage,
    },
    Gradients,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldPasses {
    pub floods: bool,
    pub images: &'static [FieldImage],
    pub passes: Vec<FieldPass>,
}

impl FieldPasses {
    pub fn new(steps: &[Step], width: i64, height: i64) -> Self {
        let (floods, images, mut passes) = match exact_segments(steps, width, height) {
            Some(outline) => (
                false,
                &[
                    FieldImage::Distance,
                    FieldImage::Across,
                    FieldImage::Blurred,
                ][..],
                vec![FieldPass::Exact(outline)],
            ),
            None => {
                let (mut from, mut into) = (FieldImage::Seeds, FieldImage::SpareSeeds);
                let mut passes = vec![FieldPass::Edges { into: from }];
                for jump in sdf::jumps(width, height) {
                    passes.push(FieldPass::Jump { jump, from, into });
                    std::mem::swap(&mut from, &mut into);
                }
                passes.push(FieldPass::Nearest { from });
                let images = &[
                    FieldImage::Distance,
                    FieldImage::Seeds,
                    FieldImage::SpareSeeds,
                    FieldImage::Across,
                    FieldImage::Blurred,
                ][..];
                (true, images, passes)
            }
        };
        let sigma = NORMAL_SIGMA_PIXELS as f32;
        passes.extend([
            FieldPass::Blur {
                parameters: [1.0, 0.0, sigma],
                from: FieldImage::Distance,
                into: FieldImage::Across,
            },
            FieldPass::Blur {
                parameters: [0.0, 1.0, sigma],
                from: FieldImage::Across,
                into: FieldImage::Blurred,
            },
            FieldPass::Gradients,
        ]);
        Self {
            floods,
            images,
            passes,
        }
    }

    pub fn index(&self, image: FieldImage) -> usize {
        self.images.iter().position(|i| *i == image).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSoften {
    pub sigma: f32,
    pub stride: f32,
}

impl FieldSoften {
    pub const REACH: usize = 16;
    pub const NORMAL_STEP: f32 = 2.0;

    pub fn new(blur: f64, scale: f64) -> Option<Self> {
        let sigma = (blur * scale) as f32;
        (sigma >= 0.5).then(|| Self {
            sigma,
            stride: (sigma * 3.0 / Self::REACH as f32).max(1.0),
        })
    }

    pub fn parameters(&self, horizontal: bool) -> [f32; 5] {
        let (x, y) = if horizontal { (1.0, 0.0) } else { (0.0, 1.0) };
        [x, y, self.sigma, self.stride, Self::REACH as f32]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldPart {
    pub width: usize,
    pub height: usize,
    pub from: usize,
    pub into: usize,
    pub parameters: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldUnion {
    pub width: usize,
    pub height: usize,
    pub clamp: f64,
    pub depth: f64,
    pub parts: Vec<FieldPart>,
}

impl FieldUnion {
    pub fn new(
        members: &[(Rect, Size)],
        rect: Rect,
        smoothness: f64,
        clamp: f64,
        scale: f64,
    ) -> Option<Self> {
        let pixels = |r: Rect| {
            sdf::usable(&[r.x, r.y + r.height])
                .then(|| sdf::pixel_size(r.width, r.height, scale))
                .flatten()
        };
        let (width, height) = pixels(rect).filter(|_| !members.is_empty())?;
        let mut parts = Vec::with_capacity(members.len());
        let mut side = f64::INFINITY;
        for (r, shape) in members {
            let (own_width, own_height) = pixels(*r)?;
            side = swift_min(side, swift_min(shape.width, shape.height));
            let x = (r.x - rect.x) * scale;
            let y = (rect.y + rect.height - r.y - r.height) * scale;
            let from = parts.len() % 2;
            parts.push(FieldPart {
                width: own_width,
                height: own_height,
                from,
                into: 1 - from,
                parameters: [
                    x.round() as f32,
                    y.round() as f32,
                    smoothness as f32,
                    clamp as f32,
                ],
            });
        }
        Some(Self {
            width,
            height,
            clamp,
            depth: side / 2.0,
            parts,
        })
    }

    pub fn distances(&self) -> (f64, f64) {
        (self.clamp, -self.depth)
    }

    pub fn result(&self) -> usize {
        self.parts.len() % 2
    }
}
