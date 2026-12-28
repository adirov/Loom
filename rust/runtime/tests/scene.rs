#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{
    Command, Effect, GradientShape, Grid, MaskKind, Mixing, Op, Scene, Step, Theme,
};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::tree::Kind;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::model::{SlotId, Trust};
use loom_runtime::session::{Event, Input, Session};

const LOOKS: &str = include_str!("fixtures/looks.txt");
const VIEWPORT: Size = Size { width: 300.0, height: 600.0 };

struct Cells;

impl loom_runtime::access::AccessHost for Cells {}

impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 8.0, height: 16.0 },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn bytes() -> Vec<u8> {
    hex_bytes(LOOKS)
}

fn hex_bytes(source: &str) -> Vec<u8> {
    let hex = source.trim_end();
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

struct Page<'a> {
    session: Session<'a>,
    layout: PageLayout,
    scene: Scene,
}

impl<'a> Page<'a> {
    fn open(bytes: &'a [u8]) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let session = Session::open(document, Trust::App).unwrap();
        let mut page = Self { session, layout: PageLayout::default(), scene: Scene::default() };
        assert!(page.draw(VIEWPORT));
        page
    }

    fn draw(&mut self, viewport: Size) -> bool {
        self.layout.show(&mut self.session, &mut Cells, viewport).unwrap();
        let changed = self.layout.scene(viewport, Grid::default(), &mut self.scene);
        assert!(self.scene.is_complete());
        self.nests();
        changed
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.session.step(&[Event::Set(SlotId(slot), value)]).unwrap();
        assert!(self.draw(VIEWPORT));
    }

    fn nests(&self) {
        let mut ends = vec![self.scene.commands.len() as u32];
        for (at, command) in (0..).zip(&self.scene.commands) {
            while ends.last() == Some(&at) {
                ends.pop();
            }
            if let Step::Group { end, effect } = command.step {
                assert!(end > at + 1 && end <= *ends.last().unwrap());
                if let Effect::Mask { stencil, kind: MaskKind::Content, .. } = effect {
                    assert!(stencil > at + 1 && stencil <= end);
                }
                ends.push(end);
            }
        }
    }

    fn groups(&self) -> Vec<(u32, Effect, &[Command])> {
        let commands = (0..).zip(&self.scene.commands);
        let groups = commands.filter_map(|(at, command)| match command.step {
            Step::Group { effect, end } => {
                Some((command.element, effect, &self.scene.commands[at + 1..end as usize]))
            }
            _ => None,
        });
        groups.collect()
    }
}

#[test]
fn a_box_carries_its_shadow_its_corners_and_its_gradient() {
    let bytes = bytes();
    let page = Page::open(&bytes);
    let steps: Vec<_> = page.scene.commands.iter().map(|c| c.step).collect();
    let at = steps.iter().position(|step| matches!(step, Step::Shadow { .. })).unwrap();
    let Step::Shadow { shell, offset, radius, color } = steps[at] else { unreachable!() };
    assert_eq!((shell.radii, offset, radius, color), ([8.0; 4], [0.0, 3.0], 9.0, [0.0, 0.0, 0.0, 0.18]));
    assert!(matches!(steps[at + 1], Step::Fill { shell: filled, .. } if filled == shell));
    let [linear, radial] = page.scene.gradients[..] else { panic!("two gradients") };
    assert_eq!(linear.shape, GradientShape::Linear { angle: 90.0 });
    assert_eq!(radial.shape, GradientShape::Radial { center: [50.0, 25.0], radius: [50.0, 25.0] });
    let stops = radial.stops.slice(&page.scene.stops).unwrap();
    assert_eq!(stops.iter().map(|stop| stop.0).collect::<Vec<_>>(), [0.0, 0.2, 0.7]);
    assert_eq!(stops[1].1, [0.0, 0.0, 1.0, 1.0]);
    assert!(page.scene.missing.is_empty());
}

#[test]
fn effects_surround_everything_inside_the_element() {
    let bytes = bytes();
    let page = Page::open(&bytes);
    let groups = page.groups();
    let (owner, _, faded) = *groups.iter().find(|g| g.1 == Effect::Opacity(0.5)).unwrap();
    assert!(matches!(faded[0].step, Step::Group { effect: Effect::Blur(3.0), .. }));
    let texts = faded.iter().filter(|c| matches!(c.step, Step::Content(Op::Text { .. })));
    assert_eq!(texts.count(), 2);
    assert!(faded.iter().skip(1).any(|c| c.element == owner && matches!(c.step, Step::Fill { .. })));
    let multiply = Effect::Mix(Mixing::Mode { index: 1, linear: true });
    assert!(groups.iter().any(|g| g.1 == multiply && g.2.len() == 1));
    let clip = groups.iter().rfind(|g| matches!(g.1, Effect::Clip(shell) if shell.radii != [0.0; 4]));
    let (owner, _, inside) = *clip.unwrap();
    assert!(inside.iter().all(|c| c.element != owner));
    let own = page.scene.commands.iter().filter(|c| c.element == owner);
    assert!(matches!(own.last().unwrap().step, Step::Border { stroke, .. } if stroke.width == 2.0));
    let mask = groups.iter().find(|g| matches!(g.1, Effect::Mask { .. })).unwrap();
    assert!(matches!(mask.2.last().unwrap().step, Step::Fill { shell, .. } if shell.radii == [10.0; 4]));
}

