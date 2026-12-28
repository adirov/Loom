use super::scenes::{ds, dump, dump_displacement, flag, rect};
use super::{Tokens, outcome};
use loom_glass::builder::{Builder, Frame, Mask, Parts};
use loom_glass::drawing::encode_result;
use loom_glass::lens::LensState;
use loom_glass::plan::Plan;
use loom_glass::press::PressState;
use loom_glass::program_controls::Vibrant;
use loom_glass::rect_ops;
use loom_glass::segmented::{self, LensDraw, Pass, Segmented, SegmentedPasses};
use loom_glass::segments::{SegmentSize, SegmentedLayout};
use loom_glass::tab_ink;
use loom_glass::tab_lens::TabLens;
use loom_glass::tabs::Tabs;
use loom_glass::{Point, Rect, Size};

fn summary(plan: Option<&Plan>) -> String {
    let Some(p) = plan else {
        return "noplan".into();
    };
    let numbers = [
        p.origin_pixels[0],
        p.origin_pixels[1],
        p.root_pixels[0],
        p.root_pixels[1],
        p.width,
        p.height,
    ];
    format!(
        "{} {} {} {}",
        ds(&p.canvas),
        numbers.map(|v| v.to_string()).join(","),
        dump(&p.root),
        dump(&p.local_scene())
    )
}

fn run(plan: &Plan, build: impl FnOnce(&mut Builder) -> bool) -> String {
    let frame = Frame::crop(plan);
    let (mut builder, mut out) = (Builder::new(frame), Vec::new());
    outcome(encode_result(&mut builder, frame, build, &mut out), &out)
}

fn size(t: &mut Tokens) -> Size {
    let (width, height) = (t.double(), t.double());
    Size::new(width, height)
}

pub fn lens(t: &mut Tokens) -> String {
    let frame = rect(t);
    let canvas = size(t);
    let scale = t.double();
    let progress = t.double();
    let (dark, pill, follows) = (t.flag(), t.flag(), t.flag());
    let parts = Parts::from_raw(t.int() as u8);
    let plan = segmented::lens_plan(frame, canvas, scale);
    let Some(plan) = plan else {
        return "noplan".into();
    };
    let draw = LensDraw {
        rect: frame,
        canvas,
        scale,
        progress,
        dark,
        draws_pill: pill,
        follows_tabs: follows,
        parts,
    };
    format!(
        "{} ; {}",
        summary(Some(&plan)),
        run(&plan, |b| b.lens(draw, &plan))
    )
}

fn tab_lens(t: &mut Tokens) -> TabLens {
    let frame = rect(t);
    let size = size(t);
    let (optics, progress) = (t.double(), t.double());
    TabLens::new(frame, size, optics, progress)
}

pub fn tabs(t: &mut Tokens) -> String {
    let lens = tab_lens(t);
    let dark = t.flag();
    let canvas = size(t);
    let scale = t.double();
    let bar = rect(t);
    let gamma = t.double();
    let bend = t.int();
    let opacity = t.double();
    let count = t.int() as usize;
    let color: Vec<f64> = (0..count).map(|_| t.double()).collect();
    let amount = t.double();
    let f = Tabs {
        tabs: lens,
        dark,
        canvas,
        scale,
    };
    let Some(plan) = f.plan(bar, gamma) else {
        return "noplan".into();
    };
    let ink = tab_ink::blend(&tab_ink::selected(&color, dark), &color, amount);
    [
        summary(Some(&plan)),
        run(&plan, |b| b.tab_highlight(&f, opacity, gamma)),
        run(&plan, |b| b.tab_backdrop(&f, &plan)),
        run(&plan, |b| b.tab_glass(&f, &plan)),
        run(&plan, |b| b.tab_ink(ink, bar, None, canvas, scale, gamma)),
        run(&plan, |b| b.tab_content(&f, bend as usize, &plan)),
        run(&plan, |b| b.tab_edge(&f, &plan)),
    ]
    .join(" ; ")
}

fn press_state(t: &mut Tokens) -> PressState {
    let scale = t.double();
    let glow_center = Point::new(t.double(), t.double());
    let glow_size = t.double();
    let glow_base_size = t.double();
    let glow_limit = t.double();
    let glow_is_white = t.flag();
    let glow_opacity = t.double();
    let big_glow_opacity = t.double();
    let active = t.flag();
    PressState {
        scale,
        glow_center,
        glow_size,
        glow_base_size,
        glow_limit,
        glow_is_white,
        glow_opacity,
        big_glow_opacity,
        active,
    }
}

