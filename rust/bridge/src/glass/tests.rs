use super::*;
use loom_glass::{builder::Member, outline, segmented::lens_plan};

#[derive(Default)]
struct Writer(Vec<u64>);

impl Writer {
    fn ints(&mut self, values: &[i64]) {
        self.0.extend(values.iter().map(|value| *value as u64));
    }

    fn numbers(&mut self, values: &[f64]) {
        self.0.extend(values.iter().map(|value| value.to_bits()));
    }

    fn rect(&mut self, r: Rect) {
        self.numbers(&[r.x, r.y, r.width, r.height]);
    }

    fn element(&mut self, e: &Element) {
        self.rect(e.frame);
        self.numbers(&[e.corner_radius]);
        self.ints(&[i64::from(e.continuous)]);
        self.numbers(&[e.gradient_ovalization, e.stretch.width, e.stretch.height]);
    }

    fn scene(&mut self, s: &Scene) {
        self.numbers(&[s.canvas.width, s.canvas.height, s.scale, s.backdrop_scale]);
        self.numbers(&[s.margin_width, s.smoothness, s.origin_px.x, s.origin_px.y]);
        self.ints(&[s.elements.len() as i64]);
        for element in &s.elements {
            self.element(element);
        }
        let mut masks = [0i64; 2];
        let mut values = Vec::new();
        for (index, number) in Number::ALL.iter().enumerate() {
            if let Some(value) = s.inputs.numbers.get(*number) {
                masks[index / 64] |= 1 << (index % 64);
                values.push(value);
            }
        }
        self.ints(&masks);
        self.numbers(&values);
        for color in [
            s.inputs.colors.shadow,
            s.inputs.colors.face,
            s.inputs.colors.bleed,
        ] {
            self.ints(&[i64::from(color.is_some())]);
            if let Some(c) = color {
                self.numbers(&[c.r, c.g, c.b, c.a]);
            }
        }
        self.ints(&[i64::from(s.inputs.shadow_offset.is_some())]);
        if let Some(offset) = s.inputs.shadow_offset {
            self.numbers(&[offset.x, offset.y]);
        }
        self.ints(&[i64::from(s.rim.is_some())]);
        if let Some(rim) = &s.rim {
            self.rim(rim);
        }
        self.ints(&[i64::from(s.tint.is_some())]);
        if let Some(tint) = &s.tint {
            self.tint(tint);
        }
        self.ints(&[i64::from(s.foreground.is_some())]);
        if let Some(f) = &s.foreground {
            self.numbers(&[f.refraction_amount, f.refraction_height]);
            self.numbers(&[f.refraction_offset, f.refraction_angle]);
            self.numbers(&[f.aberration_amount, f.aberration_height]);
            self.numbers(&[f.aberration_offset, f.aberration_angle]);
            self.numbers(&[f.edge_start, f.edge_end]);
            self.numbers(&[f.edge_opacity_start, f.edge_opacity_end]);
        }
        self.ints(&[i64::from(s.content_fill.is_some())]);
        if let Some(tint) = &s.content_fill {
            self.tint(tint);
        }
        let o = &s.render_options;
        let (snap, align) = match o.capture_snap {
            Snap::None => (0, 1.0),
            Snap::Nearest => (1, 1.0),
            Snap::Down(align) => (2, align),
        };
        self.ints(&[snap]);
        self.numbers(&[align, o.pyramid_apron_k]);
        self.ints(&[o.pyramid_edge_mode]);
        self.numbers(&[o.pyramid_reach, o.pyramid_extra_outset]);
        let format = match o.pyramid_capture_format {
            CaptureFormat::Auto => 0,
            CaptureFormat::Eight => 1,
            CaptureFormat::Half => 2,
        };
        self.ints(&[
            i64::from(o.pyramid_covers_stretch),
            i64::from(o.pyramid_y_up),
            format,
            o.pyramid_no_base_mip,
            i64::from(o.pyramid_lossy),
            i64::from(o.capture_lossy),
            i64::from(o.compression_rule),
            i64::from(o.draw_rim),
            i64::from(o.draw_glass),
        ]);
        self.numbers(&[o.headroom, o.target_gamma]);
        self.ints(&[i64::from(s.shape_transform.is_some())]);
        if let Some(t) = &s.shape_transform {
            self.numbers(&[t.origin.x, t.origin.y, t.scale.width, t.scale.height]);
        }
    }

