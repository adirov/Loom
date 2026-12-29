#![forbid(unsafe_code)]
use loom_render::scene_pictures::{ScenePictures, metal};
use loom_runtime::{
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Trust,
    page::{Page, Surface},
    session::Session,
};

struct Lines;
impl loom_runtime::access::AccessHost for Lines {}
impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.encode_utf16().count() as f64 * 8.,
                height: 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 16.,
            height: 16.,
        }
    }
}

fn compiled(source: &str) -> Vec<u8> {
    use loom_compiler::{Options, libraries::Libraries};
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

fn frame(session: &Session<'_>, id: u64) -> Option<Vec<u8>> {
    metal::read(session, id, |draw| Some(draw.bytes().to_vec()))
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
fn metal_shares_the_mounted_scene_and_skips_the_raster_and_idle_frames() {
    let bytes = compiled(
        r##"
Scene3D(camera: .perspective(fov: 45, position: [0, 0, 6], target: [0, 0, 0]), shadows: false) {
    Mesh(.box).material(.unlit("#ff8800"))
}.frame(width: 200, height: 120)"##,
    );
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 120.,
        },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut pictures = ScenePictures::default();
    let snap = page.snapshot().unwrap();
    let id = snap.session.instances()[0].identity.0;
    assert!(metal::select(snap.session, true));
    assert!(pictures.prepare(&snap, 1.).unwrap());
    assert!(pictures.images().is_empty());
    assert_eq!(pictures.raster_bytes(), 0);
    let bytes = frame(snap.session, id).unwrap();
    assert_eq!(bytes.len(), 32 + 1024 + 80 + 32);
    assert_eq!((word(&bytes, 8), word(&bytes, 12)), (200, 120));
    assert_eq!(word(&bytes, 24), 1);
    assert_eq!(word(&bytes, 28), 0);
    assert_eq!(f32::from_bits(word(&bytes, 32 + 8 * 16 + 8)), 6.);
    assert_eq!(word(&bytes, 32 + 1024 + 64), 0xff0088ff);
    assert_eq!(word(&bytes, 32 + 1024 + 80 + 8), 20);
    let generation = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    let resource = |g, i, slot| metal::read(snap.session, id, |d| d.resource(g, i, slot));
    assert_eq!(
        resource(generation, 0, 0).unwrap().len(),
        word(&bytes, 1148) as usize * 20
    );
    assert_eq!(
        resource(generation, 0, 1).unwrap().len(),
        word(&bytes, 1152) as usize * 4
    );
    assert!(resource(generation, 1, 0).is_none());
    assert!(resource(generation, 0, 2).is_none());
    assert!(resource(generation, 0, 6).is_none());
    assert!(frame(snap.session, id + 1).is_none());
    assert!(!snap.session.scene_moving());
    assert!(!pictures.prepare(&snap, 1.).unwrap());
    assert_eq!(frame(snap.session, id).unwrap(), bytes);
    assert!(pictures.prepare(&snap, 2.).unwrap());
    assert!(resource(generation, 0, 0).is_none());
    let scaled = frame(snap.session, id).unwrap();
    assert_eq!(word(&scaled, 8), 400);
    assert_eq!(scaled[1136..1144], bytes[1136..1144]);
    assert!(metal::select(snap.session, false));
    assert!(pictures.prepare(&snap, 2.).unwrap());
    assert!(frame(snap.session, id).is_none());
    assert_eq!(pictures.images()[0].pixels.len(), 400 * 240 * 4);
}

#[test]
fn the_page_steps_the_native_world_and_reuses_the_mesh_between_frames() {
    let bytes = compiled(
        r##"
Scene3D(camera: .perspective(fov: 45, position: [0, 0, 6], target: [0, 0, 0]), shadows: false) {
    Mesh(.box).move([1, 0, 0])
}.frame(width: 100, height: 100)"##,
    );
    let surface = Surface {
        viewport: Size {
            width: 100.,
            height: 100.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut pictures = ScenePictures::default();
    let snap = page.snapshot().unwrap();
    let id = snap.session.instances()[0].identity.0;
    assert!(metal::select(snap.session, true));
    pictures.prepare(&snap, 1.).unwrap();
    let first = frame(snap.session, id).unwrap();
    for tick in 1..=30 {
        page.step(
            &[],
            &[],
            Surface {
                now: tick as f64 / 60.,
                ..surface
            },
            &mut Lines,
        )
        .unwrap();
        pictures.prepare(&page.snapshot().unwrap(), 1.).unwrap();
    }
    let snap = page.snapshot().unwrap();
    let last = frame(snap.session, id).unwrap();
    assert_eq!(&first[1136..1144], &last[1136..1144]);
    let x = |b: &[u8]| f32::from_bits(word(b, 32 + 1024 + 48));
    assert_eq!(x(&first), 0.);
    assert!((x(&last) - 0.5).abs() < 0.02, "{}", x(&last));
    assert!(pictures.images().is_empty());
    assert_eq!(pictures.raster_bytes(), 0);
}
#[test]
fn the_page_keeps_physics_when_switching_from_raster_to_metal() {
    let bytes = compiled(
        r##"
Scene3D(camera: .perspective(fov: 45, position: [0, 0, 6], target: [0, 0, 0]), shadows: false) {
    Mesh(.sphere).position([0, 1, 0]).body3d(.dynamic)
}.frame(width: 100, height: 100)"##,
    );
    let surface = Surface {
        viewport: Size {
            width: 100.,
            height: 100.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut pictures = ScenePictures::default();
    let snap = page.snapshot().unwrap();
    let id = snap.session.instances()[0].identity.0;
    pictures.prepare(&snap, 1.).unwrap();
    assert_eq!(pictures.images().len(), 1);
    let mut height = Vec::new();
    for tick in 1..=30 {
        let snap = page
            .step(
                &[],
                &[],
                Surface {
                    now: tick as f64 / 60.,
                    ..surface
                },
                &mut Lines,
            )
            .unwrap();
        if tick == 15 {
            assert!(metal::select(snap.session, true));
        }
        pictures.prepare(&snap, 1.).unwrap();
        if tick == 15 || tick == 30 {
            let draw = frame(snap.session, id).unwrap();
            height.push(f32::from_bits(word(&draw, 32 + 1024 + 52)));
            assert!(pictures.images().is_empty());
            assert_eq!(pictures.raster_bytes(), 0);
        }
    }
    assert!((0.62..0.76).contains(&height[0]), "{height:?}");
    assert!((-0.34..-0.12).contains(&height[1]), "{height:?}");
}

#[test]
fn model_previews_are_rendered_from_the_page_and_reject_incomplete_inputs() {
    use loom_render::scene_pictures::{demo_model, model_pixels};
    let bytes = compiled(
        r##"
Scene3D(camera: .perspective(fov: 35, position: [0, 1, 5], target: [0, 1, 0]), shadows: false) {
    Model("driver-model.glb")
}.frame(width: 120, height: 120)"##,
    );
    let surface = Surface {
        viewport: Size {
            width: 120.,
            height: 120.,
        },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    let data = demo_model(false);
    let pixels = model_pixels(&snapshot, [120.; 2], [240; 2], &data).unwrap();
    assert_eq!(pixels.len(), 240 * 240 * 4);
    assert!(pixels.chunks_exact(4).any(|p| p != &pixels[..4]));
    assert!(model_pixels(&snapshot, [120.; 2], [0; 2], &data).is_none());
    assert!(model_pixels(&snapshot, [120.; 2], [usize::MAX; 2], &data).is_none());
    for invalid in [&[][..], &[0, 1, 2]] {
        let clear = model_pixels(&snapshot, [120.; 2], [240; 2], invalid).unwrap();
        assert_eq!(clear.len(), 240 * 240 * 4);
        assert!(clear.iter().all(|&pixel| pixel == 0));
    }
    assert!(model_pixels(&snapshot, [f32::NAN; 2], [240; 2], &data).is_none());
}

#[test]
fn native_selection_declines_unavailable_passes_before_suppressing_pixels() {
    for source in [
        "Scene3D { Mesh(.box).material(.gloss(\"#fff\", roughness: 0.5)) }",
        "Scene3D { Mesh(.box) }.ascii(true, cell: [8, 12])",
        r##"Scene3D { Model("named.glb").material(.glyphs("#ffffff", alphabet: "cloth")) }"##,
    ] {
        let bytes = compiled(source);
        let page =
            Page::open_bytes(&bytes, Trust::App, &[], &[], Surface::default(), &mut Lines).unwrap();
        let snap = page.snapshot().unwrap();
        assert!(!metal::select(snap.session, true));
        assert!(!snap.session.native_3d());
    }
}

#[test]
fn native_lens_passes_follow_scene_size_and_skip_zero_blur() {
    for blur in [0, 6] {
        let bytes = compiled(&format!(
            "Scene3D(tiltShift: [0.55, 0.12, {blur}], vignette: 0.5) {{ Mesh(.box) }}.frame(width: 200, height: 120)"
        ));
        let surface = Surface {
            viewport: Size {
                width: 200.,
                height: 120.,
            },
            ..Surface::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snap = page.snapshot().unwrap();
        assert!(metal::select(snap.session, true));
        let mut pictures = ScenePictures::default();
        assert!(pictures.prepare(&snap, 2.).unwrap());
        let packet = frame(snap.session, snap.session.instances()[0].identity.0).unwrap();
        assert_eq!(word(&packet, 32 + 22 * 16 + 4), 0.5f32.to_bits());
        assert_eq!(pictures.raster_bytes(), 0);
        if blur == 0 {
            assert_eq!(word(&packet, 20), 0);
            assert_eq!(packet.len(), 1168);
        } else {
            assert_eq!(word(&packet, 20), 32);
            assert_eq!(packet.len(), 1184);
            for (i, n) in [0.55f32, 0.12, 6., 2.].into_iter().enumerate() {
                assert_eq!(word(&packet, 1168 + i * 4), n.to_bits());
            }
        }
    }
}

#[test]
fn linear_material_and_lights_use_the_mounted_scene() {
    let bytes = compiled(
        r##"
        Scene3D(linear: true) {
            Mesh(.box).position([1, 0, 0]).material(.unlit("#ff8000"))
            Light(.point, color: "#ff8000", intensity: 2, range: 7).position([0, 1, 0])
        }.frame(width: 200, height: 120)
    "##,
    );
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 120.,
        },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snap = page.snapshot().unwrap();
    assert!(metal::select(snap.session, true));
    let mut pictures = ScenePictures::default();
    assert!(pictures.prepare(&snap, 1.).unwrap());
    let packet = frame(snap.session, snap.session.instances()[0].identity.0).unwrap();
    assert_eq!(pictures.raster_bytes(), 0);
    assert_eq!(word(&packet, 20), 2);
    assert_eq!(packet.len(), 1168 + 160);
    let value = |offset| f32::from_bits(word(&packet, offset));
    assert_eq!(value(32 + 7 * 16 + 12), 1.);
    assert_eq!(value(32 + 10 * 16 + 12), 7.);
    assert_eq!(value(32 + 14 * 16), 2.);
    assert!((value(32 + 14 * 16 + 4) - 0.43172).abs() < 1e-5);
    assert_eq!(value(1168 + 48), 1.);
    assert_eq!(value(1168 + 64), 1.);
    assert!((value(1168 + 68) - 0.21586).abs() < 1e-5);
    assert_eq!(value(1168 + 84), -1.);
    assert_eq!(value(1168 + 116), 1.);
    assert_eq!(value(1168 + 136), 0.);
}

#[test]
fn page_model_clips_move_the_joint_palette_and_rest_at_zero_speed() {
    use loom_render::scene_pictures::{ModelLibrary, Trust as SceneTrust, demo_model};
    let data = demo_model(true);
    let model = ModelLibrary::default()
        .asset("hero", None, Some(&data), SceneTrust::App)
        .unwrap();
    for speed in [0, 1] {
        let bytes = compiled(&format!(
            r#"
            Scene3D(camera: .perspective(fov: 35, position: [0, 1, 5], target: [0, 1, 0]), shadows: false) {{
                Model("hero").play("walk").speed({speed})
            }}.frame(width: 120, height: 120)
        "#
        ));
        let surface = Surface {
            viewport: Size {
                width: 120.,
                height: 120.,
            },
            ..Surface::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.models.push(("hero".into(), model.clone()));
        let snap = page.snapshot().unwrap();
        let id = snap.session.instances()[0].identity.0;
        assert!(metal::select(snap.session, true));
        pictures.prepare(&snap, 1.).unwrap();
        let first = frame(snap.session, id).unwrap();
        let n = word(&first, 24) as usize;
        let j = word(&first, 28) as usize;
        assert!(n > 0 && j > 0);
        assert_eq!(n, 4);
        assert_eq!(j, 26);
        for i in 0..n {
            assert_eq!(word(&first, 1056 + i * 80 + 72), 0);
            assert_eq!(word(&first, 1056 + i * 80 + 76), j as u32);
        }
        let start = 1056 + 80 * n;
        for tick in 1..=12 {
            page.step(
                &[],
                &[],
                Surface {
                    now: tick as f64 / 60.,
                    ..surface
                },
                &mut Lines,
            )
            .unwrap();
            pictures.prepare(&page.snapshot().unwrap(), 1.).unwrap();
        }
        let snap = page.snapshot().unwrap();
        let next = frame(snap.session, id).unwrap();
        if speed == 0 {
            assert_eq!(&first[..8], &next[..8]);
        } else {
            assert_ne!(&first[..8], &next[..8]);
            assert_ne!(&first[start..start + j * 64], &next[start..start + j * 64]);
        }
        assert_eq!(pictures.raster_bytes(), 0);
        assert!(pictures.images().is_empty());
    }
}

#[test]
fn a_linear_scene_without_authored_lights_uses_the_linear_default() {
    let bytes = compiled("Scene3D(linear: true) { Mesh(.box) }.frame(width: 120, height: 120)");
    let surface = Surface {
        viewport: Size {
            width: 120.,
            height: 120.,
        },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    assert!(metal::select(snapshot.session, true));
    let mut pictures = ScenePictures::default();
    assert!(pictures.prepare(&snapshot, 1.).unwrap());
    let packet = frame(snapshot.session, snapshot.session.instances()[0].identity.0).unwrap();
    for i in 0..3 {
        assert_eq!(word(&packet, 32 + 7 * 16 + i * 4), 0.2f32.to_bits());
        assert_eq!(word(&packet, 32 + 9 * 16 + i * 4), 0.8f32.to_bits());
    }
}

#[test]
fn a_still_glyph_surface_uses_its_native_table_without_a_clock() {
    let bytes = compiled(
        r##"
        Scene3D(background: "#000") {
            Mesh(.box).material(.glyphs("#a08060", alphabet: "stone"))
        }.frame(width: 120, height: 120)
    "##,
    );
    let surface = Surface {
        viewport: Size {
            width: 120.,
            height: 120.,
        },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snap = page.snapshot().unwrap();
    assert!(metal::select(snap.session, true));
    let mut pictures = ScenePictures::default();
    assert!(pictures.prepare(&snap, 1.).unwrap());
    let id = snap.session.instances()[0].identity.0;
    let packet = frame(snap.session, id).unwrap();
    assert_eq!(word(&packet, 20), 64);
    assert_eq!(word(&packet, 1168), 1);
    assert_eq!(&packet[1208..1218], b"##ooo+++::");
    assert!(!pictures.prepare(&snap, 1.).unwrap());
    assert!(
        !snap
            .session
            .mounted_scene(id)
            .unwrap()
            .wants_frame(false, false)
    );
    assert_eq!(pictures.raster_bytes(), 0);
}

#[test]
fn ascii_requires_an_explicit_consumer_and_supplies_its_grid_and_style() {
    let bytes = compiled(
        r##"Scene3D(shadows: false) { Mesh(.box) }.ascii(true, cell: [8, 12], palette: ["clear", "#12345600", "#ff8800"]).frame(width: 200, height: 120)"##,
    );
    let surface = Surface { viewport: Size { width: 200., height: 120. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snap = page.snapshot().unwrap();
    let id = snap.session.instances()[0].identity.0;
    assert!(!metal::select(snap.session, true));
    assert!(!snap.session.native_3d());
    assert!(metal::select_passes(snap.session, true, true));
    let mut pictures = ScenePictures::default();
    pictures.prepare(&snap, 1.).unwrap();
    let data = frame(snap.session, id).unwrap();
    assert_eq!(word(&data, 20), 1);
    let offset = 32 + 1024 + 112;
    assert_eq!([0, 1, 2, 3, 4, 5].map(|i| word(&data, offset + i * 4)), [8, 12, 25, 10, 150, 80]);
    assert_eq!(word(&data, data.len() - 12), u32::MAX);
    assert_eq!(word(&data, data.len() - 8), 0x00563412);
    assert_eq!(word(&data, data.len() - 4), 0xff0088ff);
    assert!(metal::select(snap.session, false));
    assert!(frame(snap.session, id).is_none());
}

#[test]
fn ascii_node_exposure_and_projected_detail_are_shared_with_the_surface() {
    let bytes = compiled(r##"
        Scene3D(camera: .perspective(fov: 45, position: [0,0,6], target: [0,0,0]), shadows: false) {
            Mesh(.box).size(2).ascii(.hero, detail: 3, tint: "#12ccff", tintMix: 0.25, exposure: 1.5)
        }.ascii(true, cell: [8, 12]).frame(width: 200, height: 120)
    "##);
    let surface = Surface { viewport: Size { width: 200., height: 120. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snap = page.snapshot().unwrap();
    let id = snap.session.instances()[0].identity.0;
    assert!(metal::select_passes(snap.session, true, true));
    let mut pictures = ScenePictures::default();
    pictures.prepare(&snap, 1.).unwrap();
    let data = frame(snap.session, id).unwrap();
    let params = word(&data, 1056 + 68);
    assert_eq!(params >> 28 & 7, 6);
    assert_eq!(params >> 26 & 3, 1);
    let meta = 1056 + 112 + 32;
    assert_eq!(word(&data, meta), 3 << 16 | 1 << 8 | 2);
    let number = |i: usize| f32::from_bits(word(&data, meta + 4 + i * 4));
    assert!(number(0) > 0. && number(0) < 0.5 && number(2) > 0.5 && number(2) < 1.);
    assert_eq!(number(8), 1.5);
    assert_eq!(number(11), 3.);
    assert_eq!(number(19), 0.25);
}
