use super::*;
use loom_render::runtime::{Align, Rgba};

impl Bindings for Fixture {
    fn corners(&self, layer: &DisplayLayer) -> Result<([f32; 4], bool), Error> {
        let Command::Quad(i) = self.commands[layer.instance as usize] else {
            return Err(Error::Index);
        };
        let shape = self.quads[i as usize].shape;
        Ok((shape.radii, shape.smooth))
    }
    fn text(
        &self,
        layer: &DisplayLayer,
        _: Frame,
        _: Rgba,
        _: Align,
    ) -> Result<&[TextLine], Error> {
        let Command::Text(i) = self.commands[layer.instance as usize] else {
            return Err(Error::Index);
        };
        Ok(std::slice::from_ref(&self.text[i as usize]))
    }
    fn picture(&self, layer: &DisplayLayer, _: Frame) -> Result<Picture, Error> {
        let Command::Picture(i) = self.commands[layer.instance as usize] else {
            return Err(Error::Index);
        };
        Ok(self.pictures[i as usize])
    }
    fn vector(
        &self,
        layer: &DisplayLayer,
        _: Frame,
        id: u32,
        _: Rgba,
        _: Option<Rgba>,
    ) -> Result<DisplayList<'_>, Error> {
        let command = &self.commands[layer.instance as usize];
        assert!(matches!(*command,Command::Path(index) if index==id));
        Ok(DisplayList {
            commands: std::slice::from_ref(command),
            ..self.list()
        })
    }
}

pub(super) fn runtime(fixture: &Fixture) -> Display {
    let mut display = Display::default();
    let viewport = Frame {
        x: 0.,
        y: 0.,
        width: 96.,
        height: 72.,
    };
    let rgba = |color: u32| color.to_be_bytes().map(|c| f64::from(c) / 255.);
    for (index, &cmd) in fixture.commands.iter().enumerate() {
        let op = match cmd {
            Command::Quad(i) => {
                let q = fixture.quads[i as usize];
                let frame = q.shape.frame;
                let radius = f64::from(q.shape.radii[0]);
                if q.border > 0. {
                    assert_eq!(q.color, 0);
                    Op::Stroke {
                        frame,
                        color: rgba(q.border_color),
                        width: f64::from(q.border),
                        radius,
                    }
                } else if radius != 0. {
                    Op::Corners {
                        frame,
                        color: rgba(q.color),
                    }
                } else {
                    Op::Fill {
                        frame,
                        color: rgba(q.color),
                        radius,
                        ellipse: false,
                    }
                }
            }
            Command::Text(_) => Op::Text {
                frame: viewport,
                color: [1.; 4],
                align: Align::Start,
            },
            Command::Picture(i) => {
                let shape = fixture.pictures[i as usize].shape;
                Op::Picture {
                    frame: shape.frame,
                    radius: f64::from(shape.radii[0]),
                }
            }
            Command::Path(i) => Op::Vector {
                frame: viewport,
                picture: i,
                color: rgba(fixture.paths[i as usize].color),
                tint: None,
            },
            _ => panic!("unbound operation"),
        };
        display.layers.push(DisplayLayer {
            element: index as u32,
            instance: index as u32,
            frame: viewport,
            clip: viewport,
            opacity: 1.,
            ops: display.ops.len() as u32,
        });
        display.ops.push(op);
    }
    display
}

#[test]
fn runtime_clips_opacity_and_idle_revisions_match_command_tables() {
    let mut renderer = Presenter::default();
    let surface = Surface {
        width: 96.,
        height: 72.,
        scale: 2.,
        effects: false,
    };
    let mut revision = Revision {
        display: 0,
        resources: 1,
        session: 1,
    };
    let commands = Fixture::read(
        "clip 9 4 50 55 3\nopacity 0.625 2\nquad 0 0 50 62 0 ff0000ff 0 00000000\nquad 12 12 50 38 0 0000ffff 0 00000000",
    );
    assert_eq!(
        renderer.update(surface, revision, commands.list()),
        Ok(Damage::Full)
    );
    let mut display = Display::default();
    let frame = commands.quads[0].shape.frame;
    display.layers.push(DisplayLayer {
        element: 0,
        instance: 0,
        frame,
        clip: Frame {
            x: 9.,
            y: 4.,
            width: 50.,
            height: 55.,
        },
        opacity: 0.625,
        ops: 0,
    });
    for quad in &commands.quads {
        display.ops.push(Op::Fill {
            frame: quad.shape.frame,
            color: quad.color.to_be_bytes().map(|c| f64::from(c) / 255.),
            radius: 0.,
            ellipse: false,
        });
    }
    revision.display += 1;
    assert_eq!(
        renderer.update(surface, revision, &display),
        Ok(Damage::None)
    );
    display.layers[0].ops = 999;
    assert_eq!(
        renderer.update(surface, revision, &display),
        Ok(Damage::None)
    );
    revision.display += 1;
    assert_eq!(
        renderer.update(surface, revision, &display),
        Err(Error::Index)
    );
    display.layers[0].ops = 0;
    display.ops.push(Op::Picture { frame, radius: 4. });
    assert_eq!(
        renderer.update(surface, revision, &display),
        Err(Error::Resource)
    );
}

#[test]
fn retained_plain_boxes_use_less_than_a_quarter_of_the_item_storage() {
    use super::super::super as host;
    let mut bridge = Stage::default();
    let surface = Surface {
        width: 96.,
        height: 72.,
        scale: 1.,
        effects: false,
    };
    let mut display = Display::default();
    let clip = Frame {
        x: 0.,
        y: 0.,
        width: 96.,
        height: 72.,
    };
    host::swap(&mut bridge);
    host::begin(rect(0., 0., 96., 72.), 1.);
    for i in 0u32..4096 {
        let frame = Frame {
            x: f64::from(i % 92) + 0.25,
            y: f64::from(i / 92) + 0.5,
            width: 3.5,
            height: 2.25,
        };
        let color = i.wrapping_mul(2654435761) | 255;
        let [x, y, w, h] = placement(frame);
        host::loom_quad(x, y, w, h, 0., 0., 0., 0., color, 0., 0);
        display.layers.push(DisplayLayer {
            element: i,
            instance: i,
            frame,
            clip,
            opacity: 1.,
            ops: i,
        });
        display.ops.push(Op::Fill {
            frame,
            color: color.to_be_bytes().map(|v| f64::from(v) / 255.),
            radius: 0.,
            ellipse: false,
        });
    }
    let baseline = host::end();
    host::swap(&mut bridge);
    let mut presenter = Presenter::default();
    presenter
        .update(
            surface,
            Revision {
                session: 1,
                display: 1,
                resources: 1,
            },
            &display,
        )
        .unwrap();
    let old = baseline.frame.as_ref().unwrap();
    let new = presenter.scene.as_ref().unwrap().frame.as_ref().unwrap();
    assert_eq!(old.items.len(), 4096);
    assert_eq!(new.items.len(), 1);
    let Shape::Specks(packed) = &new.items[0].shape else {
        panic!()
    };
    assert_eq!(packed.len(), 4096);
    let old_bytes = old.items.capacity() * std::mem::size_of::<Item>();
    let new_bytes =
        new.items.capacity() * std::mem::size_of::<Item>()
            + std::mem::size_of_val(packed.as_slice());
    println!("retained items bytes, bridge {old_bytes}, runtime {new_bytes}");
    assert!(new_bytes * 4 < old_bytes);
}

#[test]
fn dense_batches_only_damage_the_changed_run() {
    let mut fixture = Fixture::read(&"quad 1 1 3 3 0 ff0000ff 0 00000000\n".repeat(64));
    fixture.quads[30].shape.frame = Frame {
        x: 10.,
        y: 11.,
        width: 4.,
        height: 3.,
    };
    let surface = Surface {
        width: 40.,
        height: 40.,
        scale: 2.,
        effects: false,
    };
    let mut presenter = Presenter::default();
    let mut update = |display, fixture: &Fixture| {
        presenter
            .update(
                surface,
                Revision {
                    session: 1,
                    resources: 1,
                    display,
                },
                &runtime(fixture),
            )
            .unwrap()
    };
    assert_eq!(update(1, &fixture), Damage::Full);
    assert_eq!(update(2, &fixture), Damage::None);
    fixture.quads[30].shape.frame.x = 20.;
    assert_eq!(
        update(3, &fixture),
        Damage::Pixels {
            left: 19,
            top: 21,
            right: 49,
            bottom: 29
        }
    );
    fixture.commands.remove(30);
    assert_eq!(
        update(4, &fixture),
        Damage::Pixels {
            left: 39,
            top: 21,
            right: 49,
            bottom: 29
        }
    );
    fixture.commands.insert(30, Command::Quad(30));
    assert_eq!(
        update(5, &fixture),
        Damage::Pixels {
            left: 39,
            top: 21,
            right: 49,
            bottom: 29
        }
    );
}

#[test]
fn flat_instance_tables_match_all_six_operations() {
    use loom_render::bindings::{Content, Instance, Prepared};
    let _guard = media::tests::exclusive();
    let mut window = Capture::open(96., 72., 1.5).unwrap();
    let mut fixture = Fixture::read_at(RUNTIME, 1.5);
    fixture.prepare_resources().unwrap();
    let clip = [fixture.quads[1].shape];
    let mut instances = [Instance::default(); 7];
    instances[1].content = Content::Text(TableRange { start: 0, count: 1 });
    instances[2].content = Content::Picture(0);
    instances[3].content = Content::Picture(1);
    instances[4].corners = Some(0);
    instances[6].content = Content::Vector {
        picture: 0,
        drawing: 0,
    };
    use loom_render::{
        list::Trust,
        vector::{VectorDrawing, VectorPaint, VectorPicture},
    };
    let mut source = VectorPicture {
        view_box: [0., 0., 96., 72.],
        verbs: vec![0, 1, 1, 4].into(),
        ..Default::default()
    };
    source.nodes.to_mut().resize_with(1, Default::default);
    let node = &mut source.nodes.to_mut()[0];
    node.end = 1;
    node.verb_count = 4;
    node.fill = VectorPaint::Current;
    for p in [61., 9., 92., 12., 80., 52.] {
        source.points.push(p);
    }
    let pictures = [source];
    let drawing = VectorDrawing::from_op(
        &pictures,
        fixture.runtime.as_ref().unwrap().ops[6],
        Trust::Untrusted,
    )
    .unwrap();
    let drawings = [drawing.list()];
    let prepared = Prepared {
        instances: &instances,
        corners: &clip,
        lines: &fixture.text,
        pictures: &fixture.pictures,
        drawings: &drawings,
        ..Default::default()
    };
    let display = fixture.runtime.as_ref().unwrap();
    let revision = Revision {
        session: 7,
        display: 1,
        resources: 2,
    };
    let image = window
        .render(
            revision,
            RuntimeFrame {
                display,
                resources: &prepared,
            },
        )
        .unwrap()
        .unwrap();
    let mut reference = Capture::open(96., 72., 1.5).unwrap();
    let direct = reference.render(revision, fixture.list()).unwrap().unwrap();
    assert_eq!(image, direct);
    assert!(
        window
            .render(
                revision,
                RuntimeFrame {
                    display,
                    resources: &prepared
                }
            )
            .unwrap()
            .is_none()
    );
    let empty = Prepared {
        drawings: &[],
        ..prepared
    };
    assert!(matches!(
        window.render(
            Revision {
                resources: 3,
                ..revision
            },
            RuntimeFrame {
                display,
                resources: &empty
            }
        ),
        Err(Error::Index)
    ));
    assert_eq!(window.expose().unwrap(), image);
}

#[test]
fn inline_image_uses_its_shaped_run_and_only_one_appearance_fade() {
    use loom_render::{
        bindings::{Content, Instance, Prepared},
        inline::{Band, Mark},
    };
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(64., 32., 1.).unwrap();
    let picture = resources::DecodedPicture::rgba(1, 1, &[255; 4]).unwrap();
    let source = "a⭐z";
    let face = resources::Face {
        family: ".SystemUIFont",
        size: 15.,
        weight: 400.,
        flags: 0,
        color: 0xffffffff,
    };
    let make = |start, count, attachment| resources::Span {
        bytes: TableRange { start, count },
        face,
        gap: 0.,
        kern: 0.,
        attachment,
    };
    let runs = [make(0, 1, None), make(1, 3, Some(14.)), make(4, 1, None)];
    let rows = [resources::Row {
        bytes: TableRange { start: 0, count: 5 },
        cut: None,
    }];
    let shaped = resources::ShapedText::prepare(source, face, &runs, &rows).unwrap();
    let mut metrics = vec![];
    let [ascent, descent] = shaped.measure_lines(&mut metrics).unwrap();
    assert_eq!(metrics.len(), 1);
    assert!(metrics[0].width > 14.);
    let bands = [Band {
        origin: [3., 20.],
        ascent,
        descent,
    }];
    let mut mark = Mark {
        bytes: runs[1].bytes,
        image: Some(picture.handle().unwrap()),
        height: Some(14.),
        tint: Some(0x0088ff80),
        ..Default::default()
    };
    let mut display = Display::default();
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 64.,
        height: 32.,
    };
    display.layers.push(DisplayLayer {
        element: 0,
        instance: 0,
        frame,
        clip: frame,
        opacity: 1.,
        ops: 0,
    });
    display.ops.push(Op::Text {
        frame,
        color: [1.; 4],
        align: Align::Start,
    });
    let lines = [TextLine {
        block: shaped.handle(),
        line: 0,
        x: 3.,
        baseline: 20.,
        scale: 1.,
        opacity: 1.,
        tint: None,
    }];
    let mut pictures = Vec::new();
    for (i, shown) in [0., 0.5, 1.].into_iter().enumerate() {
        mark.shown = shown;
        pictures.clear();
        let attachments = shaped
            .inline_pictures(&[mark], &bands, &mut pictures, |_, frame| frame)
            .unwrap();
        assert_eq!(attachments.count, u32::from(i != 0));
        if let Some(p) = pictures.first() {
            assert_eq!(p.opacity as f64, shown);
            assert_eq!(p.tint, mark.tint);
            let extent = text::loom_text_extent(shaped.handle(), 0, 1, 4);
            assert_eq!(
                p.image.width,
                f64::from(extent.right) - f64::from(extent.left)
            );
            assert_eq!(p.image.height, 14.);
        }
        let instances = [Instance {
            content: Content::Text(TableRange { start: 0, count: 1 }),
            attachments,
            ..Default::default()
        }];
        let resources = Prepared {
            instances: &instances,
            pictures: &pictures,
            lines: &lines,
            ..Default::default()
        };
        let rev = Revision {
            session: 1,
            display: i as u64,
            resources: 1,
        };
        let rendered = capture
            .render(
                rev,
                RuntimeFrame {
                    display: &display,
                    resources: &resources,
                },
            )
            .unwrap()
            .unwrap();
        let commands = [Command::Text(0), Command::Picture(0)];
        let expected = DisplayList {
            commands: &commands[..1 + pictures.len()],
            text: &lines,
            pictures: &pictures,
            ..Default::default()
        };
        let mut direct = Capture::open(64., 32., 1.).unwrap();
        assert_eq!(rendered, direct.render(rev, expected).unwrap().unwrap());
    }
    let single = resources::ShapedText::prepare(
        "⭐",
        face,
        &[make(0, 3, Some(14.))],
        &[resources::Row {
            bytes: TableRange { start: 0, count: 3 },
            cut: None,
        }],
    )
    .unwrap();
    let mut alone = Vec::new();
    single
        .inline_pictures(
            &[Mark {
                bytes: TableRange { start: 0, count: 3 },
                ..mark
            }],
            &bands,
            &mut alone,
            |_, frame| frame,
        )
        .unwrap();
    assert_eq!(alone[0].image.width, 14.);
    let hidden = resources::ShapedText::prepare(
        source,
        face,
        &runs,
        &[resources::Row {
            cut: Some(runs[1].bytes),
            ..rows[0]
        }],
    )
    .unwrap();
    assert_eq!(
        hidden
            .inline_pictures(&[mark], &bands, &mut pictures, |_, frame| frame)
            .unwrap()
            .count,
        0
    );
}

