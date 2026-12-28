use crate::builder::{Builder, PixelBox};
use crate::layout::COUNT;
use crate::program::{Binding, Blend, Entry, Format, Shader, Target};
use crate::sdf::SEGMENT_LIMIT;

pub const SIDE: i64 = 64;

static ZEROS: [f32; COUNT] = [0.0; COUNT];
static STORAGE_ZEROS: [f32; (SEGMENT_LIMIT + 1) * 4] = [0.0; (SEGMENT_LIMIT + 1) * 4];

fn zeros(count: usize) -> Binding<'static> {
    Binding::Uniform(&ZEROS[..count])
}

fn draw(
    b: &mut Builder,
    shader: Shader,
    entry: Entry,
    bindings: &[Binding],
    frame: Option<Blend>,
    offscreen: bool,
) {
    if let Some(blend) = frame {
        let area = PixelBox {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        };
        b.draw(shader, entry, bindings, Target::Frame, blend, Some(area));
    }
    if offscreen {
        b.draw(
            shader,
            entry,
            bindings,
            Target::Texture(1, 0),
            Blend::Replace,
            None,
        );
    }
}

fn compute(b: &mut Builder, shader: Shader, entry: Entry, into: i64, bindings: &[Binding]) {
    let step = b.compute(shader, entry, bindings, Target::Texture(into, 0), [8, 8]);
    b.push_step(step);
}

pub fn build(b: &mut Builder) {
    for format in [
        Format::Rgba16Float,
        Format::Rgba8Unorm,
        Format::Rgba16Float,
        Format::R32Float,
    ] {
        b.texture(8, 8, format, 1);
    }
    let input = Binding::Texture(0);
    let glass = [
        input,
        Binding::LinearSampler,
        zeros(332),
        zeros(52),
        input,
        zeros(4),
    ];
    let controls = [
        glass[0],
        glass[1],
        glass[2],
        glass[3],
        glass[4],
        glass[5],
        zeros(84),
        input,
        input,
    ];

    let pyramid = [input, Binding::Target, zeros(16), Binding::LinearSampler];
    compute(b, Shader::Pyramid16, Entry::Capture, 2, &pyramid);
    for entry in [
        Entry::Capture,
        Entry::CopyBase,
        Entry::CopyBlur,
        Entry::Downsample,
    ] {
        compute(b, Shader::Pyramid8, entry, 1, &pyramid);
    }
    compute(
        b,
        Shader::Sdf,
        Entry::PathCS,
        3,
        &[Binding::Storage(&STORAGE_ZEROS), Binding::Target],
    );
    compute(
        b,
        Shader::Sdf,
        Entry::BlurCS,
        3,
        &[zeros(16), Binding::Target, input],
    );
    compute(
        b,
        Shader::Sdf,
        Entry::GradientsCS,
        2,
        &[zeros(16), Binding::Target, input, input],
    );
    compute(
        b,
        Shader::Sdf,
        Entry::RoundedCS,
        2,
        &[zeros(16), Binding::Target],
    );
    compute(
        b,
        Shader::Sdf,
        Entry::ClearCS,
        2,
        &[zeros(16), Binding::Target],
    );
    compute(
        b,
        Shader::Sdf,
        Entry::UnionCS,
        2,
        &[zeros(16), Binding::Target, input, input],
    );
    compute(
        b,
        Shader::Sdf,
        Entry::BorderCS,
        2,
        &[zeros(16), Binding::Target, input],
    );
    for entry in [Entry::SoftenCS, Entry::NormalsCS] {
        compute(
            b,
            Shader::Sdf,
            entry,
            2,
            &[zeros(16), Binding::Target, input],
        );
    }
    compute(
        b,
        Shader::Flood,
        Entry::FloodInitCS,
        1,
        &[zeros(4), Binding::Target, input],
    );
    compute(
        b,
        Shader::Flood,
        Entry::FloodJumpCS,
        1,
        &[zeros(4), Binding::Target, input, input],
    );
    compute(
        b,
        Shader::Flood,
        Entry::FloodFieldCS,
        3,
        &[zeros(4), Binding::Target, input, input],
    );

    draw(
        b,
        Shader::Body,
        Entry::GlassFrag,
        &glass,
        Some(Blend::SourceOver),
        true,
    );
    draw(
        b,
        Shader::Overlay,
        Entry::TintFrag,
        &glass,
        Some(Blend::Replace),
        false,
    );
    draw(
        b,
        Shader::Overlay,
        Entry::RimFrag,
        &glass,
        Some(Blend::Replace),
        false,
    );
    draw(
        b,
        Shader::Controls,
        Entry::VibrantFrag,
        &controls,
        Some(Blend::Replace),
        true,
    );
    draw(
        b,
        Shader::Controls,
        Entry::GroupFrag,
        &controls,
        Some(Blend::Replace),
        false,
    );
    draw(
        b,
        Shader::Controls,
        Entry::OverFrag,
        &controls,
        Some(Blend::SourceOver),
        false,
    );
    draw(b, Shader::Controls, Entry::ClipFrag, &controls, None, true);
    draw(
        b,
        Shader::Controls,
        Entry::DisplaceFrag,
        &controls,
        Some(Blend::Replace),
        false,
    );
    draw(
        b,
        Shader::Controls,
        Entry::ForegroundFrag,
        &controls,
        Some(Blend::SourceOver),
        true,
    );
    let opacity = [input, input, zeros(4)];
    draw(b, Shader::Opacity, Entry::KeepFrag, &opacity, None, true);
    draw(
        b,
        Shader::Opacity,
        Entry::MixFrag,
        &opacity,
        Some(Blend::Replace),
        false,
    );
}
