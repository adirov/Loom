use super::Tokens;
use loom_glass::control_scenes;
use loom_glass::displacement::Displacement;
use loom_glass::rect_ops;
use loom_glass::segments::SegmentSize;
use loom_glass::tab_lens::TabLens;
use loom_glass::{CaptureFormat, Number, Rect, Scene, Size, Snap};

pub fn d(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

pub fn ds(values: &[f64]) -> String {
    values.iter().map(|v| d(*v)).collect::<Vec<_>>().join(" ")
}

pub fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

pub fn rgba(c: &loom_glass::Rgba) -> [f64; 4] {
    [c.r, c.g, c.b, c.a]
}

pub fn dump(s: &Scene) -> String {
    let mut names: Vec<&str> = Number::ALL
        .iter()
        .filter(|&&n| n != Number::BackdropClarity)
        .map(|n| n.name())
        .collect();
    names.sort_unstable();
    let mut out = vec![
        ds(&[s.canvas.width, s.canvas.height]),
        ds(&[s.scale, s.backdrop_scale, s.margin_width, s.smoothness]),
        s.elements.len().to_string(),
    ];
    for e in &s.elements {
        out.push(format!(
            "{} {}",
            ds(&[
                e.frame.x,
                e.frame.y,
                e.frame.width,
                e.frame.height,
                e.corner_radius,
                e.gradient_ovalization,
                e.stretch.width,
                e.stretch.height
            ]),
            flag(e.continuous)
        ));
    }
    let numbers: Vec<f64> = names.iter().map(|name| s.inputs.num_named(name)).collect();
    out.push(ds(&numbers));
    for key in [
        "BleedColorMatrixFillColor",
        "FaceColorMatrixFillColor",
        "ShadowColorMatrixFillColor",
    ] {
        out.push(match s.inputs.color(key) {
            Some(c) => format!("1 {}", ds(&rgba(&c))),
            None => "0".into(),
        });
    }
    out.push(match s.inputs.shadow_offset {
        Some(p) => format!("1 {}", ds(&[p.x, p.y])),
        None => "0".into(),
    });
    out.push(match &s.rim {
        Some(r) => {
            let mut v = vec![
                r.key_angle,
                r.fill_angle,
                r.key_spread,
                r.fill_spread,
                r.key_height,
                r.fill_height,
                r.key_amount,
                r.fill_amount,
                r.curvature,
                r.diffuse_amount_scale,
                r.diffuse_height_scale,
                r.diffuse_spread_scale,
            ];
            v.extend(rgba(&r.key_color));
            v.extend(rgba(&r.fill_color));
            v.push(r.opacity);
            v.extend(r.matrix);
            v.push(r.clamp);
            format!("1 {}", ds(&v))
        }
        None => "0".into(),
    });
    out.push(match &s.tint {
        Some(t) => {
            let mut v = t.matrix.to_vec();
            v.extend([t.clamp, t.fill_offset]);
            v.extend(t.distances);
            v.extend(t.alphas);
            v.extend(t.bezier);
            format!("1 {}", ds(&v))
        }
        None => "0".into(),
    });
    out.push(match &s.foreground {
        Some(f) => format!(
            "1 {}",
            ds(&[
                f.refraction_amount,
                f.refraction_height,
                f.refraction_offset,
                f.refraction_angle,
                f.aberration_amount,
                f.aberration_height,
                f.aberration_offset,
                f.aberration_angle,
                f.edge_start,
                f.edge_end,
                f.edge_opacity_start,
                f.edge_opacity_end
            ])
        ),
        None => "0".into(),
    });
    let o = &s.render_options;
    let snap = match o.capture_snap {
        Snap::None => "none".to_string(),
        Snap::Nearest => "nearest".to_string(),
        Snap::Down(1.0) => "down".to_string(),
        Snap::Down(k) => format!("down{k}"),
    };
    let format = match o.pyramid_capture_format {
        CaptureFormat::Auto => "auto",
        CaptureFormat::Eight => "8",
        CaptureFormat::Half => "16f",
    };
    out.push(format!(
        "{} {}{} {} {snap} {format}",
        ds(&[
            o.target_gamma,
            o.pyramid_reach,
            o.pyramid_extra_outset,
            o.headroom,
            o.pyramid_apron_k
        ]),
        flag(o.pyramid_covers_stretch),
        flag(o.pyramid_y_up),
        o.pyramid_edge_mode
    ));
    out.push(match &s.shape_transform {
        Some(t) => format!(
            "1 {}",
            ds(&[t.origin.x, t.origin.y, t.scale.width, t.scale.height])
        ),
        None => "0".into(),
    });
    out.push(ds(&[s.origin_px.x, s.origin_px.y]));
    out.join(" ")
}

pub fn dump_displacement(x: Option<&Displacement>) -> String {
    match x {
        Some(x) => format!(
            "{} {} {}",
            dump(&x.scene),
            ds(&[
                rect_ops::min_x(x.lens),
                rect_ops::min_y(x.lens),
                rect_ops::width(x.lens),
                rect_ops::height(x.lens),
                x.height,
                f64::from(x.amount),
                f64::from(x.flex)
            ]),
            flag(x.inside)
        ),
        None => "nil".into(),
    }
}

pub fn rect(t: &mut Tokens) -> Rect {
    let (x, y, width, height) = (t.double(), t.double(), t.double(), t.double());
    Rect::new(x, y, width, height)
}

pub fn controls(t: &mut Tokens) -> String {
    let index = t.int() as usize;
    let frame = rect(t);
    let canvas = Size::new(t.double(), t.double());
    let scale = t.double();
    let names: Vec<&str> = control_scenes::NAMES
        .iter()
        .copied()
        .chain(["missing"])
        .collect();
    let found = control_scenes::scene(names[index % names.len()])
        .map_or_else(|| "nil".into(), |s| dump(&s));
    let lens =
        control_scenes::lens(frame, canvas, scale).map_or_else(|| "nil".into(), |s| dump(&s));
    let mut platters = Vec::new();
    for dark in [true, false] {
        for size in [
            SegmentSize::Large,
            SegmentSize::Regular,
            SegmentSize::ExtraLarge,
        ] {
            for key in [true, false] {
                platters.push(
                    control_scenes::segment_platter(size, dark, key)
                        .map_or_else(|| "nil".into(), |s| dump(&s)),
                );
            }
        }
    }
    format!("{found} ; {lens} ; {}", platters.join("|"))
}

pub fn tab_lens(t: &mut Tokens) -> String {
    let rect4 = rect(t);
    let size = Size::new(t.double(), t.double());
    let (optics, progress) = (t.double(), t.double());
    let lens = TabLens::new(rect4, size, optics, progress);
    let canvas = Size::new(t.double(), t.double());
    let scale = t.double();
    let origin = [t.int(), t.int()];
    let extent = [t.int(), t.int()];
    let edges = lens
        .missed_edges(scale, origin, extent)
        .map(|e| e.map(|v| v.to_string()).join(","))
        .collect::<Vec<_>>()
        .join("/");
    let icons = lens
        .icons(canvas, scale)
        .iter()
        .map(|i| dump_displacement(Some(i)))
        .collect::<Vec<_>>()
        .join("|");
    let whole = TabLens::whole_pixels(lens.rect, scale)
        .map(|v| v.to_string())
        .join(",");
    let (drop, blur, opacity) = lens.inner_shadow();
    [
        lens.scene(canvas, scale)
            .map_or_else(|| "nil".into(), |s| dump(&s)),
        dump_displacement(lens.backdrop(canvas, scale).as_ref()),
        icons,
        whole,
        edges,
        ds(&[
            lens.full_height,
            lens.icon_opacity(),
            lens.magnification(),
            drop,
            blur,
            opacity,
        ]),
    ]
    .join(" ; ")
}