#[test]
fn a_tab_marker_is_drawn_by_the_lens_program_and_flat_without_transparency() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Scene, Shell, Step, TabLook};
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageSurface, Size};
    let hex = include_str!("../runtime/tests/fixtures/tab-group.txt").trim();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface {
        viewport: Size { width: 440., height: 100. },
        now: 0.,
        ..PageSurface::default()
    };
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let snapshot = page.snapshot().unwrap();
    let frame = Frame { x: 24., y: 14., width: 98., height: 40. };
    let mut scene = Scene::default();
    scene.commands.push(SceneCommand {
        element: 0,
        instance: 0,
        step: Step::Fill {
            shell: Shell { frame, radii: [20.; 4], smooth: true },
            color: [0., 0., 0., 0.08],
        },
    });
    let look = TabLook {
        command: 0,
        frame,
        bar: Frame { x: 20., y: 10., width: 400., height: 48. },
        size: [frame.width, frame.height],
        optics: 0.,
        lift: 0.,
        opacity: 1.,
        dark: false,
        whole: false,
        row: Frame { x: 20., y: 10., width: 400., height: 48. },
        on_glass: true,
        picked: false,
    };
    let mut drawn = |looks: &[TabLook], alpha, reduced| {
        scene.tabs = looks.to_vec();
        scene.set_reduced_transparency(reduced);
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 440., 100.), 1.);
        let mut batch = Batch::new(DisplayList::default(), true);
        let frame = RuntimeFrame { display: snapshot.display, resources: &Fixture::default() };
        scene_batch::page(&mut batch, frame, &scene, Affine::IDENTITY, alpha).unwrap();
        let built = host::end();
        host::swap(&mut local);
        let kinds: Vec<_> = built.items().iter().map(|item| match item.shape {
            Shape::Glass(_) => "glass",
            Shape::Group(..) => "group",
            Shape::Shadow(..) => "shade",
            _ => "flat",
        }).collect();
        kinds.join(" ")
    };
    assert_eq!(drawn(&[look], 1., false), "glass");
    assert_eq!(drawn(&[TabLook { optics: 1., lift: 1., ..look }], 1., false),
        "glass group group flat group flat group group glass group group group flat group glass shade glass group glass");
    assert_eq!(drawn(&[], 1., false), "flat");
    assert_eq!(drawn(&[look], 1., true), "flat");
    assert_eq!(drawn(&[look], 0.5, false), "flat");
}

#[test]
fn a_raised_switch_is_drawn_by_the_lens_program_and_its_knob_fades() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Effect, Scene, Shell, Step, SwitchLook, ThumbGlass};
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageSurface, Size};
    let hex = include_str!("../runtime/tests/fixtures/tab-group.txt").trim();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 100., height: 40. }, now: 0., ..PageSurface::default() };
    let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let snapshot = page.snapshot().unwrap();
    let frame = Frame { x: 40., y: 8., width: 40., height: 24. };
    let shell = Shell { frame, radii: [12.; 4], smooth: false };
    let command = |step| SceneCommand { element: 0, instance: 0, step };
    let mirror = loom_render::drawing::Affine { a: -1., b: 0., c: 0., d: 1., tx: 100., ty: 0. };
    let mut drawn = |raised: Option<f64>, alpha, reduced, mirrored: bool| {
        let mut scene = Scene::default();
        if mirrored {
            scene.commands.push(command(Step::Group { effect: Effect::Transform(mirror), end: 3 }));
        }
        let first = scene.commands.len() as u32;
        scene.commands.push(command(Step::Shadow { shell, offset: [0., 0.5], radius: 0.5, color: [0., 0., 0., 0.12] }));
        scene.commands.push(command(Step::Fill { shell, color: [1.; 4] }));
        scene.raised_switches.extend(raised.map(|opacity| SwitchLook { command: first, glass: ThumbGlass { frame, lift: 1., opacity } }));
        scene.set_reduced_transparency(reduced);
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 100., 40.), 1.);
        let mut batch = Batch::new(DisplayList::default(), true);
        let frame = RuntimeFrame { display: snapshot.display, resources: &Fixture::default() };
        scene_batch::page(&mut batch, frame, &scene, Affine::IDENTITY, alpha).unwrap();
        let built = host::end();
        host::swap(&mut local);
        let is_glass: Vec<_> = built.items().iter().map(|item| matches!(item.shape, Shape::Glass(_))).collect();
        is_glass
    };
    for mirrored in [false, true] {
        assert_eq!(drawn(Some(0.), 1., false, mirrored), [true], "{mirrored}");
        assert_eq!(drawn(Some(0.5), 1., false, mirrored), [true, false, false], "{mirrored}");
        assert_eq!(drawn(Some(0.), 1., true, mirrored), [false, false], "{mirrored}");
        assert_eq!(drawn(Some(0.), 0.5, false, mirrored), [false, false], "{mirrored}");
    }
    assert_eq!(drawn(None, 1., false, false), [false, false]);
}

#[test]
fn flat_glass_respects_the_view_corners_and_force_blur_tint() {
    use loom_render::{glass::Panel, runtime::Theme};
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(120., 90., 1.).unwrap();
    let shape = BoxShape {
        frame: Frame {
            x: 20.,
            y: 20.,
            width: 80.,
            height: 50.,
        },
        ..Default::default()
    };
    let theme = Theme::standard(false);
    let mut counter = 0;
    let mut shot = |own: f32, style: Panel| {
        counter += 1;
        let panel = style.resolve(
            &theme,
            BoxShape {
                radii: [own; 4],
                ..shape
            },
            None,
            TableRange::default(),
        );
        let list = DisplayList {
            commands: &[Command::Quad(0), Command::Glass(0)],
            glass: &[panel.glass],
            quads: &[Quad {
                shape: BoxShape {
                    frame: Frame {
                        x: 0.,
                        y: 0.,
                        width: 120.,
                        height: 90.,
                    },
                    ..Default::default()
                },
                color: 0x3388ffff,
                ..Default::default()
            }],
            ..Default::default()
        };
        capture
            .render(
                Revision {
                    session: counter,
                    display: 0,
                    resources: 0,
                },
                list,
            )
            .unwrap()
            .unwrap()
    };
    let radius = |n| Panel {
        radius: Some(n),
        ..Default::default()
    };
    let normal = shot(0., Panel::default());
    assert_eq!(normal, shot(0., radius(16.)));
    assert_ne!(normal, shot(0., radius(0.)));
    assert_eq!(shot(8., Panel::default()), shot(0., radius(8.)));
    assert_eq!(shot(8., radius(20.)), shot(0., radius(20.)));
    assert_ne!(
        normal,
        shot(
            0.,
            Panel {
                shadow: Some(false),
                ..Default::default()
            }
        )
    );
    let flat = shot(
        0.,
        Panel {
            tint: Some([1., 0., 0., 1.]),
            custom_tint: true,
            force_blur: true,
            shadow: Some(false),
            border: Some(false),
            ..radius(0.)
        },
    );
    for (x, y, pixel) in flat.enumerate_pixels() {
        assert_eq!(
            pixel.0,
            if (20..100).contains(&x) && (20..70).contains(&y) {
                [255, 0, 0, 255]
            } else {
                [51, 136, 255, 255]
            }
        );
    }
}

#[test]
fn effects_can_wrap_runtime_layers_without_copying_operations() {
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(96., 72., 1.5).unwrap();
    let mut direct = Capture::open(96., 72., 1.5).unwrap();
    let fixture = Fixture::read(
        "quad 0 0 96 72 0 112233ff 0 00000000\nquad 4 5 46 50 3 dd7733ff 0 00000000\nquad 22 12 52 53 0 88bb55ff 0 00000000",
    );
    let display = runtime(&fixture);
    let frame = Frame {
        x: 8.,
        y: 7.,
        width: 64.,
        height: 43.,
    };
    let shape = BoxShape {
        frame,
        radii: [12.; 4],
        smooth: false,
    };
    let shadow = Shadow {
        shape,
        offset: [1., 2.],
        blur: 5.,
        spread: 0.,
        inset: false,
        color: 0x00000088,
    };
    let range = |start, count| Command::Layers(TableRange { start, count });
    let group = |children| Command::Group { layer: 0, children };
    let commands = [range(0, 1), Command::Shadow(0), group(1), range(1, 2)];
    let plain = [
        Command::Quad(0),
        Command::Shadow(0),
        group(2),
        Command::Quad(1),
        Command::Quad(2),
    ];
    for (display_id, layer) in [
        Layer::Opacity(0.55),
        Layer::Clip(frame),
        Layer::RoundedClip(shape),
        Layer::Blend {
            mode: 1,
            linear: false,
        },
        Layer::Blur(2.),
        Layer::Transform(Affine {
            tx: 0.5,
            ty: 2.,
            ..Affine::IDENTITY
        }),
        Layer::ContentShadow {
            offset: [1., 1.],
            sigma: 3.,
            color: 0x000000aa,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let list = DisplayList {
            layers: &[layer],
            shadows: &[shadow],
            commands: &commands,
            ..Default::default()
        };
        let frame = RuntimeFrame {
            display: &display,
            resources: &fixture,
        };
        let rev = Revision {
            session: 1 + display_id as u64,
            display: 0,
            resources: 0,
        };
        let got = capture.render(rev, frame.compose(list)).unwrap().unwrap();
        assert!(capture.render(rev, frame.compose(list)).unwrap().is_none());
        let expected = direct
            .render(
                rev,
                DisplayList {
                    commands: &plain,
                    quads: &fixture.quads,
                    ..list
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(got, expected, "{layer:?}");
    }
}

#[test]
fn path_mask_keeps_child_fills_grouped_like_swift() {
    use super::super::super as host;
    use loom_render::drawing::{Cap, Command as SceneCommand, Effect, Join, MaskKind, MaskOperand, Scene, Shell, Step};
    let bounds = Frame { x: 4., y: 4., width: 3., height: 40. };
    let build = |child_element: u32| {
        let mut scene = Scene::default();
        scene.masks.push(MaskOperand::Path {
            trim: None,
            data: "M0 3C0 1.34314575 1.34314575 0 3 0L3 40C1.34314575 40 0 38.65685425 0 37Z".into(),
            outline: Vec::new(),
            stroke: 0.,
            cap: Cap::Butt,
            join: Join::Miter,
            even_odd: false,
        });
        scene.commands.push(SceneCommand {
            element: 0,
            instance: 0,
            step: Step::Group {
                effect: Effect::Mask { kind: MaskKind::Path, bounds, stencil: u32::MAX, operand: 0 },
                end: 2,
            },
        });
        scene.commands.push(SceneCommand {
            element: child_element,
            instance: child_element,
            step: Step::Fill {
                shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
                color: [0.141, 0.506, 0.8, 1.],
            },
        });
        let display = Display::default();
        let fixture = Fixture::default();
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 40., 50.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources: &fixture },
            &scene,
            Affine::IDENTITY,
            1.,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        built.items().iter().any(|item| matches!(item.shape, Shape::Group(..)))
    };
    assert!(!build(0));
    assert!(build(1));
}

#[test]
fn masked_text_handles_are_retained_for_presenters_and_exits() {
    let text = Shape::Text(42, 0, 0., 0., 1., false, 1., None);
    assert_eq!(text_handle(&text), Some(42));
    let masked = Shape::Masked(Box::new(text), std::sync::Arc::from([]));
    assert_eq!(text_handle(&masked), Some(42));
    assert_eq!(text_handle(&Shape::Specks(Vec::new())), None);
}

#[test]
fn fractional_path_keeps_own_offset_after_transform() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Effect, Scene, Step};
    use loom_render::runtime::PageLayout;
    struct FractionalLayout(PageLayout);
    impl loom_render::runtime::Bindings for FractionalLayout {
        fn layout(&self) -> Option<&PageLayout> {
            Some(&self.0)
        }
    }
    let mut layout = PageLayout::default();
    let element = layout.layout.tree.create_default(loom_render::Kind::Rect);
    let mut style = layout.layout.tree.style(element).clone();
    style.set_flag(1 << 2, true);
    layout.layout.tree.set_style(element, style);
    let resources = FractionalLayout(layout);
    let mut scene = Scene::default();
    scene.paths.push("M0 0L4 0L4 4L0 4Z".into());
    scene.commands.push(SceneCommand {
        element,
        instance: 0,
        step: Step::Group {
            effect: Effect::Transform(loom_render::drawing::Affine::moved(23., 23.5)),
            end: 2,
        },
    });
    scene.commands.push(SceneCommand {
        element,
        instance: 0,
        step: Step::Path {
            path: 0,
            frame: Frame { x: 0., y: 0., width: 4., height: 4. },
            fits: true,
            fill: Some([0., 0., 0., 1.]),
            even_odd: false,
            stroke: None,
        },
    });
    let display = Display::default();
    let mut local = Stage::default();
    host::swap(&mut local);
    host::begin(rect(0., 0., 60., 60.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    scene_batch::page(
        &mut batch,
        RuntimeFrame { display: &display, resources: &resources },
        &scene,
        Affine::IDENTITY,
        1.,
    )
    .unwrap();
    let built = host::end();
    host::swap(&mut local);
    let top = built.items().iter().find_map(|item| match &item.shape {
        Shape::Path(outline, _) => Some(f32::from(outline.bounds.origin.y)),
        _ => None,
    });
    assert_eq!(top, Some(23.5));
}

#[test]
fn icons_of_a_moved_or_scaled_page_lie_where_an_unmoved_page_draws_them() {
    use super::super::super as host;
    use loom_render::search_icon::{IconMark, SearchIcon};
    struct Icons([IconMark; 1]);
    impl loom_render::runtime::Bindings for Icons {
        fn text(&self, _: &DisplayLayer, _: Frame, _: Rgba, _: Align) -> Result<&[TextLine], Error> {
            Ok(&[])
        }
        fn text_icons(&self, _: &DisplayLayer) -> Result<&[IconMark], Error> {
            Ok(&self.0)
        }
    }
    let full = Frame { x: 0., y: 0., width: 400., height: 400. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, clip: full, frame: full, opacity: 1., ops: 0 });
    display.ops.push(Op::Text { frame: full, color: [1.; 4], align: Align::Start });
    let outlines = |icon, frame, outer| {
        let resources = Icons([IconMark { icon, frame, color: 0x112233ff }]);
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 400., 400.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        let page = RuntimeFrame { display: &display, resources: &resources };
        runtime_batch::layers(&mut batch, page, TableRange { start: 0, count: 1 }, 1., outer).unwrap();
        let built = host::end();
        host::swap(&mut local);
        let drawn = built.items().iter().filter_map(|item| match &item.shape {
            Shape::Path(outline, _) => Some((outline.contours.style, outline.contours.steps.clone())),
            _ => None,
        });
        drawn.collect::<Vec<_>>()
    };
    for icon in [SearchIcon::Magnifier, SearchIcon::Clear] {
        for (zoom, step) in [1., 0.5].into_iter().flat_map(|zoom| (0..32).map(move |step| (zoom, f64::from(step)))) {
            let (x, y, side) = (step * 3.7, step * 0.9, 13.);
            let outer = Affine { a: zoom, d: zoom, tx: 20.3, ty: 6.7, ..Affine::IDENTITY };
            let shown = Frame { x: x * zoom + 20.3, y: y * zoom + 6.7, width: side * zoom, height: side * zoom };
            let moved = outlines(icon, Frame { x, y, width: side, height: side }, Some(outer));
            assert_eq!(moved.len(), if icon == SearchIcon::Magnifier { 2 } else { 1 });
            assert!(moved == outlines(icon, shown, None), "{icon:?} {zoom} {step}");
        }
    }
}

#[test]
fn fractional_and_radial_blended_fills_mix_in_a_layer() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Effect, GradientShape, Mixing, Scene, SceneGradient, Shell, Step};
    use loom_render::runtime::PageLayout;
    struct LayoutRef(PageLayout);
    impl loom_render::runtime::Bindings for LayoutRef {
        fn layout(&self) -> Option<&PageLayout> {
            Some(&self.0)
        }
    }
    let uses_layer = |fractional: bool, radial: bool| {
        let mut layout = PageLayout::default();
        let element = layout.layout.tree.create_default(loom_render::Kind::Rect);
        if fractional {
            let mut style = layout.layout.tree.style(element).clone();
            style.set_flag(1 << 2, true);
            layout.layout.tree.set_style(element, style);
        }
        let resources = LayoutRef(layout);
        let mut scene = Scene::default();
        scene.stops.extend_from_slice(&[(0., [1., 1., 1., 0.5]), (1., [1., 1., 1., 0.])]);
        scene.gradients.push(SceneGradient {
            shape: if radial {
                GradientShape::Radial { center: [10., 10.], radius: [10., 10.] }
            } else {
                GradientShape::Linear { angle: 0. }
            },
            stops: TableRange { start: 0, count: 2 },
        });
        scene.commands.push(SceneCommand {
            element,
            instance: 0,
            step: Step::Group {
                effect: Effect::Mix(Mixing::Mode { index: 2, linear: false }),
                end: 2,
            },
        });
        scene.commands.push(SceneCommand {
            element,
            instance: 0,
            step: Step::Shade {
                shell: Shell { frame: Frame { x: 0., y: 0., width: 20., height: 20. }, radii: [0.; 4], smooth: false },
                gradient: 0,
            },
        });
        let display = Display::default();
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 40., 40.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources: &resources },
            &scene,
            Affine::IDENTITY,
            1.,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        built.items().iter().any(|item| matches!(item.shape, Shape::Group(..)))
    };
    assert!(!uses_layer(false, false));
    assert!(uses_layer(true, false));
    assert!(uses_layer(false, true));
}

