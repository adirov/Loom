use loom_glass::disc_placement::{Ease, Placement, Term, Weighted, noise};
use loom_glass::frame_grid::FrameGrid;
use loom_glass::layout::BACKDROP_CLARITY;
use loom_glass::lens::SegmentedLens;
use loom_glass::lens_motion::LensSprings;
use loom_glass::press::{Press, PressState};
use loom_glass::rect_ops;
use loom_glass::sdf::{self, Step};
use loom_glass::segments::{SegmentSize, SegmentedLayout};
use loom_glass::spring::{Spring, SpringValue};
use loom_glass::tab_ink;
use loom_glass::tint_rule;
use loom_glass::{
    Capture, CaptureFormat, Foreground, PyramidPlan, Recipe, Rgba, ShapeTransform, Snap, Style,
    blur_fill_opacities, flags, hdr_factor, pack, pack_foreground, pack_rim, pack_tint, sdf_args,
    shadow_vibrancy_contribution,
};
use loom_glass::{Point, Rect, Size};
use std::io::{self, BufRead, BufWriter, Write};

struct Tokens<'a>(std::str::SplitWhitespace<'a>);

impl<'a> Tokens<'a> {
    fn word(&mut self) -> &'a str {
        self.0.next().expect("a token")
    }

    fn next_word(&mut self) -> Option<&'a str> {
        self.0.next()
    }

    fn double(&mut self) -> f64 {
        f64::from_bits(u64::from_str_radix(self.word(), 16).expect("hex bits"))
    }

    fn optional_double(&mut self) -> Option<f64> {
        let word = self.word();
        (word != "-").then(|| f64::from_bits(u64::from_str_radix(word, 16).expect("hex bits")))
    }

    fn optional_int(&mut self) -> Option<i64> {
        let word = self.word();
        (word != "-").then(|| word.parse().expect("an integer"))
    }

    fn int(&mut self) -> i64 {
        self.word().parse().expect("an integer")
    }

    fn flag(&mut self) -> bool {
        self.word() == "1"
    }

    fn doubles(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.double()).collect()
    }
}