    fn rim(&mut self, rim: &loom_glass::Rim) {
        self.numbers(&[
            rim.key_angle,
            rim.fill_angle,
            rim.key_spread,
            rim.fill_spread,
        ]);
        self.numbers(&[
            rim.key_height,
            rim.fill_height,
            rim.key_amount,
            rim.fill_amount,
        ]);
        self.numbers(&[rim.curvature, rim.diffuse_amount_scale]);
        self.numbers(&[rim.diffuse_height_scale, rim.diffuse_spread_scale]);
        for c in [rim.key_color, rim.fill_color] {
            self.numbers(&[c.r, c.g, c.b, c.a]);
        }
        self.numbers(&[rim.opacity]);
        self.numbers(&rim.matrix);
        self.numbers(&[rim.clamp]);
    }

    fn tint(&mut self, t: &loom_glass::Tint) {
        self.numbers(&t.matrix);
        self.numbers(&[t.clamp]);
        self.numbers(&t.distances);
        self.numbers(&t.alphas);
        self.numbers(&[t.fill_offset]);
        self.numbers(&t.bezier);
    }

    fn plan(&mut self, p: &Plan) {
        self.scene(&p.root);
        self.numbers(&p.canvas);
        self.ints(&p.origin_pixels);
        self.ints(&p.root_pixels);
        self.ints(&[p.width, p.height]);
    }
}

fn plan() -> Plan {
    let element = Element::new(Rect::new(40.0, 40.0, 200.0, 60.0), 30.0);
    let mut inputs = Inputs::default();
    inputs.numbers.set(Number::BlurRadius, 12.0);
    inputs.numbers.set(Number::ShadowVibrancyContribution, 0.5);
    let scene = Scene::new("", 40.0, vec![element], inputs);
    Plan::new(&scene, 0.0).unwrap()
}

fn expected(glass: &Glass, frame: Frame) -> Vec<u8> {
    let mut builder = Builder::new(frame);
    assert!(builder.glass(glass, None));
    let mut out = vec![1];
    assert!(builder.finish().unwrap().encode_into(&mut out));
    out
}

fn panel(plan: &Plan) -> Writer {
    let mut w = Writer::default();
    w.ints(&[1, 0, 0]);
    w.ints(&plan.root_pixels);
    w.ints(&[1, 0]);
    w.plan(plan);
    w
}

#[test]
fn a_plain_panel_gives_the_bytes_of_the_crate() {
    let plan = plan();
    let mut w = panel(&plan);
    w.ints(&[0, 0, 0, 0, 0, 7, 0, 0, 0]);
    let out = program(&w.0, &[]).unwrap();
    assert_eq!(
        out,
        expected(&Glass::new(plan.clone()), Frame::window(plan.root_pixels))
    );
    assert!(out.len() > 100);
}

#[test]
fn an_outline_a_press_and_a_picture_give_the_bytes_of_the_crate() {
    let plan = plan();
    let steps = [
        Step::Move(Point::new(40.0, 40.0)),
        Step::Line(Point::new(240.0, 40.0)),
        Step::Quad(Point::new(250.0, 70.0), Point::new(240.0, 100.0)),
        Step::Line(Point::new(40.0, 100.0)),
        Step::Close,
    ];
    let frame = Rect::new(40.0, 40.0, 200.0, 60.0);
    let image = Rect::new(20.0, 20.0, 240.0, 100.0);
    let origin = Point::new(plan.canvas[0], plan.canvas[1]);
    let mut w = panel(&plan);
    w.ints(&[1, 0, 5]);
    let shape = outline::outline(&steps, frame, image, origin, 2.0);
    for step in shape.steps.iter().copied() {
        match step {
            Step::Move(a) => {
                w.ints(&[0]);
                w.numbers(&[a.x, a.y]);
            }
            Step::Line(a) => {
                w.ints(&[1]);
                w.numbers(&[a.x, a.y]);
            }
            Step::Quad(a, b) => {
                w.ints(&[2]);
                w.numbers(&[a.x, a.y, b.x, b.y]);
            }
            _ => w.ints(&[4]),
        }
    }
    w.numbers(&shape.box_rect);
    w.numbers(&shape.rect);
    w.ints(&[0]);
    w.ints(&[1, 2, 2]);
    w.numbers(&[50.0, 50.0, 2.0, 2.0]);
    w.ints(&[0, 0, 1]);
    let mut state = PressState::REST;
    (state.glow_opacity, state.active) = (0.5, true);
    w.numbers(&[state.scale, 0.0, 0.0, 90.0, 90.0, state.glow_limit]);
    w.ints(&[0]);
    w.numbers(&[0.5, 0.0]);
    w.ints(&[1]);
    w.rect(frame);
    w.numbers(&[30.0]);
    w.ints(&[0, 0, 0, 0, 7, 0, 0, 0]);
    let pixels: Vec<u8> = (0..16).collect();
    let mut glass = Glass::new(plan.clone());
    glass.shape = Shape::Path(outline::outline(&steps, frame, image, origin, 2.0), false);
    glass.content = Some(ContentPixels {
        rgba: pixels.clone(),
        width: 2,
        height: 2,
        rect: [50.0, 50.0, 2.0, 2.0],
    });
    glass.press.push(Press {
        state,
        frame,
        radius: 30.0,
        dark: false,
        highlight: None,
        origin: None,
        stretch: None,
    });
    let worker = std::thread::Builder::new();
    #[cfg(not(debug_assertions))]
    let worker = worker.stack_size(64 * 1024);
    let out = std::thread::scope(|scope| {
        worker.spawn_scoped(scope, || program(&w.0, &pixels).unwrap()).unwrap().join().unwrap()
    });
    assert_eq!(out, expected(&glass, Frame::window(plan.root_pixels)));
    assert!(program(&w.0, &pixels[1..]).is_none());
}

