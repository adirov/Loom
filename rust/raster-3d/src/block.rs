use crate::math::*;
use crate::{Coverage, Pass, Relief, ascii_info, gloss, lighting::raised};

pub(crate) const SIZE: usize = 64;
const GROUP: usize = 4;
pub(crate) const ROOM: usize = SIZE + GROUP;

pub(crate) type Row = [f32; ROOM];
pub(crate) type Rows<const N: usize> = [Row; N];

#[repr(C)]
pub(crate) struct Block {
    pub world: Rows<3>,
    pub normal: Rows<3>,
    pub color: Rows<3>,
    pub open: Row,
    pub side: Row,
    pub uv: Rows<2>,
    pub across: Rows<2>,
    pub down: Rows<2>,
    pub relief: [Rows<3>; 2],
    pub texel: Rows<4>,
    pub corners: [[u32; ROOM]; 4],
    pub spot: Rows<3>,
    pub sound: Row,
    pub sun: Row,
    pub shown: Row,
    pub near: Row,
    pub lit: Rows<3>,
    pub gloss: Row,
    pub metal: Row,
    pub graze: Row,
    pub mirrored: Row,
    pub shine: Row,
    pub glow: Rows<3>,
    pub colors: [u32; ROOM],
    pub marks: [u32; ROOM],
    pub places: [u32; ROOM],
    pub texels: [u32; ROOM],
    pub count: usize,
}

impl Default for Block {
    #[inline]
    fn default() -> Self {
        const ROW: Row = [0.; ROOM];
        Self {
            count: 0,
            world: [ROW; 3],
            normal: [ROW; 3],
            color: [ROW; 3],
            open: ROW,
            side: ROW,
            uv: [ROW; 2],
            across: [ROW; 2],
            down: [ROW; 2],
            relief: [[ROW; 3]; 2],
            texel: [ROW; 4],
            corners: [[0; ROOM]; 4],
            spot: [ROW; 3],
            sound: ROW,
            sun: ROW,
            shown: ROW,
            near: ROW,
            lit: [ROW; 3],
            gloss: ROW,
            metal: ROW,
            graze: ROW,
            mirrored: ROW,
            shine: ROW,
            glow: [ROW; 3],
            colors: [0; ROOM],
            marks: [0; ROOM],
            places: [0; ROOM],
            texels: [0; ROOM],
        }
    }
}

#[inline(always)]
pub(crate) fn at<const N: usize, const M: usize>(rows: &[[f32; M]; N], i: usize) -> [f32; N] {
    let mut found = [0.; N];
    for k in 0..N {
        found[k] = rows[k][i];
    }
    found
}

#[inline(always)]
pub(crate) fn put<const N: usize, const M: usize>(values: [f32; N], i: usize, rows: &mut [[f32; M]; N]) {
    for k in 0..N {
        rows[k][i] = values[k];
    }
}

impl Block {
    pub fn raise(&mut self, strength: f32) {
        for i in 0..self.length() {
            let axes = [at(&self.relief[0], i), at(&self.relief[1], i)];
            put(raised(axes, at(&self.normal, i), xyz(at(&self.texel, i)), strength), i, &mut self.normal);
        }
    }

    pub fn length(&self) -> usize {
        self.count.min(SIZE).next_multiple_of(GROUP)
    }

    pub fn pack(&mut self) {
        for i in 0..self.length() {
            self.colors[i] = packed(at(&self.lit, i));
        }
    }
}

