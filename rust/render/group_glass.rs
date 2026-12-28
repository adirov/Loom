use super::super::exit_groups::{Lens, Pane, Union};
use super::{Affine, Batch, Canvas, Effect, Frame, GlassStyle, PageLayout, Painter, Step, placed, scaled, stage};
use crate::desktop::glass;
use loom_render::scene_lens::{Panel, group_program};
use std::{collections::HashSet, rc::Rc};

fn is_blocked(layout: Option<&PageLayout>, element: u32, blocked: &HashSet<u32>) -> bool {
    if blocked.is_empty() {
        return false;
    }
    if blocked.contains(&element) {
        return true;
    }
    let Some(layout) = layout else { return false };
    let nodes = &layout.layout.tree.nodes;
    let mut current = nodes.get(element as usize).map_or(u32::MAX, |n| n.parent);
    for _ in 0..nodes.len() {
        if blocked.contains(&current) {
            return true;
        }
        let Some(node) = nodes.get(current as usize) else { return false };
        current = node.parent;
    }
    false
}

impl Painter<'_> {
    pub(super) fn group_glass(&mut self, batch: &mut Batch<'_>, canvas: Canvas, at: usize) {
        if self.scene.glass_groups.is_empty() || self.joined.binary_search(&at).is_ok() {
            return;
        }
        let mut index = self.scene.glass_groups.partition_point(|(r, _)| (r.start as usize) < at);
        while self.scene.glass_groups.get(index).is_some_and(|(r, _)| r.start as usize == at) {
            self.group_glass_at(batch, canvas, at, index);
            index += 1;
        }
    }

    fn group_glass_at(&mut self, batch: &mut Batch<'_>, canvas: Canvas, at: usize, index: usize) {
        let (range, spacing) = self.scene.glass_groups[index];
        let Some(limit) = at.checked_add(range.count as usize).filter(|&last| last <= self.scene.commands.len()) else {
            return;
        };
        let blurs = || {
            let from = self.scene.glass.partition_point(|(r, _)| (r.start as usize) < at);
            self.scene.glass[from..].iter().take_while(|(r, _)| (r.start as usize) < limit).any(|(_, s)| s.outline_blur.is_some())
        };
        if spacing < 0. || (spacing == 0. && !blurs()) {
            return;
        }
        let Some(zoom) = self.lens_zoom(batch, canvas) else { return };
        let Some((size, _)) = self.frame.display.surface() else { return };
        let place = if zoom == 1. { canvas.t } else { canvas.t.then(scaled(1. / zoom)) };
        let full = |t: Affine| if zoom == 1. { t } else { t.then(scaled(zoom)) };
        let mut count = 0usize;
        let mut panels = std::array::from_fn::<_, 16, _>(|_| Panel { frame: Frame::default(), radius: 0., path: None });
        let mut boxes = [glass::LensBox { frame: [0; 4], radius: 0, stretch: [0; 2] }; 16];
        let mut paths = [None; 16];
        let mut members = Vec::new();
        let (mut transforms, mut blocked, mut common, mut nested, mut cursor) = (Vec::<(usize, Affine)>::new(), HashSet::new(), None, index + 1, at);
        while cursor < limit {
            while transforms.last().is_some_and(|(last, _)| *last <= cursor) {
                transforms.pop();
            }
            while self.scene.glass_groups.get(nested).is_some_and(|(r, _)| (r.start as usize) < cursor) {
                nested += 1;
            }
            if let Some(&(sub, _)) = self.scene.glass_groups.get(nested).filter(|(r, _)| r.start as usize == cursor) {
                let Some(end) = cursor.checked_add(sub.count as usize).filter(|&end| end <= limit) else {
                    return;
                };
                nested += 1;
                if sub.count > 0 {
                    cursor = end;
                }
                continue;
            }
            let t = transforms.last().map_or(place, |v| v.1);
            let Some(command) = self.scene.commands.get(cursor) else { return };
            if is_blocked(self.layout, command.element, &blocked) {
                if let Step::Group { end, .. } = command.step {
                    if end as usize <= cursor || end as usize > limit {
                        return;
                    }
                    cursor = end as usize;
                } else {
                    cursor += 1;
                }
                continue;
            }
            if let Step::Group { effect: Effect::Transform(transform), end } = command.step {
                if end as usize <= cursor || end as usize > limit {
                    return;
                }
                transforms.push((end as usize, placed(transform).then(t)));
                cursor += 1;
                continue;
            }
            let Ok(i) = self.scene.glass.binary_search_by_key(&(cursor as u32), |(r, _)| r.start) else {
                if matches!(command.step, Step::Group { .. }) {
                    return;
                }
                if matches!(
                    command.step,
                    Step::Fill { .. } | Step::Shade { .. } | Step::Shadow { .. }
                        | Step::Path { fill: Some(_), .. } | Step::Path { stroke: Some(_), .. }
                ) {
                    if self.layout.is_none() {
                        return;
                    }
                    blocked.insert(command.element);
                }
                cursor += 1;
                continue;
            };
            let (range, style) = self.scene.glass[i];
            let Some(last) = (range.count > 0).then(|| cursor.checked_add(range.count as usize)).flatten().filter(|&v| v <= limit) else {
                return;
            };
            let Some(segmented) = self.is_glass_segment(last, command.element, canvas.alpha) else { return };
            if !style.lens || style.baked || style.clip || segmented || !t.straight() || (t.a - t.d).abs() >= 1e-6 || t.a <= 0. {
                let Some(layout) = self.layout else { return };
                if !layout.layout.tree.children(command.element).is_empty() {
                    blocked.insert(command.element);
                }
                cursor = last;
                continue;
            }
            if count >= panels.len() {
                break;
            }
            let Some(slice) = self.scene.commands.get(cursor..last) else { return };
            let Some(panel) = slice.iter().enumerate().find_map(|(offset, c)| match c.step {
                Step::Fill { shell, .. } => Some(Panel {
                    frame: t.bounds(shell.frame),
                    radius: style.radius.unwrap_or(shell.radii[0]) * t.magnitude(),
                    path: None,
                }),
                Step::Path { frame, path, .. } => Some(Panel {
                    frame: t.bounds(self.anchors.frame(cursor + offset, frame)),
                    radius: 0.,
                    path: Some(self.scene.paths.get(path as usize)?.text()?.as_ref()),
                }),
                _ => None,
            }) else {
                return;
            };
            boxes[count] = glass::LensBox {
                frame: [panel.frame.x, panel.frame.y, panel.frame.width, panel.frame.height].map(f64::to_bits),
                radius: panel.radius.to_bits(),
                stretch: [0; 2],
            };
            paths[count] = panel.path;
            panels[count] = panel;
            members.push((cursor..last, t, style));
            count += 1;
            common = Some(common.map_or(style, |first: GlassStyle| first.shared(style)));
            cursor = last;
        }
        let Some(style) = common else { return };
        let resolved = if count == 1 {
            let (range, t, own) = &members[0];
            let full = full(*t);
            let Some((lens, _)) = self.single_lens(full, canvas.alpha, full.a, range.clone(), *own) else { return };
            let head = glass::LensHead {
                flags: glass::lens_flags(lens.style.dark, lens.style.clear, lens.style.clip && lens.path.is_some(), lens.active),
                tint: lens.tint.map(|c| c.map(f64::to_bits)),
                viewport: [lens.viewport.width.to_bits(), lens.viewport.height.to_bits()],
                scale: lens.scale.to_bits(),
                zoom: lens.zoom.to_bits(),
                alpha: lens.alpha.to_bits(),
                spacing: None,
                optics: lens.style.optics(),
            };
            let single = [glass::LensBox {
                frame: [lens.frame.x, lens.frame.y, lens.frame.width, lens.frame.height].map(f64::to_bits),
                radius: lens.radius.to_bits(),
                stretch: lens.stretch.map(f64::to_bits),
            }];
            glass::resolve_lens(head, &single, &[lens.path.as_deref()], || lens.program(1.))
        } else {
            let tint = if style.clear { style.tint } else { self.scene.glass_tint(style) };
            let viewport = Frame { width: size.width, height: size.height, ..Default::default() };
            let scale = stage(|s| f64::from(s.scale));
            let active = self.glass_is_active();
            let head = glass::LensHead {
                flags: glass::lens_flags(style.dark, style.clear, false, active),
                tint: tint.map(|c| c.map(f64::to_bits)),
                viewport: [viewport.width.to_bits(), viewport.height.to_bits()],
                scale: scale.to_bits(),
                zoom: zoom.to_bits(),
                alpha: canvas.alpha.to_bits(),
                spacing: Some(spacing.to_bits()),
                optics: style.optics(),
            };
            glass::resolve_lens(head, &boxes[..count], &paths[..count], || {
                group_program(style, tint, &panels[..count], spacing, viewport, scale, zoom, active, canvas.alpha)
            })
        };
        let Some(resolved) = resolved else { return };
        let effect = resolved.effect.clone();
        let slot = stage(|s| s.frame.items.len());
        super::host::glass(resolved);
        if batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty() {
            let lenses: Vec<_> = members.iter().filter_map(|(range, t, own)| {
                let full = full(*t);
                Some((range, self.single_lens(full, canvas.alpha, full.a, range.clone(), *own)?.0))
            }).collect();
            let is_drawn = stage(|s| s.frame.items.len()) > slot && lenses.len() == count;
            let union = is_drawn.then(|| {
                let panes = lenses.iter().zip(&panels).map(|((range, lens), panel)| Pane {
                    commands: (*range).clone(), frame: panel.frame, radius: panel.radius, path: lens.path.clone(),
                });
                Rc::new(Union { start: at, spacing, style, panes: panes.collect() })
            });
            if union.is_some() {
                let zoom = if count == 1 { lenses[0].1.zoom } else { zoom };
                batch.lenses.push((effect, Rc::new(Lens { zoom, union: union.clone(), ..lenses[0].1.clone() })));
            }
            batch.joined.extend(lenses.into_iter().map(|(range, lens)| (range.start, Rc::new(lens), union.clone())));
        }
        self.joined.retain(|&pos| pos >= at);
        self.joined.extend(members.into_iter().map(|(range, _, _)| range.start));
        self.joined.sort_unstable();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Affine, Batch, DisplayList, Effect, Frame, GlassStyle, Kind, PageLayout, RuntimeFrame, Scene, Step, TableRange,
        desktop_lens::tests::{LayoutRef, glass_uniforms, plain_glass, with_page}, host, page, scaled,
    };
    use gpui::{EffectBinding, EffectStep};
    use loom_render::drawing::{Command as SceneCommand, Shell};

    const GROUP_SEGMENTS: &str = "4c4f4f4d09000400034f6e650354776f02786c000000000000031a000541000602050105021e000300050405030a0003c0020b0003580001000201000308c700033001000200020a000380040b000380020101020000070000";
    const GROUP_EXIT: &str = "4c4f4f4d060007000473686f7704636c6970086d6174657269616c0672616469757305676c6173730e7c666164652f312f6c696e656172020302030402030400010102000101010000060200030a000380010b00038001570008000205050340000200040a000380010b000380015700080105050340330005060013000001010f0001260100010201000201000308c70003300200030200020a000380040b000380020104050000070000";
    const GROUP_SWAP: &str = "4c4f4f4d06000a0004706167650723313532383442086d6174657269616c067261646975730474696e740974696e74416c70686105676c61737307233139363646320d7075736846726f6d52696768740204030405060203040001010300000103010000030006050009110003110005020a000380010b000380010013000001000200030a000380010b000380015700080005070340050804666666666666e63f000200030a000380010b0003800157000801050703400001000201000308c700033002020313000001040f00012601000201050200030a0003c0020b0003a0019500050901060200020a000380040b000380020107080000070000";

    fn fill_cmd(element: u32, instance: u32, x: f64, width: f64, color: [f64; 4]) -> SceneCommand {
        SceneCommand { element, instance, step: Step::Fill { shell: Shell { frame: Frame { x, y: 32., width, height: 64. }, radii: [width / 2.; 4], smooth: false }, color } }
    }

    fn has_tint(shape: &host::Shape) -> bool {
        let host::Shape::Glass(g) = shape else { panic!("expected glass") };
        g.effect.steps.iter().any(|s| matches!(s, EffectStep::Draw { fragment: "tint_frag", .. }))
    }

    fn glass_x(built: &host::Scene) -> f32 {
        built.items().iter().find_map(|i| match &i.shape { host::Shape::Glass(g) => Some(g.effect.bounds.origin.x.as_f32()), _ => None }).unwrap()
    }

    fn draw_scene<R>(layout: &PageLayout, scene: &Scene, t: Affine, f: impl FnOnce(&Batch<'_>, &host::Scene) -> R) -> R {
        with_page(include_str!("../runtime/tests/fixtures/tab-group.txt"), 256., 128., |doc| {
            let (snapshot, resources, mut local) = (doc.snapshot().ok()?, LayoutRef(layout), host::Stage::default());
            host::swap(&mut local);
            host::begin(host::rect(0., 0., 256., 128.), 1.);
            let mut batch = Batch::new(DisplayList::default(), true);
            page(&mut batch, RuntimeFrame { display: snapshot.display, resources: &resources }, scene, t, 1.).ok()?;
            let built = host::end();
            host::swap(&mut local);
            Some(f(&batch, &built))
        }).unwrap()
    }

    fn panel_scene(panels: &[(u32, f64, GlassStyle)]) -> Scene {
        let mut scene = Scene::default();
        for (i, &(el, x, style)) in panels.iter().enumerate() {
            scene.commands.push(fill_cmd(el, i as u32, x, 64., [1.; 4]));
            scene.glass.push((TableRange { start: i as u32, count: 1 }, style));
        }
        scene.glass_groups.push((TableRange { start: 0, count: panels.len() as u32 }, 24.));
        scene
    }

    fn zstacks(layout: &mut PageLayout, n: usize) -> Vec<u32> {
        (0..n).map(|_| layout.layout.tree.create_default(Kind::ZStack)).collect()
    }

    fn two_panel(left: GlassStyle, right: GlassStyle) -> (PageLayout, Scene) {
        let mut layout = PageLayout::default();
        let (root, e) = (layout.layout.tree.create_default(Kind::HStack), zstacks(&mut layout, 2));
        layout.layout.tree.set_children(root, &e);
        (layout, panel_scene(&[(e[0], 62., left), (e[1], 130., right)]))
    }

    #[test]
    fn glass_group_merges_tints_unzooms_keeps_clipped_subtrees_and_excludes_segments() {
        let _guard = crate::desktop::media::tests::exclusive();
        let (plain, tinted) = (plain_glass(Some(32.)), GlassStyle { tint: Some([0.1, 0.4, 0.95, 0.7]), ..plain_glass(Some(32.)) });
        for (left, right, expect_tint) in [(tinted, plain, true), (plain, tinted, false)] {
            let (layout, scene) = two_panel(left, right);
            draw_scene(&layout, &scene, Affine::IDENTITY, |_, merged| {
                assert_eq!((merged.items().len(), glass_uniforms(&merged.items()[0].shape).unwrap()[130], has_tint(&merged.items()[0].shape)), (1, 2., expect_tint));
            });
        }
        let (layout, scene) = two_panel(plain, plain);
        draw_scene(&layout, &scene, scaled(1.35), |_, zoomed| {
            let u = glass_uniforms(&zoomed.items()[0].shape).unwrap();
            assert!(zoomed.items().len() == 1 && (u[129] - 1.35).abs() < 1e-5 && (u[118] - 32.).abs() < 1e-5, "{:?}", (u[129], u[118]));
        });
        let clipped = GlassStyle { clip: true, ..plain };
        let (layout, scene) = two_panel(clipped, plain);
        draw_scene(&layout, &scene, Affine::IDENTITY, |_, ordered| {
            assert!(ordered.items().len() == 2 && glass_uniforms(&ordered.items()[0].shape).unwrap()[124] > glass_uniforms(&ordered.items()[1].shape).unwrap()[124]);
        });
        let mut layout = PageLayout::default();
        let (root, e) = (layout.layout.tree.create_default(Kind::HStack), zstacks(&mut layout, 3));
        layout.layout.tree.set_children(root, &[e[0], e[2]]);
        layout.layout.tree.set_children(e[0], &[e[1]]);
        draw_scene(&layout, &panel_scene(&[(e[0], 20., clipped), (e[1], 28., plain), (e[2], 130., plain)]), Affine::IDENTITY, |_, protected| {
            let centers: Vec<_> = protected.items().iter().map(|i| { let u = glass_uniforms(&i.shape).unwrap(); (u[124], u[130]) }).collect();
            assert_eq!(centers, [(162., 1.), (52., 1.), (60., 1.)]);
        });
        with_page(GROUP_SEGMENTS, 256., 128., |doc| {
            let snap = doc.snapshot().ok()?;
            draw_scene(snap.layout, snap.display.drawing()?, Affine::IDENTITY, |_, segs| {
                let host::Shape::Glass(g) = &segs.items()[0].shape else { panic!("expected glass") };
                assert!(segs.items().len() == 1 && g.effect.steps.iter().any(|s| matches!(s, EffectStep::Draw { fragment: "vibrant_frag", .. })));
            });
            Some(())
        }).unwrap();
        with_page(GROUP_EXIT, 256., 128., |doc| {
            let (snap, scene) = (doc.snapshot().ok()?, doc.snapshot().ok()?.display.drawing()?);
            assert_eq!(scene.exits.sources.len(), 1);
            draw_scene(snap.layout, scene, Affine::IDENTITY, |batch, _| {
                assert_eq!((batch.joined.len(), batch.lenses.len(), batch.sources.len()), (1, 2, 1));
                assert!((scene.exits.sources[0].start..scene.exits.sources[0].end).contains(&batch.joined[0].0));
            });
            Some(())
        }).unwrap();
    }

    #[test]
    fn a_changed_glass_option_builds_a_new_program_and_an_outline_blur_merges_a_group_without_spacing() {
        let _guard = crate::desktop::media::tests::exclusive();
        crate::desktop::glass::reset();
        let plain = plain_glass(Some(32.));
        let effects = |left, spacing| {
            let (layout, mut scene) = two_panel(left, plain);
            scene.glass_groups[0].1 = spacing;
            draw_scene(&layout, &scene, Affine::IDENTITY, |_, drawn| {
                drawn.items().iter().filter_map(|item| match &item.shape {
                    host::Shape::Glass(glass) => Some(std::rc::Rc::clone(&glass.effect)),
                    _ => None,
                }).collect::<Vec<_>>()
            })
        };
        let first = effects(plain, 24.);
        assert!(std::rc::Rc::ptr_eq(&first[0], &effects(plain, 24.)[0]));
        for (before, changed) in [
            GlassStyle { elevation: Some(1.), ..plain },
            GlassStyle { flatten: Some(0.5), ..plain },
            GlassStyle { flatten: Some(1.), ..plain },
            GlassStyle { clarity: Some(0.5), ..plain },
        ].into_iter().enumerate() {
            effects(changed, 24.);
            assert_eq!(crate::desktop::glass::cached_lens_totals().1, before + 2, "{:?}", changed.optics());
        }
        assert!(!std::rc::Rc::ptr_eq(&first[0], &effects(GlassStyle { flatten: Some(1.), ..plain }, 24.)[0]));
        assert_eq!(effects(plain, 0.).len(), 2);
        let merged = effects(GlassStyle { outline_blur: Some(0.), ..plain }, 0.);
        assert_eq!(merged.len(), 1);
        crate::desktop::glass::reset();
    }

    #[test]
    fn glass_group_excludes_background_member_and_survives_swap_transition() {
        use loom_render::runtime::{PageEvent, PageSurface, Size, SlotId, Snapshot, StateInput};
        let _guard = crate::desktop::media::tests::exclusive();
        let (plain, tinted) = (plain_glass(Some(32.)), GlassStyle { tint: Some([0.1, 0.4, 0.95, 0.7]), ..plain_glass(Some(32.)) });
        let mut layout = PageLayout::default();
        let (root, e) = (layout.layout.tree.create_default(Kind::HStack), zstacks(&mut layout, 3));
        layout.layout.tree.set_children(root, &[e[0], e[2]]);
        layout.layout.tree.set_children(e[0], &[e[1]]);
        let mut scene = Scene::default();
        scene.commands.extend([fill_cmd(e[0], 0, 20., 64., [0.9, 0.2, 0.2, 1.]), fill_cmd(e[0], 0, 20., 64., [1.; 4]), fill_cmd(e[1], 1, 28., 64., [1.; 4]), fill_cmd(e[2], 2, 130., 64., [1.; 4])]);
        scene.glass.extend([(TableRange { start: 1, count: 1 }, tinted), (TableRange { start: 2, count: 1 }, plain), (TableRange { start: 3, count: 1 }, plain)]);
        scene.glass_groups.push((TableRange { start: 0, count: 4 }, 24.));
        draw_scene(&layout, &scene, Affine::IDENTITY, |_, drawn| {
            let kinds: Vec<_> = drawn.items().iter().map(|i| match &i.shape {
                host::Shape::Glass(_) => (1, glass_uniforms(&i.shape).unwrap()[124] as i32),
                host::Shape::Quad(..) => (0, 0),
                _ => (-1, 0),
            }).collect();
            assert_eq!(kinds, [(1, 162), (0, 0), (1, 52), (1, 60)]);
        });
        with_page(GROUP_SWAP, 256., 128., |doc| {
            let (mut groups, mut measure) = (super::super::super::swap_groups::Groups::default(), super::super::super::DesktopMeasurer::new(1.));
            let mut surface = PageSurface { viewport: Size { width: 256., height: 128. }, now: 0., ..PageSurface::default() };
            let mut run = |snap: Snapshot<'_, '_>| {
                let (resources, mut local) = (LayoutRef(snap.layout), host::Stage::default());
                host::swap(&mut local);
                host::begin(host::rect(0., 0., 256., 128.), 1.);
                let mut batch = Batch::new(DisplayList::default(), true);
                batch.former = Some(&groups);
                page(&mut batch, RuntimeFrame { display: snap.display, resources: &resources }, snap.display.drawing().unwrap(), Affine::IDENTITY, 1.).unwrap();
                let built = host::end();
                host::swap(&mut local);
                groups.commit(built.frame.clone(), batch.swapped);
                built
            };
            let _ = run(doc.snapshot().ok()?);
            let _ = doc.step(&[PageEvent::Set(SlotId(0), StateInput::Int(1))], &[], surface, &mut measure).ok()?;
            surface.now = 0.1;
            let mid = doc.step(&[], &[], surface, &mut measure).ok()?;
            assert!(mid.display.drawing()?.swaps().iter().any(|s| s.motion.is_some()));
            let lenses: Vec<_> = run(mid).items().iter().filter_map(|i| glass_uniforms(&i.shape)).collect();
            assert_eq!((lenses.len(), lenses[0][130]), (1, 2.));
            surface.now = 1.0;
            let settled_x = glass_x(&run(doc.step(&[], &[], surface, &mut measure).ok()?));
            let _ = doc.step(&[PageEvent::Set(SlotId(0), StateInput::Int(0))], &[], surface, &mut measure).ok()?;
            surface.now = 1.1;
            let leaving = doc.step(&[], &[], surface, &mut measure).ok()?;
            assert!(leaving.display.drawing()?.swaps().iter().any(|s| s.motion.is_some()));
            let out = run(leaving);
            let out_lenses: Vec<_> = out.items().iter().filter_map(|i| glass_uniforms(&i.shape)).collect();
            assert_eq!((out_lenses.len(), out_lenses[0][130]), (1, 2.));
            assert!((glass_x(&out) - settled_x).abs() > 1. && out.items().iter().any(|i| matches!(i.shape, host::Shape::Quad(..))));
            Some(())
        }).unwrap();
    }

    #[test]
    fn glass_group_handles_fade_retry_nested_groups_and_seventeen_panels() {
        let _guard = crate::desktop::media::tests::exclusive();
        let (plain, tinted) = (plain_glass(Some(32.)), GlassStyle { tint: Some([0.1, 0.4, 0.95, 0.7]), ..plain_glass(Some(32.)) });
        let mut layout = PageLayout::default();
        let (root, e) = (layout.layout.tree.create_default(Kind::HStack), zstacks(&mut layout, 2));
        layout.layout.tree.set_children(root, &e);
        let mut scene = Scene::default();
        scene.commands.extend([SceneCommand { element: root, instance: 0, step: Step::Group { effect: Effect::Opacity(0.5), end: 3 } }, fill_cmd(e[0], 1, 62., 64., [1.; 4]), fill_cmd(e[1], 2, 130., 64., [1.; 4])]);
        scene.glass.extend([(TableRange { start: 1, count: 1 }, tinted), (TableRange { start: 2, count: 1 }, plain)]);
        scene.glass_groups.push((TableRange { start: 1, count: 2 }, 24.));
        draw_scene(&layout, &scene, Affine::IDENTITY, |_, faded| {
            let host::Shape::Glass(g) = &faded.items()[0].shape else { panic!("expected glass") };
            let alpha = g.effect.steps.iter().find_map(|s| match s {
                EffectStep::Draw { fragment: "mix_frag", bindings, .. } => match bindings.get(2) { Some(EffectBinding::Uniform(v)) => v.get(2).copied(), _ => None },
                _ => None,
            });
            assert_eq!((faded.items().len(), glass_uniforms(&faded.items()[0].shape).unwrap()[130], alpha), (1, 2., Some(0.5)));
        });
        let mut layout = PageLayout::default();
        let (outer, inner, elems) = (layout.layout.tree.create_default(Kind::HStack), layout.layout.tree.create_default(Kind::HStack), zstacks(&mut layout, 4));
        layout.layout.tree.set_children(outer, &[elems[0], inner, elems[3]]);
        layout.layout.tree.set_children(inner, &[elems[1], elems[2]]);
        let mut scene = Scene::default();
        for (i, (el, x, style)) in [(elems[0], 8., tinted), (elems[1], 72., plain), (elems[2], 136., plain), (elems[3], 200., plain)].into_iter().enumerate() {
            scene.commands.push(fill_cmd(el, i as u32, x, 48., [1.; 4]));
            scene.glass.push((TableRange { start: i as u32, count: 1 }, style));
        }
        scene.glass_groups.extend([(TableRange { start: 0, count: 4 }, 24.), (TableRange { start: 1, count: 2 }, 8.)]);
        draw_scene(&layout, &scene, Affine::IDENTITY, |_, nested| {
            let summary: Vec<_> = nested.items().iter().map(|i| (glass_uniforms(&i.shape).unwrap()[130], has_tint(&i.shape))).collect();
            assert_eq!(summary, [(2., true), (2., false)]);
        });
        let mut layout = PageLayout::default();
        let (root, elems) = (layout.layout.tree.create_default(Kind::HStack), zstacks(&mut layout, 17));
        layout.layout.tree.set_children(root, &elems);
        let mut scene = Scene::default();
        let small = plain_glass(Some(6.));
        for (i, &el) in elems.iter().enumerate() {
            scene.commands.push(fill_cmd(el, i as u32, 4. + i as f64 * 14., 12., [1.; 4]));
            scene.glass.push((TableRange { start: i as u32, count: 1 }, small));
        }
        scene.glass_groups.push((TableRange { start: 0, count: 17 }, 6.));
        draw_scene(&layout, &scene, Affine::IDENTITY, |_, capped| {
            let counts: Vec<_> = capped.items().iter().map(|i| glass_uniforms(&i.shape).unwrap()[130]).collect();
            assert_eq!(counts, [16., 1.]);
        });
    }
}