#[test]
fn a_turned_element_turns_with_its_contents_around_its_middle() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    let turned = |page: &Page<'_>| {
        page.groups().into_iter().find_map(|(_, effect, inside)| match effect {
            Effect::Transform(affine) => Some((affine, inside.len())),
            _ => None,
        })
    };
    assert_eq!(turned(&page), None);
    page.set(0, Input::Double(90.0));
    page.set(2, Input::Double(5.0));
    let (affine, inside) = turned(&page).unwrap();
    assert!(inside > 3);
    let middle = page.scene.commands.iter().find_map(|c| match c.step {
        Step::Group { effect: Effect::Blur(_), .. } => page.layout.element(c.instance as usize),
        _ => None,
    });
    let frame = page.layout.layout.n(middle.unwrap()).frame;
    let (x, y) = (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    let spot = |x: f64, y: f64| {
        [affine.a * x + affine.c * y + affine.tx, affine.b * x + affine.d * y + affine.ty]
    };
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    assert!(near(spot(x, y), [x + 5.0, y]));
    assert!(near(spot(x + 10.0, y), [x + 5.0, y + 10.0]));
    page.set(1, Input::Double(0.0));
    assert_eq!(turned(&page), None);
}

#[test]
fn a_scene_that_did_not_change_is_left_alone_and_what_is_far_away_is_left_out() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    assert!(!page.draw(VIEWPORT));
    let whole = page.scene.commands.len();
    assert!(page.draw(Size { width: 300.0, height: 20.0 }));
    assert!(page.scene.commands.len() < whole / 2);
    assert!(page.draw(VIEWPORT));
    assert_eq!(page.scene.commands.len(), whole);
}

#[test]
fn a_moving_mask_is_reported_and_a_name_without_a_mask_is_not() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    assert!(page.scene.missing.is_empty());
    page.set(3, Input::Text("shimmer"));
    let [(element, _)] = page.scene.missing[..] else { panic!("one mask") };
    assert!(page.scene.commands.iter().any(|c| c.element == element && matches!(c.step, Step::Fill { .. })));
}

#[test]
fn a_presented_display_replays_the_same_effect_tree() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    let mut display = loom_runtime::display::Display::default();
    page.layout.display(VIEWPORT, Grid::default(), &mut display);
    let mut replay = Scene::default();
    assert!(page.layout.display_scene(&display, &mut replay));
    assert_eq!(replay.commands, page.scene.commands);
    assert_eq!(replay.stops, page.scene.stops);
    assert_eq!(replay.gradients, page.scene.gradients);
    assert_eq!(replay.dashes, page.scene.dashes);
}

