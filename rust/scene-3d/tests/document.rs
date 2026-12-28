#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    model::SlotId,
    session::{Event, Input, Session},
};
use loom_scene_3d::{DocumentScene, NoPhysics, Rest, Trust};

fn compile(source: &str) -> Vec<u8> {
    let libs = Libraries::standard();
    let opts = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libs,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &opts)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}
#[test]
fn compiled_scene_retains_handles_moves_one_mesh_and_hides_its_group() {
    let document = compile(include_str!("fixtures/room.loom"));
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(frame.snapshot.added.len(), 3);
    assert_eq!(frame.picture.instances.len(), 2);
    assert_eq!(frame.picture.view.eye, [0., 5., 5.]);
    assert_eq!(frame.picture.view.background, 0xff563412);
    assert!(frame.light.projection.is_none());
    let cube = frame.snapshot.added[1];
    assert_eq!(frame.snapshot.get(cube).unwrap().world[3], [1., 2., 0., 1.]);
    assert_eq!(frame.picture.instances[0].color, 0xff0000ff);
    session
        .step(&[Event::Set(SlotId(0), Input::Int(5))])
        .unwrap();
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(frame.snapshot.get(cube).unwrap().world[3], [5., 2., 0., 1.]);
    assert!(frame.snapshot.added.is_empty());
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert!(frame.snapshot.changed.is_empty());
    session
        .step(&[Event::Set(SlotId(1), Input::Bool(false))])
        .unwrap();
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert!(frame.picture.instances.is_empty());
    assert!(frame.snapshot.get(cube).unwrap().bounds.is_none());
}