#[test]
fn moving_masked_fill_uses_a_mask_group() {
    use super::super::super as host;
    use loom_render::drawing::{Cap, Command as SceneCommand, Effect, Join, MaskKind, MaskOperand, Scene, Shell, Step};
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageEvent, PageLayout, PageSurface, Size, SlotId, StateInput};
    struct LayoutRef<'a>(&'a PageLayout);
    impl loom_render::runtime::Bindings for LayoutRef<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            Some(self.0)
        }
    }
    let hex = "4c4f4f4d060009000668656967687404726f7773056375727665086475726174696f6e066c696e656172056368696c640a746f704c656164696e6706726573697a650102030400010103a80a0002010100010003fc070101000001021700051d0005020a0003bc050b01002b0008000505049a9999999999d93f3000050600020003020005070a0003bc050b0003a80a0100010108000000070000";
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface {
        viewport: Size { width: 350., height: 660. },
        now: 0.,
        ..PageSurface::default()
    };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let bounds = Frame { x: 0., y: 0., width: 16., height: 16. };
    let grouped = |layout: &PageLayout, element: u32| {
        let mut scene = Scene::default();
        scene.masks.push(MaskOperand::Path {
            trim: None,
            data: "M0 0L16 0L16 16L0 16Z".into(),
            outline: Vec::new(),
            stroke: 0.,
            cap: Cap::Butt,
            join: Join::Miter,
            even_odd: true,
        });
        scene.commands.push(SceneCommand {
            element,
            instance: 0,
            step: Step::Group {
                effect: Effect::Mask { kind: MaskKind::Path, bounds, stencil: u32::MAX, operand: 0 },
                end: 2,
            },
        });
        scene.commands.push(SceneCommand {
            element,
            instance: 0,
            step: Step::Fill {
                shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
                color: [1., 1., 1., 1.],
            },
        });
        let display = Display::default();
        let resources = LayoutRef(layout);
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 40., 40.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources: &resources },
            &scene,
            Affine::IDENTITY,
            1.,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        built.items().iter().any(|item| matches!(item.shape, Shape::Group(..)))
    };
    let element = {
        let snapshot = page.snapshot().unwrap();
        let element = (0..snapshot.layout.layout.tree.nodes.len() as u32)
            .find(|&e| snapshot.layout.layout.tree.nodes[e as usize].kids.count == 0)
            .unwrap();
        assert!(!snapshot.layout.moves(element));
        assert!(!grouped(snapshot.layout, element));
        element
    };
    let snapshot = page
        .step(
            &[PageEvent::Set(SlotId(0), StateInput::Int(510))],
            &[],
            PageSurface { now: 0.2, ..surface },
            &mut measure,
        )
        .unwrap();
    assert!(snapshot.layout.moves(element));
    assert!(grouped(snapshot.layout, element));
}

fn picture_has_shape(
    effect: loom_render::drawing::Effect,
    fractional: bool,
    alpha: f64,
    matches: impl Fn(&Shape) -> bool,
) -> bool {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Op, Scene, Step};
    use loom_render::list::{BoxShape, Command as DrawCommand, Picture};
    use loom_render::runtime::PageLayout;
    struct PictureRef {
        layout: PageLayout,
        pictures: [Picture; 1],
    }
    impl loom_render::runtime::Bindings for PictureRef {
        fn layout(&self) -> Option<&PageLayout> {
            Some(&self.layout)
        }
        fn placed_picture(&self, _layer: &DisplayLayer) -> Result<Option<DisplayList<'_>>, Error> {
            Ok(Some(DisplayList {
                commands: &[DrawCommand::Picture(0)],
                pictures: &self.pictures,
                ..Default::default()
            }))
        }
    }
    let _guard = media::tests::exclusive();
    let pixels = [255u8; 16];
    let decoded = resources::DecodedPicture::rgba(2, 2, &pixels).unwrap();
    let handle = decoded.handle().unwrap();
    let mut layout = PageLayout::default();
    let element = layout.layout.tree.create_default(loom_render::Kind::Image);
    let frame = Frame { x: 4., y: 4., width: 20., height: 20. };
    layout.layout.tree.nodes[element as usize].frame = frame;
    if fractional {
        let mut style = layout.layout.tree.style(element).clone();
        style.set_flag(1 << 2, true);
        layout.layout.tree.set_style(element, style);
    }
    let resources = PictureRef {
        layout,
        pictures: [Picture {
            handle,
            time: 0.,
            shape: BoxShape { frame, ..Default::default() },
            image: frame,
            tint: None,
            opacity: 1.,
            grows: 1.,
        }],
    };
    let mut scene = Scene::default();
    scene.commands.push(SceneCommand {
        element,
        instance: 0,
        step: Step::Group {
            effect,
            end: 2,
        },
    });
    scene.commands.push(SceneCommand {
        element,
        instance: 0,
        step: Step::Content(Op::Picture { frame, radius: 0. }),
    });
    let display = Display::default();
    let mut local = Stage::default();
    host::swap(&mut local);
    host::begin(rect(0., 0., 40., 40.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    scene_batch::page(
        &mut batch,
        RuntimeFrame { display: &display, resources: &resources },
        &scene,
        Affine::IDENTITY,
        alpha,
    )
    .unwrap();
    let built = host::end();
    host::swap(&mut local);
    built.items().iter().any(|item| matches(&item.shape))
}

#[test]
fn fractional_picture_content_draws_through_a_turned_layer() {
    use loom_render::drawing::{Affine, Effect};
    let uses_turn = |fractional| {
        picture_has_shape(Effect::Transform(Affine::moved(0.41, 1.12)), fractional, 1., |shape| {
            matches!(shape, Shape::Turned(..))
        })
    };
    assert!(!uses_turn(false));
    assert!(uses_turn(true));
}

#[test]
fn a_picture_beside_a_blend_turns_with_its_group() {
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageLayout, PageSurface, Size};
    struct RedBlue<'a>(&'a PageLayout, u32);
    impl loom_render::runtime::Bindings for RedBlue<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            Some(self.0)
        }
        fn picture(&self, _: &DisplayLayer, frame: Frame) -> Result<Picture, Error> {
            let shape = BoxShape { frame, ..Default::default() };
            Ok(Picture { handle: self.1, time: 0., shape, image: frame, tint: None, opacity: 1., grows: 1. })
        }
    }
    let mirrored = concat!(
        "4c4f4f4d040003000170086d756c7469706c790000000000030400031d0005010a0003500b000350000400041d0005010a000328",
        "0b000328560005020002000292000301930003020200010200000700",
    );
    let tilted = concat!(
        "4c4f4f4d060006000170086d756c7469706c7904617869730576616c75650179010203040000000000030400031d0005010a0003",
        "500b000350000400041d0005010a0003280b00032856000502000200014e00080005050378020001020000070000",
    );
    let _guard = media::tests::exclusive();
    let (none, red, blue) = ([0, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255]);
    let decoded = resources::DecodedPicture::rgba(2, 1, &[red, blue].concat()).unwrap();
    let mut capture = Capture::open(40., 40., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
    let pages = [
        (1, mirrored, vec![(5, blue), (34, red)]),
        (2, tilted, vec![(5, none), (13, red), (26, blue), (34, none)]),
    ];
    for (display, hex, colors) in pages {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.step(&[], &[], surface, &mut measure).unwrap();
        let resources = RedBlue(snapshot.layout, decoded.handle().unwrap());
        let frame = RuntimeFrame { display: snapshot.display, resources: &resources };
        let shown = capture.render(Revision { session: 1, display, resources: 1 }, Input::Runtime(frame)).unwrap().unwrap();
        for (x, color) in colors {
            assert_eq!(shown.get_pixel(x, 20).0, color, "page {display}, x {x}");
        }
    }
}

#[test]
fn a_turned_view_in_one_that_stands_between_pixels_lies_where_swift_draws_it() {
    use loom_render::list::Trust;
    use loom_render::runtime::{Grid, Page, PageLayout, PageSurface, Size, SlotId, StateInput};
    struct Layout<'a>(&'a PageLayout);
    impl loom_render::runtime::Bindings for Layout<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            Some(self.0)
        }
    }
    let hex = concat!(
        "4c4f4f4d0600060005616e676c6503746f7007236666666666660a746f704c656164696e6709706978656c536e61700101050002",
        "010400000000008066400204000000000000244000020101000101010003110007110005030a0003100b000310fc00012f01002c",
        "0003082d00030800020006020005040a0003200b000320fc00012c0003082d01010100020003020005040a0003300b0003440101",
        "02000008000200",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut display = 0;
    let mut ends = |scale: f64, angle: f64, top: f64| {
        display += 1;
        let state = [(0, angle), (1, top)].map(|(slot, value)| (SlotId(slot), StateInput::Double(value)));
        let surface = PageSurface {
            viewport: Size { width: 24., height: 34. },
            grid: Grid { factor: 1., backing: scale },
            ..Default::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &state, &[], surface, &mut DesktopMeasurer::new(scale)).unwrap();
        let snapshot = page.snapshot().unwrap();
        let resources = Layout(snapshot.layout);
        let frame = RuntimeFrame { display: snapshot.display, resources: &resources };
        let mut capture = Capture::open(24., 34., scale as f32).unwrap();
        let shown = capture.render(Revision { session: 1, display, resources: 1 }, Input::Runtime(frame)).unwrap().unwrap();
        let column = (0..shown.height()).map(|y| (y, shown.get_pixel((12. * scale) as u32, y).0[2]));
        let inked: Vec<_> = column.filter(|&(_, ink)| ink > 0).collect();
        [inked[0], inked[inked.len() - 1]]
    };
    for (scale, angle, top, swift) in [
        (1.25, 180., 9., [(16, 191), (26, 64)]),
        (1.25, 20., 10., [(17, 178), (28, 1)]),
        (1.25, 20., 9., [(16, 227), (26, 192)]),
        (1.25, 180., 8., [(15, 255), (24, 255)]),
        (1.25, 20., 8., [(14, 35), (25, 129)]),
        (1.5, 180., 10., [(21, 255), (32, 255)]),
        (1.5, 20., 10., [(20, 52), (33, 157)]),
    ] {
        assert_eq!(ends(scale, angle, top), swift, "{scale}x, turned by {angle}, at {top}");
    }
    let straight = ends(1.25, 0., 10.);
    assert_eq!(ends(1.25, 180., 10.), straight, "1.25x, turned by 180, at 10");
    assert_eq!([straight[0].0, straight[1].0], [17, 27]);
    assert!(straight.iter().all(|&(_, ink)| ink.abs_diff(128) <= 1), "{straight:?}");
}