#[test]
fn mask_groups_keep_path_image_and_animation_operands_through_edits() {
    use loom_runtime::display::{Cap, Join, MaskOperand};
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.set(
        3,
        Input::Record(&[
            ("path", Input::Text("M0,0 L10,10")),
            ("cap", Input::Text("square")),
            ("join", Input::Text("round")),
            ("outline", Input::List(&[Input::Double(-1.), Input::Double(4.)])),
            ("stroke", Input::Double(3.)),
            ("fillRule", Input::Text("evenOdd")),
        ]),
    );
    let operand = |page: &Page<'_>, kind| {
        page.groups()
            .into_iter()
            .find_map(|(_, effect, _)| match effect {
                Effect::Mask { kind: k, operand, .. } if k == kind => {
                    page.scene.masks.get(operand as usize).cloned()
                }
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        operand(&page, MaskKind::Path),
        MaskOperand::Path {
            trim: None,
            data: "M0,0 L10,10".into(),
            outline: vec![4.],
            stroke: 0.,
            cap: Cap::Square,
            join: Join::Round,
            even_odd: true
        }
    );
    page.set(
        3,
        Input::Record(&[
            ("image", Input::Text("mark")),
            ("value", Input::Text("circle")),
            ("slice", Input::Text("slice 1 2 3 4")),
            ("assetScale", Input::Double(2.)),
        ]),
    );
    assert_eq!(
        operand(&page, MaskKind::Image),
        MaskOperand::Image {
            name: "mark".into(),
            slice: Some("slice 1 2 3 4".into()),
            asset_scale: Some(2.),
            fallback: Some(MaskKind::Circle)
        }
    );
    page.set(3, Input::Text("thinking"));
    let band = operand(&page, MaskKind::Sweep).at(200., 0.).unwrap();
    assert_eq!((band.center, band.reach, band.alpha(-100.), band.alpha(100.)), (-100., 100., 0.6, 1.));
}

#[test]
fn solid_glass_uses_ordinary_paint_and_reacts_to_a_tint_edit() {
    let bytes = hex_bytes(include_str!("fixtures/glass-surface.txt"));
    let mut page = Page::open(&bytes);
    for rgb in [[1., 0., 0.], [0., 0., 1.]] {
        let [(range, style)] = page.scene.glass[..] else { panic!("one glass panel") };
        assert_eq!(style.tint, Some([rgb[0], rgb[1], rgb[2], 0.25]));
        let [shadow, fill, border] = range.slice(&page.scene.commands).unwrap() else {
            panic!("three fallback operations")
        };
        assert!(matches!(shadow.step, Step::Shadow { offset: [0., 1.], radius: 6., .. }));
        let Step::Fill { shell, color } = fill.step else { panic!("fill") };
        assert_eq!(shell.radii, [7.; 4]);
        assert_eq!(color, [0.75 + rgb[0] * 0.25, 0.75, 0.75 + rgb[2] * 0.25, 0.97]);
        assert!(matches!(border.step,Step::Border{stroke,..} if stroke.width==0.5));
        if rgb[0] == 1. {
            page.set(0, Input::Text("#0000ff"));
        }
    }
}

#[test]
fn chart_commands_resolve_live_samples_for_the_shared_plotter() {
    use loom_charts::{ChartKind, PlotInput, PlotLayout, Shape, Span};
    let bytes = hex_bytes(include_str!("fixtures/chart-series.txt"));
    let mut page = Page::open(&bytes);
    for (axis, expected) in [(vec![1., 1., 3.], vec![3., 0., 9.]), (vec![0., 1.], vec![9., 3.])] {
        let chart =
            page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
        assert_eq!(chart.kind, ChartKind::Area);
        let style = chart.series_style(0).unwrap().unwrap();
        assert_eq!((style.id.as_str(), style.name.as_str()), ("visits", "Visits"));
        assert!(chart.data(3).is_err());
        let data = chart.data(6).unwrap();
        assert_eq!(data.x(), axis);
        assert_eq!(data.series()[0].values(), expected);
        let input = PlotInput {
            data: &data,
            kind: chart.kind,
            size: loom_charts::Size { width: 100., height: 80. },
            scale: 2.,
            range: Span::new(0., 1.),
            left: Span::new(0., 10.),
            right: None,
            weights: &[1.],
            hovered: None,
            preview: false,
        };
        let mut paths = 0;
        PlotLayout::default()
            .paths(&input, |path| {
                assert_eq!(path.series, 0);
                assert!(matches!(path.shape, Shape::Line { points, .. } if points.len() >= 2));
                paths += 1;
            })
            .unwrap();
        assert_eq!(paths, 1);
        if axis.len() == 3 {
            page.session.step(&[Event::Set(SlotId(0), Input::List(&[]))]).unwrap();
            page.draw(VIEWPORT);
        }
    }
}

#[test]
fn surface_groups_limit_replication_and_backdrop_filters_by_document_trust() {
    use loom_runtime::page::{Page as LivePage, Surface};
    let bytes = hex_bytes(include_str!("fixtures/surface-filters.txt"));
    for (trust, limit, blur) in [(Trust::App, 1000, 200.), (Trust::Untrusted, 64, 30.)] {
        let surface = Surface { viewport: VIEWPORT, ..Surface::default() };
        let mut page = LivePage::open_bytes(&bytes, trust, &[], &[], surface, &mut Cells).unwrap();
        let snap = page.snapshot().unwrap();
        let mut scene = Scene::default();
        assert!(snap.layout.display_scene(snap.display, &mut scene));
        let (copies, inside) = scene
            .commands
            .iter()
            .enumerate()
            .find_map(|(i, c)| match c.step {
                Step::Group { effect: Effect::Replicate { copies, .. }, end } => {
                    Some((copies, i + 1..end as usize))
                }
                _ => None,
            })
            .unwrap();
        assert!(scene.commands[inside].iter().any(|c| matches!(c.step, Step::Fill { .. })));
        assert_eq!((copies.count, copies.offset, copies.scale, copies.delay), (limit, [3., 0.], 0.5, 0.1));
        assert_eq!(copies.rotation, std::f64::consts::PI);
        assert_eq!([0, 1, 4, 9].map(|i| copies.opacity(i)), [1., 0.75, 0., 0.]);
        let filter = scene
            .commands
            .iter()
            .find_map(|c| match c.step {
                Step::Backdrop { filter, .. } => Some(filter),
                _ => None,
            })
            .unwrap();
        assert_eq!((filter.blur, filter.saturation, filter.brightness), (blur, 1.5, -0.25));
        assert!(
            !scene
                .commands
                .iter()
                .any(|c| matches!(c.step, Step::Group { effect: Effect::Clip(_), .. }))
        );
        let next = page.step(&[Event::Set(SlotId(0), Input::Int(-3))], &[], surface, &mut Cells).unwrap();
        assert!(next.layout.display_scene(next.display, &mut scene));
        assert!(
            !scene
                .commands
                .iter()
                .any(|c| matches!(c.step, Step::Group { effect: Effect::Replicate { .. }, .. }))
        );
    }
}

#[test]
fn reducing_transparency_invalidates_the_glass_panel_once() {
    let bytes = hex_bytes(include_str!("fixtures/glass-surface.txt"));
    let mut page = Page::open(&bytes);
    page.scene.set_reduced_transparency(true);
    assert!(page.draw(VIEWPORT));
    let (range, _) = page.scene.glass[0];
    assert!(
        range
            .slice(&page.scene.commands)
            .unwrap()
            .iter()
            .any(|c| matches!(c.step,Step::Fill{color,..} if color[3]==1.))
    );
    assert!(!page.draw(VIEWPORT));
}

#[test]
fn ink_replay_culls_clips_and_moves_damage_into_the_source_space() {
    use loom_runtime::{
        display::{Affine, InkPlan, InkStep, Shell},
        model::Frame,
    };
    let rect = |x: f64| Frame { x, y: 0., width: 10., height: 10. };
    let shell = |x| Shell { frame: rect(x), radii: [0.; 4], smooth: false };
    let paint = |x| Step::Fill { shell: shell(x), color: [1.; 4] };
    let mut scene = Scene::default();
    scene.commands = [
        paint(80.),
        Step::Group { effect: Effect::Transform(Affine::moved(80., 0.)), end: 5 },
        Step::Group { effect: Effect::Clip(shell(0.)), end: 5 },
        paint(0.),
        paint(30.),
        paint(80.),
    ]
    .map(|step| Command { element: 0, instance: 0, step })
    .to_vec();
    use InkStep::*;
    let mut plan = InkPlan::default();
    assert_eq!(
        plan.replay(&scene, rect(80.)).unwrap(),
        &[Paint(0), Begin(1), Begin(2), Paint(3), End(2), End(1), Paint(5)]
    );
    assert_eq!(plan.replay(&scene, rect(30.)).unwrap(), &[]);
}

#[test]
fn ink_replay_keeps_the_whole_stencil_and_rejects_crossing_groups() {
    use loom_runtime::{
        display::{InkPlan, InkStep, MaskOperand, Shell},
        model::Frame,
    };
    let bounds = Frame { x: 0., y: 0., width: 100., height: 10. };
    let paint = |x| Step::Fill {
        shell: Shell { frame: Frame { x, width: 10., ..bounds }, radii: [0.; 4], smooth: false },
        color: [1.; 4],
    };
    let mut scene = Scene::default();
    scene.masks.push(MaskOperand::Shape(MaskKind::Content));
    scene.commands = [
        Step::Group {
            effect: Effect::Mask { kind: MaskKind::Content, bounds, stencil: 3, operand: 0 },
            end: 5,
        },
        paint(0.),
        paint(80.),
        paint(0.),
        paint(80.),
    ]
    .map(|step| Command { element: 0, instance: 0, step })
    .to_vec();
    use InkStep::*;
    let mut plan = InkPlan::default();
    assert_eq!(
        plan.replay(&scene, Frame { width: 10., ..bounds }).unwrap(),
        &[Begin(0), Paint(1), Stencil(0), Paint(3), Paint(4), End(0)]
    );
    scene.commands[1].step = Step::Group { effect: Effect::Opacity(0.5), end: 4 };
    assert!(plan.replay(&scene, bounds).is_err());
    scene.commands.clear();
    assert!(plan.replay(&scene, bounds).unwrap().is_empty());
}

#[test]
fn projective_groups_preserve_affine_columns_perspective_and_the_pivot() {
    let bytes = hex_bytes(include_str!("fixtures/surface-matrix.txt"));
    let mut page = Page::open(&bytes);
    fn matrix(page: &Page<'_>) -> ([f64; 16], [f64; 2]) {
        page.groups()
            .into_iter()
            .find_map(|(_, effect, _)| match effect {
                Effect::Project { matrix, anchor } => Some((page.scene.matrices[matrix as usize].0, anchor)),
                _ => None,
            })
            .unwrap()
    }
    let (m, anchor) = matrix(&page);
    assert_eq!(m, [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 12., 0., 1.]);
    assert!(anchor.iter().all(|p| p.is_finite()));
    let full = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., -0.002, 8., 9., 10., 1.];
    page.set(0, Input::Record(&[("matrix", Input::List(&full.map(Input::Double)))]));
    assert_eq!(matrix(&page), (full, anchor));
    page.set(0, Input::List(&[]));
    assert!(page.scene.matrices.is_empty());
    page.set(1, Input::Double(90.));
    let (m, still) = matrix(&page);
    assert_eq!(still, anchor);
    assert!((m[6] - 1.).abs() < 1e-12);
    assert!((m[7] + 1. / 400.).abs() < 1e-12);
    assert_eq!(m[15], 1.);
}

