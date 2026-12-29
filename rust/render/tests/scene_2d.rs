#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    page::{Page, Surface},
    session::{Event, Input},
};

struct Host;
impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        panic!()
    }
    fn image(&mut self, _: &str) -> Size {
        panic!()
    }
}

fn compile(source: &str) -> Vec<u8> {
    loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap()
}

#[test]
fn tile_edits_invalidate_paths_in_the_map_shown_by_the_page() {
    let source = r##"
import p2d
pixels atlas(palette: ["x": "#0077ee"], size: [1, 1], data: "x")
tilemap corridor(tileset: "atlas", tile: 1, legend: ["#": 0], collision: ["#": .solid], markers: ["@": "spawn"], data: "@..")
state route = []
state spawned = 0
state cameraWidth = 0
on read() {
    route = p2d.path(4, 4, 20, 4)
    spawned = count(p2d.objects("spawn"))
    cameraWidth = p2d.camera().w
}
on paint(gid) { p2d.setTile(12, 4, gid) }
Physics(bounds: false, camera: .fixed(at: [12, 4])) {
    Tilemap("corridor", scale: 8)
}.frame(width: 24, height: 8)
"##;
    let bytes = compile(source);
    let mut surface = Surface {
        viewport: Size {
            width: 24.,
            height: 8.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    for gid in [0, 1, 0] {
        surface.now += 1. / 60.;
        page.step(
            &[Event::Handler("paint", &[Input::Int(gid)])],
            &[],
            surface,
            &mut Host,
        )
        .unwrap();
        let s = page
            .step(&[Event::Handler("read", &[])], &[], surface, &mut Host)
            .unwrap();
        let values = s.session.values();
        let slots = s.session.state();
        assert_eq!(values.integer(slots[1]), Some(1));
        assert_eq!(values.double(slots[2]), Some(24.));
        if gid == 1 {
            assert_eq!(slots[0], loom_runtime::model::Value::Null);
        } else {
            let loom_runtime::model::Value::List(route) = slots[0] else {
                panic!()
            };
            let points = values.list(route).unwrap();
            assert_eq!(points.len(), 2);
            for (&point, x) in points.iter().zip([4., 20.]) {
                let loom_runtime::model::Value::List(pair) = point else {
                    panic!()
                };
                let coords = values.list(pair).unwrap();
                assert_eq!(coords.len(), 2);
                assert_eq!(values.double(coords[0]), Some(x));
                assert_eq!(values.double(coords[1]), Some(4.));
            }
        }
    }
}

#[test]
fn unrelated_frames_do_not_step_a_sleeping_scene_and_an_impulse_wakes_it() {
    let bytes = compile(
        r#"
import p2d
state sleeps = 0
on settle() { sleeps += 1 }
on launch() { p2d.push("ball", 0, -200) }
Physics(gravity: [0, 900]) {
    Rect().frame(width: 10, height: 10).body(.dynamic).id("ball")
}.frame(width: 192, height: 160)
"#,
    );
    let mut surface = Surface {
        viewport: Size {
            width: 192.,
            height: 160.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let mut at_rest = None;
    for i in 1..=300 {
        surface.now = i as f64 / 60.;
        let reply = page.step(&[], &[], surface, &mut Host).unwrap();
        let (_, _, steps, updates, _, running) =
            reply.display.drawing().unwrap().physics_stats().unwrap();
        if !reply.moves_on {
            assert!(!running);
            assert_eq!(
                reply.session.values().integer(reply.session.state()[0]),
                Some(1)
            );
            assert_eq!(*at_rest.get_or_insert((steps, updates)), (steps, updates));
        }
    }
    let (steps, _) = at_rest.unwrap();
    surface.now += 1. / 60.;
    page.step(&[Event::Handler("launch", &[])], &[], surface, &mut Host)
        .unwrap();
    surface.now += 1. / 60.;
    let reply = page.step(&[], &[], surface, &mut Host).unwrap();
    let (_, _, next, _, _, running) = reply.display.drawing().unwrap().physics_stats().unwrap();
    assert!(running && reply.moves_on);
    assert!((1..=4).contains(&(next - steps)));
}

fn surface(width: f64, height: f64) -> Surface {
    Surface {
        viewport: Size { width, height },
        ..Default::default()
    }
}

#[test]
fn page_chunks_show_normal_and_flipped_tiles_and_clip_the_edge() {
    let mut gids = [0_u32; 34];
    gids[0] = 1;
    gids[33] = 1 | (1 << 30);
    let bytes = compile(&format!(
        r##"
import p2d
pixels bands(palette: ["r": "#ff0000", "b": "#0000ff"], size: [4, 4], data: "rrrr rrrr bbbb bbbb")
tilemap board(tiled: """
{{"width":17,"height":2,"tilewidth":4,"tileheight":4,"orientation":"orthogonal",
 "tilesets":[{{"firstgid":1,"image":"bands","imagewidth":4,"imageheight":4,"tilewidth":4,"tileheight":4,"columns":1,"tilecount":1}}],
 "layers":[{{"type":"tilelayer","name":"ground","width":17,"height":2,"data":{gids:?}}}]}}
""")
Physics(bounds: false) {{ Tilemap("board", collide: false) }}.frame(width: 68, height: 8)
"##
    ));
    let s = surface(72., 8.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let reply = page.step(&[], &[], s, &mut Host).unwrap();
    let scene = reply.display.drawing().unwrap();
    assert_eq!(scene.game_picture_stats(), (2, 2, false));
    let drawing = loom_render::scene_drawing::SceneDrawing::new(
        scene,
        loom_render::Frame {
            x: 0.,
            y: 0.,
            width: 72.,
            height: 8.,
        },
        &(),
        reply.display,
    )
    .unwrap();
    let picture = loom_render::software::paint(
        loom_render::list::Surface {
            width: 72.,
            height: 8.,
            scale: 1.,
            effects: true,
        },
        drawing.list(),
        &drawing.content,
    )
    .unwrap();
    let pixel = |x: usize, y: usize| {
        let i = (y * 72 + x) * 4;
        &picture.bgra()[i..i + 4]
    };
    let red = [0, 0, 255, 255];
    let blue = [255, 0, 0, 255];
    assert_eq!(pixel(1, 0), red);
    assert_eq!(pixel(1, 3), blue);
    assert_eq!(pixel(65, 4), blue);
    assert_eq!(pixel(65, 7), red);
    assert_eq!(pixel(68, 7), [0; 4]);
}

fn board(width: usize, height: usize, options: &str, content: &str) -> Vec<u8> {
    let mut rows = vec!["#".repeat(80); 60];
    if width == 100 {
        for row in &mut rows[..48] {
            *row = ".".repeat(80);
        }
        for row in &mut rows[48..] {
            row.replace_range(..64, &".".repeat(64));
        }
    }
    let rows = rows.join("\n");
    compile(&format!(
        r##"
import p2d
pixels tiles(palette: ["r": "#ff0000"], size: [8,8], data: "rrrrrrrr rrrrrrrr rrrrrrrr rrrrrrrr rrrrrrrr rrrrrrrr rrrrrrrr rrrrrrrr")
tilemap board(tileset: "tiles", tile: 8, legend: ["#": 0], data: """
{rows}
""")
Physics({options}) {{ Tilemap("board") {content} }}.frame(width: {width}, height: {height})
"##
    ))
}

#[test]
fn still_pages_finish_all_twenty_visible_chunks_without_physics_steps() {
    for options in ["paused: true, bounds: false", "bounds: false"] {
        let bytes = board(640, 480, options, "");
        let mut s = surface(640., 480.);
        s.renders_frames = true;
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
        let mut drawn = 0;
        for i in 0..=3 {
            s.now = i as f64 / 60.;
            if i != 0 {
                page.step(&[], &[], s, &mut Host).unwrap();
            }
            let reply = page.snapshot().unwrap();
            let scene = reply.display.drawing().unwrap();
            let (count, next, pending) = scene.game_picture_stats();
            assert_eq!(count, 20);
            assert!(next - drawn <= 6, "frame {i} drew {next} after {drawn}");
            assert_eq!(pending, next < 20);
            assert_eq!(scene.physics_stats().unwrap().2, 0);
            if i == 3 {
                assert_eq!(next, 20);
                assert_eq!(scene.pixels.len(), 20);
                assert!(!reply.moves_on);
                assert!(scene.next_wake().is_none());
            }
            drawn = next;
        }
    }
}

#[test]
fn a_paused_camera_can_see_the_last_chunk() {
    let bytes = board(
        100,
        100,
        "paused: true, bounds: false, camera: .fixed(at: [600, 440])",
        "",
    );
    let s = surface(100., 100.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let reply = page.step(&[], &[], s, &mut Host).unwrap();
    let scene = reply.display.drawing().unwrap();
    assert_eq!(scene.physics_stats().unwrap().2, 0);
    assert!(!scene.pixels.is_empty());
    assert!(
        scene
            .pixels
            .iter()
            .any(|p| p.bgra.chunks_exact(4).any(|c| c == [0, 0, 255, 255]))
    );
}

#[test]
fn an_untrusted_camera_does_not_keep_a_new_raster_for_each_step() {
    let rows = (0..64)
        .map(|i| {
            if i % 7 == 0 {
                "#".repeat(256)
            } else {
                ".".repeat(256)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let bytes = compile(&format!(
        r##"
import p2d
pixels t(palette: ["a": "#ff0000"], size: [8, 8], data: "aaaaaaaa aaaaaaaa aaaaaaaa aaaaaaaa aaaaaaaa aaaaaaaa aaaaaaaa aaaaaaaa")
tilemap big(tileset: "t", tile: 8, legend: ["#": 0], collision: ["#": .solid], data: """
{rows}
""")
on place(x) {{ p2d.place("hero", x, 60) }}
Physics(bounds: false, camera: .follow("hero", smoothing: 0)) {{
    Tilemap("big")
    Rectangle().frame(width: 8, height: 8).offset(x: 4, y: 20).body(.kinematic).id("hero")
}}.frame(width: 200, height: 100)
"##
    ));
    let mut s = surface(320., 160.);
    let mut page = Page::open_bytes(&bytes, Trust::Untrusted, &[], &[], s, &mut Host).unwrap();
    for k in 0..400 {
        s.now += 1. / 60.;
        let reply = page
            .step(
                &[Event::Handler("place", &[Input::Int(5 * k)])],
                &[],
                s,
                &mut Host,
            )
            .unwrap();
        let (count, _, _) = reply.display.drawing().unwrap().game_picture_stats();
        assert!((1..=48).contains(&count), "frame {k} kept {count} pictures");
    }
}

#[test]
fn playing_and_restarting_a_clip_drives_the_page_sprite() {
    let bytes = compile(
        r##"
import p2d
pixels art(palette: ["r": "#ff0000","b": "#0000ff"], size: [2,1], data: "rb")
spritesheet hero(image: "art", frame: 1, clips: [
    "idle": ["frames": [0], "fps": 0],
    "run": ["frames": [1, 0], "fps": 10, "events": ["0": "start"]]
])
state starts = 0
on spriteEvent(name, id, clip) { if name == "start" && id == "hero" && clip == "run" { starts += 1 } }
on play(restart) { p2d.play("hero", "run", restart) }
Physics(bounds: false) {
    Sprite("hero", clip: "idle").id("hero")
}.frame(width: 12, height: 12)
"##,
    );
    let mut s = surface(12., 12.);
    s.app_active = true;
    s.renders_frames = true;
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let red = [0, 0, 255, 255];
    let blue = [255, 0, 0, 255];
    for (now, play, color, starts) in [
        (0., None, red, 0),
        (0.02, Some(false), blue, 1),
        (0.14, None, red, 1),
        (0.15, Some(false), red, 1),
        (0.16, Some(true), blue, 2),
    ] {
        s.now = now;
        if let Some(restart) = play {
            page.step(
                &[Event::Handler("play", &[Input::Bool(restart)])],
                &[],
                s,
                &mut Host,
            )
            .unwrap();
        }
        s.now += 1. / 240.;
        let reply = page.step(&[], &[], s, &mut Host).unwrap();
        let scene = reply.display.drawing().unwrap();
        assert_eq!(&scene.pixels[0].bgra[..4], color, "at {now}");
        assert_eq!(
            reply.session.values().integer(reply.session.state()[0]),
            Some(starts),
            "at {now}"
        );
    }
}

#[test]
fn enlarged_chunks_keep_pixel_boundaries_and_do_not_animate() {
    let bytes = compile(
        r##"
import p2d
pixels tiles(palette: ["r": "#ff0000", "b": "#0000ff"], size: [2, 2], data: "rb br")
tilemap board(tileset: "tiles", tile: 2, legend: ["#": 0], data: "#")
Physics(paused: true, bounds: false) {
    Tilemap("board", scale: 4)
}.frame(width: 100, height: 100)
"##,
    );
    let mut s = surface(100., 100.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    for t in [0., 0.5, 1.] {
        s.now = t;
        let reply = page.step(&[], &[], s, &mut Host).unwrap();
        assert!(!reply.moves_on);
        let scene = reply.display.drawing().unwrap();
        assert!(scene.next_wake().is_none());
        assert_eq!(scene.game_picture_stats(), (1, 1, false));
        let p = &scene.pixels[0];
        assert!(p.width >= 8 && p.height >= 8);
        for y in 0..8 {
            for x in 0..8 {
                let start = 4 * (y * p.width as usize + x);
                let expected = if (x < 4) == (y < 4) {
                    [0, 0, 255, 255]
                } else {
                    [255, 0, 0, 255]
                };
                assert_eq!(&p.bgra[start..start + 4], expected);
            }
        }
    }
}

#[test]
fn tile_turns_and_layer_opacity_reach_the_page_in_order() {
    let gids: Vec<_> = (0..8u32)
        .map(|i| 1 | i.reverse_bits() & 0xe0000000)
        .collect();
    let bytes = compile(&format!(
        r##"
import p2d
pixels four(palette: ["r": "#ff0000", "g": "#00ff00", "b": "#0000ff", "w": "#ffffff"], size: [4, 2], data: "rgw. bw..")
tilemap board(tiled: """
{{"width":8,"height":1,"tilewidth":2,"tileheight":2,"orientation":"orthogonal",
"tilesets":[{{"firstgid":1,"image":"four","imagewidth":4,"imageheight":2,"tilewidth":2,"tileheight":2,"columns":2,"tilecount":2}}],
"layers":[{{"type":"tilelayer","name":"ground","width":8,"height":1,"data":{gids:?}}},{{"type":"tilelayer","name":"over","opacity":0.5,"width":8,"height":1,"data":[2,2,2,2,2,2,2,2]}}]}}
""")
Physics(bounds: false) {{ Tilemap("board").id("map") }}.frame(width: 100, height: 100)
"##
    ));
    let s = surface(100., 100.);
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let reply = page.snapshot().unwrap();
    let picture = &reply.display.drawing().unwrap().pixels[0];
    assert_eq!([picture.width, picture.height], [32, 32]);
    let texel = |x: usize, y: usize| {
        let i = (y * 32 + x) * 4;
        &picture.bgra[i..i + 4]
    };
    let r = [0, 0, 255, 255];
    let g = [0, 255, 0, 255];
    let b = [255, 0, 0, 255];
    let w = [255; 4];
    for (i, [tl, tr, bl, br]) in [
        [r, g, b, w],
        [g, r, w, b],
        [b, w, r, g],
        [w, b, g, r],
        [r, b, g, w],
        [b, r, w, g],
        [g, w, r, b],
        [w, g, b, r],
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(texel(i * 2, 0), tl.map(|v| v.max(128)));
        assert_eq!(texel(i * 2 + 1, 0), tr);
        assert_eq!(texel(i * 2, 1), bl);
        assert_eq!(texel(i * 2 + 1, 1), br);
    }
    assert_eq!(texel(16, 0), [0; 4]);
    assert_eq!(texel(0, 2), [0; 4]);
}

#[test]
fn tiles_collide_report_named_sensors_and_wake_a_sleeping_body_on_edit() {
    let bytes = compile(
        r##"
import p2d
pixels tiles(palette: ["g": "#00ff00", "w": "#ffffff"], size: [4, 2], data: "gwww gggg")
tilemap level(tileset: "tiles", tile: 2, legend: ["#": 0, "^": 1], collision: ["#": .solid], triggers: ["^": "spikes"], markers: ["@": "spawn"], data: """
....................
@...................
.........^..........
########################################
""")
state contacts = 0
state y = 0
state ray = 0
state tile = 0
state markers = 0
state path = []
on sensor(a, b) { if a == "spikes" && b == "box" { contacts += 1 } }
on read() {
    y = p2d.body("box").y
    ray = p2d.raycast(15, 0, 15, 90).y
    tile = p2d.tile(95, 35)
    markers = count(p2d.objects("spawn"))
    path = p2d.path(5, 5, 150, 25)
}
on dig(x) { p2d.setTile(x, 35, 0) }
VStack {
    Physics(gravity: [0, 600], bounds: false) {
        Tilemap("level", scale: 5).id("map")
        Rect().frame(width: 8, height: 8).offset(x: 91, y: 0).body(.dynamic).id("box")
    }.frame(width: 200, height: 100)
}
"##,
    );
    let mut s = surface(200., 100.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    for i in 1..=90 {
        s.now = f64::from(i) / 60.;
        page.step(&[], &[], s, &mut Host).unwrap();
    }
    let reply = page
        .step(&[Event::Handler("read", &[])], &[], s, &mut Host)
        .unwrap();
    let v = reply.session.values();
    let slots = reply.session.state();
    assert_eq!(v.integer(slots[0]), Some(1));
    assert!((v.double(slots[1]).unwrap() - 26.).abs() <= 0.6);
    assert!((v.double(slots[2]).unwrap() - 30.).abs() <= 0.5);
    assert_eq!(v.integer(slots[3]), Some(1));
    assert_eq!(v.integer(slots[4]), Some(1));
    assert!(matches!(slots[5], loom_runtime::model::Value::List(_)));
    assert!(!reply.moves_on);
    let (_, mut draws, _) = reply.display.drawing().unwrap().game_picture_stats();
    for x in [85, 95, 105] {
        let reply = page
            .step(
                &[Event::Handler("dig", &[Input::Int(x)])],
                &[],
                s,
                &mut Host,
            )
            .unwrap();
        let (_, next, _) = reply.display.drawing().unwrap().game_picture_stats();
        assert_eq!(next, draws + 1);
        draws = next;
    }
    for _ in 0..30 {
        s.now += 1. / 60.;
        page.step(&[], &[], s, &mut Host).unwrap();
    }
    let reply = page
        .step(&[Event::Handler("read", &[])], &[], s, &mut Host)
        .unwrap();
    let v = reply.session.values();
    let slots = reply.session.state();
    assert_eq!(v.integer(slots[3]), Some(0));
    assert!(v.double(slots[1]).unwrap() > 60.);
}

#[test]
fn maps_release_their_bodies_and_picture_when_removed_or_replaced() {
    let bytes = compile(
        r##"
pixels t(palette: ["r": "#ff0000"], size: [1, 1], data: "r")
tilemap board(tileset: "t", tile: 1, legend: ["#": 0], collision: ["#": .solid], data: "#")
state on = true
state shown = true
on toggleMap() { shown = !shown }
on toggleWorld() { on = !on }
VStack {
    if on { Physics(bounds: false) { if shown { Tilemap("board").id("map") } }.frame(width: 100, height: 100) }
    Physics(bounds: false) { Rect().frame(width: 1, height: 1) }.frame(width: 1, height: 1)
}
"##,
    );
    let s = surface(100., 100.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let mut draws = 0;
    for name in ["toggleMap", "toggleWorld"] {
        let reply = page.step(&[], &[], s, &mut Host).unwrap();
        let scene = reply.display.drawing().unwrap();
        assert!(scene.physics_stats().unwrap().1 > 0);
        assert!(scene.game_picture_stats().1 > draws);
        draws = scene.game_picture_stats().1;
        let reply = page
            .step(&[Event::Handler(name, &[])], &[], s, &mut Host)
            .unwrap();
        let scene = reply.display.drawing().unwrap();
        let stats = scene.physics_stats().unwrap();
        assert_eq!(stats.0, if name == "toggleMap" { 2 } else { 1 });
        assert_eq!(stats.1, 0);
        assert_eq!(scene.game_picture_stats().0, 0);
        page.step(&[Event::Handler(name, &[])], &[], s, &mut Host)
            .unwrap();
    }
    let reply = page.step(&[], &[], s, &mut Host).unwrap();
    let scene = reply.display.drawing().unwrap();
    assert!(scene.physics_stats().unwrap().1 > 0);
    assert!(scene.game_picture_stats().1 > draws);
}

#[test]
fn a_tile_body_stops_a_falling_box_and_names_its_trigger() {
    let bytes = compile(
        r##"
import p2d
pixels art(palette: ["r": "#ff0000", "b": "#0000ff"], size: [2, 1], data: "rb")
tilemap board(tiled: """
{"width":16,"height":16,"tilewidth":8,"tileheight":16,"orientation":"orthogonal",
"tilesets":[{"firstgid":1,"image":"art","imagewidth":16,"imageheight":16,"tilewidth":8,"tileheight":16,"columns":2,"tilecount":2,
 "tiles":[{"id":0,"type":"solid"},{"id":1,"properties":[{"name":"trigger","type":"string","value":"door"}]}]}],
"layers":[{"type":"tilelayer","name":"floor","width":16,"height":3,"data":[
2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1]}]}
""")
state door = ""
state y = 0
on sensor(a, b) { door = a }
on read() { y = p2d.body("box").y }
Physics(gravity: [0, 100], scale: 10, hz: 60, bounds: false) {
    Tilemap("board").offset(x: 0, y: 100)
    Rect().frame(width: 10, height: 10).offset(x: 55, y: 105).body(.dynamic).id("box")
    Rect().frame(width: 1, height: 1).offset(x: 4, y: 105).body(.dynamic).id("key")
}.frame(width: 128, height: 356)
"##,
    );
    let mut s = surface(128., 356.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    for i in 1..=240 {
        s.now = f64::from(i) / 60.;
        page.step(&[], &[], s, &mut Host).unwrap();
    }
    let reply = page
        .step(&[Event::Handler("read", &[])], &[], s, &mut Host)
        .unwrap();
    let v = reply.session.values();
    let slots = reply.session.state();
    let loom_runtime::model::Value::String(door) = slots[0] else {
        panic!()
    };
    assert_eq!(v.string(door).unwrap(), "door");
    assert!((v.double(slots[1]).unwrap() / 10. - 12.7).abs() <= 0.05);
}

#[test]
fn the_camera_follows_the_body_through_its_dead_zone_then_stops_after_shake() {
    let bytes = compile(
        r#"
import p2d
state x = 0
state y = 0
on placeHero(at) { p2d.place("hero", at, 150, 0) }
on shakeIt() { p2d.cameraShake(1) }
on read() { x = p2d.camera().x; y = p2d.camera().y }
Physics(gravity: [0, 0], bounds: false, world: [1000, 200], camera: .follow("hero", smoothing: 0, deadZone: [20, 20])) {
    Rectangle().frame(width: 10, height: 10).offset(x: 45, y: 45).body(.kinematic).id("hero")
    Rectangle().frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static).id("far")
}.frame(width: 200, height: 100)
"#,
    );
    let mut s = surface(200., 100.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let mut run = |events: &[Event<'_>], frames: usize| {
        page.step(events, &[], s, &mut Host).unwrap();
        for _ in 0..frames {
            s.now += 1. / 60.;
            page.step(&[], &[], s, &mut Host).unwrap();
        }
        let reply = page
            .step(&[Event::Handler("read", &[])], &[], s, &mut Host)
            .unwrap();
        let v = reply.session.values();
        let slots = reply.session.state();
        (
            [v.double(slots[0]).unwrap(), v.double(slots[1]).unwrap()],
            reply.moves_on,
        )
    };
    assert_eq!(run(&[], 2).0, [0., 0.]);
    assert_eq!(
        run(&[Event::Handler("placeHero", &[Input::Int(600)])], 3).0,
        [490., 90.]
    );
    assert_eq!(
        run(&[Event::Handler("placeHero", &[Input::Int(990)])], 3).0,
        [800., 90.]
    );
    let (offset, active) = run(&[Event::Handler("shakeIt", &[])], 3);
    assert_ne!(offset, [800., 90.]);
    assert!(active);
    assert_eq!(run(&[], 180), ([800., 90.], false));
}

#[test]
fn a_replacement_at_the_body_limit_gets_the_vacated_slot_on_the_next_draw() {
    let bytes = compile(
        r#"
state items = [1]
on replace() { items = [2] }
Physics(maxBodies: 1) {
    for i in items key i { Rect().frame(width: 20, height: 20).body(.dynamic).id("item\(i)") }
}.frame(width: 300, height: 200)
"#,
    );
    let s = surface(300., 200.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let old = page.step(&[], &[], s, &mut Host).unwrap();
    assert_eq!(old.display.drawing().unwrap().physics_stats().unwrap().1, 2);
    let replaced = page
        .step(&[Event::Handler("replace", &[])], &[], s, &mut Host)
        .unwrap();
    assert!(
        replaced
            .session
            .scene_call("p2d.body", &[Input::Text("item1")], false, |_, body| body
                == loom_runtime::model::Value::Null)
            .unwrap()
    );
    let reply = page.step(&[], &[], s, &mut Host).unwrap();
    assert_eq!(
        reply.display.drawing().unwrap().physics_stats().unwrap().1,
        2
    );
    assert!(
        reply
            .session
            .scene_call(
                "p2d.body",
                &[Input::Text("item2")],
                false,
                |_, body| matches!(body, loom_runtime::model::Value::Record(_))
            )
            .unwrap()
    );
}

#[test]
fn changing_the_step_rate_and_pausing_preserves_the_page_clock_and_body() {
    let bytes = compile(
        r#"
import p2d
state rate = 120
state scale = 1
state paused = false
on tune(hz, speed, stop) { rate = hz; scale = speed; paused = stop }
on launch() { p2d.velocity("ball", 50, 0) }
Physics(gravity: [0, 0], bounds: false, hz: rate, timeScale: scale, paused: paused) {
    Rect().frame(width: 10, height: 10).body(.dynamic).id("ball")
}.frame(width: 300, height: 200)
"#,
    );
    let mut s = surface(300., 200.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    page.step(&[], &[], s, &mut Host).unwrap();
    page.step(&[Event::Handler("launch", &[])], &[], s, &mut Host)
        .unwrap();
    for (hz, speed, stop, frames, steps, elapsed) in [
        (120., 1., false, 60, 120, 1.),
        (60., 1., false, 30, 150, 1.5),
        (120., 1., true, 30, 150, 1.5),
        (120., 0.5, false, 60, 210, 2.),
        (120., 0., false, 30, 210, 2.),
    ] {
        let settings = [Input::Double(hz), Input::Double(speed), Input::Bool(stop)];
        page.step(&[Event::Handler("tune", &settings)], &[], s, &mut Host)
            .unwrap();
        for _ in 0..frames {
            s.now += 1. / 60.;
            page.step(&[], &[], s, &mut Host).unwrap();
        }
        let r = page.step(&[], &[], s, &mut Host).unwrap();
        assert_eq!(
            r.display.drawing().unwrap().physics_stats().unwrap().2,
            steps
        );
        assert_eq!(
            r.session
                .scene_call("p2d.time", &[], false, |v, t| v.double(t))
                .unwrap(),
            Some(elapsed)
        );
        assert!(
            r.session
                .scene_call("p2d.body", &[Input::Text("ball")], false, |v, b| {
                    let loom_runtime::model::Value::Record(id) = b else {
                        return false;
                    };
                    v.record(id).is_ok_and(|(keys, values)| {
                        keys.iter().zip(values).any(|(k, n)| {
                            v.string(*k).ok() == Some("vx") && v.double(*n) == Some(50.)
                        })
                    })
                })
                .unwrap()
        );
    }
}

#[test]
fn a_stopped_sprite_needs_no_tick_and_the_clip_uses_half_the_atlas() {
    let bytes = compile(
        r##"
import p2d
pixels art(palette: ["r": "#e53935", "b": "#1e88e5"], size: [2,1], data: "rb")
spritesheet hero(image: "art", frame: 1, clips: [
    "run": ["frames": [0, 1], "fps": 10],
    "jump": ["frames": [1]]
])
state rate = 0
on speed(n) { rate = n }
on jump() { p2d.play("hero", "jump") }
Physics(bounds: false) {
    Sprite("hero", clip: "run", speed: rate).id("hero")
}.frame(width: 100, height: 100)
"##,
    );
    let mut s = surface(100., 100.);
    s.app_active = true;
    s.renders_frames = true;
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let red = [0x35, 0x39, 0xe5, 255];
    let blue = [0xe5, 0x88, 0x1e, 255];
    let mut check = |now, events: &[Event<'_>], moving, color| {
        s.now = now;
        let r = page.step(events, &[], s, &mut Host).unwrap();
        let scene = r.display.drawing().unwrap();
        assert_eq!(scene.next_wake().is_some(), moving, "at {now}");
        assert_eq!(scene.pixels.len(), 1);
        let picture = &scene.pixels[0];
        assert_eq!((picture.width, picture.height), (1, 1));
        assert_eq!(&picture.bgra[..], color, "at {now}");
    };
    check(0., &[], false, red);
    check(0.11, &[], false, red);
    check(
        0.11,
        &[Event::Handler("speed", &[Input::Int(1)])],
        true,
        red,
    );
    check(0.22, &[], true, blue);
    check(
        0.22,
        &[Event::Handler("speed", &[Input::Int(0)])],
        false,
        blue,
    );
    check(0.33, &[Event::Handler("jump", &[])], false, blue);
}

#[test]
fn controller_queries_see_velocity_changes_without_waiting_for_another_draw() {
    let bytes = compile(
        r#"
import p2d
state runners = range(3)
on remove() { runners = [0, 2] }
on add() { runners = [0, 2, 1] }
Physics(gravity: [0, 0], bounds: false) {
    for i in runners key i {
        Rect().frame(width: 8, height: 8).offset(x: 20 + i * 24, y: 20)
            .body(.platformer, keys: false).id("runner-\(i)")
    }
}.frame(width: 200, height: 100)
"#,
    );
    let s = surface(200., 100.);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    page.step(&[], &[], s, &mut Host).unwrap();
    for (change, id, speed, expected) in [
        ("remove", "runner-2", 42., [Some(0.), None, Some(42.)]),
        ("add", "runner-1", -30., [Some(0.), Some(-30.), Some(42.)]),
    ] {
        let r = page
            .step(&[Event::Handler(change, &[])], &[], s, &mut Host)
            .unwrap();
        r.session
            .scene_call(
                "p2d.velocity",
                &[Input::Text(id), Input::Double(speed), Input::Int(0)],
                true,
                |_, _| (),
            )
            .unwrap();
        for (runner, vx) in ["runner-0", "runner-1", "runner-2"]
            .into_iter()
            .zip(expected)
        {
            let read = r
                .session
                .scene_call(
                    "p2d.controller",
                    &[Input::Text(runner)],
                    false,
                    |v, body| {
                        let loom_runtime::model::Value::Record(id) = body else {
                            return None;
                        };
                        let (names, values) = v.record(id).unwrap();
                        let i = names
                            .iter()
                            .position(|&name| v.string(name).unwrap() == "vx")
                            .unwrap();
                        v.double(values[i])
                    },
                )
                .unwrap();
            assert_eq!(read, vx, "{runner} after {change}");
        }
    }
}

#[test]
fn an_explicit_clip_draws_exactly_the_second_half_of_the_sprite_sheet() {
    let bytes = compile(
        r##"
import p2d
pixels art(palette: ["r": "#e53935", "b": "#1e88e5"], size: [16, 8], data: """
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
""")
spritesheet hero(image: "art", frame: 8, clips: [
    "idle": ["frames": [0]],
    "jump": ["frames": [1]]
])
state ended = ""
on spriteEnd(id, clip) { ended = clip }
Physics(bounds: false) {
    Sprite("hero", clip: "jump").id("s")
}.frame(width: 100, height: 100)
"##,
    );
    let mut s = surface(100., 100.);
    s.app_active = true;
    s.renders_frames = true;
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    let r = page.step(&[], &[], s, &mut Host).unwrap();
    let scene = r.display.drawing().unwrap();
    assert_eq!(scene.pixels.len(), 1);
    let pic = &scene.pixels[0];
    assert_eq!((pic.width, pic.height), (8, 8));
    assert_eq!(&pic.bgra[..], &[0xe5, 0x88, 0x1e, 255].repeat(64));
}

#[test]
fn a_static_sprite_delivers_its_first_frame_event_then_sleeps() {
    let bytes = compile(
        r##"
import p2d
pixels art(palette: ["r": "#ff0000", "b": "#0000ff"], size: [2,1], data: "rb")
spritesheet hero(image: "art", frame: 1, clips: [
    "idle": ["frames": [0]],
    "jump": ["frames": [1], "fps": 0, "events": ["0": "air"]]
])
state count = 0
on spriteEvent(name, id, clip) { if name == "air" && id == "s" && clip == "jump" { count += 1 } }
Physics(bounds: false) {
    Sprite("hero", clip: "jump").id("s")
}.frame(width: 100, height: 100)
"##,
    );
    let mut s = surface(100., 100.);
    s.app_active = true;
    s.renders_frames = true;
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], s, &mut Host).unwrap();
    for i in 0..3 {
        s.now = i as f64 / 60.;
        let r = page.step(&[], &[], s, &mut Host).unwrap();
        assert_eq!(r.display.drawing().unwrap().next_wake().is_some(), i == 0);
        assert_eq!(
            r.session.values().integer(r.session.state()[0]),
            Some(i.min(1))
        );
    }
}
