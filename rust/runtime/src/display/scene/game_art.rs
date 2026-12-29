use super::physics::{MapSource, Material};
use super::{Affine, Effect, Frame, Grid, Pen, Pixels, Shell, Step};
use crate::display::effects::Fields;
use crate::model::Value;
use loom_game::{self as game, PixelArt, TileLayer, Tilemap, Tileset};
use loom_scene_2d::{Layout, Picture, Pixels as Atlas};
use std::sync::{Arc, Mutex};
use loom_scene_2d::{Options, Tiles};

pub(super) mod pictures;
mod queries;

#[derive(Debug, PartialEq)]
pub(in crate::display) struct GameArt {
    map: Tilemap,
    material: Material,
    atlases: Vec<Option<Atlas>>,
    scale: f32,
    draw: Option<std::collections::BTreeSet<String>>,
}

pub(super) fn record<'a>(source: &Fields<'a>, record: Value) -> Fields<'a> {
    Fields {
        values: source.values,
        record,
    }
}

pub(super) fn integer(f: &Fields<'_>, key: &str) -> Option<i64> {
    f.values.integer(f.find(key).ok()??)
}

pub(super) fn image(f: &Fields<'_>) -> Option<Atlas> {
    let art = record(f, f.find("pixels").ok()??);
    let width = usize::try_from(integer(&art, "w")?).ok()?;
    let height = usize::try_from(integer(&art, "h")?).ok()?;
    if !(1..=game::MAX_ART_SIDE).contains(&width) || !(1..=game::MAX_ART_SIDE).contains(&height) {
        return None;
    }
    let colors = art.list("palette").ok()??;
    if colors.is_empty() || colors.len() > game::MAX_ART_COLORS + 1 {
        return None;
    }
    let palette = colors
        .iter()
        .map(|&color| u32::try_from(f.values.integer(color)?).ok())
        .collect::<Option<Vec<_>>>()?;
    let grid = art.input("grid").ok()?;
    let indices = PixelArt::decode(grid.text()?, width, height, palette.len())?;
    let art = PixelArt {
        width,
        height,
        palette,
        indices,
    };
    Atlas::new([width as i64, height as i64], art.premultiplied_rgba())
}

fn tileset(f: &Fields<'_>) -> Option<Tileset> {
    Some(Tileset {
        first_gid: u32::try_from(integer(f, "first")?).ok()?,
        image_width: integer(f, "iw")?,
        image_height: integer(f, "ih")?,
        tile_width: integer(f, "tw")?,
        tile_height: integer(f, "th")?,
        columns: integer(f, "cols")?,
        tile_count: integer(f, "count")?,
        margin: integer(f, "margin")?,
        spacing: integer(f, "spacing")?,
        tiles: queries::tiles(f)?,
        ..Tileset::default()
    })
}

fn layer(f: &Fields<'_>) -> Option<TileLayer> {
    let width = integer(f, "w")?;
    let height = integer(f, "h")?;
    if !(1..=game::MAX_SIDE as i64).contains(&width)
        || !(1..=game::MAX_SIDE as i64).contains(&height)
    {
        return None;
    }
    let count = (width * height) as usize;
    if count > game::MAX_CELLS {
        return None;
    }
    let codes = f.input("gids").ok()?;
    Some(TileLayer {
        width,
        height,
        gids: game::decode_gids(codes.text()?, count)?,
        visible: f.input("visible").ok()?.truthy(),
        collides: f.find("collides").ok()?.is_none() || f.input("collides").ok()?.truthy(),
        opacity: f.input("opacity").ok()?.double()?.clamp(0., 1.) as f32,
        name: f.input("name").ok()?.text()?.to_owned(),
        ..TileLayer::default()
    })
}

#[derive(Clone, Default)]
pub(crate) struct GameQueries {
    world: Option<(super::InstanceId, [f64; 2])>,
    maps: Vec<Arc<Mutex<Tiles>>>,
    origins: Vec<(super::InstanceId, [f64; 2])>,
    colliders: Vec<MapSource>,
    paths: Option<Arc<Mutex<loom_scene_2d::Paths>>>,
    pub(super) clips: super::sprite::Plays,
    heroes: Vec<(u32, i32)>,
    pub(super) simulations: std::sync::Weak<std::sync::Mutex<super::physics::Simulations>>,
}