#[test]
fn chart_selection_follows_ranges_series_ids_and_boolean_lists() {
    let bytes = hex_bytes(include_str!("fixtures/chart-selection.txt"));
    let mut page = Page::open(&bytes);
    let state = |page: &Page<'_>| {
        let chart = page
            .scene
            .commands
            .iter()
            .find_map(|cmd| cmd.chart(&page.session, &page.layout).unwrap())
            .unwrap();
        let data = chart.data(9).unwrap();
        let selection = chart.selection(&data).unwrap();
        (data, selection)
    };
    let (data, selection) = state(&page);
    assert_eq!(selection.range, loom_charts::Span::new(0.2, 0.8));
    assert!(selection.dual_axis);
    assert_eq!(selection.visible, [false, true]);
    assert_eq!(selection.pie(&data, None, None).iter().map(|s| s.series).collect::<Vec<_>>(), [1]);
    page.session
        .step(&[
            Event::Set(SlotId(0), Input::List(&[Input::Text("unknown")])),
            Event::Set(SlotId(1), Input::Record(&[("min", Input::Double(1.)), ("end", Input::Double(1.))])),
        ])
        .unwrap();
    page.draw(VIEWPORT);
    let (_, selection) = state(&page);
    assert_eq!(selection.range, loom_charts::Span::new(0.9, 1.));
    assert_eq!(selection.visible, [true, true]);
    page.session
        .step(&[Event::Set(SlotId(0), Input::List(&[Input::Bool(false), Input::Bool(false)]))])
        .unwrap();
    page.draw(VIEWPORT);
    assert_eq!(state(&page).1.visible, [false, false]);
}

