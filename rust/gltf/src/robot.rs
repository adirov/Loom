use crate::math::V3;
use crate::testing::{Writer, list};

mod clips;
mod geometry;
mod texture;

const PI: f32 = std::f32::consts::PI.next_down();
const Y: V3 = [0., 1., 0.];

const BONES: [(&str, usize, V3); 19] = [
    ("robot", usize::MAX, [0.0, 0.0, 0.0]),
    ("hips", 0, [0.0, 0.95, 0.0]),
    ("spine", 1, [0.0, 1.13, 0.0]),
    ("chest", 2, [0.0, 1.35, 0.0]),
    ("neck", 3, [0.0, 1.57, 0.0]),
    ("head", 4, [0.0, 1.67, 0.0]),
    ("rightUpperArm", 3, [0.25, 1.5, 0.0]),
    ("rightForearm", 6, [0.25, 1.2, 0.0]),
    ("rightHand", 7, [0.25, 0.93, 0.0]),
    ("leftUpperArm", 3, [-0.25, 1.5, 0.0]),
    ("leftForearm", 9, [-0.25, 1.2, 0.0]),
    ("leftHand", 10, [-0.25, 0.93, 0.0]),
    ("rightThigh", 1, [0.12, 0.9, 0.0]),
    ("rightShin", 12, [0.12, 0.5, 0.0]),
    ("rightFoot", 13, [0.12, 0.1, 0.0]),
    ("leftThigh", 1, [-0.12, 0.9, 0.0]),
    ("leftShin", 15, [-0.12, 0.5, 0.0]),
    ("leftFoot", 16, [-0.12, 0.1, 0.0]),
    ("antenna", 5, [0.0, 1.95, 0.0]),
];

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn local(node: usize) -> V3 {
    let (_, parent, world) = BONES[node];
    BONES.get(parent).map_or(world, |p| sub(world, p.2))
}

fn skeleton(w: &mut Writer) {
    for (index, &(name, _, _)) in BONES.iter().enumerate() {
        let mut node = format!(r#"{{"name":"{name}""#);
        let offset = local(index);
        if offset != [0.; 3] {
            node += &format!(r#","translation":{}"#, list(&offset.map(f64::from)));
        }
        let mut children: Vec<_> = (0..BONES.len()).filter(|&j| BONES[j].1 == index).collect();
        if index == 0 {
            children.push(BONES.len());
        }
        if !children.is_empty() {
            node += &format!(r#","children":{}"#, list(&children));
        }
        if index == 18 {
            node += r#","mesh":1"#;
        }
        w.nodes.push(node + "}");
    }
    w.nodes
        .push(r#"{"name":"robotBody","mesh":0,"skin":0}"#.into());
    w.scene_nodes.push(0);
    let joints: Vec<_> = (1..=17).collect();
    let inverse: Vec<_> = joints
        .iter()
        .flat_map(|&i: &usize| {
            let [x, y, z] = BONES[i].2;
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -x, -y, -z, 1.,
            ]
        })
        .collect();
    let accessor = w.floats(&inverse, "MAT4");
    w.extra.push(format!(r#""skins":[{{"name":"robotSkin","joints":{},"inverseBindMatrices":{accessor},"skeleton":0}}]"#,list(&joints)));
}

fn materials(w: &mut Writer) {
    fn linear(rgb: u32) -> String {
        let [b, g, r, _] = rgb.to_le_bytes();
        list(&[r, g, b, 255].map(|c| {
            let n = f64::from(c) / 255.;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        }))
    }
    w.extra
        .push(r#""extensionsUsed":["KHR_materials_unlit"]"#.into());
    w.materials=vec![
        format!(r#"{{"name":"body","pbrMetallicRoughness":{{"baseColorFactor":{},"metallicFactor":0.55,"roughnessFactor":0.35}}}}"#,linear(0xe9eef5)),
        format!(r#"{{"name":"accent","pbrMetallicRoughness":{{"baseColorFactor":{},"metallicFactor":0.15,"roughnessFactor":0.45}}}}"#,linear(0xff8a3d)),
        r#"{"name":"face","pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0.1,"roughnessFactor":0.4}}"#.into(),
        format!(r#"{{"name":"glow","pbrMetallicRoughness":{{"baseColorFactor":{},"metallicFactor":0,"roughnessFactor":1}},"extensions":{{"KHR_materials_unlit":{{}}}}}}"#,linear(0x59f0ff))
    ];
    let view = w.view(&texture::face());
    w.images
        .push(format!(r#"{{"mimeType":"image/png","bufferView":{view}}}"#));
    w.textures.push(r#"{"source":0}"#.into());
}

pub fn robot(binary: bool) -> Vec<u8> {
    let mut w = Writer::default();
    materials(&mut w);
    geometry::meshes(&mut w);
    skeleton(&mut w);
    clips::add(&mut w);
    if binary {
        w.glb()
    } else {
        w.document(true).into_bytes()
    }
}

#[test]
fn both_containers_decode_to_the_same_skinned_robot() {
    use crate::testing::payload;
    use loom_model_payload::{Limits, decode};
    let binary = robot(true);
    assert_eq!(binary, robot(true));
    let bytes = payload(&binary).unwrap();
    assert_eq!(bytes, payload(&robot(false)).unwrap());
    let model = decode(&bytes, Limits::UNTRUSTED).unwrap();
    assert_eq!(model.joints().len(), 19);
    assert_eq!(
        model.joints().iter().map(|j| j.name).collect::<Vec<_>>(),
        [
            "robot",
            "hips",
            "spine",
            "chest",
            "neck",
            "head",
            "antenna",
            "rightUpperArm",
            "rightForearm",
            "rightHand",
            "leftUpperArm",
            "leftForearm",
            "leftHand",
            "rightThigh",
            "rightShin",
            "rightFoot",
            "leftThigh",
            "leftShin",
            "leftFoot"
        ]
    );
    assert_eq!(model.meshes().len(), 5);
    assert_eq!(model.materials().len(), 4);
    assert_eq!(model.textures()[0].rgba.len(), 256 * 128 * 4);
    assert_eq!(
        model
            .clips()
            .iter()
            .map(|clip| clip.name)
            .collect::<Vec<_>>(),
        ["idle", "walk", "run", "wave", "dance", "jump"]
    );
}