impl GameQueries {
    pub(crate) fn needed(document: &crate::document::Document<'_>) -> bool {
        use crate::display::effects::key;
        document.tree.properties.iter().any(|p| matches!(p.key, key::GAME | key::PHYSICS))
    }

    pub(super) fn clear(&mut self) {
        self.clips.begin();
        self.world = None;
        self.heroes.clear();
        self.maps.clear();
        self.origins.clear();
        self.colliders.clear();
    }

    pub(super) fn attach_physics(
        &mut self,
        simulations: &std::sync::Arc<std::sync::Mutex<super::physics::Simulations>>,
    ) {
        self.simulations = std::sync::Arc::downgrade(simulations);
        if self.world.is_some() && let Ok(mut sims) = simulations.lock() {
            sims.sync_maps(&self.colliders);
        }
    }

    pub(super) fn begin(&mut self, id: super::InstanceId, frame: Frame) {
        if self.world.is_none() {
            self.world = Some((id, [frame.x, frame.y]));
        } else if self.origins.len() < 15 {
            self.origins.push((id, [frame.x, frame.y]));
        }
    }

    pub(super) fn add(
        &mut self,
        id: super::InstanceId,
        frame: Frame,
        offset: [f64; 2],
        art: &Arc<GameArt>,
        map: super::InstanceId,
        pictures: &mut pictures::Pictures,
        turn: u64,
    ) {
        let Some((world, origin)) = self.world else { return };
        let [x, y] = if world == id {
            origin
        } else if let Some((_, p)) = self.origins.iter().find(|(w, _)| *w == id) {
            *p
        } else {
            return;
        };
        let origin = [frame.x - x + offset[0], frame.y - y + offset[1]];
        let options = Options {
            origin,
            scale: art.scale,
            collide: art.material.collide,
            friction: art.material.friction,
            ..Default::default()
        };
        if let Some(tiles) = pictures.tiles(map, art, options, turn) {
            if world == id {
                self.paths.get_or_insert_with(Default::default);
                self.maps.push(tiles.clone());
            }
            if art.material.collide {
                self.colliders.push(MapSource { world: id, tiles, material: art.material.clone() });
            }
        }
    }

    pub(super) fn controller(&mut self, world: super::InstanceId, name: u32, body: i32) {
        if self.world.is_some_and(|(id, _)| id == world) {
            self.heroes.push((name, body));
        }
    }

    pub(crate) fn query(&self, name: &str, args: &[Value], trust: crate::model::Trust, call: &mut crate::host::LibraryCall<'_, '_>) -> crate::values::Result<()> {
        use crate::session::Input;
        let values = call.values();
        if matches!(
            name,
            "p2d.time" | "p2d.camera" | "p2d.body" | "p2d.raycast" | "p2d.pointQuery" | "p2d.regionQuery" | "p2d.shapeCast" | "p2d.boxCast"
        ) {
            if let Some(sims) = self.simulations.upgrade()
                && let Ok(mut sims) = sims.lock()
                && sims.has_worlds()
            {
                return sims.query(name, args, call);
            }
            return Ok(());
        }
        if self.world.is_none() {
            return Ok(());
        }
        if name == "p2d.path" {
            return self.path(args, trust, call);
        }
        if name == "p2d.objects" {
            return self.map_objects(args, call);
        }
        if name == "p2d.controller" {
            let Some(Value::String(id)) = args.first() else { return call.answer(Input::Null) };
            let label = crate::layout::page::label(values.string(*id)?);
            let Some((world, _)) = self.world else { return call.answer(Input::Null) };
            let Some(&(_, body)) = self.heroes.iter().find(|(n, _)| Some(*n) == label) else {
                return call.answer(Input::Null);
            };
            let Some(h) = self.simulations.upgrade().and_then(|s| s.lock().ok()?.controller_record(world, body)) else {
                return call.answer(Input::Null);
            };
            return call.answer(Input::Record(&[
                ("x", Input::Double(h.position[0])),
                ("y", Input::Double(h.position[1])),
                ("vx", Input::Double(h.velocity[0])),
                ("vy", Input::Double(h.velocity[1])),
                ("grounded", Input::Bool(h.grounded)),
                ("state", Input::Text(h.state)),
                ("facing", Input::Int(h.facing.into())),
                ("wall", Input::Int(h.wall)),
                ("coyote", Input::Double(h.coyote)),
            ]));
        }
        let coord = |index| args.get(index).and_then(|&v| values.double(v)).unwrap_or(f64::NAN);
        let layer = match args.get(2) {
            Some(Value::String(id)) => Some(values.string(*id)?),
            _ => None,
        };
        call.answer(Input::Int(self.tile([coord(0), coord(1)], layer).unwrap_or(0).into()))
    }

