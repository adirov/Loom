use loom_raster_3d::{
    Contact, Error, Filter, IDENTITY, Light, PointLight, Relief, ShadowMap, ShadowProjection, Surface, Texture, Wrap,
    WrapMode,
};

#[test]
fn texture_sizes_and_alpha_are_checked() {
    for (w, h) in [(0, 1), (1, 0), (usize::MAX, 2), (2, 2)] {
        assert!(matches!(Texture::new(w, h, vec![1, 2, 3, 4]), Err(Error::InvalidTexture)));
    }
    assert!(Texture::sprite(2049, 1, vec![0; 2049 * 4]).is_err());
    let image = Texture::new(2, 1, vec![128, 32, 0, 128, 0, 255, 0, 255]).expect("valid image");
    assert!(!image.is_opaque());
    assert!(image.has_opaque());
    assert_eq!(image.color([0.25, 0.5], Wrap::default()), [1., 0.25, 0., 128. / 255.]);
    assert_eq!(image.sample([f32::NAN, 1.], Wrap::default()), [1.; 4]);
    assert_eq!(image.clamped([f32::NAN, 1.], 0), [0.; 4]);
    assert_eq!(image.at_extent([0.5, 1.], [f32::INFINITY; 2]), [0.; 4]);
}

#[test]
fn wrap_and_filter_at_texel_boundaries() {
    let image = Texture::sprite(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).expect("valid image");
    let red = [1., 0., 0., 1.];
    let green = [0., 1., 0., 1.];
    let both = [0.5, 0.5, 0., 1.];
    let sample = |u, wrap, filter| image.filtered([u, 0.5], [0.; 2], [0.; 2], wrap, filter, false);
    for (mode, expected) in [
        (WrapMode::Clamp, [red, red, both, green, green]),
        (WrapMode::Repeat, [red, both, both, both, red]),
        (WrapMode::Mirror, [green, red, both, green, green]),
    ] {
        let actual = [-0.75, 0., 0.5, 1., 1.25].map(|u| sample(u, mode, Filter::Linear));
        assert_eq!(actual, expected);
    }
    assert_eq!(sample(-0.75, WrapMode::Zero, Filter::Linear), [0.; 4]);
    assert_eq!(sample(0., WrapMode::Zero, Filter::Linear), [0.5, 0., 0., 0.5]);
    assert_eq!(sample(0.49, WrapMode::Clamp, Filter::Nearest), red);
    assert_eq!(sample(0.51, WrapMode::Clamp, Filter::Nearest), green);
    assert_eq!(sample(f32::NAN, WrapMode::Mirror, Filter::Linear), [0.; 4]);
    assert_eq!(
        image.filtered([0., 0.], [1., 0.], [0.; 2], WrapMode::Repeat, Filter::Trilinear, false),
        [128. / 255., 128. / 255., 0., 1.]
    );
    for x in [f32::MAX, f32::MIN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(sample(x, WrapMode::Repeat, Filter::Nearest).into_iter().all(f32::is_finite));
    }
}

#[test]
fn non_power_of_two_mipmap_covers_the_last_pixel() {
    let mut rgba = vec![0; 7 * 3 * 4];
    rgba[20 * 4..].fill(255);
    let image = Texture::sprite(7, 3, rgba).expect("valid image");
    assert_eq!(image.levels(), 3);
    assert_eq!(image.clamped([1., 1.], 1), [28. / 255.; 4]);
    assert_eq!(image.clamped([1., 1.], 2), [9. / 255.; 4]);
}

#[test]
fn sun_point_attenuation_and_contact() {
    let mut light = Light { sun: [0.; 3], ambient: [0.; 3], ..Light::default() };
    let surface = Surface::new(1, 128, 0);
    let up = [0., 1., 0.];
    let value = |light: &Light| light.color([0., 4., 0.], &surface, [1.; 3], 1., [0.; 3], up, None);
    light.points.push(PointLight { position: [0., 2., 0.], range: 4., color: [1.; 3] });
    assert_eq!(value(&light), [0.25; 3]);
    light.contacts.push(Contact::new([0., 0.5, 0.], [0., 1., 0.], 0.25));
    assert_eq!(value(&light), [0.; 3]);
    light.points.clear();
    light.ambient = [1.; 3];
    assert_eq!(value(&light), [0.8; 3]);
    light.sun = [1.; 3];
    light.towards_sun = up;
    assert_eq!(value(&light), [1.8; 3]);
}