#[test]
fn bitmap_blur_expands_the_image_before_compositing() {
    use loom_render::drawing::Effect;
    assert!(picture_has_shape(Effect::Blur(1.), false, 0.7, |shape| {
        matches!(shape, Shape::Image(draw) if draw.image == rect(1., 1., 26., 26.) && draw.opacity == 0.7)
    }));
}

#[test]
fn bare_path_mask_fill_applies_canvas_alpha() {
    use super::super::super as host;
    use loom_render::drawing::{
        Cap, Command as SceneCommand, Effect, Join, MaskKind, MaskOperand, Scene, Shell, Step,
    };
    struct Empty;
    impl loom_render::runtime::Bindings for Empty {}
    let bounds = Frame { x: 0., y: 0., width: 20., height: 20. };
    let mut scene = Scene::default();
    scene.masks.push(MaskOperand::Path {
        trim: None,
        data: "M 2 2 L 18 2 L 18 18 L 2 18 Z".into(),
        outline: Vec::new(),
        stroke: 0.,
        cap: Cap::Butt,
        join: Join::Miter,
        even_odd: true,
    });
    scene.commands.push(SceneCommand {
        element: 0,
        instance: 0,
        step: Step::Group { effect: Effect::Opacity(0.42), end: 3 },
    });
    scene.commands.push(SceneCommand {
        element: 1,
        instance: 0,
        step: Step::Group {
            effect: Effect::Mask { kind: MaskKind::Path, bounds, stencil: u32::MAX, operand: 0 },
            end: 3,
        },
    });
    scene.commands.push(SceneCommand {
        element: 1,
        instance: 0,
        step: Step::Fill {
            shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
            color: [1., 1., 1., 1.],
        },
    });
    let display = Display::default();
    let resources = Empty;
    let mut local = Stage::default();
    host::swap(&mut local);
    host::begin(rect(0., 0., 20., 20.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    scene_batch::page(
        &mut batch,
        RuntimeFrame { display: &display, resources: &resources },
        &scene,
        Affine::IDENTITY,
        1.,
    )
    .unwrap();
    let built = host::end();
    host::swap(&mut local);
    let alpha = built
        .items()
        .iter()
        .find_map(|item| match item.shape {
            Shape::Path(_, Fill::Solid(color)) => Some((color.a * 255.0).round() as u32),
            _ => None,
        })
        .expect("path mask item");
    assert_eq!(alpha, (0.42_f64 * 255.0).round() as u32);
}

#[test]
fn a_quote_of_a_faded_text_rounds_its_colors_only_once() {
    use super::super::super as host;
    use loom_render::{page_text::QuoteBox, quote_bar::QuoteBar};
    struct Quoted([QuoteBox; 1]);
    impl loom_render::runtime::Bindings for Quoted {
        fn text(&self, _: &DisplayLayer, _: Frame, _: Rgba, _: Align) -> Result<&[TextLine], Error> {
            Ok(&[])
        }
        fn text_quotes(&self, _: &DisplayLayer) -> Result<&[QuoteBox], Error> {
            Ok(&self.0)
        }
    }
    let frame = Frame { x: 0., y: 0., width: 60., height: 40. };
    let blue = |alpha| [0., 0., 1., alpha];
    let resources = Quoted([QuoteBox {
        frame,
        fill: blue(0.1),
        header: Some(blue(0.18)),
        bar: QuoteBar::new(blue(0.9), Some(blue(0.2)), None),
    }]);
    let mut display = Display::default();
    display.layers.push(DisplayLayer { element: 0, instance: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Text { frame, color: [1.; 4], align: Align::Start });
    let _capture = Capture::open(60., 40., 1.).unwrap();
    let mut local = Stage::default();
    host::swap(&mut local);
    host::begin(rect(0., 0., 60., 40.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    let input = RuntimeFrame { display: &display, resources: &resources };
    runtime_batch::draw(&mut batch, input, &display.layers[0], &display.ops, 0.25, None).unwrap();
    let built = host::end();
    host::swap(&mut local);
    let alphas: Vec<_> = built
        .items()
        .iter()
        .filter_map(|item| match &item.shape {
            Shape::Quad(_, _, Fill::Solid(color), _, _) | Shape::Path(_, Fill::Solid(color)) => Some((color.a * 255.).round() as u32),
            _ => None,
        })
        .collect();
    assert_eq!(alphas, [6, 11, 11, 57, 57, 57]);
}

#[test]
fn faded_segment_labels_pass_canvas_alpha_as_text_opacity() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Scene, Step};
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageLayout, PageSurface, Size};
    struct LayoutOnly<'a>(&'a PageLayout);
    impl loom_render::runtime::Bindings for LayoutOnly<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            Some(self.0)
        }
    }
    let hex = "4c4f4f4d060008000663686f696365026964057469746c650161034f6e6501620354776f010202030001010300000101010000011a00041e0100410006020800050405050800050605070a0003c0020b00034800000000070000";
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let surface = PageSurface {
        viewport: Size { width: 160., height: 36. },
        ..PageSurface::default()
    };
    let _guard = media::tests::exclusive();
    let _capture = Capture::open(160., 36., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let snapshot = page.snapshot().unwrap();
    let element = (0..snapshot.layout.layout.tree.nodes.len() as u32)
        .find(|&e| snapshot.layout.layout.tree.nodes[e as usize].kind == loom_render::Kind::Segments)
        .expect("segments element");
    let frame = snapshot.layout.layout.tree.nodes[element as usize].frame;
    let mut scene = Scene::default();
    scene.commands.push(SceneCommand {
        element,
        instance: 0,
        step: Step::Control { kind: loom_render::Kind::Segments, frame },
    });
    let display = Display::default();
    let resources = LayoutOnly(snapshot.layout);
    let mut local = Stage::default();
    host::swap(&mut local);
    host::begin(rect(0., 0., 160., 36.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    scene_batch::page(
        &mut batch,
        RuntimeFrame { display: &display, resources: &resources },
        &scene,
        Affine::IDENTITY,
        0.45,
    )
    .unwrap();
    let built = host::end();
    host::swap(&mut local);
    let drawn: Vec<_> = built
        .items()
        .iter()
        .filter_map(|item| match item.shape {
            Shape::Text(_, _, _, _, _, _, opacity, tint) => Some((opacity, tint)),
            _ => None,
        })
        .collect();
    assert_eq!(drawn.len(), 2);
    for (opacity, tint) in drawn {
        assert!((opacity - 0.45).abs() < 1e-6, "opacity={opacity}");
        assert_eq!(tint.map(|c| (c.a * 255.0).round() as u32), Some(255));
    }
}

#[test]
fn fractional_scene3d_control_draws_through_a_turned_layer() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Effect, Scene, Step};
    use loom_render::list::BoxShape;
    use loom_render::runtime::PageLayout;
    struct SceneRef {
        layout: PageLayout,
        handle: u32,
    }
    impl loom_render::runtime::Bindings for SceneRef {
        fn layout(&self) -> Option<&PageLayout> {
            Some(&self.layout)
        }
        fn scene_picture(&self, _instance: u32) -> Option<u32> {
            Some(self.handle)
        }
        fn scene_shape(&self, _instance: u32, _element: u32, frame: Frame) -> Result<BoxShape, Error> {
            Ok(BoxShape { frame, ..Default::default() })
        }
    }
    let _guard = media::tests::exclusive();
    let pixels = [255u8; 16];
    let decoded = resources::DecodedPicture::rgba(2, 2, &pixels).unwrap();
    let handle = decoded.handle().unwrap();
    let uses_turn = |fractional: bool| {
        let mut layout = PageLayout::default();
        let element = layout.layout.tree.create_default(loom_render::Kind::Scene3D);
        let frame = Frame { x: 4., y: 4., width: 20., height: 20. };
        layout.layout.tree.nodes[element as usize].frame = frame;
        if fractional {
            let mut style = layout.layout.tree.style(element).clone();
            style.set_flag(1 << 2, true);
            layout.layout.tree.set_style(element, style);
        }
        let resources = SceneRef { layout, handle };
        let mut scene = Scene::default();
        scene.commands.push(SceneCommand {
            element,
            instance: 0,
            step: Step::Group {
                effect: Effect::Transform(loom_render::drawing::Affine::moved(0., 0.39)),
                end: 2,
            },
        });
        scene.commands.push(SceneCommand {
            element,
            instance: 0,
            step: Step::Control { kind: loom_render::Kind::Scene3D, frame },
        });
        let display = Display::default();
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 40., 40.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources: &resources },
            &scene,
            Affine::IDENTITY,
            1.,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        built.items().iter().any(|item| matches!(item.shape, Shape::Turned(..)))
    };
    assert!(!uses_turn(false));
    assert!(uses_turn(true));
}

#[test]
fn opaque_fill_masked_by_one_stroke_draws_the_clipped_path_directly() {
    use super::super::super as host;
    use loom_render::drawing::{Cap, Command as SceneCommand, Effect, Join, MaskKind, MaskOperand, Scene, Shell, Step};
    use loom_render::runtime::PageLayout;
    struct Layout(Option<PageLayout>);
    impl loom_render::runtime::Bindings for Layout {
        fn layout(&self) -> Option<&PageLayout> {
            self.0.as_ref()
        }
    }
    let bounds = Frame { x: 4., y: 3., width: 14., height: 14. };
    let draw = |alpha, outline: Vec<f64>, element, layout| {
        let mut scene = Scene::default();
        scene.masks.push(MaskOperand::Path {
            trim: None,
            data: "M7 2.5L7 11.5M-2 7L16 7".into(),
            stroke: 1.25,
            outline,
            cap: Cap::Round,
            join: Join::Miter,
            even_odd: false,
        });
        scene.commands.push(SceneCommand {
            element: 0,
            instance: 0,
            step: Step::Group {
                effect: Effect::Mask { kind: MaskKind::Path, bounds, stencil: u32::MAX, operand: 0 },
                end: 2,
            },
        });
        scene.commands.push(SceneCommand {
            element,
            instance: element,
            step: Step::Fill {
                shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
                color: [1., 1., 1., alpha],
            },
        });
        let display = Display::default();
        let resources = Layout(layout);
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 30., 30.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources: &resources },
            &scene,
            Affine::IDENTITY,
            1.,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        built
    };
    let direct = draw(1., vec![], 0, None);
    assert_eq!(direct.items().len(), 1);
    assert_eq!(direct.items()[0].clip, rect(4., 3., 14., 14.));
    assert!(matches!(direct.items()[0].shape, Shape::Path(_, Fill::Solid(_))));
    assert!(matches!(draw(1., vec![1.25], 0, None).items()[0].shape, Shape::Path(..)));
    let mut layout = PageLayout::default();
    assert_eq!(layout.layout.tree.create_default(loom_render::Kind::Rect), 0);
    assert!(!layout.is_bare_fill(0));
    for grouped in [
        draw(0.5, vec![], 0, None),
        draw(1., vec![1., 2.], 0, None),
        draw(1., vec![], 1, None),
        draw(1., vec![], 0, Some(layout)),
    ] {
        assert!(grouped.items().iter().any(|item| matches!(item.shape, Shape::Group(..))));
    }
}

#[test]
fn picture_mask_tints_a_bare_fill_without_a_group_like_swift() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Effect, MaskKind, MaskOperand, Scene, Shell, Step};
    use loom_render::page_images::ImageAsset;
    use loom_render::runtime::{PageLayout, Size};
    struct Cutout(ImageAsset, Option<PageLayout>);
    impl loom_render::runtime::Bindings for Cutout {
        fn layout(&self) -> Option<&PageLayout> {
            self.1.as_ref()
        }
        fn mask_image(&self, operand: u32) -> Option<&ImageAsset> {
            (operand == 0).then_some(&self.0)
        }
    }
    let _guard = media::tests::exclusive();
    let decoded = resources::DecodedPicture::rgba(2, 2, &[128u8; 16]).unwrap();
    let mut resources = Cutout(ImageAsset {
        handle: decoded.handle().unwrap(),
        size: Size { width: 2., height: 2. },
        tint: None,
        time: 0.,
        grows: 1.,
        viewport: None,
    }, None);
    let bounds = Frame { x: 4., y: 4., width: 20., height: 20. };
    let color = [0.302, 0.576, 0.788, 1.];
    let drawn = |resources: &Cutout, child: u32, frame: Frame, radius: f64, color: [f64; 4], clips: bool| {
        let mut scene = Scene::default();
        scene.masks.push(MaskOperand::Image {
            name: "bubble.out".into(),
            slice: None,
            asset_scale: None,
            fallback: None,
        });
        let start = u32::from(clips);
        if clips {
            scene.commands.push(SceneCommand {
                element: 9,
                instance: 9,
                step: Step::Group {
                    effect: Effect::Clip(Shell { frame: bounds, radii: [6.; 4], smooth: false }),
                    end: 3,
                },
            });
        }
        scene.commands.push(SceneCommand {
            element: 0,
            instance: 0,
            step: Step::Group {
                effect: Effect::Mask { kind: MaskKind::Image, bounds, stencil: u32::MAX, operand: 0 },
                end: start + 2,
            },
        });
        scene.commands.push(SceneCommand {
            element: child,
            instance: child,
            step: Step::Fill { shell: Shell { frame, radii: [radius; 4], smooth: false }, color },
        });
        let display = Display::default();
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 40., 40.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources },
            &scene,
            Affine::IDENTITY,
            1.,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        let has = |wanted: fn(&Shape) -> bool| built.items().iter().filter(|item| wanted(&item.shape)).count();
        (has(|s| matches!(s, Shape::Image(..))), has(|s| matches!(s, Shape::Group(..))))
    };
    let clear = [0.302, 0.576, 0.788, 0.];
    let small = Frame { width: 10., ..bounds };
    assert_eq!(drawn(&resources, 0, bounds, 0., color, false), (1, 0));
    assert_eq!(drawn(&resources, 0, bounds, 0., clear, false), (0, 0));
    assert!(drawn(&resources, 1, bounds, 0., color, false).1 > 0);
    assert!(drawn(&resources, 0, small, 0., color, false).1 > 0);
    assert!(drawn(&resources, 0, bounds, 6., color, false).1 > 0);
    assert!(drawn(&resources, 0, bounds, 0., color, true).1 > 0);
    let mut layout = PageLayout::default();
    assert_eq!(layout.layout.tree.create_default(loom_render::Kind::Rect), 0);
    assert!(!layout.is_bare_fill(0));
    resources.1 = Some(layout);
    assert!(drawn(&resources, 0, bounds, 0., color, false).1 > 0);
}