    pub(crate) fn perform(&self, name: &str, args: &[Value], values: crate::values::Values<'_>) {
        if let Some(sims) = self.simulations.upgrade()
            && let Ok(mut sims) = sims.lock()
        {
            if name == "p2d.play" {
                sims.changed |= self.clips.play(args, values);
            } else if name == "p2d.setTile" {
                let [x, y, gid, extra @ ..] = args else { return };
                let (Some(x), Some(y), Some(gid)) = (values.double(*x), values.double(*y), values.integer(*gid).and_then(|n| u32::try_from(n).ok())) else { return };
                let layer = match extra {
                    [Value::String(id)] => values.string(*id).ok(),
                    [] => None,
                    _ => return,
                };
                for shared in &self.maps {
                    if let Ok(mut tiles) = shared.lock() && tiles.tile([x, y], layer).is_some() {
                        if tiles.edit([x, y], layer, gid) {
                            sims.changed = true;
                            if let Some(src) = self.colliders.iter().find(|s| Arc::ptr_eq(&s.tiles, shared)) {
                                sims.edit_map(src, &mut tiles);
                            }
                        }
                        break;
                    }
                }
            } else {
                sims.perform(name, args, values);
                sims.changed = true;
            }
        }
    }

    fn tile(&self, point: [f64; 2], layer: Option<&str>) -> Option<u32> {
        self.world?;
        Some(self.maps.iter().find_map(|map| map.lock().ok()?.tile(point, layer)).unwrap_or(0))
    }
}

impl GameArt {
    pub(in crate::display) fn read(f: &Fields<'_>) -> Option<Self> {
        if f.input("kind").ok()?.text()? != "tilemap" {
            return None;
        }
        let scale = f.input("scale").ok()?.double().unwrap_or(1.) as f32;
        if !(scale > 0. && scale <= 64.) {
            return None;
        }
        let fields = record(f, f.find("map").ok()??);
        let mut map = Tilemap {
            width: integer(&fields, "w")?,
            height: integer(&fields, "h")?,
            tile_width: integer(&fields, "tw")?,
            tile_height: integer(&fields, "th")?,
            objects: queries::objects(&fields)?,
            ..Tilemap::default()
        };
        Layout::new(&map, [0.; 2], scale)?;
        let sets = fields.list("tilesets").ok()??;
        let layers = fields.list("layers").ok()??;
        if sets.len() > game::MAX_TILESETS || layers.len() > game::MAX_LAYERS {
            return None;
        }
        if map.tile_width.max(map.tile_height)
            > loom_scene_2d::MAX_IMAGE_SIDE / loom_scene_2d::CHUNK
        {
            return None;
        }
        let mut atlases = Vec::new();
        for &value in sets {
            let fields = record(f, value);
            map.tilesets.push(tileset(&fields)?);
            atlases.push(image(&fields));
        }
        let mut remaining = game::MAX_CELLS;
        for &value in layers {
            let layer = layer(&record(f, value))?;
            remaining = remaining.checked_sub(layer.gids.len())?;
            map.layers.push(layer);
        }
        let draw = match f.list("draw").ok()? {
            Some(names) => Some(
                names
                    .iter()
                    .filter_map(|name| match *name {
                        Value::String(id) => f.values.string(id).ok().map(str::to_owned),
                        _ => None,
                    })
                    .collect(),
            ),
            None => None,
        };
        Some(Self {
            material: Material::read(f)?,
            map,
            atlases,
            scale,
            draw,
        })
    }

