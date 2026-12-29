#![forbid(unsafe_code)]
use loom_scene_3d::*;
#[test]
fn cancellation_and_underflow() {
    for scale in [1f32, 1e-20, 1e20] {
        let m = Submesh::new(
            vec![[0.; 3], [scale, 0., 0.], [0., scale, 0.]],
            vec![],
            vec![0, 1, 2],
            Trust::App,
        )
        .unwrap();
        assert_eq!(m.normals, [[0., 0., 1.]; 3]);
        let m = Submesh::new(m.positions, vec![], vec![0, 1, 2, 0, 2, 1], Trust::App).unwrap();
        assert_eq!(m.normals, [[0., 1., 0.]; 3])
    }
}
#[test]
fn damaged_and_over_budget() {
    assert!(Submesh::new(vec![[0.; 3]; 25001], vec![], vec![], Trust::Untrusted).is_err());
    assert!(Submesh::new(vec![[0.; 3]], vec![], vec![0; 35001 * 3], Trust::Untrusted).is_err());
    for bad in [vec![1], vec![0, 0, u32::MAX], vec![0, 1, 2]] {
        assert!(Submesh::new(vec![[0.; 3]], vec![], bad, Trust::App).is_err())
    }
    for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(Submesh::new(vec![[x; 3]], vec![], vec![], Trust::User).is_err())
    }
}

#[test]
fn generated_and_model_meshes_keep_their_render_attributes() {
    use loom_terrain_particles::{Mesh, primitives::Primitive};
    let mut mesh = Mesh::default();
    Primitive::Box.build(&mut mesh).unwrap();
    let original = mesh.clone();
    let mesh = generated_mesh(mesh, Trust::App).unwrap();
    assert_eq!(mesh.indices(), original.indices);
    for (v, other) in mesh.vertices().iter().zip(original.vertices) {
        assert_eq!(v.position, other.position);
        assert_eq!(v.color, other.color);
        assert_eq!(
            loom_terrain_particles::Vertex::pack_normal(v.normal),
            other.normal
        );
    }
    let mut sub = Submesh::new(
        vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]],
        vec![],
        vec![0, 1, 2],
        Trust::App,
    )
    .unwrap();
    sub.colors = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    sub.uv = vec![[0., 0.], [1., 0.], [0., 1.]];
    let mesh = sub.into_raster_mesh(Trust::App).unwrap();
    assert_eq!(mesh.indices(), [0, 1, 2]);
    let v = mesh.vertices()[2];
    assert_eq!(v.color.to_le_bytes(), [9, 10, 11, 12]);
    assert_eq!(v.uv, [0., 1.]);
    assert_eq!(v.normal, [0., 0., 1.]);
}