#[test]
fn alpha_filters_apply_signed_morphology_and_threshold_before_tint() {
    use loom_runtime::display::AlphaFilter::*;
    use loom_runtime::page::{Page as LivePage, Surface};
    let bytes = hex_bytes(include_str!("fixtures/surface-alpha.txt"));
    for (trust, limit) in [(Trust::Untrusted, 8.), (Trust::App, 64.)] {
        let surface = Surface { viewport: VIEWPORT, ..Surface::default() };
        let mut page = LivePage::open_bytes(&bytes, trust, &[], &[], surface, &mut Cells).unwrap();
        let snap = page.snapshot().unwrap();
        let mut scene = Scene::default();
        assert!(snap.layout.display_scene(snap.display, &mut scene));
        assert_eq!(
            scene.filters[0].filters().collect::<Vec<_>>(),
            [
                Morphology(-limit),
                Blur(limit),
                Matrix { gain: 2., bias: 0., rgb: [0.; 3] },
                Clamp,
                Matrix { gain: -1., bias: 1., rgb: [1., 0., 0.] },
            ]
        );
        let edit = Input::Record(&[
            ("threshold", Input::Double(f64::NAN)),
            ("radius", Input::Double(f64::INFINITY)),
        ]);
        let next = page.step(&[Event::Set(SlotId(0), edit)], &[], surface, &mut Cells).unwrap();
        assert!(next.layout.display_scene(next.display, &mut scene));
        assert_eq!(scene.filters[0].radius, 0.);
        assert_eq!(scene.filters[0].threshold, Some([255., -127.]));
    }
}

#[test]
fn visible_sweeps_follow_frame_time_and_stop_requesting_frames_after_removal() {
    use loom_runtime::display::Stage;
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.set(3, Input::Text("thinking"));
    let mut scene = Scene::default();
    let render = |page: &mut Page<'_>, time, scene: &mut Scene| {
        page.layout.scene_at(Stage::at(time), VIEWPORT, Grid::default(), scene)
    };
    assert!(render(&mut page, 0., &mut scene));
    let [(group, start)] = scene.mask_bands[..] else { panic!("one moving mask") };
    assert!(matches!(
        scene.commands[group as usize].step,
        Step::Group { effect: Effect::Mask { kind: MaskKind::Sweep, .. }, .. }
    ));
    assert_eq!(scene.wake, Some(1. / 60.));
    let mut display = loom_runtime::display::Display::default();
    page.layout.display(VIEWPORT, Grid::default(), &mut display);
    let mut snapshot_scene = Scene::default();
    assert!(page.layout.display_scene(&display, &mut snapshot_scene));
    assert_eq!(snapshot_scene.sample_masks(0.), &[(group, start)]);
    assert!(!render(&mut page, 0., &mut scene));
    assert!(render(&mut page, 0.5, &mut scene));
    assert!(scene.mask_bands[0].1.center > start.center);
    page.set(3, Input::Text("circle"));
    assert!(render(&mut page, 1., &mut scene));
    assert!(scene.mask_bands.is_empty());
    assert_eq!(scene.wake, None);
    assert!(!render(&mut page, 2., &mut scene));
}