#[test]
fn built_in_shader_fills_draw_without_a_document_picture() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Scene, SceneShader, Shell, Step};
    let frame = Frame { x: 2., y: 3., width: 20., height: 18. };
    let mut scene = Scene::default();
    let mut shader = SceneShader {
        name: "meshGradient".into(),
        arguments: [[0.; 4]; 8],
        seconds: 0.,
        moving: false,
        passes: Vec::new(),
        blurs: Vec::new(),
        starts: Vec::new(),
        columns: 0,
        textures: [None, None],
        instances: None,
        glyph_atlas: None,
    };
    shader.arguments[0] = [1., 0., 0., 1.];
    shader.arguments[1] = [0., 0., 1., 1.];
    scene.shaders.push(shader);
    scene.commands.push(SceneCommand {
        element: 0,
        instance: 0,
        step: Step::Shader { shell: Shell { frame, radii: [3.; 4], smooth: false }, shader: 0 },
    });
    let display = Display::default();
    let paint = |scene: &Scene| {
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(
            &mut batch,
            RuntimeFrame { display: &display, resources: &() },
            scene,
            Affine { tx: 4., ty: 5., ..Affine::IDENTITY },
            0.5,
        )
        .unwrap();
        let built = host::end();
        host::swap(&mut local);
        built
    };
    for name in ["gradient", "aurora", "meshGradient"] {
        scene.shaders[0].name = name.into();
        let built = paint(&scene);
        assert_eq!(built.items().len(), 1, "{name}");
        let Shape::Image(draw) = &built.items()[0].shape else { panic!("{name}") };
        assert_eq!(draw.bounds, rect(6., 8., 20., 18.));
        assert_eq!(draw.image, draw.bounds);
        assert_eq!(f32::from(draw.radii.top_left), 3.);
    }
    scene.shaders[0].name = "blob".into();
    assert!(paint(&scene).items().iter().any(|i| matches!(i.shape, Shape::Path(..))));
    scene.shaders[0].name = "custom".into();
    assert!(paint(&scene).items().is_empty());
    scene.shaders[0].name = "meshGradient".into();
    scene.shaders[0].instances = Some([].into());
    assert!(paint(&scene).items().is_empty());
}

#[test]
fn a_wallpaper_pattern_is_drawn_over_its_tiles_like_swift() {
    use super::super::super as host;
    use crate::desktop::{blend::Blend, glass::{loom_glass_supported, set_window_effects}};
    use loom_render::drawing::{Command as SceneCommand, Pattern, Scene, Shell, Step};
    use loom_render::page_images::ImageAsset;
    use loom_render::runtime::Size;
    struct Wall(Option<ImageAsset>);
    impl loom_render::runtime::Bindings for Wall {
        fn pattern_image(&self, pattern: u32) -> Option<&ImageAsset> {
            self.0.as_ref().filter(|_| pattern == 0)
        }
    }
    let _guard = media::tests::exclusive();
    let effects = loom_glass_supported();
    set_window_effects(true);
    let decoded = resources::DecodedPicture::rgba(3, 5, &[128u8; 60]).unwrap();
    let handle = decoded.handle().unwrap();
    let mut resources = Wall(Some(ImageAsset {
        handle,
        size: Size { width: 300., height: 500. },
        tint: None,
        time: 0.,
        grows: 1.,
        viewport: None,
    }));
    let frame = Frame { x: 10., y: 20., width: 700., height: 500. };
    let shell = Shell { frame: Frame { width: 640., ..frame }, radii: [8.; 4], smooth: false };
    let mut scene = Scene::default();
    scene.commands.push(SceneCommand { element: 0, instance: 0, step: Step::Pattern { shell, pattern: 0, frame } });
    scene.patterns.push(Pattern { name: None, size: None, tiled: true, blends: true, opacity: 0.5, from_bottom: true });
    let display = Display::default();
    let paint = |scene: &Scene, resources: &Wall, t: Affine| {
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 2000., 2000.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        scene_batch::page(&mut batch, RuntimeFrame { display: &display, resources }, scene, t, 0.5).unwrap();
        let built = host::end();
        host::swap(&mut local);
        built
    };
    let place = Affine { a: 2., d: 2., tx: 4., ty: 5., ..Affine::IDENTITY };
    let blended = paint(&scene, &resources, place);
    let [item] = blended.items() else { panic!("one blended pattern") };
    let Shape::Pattern(pattern) = &item.shape else { panic!("one blended pattern") };
    assert!(pattern.blend == Blend::new(8, false).unwrap());
    assert_eq!(pattern.bounds, rect(24., 45., 1280., 1000.));
    assert_eq!(pattern.tile, rect(24., 45., 600., 1000.));
    assert_eq!((pattern.columns, pattern.opacity, f32::from(pattern.radii.top_left)), (3, 0.25, 16.));
    assert!(paint(&scene, &resources, Affine { a: 0., b: 1., c: -1., d: 0., tx: 900., ty: 0. }).items().is_empty());

    scene.patterns[0].blends = false;
    let plain = paint(&scene, &resources, place);
    let tiles: Vec<_> = plain
        .items()
        .iter()
        .filter_map(|item| match &item.shape {
            Shape::Image(draw) => Some((draw.image, draw.opacity)),
            _ => None,
        })
        .collect();
    assert_eq!(tiles, [24., 624., 1224.].map(|x| (rect(x, 45., 600., 1000.), 0.5)));

    scene.patterns[0].tiled = false;
    scene.patterns[0].size = Some([50., 50.]);
    let whole = paint(&scene, &resources, Affine::IDENTITY);
    let [Item { shape: Shape::Image(draw), .. }] = whole.items() else { panic!("one picture over the whole frame") };
    assert_eq!(draw.image, rect(10., -80., 700., 700.));
    resources.0 = None;
    assert!(paint(&scene, &resources, place).items().is_empty());

    let path = std::env::temp_dir().join("loom-awaited-pattern.png");
    image::RgbaImage::new(3, 5).save(&path).unwrap();
    let handle = media::loom_image_open(char_p::new(path.to_string_lossy().into_owned()).as_ref());
    resources.0 = Some(ImageAsset { handle, size: Size { width: 300., height: 500. }, tint: None, time: 0., grows: 1., viewport: None });
    scene.patterns[0].blends = true;
    AWAITS_PICTURE.set(false);
    assert!(paint(&scene, &resources, place).items().is_empty());
    assert!(AWAITS_PICTURE.replace(false));
    std::fs::remove_file(path).unwrap();
    set_window_effects(effects);
}

#[test]
fn a_hosted_picture_stays_with_the_group_that_leaves() {
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageEvent, PageLayout, PageSurface, Size, SlotId, StateInput};
    struct Hosted<'a>(&'a PageLayout, &'a [(u32, Picture)]);
    impl loom_render::runtime::Bindings for Hosted<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            Some(self.0)
        }
        fn hosted_pictures(&self) -> &[(u32, Picture)] {
            self.1
        }
    }
    let _guard = media::tests::exclusive();
    let pixels = [255u8, 0, 0, 255].repeat(4);
    let decoded = resources::DecodedPicture::rgba(2, 2, &pixels).unwrap();
    let handle = decoded.handle().unwrap();
    let hex = "4c4f4f4d040004000473686f7704616e696d127c666164652f302e32352f656173654f757400010102000101010000051700031d0005020a0003600b0003600002000133000503010013000001010f000126010001020200020a000380010b0003800101030400000700";
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface {
        viewport: Size { width: 64., height: 64. },
        now: 0.,
        ..PageSurface::default()
    };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut capture = Capture::open(64., 64., 1.).unwrap();
    let revision = |display| Revision { session: 1, display, resources: 1 };
    let media_frame = Frame { x: 8., y: 8., width: 48., height: 48. };
    let picture = Picture {
        handle,
        time: 0.,
        shape: BoxShape { frame: media_frame, ..Default::default() },
        image: media_frame,
        tint: None,
        opacity: 1.,
        grows: 0.,
    };
    let shown = {
        let snapshot = page.snapshot().unwrap();
        let instance = (0..snapshot.session.instances().len())
            .find(|&at| {
                snapshot.layout.element(at).is_some_and(|e| snapshot.layout.layout.tree.n(e).kind == loom_render::Kind::Media)
            })
            .unwrap() as u32;
        let pictures = [(instance, picture)];
        let resources = Hosted(snapshot.layout, &pictures);
        let frame = RuntimeFrame { display: snapshot.display, resources: &resources };
        capture.render(revision(1), Input::Runtime(frame)).unwrap().unwrap()
    };
    surface.now = 0.01;
    page.step(&[PageEvent::Set(SlotId(0), StateInput::Bool(false))], &[], surface, &mut measure)
        .unwrap();
    surface.now = 0.11;
    let next = page.step(&[], &[], surface, &mut measure).unwrap();
    let resources = Hosted(next.layout, &[]);
    let frame = RuntimeFrame { display: next.display, resources: &resources };
    let leaving = capture.render(revision(2), Input::Runtime(frame)).unwrap().unwrap();
    assert_eq!(shown.get_pixel(32, 32).0, [255, 0, 0, 255]);
    let [red, green, blue, _] = leaving.get_pixel(32, 32).0;
    assert!(red > 0 && red < 255 && green == 0 && blue == 0, "{:?}", leaving.get_pixel(32, 32));
}

