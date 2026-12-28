#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_scene_2d::{
    game::{Collision, FLIP_HORIZONTAL, TileInfo, TileLayer, Tilemap, Tileset},
    *,
};

#[derive(Default)]
struct World {
    bodies: Vec<[f32; 2]>,
    shapes: Vec<(i32, Shape)>,
    destroyed: Vec<i32>,
    wakes: usize,
}
impl Physics for World {
    fn create_static(&mut self, position: [f32; 2], _: &Options) -> Option<i32> {
        self.bodies.push(position);
        Some(self.bodies.len() as i32 - 1)
    }
    fn shape(&mut self, id: i32, s: Shape) {
        self.shapes.push((id, s))
    }
    fn destroy(&mut self, id: i32) {
        self.destroyed.push(id)
    }
    fn wake_movers(&mut self) {
        self.wakes += 1
    }
}
fn board(w: i64, h: i64, tile: i64) -> Tilemap {
    let mut set = Tileset {
        tile_width: tile,
        tile_height: tile,
        columns: 3,
        tile_count: 3,
        ..Default::default()
    };
    for (id, collision) in [Collision::Solid, Collision::OneWay, Collision::SlopeRight]
        .into_iter()
        .enumerate()
    {
        set.tiles.insert(
            id as u32,
            TileInfo {
                collision,
                ..Default::default()
            },
        );
    }
    Tilemap {
        width: w,
        height: h,
        tile_width: tile,
        tile_height: tile,
        tilesets: vec![set],
        layers: vec![TileLayer {
            width: w,
            height: h,
            gids: vec![0; (w * h) as usize],
            ..Default::default()
        }],
        ..Default::default()
    }
}
fn tiles(map: Tilemap) -> Tiles {
    Tiles::new(map, Options::default(), false).unwrap()
}
#[test]
fn testOnlyTheChunksUnderTheCameraAreShown() {
    let mut m = tiles(board(80, 60, 2));
    m.configure(Options {
        scale: 4.,
        ..Default::default()
    });
    for (x, expected) in [(0., vec![0]), (300., vec![1, 2, 3]), (5000., vec![])] {
        m.cull([x - 50., -50., 100., 100.], Trust::App);
        assert_eq!(
            m.visible().iter().map(|c| c.index).collect::<Vec<_>>(),
            expected
        );
    }
}
#[test]
fn testStillWorldDrawsEveryVisibleTilemapChunkWithoutStepping() {
    let mut m = tiles(board(80, 60, 2));
    let view = [0., 0., 640., 480.];
    let mut drawn = 0;
    for pass in 0..4 {
        let draws = m
            .cull(view, Trust::App)
            .iter()
            .filter(|a| matches!(a, Action::Draw(_)))
            .count();
        assert_eq!(m.cached(), 20);
        assert!(draws <= 6);
        drawn += draws;
        assert_eq!(m.pending(), pass < 3);
    }
    assert_eq!(drawn, 20);
    assert!(m.cull(view, Trust::App).is_empty());
    m.invalidate_images();
    assert_eq!(m.cull(view, Trust::App).len(), 6);
}
#[test]
fn testPausedWorldDrawsTheTilemapChunksUnderItsCamera() {
    let mut m = tiles(board(80, 60, 2));
    assert!(
        m.cull([152., 112., 8., 8.], Trust::App)
            .iter()
            .any(|a| matches!(a,Action::Draw(c) if c.index==19))
    );
}
#[test]
fn testUntrustedTilemapBudgetsAndNoPerFrameGrowth() {
    let mut m = tiles(board(256, 64, 8));
    for k in 0..400 {
        m.cull([(k * 5) as f64, 0., 240., 512.], Trust::Untrusted);
        assert!(m.cached() <= 48);
    }
    assert!(m.cached() > 0);
}
#[test]
fn testTileEditsRefreshAlreadyComputedPaths() {
    let mut maps = [tiles(board(3, 1, 8))];
    let mut paths = Paths::default();
    let path = |m: &mut [Tiles], p: &mut Paths| {
        p.path(m, [4., 4.], [20., 4.], true, Trust::Untrusted)
            .map(<[_]>::to_vec)
    };
    let original = path(&mut maps, &mut paths).unwrap();
    assert!(maps[0].edit([12., 4.], None, 1));
    assert_eq!(maps[0].tile([12., 4.], None), Some(1));
    assert_eq!(path(&mut maps, &mut paths), None);
    assert!(maps[0].edit([12., 4.], None, 0));
    assert_eq!(path(&mut maps, &mut paths), Some(original));
}
#[test]
fn testTileEditsRefreshPathsAcrossCollidingLayers() {
    let mut m = board(4, 1, 8);
    m.layers[0].name = "floor".into();
    m.layers[0].gids = vec![0, 1, FLIP_HORIZONTAL | 3, 0];
    m.layers.push(TileLayer {
        name: "walls".into(),
        width: 2,
        height: 1,
        gids: vec![0, 1],
        ..Default::default()
    });
    m.layers.push(TileLayer {
        name: "paint".into(),
        width: 4,
        height: 1,
        gids: vec![0; 4],
        collides: false,
        ..Default::default()
    });
    let mut maps = [tiles(m)];
    let mut paths = Paths::default();
    let mut path = |maps: &mut [Tiles]| {
        paths
            .path(maps, [4., 4.], [28., 4.], true, Trust::App)
            .map(<[_]>::to_vec)
    };
    assert_eq!(path(&mut maps), None);
    for (layer, gid) in [("floor", 2), ("walls", 0)] {
        maps[0].edit([12., 4.], Some(layer), gid);
        assert_eq!(path(&mut maps), None);
    }
    maps[0].edit([20., 4.], Some("floor"), 0);
    let open = path(&mut maps).unwrap();
    maps[0].edit([12., 4.], Some("paint"), 1);
    assert_eq!(path(&mut maps).as_ref(), Some(&open));
    maps[0].edit([12., 4.], Some("floor"), 3);
    assert_eq!(path(&mut maps), None);
    maps[0].edit([12., 4.], Some("floor"), 0);
    assert_eq!(path(&mut maps), Some(open));
}
#[test]
fn testTilemapCollidersFollowAChangedPhysicsScale() {
    let mut m = tiles(board(32, 1, 8));
    let mut w = World::default();
    for x in [0., 160.] {
        m.edit([x, 0.], None, 1);
    }
    m.rebuild(10., &mut w);
    m.rebuild(10., &mut w);
    assert_eq!(w.wakes, 1);
    assert_eq!(w.shapes.len(), 2);
    m.edit([0., 0.], None, 2);
    m.rebuild(10., &mut w);
    assert_eq!(w.destroyed, [0]);
    m.rebuild(20., &mut w);
    assert_eq!(w.destroyed, [0, 2, 1]);
    assert!(matches!(
        w.shapes[3].1,
        Shape::Box {
            one_way: true,
            half: [0.2, 0.05],
            ..
        }
    ));
    m.release(&mut w);
    assert_eq!(w.destroyed.len(), 5);
}
#[test]
fn testRemovingATilemapKeepsTriggerNamesOfLaterTilemaps() {
    let mut w = World::default();
    let mut maps = Vec::new();
    for name in ["first", "spikes"] {
        let mut m = board(1, 1, 16);
        m.tilesets[0].tiles.get_mut(&0).unwrap().trigger = Some(name.into());
        m.layers[0].gids[0] = 1;
        let mut t = tiles(m);
        t.rebuild(10., &mut w);
        maps.push(t);
    }
    maps.remove(0).release(&mut w);
    assert_eq!(maps[0].trigger(1, 1), Some("spikes"));
}
#[test]
fn damagedAndBudgetedMaps() {
    assert!(Tiles::new(board(1, 1, 1), Options::default(), true).is_none());
    for x in [1.1e7, f64::NAN, f64::INFINITY] {
        assert!(
            Tiles::new(
                board(1, 1, 1),
                Options {
                    origin: [x, 0.],
                    ..Default::default()
                },
                false
            )
            .is_none()
        );
    }
    let mut m = board(1, 1, 1);
    m.width = i64::MAX;
    assert!(Tiles::new(m, Options::default(), false).is_none());
}