fn d(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn ds(values: &[f64]) -> String {
    values.iter().map(|&v| d(v)).collect::<Vec<_>>().join(" ")
}

fn b(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

fn opt(value: Option<f64>) -> String {
    value.map_or_else(|| "-".into(), d)
}

fn rect(r: Rect) -> String {
    ds(&[r.x, r.y, r.width, r.height])
}

fn point(p: Point) -> String {
    ds(&[p.x, p.y])
}

fn spring(t: &mut Tokens) -> Spring {
    Spring::new(t.double(), t.double())
}

fn press_state(s: &PressState) -> String {
    [
        d(s.scale),
        point(s.glow_center),
        d(s.glow_size),
        d(s.glow_base_size),
        d(s.glow_limit),
        b(s.glow_is_white).into(),
        d(s.glow_opacity),
        d(s.big_glow_opacity),
        b(s.active).into(),
    ]
    .join(" ")
}

fn grid(t: &mut Tokens) -> Option<FrameGrid> {
    match t.word() {
        "n" => None,
        "p" => Some(FrameGrid::new(t.double(), t.double())),
        _ => {
            let count = t.int() as usize;
            FrameGrid::from_targets(&t.doubles(count))
        }
    }
}

fn pt(t: &mut Tokens) -> Point {
    Point::new(t.double(), t.double())
}

fn ints(values: &[i64]) -> String {
    values
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn floats(values: &[f32]) -> String {
    values
        .iter()
        .map(|v| format!("{:08x}", v.to_bits()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn scene(t: &mut Tokens) -> String {
    let dark = t.flag();
    let style = if t.flag() {
        Style::Clear
    } else {
        Style::Regular
    };
    let key_window = t.flag();
    let subdued = t.flag();
    let interacting = t.flag();
    let tint = t.flag().then(|| Recipe::system_blue_tint(dark, t.double()));
    let smoothness = t.double();
    let recipe = Recipe {
        dark,
        style,
        key_window,
        subdued,
        interacting,
        tint,
        smoothness,
        elevation: None,
    };
    let canvas = Size::new(t.double(), t.double());
    let (scale, layer) = (t.double(), t.double());
    let count = t.int();
    let mut frames = Vec::new();
    for _ in 0..count {
        frames.push((
            Rect::new(t.double(), t.double(), t.double(), t.double()),
            t.double(),
        ));
    }
    let mut scene = recipe.scene("x", canvas, scale, &frames, layer);
    for _ in 0..t.int() {
        let i = t.int() as usize;
        scene.elements[i].continuous = t.flag();
        scene.elements[i].gradient_ovalization = t.double();
        scene.elements[i].stretch = Size::new(t.double(), t.double());
    }
    for _ in 0..t.int() {
        let name = t.word();
        scene.inputs.numbers.set_named(name, t.optional_double());
    }
    for _ in 0..t.int() {
        let key = t.word();
        scene.inputs.colors.set(
            key,
            Rgba::new(t.double(), t.double(), t.double(), t.double()),
        );
    }
    if t.flag() {
        scene.inputs.shadow_offset = Some(Point::new(t.double(), t.double()));
    }
    scene.backdrop_scale = t.double();
    scene.margin_width = t.double();
    scene.scale = t.double();
    if t.flag()
        && let Some(rim) = scene.rim.as_mut()
    {
        rim.opacity = 0.0;
    }
    let o = &mut scene.render_options;
    o.capture_snap = Snap::parse(t.word());
    o.pyramid_apron_k = t.double();
    o.pyramid_reach = t.double();
    o.pyramid_extra_outset = t.double();
    o.pyramid_covers_stretch = t.flag();
    o.pyramid_y_up = t.flag();
    o.pyramid_capture_format = CaptureFormat::parse(t.word());
    o.pyramid_no_base_mip = t.int();
    o.headroom = t.double();
    o.target_gamma = t.double();
    scene.shape_transform = t.flag().then(|| ShapeTransform {
        origin: Point::new(t.double(), t.double()),
        scale: Size::new(t.double(), t.double()),
    });
    scene.origin_px = Point::new(t.double(), t.double());
    let capture = Capture::new(&scene);
    let plan = PyramidPlan::new(&scene);
    let u = scene.union_frame();
    let mut out = vec![
        ds(&[u.x, u.y, u.width, u.height]),
        format!(
            "{} {} {} {}",
            point(capture.origin_points),
            capture.width,
            capture.height,
            d(capture.texels_per_point)
        ),
    ];
    let g = plan.geometry();
    out.push(
        [
            d(plan.c),
            d(plan.cpx),
            b(plan.downsample_capture).into(),
            b(plan.y_up).into(),
            ints(&plan.window_texels),
            ints(&plan.cap_origin),
            ints(&plan.cap_size),
            ints(&plan.l0_origin),
            ints(&plan.dst0),
            b(plan.no_base_mip).into(),
            plan.mips.to_string(),
            plan.n_top.to_string(),
            d(plan.radius_l0),
            d(plan.apron),
            plan.grid.to_string(),
            b(plan.capture_half).into(),
            ds(&plan.extent),
            b(plan.skips_pyramid()).into(),
            ints(&plan.pyramid_bounds()),
            b(plan.capture_lossy_by_rule()).into(),
            b(plan.pyramid_lossy_by_rule()).into(),
            ints(&plan.tex_coord_base()),
            ints(&plan.cap_origin_canvas()),
            ints(&plan.l0_origin_canvas()),
            ints(&plan.stored_size()),
            point(g.origin_points),
            g.width.to_string(),
            g.height.to_string(),
            d(g.texels_per_point),
        ]
        .join(" "),
    );
    let i = &scene.inputs;
    let (lighten, darken, normal) = blur_fill_opacities(i);
    out.push(format!(
        "{} {} {} {} {}",
        flags(i).name(),
        d(hdr_factor(i, scene.render_options.headroom)),
        ds(&[lighten, darken, normal]),
        d(shadow_vibrancy_contribution(i)),
        d(PyramidPlan::max_blur_radius_points(i))
    ));
    if !scene.elements.is_empty() {
        out.push(floats(&pack(&scene, &capture)[..BACKDROP_CLARITY]));
        out.push(floats(&pack(&scene, &g)[..BACKDROP_CLARITY]));
        let (arg, tr, arg2) = sdf_args(&scene.elements[0]);
        out.push(format!(
            "{} {} {}",
            floats(&arg),
            floats(&tr),
            floats(&arg2)
        ));
    }
    let gamma = scene.render_options.target_gamma;
    if let Some(tint) = &scene.tint {
        out.push(format!(
            "{} {}",
            floats(&pack_tint(tint, gamma, false)),
            floats(&pack_tint(tint, gamma, true))
        ));
    }
    if let Some(rim) = &scene.rim {
        out.push(floats(&pack_rim(rim, t.double(), gamma)));
    }
    let foreground = match t.word() {
        "n" => Foreground::none(),
        "l" => Foreground::content_lensing(),
        _ => Foreground::default(),
    };
    out.push(floats(&pack_foreground(
        &foreground,
        scene.scale,
        capture.width,
        capture.height,
    )));
    let pixels = Rect::new(t.double(), t.double(), t.double(), t.double());
    out.push(ints(&Foreground::content_offscreen(pixels)));
    out.push(d(Recipe::edge_highlight(scene.scale)));
    out.join(" ")
}

fn model(t: &mut Tokens) -> String {
    match t.word() {
        "ev" => {
            let s = spring(t);
            let (d0, v0, tau) = (t.double(), t.double(), t.double());
            let (dist, vel) = s.evaluate(d0, v0, tau);
            ds(&[dist, vel, s.omega0(), s.stiffness(), s.damping()])
        }
        "st" => {
            let s = spring(t);
            let (d0, v0, eps) = (t.double(), t.double(), t.double());
            d(s.settle_time(d0, v0, eps))
        }
        "fx" => {
            let s = Spring::flex(t.double());
            ds(&[s.response, s.damping_fraction])
        }
        "sv" => {
            let start = t.double();
            let mut v = SpringValue::new(start, spring(t));
            let mut out = Vec::new();
            while let Some(word) = t.next_word() {
                match word {
                    "R" => {
                        let (target, s, at, q) = (t.double(), spring(t), t.double(), t.double());
                        v.retarget(target, s, at, q);
                    }
                    "E" => v.end(t.double()),
                    "S" => {
                        let (x, velocity, at) = (t.double(), t.double(), t.double());
                        v.set(x, velocity, at);
                    }
                    _ => {
                        let time = t.double();
                        let word = t.word();
                        let steps = (word != "-").then(|| word.parse::<i64>().expect("steps"));
                        out.push(format!(
                            "{} {}{}{}",
                            ds(&[
                                v.value(time),
                                v.raw_value(time),
                                v.velocity(time),
                                v.displacement(time),
                                v.value_at_step(time, steps),
                                v.raw_value_at_step(time, steps)
                            ]),
                            b(v.ended(time)),
                            b(v.ended_at_step(time, steps)),
                            b(v.is_settled(time, 1e-3))
                        ));
                    }
                }
            }
            out.join(" ")
        }
        "pr" => {
            let mut press = if t.word() == "w" {
                Press::sized(t.double(), t.double())
            } else {
                let (scale, glow, big) = (t.double(), t.double(), t.double());
                Press::new(scale, glow, big, spring(t), spring(t))
            };
            press.settle_epsilon = (t.double(), t.double());
            press.presentation_leaks = t.flag();
            press.drag_glow_distance = t.double();
            press.release_cutoff = t.optional_double();
            press.next_press_unanimated = t.flag();
            press.press_lead = t.double();
            press.glow_base_size = t.double();
            press.frame_grid = grid(t);
            let mut out = Vec::new();
            while let Some(word) = t.next_word() {
                match word {
                    "P" => press.press(Point::new(t.double(), t.double()), t.double()),
                    "D" => press.drag(Point::new(t.double(), t.double()), t.double()),
                    "U" => press.end_press(Point::new(t.double(), t.double()), t.double()),
                    "F" => {
                        if let Some(g) = grid(t) {
                            press.follow(&g);
                        }
                    }
                    _ => out.push(format!(
                        "{} {}{}",
                        press_state(&press.state(t.double())),
                        b(press.is_pressed()),
                        b(press.dropped_on_release())
                    )),
                }
            }
            out.join(" ")
        }
        "gs" => {
            let (width, height, scale) = (t.double(), t.double(), t.double());
            let lens = Rect::new(t.double(), t.double(), t.double(), t.double());
            let stretch = t.flag().then(|| Size::new(t.double(), t.double()));
            let canvas = Size::new(t.double(), t.double());
            let (little, big) = Press::glow_levels(width);
            let a = Press::lens_source_size(lens, scale);
            let c = Press::tab_lens_source_size(lens, stretch, canvas, scale);
            let (sigma, amplitude) = Press::little_glow_shadow(width);
            ds(&[
                Press::glow_side(width, height),
                Press::pressed_scale_for(width, height),
                little,
                big,
                a.width,
                a.height,
                c.width,
                c.height,
                sigma,
                amplitude,
                Press::release_cutoff_for(width).unwrap_or(-1.0),
            ])
        }
        "fg" => {
            let mut out = Vec::new();
            let derived = t.word() == "t";
            let mut g = if derived {
                let count = t.int() as usize;
                match FrameGrid::from_targets(&t.doubles(count)) {
                    Some(made) => made,
                    None => return "nil".into(),
                }
            } else {
                FrameGrid::new(t.double(), t.double())
            };
            if derived {
                out.push(ds(&[g.origin, g.period]));
            }
            g.callback_window = t.double();
            g.start_offset = t.double();
            while let Some(word) = t.next_word() {
                match word {
                    "N" => {
                        let (target, stamp, period, limit) =
                            (t.double(), t.double(), t.optional_double(), t.int());
                        g.note_frame(target, stamp, period, limit as usize);
                    }
                    "L" => g.link_times = (0..g.known.len()).map(|i| i as f64 * 0.0167).collect(),
                    _ => {
                        let (time, n, other) = (t.double(), t.int(), t.double());
                        out.push(
                            [
                                d(g.frame_after(time)),
                                d(g.frame_before(time)),
                                d(g.target(time, n)),
                                d(g.delivered_target(time, n)),
                                b(g.delivered(other)).into(),
                                opt(g.last_target(time)),
                                g.link_steps(time, other, 1000.0)
                                    .map_or_else(|| "-".into(), |s| s.to_string()),
                                b(g.is_live()).into(),
                            ]
                            .join(" "),
                        );
                    }
                }
            }
            out.push(format!("{}|{}", ds(&g.known), ds(&g.link_times)));
            out.join(" ")
        }
        "ly" => {
            let size = SegmentSize::from_name(t.word()).expect("a size");
            let count = t.int() as usize;
            let layout = SegmentedLayout::new(&t.doubles(count), size);
            let join =
                |f: &dyn Fn(usize) -> String| (0..count).map(f).collect::<Vec<_>>().join(",");
            let mut out = vec![ds(&[
                layout.control_size.width,
                layout.control_size.height,
                size.height(),
                size.pill_inset(),
                size.label_padding(),
                size.pill_height(),
                size.lift_outset_x(),
                size.lift_outset_y(),
                size.displacement_height(),
            ])];
            out.push(
                layout
                    .text_widths
                    .iter()
                    .map(|&w| d(w))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            out.push(
                layout
                    .pill_frames
                    .iter()
                    .map(|&r| rect(r))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            if count > 0 {
                let selected = t.int() as usize % count;
                let x = t.double();
                out.push(join(&|i| rect(layout.pressed_frame(i, selected))));
                out.push(join(&|i| rect(layout.lifted(layout.pill_frames[i]))));
                out.push(layout.segment_at(x).to_string());
                out.push(join(&|i| point(layout.clone_anchor(i))));
                out.push(join(&|i| rect(layout.slot_frame(i))));
                out.push(join(&|i| rect(layout.label_text_box(i))));
            }
            out.join(" ")
        }
        "lens" => {
            let size = SegmentSize::from_name(t.word()).expect("a size");
            let count = t.int() as usize;
            let layout = SegmentedLayout::new(&t.doubles(count), size);
            let selected = t.int() as usize;
            let mut lens = SegmentedLens::new(layout, selected);
            lens.set_frame_grid(grid(t));
            let mut out: Vec<String> = Vec::new();
            while let Some(op) = t.next_word() {
                match op {
                    "D" => lens.mouse_down(t.double(), t.double(), t.double()),
                    "G" => lens.mouse_dragged(t.double(), t.double(), t.double()),
                    "U" => lens.mouse_up(t.double(), t.double(), t.double()),
                    "M" => out.push(b(lens.pointer_moved(t.double(), t.double())).into()),
                    "X" => out.push(b(lens.pointer_exited(t.double())).into()),
                    "C" => lens.cancel(t.double()),
                    "S" => {
                        let index = t.int() as usize;
                        let animated = t.flag();
                        let time = t.double();
                        let frames = t.optional_int();
                        lens.set_selected(index, animated, time, frames);
                    }
                    _ => {
                        let time = t.double();
                        let s = lens.state(time);
                        let changes = lens
                            .take_selection_changes()
                            .iter()
                            .map(|i| i.to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        out.push(format!(
                            "{} {} {} {} {} {} {} {} {} {} c{}",
                            rect(s.rect),
                            d(s.p),
                            b(s.lifted),
                            s.selected,
                            press_state(&s.platter),
                            b(s.animating),
                            s.pill_layers,
                            b(s.clones_grouped),
                            d(s.lens_scale.width),
                            d(s.lens_scale.height),
                            changes
                        ));
                    }
                }
            }
            out.join(" | ")
        }
        "lm" => {
            let mut springs = LensSprings::new(t.flag());
            let frames = grid(t);
            let rect4 = |t: &mut Tokens| {
                let v = t.doubles(4);
                Rect::new(v[0], v[1], v[2], v[3])
            };
            let mut out: Vec<String> = Vec::new();
            while let Some(op) = t.next_word() {
                match op {
                    "P" => {
                        let frame = rect4(t);
                        springs.place(frame, t.double());
                    }
                    "M" => {
                        let frame = rect4(t);
                        let progress = t.double();
                        springs.move_to(frame, progress, t.double());
                    }
                    "K" => {
                        let replaying = t.flag();
                        let timer = t.optional_double();
                        springs.start_queued(replaying, frames.as_ref(), || timer);
                    }
                    "S" => springs.start(t.double()),
                    "F" => out.push(rect(springs.frame(t.double(), frames.as_ref()))),
                    "X" => {
                        let frame = rect4(t);
                        out.push(rect(springs.flexed(
                            frame,
                            t.double(),
                            frames.as_ref(),
                            rect_ops::mid_x,
                        )));
                    }
                    "R" => out.push(d(springs.progress(t.double(), frames.as_ref()))),
                    "O" => out.push(d(springs.optics(t.double(), frames.as_ref()))),
                    "Z" => out.push(b(springs.is_settled(t.double())).into()),
                    "D" => springs.remove(),
                    _ => out.push(b(springs.is_placed()).into()),
                }
            }
            out.join(" ")
        }
        "dp" => {
            let width = t.double();
            let height = t.double();
            let cells = t.int() as usize;
            let xs = t.doubles(cells);
            let ys = t.doubles(cells);
            let rects = {
                let count = t.int() as usize;
                t.doubles(4 * count)
            };
            let discs = {
                let count = t.int() as usize;
                t.doubles(3 * count)
            };
            let placement = Placement::new(width, height, &xs, &ys, &rects, &discs);
            let mut out: Vec<String> = Vec::new();
            while let Some(op) = t.next_word() {
                match op {
                    "N" => {
                        let (tx, ty) = (t.double(), t.double());
                        let reach = t.optional_double();
                        let (inset, clearance) = (t.double(), t.double());
                        out.push(
                            placement
                                .nearest(tx, ty, reach, inset, clearance)
                                .map_or_else(|| "-".into(), |p| ds(&[p.0, p.1])),
                        );
                    }
                    "B" => {
                        let (limit, minimum) = (t.double(), t.double());
                        let room = t.doubles(3);
                        let ease = t.doubles(3);
                        let mut terms = Vec::new();
                        for _ in 0..t.int() {
                            let term = match t.word() {
                                "size" => Term::Size,
                                "distance" => Term::Distance(t.double(), t.double()),
                                "room" => Term::Room(t.double()),
                                "gap" => Term::Gap {
                                    spacing: t.double(),
                                    overlap: t.double(),
                                    cap: t.double(),
                                },
                                "balance" => Term::Balance(t.double(), t.double()),
                                "align" => Term::Align(t.double()),
                                _ => Term::Noise(t.int()),
                            };
                            terms.push(Weighted {
                                term,
                                weight: t.double(),
                                times: t.double(),
                            });
                        }
                        let ease = Ease {
                            base: ease[0],
                            more: ease[1],
                            range: ease[2],
                        };
                        out.push(
                            placement
                                .best(limit, minimum, [room[0], room[1], room[2]], ease, &terms)
                                .map_or_else(|| "-".into(), |p| ds(&[p.0, p.1, p.2])),
                        );
                    }
                    _ => out.push(d(noise(t.int()))),
                }
            }
            out.join(" ")
        }
        "ti" => {
            let mut out: Vec<String> = Vec::new();
            while let Some(op) = t.next_word() {
                match op {
                    "S" => out.push(ds(&tab_ink::same())),
                    "H" => out.push(ds(&tab_ink::highlight(t.flag()))),
                    "N" => out.push(ds(&tab_ink::neutral(t.flag()))),
                    "E" => {
                        let dark = t.flag();
                        let count = t.int() as usize;
                        out.push(ds(&tab_ink::selected(&t.doubles(count), dark)));
                    }
                    _ => {
                        let matrix: [f64; 20] = t.doubles(20).try_into().expect("twenty numbers");
                        let count = t.int() as usize;
                        let color = t.doubles(count);
                        out.push(ds(&tab_ink::blend(&matrix, &color, t.double())));
                    }
                }
            }
            out.join(" | ")
        }
        "tr" => {
            let n = t.int() as usize;
            let color = t.doubles(n);
            let (dark, clear, key) = (t.flag(), t.flag(), t.flag());
            let tint = tint_rule::tint(&color, dark, clear, key);
            let mut tail = vec![tint.clamp, tint.fill_offset];
            tail.extend(tint.distances);
            tail.extend(tint.alphas);
            tail.extend(tint.bezier);
            format!(
                "{} {}",
                ds(&tint_rule::matrix(&color, dark, clear, key)),
                ds(&tail)
            )
        }
        "s" => scene(t),
        "sd" => match t.word() {
            "m" => {
                let (m, dark) = (t.double(), t.flag());
                let bounds = Rect::new(t.double(), t.double(), t.double(), t.double());
                let spacing = t.double();
                let (image, group) = (
                    sdf::image_rect(bounds, dark),
                    sdf::group_image_rect(bounds, m, spacing, dark),
                );
                let mut values = vec![sdf::margin(m, dark), sdf::group_clamp(m, spacing, dark)];
                values.extend([
                    image.x,
                    image.y,
                    image.width,
                    image.height,
                    group.x,
                    group.y,
                    group.width,
                    group.height,
                ]);
                ds(&values)
            }
            "u" => {
                let count = t.int() as usize;
                let values = t.doubles(count);
                let size = sdf::pixel_size(t.double(), t.double(), t.double());
                let (a, c, e) = (t.int(), t.int(), t.int());
                format!(
                    "{} {} {} {}",
                    b(sdf::usable(&values)),
                    size.map_or_else(|| "-".into(), |(w, h)| format!("{w},{h}")),
                    b(sdf::affordable(a, c, e)),
                    sdf::jumps(a, c)
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
            "h" => {
                let mut values = Vec::new();
                while let Some(word) = t.next_word() {
                    values.push(f32::from_bits(
                        u32::from_str_radix(word, 16).expect("hex bits"),
                    ));
                }
                let halves = sdf::halves(&values)
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let bits = values
                    .iter()
                    .map(|&v| format!("{:x}", sdf::half_bits(v)))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{halves} {bits}")
            }
            _ => {
                let (tolerance, limit, scale, cap) = (t.double(), t.int(), t.double(), t.int());
                let count = t.int();
                let mut steps = Vec::new();
                for _ in 0..count {
                    steps.push(match t.word() {
                        "M" => Step::Move(pt(t)),
                        "L" => Step::Line(pt(t)),
                        "Q" => Step::Quad(pt(t), pt(t)),
                        "C" => Step::Cubic(pt(t), pt(t), pt(t)),
                        _ => Step::Close,
                    });
                }
                let segments = sdf::segments(&steps, tolerance, limit as usize);
                let shown = segments.as_ref().map_or_else(
                    || "nil".into(),
                    |s| {
                        s.iter()
                            .map(|v| format!("{:08x}", v.to_bits()))
                            .collect::<Vec<_>>()
                            .join(" ")
                    },
                );
                let crossings = segments
                    .as_ref()
                    .and_then(|s| sdf::intersections(s, cap as usize))
                    .map_or_else(|| "-".into(), |n| n.to_string());
                format!("{shown}|{crossings}|{}", b(sdf::fillable(&steps, scale)))
            }
        },
        _ => "?".into(),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        writeln!(output, "{}", model(&mut Tokens(line.split_whitespace())))?;
    }
    Ok(())
}