fn leaving_pixels(page: &str, steps: &[(f64, &[u32])], at: [u32; 2]) -> Vec<[u8; 4]> {
    use loom_render::list::Trust;
    use loom_render::runtime::{Page, PageEvent, PageLayout, PageSurface, Size, SlotId, StateInput};
    struct LayoutOnly<'a>(&'a PageLayout);
    impl loom_render::runtime::Bindings for LayoutOnly<'_> {
        fn layout(&self) -> Option<&PageLayout> {
            Some(self.0)
        }
    }
    let bytes: Vec<u8> = (0..page.len()).step_by(2).map(|i| u8::from_str_radix(&page[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(40., 40., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, now: 1., ..PageSurface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let (mut pixels, mut pixel) = (Vec::new(), [0; 4]);
    for (index, (now, leaving)) in std::iter::once(&(1., &[][..])).chain(steps).enumerate() {
        surface.now = *now;
        let events: Vec<_> = leaving.iter().map(|&slot| PageEvent::Set(SlotId(slot), StateInput::Bool(false))).collect();
        let shown = page.step(&events, &[], surface, &mut measure).unwrap();
        let revision = Revision { session: 1, display: index as u64 + 1, resources: 1 };
        let frame = RuntimeFrame { display: shown.display, resources: &LayoutOnly(shown.layout) };
        if let Some(image) = capture.render(revision, Input::Runtime(frame)).unwrap() {
            pixel = image.get_pixel(at[0], at[1]).0;
        }
        pixels.push(pixel);
    }
    pixels
}

#[test]
fn a_view_leaves_in_its_place_inside_a_child_of_a_mirrored_group_with_a_blend() {
    let see_through = concat!(
        "4c4f4f4d040008000573686f776e072330303030303007236666303030300e7c666164652f312f6c696e6561720a746f704c6561",
        "64696e670723666666666666086d756c7469706c790001010200010101000008110003110005020a0003500b0003500011000411",
        "0005030a0003280b000350330005040013000001010f00012601000102020004020005050a0003280b0003501600040000000000",
        "00e03f0103110003110005060a0003500b00035000020001560005070105020005020005050a0003500b00035092000301930003",
        "02030004060700000700",
    );
    let cut = concat!(
        "4c4f4f4d040008000573686f776e072330303030303007236666303030300e7c666164652f312f6c696e6561720a746f704c6561",
        "64696e670723666666666666086d756c7469706c790001010200010101000008110003110005020a0003500b0003500011000411",
        "0005030a0003280b000350330005040013000001010f00012601000102020004020005050a0003280b0003502a00020103110003",
        "110005060a0003500b00035000020001560005070105020005020005050a0003500b000350920003019300030203000406070000",
        "0700",
    );
    let steps: [(f64, &[u32]); 2] = [(1., &[0]), (1.5, &[])];
    for (page, red) in [(see_through, 64_u8), (cut, 128)] {
        let [left, right] = [10, 30].map(|x| leaving_pixels(page, &steps, [x, 20])[2][0]);
        assert!(left == 0 && right.abs_diff(red) <= 1, "{left} {right} {red}");
    }
}

#[test]
fn the_light_of_a_moving_mask_goes_on_while_its_view_leaves() {
    let page = concat!(
        "4c4f4f4d040007000573686f776e0723666666666666077368696d6d65720e7c666164652f322f6c696e65617207233030303030",
        "3002676f0001010200020101000201000500010100000104110005110005020a0003500b0003504f000503330005040013000001",
        "000f000126010001010200030a0003500b0003501100050501020301060000000700",
    );
    for x in [10, 20, 30] {
        let [stays, leaves] = [&[][..], &[0]].map(|gone| leaving_pixels(page, &[(1., gone), (1.5, &[]), (2.4, &[])], [x, 20]));
        for (at, opacity) in [(2, 0.75), (3, 0.3)] {
            let [stays, leaves] = [stays[at][0], leaves[at][0]];
            assert!(stays > 80 && leaves.abs_diff((f64::from(stays) * opacity).round() as u8) <= 1, "{x} {at} {stays} {leaves}");
        }
    }
}

#[test]
fn a_gradient_mixes_with_what_is_below_it() {
    let page = concat!(
        "4c4f4f4d06000700072366663030303005616e676c6506636f6c6f72730723383038303830116d756c7469706c79426c656e644d",
        "6f64650a746f704c656164696e6701020203000000000003110003110005010a0003500b000350001100044b00080003b4010602",
        "050405040a0003280b000350560005050002000102000506020001020000070000",
    );
    let [mixed, beside] = [10, 30].map(|x| leaving_pixels(page, &[], [x, 20])[0]);
    assert_eq!((mixed, beside), ([128, 0, 0, 255], [255, 0, 0, 255]));
}

#[test]
fn views_that_leave_one_after_the_other_keep_the_order_of_the_page() {
    let page = "4c4f4f4d06000800056669727374067365636f6e6407236666303030300e7c666164652f312f6c696e65617207233030303066660a746f704c656164696e67137374727563747572616c416e696d6174696f6e01010700020102020200020101000101010007110004110005030a0003280b000328330005040013000001000f00012601000101110004110005050a0003280b000328330005040013000001030f00012601010104020003020005060a0003500b0003500202050600000800030000";
    let together = leaving_pixels(page, &[(1., &[0, 1]), (1., &[]), (1.5, &[])], [5, 5]);
    let apart = leaving_pixels(page, &[(1., &[1]), (1., &[0]), (1.5, &[])], [5, 5]);
    assert_eq!(apart, together);
    assert!(apart[3][2] > apart[3][0], "{apart:?}");
}

#[test]
fn a_view_that_leaves_with_a_blur_too_weak_to_draw_is_sharp() {
    let page = "4c4f4f4d06000800056669727374067365636f6e6407236666303030300e7c666164652f312f6c696e65617207233030303066660a746f704c656164696e67137374727563747572616c416e696d6174696f6e01010700020102020200020101000101010007110004110005030a0003280b000328330005040013000001000f00012601000101110004110005050a0003280b000328330005040013000001030f00012601010104020003020005060a0003500b0003500202050600000800030000";
    let page = page.replace("0e7c666164652f312f6c696e656172", "167c666164652f312f6c696e6561722b626c7572302e35");
    let [shown, _, leaving] = leaving_pixels(&page, &[(1., &[1]), (1.02, &[])], [5, 5])[..] else { panic!() };
    assert_eq!(shown, [0, 0, 255, 255]);
    assert!((4..=6).contains(&leaving[0]) && (249..=251).contains(&leaving[2]), "{leaving:?}");
}

#[test]
fn a_view_that_lifts_with_a_blur_goes_on_at_its_own_pace_after_the_block_around_it_left() {
    let page = concat!(
        "4c4f4f4d040007000573686f776e0723666630303030197c666164652f322f6c696e6561722b626c7572312b6c696674072330303030",
        "30300e7c666164652f312f6c696e65617208696e66696e6974790001010200010101000005110004110005020a0003280b0003283300",
        "0503000200COUNT0a00033c0b00033c11000504LOOK33000505010013000001010f000126010001020200030d0005060f0005061100",
        "050401030400000700",
    );
    for (count, look) in [("04", ""), ("05", "2a0002"), ("05", "1300030c"), ("05", "2f000328")] {
        let page = page.replace("COUNT", count).replace("LOOK", look);
        let red = leaving_pixels(&page, &[(1., &[0]), (1.5, &[]), (2.5, &[])], [20, 20]);
        let red: Vec<_> = red.iter().map(|pixel| pixel[0]).collect();
        assert!(red.iter().zip([255, 255, 191, 64]).all(|(red, expected)| red.abs_diff(expected) <= 1), "{look} {red:?}");
    }
}

#[test]
fn the_edge_of_a_rounded_mask_that_moves_with_keyframes_lies_between_two_pixels() {
    let inside = "4c4f4f4d06000900026f6e0723666666666666086475726174696f6e0a6d61736b4865696768740a6d61736b526164697573096d61736b5769647468072330303030303002676f0104030405060001010100010201000500010100000002110004110005020a0003500b0003504800080004000000000000e03f0602033c032a0602030803080602033c032a000200030a0003500b000350110005070100010108000000070000";
    let outside = "4c4f4f4d06000a00026f6e0723666666666666086475726174696f6e0a6d61736b4865696768740a6d61736b496e766572740a6d61736b526164697573096d61736b5769647468072330303030303002676f010503040506070001010100010201000500010100000002110004110005020a0003500b0003504800080004000000000000e03f0602033c032a020602030803080602033c032a000200030a0003500b000350110005080100010109000000070000";
    for (page, shown) in [(inside, [0, 128, 255_u8]), (outside, [255, 128, 0])] {
        let row = [8, 9, 10].map(|x| leaving_pixels(page, &[(2., &[])], [x, 20])[1][0]);
        assert!(row.iter().zip(shown).all(|(a, b)| a.abs_diff(b) <= 2), "{row:?} {shown:?}");
    }
}

#[test]
fn a_moving_mask_leaves_the_views_after_it_and_those_that_leave_inside_it_in_place() {
    let beside = "4c4f4f4d060009000573686f776e0723666666666666086475726174696f6e0a6d61736b4865696768740a6d61736b526164697573096d61736b5769647468072366663030303002676f0104030405060001010200010201000500010100000003110004110005020a0003500b0003504800080004000000000000e03f0602033c032a0602030803080602033c032a00110005110005070a0003140b0003142c00031e2d00031e000200030a0003500b000350160004000000000000e03f020001020108000000070000";
    let [red, green, blue, _] = leaving_pixels(beside, &[(2., &[])], [35, 35])[1];
    assert!(red.abs_diff(128) <= 1 && (green, blue) == (0, 0), "{red} {green} {blue}");
    let inside = "4c4f4f4d06000a000573686f776e07236666666666660e7c666164652f312f6c696e6561720723303030306666086475726174696f6e0a6d61736b4865696768740a6d61736b526164697573096d61736b576964746802676f0104050607080001010200020101000201000500010100000104110004110005020a0003500b000350330005030013000001000f000126010001010200040a0003500b000350110005044800080004000000000000e03f0602033c032a0602030803080602033c032a0102030109000000070000";
    let [red, green, blue, _] = leaving_pixels(inside, &[(2., &[]), (2., &[0]), (2.5, &[])], [20, 20])[3];
    assert!(red.abs_diff(128) <= 1 && green == red && blue == 255, "{red} {green} {blue}");
}

#[test]
fn a_view_that_leaves_before_its_keyframes_showed_it_goes_on_playing_them() {
    let page = "4c4f4f4d060008000573686f776e0723666630303030086475726174696f6e076f7061636974790e7c666164652f312f6c696e6561720a746f704c656164696e67137374727563747572616c416e696d6174696f6e0202030401070001010200010101000004110005110005020a0003280b000328480008000302060203000302330005050013000001000f00012601000101020003020005060a0003500b00035001020300000801030000";
    let pixels = leaving_pixels(page, &[(1., &[0]), (1.5, &[]), (2., &[])], [5, 5]);
    assert_eq!((pixels[0][0], pixels[1][0], pixels[3][0]), (0, 0, 0), "{pixels:?}");
    assert!((63..=65).contains(&pixels[2][0]), "{pixels:?}");
}

#[test]
fn what_changed_inside_a_view_that_leaves_before_it_was_shown_is_at_its_new_place() {
    let page = "4c4f4f4d06000b000573686f776e057374696c6c0723666630303030056375727665086475726174696f6e066c696e6561720a746f704c656164696e67076f7061636974790e7c666164652f312f6c696e656172137374727563747572616c416e696d6174696f6e03020405020508010a0002010202020002050101080400030007050003280101000005110005110005030a0003140b0003146901002b0008000506030200020005020005070a0003500b00032848000801030206020300030233000509010013000001010f00012601010102020003020005070a0003500b00035001030400000802030000";
    let steps: [(f64, &[u32]); 3] = [(1., &[1]), (1., &[0]), (1.5, &[])];
    let [passed, reached] = [15, 25].map(|x| leaving_pixels(page, &steps, [x, 5]));
    assert_eq!((passed[3][0], reached[2][0]), (0, 0), "{passed:?} {reached:?}");
    assert!((63..=65).contains(&reached[3][0]), "{reached:?}");
}

#[test]
fn what_moves_inside_a_view_that_leaves_a_small_container_moves_as_little_as_there() {
    let page = "4c4f4f4d060009000573686f776e046e6561720723666630303030056375727665086475726174696f6e066c696e6561720a746f704c656164696e670e7c666164652f312f6c696e6561720102040500020102020200030501010804000314070500033c050101080400030007050003280101000006110005110005030a01000b0003506901012b0008000506030200020004020005070a0003500b00035033000508010013000001010f00012601020102020004020005070a0003500b0003502e0004000000000000e03f0103020003020005070a0003500b0003500104050000070000";
    let steps: [(f64, &[u32]); 3] = [(1., &[1]), (1., &[0]), (1.5, &[])];
    let [left, reached, beyond] = [12, 20, 28].map(|x| leaving_pixels(page, &steps, [x, 20])[3][0]);
    assert_eq!((left, beyond), (0, 0), "{reached}");
    assert!((127..=128).contains(&reached), "{reached}");
}

#[test]
fn a_clip_inside_a_view_that_leaves_goes_on_with_the_view_it_belongs_to() {
    let page = concat!(
        "4c4f4f4d06000b000573686f776e046e65617207236666303030300a746f704c656164696e67056375727665086475726174696f",
        "6e066c696e6561720d666164652f312f6c696e6561720723303030303030137374727563747572616c416e696d6174696f6e0202",
        "0506010a000201020202000405010108040003000705000320050101080400030007050003100501010804000310070500033001",
        "01000013110003110005030a00033c0b00031000020007020005040a0003100b000310130003002a00022b000800050703026901",
        "000100110003110005030a00033c0b00031000020007020005040a0003100b000310130003002a00022b00080005070302690101",
        "0102020006020005040a0003200b0003102a00026901002b000800050703020103110003110005030a00033c0b00031000020006",
        "020005040a01020b000310130003002a00022b000800050703020105110003110005030a00033c0b00031000020007020005040a",
        "0003100b000310130003082a00022b000800050703026901000107000005010003000a0003500b00034002000504330005080401",
        "04060813000001090f0001260103010a110003110005030a00033c0b00031000020007020005040a0003100b000310130003002a",
        "00022b00080005070302690100010c0200040a0003500b0003100200050433000508010d130000010e0f0001260103010f020005",
        "020005040a0003200b0003102a0002670003400110020004020005040a0003500b00035011000509020b111200000801030200",
    );
    let moving: [(f64, &[u32]); 3] = [(1., &[1]), (1.5, &[0]), (1.75, &[])];
    let still: [(f64, &[u32]); 2] = [(1., &[0]), (1.25, &[])];
    let red = |steps: &[(f64, &[u32])], at| leaving_pixels(page, steps, at).last().unwrap()[0];
    let shown = [[18, 4], [24, 12], [18, 20], [16, 28], [14, 36]].map(|at| red(&moving, at));
    let cut = [[10, 4], [16, 12], [21, 20], [21, 28], [17, 36]].map(|at| red(&moving, at));
    let rest = [[4, 4], [4, 12], [4, 20], [4, 28], [9, 4], [9, 20]].map(|at| red(&still, at));
    let corner = red(&moving, [19, 28 - 4]);
    assert_eq!((shown, cut, rest), ([191; 5], [0; 5], [191, 191, 191, 191, 0, 0]));
    assert!(corner < 128, "{corner}");
}

#[test]
fn a_clip_inside_a_view_that_leaves_keeps_to_its_own_content_beside_a_swap_or_a_turned_group() {
    let swap = concat!(
        "4c4f4f4d06000e000573686f776e046e6561720723303030306666072330306666303007236666303030300a746f704c65616469",
        "6e67056375727665086475726174696f6e066c696e65617204666164650d666164652f312f6c696e656172072330303030303013",
        "7374727563747572616c416e696d6174696f6e02020708010d000201020202000301010105010108040003000705000320010100",
        "0010110003110005030a0003080b000320001300000100110003110005040a0003080b0003200013000001020f00012601000201",
        "03110003110005050a00033c0b00031000020007020005060a0003100b0003102a00026901012b00080005090302670003080105",
        "0200040a0003500b000320020005069500050a020406110003110005050a00033c0b00031000020006020005060a0003100b0003",
        "102a00026901012b000800050903020108110003110005050a00033c0b00031000020006020005060a0003100b0003102a000269",
        "01012b00080005090302010a000005010003000a0003500b000340020005063300050b0307090b130000010c0f0001260102010d",
        "020004020005060a0003500b0003501100050c010e0f00000801030200",
    );
    let group = concat!(
        "4c4f4f4d06000b000573686f776e046e65617207236666303030300a746f704c656164696e67056375727665086475726174696f",
        "6e066c696e6561720d666164652f312f6c696e6561720723303030303030137374727563747572616c416e696d6174696f6e0202",
        "0506010a000201020202000205010108040003000705000320010100000b110003110005030a00033c0b00031000020006020005",
        "040a0003100b0003102a00026901002b000800050703020100110003110005030a00033c0b00031000020007020005040a000310",
        "0b0003102a00026901002b000800050703026700032001020200040a0003500b000330020005042f000308020103110003110005",
        "030a00033c0b00031000020006020005040a0003100b0003102a00026901002b000800050703020105000005010003000a000350",
        "0b000340020005043300050802040613000001070f00012601010108020004020005040a0003500b0003501100050901090a0000",
        "0801030200",
    );
    let steps: [(f64, &[u32]); 4] = [(1., &[1]), (1.02, &[]), (1.02, &[0]), (1.27, &[])];
    let beside = [[11, 20], [11, 28], [15, 20], [2, 28]].map(|at| leaving_pixels(swap, &steps, at)[4][0]);
    assert_eq!(beside, [191, 191, 0, 0]);
    let steps: [(f64, &[u32]); 3] = [(1., &[1]), (1.5, &[]), (1.5, &[0])];
    let turned = [[12, 4], [12, 20], [12, 28]].map(|at| leaving_pixels(group, &steps, at)[3][0]);
    assert_eq!(turned, [255; 3]);
}

#[test]
fn a_box_that_reaches_a_round_corner_while_it_leaves_stays_sharp() {
    let page = concat!(
        "4c4f4f4d040006000573686f776e0723666666666666137c666164652f312f6c696e6561722b782d33300723303030303030",
        "02676f0001010200020101000201000500010100000104110005110005020a0003140b00030c2d0003213300050300130000",
        "01000f000126010001010200050a0003500b00035011000504130003102a000201020301050000000700",
    );
    let steps: [(f64, &[u32]); 2] = [(1., &[0]), (1.55, &[])];
    let [inside, edge, outside] = [[6, 4], [8, 4], [10, 4]].map(|at| leaving_pixels(page, &steps, at)[2][0]);
    assert!((113..=117).contains(&inside) && outside == 0, "{inside} {edge} {outside}");
    assert!(edge == inside || edge == 0, "{inside} {edge} {outside}");
}

#[test]
fn a_box_goes_on_to_its_new_offset_while_its_view_leaves() {
    let page = concat!(
        "4c4f4f4d040008000573686f776e046e65617207236666666666660e7c666164652f342f6c696e656172072330303030303002",
        "676f046d6f76650002010202020004060101080500031805010706000318010100020100050002010105000201000002010001",
        "0305110005110005030a0003100b0003102c01002b00049a9999999999e93f000200030a0003500b0003503300050401001300",
        "0001010f000126010101020200030a0003500b0003501100050501030402060000070001000700",
    );
    let steps: [(f64, &[u32]); 3] = [(1., &[1]), (1.3, &[0]), (2.3, &[])];
    let [old, new] = [[8, 20], [32, 20]].map(|at| leaving_pixels(page, &steps, at));
    assert_eq!((old[0][0], new[0][0]), (255, 0));
    assert!(old[3][0] == 0 && new[3][0] > 150, "{old:?} {new:?}");
}

#[test]
fn a_part_goes_on_to_scale_and_turn_while_its_view_leaves() {
    let plain = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f76650102040500020102020200040501010804000300",
        "07050003c0020101000201000500020101050002010000020100010305110005110005030a0003400b0003082f01002b0008",
        "0005060302000200030a0003500b00035033000507010013000001010f000126010101020200030a0003500b000350110005",
        "08010304020900000a000100070000",
    );
    let picture = concat!(
        "4c4f4f4d06000d000573686f776e046e65617205616e676c6506636f6c6f7273072366666666666605637572766508647572",
        "6174696f6e066c696e6561720e7c666164652f342f6c696e656172072330303030303002676f046d6f766502020304020607",
        "0002010202020004050101080400030007050003c00201010002010005000201010500020100000201000103051100054b00",
        "080003b4010602050505050a0003400b0003082f01002b00080105080302000200030a0003500b0003503300050901001300",
        "0001010f000126010101020200030a0003500b0003501100050a010304020b00000c000100070000",
    );
    let scaled = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f76650102040500020102020200040501010804000302",
        "070500049a9999999999c93f0101000201000500020101050002010000020100010305110005110005030a0003400b000340",
        "2e01002b00080005060302000200030a0003500b00035033000507010013000001010f000126010101020200030a0003500b",
        "00035011000508010304020900000a000100070000",
    );
    for (page, at, lit) in [(plain, [20, 8], true), (plain, [8, 20], false), (picture, [20, 8], true), (picture, [8, 20], false), (scaled, [20, 20], true), (scaled, [10, 10], false)] {
        let shown = leaving_pixels(page, &[(1., &[1]), (1.1, &[]), (1.3, &[0]), (1.5625, &[]), (1.9, &[])], at);
        let last = shown[if page == scaled { 5 } else { 4 }];
        assert_eq!(last[0] > 150, lit, "{at:?}: {shown:?}");
    }
}

#[test]
fn a_box_that_goes_on_in_a_layer_leaves_its_neighbours_in_their_place() {
    let turned = concat!(
        "4c4f4f4d06000e000573686f776e046e65617205616e676c6506636f6c6f7273072330306666303007233030383830300723",
        "666630303030072366666666666607233030303066660e7c666164652f342f6c696e656172072330303030303002676f046d",
        "6f76650102030400020102020200040501010804000300070500031801010002010005000201010500020100000201000103",
        "091100034b00080003000602050505060a0003140b00031400110005110005070a0003140b0003142d01002b00049a999999",
        "9999e93f00010002010003002f000310020001110003110005080a0003100b00031000110003110005090a0003100b000310",
        "00010002010003003300050a0302030413000001050f000126010101060200030a0003500b0003501100050b010708020c00",
        "000d000100070000",
    );
    let shaded = concat!(
        "4c4f4f4d06000f000573686f776e046e65617207233030666630300723666630303030076f70616369747904706174680672",
        "61646975730179072366666666666607233030303066660e7c666164652f342f6c696e656172072330303030303002676f04",
        "6d6f766501040506070800020102020200040501010804000300070500031801010002010005000201010500020100000201",
        "00010309110003110005030a0003140b00031400110005110005040a0003140b0003142d01002b00049a9999999999e93f00",
        "010002010003004c00080004333333333333e33f0103040304020001110003110005090a0003100b00031000110003110005",
        "0a0a0003100b00031000010002010003003300050b0302030413000001050f000126010101060200030a0003500b00035011",
        "00050c010708020d00000e000100070000",
    );
    for (page, at, color) in [(turned, [26, 20], [1, 1, 1]), (shaded, [7, 20], [0, 1, 0])] {
        let shown = leaving_pixels(page, &[(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])], at);
        let [red, green, blue, _] = shown[4];
        assert_eq!([red, green, blue].map(|side| side / 150), color, "{shown:?}");
    }
}