#[test]
fn short_and_damaged_input_is_refused() {
    let mut w = panel(&plan());
    w.ints(&[0, 0, 0, 0, 0, 7, 0, 0, 0]);
    for length in 0..w.0.len() {
        assert!(program(&w.0[..length], &[]).is_none(), "{length}");
    }
    assert!(program(&w.0, &[0]).is_none());
    for at in 0..w.0.len() {
        for word in [u64::MAX, 0, 1 << 40, f64::NAN.to_bits()] {
            let mut damaged = w.0.clone();
            damaged[at] = word;
            let _ = std::panic::catch_unwind(|| program(&damaged, &[]));
        }
    }
}

fn direct(frame: [i64; 2], build: impl FnOnce(&mut Builder) -> bool) -> Vec<u8> {
    let mut builder = Builder::new(Frame::window(frame));
    assert!(build(&mut builder));
    let mut out = vec![1];
    assert!(builder.finish().unwrap().encode_into(&mut out));
    out
}

fn command(frame: Option<[i64; 2]>, tag: i64) -> Writer {
    let mut w = Writer::default();
    match frame {
        Some(size) => {
            w.ints(&[1, 0, 0]);
            w.ints(&size);
        }
        None => w.ints(&[0]),
    }
    w.ints(&[1, tag]);
    w
}

const CANVAS: Size = Size::new(400.0, 300.0);
const RECT: Rect = Rect::new(60.0, 40.0, 120.0, 40.0);

#[test]
fn a_lens_needs_no_frame_and_gives_the_bytes_of_the_crate() {
    let draw = LensDraw {
        rect: RECT,
        canvas: CANVAS,
        scale: 2.0,
        progress: 1.0,
        dark: false,
        draws_pill: true,
        follows_tabs: false,
        parts: Parts::WHOLE,
    };
    let plan = lens_plan(RECT, CANVAS, 2.0).unwrap();
    let mut w = command(None, 3);
    w.rect(RECT);
    w.numbers(&[400.0, 300.0, 2.0, 1.0]);
    w.ints(&[0, 1, 0, 7, 1]);
    w.plan(&plan);
    let out = program(&w.0, &[]).unwrap();
    assert_eq!(out, direct(plan.root_pixels, |b| b.lens(draw, &plan)));
}

#[test]
fn every_layer_of_tabs_gives_the_bytes_of_the_crate() {
    let size = Size::new(80.0, 40.0);
    let tabs = Tabs {
        tabs: TabLens::new(RECT, size, 0.5, 0.5),
        dark: false,
        canvas: CANVAS,
        scale: 2.0,
    };
    let bar = Rect::new(40.0, 30.0, 320.0, 60.0);
    let plan = tabs.plan(bar, 2.2).unwrap();
    for layer in 0..5 {
        let mut w = command(None, 4);
        w.rect(RECT);
        w.numbers(&[80.0, 40.0, 0.5, 0.5]);
        w.ints(&[0]);
        w.numbers(&[400.0, 300.0, 2.0]);
        w.numbers(&[2.2]);
        w.ints(&[layer]);
        match layer {
            0 => w.numbers(&[0.5]),
            3 => w.ints(&[1]),
            _ => {}
        }
        w.ints(&[1]);
        w.plan(&plan);
        let mut builder = Builder::new(Frame::window(plan.root_pixels));
        let mut bytes = Vec::new();
        let result = encode_result(
            &mut builder,
            Frame::window(plan.root_pixels),
            |b| match layer {
                0 => b.tab_highlight(&tabs, 0.5, 2.2),
                1 => b.tab_backdrop(&tabs, &plan),
                2 => b.tab_glass(&tabs, &plan),
                3 => b.tab_content(&tabs, 1, &plan),
                _ => b.tab_edge(&tabs, &plan),
            },
            &mut bytes,
        );
        let out = program(&w.0, &[]).unwrap();
        if result == EncodeResult::Encoded {
            assert_eq!(out[1..], bytes[..], "layer {layer}");
        } else {
            assert_eq!(out.len(), 1, "layer {layer}");
        }
    }
}

