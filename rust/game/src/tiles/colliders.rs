use super::{
    CodeTable, Collision, STRENGTH, Tilemap,
    bits::{Span, WORD, planes, run_end, words},
    flipped,
    table::BLOCK,
};
use crate::{Point, TileRect};
use std::sync::Arc;

const SLOPE_RIGHT: u8 = Collision::SlopeRight.code();
const SLOPE_LEFT: u8 = Collision::SlopeLeft.code();
const RIGHT_TRIANGLE: [Point; 3] = [[0.0, 1.0], [1.0, 0.0], [1.0, 1.0]];
const LEFT_TRIANGLE: [Point; 3] = [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polygons {
    points: Vec<Point>,
    ends: Vec<usize>,
}

impl Polygons {
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &[Point]> {
        let mut start = 0;
        self.ends.iter().map(move |&end| &self.points[std::mem::replace(&mut start, end)..end])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub name: Arc<str>,
    pub rect: TileRect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colliders {
    pub solids: Vec<TileRect>,
    pub one_ways: Vec<TileRect>,
    pub polygons: Polygons,
    pub triggers: Vec<Trigger>,
    pub tile_count: usize,
}

struct Region {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    words: usize,
}

#[derive(Clone, Copy)]
struct Used<'a> {
    gids: &'a [u32],
    width: usize,
    right: usize,
    bottom: usize,
    collides: bool,
}

struct Labels {
    ids: Vec<u32>,
    bits: Vec<u64>,
}

impl Region {
    fn rect(&self, x: usize, y: usize, width: usize, height: usize) -> TileRect {
        let place = |start: usize, offset: usize| (start + offset) as i64;
        TileRect { x: place(self.left, x), y: place(self.top, y), width: width as i64, height: height as i64 }
    }

    fn one_ways(&self, y: usize, word: usize, bits: u64, open: &mut Option<usize>, found: &mut Vec<TileRect>) {
        let mut at = 0;
        while at < WORD {
            let rest = bits >> at;
            match *open {
                Some(from) => {
                    at += (!rest).trailing_zeros().min((WORD - at) as u32) as usize;
                    if at < WORD {
                        found.push(self.rect(from, y, word * WORD + at - from, 1));
                        *open = None;
                    }
                }
                None if rest == 0 => return,
                None => {
                    at += rest.trailing_zeros() as usize;
                    *open = Some(word * WORD + at);
                }
            }
        }
    }

    fn solids(&self, bits: &mut [u64], solids: &mut Vec<TileRect>) {
        if self.words == 1 {
            let mut count = 0usize;
            let mut prev = 0u64;
            for &word in bits.iter() {
                let starts = word & !(word << 1);
                count += (starts & !prev).count_ones() as usize;
                prev = starts;
            }
            solids.reserve(count);
            for y in 0..self.height {
                let mut row = bits[y];
                if row == 0 {
                    continue;
                }
                bits[y] = 0;
                while row != 0 {
                    let x = row.trailing_zeros() as usize;
                    let run = (!(row >> x)).trailing_zeros() as usize;
                    let mask = (u64::MAX >> (WORD - run)) << x;
                    row &= !mask;
                    let mut bottom = y + 1;
                    while bottom < self.height && bits[bottom] & mask == mask {
                        bits[bottom] &= !mask;
                        bottom += 1;
                    }
                    solids.push(self.rect(x, y, run, bottom - y));
                }
            }
            return;
        }
        let starts = |word: usize| bits[word] & !(bits[word] << 1);
        let fresh = |word: usize| starts(word) & !word.checked_sub(self.words).map_or(0, starts);
        solids.reserve((0..bits.len()).map(|word| fresh(word).count_ones() as usize).sum());
        for y in 0..self.height {
            let (above, below) = bits.split_at_mut((y + 1) * self.words);
            let row = &mut above[y * self.words..];
            for word in 0..self.words {
                while row[word] != 0 {
                    let x = word * WORD + row[word].trailing_zeros() as usize;
                    let end = run_end(row, x);
                    let span = Span::new(x, end);
                    span.clear(row);
                    let rows = below.chunks_exact_mut(self.words).take_while(|row| span.fills(row));
                    let height = 1 + rows.map(|row| span.clear(row)).count();
                    solids.push(self.rect(x, y, end - x, height));
                }
            }
        }
    }

    fn triggers(&self, labels: &mut Labels, names: &[Arc<str>], triggers: &mut Vec<Trigger>) {
        for y in 0..self.height {
            for word in y * self.words..(y + 1) * self.words {
                while labels.bits[word] != 0 {
                    let x = (word - y * self.words) * WORD + labels.bits[word].trailing_zeros() as usize;
                    let row = &labels.ids[y * self.width..(y + 1) * self.width];
                    let id = row[x];
                    let end = row[x..].iter().position(|&other| other != id).map_or(self.width, |length| x + length);
                    let span = Span::new(x, end);
                    span.clear(&mut labels.bits[y * self.words..(y + 1) * self.words]);
                    let mut bottom = y + 1;
                    while bottom < self.height {
                        let ids = &mut labels.ids[bottom * self.width..][x..end];
                        if ids.iter().any(|&other| other != id) {
                            break;
                        }
                        ids.fill(0);
                        span.clear(&mut labels.bits[bottom * self.words..(bottom + 1) * self.words]);
                        bottom += 1;
                    }
                    let name = names[id as usize - 1].clone();
                    triggers.push(Trigger { name, rect: self.rect(x, y, end - x, bottom - y) });
                }
            }
        }
    }
}

impl Labels {
    fn add(&mut self, region: &Region, y: usize, word: usize, codes: &[u32]) {
        let ids = &mut self.ids[y * region.width + word * WORD..];
        let mut bits = 0;
        for (index, (id, code)) in ids.iter_mut().zip(codes).enumerate() {
            if *id == 0 {
                *id = code >> 8;
            }
            bits |= u64::from(*id != 0) << index;
        }
        self.bits[y * region.words + word] |= bits;
    }
}

fn merge(merged: &mut [u8], codes: &[u32]) {
    for (merged, codes) in merged.as_chunks_mut::<BLOCK>().0.iter_mut().zip(codes.as_chunks::<BLOCK>().0) {
        let new = codes.map(|code| code as u8);
        for (old, new) in merged.iter_mut().zip(new) {
            *old = if new & STRENGTH > *old & STRENGTH { new } else { *old };
        }
    }
}

fn clipped_end(start: i64, length: i64, limit: i64) -> i64 {
    start.checked_add(length.max(0)).map_or(limit, |end| end.min(limit))
}

fn signed_area(points: &[Point]) -> f32 {
    let (Some(&[x, y]), Some(last)) = (points.first(), points.last()) else { return 0.0 };
    let mut area = 0.0;
    let mut previous = [last[0] - x, last[1] - y];
    for point in points {
        let relative = [point[0] - x, point[1] - y];
        area += previous[0] * relative[1] - relative[0] * previous[1];
        previous = relative;
    }
    area * 0.5
}

impl Tilemap {
    pub fn colliders(&self) -> Colliders {
        self.colliders_in(TileRect { x: 0, y: 0, width: self.width, height: self.height }, None)
    }

    pub fn colliders_in(&self, area: TileRect, table: Option<&CodeTable>) -> Colliders {
        let mut result = Colliders::default();
        if self.cells_within_limits().is_none() {
            return result;
        }
        let (left, top) = (area.x.max(0), area.y.max(0));
        let right = clipped_end(area.x, area.width, self.width);
        let bottom = clipped_end(area.y, area.height, self.height);
        if right <= left || bottom <= top {
            return result;
        }
        let [left, top, right, bottom] = [left, top, right, bottom].map(|side| side as usize);
        let (width, height) = (right - left, bottom - top);
        let region = Region { left, top, width, height, words: words(width) };
        let built;
        let table = match table {
            Some(table) => table,
            None => {
                built = CodeTable::new(self, width * height);
                &built
            }
        };
        if table.is_empty() {
            return result;
        }
        let mut stack_layers = [Used { gids: &[], width: 0, right: 0, bottom: 0, collides: false }; 4];
        let mut heap_layers = Vec::new();
        let mut layer_count = 0;
        let use_stack_layers = self.layers.len() <= stack_layers.len();
        for layer in &self.layers {
            if !layer.has_valid_extent() {
                continue;
            }
            let (lw, lh) = (layer.width as usize, layer.height as usize);
            let lr = lw.min(right);
            let lb = lh.min(bottom);
            if lr > left && lb > top {
                let used = Used { gids: &layer.gids, width: lw, right: lr, bottom: lb, collides: layer.collides };
                if use_stack_layers {
                    stack_layers[layer_count] = used;
                    layer_count += 1;
                } else {
                    heap_layers.push(used);
                }
            }
        }
        let layers: &[Used<'_>] = if use_stack_layers { &stack_layers[..layer_count] } else { &heap_layers };
        let solid_len = region.words * height;
        let mut stack_solid = [0u64; 16];
        let mut heap_solid = Vec::new();
        let solid: &mut [u64] = if solid_len <= stack_solid.len() {
            &mut stack_solid[..solid_len]
        } else {
            heap_solid.resize(solid_len, 0);
            &mut heap_solid
        };
        let mut any_solid = false;
        let mut all_solid = width > 0 && height > 0;
        let tail_mask = if width % WORD == 0 { u64::MAX } else { (1u64 << (width % WORD)) - 1 };
        let mut labels: Option<Labels> = None;
        let mut merged = [0u8; WORD];
        let mut codes = [0; WORD];
        for y in 0..height {
            let mut open: Option<usize> = None;
            for word in 0..region.words {
                let start = left + word * WORD;
                let size = (right - start).min(WORD).next_multiple_of(BLOCK);
                let mut filled = false;
                for layer in layers.iter().filter(|layer| layer.bottom > top + y && layer.right > start) {
                    let row = (top + y) * layer.width;
                    let gids = &layer.gids[row + start..row + layer.right.min(start + WORD)];
                    let any = table.gather(&mut codes[..size], gids);
                    if layer.collides && any as u8 != 0 {
                        if !filled {
                            filled = true;
                            for (dst, &code) in merged[..size].iter_mut().zip(&codes[..size]) {
                                *dst = code as u8;
                            }
                        } else {
                            merge(&mut merged[..size], &codes[..size]);
                        }
                    }
                    if any >> 8 != 0 {
                        let empty = || Labels { ids: vec![0; width * height], bits: vec![0; region.words * height] };
                        labels.get_or_insert_with(empty).add(&region, y, word, &codes[..gids.len()]);
                    }
                }
                if !filled {
                    all_solid = false;
                    if let Some(from) = open.take() {
                        result.one_ways.push(region.rect(from, y, word * WORD - from, 1));
                    }
                    continue;
                }
                let merged = &merged[..size];
                let [weak, mut shaped, solids] = planes(merged, 4);
                let one_ways = weak & !shaped;
                solid[y * region.words + word] = solids;
                any_solid |= solids != 0;
                let full_mask = if word + 1 == region.words { tail_mask } else { u64::MAX };
                all_solid &= solids & full_mask == full_mask;
                result.tile_count += (weak | shaped | solids).count_ones() as usize;
                region.one_ways(y, word, one_ways, &mut open, &mut result.one_ways);
                while shaped != 0 {
                    let index = shaped.trailing_zeros() as usize;
                    shaped &= shaped - 1;
                    let (x, y, code) = (start + index, top + y, merged[index]);
                    let winner = layers.iter().filter(|layer| layer.collides && x < layer.right && y < layer.bottom);
                    let mut gids = winner.map(|layer| layer.gids[y * layer.width + x]);
                    let gid = gids.find(|&gid| table.code(gid) as u8 & STRENGTH == code & STRENGTH).unwrap_or(0);
                    self.place(code, gid, x, y, &mut result.polygons);
                }
            }
            if let Some(from) = open {
                result.one_ways.push(region.rect(from, y, width - from, 1));
            }
        }
        if all_solid {
            result.solids.push(region.rect(0, 0, width, height));
        } else if any_solid {
            region.solids(solid, &mut result.solids);
        }
        if let Some(mut labels) = labels {
            region.triggers(&mut labels, &table.names, &mut result.triggers);
        }
        result
    }

    fn place(&self, code: u8, gid: u32, x: usize, y: usize, polygons: &mut Polygons) {
        let mut scale = [1.0; 2];
        let found = self.tileset(gid);
        if let Some((index, _)) = found
            && self.tile_width > 0
            && self.tile_height > 0
        {
            let tileset = &self.tilesets[index];
            scale[0] = tileset.tile_width.max(1) as f32 / self.tile_width as f32;
            scale[1] = tileset.tile_height.max(1) as f32 / self.tile_height as f32;
        }
        let origin = [x as f32, y as f32 + 1.0 - scale[1]];
        let mut add = |points: &[Point]| {
            let start = polygons.points.len();
            polygons.points.extend(points.iter().map(|&point| {
                let [x, y] = flipped(point, gid);
                [x * scale[0] + origin[0], y * scale[1] + origin[1]]
            }));
            if signed_area(&polygons.points[start..]) < 0.0 {
                polygons.points[start..].reverse();
            }
            polygons.ends.push(polygons.points.len());
        };
        match code {
            SLOPE_RIGHT => add(&RIGHT_TRIANGLE),
            SLOPE_LEFT => add(&LEFT_TRIANGLE),
            _ => {
                let info = found.and_then(|(index, local)| self.tilesets[index].tiles.get(&local));
                for shape in info.iter().flat_map(|info| &info.shapes).filter(|shape| (3..=8).contains(&shape.len())) {
                    add(shape);
                }
            }
        }
    }
}
