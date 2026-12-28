use loom_glass::Scene;
use loom_glass::builder::{Builder, Frame, Glass, Member, Parts, Shape};
use loom_glass::drawing::{EncodeResult, encode_result};
use loom_glass::outline;
use loom_glass::plan::{GroupLayout, Plan};
use loom_glass::sdf::{self, Step};
use loom_glass::warmup;
use loom_glass::{Point, Recipe, Rect, Size, Style, swift_max, swift_min};
use std::io::{self, BufRead, BufWriter, Write};

mod controls;
mod scenes;

struct Tokens<'a>(std::str::SplitWhitespace<'a>);

impl<'a> Tokens<'a> {
    fn word(&mut self) -> &'a str {
        self.0.next().expect("a token")
    }

    fn double(&mut self) -> f64 {
        f64::from_bits(u64::from_str_radix(self.word(), 16).expect("hex bits"))
    }

    fn optional_double(&mut self) -> Option<f64> {
        let word = self.word();
        (word != "-").then(|| f64::from_bits(u64::from_str_radix(word, 16).expect("hex bits")))
    }

    fn int(&mut self) -> i64 {
        self.word().parse().expect("an integer")
    }

    fn flag(&mut self) -> bool {
        self.word() == "1"
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut t = Tokens(line.split_whitespace());
        let result = match t.word() {
            "g" => glass(&mut t),
            "p" => path_glass(&mut t),
            "t" => time(&mut t),
            "cs" => scenes::controls(&mut t),
            "ln" => controls::lens(&mut t),
            "tb" => controls::tabs(&mut t),
            "sg" => controls::segmented(&mut t),
            "tl" => scenes::tab_lens(&mut t),
            "w" => {
                let mut builder = Builder::new(Frame::window([warmup::SIDE; 2]));
                warmup::build(&mut builder);
                hex(&builder
                    .finish()
                    .and_then(|program| program.encoded())
                    .unwrap_or_default())
            }
            other => return Err(format!("mode {other}").into()),
        };
        writeln!(output, "{result}")?;
    }
    Ok(())
}

fn path_steps(t: &mut Tokens) -> Vec<Step> {
    let point = |t: &mut Tokens| Point::new(t.double(), t.double());
    (0..t.int())
        .map(|_| match t.word() {
            "M" => Step::Move(point(t)),
            "L" => Step::Line(point(t)),
            "Q" => Step::Quad(point(t), point(t)),
            "C" => Step::Cubic(point(t), point(t), point(t)),
            _ => Step::Close,
        })
        .collect()
}

fn path_glass(t: &mut Tokens) -> String {
    let recipe = recipe_of(t);
    let canvas = Size::new(t.double(), t.double());
    let (scale, pad, spacing, shape_dark) = (t.double(), t.double(), t.double(), t.flag());
    let mut frames = Vec::new();
    let mut paths = Vec::new();
    for _ in 0..t.int() {
        frames.push(Rect::new(t.double(), t.double(), t.double(), t.double()));
        paths.push(path_steps(t));
    }
    let x = frames.iter().map(|f| f.x).fold(f64::INFINITY, swift_min);
    let y = frames.iter().map(|f| f.y).fold(f64::INFINITY, swift_min);
    let right = frames
        .iter()
        .map(|f| f.x + f.width)
        .fold(f64::NEG_INFINITY, swift_max);
    let bottom = frames
        .iter()
        .map(|f| f.y + f.height)
        .fold(f64::NEG_INFINITY, swift_max);
    let union = Rect::new(x, y, right - x, bottom - y);
    let elements = if frames.len() > 1 {
        vec![(union, 0.0)]
    } else {
        vec![(frames[0], 0.0)]
    };
    let mut scene = recipe.scene("x", canvas, scale, &elements, 1.0);
    scene.render_options.target_gamma = 2.2;
    if frames.len() > 1 {
        scene.tune_group(
            frames
                .iter()
                .map(|f| swift_min(f.width, f.height))
                .fold(f64::INFINITY, swift_min),
        );
    }
    let Some(plan) = Plan::new(&scene, pad) else {
        return "noplan".into();
    };
    let canvas_origin = (plan.canvas[0], plan.canvas[1]);
    let boxes: Vec<Rect> = frames
        .iter()
        .map(|f| {
            Rect::new(
                f.x - canvas_origin.0,
                f.y - canvas_origin.1,
                f.width,
                f.height,
            )
        })
        .collect();
    let shift = |p: Point| Point::new(p.x - canvas_origin.0, p.y - canvas_origin.1);
    let locals: Vec<Vec<Step>> = paths
        .iter()
        .map(|steps| {
            steps
                .iter()
                .map(|s| match *s {
                    Step::Move(a) => Step::Move(shift(a)),
                    Step::Line(a) => Step::Line(shift(a)),
                    Step::Quad(a, b) => Step::Quad(shift(a), shift(b)),
                    Step::Cubic(a, b, c) => Step::Cubic(shift(a), shift(b), shift(c)),
                    Step::Close => Step::Close,
                })
                .collect()
        })
        .collect();
    let outline = |i: usize, rect: Rect| {
        outline::outline(&locals[i], boxes[i], rect, Point::default(), scale)
    };
    let shape = if frames.len() == 1 {
        Shape::Path(outline(0, sdf::image_rect(boxes[0], false)), shape_dark)
    } else {
        let layout = GroupLayout::new(&boxes, spacing, shape_dark);
        let members = (0..boxes.len())
            .map(|i| Member::Path(outline(i, layout.rects[i])))
            .collect();
        let rect = layout.rect;
        Shape::Group {
            members,
            rect: [rect.x, rect.y, rect.width, rect.height],
            smoothness: spacing,
            clamp: layout.clamp,
        }
    };
    let mut glass = Glass::new(plan.clone());
    glass.shape = shape;
    let (mut builder, mut out) = (Builder::new(Frame::crop(&plan)), Vec::new());
    outcome(
        encode_result(
            &mut builder,
            Frame::crop(&plan),
            |b| b.glass(&glass, None),
            &mut out,
        ),
        &out,
    )
}

