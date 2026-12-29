use super::super::InstanceId;
use super::{Affine, Atlas, Frame, GameArt, Pen, Pixels, Shell, Step, game, picture_transform};
use loom_scene_2d::{Picture, Tiles};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
enum Key {
    Map(InstanceId, usize, [i64; 4]),
    Sprite(InstanceId, [i64; 4], bool, [i64; 2]),
}

fn bounds(part: game::Frame) -> [i64; 4] {
    [part.x, part.y, part.width, part.height]
}

struct Raster {
    image: Option<Arc<Pixels>>,
    size: [i64; 2],
    turn: u64,
    change: u64,
    asked: [i64; 2],
    waiting: u64,
}

impl Raster {
    fn new() -> Self {
        Self {
            image: None,
            size: [0; 2],
            turn: 0,
            change: 0,
            asked: [0; 2],
            waiting: u64::MAX,
        }
    }

    fn update(&mut self, image: Option<Atlas>, size: [i64; 2], change: u64) {
        self.image = image.map(|atlas| {
            let [width, height] = atlas.size();
            let mut bgra = atlas.bytes().to_vec();
            for pixel in bgra.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Arc::new(Pixels {
                width: width as u32,
                height: height as u32,
                bgra,
            })
        });
        self.size = size;
        self.change = change;
        self.waiting = u64::MAX;
    }
}

#[derive(Default)]
pub(in crate::display) struct Pictures {
    rasters: HashMap<Key, Raster>,
    maps: HashMap<InstanceId, (Arc<GameArt>, Arc<Mutex<Tiles>>, u64)>,
    atlases: HashMap<InstanceId, (Arc<Atlas>, u64)>,
    pub drawn: u64,
    pub pending: bool,
}

impl Pictures {
    pub(in crate::display) fn count(&self) -> usize {
        self.rasters.len()
    }

    pub(super) fn active(&self, id: InstanceId, turn: u64) -> Option<Arc<Mutex<Tiles>>> {
        self.maps
            .get(&id)
            .filter(|entry| entry.2 == turn)
            .map(|entry| entry.1.clone())
    }

    pub(super) fn tiles(
        &mut self,
        id: InstanceId,
        art: &Arc<GameArt>,
        options: loom_scene_2d::Options,
        turn: u64,
    ) -> Option<Arc<Mutex<Tiles>>> {
        if let Some((previous, tiles, used)) = self.maps.get_mut(&id) {
            if Arc::ptr_eq(previous, art) || previous == art {
                *used = turn;
                let mut map = tiles.lock().ok()?;
                if *map.options() != options {
                    map.configure(options);
                }
                return Some(tiles.clone());
            }
            self.rasters
                .retain(|key, _| !matches!(key, Key::Map(map, ..) if *map == id));
        }
        let tiles = Arc::new(Mutex::new(Tiles::new(art.map.clone(), options, false)?));
        self.maps.insert(id, (art.clone(), tiles.clone(), turn));
        Some(tiles)
    }

    pub(in crate::display) fn finish(&mut self, turn: u64) {
        self.maps.retain(|_, v| v.2 == turn);
        self.atlases.retain(|_, v| v.1 == turn);
        if self.maps.is_empty() && self.atlases.is_empty() {
            self.rasters.clear();
            return;
        }
        self.rasters.retain(|key, _| match key {
            Key::Map(id, ..) => self.maps.contains_key(id),
            Key::Sprite(id, ..) => self.atlases.contains_key(id),
        });
        let mut spare = 0;
        let mut unused = Vec::new();
        for (&key, entry) in &self.rasters {
            if entry.turn == turn {
                continue;
            }
            let bytes = entry
                .image
                .as_ref()
                .map_or(0, |image| image.bgra.len())
                .max(128);
            spare += bytes;
            unused.push((entry.turn, key, bytes));
        }
        let limit = 32 << 20;
        if spare > limit {
            unused.sort_unstable_by_key(|e| e.0);
            for (_, key, bytes) in unused {
                if spare <= limit {
                    break;
                }
                self.rasters.remove(&key);
                spare -= bytes;
            }
        }
    }
}

struct Place {
    frame: Frame,
    size: [i64; 2],
}

impl Place {
    fn new(frame: Frame, scale: f64, transform: Option<Affine>) -> Option<Self> {
        let frame = transform.map_or(frame, |t| t.bounds(frame));
        let w = (frame.width * scale - 0.01).ceil();
        let h = (frame.height * scale - 0.01).ceil();
        if !(w > 0. && h > 0. && w.is_finite() && h.is_finite()) {
            return None;
        }
        let size = [w.min(2048.) as i64, h.min(2048.) as i64];
        let frame = Frame {
            x: (frame.x * scale).round() / scale,
            y: (frame.y * scale).round() / scale,
            width: w / scale,
            height: h / scale,
        };
        let frame = transform
            .and_then(Affine::inverse)
            .map_or(frame, |t| t.bounds(frame));
        Some(Self { frame, size })
    }