#[test]
fn chart_plot_emits_series_paths_and_pie_sectors_in_the_chart_frame() {
    use loom_runtime::display::{ChartMark, ChartPlot, ChartStage};
    use loom_runtime::model::Frame;
    let mut plot = ChartPlot::default();
    for (fixture, pie) in [
        (include_str!("fixtures/chart-series.txt"), false),
        (include_str!("fixtures/chart-selection.txt"), true),
    ] {
        let bytes = hex_bytes(fixture);
        let page = Page::open(&bytes);
        let source =
            page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
        let data = source.data(9).unwrap();
        let mut settings = source.selection(&data).unwrap();
        let bounds = Frame { x: 12., y: 10., width: 300., height: 200. };
        let mut count = 0;
        plot.draw(&data, source.kind, &settings, bounds, 2., |frame, mark| {
            count += 1;
            assert_eq!(frame, Frame { x: 28., y: 50., width: 268., height: 125. });
            assert_eq!(matches!(mark, ChartMark::Pie(_)), pie);
        })
        .unwrap();
        assert_eq!(count, 1);
        settings.stage = ChartStage::Skeleton;
        plot.draw(&data, source.kind, &settings, bounds, 2., |_, _| panic!("skeleton has no plot")).unwrap();
    }
}

#[test]
fn a_flat_glass_panel_uses_the_base_tint_for_its_resolved_appearance() {
    let bytes = hex_bytes(include_str!("fixtures/glass-palette.txt"));
    let mut page = Page::open(&bytes);
    let mut fill = |tints: &[(&str, [f64; 4])]| {
        let tokens = tints.iter().map(|&(name, rgba)| (name.to_owned(), rgba)).collect();
        page.layout.wear(Theme::new(false, tokens), &page.session).unwrap();
        assert!(page.draw(VIEWPORT));
        assert!(!page.draw(VIEWPORT));
        let (range, style) = page.scene.glass[0];
        let fill = range.slice(&page.scene.commands).unwrap().iter().find_map(|c| match c.step {
            Step::Fill { color, .. } => Some(color), _ => None,
        });
        (page.scene.glass_tint(style), fill.unwrap())
    };
    let red = ("glassBase", [1., 0., 0., 1.]);
    let own = fill(&[red, ("glassBaseDark", [0., 1., 0., 0.7])]);
    assert_eq!(own, (Some([0., 1., 0., 0.25]), [0.17 * 0.75, 0.17 * 0.75 + 0.25, 0.18 * 0.75, 0.94]));
    let next = fill(&[red, ("glassBaseDark", [0., 0., 1., 0.7])]);
    assert_eq!(next, (Some([0., 0., 1., 0.25]), [0.17 * 0.75, 0.17 * 0.75, 0.18 * 0.75 + 0.25, 0.94]));
    assert_eq!(fill(&[red]).0, None);
}

#[test]
fn cutouts_are_isolated_with_their_siblings() {
    let original = bytes();
    let page = Page::open(&original);
    assert!(!page.groups().iter().any(|g| matches!(g.1, Effect::Composite(_))));
    let name = b"\x08multiply";
    let at = original.windows(name.len()).position(|s| s == name).unwrap();
    for (blend, expected) in [
        ("destinationOut", Mixing::DestinationOut),
        ("sourceOut", Mixing::SourceOut),
        ("copy", Mixing::Copy),
    ] {
        let mut data = original.clone();
        let replacement = [vec![blend.len() as u8], blend.as_bytes().to_vec()].concat();
        data.splice(at..at + name.len(), replacement);
        let page = Page::open(&data);
        let groups = page.groups();
        let composites: Vec<_> = groups.iter().filter(|g| matches!(g.1, Effect::Composite(_))).collect();
        assert_eq!(composites.len(), 1);
        assert!(composites[0].2.iter().any(|command| matches!(command.step,
            Step::Group { effect: Effect::Mix(mode), .. } if mode == expected)));
    }
}