fn outcome(result: EncodeResult, bytes: &[u8]) -> String {
    match result {
        EncodeResult::Empty => "empty".into(),
        EncodeResult::NoProgram => "none".into(),
        EncodeResult::Invalid => "invalid".into(),
        EncodeResult::Encoded => hex(bytes),
    }
}

fn recipe_of(t: &mut Tokens) -> Recipe {
    let dark = t.flag();
    let style = if t.flag() {
        Style::Clear
    } else {
        Style::Regular
    };
    let (key_window, subdued, interacting) = (t.flag(), t.flag(), t.flag());
    let tint = t.flag().then(|| Recipe::system_blue_tint(dark, t.double()));
    Recipe {
        dark,
        style,
        key_window,
        subdued,
        interacting,
        tint,
        smoothness: t.double(),
        elevation: None,
    }
}

fn scene_of(t: &mut Tokens) -> (Scene, f64) {
    let recipe = recipe_of(t);
    let canvas = Size::new(t.double(), t.double());
    let (scale, pad) = (t.double(), t.double());
    let mut frames = Vec::new();
    for _ in 0..t.int() {
        frames.push((
            Rect::new(t.double(), t.double(), t.double(), t.double()),
            t.double(),
        ));
    }
    let mut scene = recipe.scene("x", canvas, scale, &frames, 1.0);
    scene.render_options.target_gamma = 2.2;
    (scene, pad)
}

fn glass(t: &mut Tokens) -> String {
    let (scene, pad) = scene_of(t);
    let opacity = t.optional_double();
    let parts = t.int();
    let window = t.flag();
    let Some(plan) = Plan::new(&scene, pad) else {
        return "noplan".into();
    };
    let mut glass = Glass::new(plan.clone());
    glass.opacity = opacity;
    glass.parts = Parts::from_raw(parts as u8);
    glass.foreground_aspect = t.optional_double();
    let frame = if window {
        Frame::window(plan.root_pixels)
    } else {
        Frame::crop(&plan)
    };
    let (mut builder, mut out) = (Builder::new(frame), Vec::new());
    outcome(
        encode_result(&mut builder, frame, |b| b.glass(&glass, None), &mut out),
        &out,
    )
}

fn time(t: &mut Tokens) -> String {
    let count = t.int();
    t.word();
    let (scene, pad) = scene_of(t);
    let Some(plan) = Plan::new(&scene, pad) else {
        return "noplan".into();
    };
    let glass = Glass::new(plan.clone());
    let (mut builder, mut out) = (Builder::new(Frame::crop(&plan)), Vec::new());
    let per = |start: std::time::Instant| start.elapsed().as_nanos() / count as u128;
    let start = std::time::Instant::now();
    for _ in 0..count {
        out.clear();
        encode_result(
            &mut builder,
            Frame::crop(&plan),
            |b| b.glass(&glass, None),
            &mut out,
        );
    }
    let program = per(start);
    let start = std::time::Instant::now();
    for _ in 0..count {
        builder.reset(Frame::crop(&plan));
        builder.glass(&glass, None);
    }
    let building = per(start);
    let start = std::time::Instant::now();
    for _ in 0..count {
        out.clear();
        if let Some(program) = builder.finish() {
            program.encode_into(&mut out);
        }
    }
    let encoding = per(start);
    let capture = plan.pyramid.geometry();
    let mut u = [0.0; loom_glass::layout::COUNT];
    let start = std::time::Instant::now();
    for _ in 0..count {
        loom_glass::pack_at(
            std::hint::black_box(&plan.root),
            &capture,
            Point::default(),
            None,
            &mut u,
        );
    }
    let pack = per(start);
    format!(
        "{program} ns per program ({building} build, {encoding} finish and encode, {pack} pack), {} bytes",
        out.len()
    )
}
