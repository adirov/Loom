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

#[test]
fn fractional_picture_content_draws_through_a_turned_layer() {
    use super::super::super as host;
    use loom_render::drawing::{Command as SceneCommand, Effect, Op, Scene, Step};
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
    let uses_turn = |fractional: bool| {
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
                effect: Effect::Transform(loom_render::drawing::Affine::moved(0.41, 1.12)),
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
fn a_scene_between_pixels_is_drawn_where_it_stands() {
    use super::super::super as host;
    use loom_render::drawing::{self, Command as SceneCommand, Effect, Scene, Step};
    use loom_render::list::BoxShape;
    use loom_render::{Kind, runtime::PageLayout};
    struct Shown {
        layout: PageLayout,
        handle: u32,
    }
    impl loom_render::runtime::Bindings for Shown {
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
    let decoded = resources::DecodedPicture::rgba(2, 2, &[255; 16]).unwrap();
    let handle = decoded.handle().unwrap();
    let is_turned = |is_fractional: bool, down: f64| {
        let mut layout = PageLayout::default();
        let element = layout.layout.tree.create_default(Kind::Scene3D);
        let frame = Frame { x: 4., y: 4., width: 20., height: 20. };
        layout.layout.tree.nodes[element as usize].frame = frame;
        let mut style = layout.layout.tree.style(element).clone();
        style.set_flag(1 << 2, is_fractional);
        layout.layout.tree.set_style(element, style);
        let command = |step| SceneCommand { element, instance: 0, step };
        let mut scene = Scene::default();
        scene.commands.push(command(Step::Group {
            effect: Effect::Transform(drawing::Affine::moved(0., down)),
            end: 2,
        }));
        scene.commands.push(command(Step::Control { kind: Kind::Scene3D, frame }));
        let resources = Shown { layout, handle };
        let display = Display::default();
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 40., 40.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        let frame = RuntimeFrame { display: &display, resources: &resources };
        scene_batch::page(&mut batch, frame, &scene, Affine::IDENTITY, 1.).unwrap();
        let built = host::end();
        host::swap(&mut local);
        assert_eq!(built.items().len(), 1);
        built.items().iter().any(|item| matches!(item.shape, Shape::Turned(..)))
    };
    assert!(is_turned(true, 0.3));
    assert!(!is_turned(true, 1.));
    assert!(!is_turned(false, 0.3));
}
