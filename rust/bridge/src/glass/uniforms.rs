use super::{Scene, Words};
use loom_glass::{Capture, Rgba, Rows, layout};

pub(crate) const MAX_WORDS: usize =
    1 + 9 * layout::MAX_ELEMENTS + 2 + super::Number::ALL.len() + 18 + 18;

const PANEL: u32 = 0;
const TINT: u32 = 1;
const FOREGROUND: u32 = 2;
const RIM: u32 = 3;
const VIBRANT: u32 = 4;
const SDF: u32 = 5;
const FLAGS: u32 = 6;

#[repr(C)]
#[derive(Default)]
pub(crate) struct Fill {
    lighten: f64,
    darken: f64,
    normal: f64,
}

pub(crate) fn blur_fill(lighten: f64, darken: f64, normal: f64) -> Fill {
    let (lighten, darken, normal) = loom_glass::normalized_fill(lighten, darken, normal);
    Fill {
        lighten,
        darken,
        normal,
    }
}

pub(crate) fn composite(input: &[f64], output: &mut [f64]) -> bool {
    let [white, black, saturation, rest @ ..] = input else {
        return false;
    };
    let fill = match rest {
        [] => None,
        [r, g, b, a] => Some(Rgba::new(*r, *g, *b, *a)),
        _ => return false,
    };
    if output.len() != 24 {
        return false;
    }
    let rows = Rows::composite(*white, *black, *saturation, fill);
    for (out, row) in output.chunks_exact_mut(8).zip(rows.0) {
        out.copy_from_slice(&row);
    }
    true
}

impl Words<'_> {
    fn panel(&mut self, out: &mut [f32]) -> Option<()> {
        let out = out.try_into().ok()?;
        let elements = self.list(layout::MAX_ELEMENTS, Self::element)?;
        if elements.is_empty() {
            return None;
        }
        let mut scene = Scene::new("", 0.0, elements, self.inputs()?);
        scene.canvas = self.size()?;
        scene.origin_px = self.point()?;
        scene.scale = self.number()?;
        scene.smoothness = self.number()?;
        scene.render_options.headroom = self.number()?;
        scene.render_options.target_gamma = self.number()?;
        scene.shape_transform = self.optional(Self::transform)?;
        let capture = Capture {
            origin_points: self.point()?,
            width: self.integer()?,
            height: self.integer()?,
            texels_per_point: self.number()?,
        };
        if !self.words.is_empty() {
            return None;
        }
        loom_glass::pack_into(&scene, &capture, out);
        Some(())
    }

    fn foreground_values(&mut self) -> Option<[f32; 22]> {
        let foreground = self.foreground()?;
        let scale = self.number()?;
        let [width, height] = self.pair()?;
        Some(if self.flag()? {
            loom_glass::pack_foreground_content(&foreground, scale, width, height, self.rect()?)
        } else {
            let aspect = self.optional(Self::number)?;
            loom_glass::pack_foreground_aspect(&foreground, scale, width, height, aspect)
        })
    }

    fn write(&self, out: &mut [f32], values: &[f32]) -> Option<()> {
        if out.len() != values.len() || !self.words.is_empty() {
            return None;
        }
        out.copy_from_slice(values);
        Some(())
    }

    fn uniforms(&mut self, kind: u32, out: &mut [f32]) -> Option<()> {
        match kind {
            PANEL => self.panel(out),
            TINT => {
                let v = loom_glass::pack_tint(&self.tint()?, self.number()?, self.flag()?);
                self.write(out, &v)
            }
            FOREGROUND => {
                let v = self.foreground_values()?;
                self.write(out, &v)
            }
            RIM => {
                let v = loom_glass::pack_rim(&self.rim()?, self.number()?, self.number()?);
                self.write(out, &v)
            }
            VIBRANT => {
                let vibrant = self.vibrant()?;
                let canvas = self.canvas()?;
                let v = vibrant.parameters(canvas.size, canvas.scale, canvas.gamma);
                self.write(out, &v)
            }
            SDF => {
                let (arg, tr, arg2) = loom_glass::sdf_args(&self.element()?);
                self.write(out, [arg, tr, arg2].as_flattened())
            }
            FLAGS => {
                let v = loom_glass::flags(&self.inputs()?);
                self.write(out, &[v.c as u8 as f32, v.r as u8 as f32, v.e as u8 as f32])
            }
            _ => None,
        }
    }
}

