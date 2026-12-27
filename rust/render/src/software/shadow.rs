//! `Command::Shadow`: the shadow of a box. As in the window, it is the box
//! (moved by the offset, grown by the spread, with its corners) filled with
//! the colour and blurred by a Gaussian whose sigma is the blur in points.

use super::{PaintError, Painter, corners};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    list::{Error, Shadow},
    picture_layer::{CornerClip, PictureLayer},
};
use loom_pixels::{Area, Blur, Place, Round, blur, bytes, floats, polygon_coverage, round_coverage};

impl Painter<'_> {
    pub(super) fn box_shadow(&self, image: &mut PictureLayer, shadow: Shadow, clip: Edges) -> Result<(), PaintError> {
        if shadow.inset {
            return Err(PaintError::Unsupported("inset shadow"));
        }
        if shadow.shape.smooth && shadow.shape.radii != [0.; 4] {
            return Err(PaintError::Unsupported("continuous corners"));
        }
        let [r, g, b, a] = shadow.color.to_be_bytes().map(|v| f32::from(v) / 255.);
        if !(a > 0.) || !clip.positive() {
            return Ok(());
        }
        let (spread, [dx, dy]) = (f64::from(shadow.spread), shadow.offset.map(f64::from));
        let frame = Frame {
            x: shadow.shape.frame.x + dx - spread,
            y: shadow.shape.frame.y + dy - spread,
            width: shadow.shape.frame.width + 2. * spread,
            height: shadow.shape.frame.height + 2. * spread,
        };
        if !(frame.width > 0. && frame.height > 0.) {
            return Ok(());
        }
        let radii = shadow
            .shape
            .radii
            .map(|v| if v > 0. { (f64::from(v) + spread).max(0.) } else { 0. });
        let color = [b * a, g * a, r * a, a];
        let mut layer = image.empty();
        if radii == [radii[0]; 4] {
            let outer = CornerClip {
                frame,
                radius: radii[0],
                corners: [radii[0] > 0.; 4],
                smooth: false,
            };
            let device = Affine {
                a: self.scale,
                d: self.scale,
                ..Affine::IDENTITY
            };
            layer.fill_round(outer, None, device, color)?;
        } else {
            let scaled = Frame {
                x: frame.x * self.scale,
                y: frame.y * self.scale,
                width: frame.width * self.scale,
                height: frame.height * self.scale,
            };
            let middle = [scaled.x + scaled.width / 2., scaled.y + scaled.height / 2.];
            let limit = scaled.width.min(scaled.height) / 2.;
            let whole = layer.area().clone();
            let lo_x = (scaled.x.floor() as i64 - 1).clamp(whole.columns.start, whole.columns.end);
            let hi_x = ((scaled.x + scaled.width).ceil() as i64 + 1).clamp(lo_x, whole.columns.end);
            let lo_y = (scaled.y.floor() as i64 - 1).clamp(whole.rows.start, whole.rows.end);
            let hi_y = ((scaled.y + scaled.height).ceil() as i64 + 1).clamp(lo_y, whole.rows.end);
            let mx = ((middle[0] - 0.5).ceil() as i64).clamp(lo_x, hi_x);
            let my = ((middle[1] - 0.5).ceil() as i64).clamp(lo_y, hi_y);
            let inverse = Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };
            let [tl, tr, br, bl] = radii.map(|v| (v * self.scale).min(limit));
            for (left, right, top, bottom, radius) in [
                (lo_x, mx, lo_y, my, tl),
                (mx, hi_x, lo_y, my, tr),
                (lo_x, mx, my, hi_y, bl),
                (mx, hi_x, my, hi_y, br),
            ] {
                if left >= right || top >= bottom {
                    continue;
                }
                let area = Area { columns: left..right, rows: top..bottom };
                let outer = Round {
                    middle,
                    size: [scaled.width, scaled.height],
                    radius,
                    corners: [radius > 0.; 4],
                    unit: 1.,
                    continuous: false,
                };
                layer.ink().canvas_mut().fill(color, &round_coverage(&area, &inverse, &outer, None));
            }
        }
        if shadow.blur > 0. {
            let area = layer.area().clone();
            let (width, height) = (
                (area.columns.end - area.columns.start) as usize,
                (area.rows.end - area.rows.start) as usize,
            );
            let mut pixels = floats(layer.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
            let look = Blur {
                radius: shadow.blur,
                radius_y: shadow.blur,
                within: None,
                extends_edges: false,
                linear_light: false,
                size: [width as f64 / self.scale, height as f64 / self.scale],
                scale: self.scale,
            };
            if !blur(&mut pixels, width, height, &look) {
                return Err(Error::Geometry.into());
            }
            let soft = bytes(&pixels);
            let source = loom_pixels::Image::new(&soft, width, height, width * 4).ok_or(Error::Geometry)?;
            let whole = Frame {
                x: area.columns.start as f64,
                y: area.rows.start as f64,
                width: width as f64,
                height: height as f64,
            };
            let mut blurred = image.empty();
            blurred.draw_pixels(source, whole, Affine::IDENTITY, true, None, None)?;
            layer = blurred;
        }
        let area = layer.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[corners(clip.intersect(whole))], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(())
    }
}