#[test]
fn step_chart_preserves_the_plot_origin_and_local_series_paths() {
    use loom_runtime::model::Frame;
    let bytes = hex_bytes(include_str!("fixtures/chart-series.txt"));
    let page = Page::open(&bytes);
    let mut source =
        page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
    let bounds = Frame { x: 12., y: 10., width: 300., height: 200. };
    assert!(source.step_chart(bounds, 2., false).unwrap().is_none());
    source.kind = loom_charts::ChartKind::Step;
    let chart = source.step_chart(bounds, 2., false).unwrap().unwrap();
    assert_eq!(chart.plot, Frame { x: 28., y: 50., width: 268., height: 125. });
    assert!(!chart.strokes.is_empty());
    assert!(!chart.vertical.is_empty());
    assert!(chart.title.is_empty());
    for (index, stroke) in chart.strokes {
        assert_eq!(index, 0);
        assert!(stroke.len() > 1);
        assert!(stroke.windows(2).all(|p| p[0].x == p[1].x || p[0].y == p[1].y));
    }
}

#[test]
fn step_preview_uses_the_full_axis_and_preserves_the_selection() {
    use loom_runtime::model::Frame;
    let bytes = hex_bytes(include_str!("fixtures/chart-series.txt"));
    let page = Page::open(&bytes);
    let mut source =
        page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
    let area = Frame { x: 28., y: 11., width: 268., height: 46. };
    assert!(source.step_preview(area, 2., false).unwrap().is_none());
    source.kind = loom_charts::ChartKind::Step;
    let preview = source.step_preview(area, 2., false).unwrap().unwrap();
    let data = source.data(1024).unwrap();
    let selection = source.selection(&data).unwrap();
    assert_eq!((preview.lower, preview.upper), (selection.range.lower, selection.range.upper));
    assert!(!preview.strokes.is_empty());
    let path = &preview.strokes[0].1;
    assert_eq!(path.first().unwrap().x, 0.);
    assert_eq!(path.last().unwrap().x, area.width);
}

#[test]
fn zoomed_step_chart_resolves_its_header_from_the_layered_options() {
    use loom_runtime::model::Frame;
    let bytes = hex_bytes(include_str!("fixtures/chart-zoom.txt"));
    let page = Page::open(&bytes);
    let source =
        page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
    let bounds = Frame { x: 0., y: 0., width: 412., height: 250. };
    let chart = source.step_chart(bounds, 2., false).unwrap().unwrap();
    assert_eq!(chart.zoom, Some(("‹ Go back".into(), true)));
    assert!(!chart.title.is_empty());
    assert!(chart.dual_axis);
}

#[test]
fn drawn_outlines_keep_their_places_and_never_shape_glass() {
    use loom_runtime::display::{PathSource, Stage};
    let bytes = hex_bytes(include_str!("fixtures/drawn-outlines.txt"));
    let mut page = Page::open(&bytes);
    let seen = [
        (0., [33., 1629., 41105687.072848074]),
        (0.05, [34., 1638., 41155325.80624167]),
        (0.6, [35., 1649., 41658630.489565365]),
        (0.65, [35., 1869., 41972579.495270066]),
        (0.9, [35., 6259., 44952934.90255994]),
        (1.4, [35., 1821., 42180187.42977292]),
        (3., [35., 1701., 41677535.251363166]),
    ];
    for (step, (time, expected)) in seen.into_iter().enumerate() {
        if step == 2 {
            let load = [Event::Set(SlotId(0), Input::Text("fetching")), Event::Set(SlotId(1), Input::Double(0.4))];
            page.session.step(&load).unwrap();
        }
        page.layout.show(&mut page.session, &mut Cells, VIEWPORT).unwrap();
        page.layout.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut page.scene);
        let scene = &page.scene;
        let mut sum = [0.; 3];
        for command in &scene.commands {
            if let Step::Path { path, .. } = command.step {
                let (outline, whole) = scene.outline(path).unwrap().prefix().unwrap();
                assert!(whole);
                sum[0] += 1.;
                sum[1] += outline.verbs.iter().zip(1..).map(|(verb, at)| f64::from(*verb + 1) * f64::from(at)).sum::<f64>();
                sum[2] += outline.points.as_flattened().iter().zip(1..).map(|(n, at)| n * n * f64::from(at)).sum::<f64>();
            }
        }
        for (found, expected) in sum.into_iter().zip(expected) {
            assert!((found - expected).abs() < 1e-2, "{time}: {sum:?}");
        }
        let first = scene.paths.iter().find_map(|path| match path {
            PathSource::Drawn { verbs, points, .. } => Some((verbs.start, points.start)),
            PathSource::Text(_) => None,
        });
        assert_eq!(first, Some((0, 0)));
        assert_eq!(scene.glass.len(), 7);
        for (range, _) in &scene.glass {
            for command in range.slice(&scene.commands).unwrap() {
                if let Step::Path { path, .. } = command.step {
                    assert!(matches!(scene.paths[path as usize], PathSource::Text(_)));
                }
            }
        }
    }
}