#[test]
#[allow(non_snake_case)]
fn testContainersDiscoveryKeepsPrimaryHandlesRootAndEnforcesCap() {
    let bytes = compile(
        r#"state before = false
VStack {
    if before { Scene3D(shadows: false) { Mesh(.box).id("first") } }
    for i in [0, 1, 2, 3, 4] key i { Scene3D(shadows: false) { Mesh(.box) } }
}"#,
    );
    let mut session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let initial = DocumentScene::containers(&session, 0, None, 4);
    assert_eq!(initial.len(), 4);
    let primary = session.instances()[initial[0]].identity.0;
    assert_eq!(
        DocumentScene::containers(&session, initial[0], None, 4),
        [initial[0]]
    );
    session
        .step(&[Event::Set(SlotId(0), Input::Bool(true))])
        .unwrap();
    let kept = DocumentScene::containers(&session, 0, Some(primary), 4);
    assert_eq!(kept.len(), 4);
    assert_eq!(session.instances()[kept[0]].identity.0, primary);
    assert_eq!(
        DocumentScene::containers(&session, 0, Some(primary), 1).len(),
        1
    );
    assert!(!DocumentScene::holds_panels(session.document()));
    let bare = compile("Scene3D { Rect() }");
    let bare = Session::open(
        decode(&bare, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    assert!(DocumentScene::containers(&bare, 0, None, 4).is_empty());
    let panel = compile("Scene3D(shadows: false) { Panel3D(.texture, width: 2) { Rect() } }");
    assert!(DocumentScene::holds_panels(
        &decode(&panel, DecodeProfile::Bundled).unwrap()
    ));
}

#[test]
fn voxel_instances_share_compiled_geometry_and_drop_with_their_group() {
    let bytes = compile(
        r####"voxels crate(palette: ["w": "#c8874a", "d": "#8a5a2e"], size: [2, 2, 2], data: """
wd wd
dd ww
""", scale: 0.5)
state shown = true
Scene3D(shadows: false) {
    if shown { Voxels("crate")
        Voxels("crate").position([1,0,0]) }
}"####,
    );
    let mut session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    let f = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(f.picture.instances.len(), 2);
    let mesh = &f.picture.instances[0].mesh;
    assert!(!mesh.indices().is_empty());
    assert!(std::ptr::eq(
        mesh.vertices(),
        f.picture.instances[1].mesh.vertices()
    ));
    session
        .step(&[Event::Set(SlotId(0), Input::Bool(false))])
        .unwrap();
    let f = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert!(f.picture.instances.is_empty());
}

fn emitter_stage(nodes: &str, trust: Trust) -> (Vec<u8>, DocumentScene) {
    let source = format!(
        r##"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#0000ff", shadows: false) {{
        {nodes}
    }}.frame(width: 96, height: 96)"##
    );
    (compile(&source), DocumentScene::new(trust))
}

#[test]
fn unchanged_emitters_keep_their_images_when_scene_ticks_stop() {
    let bytes = compile(
        r#"state spinning = true
        state image = "gold"
        Scene3D(ticks: spinning) {
            Emitter3D(image: "dust", rate: 4, life: 3, warmUp: 1)
            Emitter3D(image: image, rate: 5, life: 3, warmUp: 1)
        }.frame(width: 96, height: 96)"#,
    );
    let mut session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    let mut scene = DocumentScene::new(Trust::App);
    for (events, expected) in [
        (vec![], ["dust", "gold"]),
        (
            vec![Event::Set(SlotId(0), Input::Bool(false))],
            ["dust", "gold"],
        ),
        (
            vec![Event::Set(SlotId(1), Input::Text("silver"))],
            ["dust", "silver"],
        ),
    ] {
        session.step(&events).unwrap();
        let frame = scene
            .frame_session(&session, 1, root, 0.1, [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        assert_eq!(frame.snapshot.emitters().count(), 2);
        assert_eq!(scene.emitter_images().collect::<Vec<_>>(), expected);
    }
}

#[test]
#[allow(non_snake_case)]
fn testClippedParticlesLeaveRoomForVisibleOnes() {
    let (bytes, mut scene) = emitter_stage(
        r#"Emitter3D(image: "spark", rate: 20, life: 3, velocity: 0, size: 0.5, warmUp: 0.6).position([100, 0, 0])
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)"#,
        Trust::App,
    );
    let session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    scene.driver.texture(
        "spark",
        Some(&loom_raster_3d::Texture::new(1, 1, vec![255, 0, 0, 255]).unwrap()),
    );
    let frame = scene
        .frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let mut renderer = loom_raster_3d::Renderer::default();
    let pixels = renderer.draw(frame.picture, 96, 96).unwrap().pixels;
    let center = (48 * 96 + 48) * 4;
    assert_eq!(&pixels[center..center + 4], &[255, 0, 0, 255]);
}

#[test]
#[allow(non_snake_case)]
fn testOnlyAppScenesAskTheHostForPictures() {
    for (trust, rt) in [
        (Trust::User, loom_runtime::model::Trust::User),
        (Trust::Untrusted, loom_runtime::model::Trust::Untrusted),
    ] {
        let (bytes, mut scene) = emitter_stage(
            r#"Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)"#,
            trust,
        );
        let session = Session::open_restricted(&bytes, rt, &[], &[]).unwrap();
        let root = DocumentScene::containers(&session, 0, None, 4)[0];
        scene.driver.texture(
            "spark",
            Some(&loom_raster_3d::Texture::new(1, 1, vec![255, 0, 0, 255]).unwrap()),
        );
        let frame = scene
            .frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        assert!(!frame.lively);
        assert!(frame.picture.detail.emitters.is_empty());
        let mut renderer = loom_raster_3d::Renderer::default();
        let pixels = renderer.draw(frame.picture, 96, 96).unwrap().pixels;
        let center = (48 * 96 + 48) * 4;
        assert_eq!(&pixels[center..center + 4], &[0, 0, 255, 255]);
    }
}

#[test]
fn compiled_game_queries_follow_the_authored_navigation_grid() {
    use loom_scene_3d::{GameAnswer, GridAnswer};
    let bytes = compile(
        r#"state grid = "farm"
state start = [-8, -8]
state end = [-2,8]
state radius = 0.3
state layout = [[0,0,12,1], [6,6,1.5]]
Scene3D(camera: .ortho) {
    NavGrid("farm", origin: [-10,-10], size: [20,20], cell: 0.5, blocked: layout, open: [[0,0,1.6,3]])
}"#,
    );
    let mut session =
        Session::open_restricted(&bytes, loom_runtime::model::Trust::Untrusted, &[], &[]).unwrap();
    let mut scene = DocumentScene::new(Trust::Untrusted);
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    for attempt in 0..2 {
        scene
            .frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        let args = &session.state()[..4];
        let Some(GameAnswer::Grid(GridAnswer::Path(route))) =
            scene.query(&session, 1, "g3d.path", args, 0.)
        else {
            panic!("missing route")
        };
        assert_eq!(route.first(), Some(&[-8., -8.]));
        assert_eq!(route.last(), Some(&[-2., 8.]));
        assert_eq!(
            scene.query(&session, 1, "g3d.reachable", args, 0.),
            Some(GameAnswer::Grid(GridAnswer::Reachable(true)))
        );
        assert_eq!(
            scene.query(
                &session,
                1,
                "g3d.nearestFree",
                &[args[0], args[2], args[3]],
                0.
            ),
            Some(GameAnswer::Grid(GridAnswer::NearestFree([-2., 8.])))
        );
        assert_eq!(scene.query(&session, 1, "g3d.height", &[], 0.), None);
        if attempt == 0 {
            session
                .step(&[Event::Set(
                    SlotId(4),
                    Input::List(&[Input::List(&[
                        Input::Int(0),
                        Input::Int(0),
                        Input::Int(20),
                        Input::Int(1),
                    ])]),
                )])
                .unwrap();
        }
    }
    let count = (0..200)
        .filter(|_| {
            scene
                .query(&session, 1, "g3d.reachable", &session.state()[..3], 10.)
                .is_some()
        })
        .count();
    assert!((1..=120).contains(&count));
}

#[test]
fn navigation_mesh_tracks_the_authored_bridge() {
    use loom_runtime::model::Value;
    use loom_scene_3d::GameAnswer;
    let bytes = compile(
        r#"state gap = 0
Scene3D(camera: .ortho) {
    Mesh(.box).size([6,1,6]).position([0,-0.5,0]).navmesh()
    Mesh(.box).size([2,1,6]).position([4,-0.5-gap,0]).navmesh()
    Mesh(.box).size([6,1,6]).position([8,-0.5,0]).navmesh()
}"#,
    );
    let mut session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    let args = [0, 0, 0, 9, 0, 2].map(Value::Int);
    scene
        .frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let Some(GameAnswer::Path(route)) = scene.query(&session, 1, "g3d.navPath", &args, 0.) else {
        panic!("missing bridge")
    };
    assert_eq!(route.last(), Some(&[9., 0., 2.]));
    assert_eq!(
        scene.query(&session, 1, "g3d.navNearest", &args[3..], 0.),
        Some(GameAnswer::Point([9., 0., 2.]))
    );
    session
        .step(&[Event::Set(SlotId(0), Input::Int(5))])
        .unwrap();
    scene
        .frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(scene.query(&session, 1, "g3d.navPath", &args, 0.), None);
}

use loom_runtime::{
    access::AccessHost,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
};
struct Host;
impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}
fn render_panel(nodes: &str, width: usize, pixels: Vec<u8>) -> Vec<u8> {
    use loom_runtime::page::{Page, Surface};
    let bytes = compile(&format!(
        r##"Scene3D(camera: .ortho(size: 4,position:[0,0,10],target:[0,0,0]),background:"#000000") {{
        {nodes}
        Panel3D(.texture, width:2) {{ Rect() }}.frame(width:100,height:100).material(.unlit)
    }}.frame(width:100,height:100)"##
    ));
    let session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    let page = Page::open(
        session,
        Surface {
            viewport: Size {
                width: 100.,
                height: 100.,
            },
            ..Default::default()
        },
        &mut Host,
    )
    .unwrap();
    let view = page.snapshot().unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let f = scene
        .frame(&view, root, 0., [100.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(f.panels.len(), 1);
    assert_eq!(f.panels[0].pixels, Some([100, 100]));
    let id = f.panels[0].id;
    let img = loom_raster_3d::Texture::new(width, pixels.len() / (4 * width), pixels).unwrap();
    scene.driver.panel_pictures(&[(id, Some(&img))]);
    let f = scene
        .frame(&view, root, 0., [100.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(f.picture.detail.panels.len(), 1);
    loom_raster_3d::Renderer::default()
        .draw(f.picture, 100, 100)
        .unwrap()
        .pixels
        .to_vec()
}
#[test]
#[allow(non_snake_case)]
fn testAMeshHidesAPanelAndAPanelHidesAMesh() {
    let pixels = render_panel(
        r##"Mesh(.box).size([1,1,0.2]).material(.unlit("#00ff00")).position([-0.5,0,1])
    Mesh(.box).size([1,1,0.2]).material(.unlit("#00ff00")).position([0.5,0,-1])"##,
        1,
        vec![255, 0, 0, 255],
    );
    for (x, color) in [(40, [0, 255, 0, 255]), (60, [255, 0, 0, 255])] {
        let i = (50 * 100 + x) * 4;
        assert_eq!(pixels[i..i + 4], color);
    }
}
#[test]
#[allow(non_snake_case)]
fn testAClearPartShowsWhatIsBehindAndAThinOneMixesWithIt() {
    let pixels = render_panel(
        r##"Mesh(.box).size([4,4,0.2]).position([0,0,-1]).material(.unlit("#0000ff"))"##,
        2,
        vec![0, 0, 0, 0, 128, 0, 0, 128],
    );
    for (x, color) in [(28, [0, 0, 255, 255]), (71, [128, 0, 127, 255])] {
        let i = (50 * 100 + x) * 4;
        assert_eq!(pixels[i..i + 4], color);
    }
}

#[test]
#[allow(non_snake_case)]
fn testAPanelIsDrawnAtItsWidthAndTheRightWayUp() {
    let colors = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
    ];
    let pixels = render_panel("", 2, colors.concat());
    let read = |x: usize, y: usize| {
        let i = (y * 100 + x) * 4;
        &pixels[i..i + 4]
    };
    for ((x, y), color) in [(28, 28), (71, 28), (28, 71), (71, 71)]
        .into_iter()
        .zip(colors)
    {
        assert_eq!(read(x, y), color);
    }
    for (x, y) in [(24, 50), (75, 50), (50, 24), (50, 75)] {
        assert_eq!(read(x, y), [0, 0, 0, 255]);
    }
}

#[test]
#[allow(non_snake_case)]
fn testTapsNameTheNodeOrTheGround() {
    let bytes = compile(
        r#"Scene3D(camera:.perspective(fov:60,position:[0,3,6],target:[0,0,0])) {
        Mesh(.box).id("left").position([-1,0,0])
        Mesh(.box).id("right").position([1,0,0]).hoverable(false)
    }"#,
    );
    let session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    let mut scene = DocumentScene::new(Trust::App);
    scene
        .frame_session(&session, 1, root, 0., [100.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(scene.pointer_hit([35., 50.], false).unwrap().0, "left");
    assert_eq!(scene.pointer_hit([65., 50.], false).unwrap().0, "right");
    let (id, ground) = scene.pointer_hit([50., 50.], false).unwrap();
    assert_eq!(id, "");
    assert!(ground[2].abs() <= 0.01);
    assert!(scene.pointer_hit([50., 0.], false).is_none());
    assert_eq!(scene.pointer_hit([35., 50.], true).unwrap().0, "left");
    assert_eq!(scene.pointer_hit([65., 50.], true).unwrap().0, "");
}

#[test]
fn scene_uploads_packed_and_dynamic_meshes_and_rejects_invalid_indices() {
    let document = compile(
        r#"
state x = 1
Scene3D(shadows: false) {
    Mesh(geometry: ["positions": [0,0,0, 1,0,0, 0,1,0]])
    Mesh(geometry: ["positions": [0,0,0, x,0,0, 0,1,0], "indices": [0,1,2]])
    Mesh(geometry: ["positions": [0,0,0, x,0,0, 0,1,0], "indices": [0,1,3]])
}.frame(width: 64, height: 64)
"#,
    );
    assert!(document.windows(11).any(|s| s == b"loom.mesh1:"));
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(frame.picture.instances.len(), 2);
    for instance in &frame.picture.instances {
        assert_eq!(instance.mesh.indices(), &[0, 1, 2]);
        assert_eq!(instance.mesh.vertices()[0].normal, [0., 0., 1.]);
    }
}

#[test]
fn terrain_tiles_keep_their_indices_and_centered_grid() {
    let document = compile(
        r##"
Scene3D(shadows: false) {
    Terrain(size: [40,40], cell: 0.5, height: .noise(seed: 11, amplitude: 0.8, scale: 3, octaves: 3), colors: [[0,"#304756"],[0.5,"#486b67"],[0.8,"#849475"]])
}.frame(width: 64, height: 64)
"##,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let mesh = &frame.picture.instances[0].mesh;
    assert_eq!(mesh.indices().len(), 40 * 40 * 6);
    let points = mesh.vertices();
    assert!(
        points
            .iter()
            .any(|p| p.position[0] == -10. && p.position[2] == -10.)
    );
    assert!(
        points
            .iter()
            .any(|p| p.position[0] == 10. && p.position[2] == 10.)
    );
    assert!(
        points
            .iter()
            .any(|p| p.position[1] != 0. && p.color != u32::MAX)
    );
}

#[test]
fn scene_particles_use_visible_world_positions_and_frustum_ranking() {
    let document = compile(
        r##"
Scene3D(camera: .ortho(size: 4, position: [0,0,10], target: [0,0,0]), background: "#000000") {
    Particles3D(count: 20000, area: 0.1, life: 60, size: 1).position([500,0,0])
    Particles3D(count: 7).visible(false)
    Particles3D(count: 1, area: 0.1, life: 60, size: 1, lit: false, color: "#ff0000", glyphs: "o").position([1,0,0])
}.frame(width: 100, height: 100)
"##,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    for delta in [0., 0.02] {
        let frame = scene
            .frame_session(
                &session,
                1,
                root,
                delta,
                [100.; 2],
                &mut NoPhysics,
                &mut Rest,
            )
            .unwrap();
        let cards = &frame.picture.detail.particles;
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].code, b'o');
        assert!(!cards[0].lit);
        assert!((cards[0].centre[0] - 1.).abs() < 0.1);
        assert_eq!(cards[0].color[1..], [0., 0.]);
    }
}

#[test]
fn placed_sprite_shader_nodes_composite_in_order_in_each_depth_layer() {
    let document = compile(
        r##"
        shader firstPaint """
        LOOM_INSTANCE(firstPaint) { return half4(instance.args); }
        """
        shader secondPaint """
        LOOM_INSTANCE(secondPaint) { return half4(half3(instance.args.rgb), half(instance.args.w)); }
        """
        shader paintPlace """
        LOOM_PLACE(paintPlace) {
            float4 at = u.args[0];
            return float4x4(float4(u.size.x * at.x, u.size.y * at.y, u.size.y * at.z, at.w),
                             u.args[1], float4(0), float4(1, 0, 0, 0));
        }
        """
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "clear", shadows: false) {
            Sprites3D("firstPaint", [0.5, 0.5, 0.8, 0], [0.5, 0, 0, 0.5], instances: 1, place: "paintPlace", depth: .back)
            Sprites3D("secondPaint", [0.5, 0.5, 0.8, 0], [0, 0, 0.5, 0.5], instances: 1, place: "paintPlace", depth: .back)
            Mesh(.box).size([1, 1, 1]).material(.unlit).color("#00FF00")
            Sprites3D("firstPaint", [0.5, 0.5, 0.16, 0.1], [0.5, 0, 0, 0.5], instances: 1, place: "paintPlace", depth: .front)
            Sprites3D("secondPaint", [0.5, 0.5, 0.16, -0.1], [0, 0, 0.5, 0.5], instances: 1, place: "paintPlace", depth: .front)
            Sprites3D("secondPaint", [-5, -5, 0.2, 0], [1, 1, 1, 1], instances: 1, place: "paintPlace", depth: .front)
        }.frame(width: 100, height: 100)
        "##,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [100.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let mut renderer = loom_raster_3d::Renderer::default();
    let pixels = renderer.draw(frame.picture, 100, 100).unwrap().pixels;
    let pixel = |x: usize, y: usize| {
        let i = (y * 100 + x) * 4;
        &pixels[i..i + 4]
    };
    assert_eq!(pixel(15, 50), [64, 0, 128, 191]);
    assert_eq!(pixel(39, 50), [0, 255, 0, 255]);
    assert_eq!(pixel(50, 50), [64, 64, 128, 255]);
    assert_eq!(pixel(2, 2), [0, 0, 0, 0]);
}

#[test]
fn a_mesh_switches_between_a_shader_and_the_default_for_unknown_materials() {
    let document = compile(
        r#"state mode = 0
shader stripe """
LOOM_MATERIAL(stripe) { return half4(1, 0, 0, 1); }
"""
Scene3D(camera: .ortho(size: 2, position: [0, 0, 5])) {
    Light(.ambient, intensity: 0.8)
    Mesh(.box).material(mode == 0 ? .shader("stripe") : (mode == 1 ? .lit : .unknown))
}"#,
    );
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let mut renderer = loom_raster_3d::Renderer::default();
    for mode in [0, 1, 0, 2, 0] {
        session.step(&[Event::Set(SlotId(0), Input::Int(mode))]).unwrap();
        let frame = scene
            .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        let pixels = renderer.draw(frame.picture, 64, 64).unwrap().pixels;
        let center = (32 * 64 + 32) * 4;
        let expected = if mode == 0 { [255, 0, 0, 255] } else { [163, 163, 163, 255] };
        assert_eq!(&pixels[center..center + 4], expected, "mode {mode}");
    }
}

#[test]
fn material_fragments_share_code_but_keep_their_own_arguments() {
    let document = compile(
        r##"
shader painted """
LOOM_MATERIAL(painted) {
    return half4(u.args[0].x, 0.25, 0, 1);
}
"""
Scene3D(camera: .ortho(size: 4, position: [0,0,10], target: [0,0,0]), background: "clear", shadows: false) {
    Mesh(.box).position([-1,0,0]).material(.shader("painted", args: [0.75]))
    Mesh(.box).position([1,0,0]).material(.shader("painted", args: [0.5]))
}.frame(width: 64, height: 64)
"##,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let mut renderer = loom_raster_3d::Renderer::default();
    let pixels = renderer.draw(frame.picture, 64, 64).unwrap().pixels;
    let left = (32 * 64 + 16) * 4;
    let right = (32 * 64 + 48) * 4;
    assert_eq!(&pixels[left..left + 4], [191, 64, 0, 255]);
    assert_eq!(&pixels[right..right + 4], [128, 64, 0, 255]);
}

#[test]
fn materials_look_the_same_with_any_number_of_lanes() {
    let document = compile(
        r##"
shader rim """
LOOM_MATERIAL(rim) {
    float edge = pow(1 - saturate(dot(surface.normal, surface.view)), 3);
    return half4(half3(surface.color.rgb * u.args[0].x + edge), 1);
}
"""
shader waves """
LOOM_MATERIAL(waves) {
    float sum = 0;
    for (int i = 1; i < 5; i++) { sum += sin(surface.local.x * 9 * i + surface.local.y) / i; }
    return half4(half3(saturate(sum), u.args[0].x, surface.normal.z), 1);
}
"""
Scene3D(camera: .ortho(size: 4, position: [0,0,10], target: [0,0,0]), background: "#102030") {
    Mesh(.sphere).size([3,3,3]).position([-1,0,0]).material(.shader("rim", args: [0.75]))
    Mesh(.sphere).size([3,3,3]).position([1,0,0]).material(.shader("waves", args: [0.5]))
    Mesh(.sphere).size([2,2,2]).position([0,1,2]).material(.shader("waves", args: [0.25]))
}.frame(width: 160, height: 128)
"##,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(
            &session,
            1,
            root,
            0.,
            [160., 128.],
            &mut NoPhysics,
            &mut Rest,
        )
        .unwrap();
    let mut draw = |lanes| {
        let mut renderer = loom_raster_3d::Renderer::default();
        renderer.set_lanes(lanes);
        let image = renderer.draw(frame.picture, 160, 128).unwrap();
        image.pixels.to_vec()
    };
    let expected = draw(1);
    let colors: std::collections::HashSet<_> = expected.as_chunks::<4>().0.iter().collect();
    assert!(colors.len() > 500, "{}", colors.len());
    for lanes in [2, 3, 6, 6, 6] {
        assert!(draw(lanes) == expected, "{lanes} lanes");
    }
}

#[test]
fn scene_picture_is_inside_the_authored_rounded_clip() {
    use loom_runtime::{
        display::{Effect, Grid, Scene, Step},
        layout::{page::PageLayout, tree::Kind},
    };
    let bytes = compile(
        r##"Scene3D(background:"#1d2433"){Mesh(.box)}.frame(width:100,height:100).cornerRadius(12).clip()"##,
    );
    let mut session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let mut layout = PageLayout::default();
    let viewport = Size {
        width: 100.,
        height: 100.,
    };
    layout.show(&mut session, &mut Host, viewport).unwrap();
    let mut scene = Scene::default();
    layout.scene(viewport, Grid::default(), &mut scene);
    let at = scene
        .commands
        .iter()
        .position(|c| {
            matches!(
                c.step,
                Step::Control {
                    kind: Kind::Scene3D,
                    ..
                }
            )
        })
        .unwrap();
    assert!(scene.commands[..at].iter().any(|c|matches!(c.step,Step::Group{effect:Effect::Clip(shell),end} if shell.radii==[12.;4]&&end as usize>at)));
}

#[test]
fn mesh_shadow_flags_reach_the_raster_independently() {
    let document = compile(
        "Scene3D(shadows: true) {
            Mesh(.box).castShadow(false)
            Mesh(.box).receiveShadow(false)
            Mesh(.box)
        }.frame(width: 64, height: 64)",
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let flags: Vec<_> = frame
        .picture
        .instances
        .iter()
        .map(|v| (v.surface.casts, v.surface.receives))
        .collect();
    assert_eq!(flags, [(false, true), (true, false), (true, true)]);
}

#[test]
fn animated_pose_keeps_the_displayed_position_when_retargeted() {
    let document = compile(
        r#"state x = 0
        state size = 1
        Scene3D(shadows: false) {
            Mesh(.box).size([size, 1, 1]).position([x, 0, 0]).animation(duration: 0.2, curve: "linear")
        }.frame(width: 64, height: 64)"#,
    );
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let mut x = |s: &Session<'_>, dt| {
        scene
            .frame_session(s, 1, root, dt, [64.; 2], &mut NoPhysics, &mut Rest)
            .unwrap()
            .picture
            .instances[0]
            .transform[3][0]
    };
    assert_eq!(x(&session, 0.), 0.);
    session
        .step(&[Event::Set(SlotId(0), Input::Int(8))])
        .unwrap();
    assert_eq!(x(&session, 0.), 0.);
    assert_eq!(x(&session, 0.1), 4.);
    session
        .step(&[Event::Set(SlotId(1), Input::Int(2))])
        .unwrap();
    assert_eq!(x(&session, 0.05), 6.);
    session
        .step(&[Event::Set(SlotId(0), Input::Int(2))])
        .unwrap();
    assert_eq!(x(&session, 0.), 6.);
    assert_eq!(x(&session, 0.1), 4.);
    assert_eq!(x(&session, 0.1), 2.);
    assert_eq!(x(&session, 0.01), 2.);
    session.step(&[Event::Set(SlotId(0), Input::Int(10))]).unwrap();
    assert!((x(&session, 0.) - 2.4).abs() < 1e-5);
}

#[test]
fn deformable_meshes_are_drawn_in_world_space_and_keep_their_simulation() {
    let document = compile(
        r#"Scene3D(seed: 9) {
            Group {
                Mesh(.plane).size([2, 1, 0.1]).body3d(.cloth, pinned: true, particles: 30)
                Mesh(.box).size([2, 0.1, 0.1]).body3d(.rope, pinned: true, particles: 14)
                Mesh(.sphere).size([1, 1, 1]).position([3, 2, 0]).body3d(.soft, particles: 24)
            }.position([0, 4, 0])
        }.frame(width: 96, height: 96)"#,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let sample = |scene: &mut DocumentScene, dt| {
        let frame = scene
            .frame_session(&session, 1, root, dt, [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        assert!(frame.lively);
        let items = &frame.picture.instances;
        assert_eq!(items.len(), 3);
        for item in items {
            assert_eq!(item.transform, loom_scene_3d::IDENTITY);
            assert!(item.mesh.vertices().iter().all(|v| v.position[1] > 3.));
        }
        let cloth = items[0].mesh.vertices();
        assert!(cloth.len() > 16 && cloth.len().is_multiple_of(2));
        let (front, back) = cloth.split_at(cloth.len() / 2);
        for (a, b) in front.iter().zip(back) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.normal, b.normal.map(|n| -n));
        }
        assert_eq!(items[1].mesh.indices().len(), 13 * 4 * 6);
        items[2].mesh.vertices()[0].position[1]
    };
    let start = sample(&mut scene, 0.);
    let moved = sample(&mut scene, 1. / 60.);
    assert!(moved < start);
    assert_eq!(sample(&mut scene, 0.), moved);
    assert!(sample(&mut scene, 1. / 60.) < moved);
}

#[test]
fn scene_clock_drives_bodies_and_retires_their_old_handles() {
    let document = compile(
        r#"state visible = true
        Scene3D(gravity: [0, -10, 0]) {
            Mesh(.plane).size([16, 1, 16]).body3d(.static)
            if visible {
                Mesh(.sphere).size(1).position([0, 2, 0]).body3d(.dynamic, velocity: [1, 0, 0])
            }
        }.frame(width: 96, height: 96)"#,
    );
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let mut point = |session: &Session<'_>, dt| {
        let frame = scene
            .frame_session(session, 1, root, dt, [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        let mut changed = frame.snapshot.changed.to_vec();
        changed.sort_unstable();
        changed.dedup();
        assert_eq!(changed.len(), frame.snapshot.changed.len());
        assert_eq!(frame.picture.instances[0].transform[3], [0., 0., 0., 1.]);
        frame.picture.instances.get(1).map(|instance| instance.transform[3])
    };
    assert_eq!(point(&session, 0.), Some([0., 2., 0., 1.]));
    let moved = point(&session, 1. / 30.).unwrap();
    assert!(moved[0] > 0. && moved[1] < 2.);
    assert_eq!(point(&session, 0.), Some(moved));
    for _ in 0..60 {
        let p = point(&session, 1. / 30.).unwrap();
        assert!(p[1] > 0.4);
    }
    session.step(&[Event::Set(SlotId(0), Input::Bool(false))]).unwrap();
    assert_eq!(point(&session, 0.), None);
    session.step(&[Event::Set(SlotId(0), Input::Bool(true))]).unwrap();
    assert_eq!(point(&session, 0.), Some([0., 2., 0., 1.]));
}

#[test]
fn suspension_uses_the_chassis_pose_and_releases_removed_wheels() {
    use loom_scene_3d::GameAnswer;
    let document = compile(
        r#"state car = "car"
        state throttle = 1
        state turn = 1
        state visible = true
        Scene3D(gravity: [0, 0, 0]) {
            Mesh(.plane).size([16, 1, 16]).body3d(.static)
            Mesh(.box).size([1, 0.2, 2]).position([0, 1, 0]).body3d(.vehicle, travel: 0.3).id("car")
            if visible {
                Mesh(.cylinder).size([0.6, 0.1, 0.6]).position([0.6, 0.8, -0.5]).body3d(.wheel, vehicle: "car")
            }
        }.frame(width: 96, height: 96)"#,
    );
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let advance = |scene: &mut DocumentScene, session: &Session<'_>, dt| {
        let frame = scene
            .frame_session(session, 1, root, dt, [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        frame.picture.instances.get(2).map(|w| w.transform[3][1])
    };
    assert_eq!(advance(&mut scene, &session, 0.), Some(0.8));
    assert!(scene.world_action(session.values(), "g3d.drive", &session.state()[..3]));
    assert_eq!(advance(&mut scene, &session, 1. / 30.), Some(0.5));
    assert!(matches!(
        scene.world_query(session.values(), "g3d.vehicle", &session.state()[..1]),
        Some(GameAnswer::Vehicle { wheels: 1, contacts: 0, steer, .. }) if steer == 5.73
    ));
    session.step(&[Event::Set(SlotId(3), Input::Bool(false))]).unwrap();
    assert_eq!(advance(&mut scene, &session, 0.), None);
    assert!(matches!(
        scene.world_query(session.values(), "g3d.vehicle", &session.state()[..1]),
        Some(GameAnswer::Vehicle { wheels: 0, .. })
    ));
}

#[test]
fn joint_waits_for_its_named_body_and_releases_it_on_removal() {
    let document = compile(
        r#"state pinned = true
        Scene3D(gravity: [0, -10, 0]) {
            Mesh(.box).position([0, 1, 0]).body3d(.dynamic).joint3d(to: "pin", kind: .hinge, at: [0, 0.5, 0], axis: [1,0,0], lower: -30, upper: 45)
            if pinned {
                Mesh(.box).position([0, 2, 0]).body3d(.static).id("pin")
            }
        }.frame(width: 96, height: 96)"#,
    );
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let mut height = |session: &Session<'_>| {
        let frame = scene
            .frame_session(session, 1, root, 1. / 30., [96.; 2], &mut NoPhysics, &mut Rest)
            .unwrap();
        frame.picture.instances[0].transform[3][1]
    };
    for _ in 0..10 {
        assert!((height(&session) - 1.).abs() < 0.01);
    }
    session.step(&[Event::Set(SlotId(0), Input::Bool(false))]).unwrap();
    for _ in 0..5 {
        height(&session);
    }
    assert!(height(&session) < 0.9);
}

#[test]
fn scene_camera_and_ray_queries_use_live_shapes_and_declared_layers() {
    use loom_scene_3d::GameAnswer;
    let document = compile(
        r#"state x = 0
        state y = 0
        state startZ = 5
        state x2 = 0
        state y2 = 0
        state endZ = -5
        state include = ["far"]
        state eye = [2, 1, 6]
        state target = [1, 0, 0]
        Scene3D(layers: ["far", "near"]) {
            Mesh(.box).size(2).position([0, 0, 2]).body3d(.static, layer: "near").id("front")
            Mesh(.box).size(2).position([0, 0, -2]).body3d(.static, layer: "far").id("back")
        }.frame(width: 96, height: 96)"#,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    scene.frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest).unwrap();
    let args = session.state();
    for (end, id, z) in [(6, "front", 3.), (7, "back", -1.)] {
        assert_eq!(
            scene.world_query(session.values(), "g3d.raycast", &args[..end]),
            Some(GameAnswer::Ray {
                id: id.to_owned(),
                fraction: None,
                point: [0., 0., z],
                normal: [0., 0., 1.],
            })
        );
    }
    assert_eq!(scene.world_query(session.values(), "g3d.raycast", &args[..5]), None);
    assert!(scene.world_action(session.values(), "g3d.setCamera", &args[7..]));
    let next = scene.frame_session(&session, 1, root, 1. / 60., [96.; 2], &mut NoPhysics, &mut Rest).unwrap();
    assert_eq!(next.picture.view.eye, [2., 1., 6.]);
    assert!(scene.world_action(session.values(), "g3d.setCamera", &[]));
    assert!(scene.driver.camera.override_view.is_none());
}

#[test]
fn scene_motion_queries_return_swept_hits_contacts_and_fixed_time() {
    use loom_scene_3d::GameAnswer;
    let document = compile(
        r#"state radius = 0.5
        state x = 0
        state y = 5
        state z = 0
        state x2 = 0
        state y2 = -5
        state z2 = 0
        state layers = ["floor"]
        state ball = "ball"
        state turn = [0, 2, 0]
        state kick = [1, 0, 0]
        Scene3D(layers: ["floor", "ball"]) {
            Mesh(.box).size([8, 1, 8]).position([0, -0.5, 0]).body3d(.static, layer: "floor").id("floor")
            Mesh(.sphere).size(1).position([0, 0.5, 0]).body3d(.custom, mass: 0.4, layer: "ball").id("ball")
        }.frame(width: 96, height: 96)"#,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let step = |scene: &mut DocumentScene, dt| {
        scene.frame_session(&session, 1, root, dt, [96.; 2], &mut NoPhysics, &mut Rest).unwrap();
    };
    step(&mut scene, 0.);
    let args = session.state();
    let values = session.values();
    assert_eq!(
        scene.world_query(values, "g3d.shapeCast", &args[..8]),
        Some(GameAnswer::Ray {
            id: "floor".into(),
            point: [0., 0.503, 0.],
            normal: [0., 1., 0.],
            fraction: Some(0.45),
        })
    );
    let ball = &args[8..9];
    assert!(scene.world_action(values, "g3d.setSpin", &args[8..10]));
    assert!(matches!(scene.world_query(values, "g3d.body", ball),
        Some(GameAnswer::Body(b)) if b.spin == [0., 2., 0.] && b.mass == 0.4));
    step(&mut scene, 1. / 30.);
    assert_eq!(scene.world_query(values, "g3d.fixedTime", &[]), Some(GameAnswer::Time(0.0333)));
    let Some(GameAnswer::Contacts(contacts)) = scene.world_query(values, "g3d.contacts", ball) else {
        panic!()
    };
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].0, "floor");
    assert!(contacts[0].3 > 0.);
    assert!(scene.world_action(values, "g3d.applyImpulse", &[args[8], args[10]]));
    assert!(matches!(scene.world_query(values, "g3d.body", ball),
        Some(GameAnswer::Body(b)) if b.velocity[0] > 1.));
}

#[test]
fn compiled_follow_camera_constrains_its_target_to_reversed_bounds() {
    let bytes = compile(r#"
Scene3D(camera: .follow("ball", offset: [0, 5, 7], bounds: [[8, 0, 8], [-8, 0, -8]])) {
    Mesh(.sphere).size(0.8).position([0, 1, 0]).id("ball")
}.frame(width: 128, height: 128)
"#);
    let session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [128.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(frame.picture.view.eye, [0., 5., 7.]);
    assert_eq!(scene.driver.camera.rig.bounds_min, Some([-8., 0., -8.]));
    assert_eq!(scene.driver.camera.rig.bounds_max, Some([8., 0., 8.]));
}

#[test]
fn inserted_mesh_draws_before_the_retained_sibling_that_follows_it() {
    let document = compile(r#"
state shown = false
Scene3D(background: "black") {
    if shown { Mesh(.box).position([1, 0, 0]) }
    Mesh(.box).position([2, 0, 0]).id("retained")
}
"#);
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    ).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    for shown in [false, true, false, true] {
        session.step(&[Event::Set(SlotId(0), Input::Bool(shown))]).unwrap();
        let frame = scene.frame_session(&session, 1, root, 0., [80., 80.], &mut NoPhysics, &mut Rest).unwrap();
        let order: Vec<_> = frame.picture.instances.iter().map(|i| i.transform[3][0]).collect();
        assert_eq!(order, if shown { vec![1., 2.] } else { vec![2.] });
    }
}

#[test]
fn follow_camera_leads_a_moving_body_between_fixed_steps() {
    let bytes = compile(r#"
Scene3D(gravity: [0, 0, 0], camera: .follow("ball", offset: [0, 5, 7], smoothing: 0, lookAhead: 0.25)) {
    Mesh(.sphere).size(0.8).body3d(.dynamic, velocity: [4, 0, 0]).id("ball")
}.frame(width: 128, height: 128)
"#);
    let session = Session::open(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let initial = scene.frame_session(&session, 1, root, 0., [128.; 2], &mut NoPhysics, &mut Rest).unwrap();
    assert_eq!(initial.picture.view.eye, [0., 5., 7.]);
    let dt = 1. / 240.;
    let mut expected = scene.driver.camera.rig.clone();
    expected.step([0.; 3], [4., 0., 0.], dt as f32);
    assert!(expected.position()[0] > 0.);
    let next = scene.frame_session(&session, 1, root, dt, [128.; 2], &mut NoPhysics, &mut Rest).unwrap();
    assert_eq!(next.picture.view.eye, [expected.position()[0], 5., 7.]);
}

#[test]
fn group_body_builds_shapes_from_descendant_meshes_and_answers_queries() {
    use loom_scene_3d::GameAnswer;
    let document = compile(
        r#"state name = "cube"
        Scene3D(gravity: [0, 0, 0]) {
            Group {
                Mesh(.box).size(0.64)
            }.position([0, 0.5, 0]).body3d(.dynamic, gravityScale: 0, angularDamping: 0).id("cube")
        }.frame(width: 96, height: 96)"#,
    );
    let session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session.instances().iter().position(|e| e.kind == 24).unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let _ = scene
        .frame_session(&session, 1, root, 0., [96.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    let Some(GameAnswer::Body(body)) =
        scene.world_query(session.values(), "g3d.body", &session.state()[..1])
    else {
        panic!("missing group body");
    };
    assert_eq!(body.position, [0., 0.5, 0.]);
    assert_eq!(body.rotation, [0., 0., 0., 1.]);
    assert!(body.mass > 0.);
}

#[test]
fn document_fills_reuses_compiled_programs_and_invalidates_across_documents() {
    use loom_runtime::display::SceneShader;
    use loom_runtime::identity::InstanceId;
    use loom_scene_3d::{DocumentFills, FillPictures};

    let doc_a = compile(
        r##"
        shader glow """
        LOOM_FILL(glow) {
            float2 uv = position / max(u.targetSize, float2(1.0));
            float wave = 0.5 + 0.5 * sin(uv.x * 6.28318 + u.time);
            return half4(half(wave), 0.25h, 0.5h, 1.0h);
        }
        """
        MetalView("glow").frame(width: 16, height: 16)
        "##,
    );
    let doc_b = compile(
        r##"
        shader glow """
        LOOM_FILL(glow) {
            return half4(0.0h, 1.0h, 0.0h, 1.0h);
        }
        """
        MetalView("glow").frame(width: 16, height: 16)
        "##,
    );
    let session_a = Session::open(
        decode(&doc_a, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let session_b = Session::open(
        decode(&doc_b, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let make_shader = |seconds: f32, moving: bool| SceneShader {
        name: "glow".into(),
        arguments: Default::default(),
        seconds,
        moving,
        passes: Vec::new(),
        blurs: Vec::new(),
        starts: Vec::new(),
        columns: 0,
        textures: [None, None],
        instances: None,
        glyph_atlas: None,
    };

    let mut fills = DocumentFills::default();
    let empty = FillPictures::default();
    fills.begin(&session_a);
    let first = fills
        .render_with_pictures(
            &session_a,
            Some(InstanceId(1)),
            &make_shader(0.0, false),
            [16., 16.],
            1.,
            None,
            &empty,
        )
        .unwrap();
    fills.begin(&session_a);
    let second = fills
        .render_with_pictures(
            &session_a,
            Some(InstanceId(1)),
            &make_shader(0.0, false),
            [16., 16.],
            1.,
            None,
            &empty,
        )
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&first.pixels, &second.pixels));

    fills.begin(&session_a);
    let moved = fills
        .render_with_pictures(
            &session_a,
            Some(InstanceId(1)),
            &make_shader(1.0, true),
            [16., 16.],
            1.,
            None,
            &empty,
        )
        .unwrap();
    let mut fresh = DocumentFills::default();
    fresh.begin(&session_a);
    let expected = fresh
        .render_with_pictures(
            &session_a,
            Some(InstanceId(1)),
            &make_shader(1.0, true),
            [16., 16.],
            1.,
            None,
            &empty,
        )
        .unwrap();
    assert_eq!(moved.pixels.as_ref(), expected.pixels.as_ref());

    fills.begin(&session_b);
    let switched = fills
        .render_with_pictures(
            &session_b,
            Some(InstanceId(2)),
            &make_shader(0.0, false),
            [16., 16.],
            1.,
            None,
            &empty,
        )
        .unwrap();
    assert_eq!(&switched.pixels[..4], &[0, 255, 0, 255]);
}