    fn show(self, pen: &mut Pen<'_>, image: Option<Arc<Pixels>>) {
        let Some(image) = image else { return };
        let frame = self.frame;
        let picture = pen.into.pixels.len() as u32;
        pen.into.pixels.push(image);
        pen.put(Step::Pixels {
            shell: Shell {
                frame,
                radii: [0.; 4],
                smooth: false,
            },
            picture,
            frame,
        });
    }
}

pub(in crate::display) fn sprite(
    frame: Frame,
    scale: f64,
    pen: &mut Pen<'_>,
    id: InstanceId,
    sprite: &Arc<Atlas>,
    part: game::Frame,
    flip: bool,
) {
    let Some(place) = Place::new(frame, scale, picture_transform(pen)) else {
        return;
    };
    let cache = &mut pen.into.game_pictures;
    if let Some((old, _)) = cache.atlases.get(&id)
        && !Arc::ptr_eq(old, sprite)
        && old != sprite
    {
        cache
            .rasters
            .retain(|key, _| !matches!(key, Key::Sprite(owner, ..) if *owner == id));
    }
    cache.atlases.insert(id, (sprite.clone(), pen.into.turn));
    let key = Key::Sprite(id, bounds(part), flip, place.size);
    let raster = cache.rasters.entry(key).or_insert_with(|| {
        cache.drawn += 1;
        let mut raster = Raster::new();
        raster.update(sprite.scaled(part, place.size, flip), place.size, 0);
        raster
    });
    raster.turn = pen.into.turn;
    let image = raster.image.clone();
    place.show(pen, image);
}

pub(super) struct Tile {
    key: Key,
    place: Place,
    part: game::Frame,
    index: usize,
    change: u64,
}

impl Tile {
    fn update(&self, pictures: &mut Pictures, source: &Picture<'_>) {
        if let Some(entry) = pictures.rasters.get_mut(&self.key) {
            entry.update(
                source.pixels(self.index, self.part, self.place.size),
                self.place.size,
                self.change,
            );
            pictures.drawn += 1;
        }
    }
}

pub(super) struct Batch<'a> {
    pub(super) source: Picture<'a>,
    pub(super) map: InstanceId,
    pub(super) tiles: &'a Tiles,
    pub(super) scale: f64,
    pub(super) transform: Option<Affine>,
    pub(super) turn: u64,
    pub(super) capture: bool,
    pub(super) eager: bool,
    pub(super) pictures: &'a mut Pictures,
    pub(super) shown: Vec<Tile>,
    pub(super) pending: Vec<(u64, usize)>,
    pub(super) limit: usize,
}

impl Batch<'_> {
    pub(super) fn add(&mut self, index: usize, part: game::Frame, area: Frame) {
        let Some(place) = Place::new(area, self.scale, self.transform) else {
            return;
        };
        let key = Key::Map(self.map, index, bounds(part));
        let change = self.tiles.change(index);
        let size = place.size;
        let tile = Tile {
            key,
            place,
            part,
            index,
            change,
        };
        let entry = self.pictures.rasters.entry(key).or_insert_with(Raster::new);
        entry.turn = self.turn;
        if entry.change == change && entry.size == size {
            entry.waiting = u64::MAX;
        } else if self.capture || self.eager && entry.size == [0; 2] {
            if self.limit > self.pending.len() {
                self.limit -= 1;
            }
            tile.update(self.pictures, &self.source);
        } else {
            if entry.size == [0; 2] || entry.change != change || entry.asked == size {
                entry.waiting = entry.waiting.min(self.turn);
                let at = self
                    .pending
                    .partition_point(|(time, _)| *time <= entry.waiting);
                if self.pending.len() == self.limit {
                    self.pictures.pending = true;
                }
                if at < self.limit {
                    if self.pending.len() == self.limit {
                        self.pending.pop();
                    }
                    self.pending.insert(at, (entry.waiting, self.shown.len()));
                }
            } else {
                self.pictures.pending = true;
            }
            entry.asked = size;
        }
        self.shown.push(tile);
    }

    pub(super) fn finish(self) -> Vec<Tile> {
        for (_, at) in self.pending {
            self.shown[at].update(self.pictures, &self.source);
        }
        self.shown
    }
}

pub(super) fn submit(shown: Vec<Tile>, pen: &mut Pen<'_>) {
    for tile in shown {
        let image = pen
            .into
            .game_pictures
            .rasters
            .get(&tile.key)
            .and_then(|r| r.image.clone());
        tile.place.show(pen, image);
    }
    if pen.into.game_pictures.pending {
        pen.again(super::super::FRAME);
    }
}

#[cfg(test)]
pub(super) fn place(
    frame: Frame,
    scale: f64,
    pen: &mut Pen<'_>,
    draw: impl FnOnce([i64; 2]) -> Option<Atlas>,
) {
    let Some(place) = Place::new(frame, scale, picture_transform(pen)) else {
        return;
    };
    let mut raster = Raster::new();
    raster.update(draw(place.size), place.size, 0);
    place.show(pen, raster.image);
}