#[test]
fn zero_uv_area_preserves_the_normal() {
    let up = [0., 1., 0.];
    let relief = Relief::new([[0.; 3], [1., 0., 0.], [0., 0., 1.]], [up; 3], [[0.; 2]; 3], false);
    assert_eq!(relief.normal(up, [0.5, 1., 0.5], 1.), up);
}

#[test]
fn shadow_map_keeps_holes_and_clears_between_frames() {
    let projection = ShadowProjection { matrix: IDENTITY, texel: 0., bias: 0.001 };
    let mut map = ShadowMap::default();
    map.begin(projection).expect("shadow map");
    let corners = [[-1., -1., 0.25], [1., -1., 0.25], [0., 1., 0.25]];
    map.cast(corners, true, Some(&|w, _, _| w[0] > w[1]));
    assert_eq!(map.visibility([-0.25, 0., 0.5], [0.; 3]), 0.);
    assert_eq!(map.visibility([0.25, 0., 0.5], [0.; 3]), 1.);
    assert_eq!(map.visibility([f32::NAN, 0., 0.5], [0.; 3]), 1.);
    assert_eq!(map.visibility([-0.25, 0., 0.25], [0.; 3]), 1.);
    map.begin(projection).expect("reuse");
    assert_eq!(map.visibility([-0.25, 0., 0.5], [0.; 3]), 1.);
    map.cast(corners, true, None);
    assert_eq!(map.visibility([0.25, 0., 0.5], [0.; 3]), 0.);
}

#[test]
fn plain_linear_surface_uses_the_lights_and_resolves_srgb() {
    use loom_raster_3d::{Instance, Mesh, Renderer, Scene, Vertex};
    let mut scene = Scene::default();
    scene.view.linear = true;
    scene.view.light = Light { sun: [0.; 3], ambient: [0.5; 3], ..Light::linear_default() };
    let vertices = [[-1., -1., 0.5], [3., -1., 0.5], [-1., 3., 0.5]].map(|position| Vertex {
        position,
        normal: [0., 0., 1.],
        color: 0xffff_ffff,
        uv: [0.; 2],
    });
    scene.instances.push(Instance {
        mesh: Mesh::new(vertices.to_vec(), vec![0, 1, 2]).expect("triangle"),
        transform: IDENTITY,
        color: 0xffff_ffff,
        surface: Surface::new(1, 128, 0),
    });
    let mut renderer = Renderer::default();
    let image = renderer.draw(&scene, 1, 1).expect("lit");
    assert_eq!(image.pixels, &[188, 188, 188, 255]);
    scene.instances[0].surface.kind = 0;
    scene.instances[0].color = 0xff99_6633;
    let image = renderer.draw(&scene, 1, 1).expect("unlit");
    assert_eq!(image.pixels, &[0x33, 0x66, 0x99, 255]);
}

#[test]
fn textured_triangle_matches_swift_in_both_color_spaces() {
    use loom_raster_3d::{Instance, Mesh, Renderer, Scene, Vertex};
    let texels = vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
    let mut surface = Surface::new(2, 128, 64);
    surface.texture = Some(Texture::new(2, 2, texels).expect("four texels"));
    let ordinary = [
        [0, 0, 0, 0, 42, 16, 11, 128, 11, 23, 6, 64, 0, 0, 0, 0],
        [0, 0, 0, 0, 63, 32, 63, 255, 63, 93, 63, 255, 0, 0, 0, 0],
        [21, 16, 52, 128, 42, 32, 103, 255, 83, 93, 103, 255, 62, 70, 77, 191],
    ];
    let linear = [
        [0, 0, 0, 0, 101, 63, 51, 128, 52, 77, 36, 64, 0, 0, 0, 0],
        [0, 0, 0, 0, 121, 87, 121, 255, 121, 146, 121, 255, 0, 0, 0, 0],
        [71, 61, 110, 128, 99, 86, 151, 255, 137, 144, 151, 255, 120, 126, 132, 191],
    ];
    let mut renderer = Renderer::default();
    for (is_linear, expected) in [(false, ordinary), (true, linear)] {
        let mut scene = Scene::default();
        scene.view.eye = [0., 0., 3.];
        if is_linear {
            scene.view.linear = true;
            scene.view.light = Light::linear_default();
        }
        let vertices = [[-1., -1.], [1., -1.], [0., 1.]].map(|[x, y]| Vertex {
            position: [x, y, 0.5],
            normal: [0., 0., 1.],
            color: 0xffff_ffff,
            uv: [0.5 + x * 0.5, if is_linear { 0.5 + y * 0.5 } else { 0.5 - y * 0.5 }],
        });
        scene.instances.push(Instance {
            mesh: Mesh::new(vertices.to_vec(), vec![0, 1, 2]).expect("triangle"),
            transform: IDENTITY,
            color: 0xffff_ffff,
            surface: surface.clone(),
        });
        let image = renderer.draw(&scene, 4, 3).expect("mapped");
        assert_eq!(image.pixels, expected.as_flattened());
    }
}