fn inputs() -> FrameInput {
    FrameInput {
        size: [100.; 2],
        world_size: None,
        device_scale: 2.,
        physics_scale: 10.,
        target: None,
        velocity: [0.; 2],
        gravity: [0., 300.],
        bounds: false,
        paused: false,
        dt: 1. / 120.,
        alpha: 1.,
        trust: Trust::Untrusted,
        seed: 1,
        particle_budget: Some(5),
        other_particles: 0,
        sprite_events: true,
        sprite_ends: true,
    }
}
#[test]
fn testParticleBudgetIsSharedAcrossContainers() {
    let mut scenes = [Scene::default(), Scene::default()];
    let mut input = inputs();
    let mut w = World::default();
    for scene in &mut scenes {
        let s = scene.frame(&[Command::Confetti(5)], &input, &mut w);
        input.other_particles += s.particles.len();
    }
    assert_eq!(scenes.len(), 2);
    assert_eq!(
        scenes
            .iter()
            .map(|s| s.particles.items().len())
            .sum::<usize>(),
        5
    );
}
#[test]
fn frameBatchesEditsAndRetainsStableMapIndices() {
    let mut scene = Scene::default();
    let mut world = World::default();
    let input = inputs();
    let a = scene.add_map(tiles(board(17, 1, 8)));
    let b = scene.add_map(tiles(board(17, 1, 8)));
    let s = scene.frame(
        &[
            Command::Tile {
                map: b,
                point: [12., 4.],
                layer: None,
                gid: 1,
            },
            Command::Burst {
                at: [2., 3.],
                count: 6,
                power: 900.,
                palette: &[],
            },
        ],
        &input,
        &mut world,
    );
    assert_eq!(
        s.tiles
            .iter()
            .filter(|a| matches!(a.1, Action::Draw(_)))
            .count(),
        4
    );
    assert_eq!(s.particles.len(), 5);
    scene.remove_map(a, &mut world);
    assert_eq!(scene.map(b).unwrap().tile([12., 4.], None), Some(1));
    assert!(scene.map(a).is_none());
    assert!(scene.frame(&[], &input, &mut world).tiles.is_empty());
}
#[test]
fn totalLayerCellsAreBoundedAcrossLayers() {
    let mut map = board(1024, 1024, 1);
    map.layers.push(TileLayer {
        width: 1,
        height: 1,
        gids: vec![1],
        ..Default::default()
    });
    assert!(Tiles::new(map, Options::default(), false).is_none());
}

#[test]
fn testTriggerIdsFollowFirstUseAcrossEditsAndScaleChanges() {
    let mut m = board(10, 1, 8);
    let set = &mut m.tilesets[0];
    set.tile_count = 10;
    set.columns = 10;
    let names = ["Café", "door", "Cafe\u{301}", "a", "b", "c", "d", "e", "f", "gate"];
    for (id, name) in names.into_iter().enumerate() {
        set.tiles.insert(id as u32, TileInfo { trigger: Some(name.into()), ..Default::default() });
    }
    m.layers[0].gids = vec![2, 1, 2, 4, 5, 6, 7, 8, 9, 10];
    let mut map = tiles(m);
    let mut world = World::default();
    map.rebuild(10., &mut world);
    assert!(map.edit([4., 4.], None, 3));
    map.rebuild(20., &mut world);
    assert_eq!(map.triggers().len(), 9);
    assert_eq!(map.trigger(1, 1), Some("door"));
    assert_eq!(map.trigger(1, 2), Some("Café"));
    assert_eq!(map.trigger(1, 9), Some("gate"));
    assert!(world.shapes.iter().any(|(body, shape)| {
        *body == 1 && matches!(shape, Shape::Box { trigger: Some(2), .. })
    }));
}