fn lens_state(t: &mut Tokens) -> LensState {
    let frame = rect(t);
    let p = t.double();
    let lifted = t.flag();
    let selected = t.int() as usize;
    let platter = press_state(t);
    let animating = t.flag();
    let pill_layers = t.int();
    let clones_grouped = t.flag();
    let lens_scale = size(t);
    LensState {
        rect: frame,
        p,
        lifted,
        selected,
        platter,
        animating,
        pill_layers,
        clones_grouped,
        lens_scale,
    }
}

fn masks(t: &mut Tokens) -> Vec<Option<Mask>> {
    (0..t.int())
        .map(|_| {
            if !t.flag() {
                return None;
            }
            let frame = rect(t);
            let (width, height, seed) = (t.int(), t.int(), t.int());
            let coverage = (0..width * height)
                .map(|i| seed.wrapping_add(i.wrapping_mul(37)) as u8)
                .collect();
            Some(Mask {
                coverage,
                width,
                height,
                rect: frame,
            })
        })
        .collect()
}

fn pass(p: &Pass) -> String {
    match p {
        Pass::Displacement(x) => format!("D {}", dump_displacement(Some(x))),
        Pass::Vibrant(v, label) => {
            let shaped = |x: &Option<(Rect, f64)>| match x {
                Some((r, radius)) => format!(
                    "1 {}",
                    ds(&[
                        rect_ops::min_x(*r),
                        rect_ops::min_y(*r),
                        rect_ops::width(*r),
                        rect_ops::height(*r),
                        *radius
                    ])
                ),
                None => "0".into(),
            };
            let v: &Vibrant = v;
            let mut numbers = v.matrix.to_vec();
            numbers.extend([v.clamp, v.opacity]);
            format!(
                "V {} {} {} {} {} {} {}",
                label.map_or_else(|| "-".to_string(), |i| i.to_string()),
                ds(&numbers),
                shaped(&v.shape),
                shaped(&v.clip),
                shaped(&v.knock),
                v.mask.map_or_else(
                    || "0".to_string(),
                    |r| format!(
                        "1 {}",
                        ds(&[
                            rect_ops::min_x(r),
                            rect_ops::min_y(r),
                            rect_ops::width(r),
                            rect_ops::height(r)
                        ])
                    )
                ),
                flag(v.offscreen8)
            )
        }
    }
}

pub fn segmented(t: &mut Tokens) -> String {
    let name = t.word();
    let count = t.int() as usize;
    let advances: Vec<f64> = (0..count).map(|_| t.double()).collect();
    let layout = SegmentedLayout::new(&advances, SegmentSize::from_name(name).expect("a size"));
    let state = lens_state(t);
    let (dark, key) = (t.flag(), t.flag());
    let origin = Point::new(t.double(), t.double());
    let canvas = size(t);
    let (scale, zoom, gamma) = (t.double(), t.double(), t.double());
    let labels = masks(t);
    let f = Segmented {
        layout,
        state,
        dark,
        key,
        origin,
    };
    let Some((plan, platter)) = f.plan(canvas, scale, zoom, gamma) else {
        return "noplan".into();
    };
    let rects: Vec<Option<Rect>> = labels.iter().map(|m| m.as_ref().map(|m| m.rect)).collect();
    let passes = SegmentedPasses::new(&f, &plan.root, &rects);
    let lens = passes.lens.as_ref().map_or_else(
        || "L nil".to_string(),
        |l| {
            format!(
                "L {} {}",
                dump(&l.scene),
                ds(&[l.foreground_aspect, l.opacity])
            )
        },
    );
    let bytes = run(&plan, |b| b.segmented(&f, &plan, &labels));
    [
        summary(Some(&plan)),
        dump(&platter),
        passes.platter.len().to_string(),
        passes
            .platter
            .iter()
            .map(pass)
            .collect::<Vec<_>>()
            .join("|"),
        passes.clones.len().to_string(),
        passes.clones.iter().map(pass).collect::<Vec<_>>().join("|"),
        lens,
        bytes,
    ]
    .join(" ; ")
}