#[test]
fn line_chart_and_preview_share_the_series_and_use_rounded_strokes() {
    use loom_runtime::model::Frame;
    let bytes = hex_bytes(include_str!("fixtures/chart-series.txt"));
    let page = Page::open(&bytes);
    let mut source =
        page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
    source.kind = loom_charts::ChartKind::Line;
    let bounds = Frame { x: 12., y: 10., width: 300., height: 200. };
    let chart = source.stroke_chart(bounds, 2., false).unwrap().unwrap();
    let preview = source.stroke_preview(bounds, 2., false).unwrap().unwrap();
    assert_eq!(chart.colors, preview.colors);
    assert!(!chart.strokes.is_empty());
    assert!(!preview.strokes.is_empty());
    assert!(!source.mitered_stroke());
    source.kind = loom_charts::ChartKind::Step;
    assert!(source.mitered_stroke());
}

#[test]
fn only_the_preview_stacks_the_series_of_a_grouped_bar_chart() {
    use loom_charts::ChartKind;
    use loom_runtime::model::Frame;
    let bytes = hex_bytes(include_str!("fixtures/chart-selection.txt"));
    let mut page = Page::open(&bytes);
    page.set(0, Input::List(&[Input::Bool(true), Input::Bool(true)]));
    let mut source =
        page.scene.commands.iter().find_map(|c| c.chart(&page.session, &page.layout).unwrap()).unwrap();
    let bounds = Frame { x: 0., y: 0., width: 300., height: 200. };
    let strip = Frame { height: 40., ..bounds };
    source.kind = ChartKind::Bars;
    let grouped = source.stroke_chart(bounds, 2., false).unwrap().unwrap();
    let preview = source.stroke_preview(strip, 2., false).unwrap().unwrap();
    source.kind = ChartKind::StackedBars;
    let stacked = source.stroke_chart(bounds, 2., false).unwrap().unwrap();
    let expected = source.stroke_preview(strip, 2., false).unwrap().unwrap();
    assert_ne!(grouped.bars, stacked.bars);
    assert_eq!(preview.bars.len(), 2);
    let lower = preview.bars[0].1[0];
    let upper = preview.bars[1].1[0];
    assert_eq!((lower.x, lower.y), (upper.x, upper.y + upper.height));
    assert_eq!(preview.bars, expected.bars);
}

#[test]
fn chart_legend_and_grouped_axis_ticks_match_swift_rules() {
    use loom_runtime::model::Frame;
    let bytes = hex_bytes(include_str!("fixtures/chart-selection.txt"));
    let page = Page::open(&bytes);
    let mut source = page
        .scene
        .commands
        .iter()
        .find_map(|c| c.chart(&page.session, &page.layout).unwrap())
        .unwrap();
    let legend = source.chart_legend(false).unwrap().unwrap();
    assert_eq!(legend.chips.len(), 2);
    assert_eq!(
        legend.chips.iter().map(|c| c.active).collect::<Vec<_>>(),
        [false, true]
    );
    assert!(legend.chips.iter().all(|chip| !chip.title.is_empty()));
    source.kind = loom_charts::ChartKind::Line;
    let bounds = Frame { x: 0., y: 0., width: 412., height: 250. };
    let chart = source.stroke_chart(bounds, 2., false).unwrap().unwrap();
    assert!(!chart.vertical.is_empty());
    assert!(chart.vertical.iter().all(|(_, label, _, _)| !label.contains(',')));
}

#[test]
fn a_cube_turns_its_first_two_children_and_draws_only_those_that_face_the_viewer() {
    let bytes = hex_bytes(include_str!("fixtures/cube-sides.txt"));
    let mut page = Page::open(&bytes);
    fn sides(page: &Page<'_>) -> Vec<u32> {
        let commands = page.scene.commands.iter();
        commands.filter(|command| matches!(command.step, Step::Control { kind: Kind::Media, .. })).map(|command| command.element).collect()
    }
    fn turned(page: &Page<'_>) -> Vec<u32> {
        let groups = page.groups().into_iter();
        groups.filter(|(_, effect, _)| matches!(effect, Effect::Project { .. })).map(|(element, ..)| element).collect()
    }
    let rest = sides(&page);
    let &[front, third] = &rest[..] else { panic!("two pictures at rest: {rest:?}") };
    page.set(0, Input::Double(0.01));
    assert_eq!(sides(&page), [front, third]);
    page.set(0, Input::Double(0.5));
    let half = sides(&page);
    assert_eq!((half.len(), half[0], half[2]), (3, front, third));
    assert_eq!(turned(&page), half[..2]);
    page.set(0, Input::Double(0.99));
    assert_eq!(sides(&page), [half[1], third]);
    page.set(2, Input::Bool(false));
    assert_eq!(sides(&page), half);
    page.set(2, Input::Bool(true));
    page.set(4, Input::Int(1));
    assert!(sides(&page).is_empty());
    page.set(0, Input::Double(0.5));
    assert_eq!((sides(&page), turned(&page)), (vec![front], vec![front]));
    page.set(4, Input::Int(0));
    assert!(sides(&page).is_empty() && turned(&page).is_empty());
}