impl Pass<'_> {
    pub fn collect(&self, block: &mut Block, index: usize, (x, y): (usize, usize), count: usize, place: usize) {
        let t = &self.triangles[index];
        let start = block.count;
        let end = (start + count.next_multiple_of(GROUP)).min(ROOM);
        block.count += count;
        let v = t.corners(self);
        let (world, normal) = (v.map(|p| p.world), v.map(|p| p.normal));
        let (color, coords) = (v.map(|p| p.color), v.map(|p| p.uv));
        let (left, dy) = ((x - t.min_x) as i32, (y - t.min_y) as f32);
        let side = if t.turned { -1. } else { 1. };
        for i in start..end {
            let dx = (left + (i - start) as i32) as f32;
            let w = shares(t.weights(dx, dy));
            put(interpolate(world, w), i, &mut block.world);
            put(interpolate(normal, w), i, &mut block.normal);
            let [r, g, b, a] = interpolate(color, w);
            put([r, g, b], i, &mut block.color);
            block.open[i] = a;
            put(interpolate(coords, w), i, &mut block.uv);
            block.side[i] = side;
            block.places[i] = (place + i - start) as u32;
        }
        if let Some(flat) = t.fog_base {
            for i in start..end {
                put(flat, i, &mut block.lit);
            }
            return;
        }
        if self.linear {
            for i in start..end {
                let dx = (left + (i - start) as i32) as f32;
                let weight = t.weights(dx, dy);
                let sum = weight[0] + weight[1] + weight[2];
                let uv = at(&block.uv, i);
                let slope = |step: [f32; 3]| {
                    let bent = sub(interpolate(coords, step), scale(uv, step[0] + step[1] + step[2]));
                    bent.map(|x| x / sum).map(|x| if sum > 0. { x } else { 0. })
                };
                put(slope(t.weight_x), i, &mut block.across);
                put(slope(t.weight_y), i, &mut block.down);
            }
        }
        if self.surfaces[t.surface as usize].normal_map.is_some() {
            let axes = Relief::new(world, normal, coords, self.linear).axes();
            for (rows, axis) in block.relief.iter_mut().zip(axes) {
                for i in start..end {
                    put(axis, i, rows);
                }
            }
        }
    }

    pub fn paint(&self, block: &mut Block, kind: (u32, bool), found: &mut [[u32; 2]]) {
        self.shade_block(block, kind);
        for i in 0..block.count.min(SIZE) {
            found[block.places[i] as usize] = [block.colors[i], block.marks[i]];
        }
        block.count = 0;
    }

    fn shade_block(&self, block: &mut Block, (surface, is_flat): (u32, bool)) {
        let surface = &self.surfaces[surface as usize];
        if is_flat {
            self.light.fog_rows(self.eye, block);
            block.pack();
            return;
        }
        if self.linear {
            gloss::shade(&self.light, self.eye, surface, block);
            return;
        }
        let count = block.length();
        if self.ascii {
            let (style, set) = (surface.ascii_style, surface.ascii_set);
            for i in 0..count {
                let mark = ascii_info(style, set, self.eye, at(&block.world, i), at(&block.normal, i));
                block.marks[i] = u32::from_le_bytes(mark);
            }
        }
        let alpha = surface.coverage != Coverage::Opaque;
        if alpha {
            block.open[..count].fill(1.);
        }
        if let Some(map) = &surface.texture {
            map.sample_rows(block, surface.wrap, false);
            for i in 0..count {
                let [r, g, b, a] = at(&block.texel, i);
                let straight = [r / a, g / a, b / a].map(|v| if a > 0. { v } else { 0. });
                let texel = if alpha { straight } else { [r, g, b] };
                put(mul(at(&block.color, i), texel), i, &mut block.color);
            }
        }
        if let Some(map) = &surface.normal_map {
            map.sample_rows(block, surface.wrap, false);
            block.raise(surface.normal_scale);
        }
        for i in 0..count {
            put(scale(at(&block.normal, i), block.side[i]), i, &mut block.normal);
        }
        if let Some(map) = &surface.finish_map {
            map.sample_rows(block, surface.wrap, false);
            for i in 0..count {
                let [ao, rough, metal, _] = at(&block.texel, i);
                block.open[i] *= ao;
                (block.gloss[i], block.metal[i]) = (rough, metal);
            }
        }
        self.light.light_rows(self.eye, surface, block, self.shadow_map());
        if surface.emission != [0.; 3] {
            if let Some(map) = &surface.emission_texture {
                map.sample_rows(block, surface.emission_wrap, false);
                for i in 0..count {
                    let glow = mul(surface.emission, xyz(at(&block.texel, i)));
                    put(add(at(&block.lit, i), glow), i, &mut block.lit);
                }
            } else {
                for i in 0..count {
                    put(add(at(&block.lit, i), surface.emission), i, &mut block.lit);
                }
            }
        }
        self.light.fog_rows(self.eye, block);
        block.pack();
    }
}