#[test]
fn a_tab_ink_a_light_and_a_masked_vibrant_give_the_bytes_of_the_crate() {
    let matrix = loom_glass::tab_ink::highlight(false);
    let press = Press {
        state: PressState {
            glow_opacity: 0.5,
            active: true,
            ..PressState::REST
        },
        frame: RECT,
        radius: 20.0,
        dark: false,
        highlight: None,
        origin: None,
        stretch: None,
    };
    let pressed = |w: &mut Writer| {
        let s = &press.state;
        w.numbers(&[s.scale, 0.0, 0.0, 90.0, 90.0, s.glow_limit]);
        w.ints(&[0]);
        w.numbers(&[0.5, 0.0]);
        w.ints(&[1]);
        w.rect(RECT);
        w.numbers(&[20.0]);
        w.ints(&[0, 0, 0, 0]);
    };
    let canvas = |w: &mut Writer| w.numbers(&[400.0, 300.0, 2.0, 2.2]);
    let frame = [800, 600];

    let mut w = command(Some(frame), 5);
    w.numbers(&matrix);
    w.rect(RECT);
    w.ints(&[1]);
    pressed(&mut w);
    canvas(&mut w);
    let expected = direct(frame, |b| {
        b.tab_ink(matrix, RECT, Some(&press), CANVAS, 2.0, 2.2)
    });
    assert_eq!(program(&w.0, &[]).unwrap(), expected);

    let mut w = command(Some(frame), 2);
    pressed(&mut w);
    canvas(&mut w);
    let expected = direct(frame, |b| b.light(&press, CANVAS, 2.0, 2.2));
    assert_eq!(program(&w.0, &[]).unwrap(), expected);

    let mut w = command(Some(frame), 1);
    w.numbers(&matrix);
    w.numbers(&[0.0, 1.0]);
    w.ints(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    w.ints(&[1]);
    w.rect(RECT);
    w.ints(&[4, 2]);
    canvas(&mut w);
    let coverage: Vec<u8> = (0..8).collect();
    let mask = Mask {
        coverage: coverage.clone(),
        width: 4,
        height: 2,
        rect: RECT,
    };
    let vibrant = Vibrant {
        clamp: 0.0,
        ..Vibrant::new(matrix)
    };
    let expected = direct(frame, |b| b.vibrant(vibrant, Some(mask), CANVAS, 2.0, 2.2));
    assert_eq!(program(&w.0, &coverage).unwrap(), expected);
}

#[test]
fn what_is_drawn_before_the_rim_stands_inside_the_glass() {
    let plan = plan();
    let mut w = panel(&plan);
    w.ints(&[0, 0, 0, 0, 0, 7, 0, 0, 1, 3]);
    w.rect(RECT);
    w.numbers(&[400.0, 300.0, 2.0, 1.0]);
    w.ints(&[0, 1, 0, 7, 1]);
    w.plan(&lens_plan(RECT, CANVAS, 2.0).unwrap());
    let lens = LensDraw {
        rect: RECT,
        canvas: CANVAS,
        scale: 2.0,
        progress: 1.0,
        dark: false,
        draws_pill: true,
        follows_tabs: false,
        parts: Parts::WHOLE,
    };
    let lens_plan = lens_plan(RECT, CANVAS, 2.0).unwrap();
    let expected = direct(plan.root_pixels, |b| {
        b.glass(
            &Glass::new(plan.clone()),
            Some(&|b| b.lens(lens, &lens_plan)),
        )
    });
    assert_eq!(program(&w.0, &[]).unwrap(), expected);
}

#[test]
fn a_segmented_control_gives_the_bytes_of_the_crate() {
    let layout = SegmentedLayout::new(&[40.0, 50.0], SegmentSize::Regular);
    let state = LensState {
        rect: RECT,
        p: 0.0,
        lifted: false,
        selected: 1,
        platter: PressState::REST,
        animating: false,
        pill_layers: 1,
        clones_grouped: false,
        lens_scale: Size::ONE,
    };
    let control = Segmented {
        layout,
        state,
        dark: false,
        key: true,
        origin: Point::new(40.0, 40.0),
    };
    let (plan, _) = control.plan(CANVAS, 2.0, 1.0, 2.2).unwrap();
    let mut w = command(None, 6);
    w.ints(&[2]);
    w.numbers(&[40.0, 50.0]);
    w.ints(&[2]);
    w.rect(RECT);
    w.numbers(&[0.0]);
    w.ints(&[0, 1]);
    w.numbers(&[1.0, 0.0, 0.0, 90.0, 90.0, PressState::REST.glow_limit]);
    w.ints(&[0]);
    w.numbers(&[0.0, 0.0]);
    w.ints(&[0, 0, 1, 0]);
    w.numbers(&[1.0, 1.0]);
    w.ints(&[0, 1]);
    w.numbers(&[40.0, 40.0]);
    w.ints(&[1]);
    w.plan(&plan);
    w.ints(&[0]);
    let expected = direct(plan.root_pixels, |b| b.segmented(&control, &plan, &[]));
    assert_eq!(program(&w.0, &[]).unwrap(), expected);
    let mut beyond = w.0.clone();
    beyond[13] = 2;
    assert!(program(&beyond, &[]).is_none());
}

#[test]
fn every_flag_of_a_vibrant_command_reaches_the_builder() {
    let frame = [800, 600];
    let matrix: [f64; 20] = std::array::from_fn(|i| f64::from(u8::from(i % 6 == 0)));
    for set in 0..4 {
        let mut w = command(Some(frame), 1);
        w.numbers(&matrix);
        w.numbers(&[0.0, 1.0]);
        w.ints(&[0, 0, 0, 0, 0, 0]);
        w.ints(&std::array::from_fn::<i64, 4, _>(|at| i64::from(at == set)));
        w.ints(&[0, 0]);
        w.numbers(&[400.0, 300.0, 2.0, 2.2]);
        let vibrant = Vibrant {
            clamp: 0.0,
            offscreen8: set == 0,
            glow: set == 1,
            direct: set == 2,
            floors: set == 3,
            ..Vibrant::new(matrix)
        };
        let expected = direct(frame, |b| b.vibrant(vibrant, None, CANVAS, 2.0, 2.2));
        assert_eq!(program(&w.0, &[]).unwrap(), expected, "flag {set}");
    }
}

#[test]
fn an_outline_blur_reaches_the_group_and_refuses_what_is_not_a_length() {
    let plan = plan();
    let element = Element::new(Rect::new(40.0, 40.0, 200.0, 60.0), 30.0);
    let rect = [40.0, 40.0, 200.0, 60.0];
    let mut glass = Glass::new(plan.clone());
    glass.shape = Shape::Group {
        members: vec![Member::Rounded(element.clone(), rect)],
        rect,
        smoothness: 8.0,
        clamp: 52.0,
    };
    glass.outline_blur = 8.0;
    let words = |blur: f64| {
        let mut w = panel(&plan);
        w.ints(&[2, 1, 0]);
        w.element(&element);
        w.numbers(&rect);
        w.numbers(&rect);
        w.numbers(&[8.0, 52.0]);
        w.ints(&[0, 0, 0, 0, 7]);
        w.numbers(&[blur]);
        w.ints(&[0, 0]);
        w.0
    };
    let out = program(&words(8.0), &[]).unwrap();
    assert_eq!(out, expected(&glass, Frame::window(plan.root_pixels)));
    assert_ne!(out, program(&words(0.0), &[]).unwrap());
    for blur in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(program(&words(blur), &[]).is_none(), "{blur}");
    }
}

#[test]
fn inspection_matches_the_warmup_passes_without_their_textures() {
    use loom_glass::program::Target;
    let size = [64, 64];
    let mut w = command(Some(size), WARM_UP as i64);
    let mut builder = Builder::new(Frame::window(size));
    assert!(Command::WarmUp.run(&mut builder));
    let steps = &builder.finish().unwrap().steps;
    w.0.insert(0, 2);
    let bytes = program(&w.0, &[]).unwrap();
    assert_eq!(bytes.len(), steps.len() * 4);
    for (pass, step) in bytes.chunks_exact(4).zip(steps) {
        assert_eq!(pass[0], step.entry as u8);
        assert_eq!(
            step.target,
            match pass[1] {
                0 => Target::Frame,
                1 => Target::Texture(pass[2].into(), pass[3].into()),
                2 => Target::Image,
                _ => panic!(),
            }
        );
    }
    w.0.pop();
    assert!(program(&w.0, &[]).is_none());
}