#[test]
fn a_border_goes_on_to_its_new_width_and_color_while_its_view_leaves() {
    let wide = concat!(
        "4c4f4f4d06000c000573686f776e046e65617207236666303030300723303066663030056375727665086475726174696f6e",
        "066c696e6561720e7c666164652f342f6c696e656172072330303030303002676f046d6f7665010205060002010202020004",
        "050101080400030407050003200101000201000500020101050002010000020100010305110006110005030a0003400b0003",
        "40140005041501002b00080005070302000200030a0003500b00035033000508010013000001010f00012601010102020003",
        "0a0003500b00035011000509010304020a00000b000100070000",
    );
    let round = concat!(
        "4c4f4f4d06000c000573686f776e046e65617207236666303030300723303066663030056375727665086475726174696f6e",
        "066c696e6561720e7c666164652f342f6c696e656172072330303030303002676f046d6f7665010205060002010202020004",
        "050101080400030407050003200101000201000500020101050002010000020100010305110007110005030a0003400b0003",
        "4013000308140005041501002b00080005070302000200030a0003500b00035033000508010013000001010f000126010101",
        "020200030a0003500b00035011000509010304020a00000b000100070000",
    );
    let turned = concat!(
        "4c4f4f4d06000c000573686f776e046e65617207236666303030300723303066663030056375727665086475726174696f6e",
        "066c696e6561720e7c666164652f342f6c696e656172072330303030303002676f046d6f7665010205060002010202020004",
        "050101080400030407050003200101000201000500020101050002010000020100010305110007110005030a0003400b0003",
        "40140005041501002f0003b4012b00080005070302000200030a0003500b00035033000508010013000001010f0001260101",
        "01020200030a0003500b00035011000509010304020a00000b000100070000",
    );
    let between = concat!(
        "4c4f4f4d06000c000573686f776e046e65617207236666303030300723303066663030056375727665086475726174696f6e",
        "066c696e6561720e7c666164652f342f6c696e656172072330303030303002676f046d6f7665010205060002010202020004",
        "050101080400030407050003200101000201000500020101050002010000020100010305110006110005030a00033e0b0003",
        "3e140005041501002b00080005070302000200030a0003500b00035033000508010013000001010f00012601010102020003",
        "0a0003500b00035011000509010304020a00000b000100070000",
    );
    let colored = concat!(
        "4c4f4f4d06000d000573686f776e046e65617207233030666630300723303030306666072366663030303005637572766508",
        "6475726174696f6e066c696e6561720e7c666164652f342f6c696e656172072330303030303002676f046d6f766501020607",
        "0002010202020004050101080400050307050005040101000201000500020101050002010000020100010305110006110005",
        "050a0003400b0003401401001500030c2b00080005080302000200030a0003500b00035033000509010013000001010f0001",
        "26010101020200030a0003500b0003501100050a010304020b00000c000100070000",
    );
    for (page, at, color) in [
        (wide, [14, 20], [0, 1, 0]),
        (round, [14, 20], [0, 1, 0]),
        (turned, [14, 20], [0, 1, 0]),
        (between, [14, 20], [0, 1, 0]),
        (colored, [6, 20], [0, 0, 1]),
    ] {
        let shown = leaving_pixels(page, &[(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])], at);
        let [red, green, blue, _] = shown[4];
        assert_eq!([red, green, blue].map(|side| side / 150), color, "{shown:?}");
    }
}

#[test]
fn a_blur_goes_on_to_its_new_radius_while_its_view_leaves() {
    let wider = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f76650102040500020102020200040501010804000302",
        "070500030c0101000201000500020101050002010000020100010305110005110005030a0003200b0003204d01002b000800",
        "05060302000200030a0003500b00035033000507010013000001010f000126010101020200030a0003500b00035011000508",
        "010304020900000a000100070000",
    );
    let thinner = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f7665010204050002010202020004050101080400030c",
        "07050003020101000201000500020101050002010000020100010305110005110005030a0003200b0003204d01002b000800",
        "05060302000200030a0003500b00035033000507010013000001010f000126010101020200030a0003500b00035011000508",
        "010304020900000a000100070000",
    );
    let from_nothing = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f76650102040500020102020200040501010804000300",
        "070500030c0101000201000500020101050002010000020100010305110005110005030a0003200b0003204d01002b000800",
        "05060302000200030a0003500b00035033000507010013000001010f000126010101020200030a0003500b00035011000508",
        "010304020900000a000100070000",
    );
    let steps: [(f64, &[u32]); 5] = [(1., &[1]), (1.1, &[]), (1.2, &[]), (1.3, &[0]), (1.9, &[])];
    let outside = |page| leaving_pixels(page, &steps, [8, 20]).into_iter().map(|[red, ..]| red).collect::<Vec<_>>();
    let (more, less) = (outside(wider), outside(thinner));
    assert!(more[4] > 15 && more[5] > 30, "{more:?}");
    assert!(less[4] > 30 && less[5] < 8, "{less:?}");
    let last_child = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f76650102040500020102020200040501010804000302",
        "070500030c0101000201000500020101050002010000020100010306110004110005030a0003200b000320160004cdcccccc",
        "ccccec3f000200024d01002b0008000506030201000200030a0003500b00035033000507010113000001020f000126010101",
        "030200030a0003500b00035011000508010405020900000a000100070000",
    );
    let clipped = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f76650102040500020102020200040501010804000302",
        "070500030c0101000201000500020101050002010000020100010306110005110005030a0003200b0003204d01002b000800",
        "05060302000200030a00032c0b00032c2a000201000200030a0003500b00035033000507010113000001020f000126010101",
        "030200030a0003500b00035011000508010405020900000a000100070000",
    );
    let faded = outside(last_child);
    assert!(faded[4] > 13 && faded[5] > 27, "{faded:?}");
    assert_eq!(outside(clipped)[5], 0);
    let inside = leaving_pixels(clipped, &steps, [10, 20])[5][0];
    assert!((30..90).contains(&inside), "{inside}");
    let picture = leaving_pixels(from_nothing, &[(1., &[1]), (1.1, &[]), (1.12, &[0]), (1.9, &[])], [8, 20])[4][0];
    assert!(picture > 30, "{picture}");
}

#[test]
fn a_box_goes_on_to_its_new_opacity_while_its_view_leaves() {
    let page = concat!(
        "4c4f4f4d040008000573686f776e046e65617207236666666666660e7c666164652f342f6c696e6561720723303030303030",
        "02676f046d6f766500020102020200040501010804000302070500049a9999999999c93f0101000201000500020101050002",
        "010000020100010305110005110005030a00033c0b00033c1601002b00049a9999999999e93f000200030a0003500b000350",
        "33000504010013000001010f000126010101020200030a0003500b0003501100050501030402060000070001000700",
    );
    let shown = leaving_pixels(page, &[(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])], [20, 20]);
    assert_eq!(shown[0][0], 255);
    assert!((30..50).contains(&shown[4][0]), "{shown:?}");
}

#[test]
fn a_part_that_moves_is_cut_by_the_corner_of_its_card_while_the_card_leaves() {
    let goes_in = concat!(
        "4c4f4f4d06000c000573686f776e046e6561720723303066663030056375727665086475726174696f6e066c696e65617207",
        "236666303030300e7c666164652f342f6c696e656172072330303030303002676f046d6f7665010204050002010202020004",
        "0501010804000300070500031c0101000201000500020101050002010000020100010305110006110005030a0003180b0003",
        "182c01002d01002b00080005060302000200060a0003500b00035011000507130003282a000233000508010013000001010f",
        "000126010101020200030a0003500b00035011000509010304020a00000b000100070000",
    );
    let comes_out = concat!(
        "4c4f4f4d06000c000573686f776e046e6561720723303066663030056375727665086475726174696f6e066c696e65617207",
        "236666303030300e7c666164652f342f6c696e656172072330303030303002676f046d6f7665010204050002010202020004",
        "050101080400031407050003000101000201000500020101050002010000020100010305110006110005030a0003180b0003",
        "182c01002d01002b00080005060302000200060a0003500b00035011000507130003282a000233000508010013000001010f",
        "000126010101020200030a0003500b00035011000509010304020a00000b000100070000",
    );
    let gradient = concat!(
        "4c4f4f4d06000e000573686f776e046e65617205616e676c6506636f6c6f7273072330306666303005637572766508647572",
        "6174696f6e066c696e65617207236666303030300e7c666164652f342f6c696e656172072330303030303002676f046d6f76",
        "650202030402060700020102020200040501010804000300070500031c010100020100050002010105000201000002010001",
        "03051100064b00080003b4010602050505050a0003180b0003182c01002d01002b00080105080302000200060a0003500b00",
        "035011000509130003282a00023300050a010013000001010f000126010101020200030a0003500b0003501100050b010304",
        "020c00000d000100070000",
    );
    let outline = concat!(
        "4c4f4f4d06000d000573686f776e046e656172194d302030204c31322030204c3132203132204c30203132205a0723303066",
        "663030056375727665086475726174696f6e066c696e65617207236666303030300e7c666164652f342f6c696e6561720723",
        "30303030303002676f046d6f76650102050600020102020200040501010804000300070500031c0101000201000500020101",
        "05000201000002010001030511000750000503110005040a0003180b0003182c01002d01002b00080005070302000200060a",
        "0003500b00035011000508130003282a000233000509010013000001010f000126010101020200030a0003500b0003501100",
        "050a010304020b00000c000100070000",
    );
    let steps: [(f64, &[u32]); 4] = [(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])];
    for page in [goes_in, gradient, outline] {
        let [inside, outside] = [31, 36].map(|at| leaving_pixels(page, &steps, [at, at])[4]);
        assert!(inside[0] < 3 && inside[1].abs_diff(191) < 3, "{inside:?}");
        assert_eq!(outside, [0, 0, 0, 255]);
    }
    let [corner, card] = [25, 30].map(|at| leaving_pixels(comes_out, &steps, [at, at])[4]);
    assert!(corner[0] < 3 && corner[1].abs_diff(191) < 3, "{corner:?}");
    assert!(card[1] < 3 && card[0].abs_diff(191) < 3, "{card:?}");
}