pub(crate) fn pack(kind: u32, words: &[u64], out: &mut [f32]) -> bool {
    Words { words, pixels: &[] }.uniforms(kind, out).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_glass::{Element, Inputs, Number, Point, Rect, ShapeTransform, Size};

    fn panel_words(count: usize) -> (Vec<u64>, Scene, Capture) {
        let mut element = Element::new(Rect::new(1.0, 3.0, 80.0, 32.0), 14.0);
        element.stretch = Size::new(1.5, 0.75);
        let mut inputs = Inputs::default();
        for &number in Number::ALL {
            inputs.numbers.set(number, 1.25);
        }
        let color = Rgba::new(0.25, 0.5, 0.75, 0.875);
        inputs.colors.shadow = Some(color);
        inputs.colors.bleed = Some(color);
        inputs.colors.face = Some(color);
        inputs.shadow_offset = Some(Point::new(11.0, 12.0));
        let mut scene = Scene::new("", 0.0, vec![element; count], inputs);
        scene.canvas = Size::new(192.0, 128.0);
        scene.origin_px = Point::new(5.0, 7.0);
        scene.scale = 1.5;
        scene.smoothness = 3.0;
        scene.render_options.headroom = 1.2;
        scene.render_options.target_gamma = 2.2;
        scene.shape_transform = Some(ShapeTransform {
            origin: Point::new(7.0, 9.0),
            scale: Size::new(1.0, 1.125),
        });
        let capture = Capture {
            origin_points: Point::new(5.0, 9.0),
            width: 256,
            height: 128,
            texels_per_point: 1.5,
        };
        let mut words = vec![count as u64];
        for _ in 0..count {
            words.extend([1., 3., 80., 32., 14.].map(f64::to_bits));
            words.push(1);
            words.extend([0.5, 1.5, 0.75].map(f64::to_bits));
        }
        words.extend([u64::MAX, (1 << (Number::ALL.len() - 64)) - 1]);
        words.extend(std::iter::repeat_n(1.25f64.to_bits(), Number::ALL.len()));
        for _ in 0..3 {
            words.push(1);
            words.extend([0.25, 0.5, 0.75, 0.875].map(f64::to_bits));
        }
        words.push(1);
        words.extend([11., 12., 192., 128., 5., 7., 1.5, 3., 1.2, 2.2].map(f64::to_bits));
        words.push(1);
        words.extend([7., 9., 1., 1.125, 5., 9.].map(f64::to_bits));
        words.extend([256, 128, 1.5f64.to_bits()]);
        (words, scene, capture)
    }

    #[test]
    fn full_panel_preserves_each_float() {
        for count in [1, layout::MAX_ELEMENTS] {
            let (words, scene, capture) = panel_words(count);
            let mut out = [0.0; layout::COUNT];
            assert!(pack(PANEL, &words, &mut out));
            let expected = loom_glass::pack(&scene, &capture);
            assert_eq!(out.map(f32::to_bits), expected.map(f32::to_bits));
            if count == layout::MAX_ELEMENTS {
                assert_eq!(words.len(), MAX_WORDS);
            }
        }
    }

    #[test]
    fn panel_rejects_bad_counts_truncation_and_trailing_words() {
        let mut out = [1.0; layout::COUNT];
        let (mut words, _, _) = panel_words(1);
        for n in 0..words.len() {
            assert!(!pack(PANEL, &words[..n], &mut out));
        }
        assert!(!pack(PANEL, &words, &mut out[1..]));
        assert!(!pack(u32::MAX, &words, &mut out));
        words.push(0);
        assert!(!pack(PANEL, &words, &mut out));
        for n in [0, layout::MAX_ELEMENTS + 1] {
            assert!(!pack(PANEL, &panel_words(n).0, &mut out));
        }
        assert_eq!(out, [1.0; layout::COUNT]);
    }

    #[test]
    fn composite_needs_three_full_rows_and_an_optional_rgba() {
        let mut rows = [0.0; 24];
        let input = [1.0, 0.0, 0.8, 0.1, 0.2, 0.3, 0.4];
        assert!(!composite(&input, &mut rows[1..]));
        for n in 0..=input.len() {
            assert_eq!(composite(&input[..n], &mut rows), n == 3 || n == 7);
        }
        let expected = Rows::composite(1.0, 0.0, 0.8, Some(Rgba::new(0.1, 0.2, 0.3, 0.4)));
        assert_eq!(rows[..], expected.0[..3].as_flattened()[..]);
    }
}
