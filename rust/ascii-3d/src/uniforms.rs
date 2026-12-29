use crate::{DEFAULT_NODE, Frame, Glyphs, Rgb};

fn color(value: u32, w: f32) -> [f32; 4] {
    let Rgb(r, g, b) = Rgb::packed(value);
    [r, g, b, w]
}

pub fn oklab([r, g, b]: [f32; 3], linear: bool) -> [f32; 3] {
    let rgb = Rgb(r, g, b);
    let Rgb(l, a, b) = (if linear { rgb } else { rgb.linear() }).lab();
    [l, a, b]
}

fn lab(value: u32) -> [f32; 3] {
    let Rgb(r, g, b) = Rgb::packed(value);
    oklab([r, g, b], false)
}

impl Frame<'_> {
    pub fn uniforms(&self, glyphs: Glyphs, [width, height]: [usize; 2]) -> [[f32; 4]; 55] {
        let mut u = [[0.; 4]; 55];
        let c = &self.config;
        let [cw, ch] = self.cell.map(|v| v as f32);
        let (cols, rows) = (self.cols as f32, self.rows as f32);
        let [near, far] = c.fog.unwrap_or_default();
        let [start, end] = c.aerial_range.or(c.fog).unwrap_or([12., 60.]);
        let [l, a, b] = c.outline_color.map(lab).unwrap_or_default();
        let time = if c.animate { self.time } else { 0. };
        let level = if self.fine_rects.is_empty() { 1 } else { self.fine_level };
        let threshold = (c.edge_threshold * 48.).ceil() / 48.;
        let ramp = glyphs.ramp as f32;
        u[0] = [cols, rows, cw, ch];
        u[1] = [cols * cw, rows * ch, time, f32::from(c.animate)];
        u[2] = [ramp, ramp, f32::from(c.edges), threshold];
        u[3] = [glyphs.water_start() as f32, glyphs.water as f32, glyphs.grass_start() as f32, glyphs.grass as f32];
        u[4] = [glyphs.star_start() as f32, glyphs.stars as f32, c.stars, c.palette.len().min(16) as f32];
        u[5] = [c.exposure, c.shade, c.hue_shift, c.glow];
        u[6] = [near, far, f32::from(c.fog.is_some()), c.vignette];
        u[7] = color(c.fog_color.unwrap_or(self.fog_color), 0.);
        u[8] = color(c.background.unwrap_or(self.background), 0.);
        u[9] = [width as f32, height as f32, 0., 0.];
        u[10] = color(c.horizon.unwrap_or(self.background), f32::from(c.horizon.is_some()));
        u[11] = [c.quiet, c.focus, c.ground_dim, c.aerial];
        u[12] = [c.outline, start, end, f32::from(c.outline_color.is_some())];
        u[13] = [l, a, b, glyphs.quiet_start() as f32];
        u[14] = [level as f32, self.fine_rects.len().min(8) as f32, f32::from(c.crisp), c.levels as f32];
        u[23..31].fill(DEFAULT_NODE);
        for (offset, values) in [(15, self.fine_rects), (23, self.sets), (31, self.tints)] {
            let count = values.len().min(8);
            u[offset..offset + count].copy_from_slice(&values[..count]);
        }
        for (entry, &value) in u[39..].iter_mut().zip(c.palette) {
            entry[..3].copy_from_slice(&lab(value));
        }
        u
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn the_uniform_block_has_fixed_slots_for_detail_nodes_and_palette() {
        let options = Config { animate: false, fog: Some([3., 12.]), palette: &[0xff0000ff; 18], ..Config::default() };
        let frame = Frame {
            time: 12.,
            config: options,
            fine_level: 4,
            fine_rects: &[[2., 3., 4., 5.]],
            background: 0xff00ff00,
            ..Frame::default()
        };
        let u = frame.uniforms(Glyphs::default(), [200, 120]);
        assert_eq!(u[1][2..], [0., 0.]);
        assert_eq!(u[4][3], 16.);
        assert_eq!(u[8], [0., 1., 0., 0.]);
        assert_eq!(u[12][1..3], [3., 12.]);
        assert_eq!(u[14][..2], [4., 1.]);
        assert_eq!(u[15], frame.fine_rects[0]);
        assert_eq!(u[23], DEFAULT_NODE);
        assert_eq!(u[31], [0.; 4]);
        assert_eq!(u[54][..3], lab(0xff0000ff));
    }
}