#[test]
fn the_round_corners_of_a_part_move_with_it_while_its_view_leaves() {
    let alone = concat!(
        "4c4f4f4d06000c000573686f776e046e656172194d302030204c32302030204c3230203230204c30203230205a0723303066",
        "663030056375727665086475726174696f6e066c696e6561720e7c666164652f342f6c696e65617207236666303030300267",
        "6f046d6f76650102050600020102020200040501010804000300070500031401010002010005000201010500020100000201",
        "0001030511000450000503110005040a0003280b000328000200080a0003280b000328130003142a00022c01002d01002b00",
        "08000507030233000508010013000001010f000126010101020200030a0003500b00035011000509010304020a00000b0001",
        "00070000",
    );
    let within = concat!(
        "4c4f4f4d06000c000573686f776e046e656172194d302030204c32302030204c3230203230204c30203230205a0723303066",
        "663030056375727665086475726174696f6e066c696e6561720e7c666164652f342f6c696e65617207236666303030300267",
        "6f046d6f76650102050600020102020200040501010804000300070500031401010002010005000201010500020100000201",
        "0001030611000450000503110005040a0003280b000328000200070a0003280b000328130003142a00022c01002d01002b00",
        "08000507030201000200030a0003500b00035033000508010113000001020f000126010101030200030a0003500b00035011",
        "000509010405020a00000b000100070000",
    );
    let steps: [(f64, &[u32]); 4] = [(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])];
    for page in [alone, within] {
        let [corner, middle, was] = [21, 32, 28].map(|at| leaving_pixels(page, &steps, [at, at])[4]);
        assert_eq!(corner, [255, 0, 0, 255]);
        for [red, green, ..] in [middle, was] {
            assert!(red.abs_diff(64) < 3 && green.abs_diff(191) < 3, "{middle:?} {was:?}");
        }
    }
}

#[test]
fn a_blurred_part_that_moves_is_blurred_in_its_new_place_while_its_view_leaves() {
    let straight = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f7665010204050002010202020004050101080400031c",
        "07050003000101000201000500020101050002010000020100010306110006110005030a0003200b0003204d0003042c0100",
        "2b00080005060302000200030a0003380b0003382a0002010002000133000507010113000001020f00012601010103020003",
        "0a0003500b00035011000508010405020900000a000100070000",
    );
    let round = concat!(
        "4c4f4f4d06000b000573686f776e046e6561720723666666666666056375727665086475726174696f6e066c696e6561720e",
        "7c666164652f342f6c696e656172072330303030303002676f046d6f7665010204050002010202020004050101080400031c",
        "07050003000101000201000500020101050002010000020100010306110006110005030a0003200b0003204d0003042c0100",
        "2b00080005060302000200040a0003380b000338130003102a0002010002000133000507010113000001020f000126010101",
        "030200030a0003500b00035011000508010405020900000a000100070000",
    );
    let steps: [(f64, &[u32]); 4] = [(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])];
    for page in [straight, round] {
        let [middle, right, outside] = [20, 25, 33].map(|x| leaving_pixels(page, &steps, [x, 20])[4][0]);
        assert!(middle > 185 && middle < 193, "{middle}");
        assert!(right > 150 && outside < 8, "{right} {outside}");
    }
}

#[test]
fn a_card_goes_on_to_its_new_opacity_as_one_while_its_view_leaves() {
    let plain = concat!(
        "4c4f4f4d040009000573686f776e046e656172072366666666666607236666303030300e7c666164652f342f6c696e656172",
        "072330303030303002676f046d6f766500020102020200040501010804000302070500049a9999999999c93f010100020100",
        "0500020101050002010000020100010306110003110005030a00033c0b00033c00110003110005040a00031c0b00031c0002",
        "00031601002b00049a9999999999e93f3300050502000113000001020f000126010101030200030a0003500b000350110005",
        "0601040502070000080001000700",
    );
    let round = concat!(
        "4c4f4f4d040009000573686f776e046e656172072366666666666607236666303030300e7c666164652f342f6c696e656172",
        "072330303030303002676f046d6f766500020102020200040501010804000302070500049a9999999999c93f010100020100",
        "0500020101050002010000020100010306110003110005030a00033c0b00033c00110003110005040a00031c0b00031c0002",
        "0005130003102a00021601002b00049a9999999999e93f3300050502000113000001020f000126010101030200030a000350",
        "0b0003501100050601040502070000080001000700",
    );
    let wide = concat!(
        "4c4f4f4d040009000573686f776e046e656172072366666666666607236666303030300e7c666164652f342f6c696e656172",
        "072330303030303002676f046d6f766500020102020200040501010804000302070500049a9999999999c93f010100020100",
        "0500020101050002010000020100010306110003110005030a0003500b00035000110003110005040a00031c0b00031c0002",
        "00031601002b00049a9999999999e93f3300050502000113000001020f000126010101030200030a0003500b000350110005",
        "0601040502070000080001000700",
    );
    let sliding = concat!(
        "4c4f4f4d040009000573686f776e046e65617207236666666666660723666630303030137c736c6964654c6566742f342f6c",
        "696e656172072330303030303002676f046d6f766500020102020200040501010804000302070500049a9999999999c93f01",
        "01000201000500020101050002010000020100010306110003110005030a0003500b00035000110003110005040a00031c0b",
        "00031c000200031601002b00049a9999999999e93f3300050502000113000001020f000126010101030200030a0003500b00",
        "03501100050601040502070000080001000700",
    );
    let steps: [(f64, &[u32]); 4] = [(1., &[1]), (1.1, &[]), (1.3, &[0]), (2.3, &[])];
    for (page, points, shade) in [(plain, [8, 20], 38), (round, [8, 20], 38), (wide, [8, 20], 38), (sliding, [24, 10], 51)] {
        let [edge, middle] = points.map(|x| leaving_pixels(page, &steps, [x, 20])[4]);
        let is_near = |side: &u8| side.abs_diff(shade) < 9;
        assert!(edge[..3].iter().all(is_near), "{edge:?}");
        assert!(is_near(&middle[0]) && middle[1] < 3 && middle[2] < 3, "{middle:?}");
    }
}

#[test]
fn a_see_through_card_lets_what_it_slides_over_shine_through() {
    let alone = concat!(
        "4c4f4f4d040008000573686f776e072330306666303007233030303066660723666630303030137c736c6964654c6566742f",
        "342f6c696e656172072330303030303002676f0001010200020101000201000500010100000107110004110005020a000310",
        "0b0003502c00031f00110003110005030a0003280b00032800110003110005040a0003140b000314000200040a0003280b00",
        "0328160004000000000000e03f3300050502010213000001030f000126010001040200030a0003500b000350110005060200",
        "050601070000000700",
    );
    let within = concat!(
        "4c4f4f4d040008000573686f776e072330306666303007233030303066660723666630303030137c736c6964654c6566742f",
        "342f6c696e656172072330303030303002676f0001010200020101000201000500010100000108110004110005020a000310",
        "0b0003502c00031f00110003110005030a0003280b00032800110003110005040a0003140b000314000200030a0003280b00",
        "0328160004000000000000e03f020102000004010003000a0003300b00033033000505010313000001040f00012601000105",
        "0200030a0003500b000350110005060200060701070000000700",
    );
    for page in [alone, within] {
        let shown = leaving_pixels(page, &[(1., &[0]), (4., &[])], [4, 12]);
        assert_eq!(shown[0], [0, 255, 0, 255]);
        let [red, green, blue, _] = shown[2];
        assert!(red == 0 && green.abs_diff(128) < 2 && blue.abs_diff(128) < 2, "{shown:?}");
    }
}

#[test]
fn a_view_that_leaves_before_its_keyframes_showed_it_goes_on_growing_too() {
    let page = "4c4f4f4d060009000573686f776e0723666630303030086475726174696f6e076f706163697479057363616c650e7c666164652f312f6c696e6561720a746f704c656164696e67137374727563747572616c416e696d6174696f6e020303040501080001010200010101000004110005110005020a00033c0b00033c4800080003020602030003020602049a9999999999c93f0302330005060013000001000f00012601000101020003020005070a0003500b00035001020300000801030000";
    let steps: [(f64, &[u32]); 3] = [(1., &[0]), (1.5, &[]), (2., &[])];
    let inside = leaving_pixels(page, &steps, [8, 8]);
    let outside = leaving_pixels(page, &steps, [4, 4]);
    assert!((63..=65).contains(&inside[2][0]), "{inside:?}");
    assert_eq!((inside[1][0], outside[2][0], inside[3][0]), (0, 0, 0), "{inside:?} {outside:?}");
}

#[test]
fn scaled_labels_use_the_font_rasterizer_only_for_uniform_zoom() {
    use super::super::super as host;
    let frame = Frame { x: 8., y: 4., width: 54., height: 18. };
    let direct = |t: Affine| {
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 96., 72.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        let mut shown = Vec::new();
        scene_batch::posed(&mut batch, [frame.x, frame.y], t, 0.5, |_, t, opacity| {
            shown.push((t, opacity));
            Ok(())
        })
        .unwrap();
        host::end();
        host::swap(&mut local);
        shown == [(t, 0.5)]
    };
    let zoom = Affine { a: 0.7, d: 0.7, ..Affine::IDENTITY };
    assert!(direct(zoom));
    assert!(!direct(Affine { d: 1., ..zoom }));
    assert!(!direct(Affine { b: 0.2, ..zoom }));
    assert!(direct(Affine::IDENTITY));
}

#[cfg(feature = "capture")]
#[test]
fn a_nearest_picture_stays_sharp_when_it_or_its_group_is_scaled() {
    use loom_render::bindings::{PageScene, Prepared};
    use loom_render::list::Trust;
    use loom_render::page_images::{ImageAsset, PageImages};
    use loom_render::runtime::{Page, PageSurface, Size};
    let _guard = media::tests::exclusive();
    let colors = [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255; 4]];
    let decoded = resources::DecodedPicture::rgba(2, 2, &colors.concat()).unwrap();
    let handle = decoded.handle().unwrap();
    let image = "4c4f4f4d0400040004646f7473076e65617265737407737472657463680000000000";
    let pages = [
        ("own", "020400061d000501fb0005027e0005030a0003140b0003142e000306000000020a0003500b00035001000100000700"),
        ("group", "030400051d000501fb0005027e0005030a0003140b000314000000012e00030601000000020a0003500b00035001010200000700"),
    ];
    for (name, tail) in pages {
        let hex = format!("{image}{tail}");
        let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        for scale in [1_f32, 2.] {
            let mut measure = DesktopMeasurer::new(f64::from(scale));
            let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..PageSurface::default() };
            surface.grid.backing = f64::from(scale);
            let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut images = PageImages::default();
            images
                .prepare(&snapshot, Affine::IDENTITY, |_| {
                    Ok(Some(ImageAsset { handle, size: Size { width: 2., height: 2. }, tint: None, time: 0., grows: 1., viewport: None }))
                })
                .unwrap();
            let revision = Revision::from(&snapshot);
            let scene = PageScene::new(&snapshot, Prepared { image_rows: Some((&images, revision)), ..Default::default() });
            let shot = Capture::open(40., 40., scale).unwrap().render(revision, scene.frame()).unwrap().unwrap();
            let quarter = (15. * scale).powi(2) as usize;
            let counts = colors.map(|color| shot.pixels().filter(|p| p.0 == color).count());
            assert_eq!(counts, [quarter; 4], "{name} {scale}");
        }
    }
}

#[test]
fn a_window_keeps_its_sampled_pictures_while_another_one_draws() {
    use loom_render::sampling::Sampling;
    let _guard = media::tests::exclusive();
    let decoded = resources::DecodedPicture::rgba(2, 2, &[255; 16]).unwrap();
    let handle = decoded.handle().unwrap();
    let mut display = 0;
    let mut show = |presenter: &mut Presenter, side: f64| {
        display += 1;
        let frame = Frame { x: 0., y: 0., width: side, height: side };
        let picture = Picture {
            handle,
            time: 0.,
            shape: BoxShape { frame, ..Default::default() },
            image: frame,
            tint: None,
            opacity: 1.,
            grows: 1.,
        };
        let list = DisplayList { pictures: &[picture], commands: &[Command::Picture(0)], sampling: Sampling::Nearest, ..Default::default() };
        let surface = Surface { width: 64., height: 64., scale: 1., effects: false };
        presenter.update(surface, Revision { session: 1, display, resources: 1 }, list).unwrap();
        let scene = presenter.scene.as_ref().unwrap();
        let [Item { shape: Shape::Image(draw), .. }] = scene.items() else { panic!("one picture") };
        draw.data()
    };
    let (mut first, mut second) = (Presenter::default(), Presenter::default());
    let kept = show(&mut first, 20.);
    assert_eq!(i32::from(kept.size(0).width), 20);
    for side in [21., 22., 23., 24.] {
        assert_eq!(i32::from(show(&mut second, side).size(0).width), side as i32);
    }
    assert!(std::sync::Arc::ptr_eq(&kept, &show(&mut first, 20.)));
}

#[test]
fn the_flat_glass_coat_goes_under_the_path_border() {
    use super::super::super as host;
    use loom_render::drawing::{Cap, Command as SceneCommand, GlassStyle, Join, Scene, Step, Stroke};

    let frame = Frame { x: 2., y: 2., width: 40., height: 28. };
    let stroke = Stroke {
        width: 1., color: [0., 0., 0., 0.25], dash: TableRange::default(), phase: 0.,
        trim: None, cap: Cap::Butt, join: Join::Miter,
    };
    let path = |fill, stroke| SceneCommand {
        element: 0, instance: 0,
        step: Step::Path { path: 0, frame, fits: true, fill, even_odd: false, stroke },
    };
    let mut scene = Scene::default();
    scene.paths.push("M0 0 H40 V22 H25 L20 28 L15 22 H0 Z".into());
    scene.commands.extend([path(None, Some(stroke)), path(Some([0.9, 0.9, 0.9, 0.97]), None)]);
    let glass = GlassStyle {
        lens: true, baked: false, dark: false, follows_system: true, radius: None,
        tint: None, strength: 0.3, border: false, shadow: false, force_blur: false,
        custom_tint: false, clip: false, clear: false,
        outline_blur: None, lens_depth: None, elevation: None, flatten: None, clarity: None,
    };
    scene.glass.push((TableRange { start: 1, count: 1 }, glass));

    let mut local = host::Stage::default();
    host::swap(&mut local);
    host::begin(rect(0., 0., 48., 36.), 1.);
    let result = scene_batch::page(
        &mut Batch::new(DisplayList::default(), false),
        RuntimeFrame { display: &Display::default(), resources: &() },
        &scene,
        Affine::IDENTITY,
        1.,
    );
    let drawn = host::end();
    host::swap(&mut local);
    result.unwrap();

    let stroked: Vec<_> = drawn.items().iter().filter_map(|item| match &item.shape {
        Shape::Path(outline, _) => Some(matches!(outline.contours.style, host::PathStyleKey::Stroke { .. })),
        _ => None,
    }).collect();
    assert_eq!(stroked, [false, true]);
}
