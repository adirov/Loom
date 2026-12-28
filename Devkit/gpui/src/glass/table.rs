use gpui::{EffectFormat, EffectShader};
use std::sync::LazyLock;

const FULL: &str =
    "alias H = f32;\nalias H2 = vec2<f32>;\nalias H3 = vec3<f32>;\nalias H4 = vec4<f32>;\n";
const HALF: &str = "enable f16;\nalias H = f16;\nalias H2 = vec2<f16>;\nalias H3 = vec3<f16>;\nalias H4 = vec4<f16>;\n";
const LAYOUT: &str = include_str!("layout.wgsl");
const GLASS: &str = include_str!("glass.wgsl");
const CONTROLS: &str = include_str!("controls.wgsl");
const PYRAMID: &str = include_str!("pyramid.wgsl");
const SDF: &str = include_str!("sdf.wgsl");
const OPACITY: &str = include_str!("opacity.wgsl");
const FLOOD: &str = include_str!("flood.wgsl");

fn leak(parts: &[&str]) -> &'static str {
    Box::leak(parts.concat().into_boxed_str())
}

fn plain(label: &'static str, source: &'static str) -> EffectShader {
    EffectShader {
        label,
        source,
        half_source: None,
    }
}

fn full(label: &'static str, parts: &[&str]) -> EffectShader {
    plain(label, leak(&[&[FULL], parts].concat()))
}

fn both(label: &'static str, parts: &[&str]) -> EffectShader {
    EffectShader {
        half_source: Some(leak(&[&[HALF], parts].concat())),
        ..full(label, parts)
    }
}

fn pyramid(format: &str) -> EffectShader {
    both("glass pyramid", &[&PYRAMID.replace("DST_FORMAT", format)])
}

static SHADERS: LazyLock<[EffectShader; 8]> = LazyLock::new(|| {
    [
        both("glass body", &[LAYOUT, GLASS]),
        full("glass overlay", &[LAYOUT, GLASS]),
        both("glass controls", &[LAYOUT, GLASS, CONTROLS]),
        pyramid("rgba8unorm"),
        pyramid("rgba16float"),
        plain("glass sdf", SDF),
        plain("glass opacity", OPACITY),
        plain("glass flood", FLOOD),
    ]
});

pub fn shader(number: u32) -> Option<EffectShader> {
    SHADERS.get(number.checked_sub(1)? as usize).copied()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    Sampled,
    Loaded,
    Sampler,
    Uniform(usize),
    Storage(usize),
    Output(EffectFormat),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Compute(&'static str),
    Draw(&'static str, &'static str),
}

#[derive(Debug)]
pub struct Entry {
    pub shader: u32,
    pub number: u32,
    pub kind: Kind,
    pub slots: &'static [Slot],
}

use Slot::{Loaded, Output, Sampled, Sampler, Storage, Uniform};

const GLASS_SLOTS: &[Slot] = &[
    Sampled,
    Sampler,
    Uniform(332),
    Uniform(52),
    Sampled,
    Uniform(4),
];
const CONTROL_SLOTS: &[Slot] = &[
    Sampled,
    Sampler,
    Uniform(332),
    Uniform(52),
    Sampled,
    Uniform(4),
    Uniform(84),
    Sampled,
    Loaded,
];
const PYRAMID8: &[Slot] = &[
    Sampled,
    Output(EffectFormat::Rgba8Unorm),
    Uniform(16),
    Sampler,
];
const PYRAMID16: &[Slot] = &[
    Sampled,
    Output(EffectFormat::Rgba16Float),
    Uniform(16),
    Sampler,
];
const SEEDS: Slot = Output(EffectFormat::Rgba8Unorm);
const SCALAR: Slot = Output(EffectFormat::R32Float);
const FIELD: Slot = Output(EffectFormat::Rgba16Float);
const OPACITY_SLOTS: &[Slot] = &[Sampled, Sampled, Uniform(4)];

const fn compute(shader: u32, number: u32, name: &'static str, slots: &'static [Slot]) -> Entry {
    Entry {
        shader,
        number,
        kind: Kind::Compute(name),
        slots,
    }
}

const fn draw(shader: u32, number: u32, names: [&'static str; 2], slots: &'static [Slot]) -> Entry {
    Entry {
        shader,
        number,
        kind: Kind::Draw(names[0], names[1]),
        slots,
    }
}

pub const ENTRIES: &[Entry] = &[
    draw(1, 1, ["canvas_vert", "glass_frag"], GLASS_SLOTS),
    draw(2, 2, ["canvas_vert", "tint_frag"], GLASS_SLOTS),
    draw(2, 3, ["canvas_vert", "rim_frag"], GLASS_SLOTS),
    draw(3, 4, ["canvas_vert", "vibrant_frag"], CONTROL_SLOTS),
    draw(3, 5, ["canvas_vert", "group_frag"], CONTROL_SLOTS),
    draw(3, 6, ["canvas_vert", "over_frag"], CONTROL_SLOTS),
    draw(3, 7, ["canvas_vert", "clip_frag"], CONTROL_SLOTS),
    draw(3, 8, ["canvas_vert", "displace_frag"], CONTROL_SLOTS),
    draw(3, 9, ["canvas_vert", "foreground_frag"], CONTROL_SLOTS),
    compute(4, 10, "lg_capture", PYRAMID8),
    compute(4, 11, "lg_copy_base", PYRAMID8),
    compute(4, 12, "lg_copy_blur", PYRAMID8),
    compute(4, 13, "lg_downsample", PYRAMID8),
    compute(5, 10, "lg_capture", PYRAMID16),
    compute(5, 11, "lg_copy_base", PYRAMID16),
    compute(5, 12, "lg_copy_blur", PYRAMID16),
    compute(5, 13, "lg_downsample", PYRAMID16),
    compute(6, 14, "path_cs", &[Storage(8196), SCALAR]),
    compute(6, 15, "blur_cs", &[Uniform(16), SCALAR, Loaded]),
    compute(6, 16, "gradients_cs", &[Uniform(16), FIELD, Loaded, Loaded]),
    compute(6, 17, "rounded_cs", &[Uniform(16), FIELD]),
    compute(6, 18, "clear_cs", &[Uniform(16), FIELD]),
    compute(6, 19, "union_cs", &[Uniform(16), FIELD, Loaded, Loaded]),
    compute(6, 20, "border_cs", &[Uniform(16), FIELD, Loaded]),
    draw(7, 21, ["area_vert", "keep_frag"], OPACITY_SLOTS),
    draw(7, 22, ["area_vert", "mix_frag"], OPACITY_SLOTS),
    compute(8, 23, "flood_init_cs", &[Uniform(4), SEEDS, Loaded]),
    compute(8, 24, "flood_jump_cs", &[Uniform(4), SEEDS, Loaded, Loaded]),
    compute(
        8,
        25,
        "flood_field_cs",
        &[Uniform(4), SCALAR, Loaded, Loaded],
    ),
    compute(6, 26, "soften_cs", &[Uniform(16), FIELD, Loaded]),
    compute(6, 27, "normals_cs", &[Uniform(16), FIELD, Loaded]),
];

pub fn entry(shader: u32, number: u32) -> Option<&'static Entry> {
    ENTRIES
        .iter()
        .find(|entry| entry.shader == shader && entry.number == number)
}