fn two_meshes() -> Vec<u8> {
    let mut words = vec![0x334d4754, 1, 1, 0, 2];
    words.extend([
        1f32.to_bits(),
        0,
        0,
        1f32.to_bits(),
        0,
        0.5f32.to_bits(),
        u32::MAX,
        1,
        1,
    ]);
    for x in [0f32, 4.] {
        words.extend([3, 1, 0, 0]);
        words.extend([x, 0., 0., x + 1., 0., 0., x, 1., 0.].map(f32::to_bits));
        words.extend([0, 1, 2]);
    }
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[test]
fn arriving_model_replaces_all_submeshes_in_one_snapshot() {
    let bytes = two_meshes();
    let model = loom_model_payload::decode(&bytes, Trust::App.payload_limits()).unwrap();
    let asset = ModelAsset::prepare(&model, Trust::App).unwrap();
    let mut d = Driver::new(Trust::App);
    let id = Id {
        index: 0,
        generation: 1,
    };
    let f = d.frame(
        0.,
        [60.; 2],
        &[
            Command::Add(None, Node::default()),
            Command::Model(id, Some(7)),
        ],
        &mut NoPhysics,
        &mut Rest,
    );
    assert!(f.picture.instances.is_empty());
    d.model_asset(7, Some(asset)).unwrap();
    let f = d.frame(0., [60.; 2], &[], &mut NoPhysics, &mut Rest);
    assert_eq!(f.picture.instances.len(), 2);
    assert_eq!(f.snapshot.get(id).unwrap().bounds.unwrap().hi, [5., 1., 0.]);
    assert_eq!(f.picture.instances[0].mesh.indices(), [0, 1, 2]);
    assert_eq!(
        f.picture.instances[1].mesh.vertices()[0].position,
        [4., 0., 0.]
    );
    assert!(
        f.picture
            .instances
            .iter()
            .all(|i| i.color == 0xff0000ff && !i.surface.culls && i.surface.flips_back)
    );
    d.model_asset(7, None).unwrap();
    let f = d.frame(0., [60.; 2], &[], &mut NoPhysics, &mut Rest);
    assert!(f.picture.instances.is_empty());
    assert!(f.snapshot.get(id).unwrap().bounds.is_none());
}

#[test]
fn source_scopes_trust_and_replacement_isolate_shared_models() {
    use std::sync::Arc;
    let mut library = ModelLibrary::default();
    let bytes: Arc<[u8]> = two_meshes().into();
    library.register("hero", Some(bytes.clone()));
    assert!(library.registered("hero"));
    let app = library.asset("hero", None, None, Trust::App).unwrap();
    let same = library.asset("hero", None, None, Trust::App).unwrap();
    assert!(Arc::ptr_eq(&app, &same));
    assert!(matches!(
        library.asset("hero", Some("page"), None, Trust::User),
        Err(AssetError::Missing)
    ));
    let scoped = library
        .asset("hero", Some("page"), Some(&bytes), Trust::User)
        .unwrap();
    assert!(!Arc::ptr_eq(&app, &scoped));
    let mut restricted = Driver::new(Trust::User);
    assert!(restricted.model_resource(0, Some(app)).is_err());
    restricted.model_resource(0, Some(scoped)).unwrap();
    library.register("hero", Some(Arc::from([0u8])));
    assert_eq!(library.cached(), (0, 0));
    assert!(matches!(
        library.asset("hero", None, None, Trust::User),
        Err(AssetError::Payload(_))
    ));
    library.register("hero", None);
    assert!(!library.registered("hero"));
    for i in 0..70 {
        library
            .asset("hero", Some(&i.to_string()), Some(&bytes), Trust::App)
            .unwrap();
    }
    assert_eq!(library.cached().0, ModelLibrary::MAX_ASSETS);
    assert!(library.cached().1 <= ModelLibrary::MAX_BYTES);
    assert!(library.asset("hero", Some("0"), None, Trust::App).is_err());
    library.clear_cache();
    assert_eq!(library.cached(), (0, 0));
}

#[test]
fn built_in_models_fit_the_preview_limits_and_retain_their_animation_tracks() {
    use loom_model_payload::{Limits, decode};
    let bytes = loom_scene_3d::demo_model(false);
    let hero = decode(&bytes, Limits::UNTRUSTED).unwrap();
    assert_eq!(hero.encoded(), bytes);
    assert_eq!(hero.joints().len(), 13);
    assert_eq!(hero.meshes().len(), 1);
    assert_eq!(hero.meshes()[0].positions.rows::<3>().len(), 14 * 24);
    assert_eq!(hero.textures()[0].rgba.len(), 64 * 64 * 4);
    assert_eq!(
        hero.clips().iter().map(|c| c.name).collect::<Vec<_>>(),
        ["idle", "walk", "run", "jump"]
    );
    assert_eq!(hero.clips()[2].events[1].time, 0.375);
    assert_eq!(hero.clips()[3].events[0].name, "takeoff");
    let bytes = loom_scene_3d::demo_model(true);
    let rig = decode(&bytes, Limits::UNTRUSTED).unwrap();
    assert_eq!(rig.encoded(), bytes);
    assert_eq!(rig.joints().len(), 26);
    assert_eq!(rig.joints()[13].name, "thigh_L");
    assert_eq!(rig.joints()[25].parent, 24);
    assert_eq!(rig.meshes().len(), 4);
    assert_eq!(
        rig.meshes()
            .iter()
            .map(|m| m.positions.rows::<3>().len())
            .sum::<usize>(),
        20 * 24
    );
    assert_eq!(
        rig.clips().iter().map(|c| c.name).collect::<Vec<_>>(),
        ["walk", "jog", "idle", "breathe"]
    );
    for clip in rig.clips() {
        assert_eq!(clip.tracks.len(), 26);
        for track in &clip.tracks {
            assert_eq!(
                track.rotations.rows::<4>().first(),
                track.rotations.rows::<4>().last()
            );
            assert_eq!(
                track.translations.rows::<3>().first(),
                track.translations.rows::<3>().last()
            );
        }
    }
}