    pub(super) fn draw(self: &Arc<Self>, frame: Frame, clip: Frame, grid: Grid, pen: &mut Pen<'_>, id: super::InstanceId, capture: bool) {
        let Some(layout) = Layout::new(&self.map, [frame.x, frame.y], self.scale) else {
            return;
        };
        let Some([l, t, r, b]) = layout.chunks([clip.x, clip.y, clip.width, clip.height]) else {
            return;
        };
        let turn = pen.into.turn;
        let cache = &mut pen.into.game_pictures;
        let Some(tiles) = cache.active(id, turn).or_else(|| cache.tiles(id, self, Options { scale: self.scale, ..Default::default() }, turn)) else { return };
        let Ok(tiles) = tiles.lock() else { return };
        let picture = Picture {
            map: tiles.map(),
            atlases: &self.atlases,
            draw: self.draw.as_ref(),
        };
        let Some([w, h]) = picture.chunk_size() else {
            return;
        };
        let scale = grid.density();
        if !(scale > 0. && scale.is_finite()) {
            return;
        }
        let [cw, ch] = layout.chunk_size();
        let transform = picture_transform(pen);
        let cols = cuts(cw * scale * transform.map_or(1., |t| t.a), w);
        let rows = cuts(ch * scale * transform.map_or(1., |t| t.d), h);
        let mut batch = pictures::Batch {
            source: picture, map: id, tiles: &tiles, scale, transform, turn, capture,
            pictures: &mut pen.into.game_pictures, shown: Vec::new(), pending: Vec::new(),
            eager: ((r - l + 1) * (b - t + 1)) as usize <= 2 * loom_scene_2d::CHUNK_DRAWS_PER_FRAME,
            limit: loom_scene_2d::CHUNK_DRAWS_PER_FRAME,
        };
        for y in t..=b {
            for x in l..=r {
                let index = y as usize * layout.columns() + x as usize;
                let [ox, oy, ..] = layout.chunk_frame(x as usize, y as usize);
                for (top, bottom) in parts(ch, frame.y + oy, clip.y, clip.height, h, rows) {
                    for (left, right) in parts(cw, frame.x + ox, clip.x, clip.width, w, cols) {
                        let part = game::Frame {
                            x: left,
                            y: top,
                            width: right - left,
                            height: bottom - top,
                        };
                        let area = Frame {
                            x: frame.x + ox + left as f64 * cw / w as f64,
                            y: frame.y + oy + top as f64 * ch / h as f64,
                            width: part.width as f64 * cw / w as f64,
                            height: part.height as f64 * ch / h as f64,
                        };
                        batch.add(index, part, area);
                    }
                }
            }
        }
        let shown = batch.finish();
        pictures::submit(shown, pen);
    }
}

fn cuts(side: f64, texels: i64) -> i64 {
    ((side / 1024.).ceil() as i64).clamp(1, texels)
}

fn parts(
    side: f64,
    origin: f64,
    start: f64,
    length: f64,
    texels: i64,
    count: i64,
) -> impl Iterator<Item = (i64, i64)> {
    (0..count)
        .map(move |i| (i * texels / count, (i + 1) * texels / count))
        .filter(move |&(a, b)| {
            origin + b as f64 * side / texels as f64 > start
                && origin + a as f64 * side / (texels as f64) < start + length
        })
}

