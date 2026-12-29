use super::*;
use loom_ascii_3d::{Analyzer, Cell, Composer, Frame, Glyphs, Image, Masks};
use loom_scene_3d::{AsciiFrame, AsciiStyle};
use std::collections::HashMap;

pub use loom_scene_3d::GlyphMask;

struct Atlas {
    slot: [usize; 2],
    bold: bool,
    names: [String; 4],
    glyphs: Glyphs,
    alpha: Vec<u8>,
}

impl Atlas {
    fn new(style: &AsciiStyle, slot: [usize; 2], mask: GlyphMask) -> Self {
        let count = slot[0] * slot[1];
        let mut images = HashMap::new();
        let mut alpha = Vec::new();
        let mut set = |s: &str, fixed: bool| {
            let mut seen = Vec::new();
            for c in s.chars() {
                if !fixed && seen.contains(&c) {
                    continue;
                }
                let image = images
                    .entry(c)
                    .or_insert_with(|| mask(c, slot, style.bold).filter(|p| p.len() == count));
                if let Some(image) = image {
                    alpha.extend_from_slice(image);
                } else if fixed {
                    alpha.resize(alpha.len() + count, 0);
                } else {
                    continue;
                }
                seen.push(c);
            }
            if seen.is_empty() {
                alpha.resize(alpha.len() + count, 0);
            }
            seen.len().max(1) as u8
        };
        let [ramp, edges, water, grass] = &style.glyphs;
        let ramp = set(ramp, false);
        set(edges, true);
        let water = set(water, false);
        let grass = set(grass, false);
        let stars = set("·+*", false);
        set(" .,", true);
        Self {
            slot,
            bold: style.bold,
            names: style.glyphs.clone(),
            glyphs: Glyphs {
                ramp,
                water,
                grass,
                stars,
            },
            alpha,
        }
    }
}

#[derive(Default)]
pub(super) struct Pass {
    atlas: Option<Atlas>,
    fine: Option<Atlas>,
    analyzer: Analyzer,
    composer: Composer,
    cells: Vec<Cell>,
    pixels: Vec<u8>,
}

impl Pass {
    pub(super) fn draw(
        &mut self,
        raster: &mut Renderer,
        scene: &loom_raster_3d::Scene,
        target: [usize; 2],
        ascii: AsciiFrame<'_>,
        mask: GlyphMask,
    ) -> Result<Arc<[u8]>, Error> {
        let AsciiFrame { style, grid, fog, rects, level } = ascii;
        if self
            .atlas
            .as_ref()
            .is_none_or(|a| a.slot != grid.cell || a.bold != style.bold || a.names != style.glyphs)
        {
            self.atlas = Some(Atlas::new(style, grid.cell, mask));
        }
        let atlas = self.atlas.as_ref().ok_or(Error::Resource)?;
        let [width, height] = grid.scene;
        let image = raster
            .draw(scene, width, height)
            .map_err(|_| Error::Resource)?;
        let [cols, rows] = grid.size;
        let mut fine = [[0.; 4]; loom_ascii_3d::MAX_FINE_RECTS];
        let count = grid.fine_rects(target, &rects, &mut fine);
        if count == 0 {
            self.fine = None;
        } else {
            let slot = grid.cell.map(|v| (v / level).max(2));
            if self.fine.as_ref().is_none_or(|a| a.slot != slot || a.bold != style.bold || a.names != style.glyphs) {
                self.fine = Some(Atlas::new(style, slot, mask));
            }
        }
        let frame = Frame {
            width,
            height,
            cols,
            rows,
            pixels: image.pixels,
            info: image.info,
            depth: image.depth,
            sets: image.sets,
            tints: image.tints,
            cell: grid.cell,
            time: if style.config.animate {
                scene.detail.time as f32
            } else {
                0.
            },
            background: scene.view.background,
            fog_color: fog,
            fine_level: if count == 0 { 1 } else { level },
            fine_rects: &fine[..count],
            config: loom_ascii_3d::Config {
                palette: &style.palette,
                ..style.config.clone()
            },
        };
        self.cells
            .resize(cols.checked_mul(rows).ok_or(Error::Limit)?, Cell::default());
        self.analyzer
            .analyze_cells(&frame, atlas.glyphs, &mut self.cells)
            .map_err(|_| Error::Resource)?;
        let detail = if let Some(atlas) = &self.fine {
            self.analyzer.refine(&frame, atlas.glyphs, &self.cells).map_err(|_| Error::Resource)?
        } else {
            &[]
        };
        let image = Image {
            frame: &frame,
            atlas: Masks {
                slot: grid.cell,
                alpha: &atlas.alpha,
            },
            coarse: &self.cells,
            fine: self.fine.as_ref().map(|a| Masks { slot: a.slot, alpha: &a.alpha }),
            detail,
        };
        let [w, h] = target;
        self.pixels.resize(
            w.checked_mul(h)
                .and_then(|n| n.checked_mul(4))
                .ok_or(Error::Limit)?,
            0,
        );
        self.composer
            .compose(&image, w, h, &mut self.pixels)
            .map_err(|_| Error::Resource)?;
        Ok(Arc::from(self.pixels.as_slice()))
    }
}