#[test]
fn contact_selection_prefers_the_nearest_four_and_keeps_ties_in_order() {
    let mut light = Light::default();
    let target = [1., -100., 3.];
    assert!(!light.consider_contact([0.; 3], [0.001, 10., 1.], target));
    assert!(!light.consider_contact([0.; 3], [1., f32::NAN, 1.], target));
    let mut candidate = |x: f32| light.consider_contact([x - 1., x, 2.], [x + 1., x + 4., 4.], target);
    for x in [8., 4., -2., 6., 0.] {
        assert!(candidate(x));
    }
    assert!(!candidate(-8.));
    let contacts = [0., 4., -2., 6.].map(|x| Contact::new([x, x + 0.7, 3.], [x, x + 4. - 0.7, 3.], 0.7));
    assert_eq!(light.contacts, contacts);
    light.contacts.clear();
    assert!(light.consider_contact([-10., 0., -10.], [10., 1., 10.], target));
    assert_eq!(light.contacts, [Contact::new([0., 0.45, 0.], [0., 0.55, 0.], 0.45)]);
}

#[test]
fn shader_values_and_seeded_noise_match_swift() {
    use loom_raster_3d::ScalarTexture;
    let values = ScalarTexture::new(2, 1, vec![0.25, -1.5]).expect("values");
    let noise = ScalarTexture::noise(4, 2, 7, Filter::Linear).expect("noise");
    for (uv, value, red) in [
        ([0.375, 0.5], 0.25, 0.8862745),
        ([0.625, 0.75], -1.5, 0.36078432),
        ([0.31, 0.61], 0.25, 0.6731294),
        ([-1.25, 0.25], 0., 0.23921569),
    ] {
        assert_eq!(values.sample(uv, WrapMode::Zero), [value, 0., 0., 1.]);
        assert_eq!(noise.sample(uv, WrapMode::Clamp), [red, 0., 0., 1.]);
    }
    assert_eq!(values.sample([f32::NAN, 0.5], WrapMode::Repeat), [0.; 4]);
    assert!(ScalarTexture::new(1, 1, vec![f32::INFINITY]).is_err());
    assert!(ScalarTexture::new(2, 1, vec![1.]).is_err());
    assert!(ScalarTexture::new(257, 256, vec![0.; 257 * 256]).is_err());
    assert!(ScalarTexture::noise(257, 256, 7, Filter::Nearest).is_ok());
    assert!(ScalarTexture::noise(1, 1, 7, Filter::Trilinear).is_err());
    for (w, h) in [(0, 1), (1, usize::MAX), (2048, 513)] {
        assert!(ScalarTexture::noise(w, h, 7, Filter::Nearest).is_err());
    }
}

#[test]
fn shader_lod_clamps_and_blends_fractional_levels_like_swift() {
    let texture = Texture::sprite(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).expect("pair");
    let sample = |lod| texture.sample_lod([0.25, 0.5], lod, WrapMode::Clamp, Filter::Trilinear, false);
    for lod in [-1., 0., f32::NAN] {
        assert_eq!(sample(lod), [1., 0., 0., 1.]);
    }
    assert_eq!(sample(0.25), [0.8754902, 0.1254902, 0., 1.]);
    assert_eq!(sample(0.5), [0.7509804, 0.2509804, 0., 1.]);
    for lod in [1., 2., f32::INFINITY] {
        assert_eq!(sample(lod), [128. / 255., 128. / 255., 0., 1.]);
    }
}

#[test]
fn clouds_dim_the_sun_but_not_ambient_light_when_choosing_a_glyph() {
    let normal = [0., 1., 0.];
    let mut light = Light {
        towards_sun: normal,
        sun: [1.; 3],
        ambient: [0.25; 3],
        ..Light::default()
    };
    assert!((light.glyph_level([0.; 3], normal, None) - 8.5).abs() < 0.001);
    light.clouds = Some(loom_raster_3d::Clouds::new([1., 12., 0., 1.], [0.; 2]));
    assert!((light.glyph_level([0.; 3], normal, None) - 0.5).abs() < 0.001);
}
