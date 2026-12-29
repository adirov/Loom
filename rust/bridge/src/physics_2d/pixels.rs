use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_game::{Frame, Tilemap, Tileset};
use loom_runtime::display::picture_2d::{ChunkImage, Pixels};
use std::sync::{Arc, Mutex};

#[repr(C)]
pub struct Region {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
    out_width: i64,
    out_height: i64,
}

impl Region {
    fn frame(&self) -> Frame {
        Frame {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn size(&self) -> [i64; 2] {
        [self.out_width, self.out_height]
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Atlas {
    id: u64,
    first: u32,
    width: i64,
    height: i64,
    columns: i64,
    count: i64,
    margin: i64,
    spacing: i64,
}

#[repr(C)]
pub struct Map {
    width: i64,
    height: i64,
    tile_width: i64,
    tile_height: i64,
    index: usize,
    region: Region,
}

#[repr(C)]
pub struct Image {
    width: i64,
    height: i64,
    rgba: LoomBridgeAnswer,
}

impl Image {
    pub fn failed() -> Self {
        Self {
            width: 0,
            height: 0,
            rgba: crate::FAILED_ANSWER,
        }
    }
}

struct Chunk {
    map: Tilemap,
    atlases: Vec<Option<Arc<Pixels>>>,
    image: Mutex<Option<ChunkImage>>,
}

pub fn atlas(width: i64, height: i64, rgba: &[u8]) -> LoomBridgeAnswer {
    keep(|_| 0, || Pixels::copy([width, height], rgba))
}

pub fn sprite(id: u64, r: Region, flip: bool, output: &mut [u8]) -> Option<()> {
    find::<Pixels>(id)?.draw_sprite(r.frame(), r.size(), flip, output)
}

pub fn chunk(request: Map, sets: &[Atlas]) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            if sets.len() > loom_game::MAX_TILESETS {
                return None;
            }
            let map = Tilemap {
                width: request.width,
                height: request.height,
                tile_width: request.tile_width,
                tile_height: request.tile_height,
                tilesets: sets
                    .iter()
                    .map(|s| Tileset {
                        first_gid: s.first,
                        tile_width: s.width,
                        tile_height: s.height,
                        columns: s.columns,
                        tile_count: s.count,
                        margin: s.margin,
                        spacing: s.spacing,
                        ..Tileset::default()
                    })
                    .collect(),
                ..Tilemap::default()
            };
            let image = ChunkImage::new(
                &map,
                request.index,
                request.region.frame(),
                request.region.size(),
            )?;
            let atlases = sets.iter().map(|s| find::<Pixels>(s.id)).collect();
            Some(Chunk {
                map,
                atlases,
                image: Mutex::new(Some(image)),
            })
        },
    )
}

pub fn layer(id: u64, width: i64, height: i64, opacity: f32, gids: &[u32]) -> Option<()> {
    let chunk = find::<Chunk>(id)?;
    let mut sheet = chunk.image.lock().ok()?;
    sheet
        .as_mut()?
        .layer(&chunk.map, [width, height], gids, opacity, |k| {
            chunk.atlases.get(k)?.as_deref()
        });
    Some(())
}

pub fn finish(id: u64) -> Option<Image> {
    let chunk = find::<Chunk>(id)?;
    let pixels = chunk.image.lock().ok()?.take()?.image()?;
    let [width, height] = pixels.size();
    Some(Image {
        width,
        height,
        rgba: bytes(|| Some(pixels.into_bytes())),
    })
}
