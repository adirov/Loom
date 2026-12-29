#![forbid(unsafe_code)]

mod cells;
mod color;
mod config;
mod edges;
mod grid;
mod image;
mod uniforms;

pub use cells::{Analyzer, Table};
pub use color::display_byte;
use color::{Rgb, UNIT};
pub use config::{Config, Glyphs};
pub use grid::Grid;
pub use uniforms::oklab;
pub use image::{Composer, Image, Masks};

pub const MAX_FINE_CELLS: usize = 4096;
pub const MAX_FINE_RECTS: usize = 8;
const MAX_SIZE: usize = 16384;
const NODE_COUNT: usize = 8;
const DEFAULT_NODE: [f32; 4] = [1., 0., 0., 1.];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Dimensions,
    Length,
    Glyphs,
    Allocation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Cell {
    pub ink: [u8; 3],
    pub glyph: u8,
    pub paper: [u8; 3],
    pub mode: u8,
}

#[derive(Clone, Debug)]
pub struct Frame<'a> {
    pub width: usize,
    pub height: usize,
    pub cols: usize,
    pub rows: usize,
    pub pixels: &'a [u8],
    pub info: &'a [[u8; 4]],
    pub depth: &'a [f32],
    pub sets: &'a [[f32; 4]],
    pub tints: &'a [[f32; 4]],
    pub cell: [usize; 2],
    pub time: f32,
    pub background: u32,
    pub fog_color: u32,
    pub fine_level: usize,
    pub fine_rects: &'a [[f32; 4]],
    pub config: Config<'a>,
}

impl Default for Frame<'_> {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            cols: 0,
            rows: 0,
            pixels: &[],
            info: &[],
            depth: &[],
            sets: &[DEFAULT_NODE],
            tints: &[],
            cell: [6, 10],
            time: 0.,
            background: 0,
            fog_color: 0,
            fine_level: 1,
            fine_rects: &[],
            config: Config::default(),
        }
    }
}

impl Frame<'_> {
    pub fn validate(&self) -> Result<(), Error> {
        if !(1..=MAX_SIZE).contains(&self.width)
            || !(1..=MAX_SIZE).contains(&self.height)
            || !(1..=self.width).contains(&self.cols)
            || !(1..=self.height).contains(&self.rows)
            || self.cell.contains(&0)
        {
            return Err(Error::Dimensions);
        }
        let n = self.width * self.height;
        if self.info.len() != n || self.pixels.len() != n * 4 || (self.config.needs_edges() && self.depth.len() != n) {
            return Err(Error::Length);
        }
        Ok(())
    }

    fn color(&self, i: usize) -> Rgb {
        let p = i * 4;
        Rgb(UNIT[self.pixels[p] as usize], UNIT[self.pixels[p + 1] as usize], UNIT[self.pixels[p + 2] as usize])
    }

    pub fn sample_rgb(&self, u: f32, v: f32) -> Result<[f32; 3], Error> {
        if !(1..=MAX_SIZE).contains(&self.width)
            || !(1..=MAX_SIZE).contains(&self.height)
            || self.pixels.len() != self.width * self.height * 4
        {
            return Err(Error::Dimensions);
        }
        let Rgb(r, g, b) = self.sample(u, v);
        Ok([r, g, b])
    }

    fn sample(&self, u: f32, v: f32) -> Rgb {
        let x = (u * self.width as f32 - 0.5).max(0.).min((self.width - 1) as f32);
        let y = (v * self.height as f32 - 0.5).max(0.).min((self.height - 1) as f32);
        let left = x as usize;
        let right = (left + 1).min(self.width - 1);
        let top = y as usize * self.width;
        let bottom = (top + self.width).min((self.height - 1) * self.width);
        let dx = x - left as f32;
        let dy = y - y.trunc();
        let a = self.color(top + left) * (1. - dx) + self.color(top + right) * dx;
        let b = self.color(bottom + left) * (1. - dx) + self.color(bottom + right) * dx;
        a * (1. - dy) + b * dy
    }
}

fn resize<T: Clone>(out: &mut Vec<T>, len: usize, fill: T) -> Result<(), Error> {
    if len > out.len() {
        out.try_reserve_exact(len - out.len()).map_err(|_| Error::Allocation)?;
    }
    out.resize(len, fill);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_crisp_vignettes_clamp_glyph_and_picture_corners_to_black() {
        let mut composer = Composer::default();
        for mode in [0, 2] {
            for (width, height) in [(1, 2), (2, 1), (2, 2)] {
                let mut frame = Frame {
                    width: 2,
                    height: 2,
                    cols: 1,
                    rows: 1,
                    pixels: &[255, 192, 128, 255].repeat(4),
                    info: &[[0; 4]; 4],
                    config: Config { crisp: true, vignette: 1., edges: false, ..Config::default() },
                    ..Frame::default()
                };
                let cells = [Cell { ink: [255; 3], paper: [160; 3], mode, ..Cell::default() }];
                let atlas = Masks { slot: frame.cell, alpha: &[128; 60] };
                let mut pixels = vec![0xAA; width * height * 4];

                let image = Image { frame: &frame, atlas, coarse: &cells, fine: None, detail: &[] };
                composer.compose(&image, width, height, &mut pixels).unwrap();
                assert!(pixels.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));

                frame.config.vignette = 0.;
                let image = Image { frame: &frame, atlas, coarse: &cells, fine: None, detail: &[] };
                composer.compose(&image, width, height, &mut pixels).unwrap();
                assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[0] > 0 && p[3] == 255));
            }
        }
    }

    #[test]
    fn bilinear_sampling_clamps_and_preserves_raster_channel_order() {
        let f = Frame {
            width: 2,
            height: 1,
            cols: 1,
            rows: 1,
            pixels: &[255, 0, 0, 255, 0, 0, 255, 255],
            info: &[[0; 4]; 2],
            depth: &[0.5; 2],
            ..Frame::default()
        };
        assert_eq!(f.sample(-1., 0.), Rgb(1., 0., 0.));
        assert_eq!(f.sample(0.5, 0.5), Rgb(0.5, 0., 0.5));
        assert_eq!(f.sample(1., 2.), Rgb(0., 0., 1.));
    }
}