fn picture_transform(pen: &Pen<'_>) -> Option<Affine> {
    let mut transform = None;
    for &at in &pen.into.open {
        if let Some(Step::Group { effect: Effect::Transform(t), .. }) =
            pen.into.commands.get(at as usize).map(|cmd| cmd.step)
        {
            if t.b != 0. || t.c != 0. || t.a <= 0. || t.d <= 0. { return None; }
            transform = Some(transform.map_or(t, |outer| t.then(outer)));
        }
    }
    transform
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::pictures::place;
    use crate::display::Scene;

    #[test]
    fn tile_crops_respect_the_layout_of_each_tileset() {
        let mut tiles = Tileset { tile_width: 8, tile_height: 8, columns: 2, tile_count: 2, ..Default::default() };
        let crop = |set: &Tileset| loom_scene_2d::unit_rect(set.source_rect(1), 16, 8);
        assert_eq!(crop(&tiles), Some([0.5, 0., 0.5, 1.]));
        tiles.tile_width = 4;
        assert_eq!(crop(&tiles), Some([0.25, 0., 0.25, 1.]));
        tiles.spacing = 12;
        assert_eq!(crop(&tiles), None);
        tiles.spacing = 0;
        tiles.tile_count = 1;
        assert_eq!(crop(&tiles), None);
    }

    #[test]
    fn game_queries_follow_the_first_world_and_mask_flip_bits() {
        let layer = |name: &str, collides, gid| TileLayer {
            name: name.into(),
            width: 1,
            height: 1,
            gids: vec![gid],
            collides,
            ..Default::default()
        };
        let art = Arc::new(GameArt {
            map: Tilemap {
                width: 1,
                height: 1,
                tile_width: 8,
                tile_height: 4,
                layers: vec![layer("sky", false, 2), layer("ground", true, 0xe0000007)],
                ..Default::default()
            },
            atlases: vec![],
            material: Material::default(),
            scale: 2.,
            draw: None,
        });
        let mut queries = GameQueries::default();
        let frame = Frame { x: 40., y: 20., width: 16., height: 8. };
        let world = crate::identity::InstanceId(1);
        queries.begin(world, frame);
        let mut pictures = pictures::Pictures::default();
        queries.add(crate::identity::InstanceId(2), frame, [0.; 2], &art, world, &mut pictures, 1);
        queries.add(world, frame, [3., 1.], &art, world, &mut pictures, 1);
        assert_eq!(queries.tile([0., 0.], None), Some(0));
        assert_eq!(queries.tile([3., 1.], None), Some(7));
        assert_eq!(queries.tile([18., 8.], Some("sky")), Some(2));
        assert_eq!(queries.tile([19., 8.], None), Some(0));
        assert_eq!(queries.tile([3., 1.], Some("missing")), Some(0));
        assert_eq!(queries.tile([f64::NAN, f64::INFINITY], None), Some(0));
        queries.clear();
        assert_eq!(queries.tile([3., 1.], None), None);
    }

    #[test]
    fn tile_parts_cover_whole_texels_and_skip_hidden_chunks() {
        assert_eq!(cuts(1024., 128), 1);
        assert_eq!(cuts(1024.01, 128), 2);
        assert_eq!(cuts(f64::MAX, 3), 3);
        assert_eq!(
            parts(1600., 0., 0., 1600., 15, 2).collect::<Vec<_>>(),
            [(0, 7), (7, 15)]
        );
        assert_eq!(
            parts(1600., 0., 800., 800., 16, 2).collect::<Vec<_>>(),
            [(8, 16)]
        );
    }

    #[test]
    fn pixel_art_is_sampled_at_camera_zoom_before_rounding_its_origin() {
        let mut scene = Scene::default();
        let mut pen = Pen { element: 0, instance: 0, unseen: false, into: &mut scene };
        let t = Affine::scaled(1.25, 1.25).then(Affine::moved(-4., -39.5));
        pen.open(Effect::Transform(t));
        let frame = Frame { x: 16., y: 158., width: 8., height: 4. };
        place(frame, 2., &mut pen, |size| {
            assert_eq!(size, [20, 10]);
            Atlas::new(size, [9, 41, 75, 127].repeat(200))
        });
        pen.close(0);
        let expected = Frame { x: 16., y: 158., width: 10., height: 5. };
        assert!(matches!(scene.commands[1].step, Step::Pixels { frame, .. } if t.bounds(frame) == expected));
    }

    #[test]
    fn pixel_art_keeps_alpha_and_orders_blue_before_red() {
        let mut scene = Scene::default();
        let mut pen = Pen {
            unseen: false,
            element: 0,
            instance: 0,
            into: &mut scene,
        };
        let frame = Frame {
            x: 1.25,
            y: 0.,
            width: 1.,
            height: 1.,
        };
        place(frame, 2., &mut pen, |size| {
            assert_eq!(size, [2, 2]);
            Atlas::new(size, [9, 41, 75, 127].repeat(4))
        });
        assert_eq!(scene.pixels[0].bgra, [75, 41, 9, 127].repeat(4));
        assert!(matches!(scene.commands[0].step,Step::Pixels{frame,..} if frame.x==1.5));
    }
}
