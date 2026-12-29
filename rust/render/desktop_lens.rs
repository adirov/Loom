use super::super::exit_groups::Lens;
use super::{Affine, Batch, Canvas, Frame, GlassStyle, Painter, Step, stage};
use crate::desktop::{glass, window};

fn without_noise(scale: f64) -> f64 {
    if (scale - 1.).abs() < 1e-6 { 1. } else { scale }
}

impl Painter<'_> {
    pub(super) fn glass_is_active(&self) -> bool {
        self.scene.window_active().unwrap_or_else(window::is_key_window)
    }

    pub(super) fn lens_zoom(&self, batch: &Batch<'_>, canvas: Canvas) -> Option<f64> {
        let zoom = if (canvas.t.a - 1.).abs() < 1e-6 {
            1.
        } else {
            canvas.t.a
        };
        let is_drawn = self.scene.allows_lenses()
            && !canvas.flat
            && canvas.t.straight()
            && (canvas.t.a - canvas.t.d).abs() < 1e-6
            && zoom > 1e-3
            && self.has_glass(batch);
        is_drawn.then_some(zoom)
    }

    pub(super) fn has_glass(&self, batch: &Batch<'_>) -> bool {
        batch.effects
            && glass::loom_glass_supported()
            && !super::flat_glass_requested()
    }

    pub(super) fn lens(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        range: std::ops::Range<usize>,
        style: GlassStyle,
    ) -> bool {
        let element = self.scene.commands[range.start].element;
        let press = self.scene.tab_parts.press.filter(|press| press.element == element);
        let [across, down] = press.map_or([1.; 2], |press| press.stretch);
        let least = (canvas.t.a / across).min(canvas.t.d / down);
        let even = Canvas { t: Affine { a: least, d: least, ..canvas.t }, ..canvas };
        let Some(zoom) = self.lens_zoom(batch, even).filter(|_| style.lens) else {
            return false;
        };
        let Some((mut lens, screen)) = self.single_lens(canvas.t, canvas.alpha, zoom, range, style) else {
            return false;
        };
        if let Some(press) = press {
            lens.radius *= (across * down).sqrt();
            lens.stretch = [lens.stretch[0] / across, lens.stretch[1] / down].map(without_noise);
            lens.press = press.glow;
        }
        let head = glass::LensHead {
            flags: glass::lens_flags(
                lens.style.dark,
                lens.style.clear,
                lens.style.clip && lens.path.is_some(),
                lens.active,
            ),
            tint: lens.tint.map(|c| c.map(f64::to_bits)),
            viewport: [lens.viewport.width.to_bits(), lens.viewport.height.to_bits()],
            scale: lens.scale.to_bits(),
            zoom: lens.zoom.to_bits(),
            alpha: lens.alpha.to_bits(),
            spacing: None,
            optics: lens.style.optics(),
        };
        let boxes = [glass::LensBox {
            frame: [lens.frame.x, lens.frame.y, lens.frame.width, lens.frame.height]
                .map(f64::to_bits),
            radius: lens.radius.to_bits(),
            stretch: lens.stretch.map(f64::to_bits),
        }];
        let paths = [lens.path.as_deref()];
        let kept = if lens.press.is_none() {
            let Some(resolved) = glass::resolve_lens(head, &boxes, &paths, || lens.program(1.)) else {
                return false;
            };
            Some(resolved)
        } else {
            None
        };
        let clips = style.clip && lens.path.is_none();
        if clips {
            super::host::loom_clip_push(
                screen.x as f32,
                screen.y as f32,
                screen.width as f32,
                screen.height as f32,
            );
        }
        let capture = batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty();
        let start = capture.then(|| stage(|s| s.frame.items.len()));
        let is_drawn = match kept {
            Some(resolved) => {
                super::host::glass(resolved);
                true
            }
            None => lens.program(1.).is_some_and(|bytes| glass::loom_glass(bytes.as_slice().into())),
        };
        if let Some(index) = start
            && let Some(effect) = stage(|s| s.frame.items[index..].iter().find_map(|item| match &item.shape {
                super::host::Shape::Glass(glass) => Some(glass.effect.clone()),
                _ => None,
            }))
        {
            batch.lenses.push((effect, std::rc::Rc::new(lens)));
        }
        if clips {
            super::host::loom_clip_pop();
        }
        is_drawn
    }

    pub(super) fn single_lens(
        &self,
        t: Affine,
        alpha: f64,
        zoom: f64,
        range: std::ops::Range<usize>,
        style: GlassStyle,
    ) -> Option<(Lens, Frame)> {
        let (size, _) = self.frame.display.surface()?;
        let (bounds, radius, path) = self.scene.commands.get(range.clone())?
            .iter()
            .enumerate()
            .find_map(|(index, command)| match command.step {
                Step::Fill { shell, .. } => Some((shell.frame, style.radius.unwrap_or(shell.radii[0]), None)),
                Step::Path { frame, path, .. } => Some((
                    self.anchors.frame(range.start + index, frame),
                    0.,
                    Some(self.scene.paths.get(path as usize)?.text()?),
                )),
                _ => None,
            })?;
        let screen = t.bounds(bounds);
        let unzoomed = if zoom == 1. {
            t
        } else {
            t.then(super::scaled(1. / zoom))
        };
        let frame = unzoomed.bounds(bounds);
        let viewport = Frame {
            width: size.width,
            height: size.height,
            ..Default::default()
        };
        let scale = stage(|s| f64::from(s.scale));
        let tint = if style.clear {
            style.tint
        } else {
            self.scene.glass_tint(style)
        };
        let lens = Lens {
            style,
            tint,
            frame,
            radius,
            stretch: [unzoomed.a, unzoomed.d].map(without_noise),
            viewport,
            scale,
            zoom,
            active: self.glass_is_active(),
            alpha,
            path: path.cloned(),
            union: None,
            press: None,
        };
        Some((lens, screen))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::{Presenter, Shape, Surface, desktop_page::DesktopMeasurer};
    use crate::desktop::{glass, media::tests::exclusive};
    use loom_render::{
        bindings::{PageResources, Prepared},
        list::Trust,
        runtime::{Grid, Page, PageSurface, Scroll, Size},
    };
    use std::rc::Rc;

    #[test]
    fn lenses_prefer_the_glass_option_to_the_environment() {
        let mut args = std::env::args_os();
        if let Some(mode) = args.find(|arg| arg == "--glass").and_then(|_| args.next()) {
            glass::set_window_effects(true);
            let input = RuntimeFrame { display: &Default::default(), resources: &Empty };
            let mut scene = Scene::default();
            for reduced in [false, true] {
                scene.set_reduced_transparency(reduced);
                let (painter, canvas) = super::Painter::new(input, &scene, Affine::IDENTITY, 1.).unwrap();
                let batch = Batch::new(DisplayList::default(), true);
                assert_eq!(painter.lens_zoom(&batch, canvas).is_some(), !reduced && mode == "gpui");
                assert_eq!(painter.has_glass(&batch), mode == "gpui");
            }
            return;
        }
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!("{module}::lenses_prefer_the_glass_option_to_the_environment");
        for (option, environment) in [("gpui", Some("flat")), ("flat", Some("gpui")), ("flat", None)] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", &name, "--", "--glass", option]).env_remove("LOOM_GLASS");
            if let Some(value) = environment {
                child.env("LOOM_GLASS", value);
            }
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut child, windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
            assert!(child.status().unwrap().success(), "{option} {environment:?}");
        }
    }

    #[test]
    fn static_glass_and_glass_group_build_their_lens_programs_once_across_scrolled_frames() {
        let _guard = exclusive();
        glass::reset();
        let hex = concat!(
            "4c4f4f4d06000700072334413930443908696e66696e697479086d6174657269616c0672616469757305676c61737303746f70",
            "0102030400000001010200000b110003110005010b0003640d000502001000022700062803000302030403060308030a030c03",
            "0e03100312031403160318031a031c031e03200322032403260328032a032c032e03300332033403360338033a033c033e0340",
            "0342034403460348034a034c034e28010001000000010100030001010c00020d0005020f00050201020200030b0003580d0005",
            "02570008000505032c00050000000200030a0003a0010b000358570008000505032c000200030a0003a0010b00035857000800",
            "0505032c0001000201000310c7000318020607000003030003180d0005020f00050203040508020001020005060203090a0000",
            "070000",
        );
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let mut surface = PageSurface {
            viewport: Size { width: 390., height: 700. },
            ..Default::default()
        };
        let mut screen = Surface { width: 390., height: 700., scale: 1., effects: true };
        let mut host = DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        page.set_scene_only(true);
        let scroll = {
            let s = page.snapshot().unwrap();
            (0..s.session.instances().len())
                .find(|&i| {
                    s.layout
                        .element(i)
                        .is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll)
                })
                .unwrap() as u32
        };
        let resources = PageResources::default();
        let mut presenter = Presenter::default();
        let mut draw = |page: &mut Page<'_>, surface: PageSurface, screen: Surface, distance: f64| {
            let snapshot = page
                .step(&[], &[Scroll { instance: scroll, distance }], surface, &mut host)
                .unwrap();
            let scene = resources.scene(&snapshot, Prepared::default());
            presenter.update(screen, scene.revision(), scene.frame()).unwrap();
            presenter
                .scene
                .as_ref()
                .unwrap()
                .items()
                .iter()
                .filter_map(|item| match &item.shape {
                    Shape::Glass(glass) => Some(Rc::clone(&glass.effect)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let first = draw(&mut page, surface, screen, 0.);
        assert_eq!(first.len(), 2);
        assert_eq!(glass::cached_lens_totals(), (2, 2));

        for _ in 0..10 {
            let next = draw(&mut page, surface, screen, 6.);
            assert_eq!(next.len(), 2);
            assert!(first.iter().zip(&next).all(|(a, b)| Rc::ptr_eq(a, b)));
        }
        assert_eq!(glass::cached_lens_totals(), (2, 2));

        surface.dark = true;
        let dark = draw(&mut page, surface, screen, 6.);
        assert_eq!(dark.len(), 2);
        assert_eq!(glass::cached_lens_totals().1, 4);

        surface.viewport.width = 360.;
        screen.width = 360.;
        let narrower = draw(&mut page, surface, screen, 6.);
        assert_eq!(narrower.len(), 2);
        assert_eq!(glass::cached_lens_totals().1, 6);

        surface.grid = Grid { backing: 2., ..Grid::default() };
        screen.scale = 2.;
        let dense = draw(&mut page, surface, screen, 6.);
        assert_eq!(dense.len(), 2);
        assert_eq!(glass::cached_lens_totals().1, 8);
        surface.inactive = true;
        let dimmed = draw(&mut page, surface, screen, 0.);
        assert_eq!(dimmed.len(), 2);
        assert!(dense.iter().zip(&dimmed).all(|(a, b)| !Rc::ptr_eq(a, b)));
        surface.inactive = false;
        let restored = draw(&mut page, surface, screen, 0.);
        assert_eq!(restored.len(), 2);
        assert!(dense.iter().zip(&restored).all(|(a, b)| Rc::ptr_eq(a, b)));

        glass::reset();
        assert_eq!(glass::cached_lens_totals(), (0, 0));

        let snapshot = page.snapshot().unwrap();
        let mut both = super::super::Scene::default();
        let shell = super::super::Shell {
            frame: super::Frame { x: 12., y: 12., width: 80., height: 44. },
            radii: [22.; 4],
            smooth: false,
        };
        let style = super::GlassStyle {
            lens: true,
            baked: false,
            dark: false,
            follows_system: true,
            radius: Some(22.),
            tint: None,
            strength: 0.3,
            border: true,
            shadow: true,
            force_blur: false,
            custom_tint: false,
            clip: false,
            clear: false,
            outline_blur: None,
            lens_depth: None,
            elevation: None,
            flatten: None,
            clarity: None,
        };
        for (index, clip) in [false, true].into_iter().enumerate() {
            both.commands.push(super::super::drawing::Command {
                element: index as u32,
                instance: index as u32,
                step: super::Step::Fill { shell, color: [1.; 4] },
            });
            both.glass.push((
                super::super::TableRange { start: index as u32, count: 1 },
                super::GlassStyle { clip, ..style },
            ));
        }
        let input = super::super::RuntimeFrame { display: snapshot.display, resources: &() };
        let mut local = super::super::host::Stage::default();
        super::super::host::swap(&mut local);
        for _ in 0..2 {
            super::super::host::begin(super::super::host::rect(0., 0., 390., 700.), 1.);
            super::super::page(
                &mut super::super::Batch::new(super::super::DisplayList::default(), true),
                input,
                &both,
                super::Affine::IDENTITY,
                1.,
            )
            .unwrap();
            let drawn = super::super::host::end();
            let glasses: Vec<_> = drawn
                .items()
                .iter()
                .filter_map(|item| match &item.shape {
                    Shape::Glass(glass) => Some(Rc::clone(&glass.effect)),
                    _ => None,
                })
                .collect();
            assert_eq!(glasses.len(), 2);
            assert!(Rc::ptr_eq(&glasses[0], &glasses[1]));
        }
        super::super::host::swap(&mut local);
        assert_eq!(glass::cached_lens_totals(), (1, 1));
        glass::reset();
    }

    use super::super::{Affine, Batch, DisplayList, Frame, GlassStyle, RuntimeFrame, Scene, Step, TableRange, host, page};
    use gpui::{EffectBinding, EffectStep};
    use loom_render::{drawing::{Command as SceneCommand, Shell}, runtime::{Bindings, PageLayout}};

    struct Empty;
    impl Bindings for Empty {}

    pub(in super::super) struct LayoutRef<'a>(pub(in super::super) &'a PageLayout);
    impl Bindings for LayoutRef<'_> {
        fn layout(&self) -> Option<&PageLayout> { Some(self.0) }
    }

    pub(in super::super) fn with_page<R>(hex: &str, width: f64, height: f64, f: impl FnOnce(&mut Page) -> Option<R>) -> Option<R> {
        let trimmed = hex.trim();
        let data: Option<Vec<u8>> = (0..trimmed.len()).step_by(2).map(|i| u8::from_str_radix(trimmed.get(i..i + 2)?, 16).ok()).collect();
        let mut measure = super::super::super::DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width, height }, now: 0., ..PageSurface::default() };
        f(&mut Page::open_bytes(&data?, Trust::App, &[], &[], surface, &mut measure).ok()?)
    }

    pub(in super::super) fn plain_glass(radius: Option<f64>) -> GlassStyle {
        GlassStyle {
            lens: true, baked: false, dark: false, follows_system: true, radius, tint: None,
            strength: 0.3, border: true, shadow: true, force_blur: false, custom_tint: false, clip: false, clear: false,
            outline_blur: None, lens_depth: None, elevation: None, flatten: None, clarity: None,
        }
    }

    pub(in super::super) fn glass_uniforms(shape: &host::Shape) -> Option<Vec<f32>> {
        let host::Shape::Glass(glass) = shape else { return None };
        glass.effect.steps.iter().find_map(|step| match step {
            EffectStep::Draw { fragment: "glass_frag", bindings, .. } => match bindings.get(2) {
                Some(EffectBinding::Uniform(values)) => Some(values.to_vec()),
                _ => None,
            },
            _ => None,
        })
    }

    #[test]
    fn a_pressed_tab_bar_grows_its_corners_and_other_pressed_glass_stretches() {
        use loom_render::drawing::TabPress;
        let _guard = exclusive();
        glass::reset();
        let frame = Frame { x: 40., y: 31., width: 176., height: 66. };
        let drawn = |frame: Frame, radius: f64, t: Affine, stretch: Option<[f64; 2]>| {
            with_page(include_str!("../runtime/tests/fixtures/tab-group.txt"), 256., 128., |doc| {
                let snapshot = doc.snapshot().ok()?;
                let mut scene = Scene::default();
                scene.commands.push(SceneCommand {
                    element: 0, instance: 0,
                    step: Step::Fill { shell: Shell { frame, radii: [radius; 4], smooth: false }, color: [1.; 4] },
                });
                scene.glass.push((TableRange { start: 0, count: 1 }, plain_glass(Some(radius))));
                scene.tab_parts.press = stretch.map(|stretch| TabPress { element: 0, stretch, radius, glow: None });
                let mut local = host::Stage::default();
                host::swap(&mut local);
                host::begin(host::rect(0., 0., 256., 128.), 1.);
                let mut batch = Batch::new(DisplayList::default(), true);
                let result = page(&mut batch, RuntimeFrame { display: snapshot.display, resources: &Empty }, &scene, t, 1.);
                let built = host::end();
                host::swap(&mut local);
                result.ok()?;
                built.items().iter().find_map(|item| glass_uniforms(&item.shape))
            })
        };
        let press = [1.02, 0.97];
        let t = Affine { a: press[0], d: press[1], ..Affine::IDENTITY };
        let grown = drawn(t.bounds(frame), 16. * (press[0] * press[1]).sqrt(), Affine::IDENTITY, None).unwrap();
        assert_eq!(drawn(frame, 16., t, Some(press)).unwrap(), grown);
        let stretched = drawn(frame, 16., t, None).unwrap();
        assert_ne!(stretched, grown);
        let both = Affine { d: t.d * 1.03, ..t };
        assert!(drawn(frame, 16., both, Some(press)).is_some());
        glass::reset();
    }

    #[cfg(feature = "capture")]
    pub(in super::super) fn capture_once(tag: &str, draw: extern "C" fn(f32, f32, f32, f64)) {
        extern "C" fn no_mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn no_scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
        extern "C" fn no_key(_: u32, _: u32, _: u32) {}
        extern "C" fn stop_now(_: u32) -> bool { false }
        let _guard = exclusive();
        let file = std::env::temp_dir().join(format!("loom-{tag}-{}.png", std::process::id()));
        let path = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
        assert!(crate::desktop::window::loom_host_capture(path.as_c_str().into(), 256., 128., 1., draw, no_mouse, no_scroll, no_key, stop_now));
        std::fs::remove_file(file).unwrap();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn capture_draws_single_lens_with_key_window_refraction_and_rim() {
        use std::cell::RefCell;
        thread_local! { static CHECKED: RefCell<Vec<Option<(f32, bool, Rc<gpui::BackdropEffect>, (usize, usize))>>> = RefCell::default(); }
        fn draw_panel() -> Option<(f32, bool, Rc<gpui::BackdropEffect>, (usize, usize))> {
            with_page(include_str!("../runtime/tests/fixtures/tab-group.txt"), 256., 128., |doc| {
                let snapshot = doc.snapshot().ok()?;
                let mut scene = Scene::default();
                scene.commands.push(SceneCommand {
                    element: 0, instance: 0,
                    step: Step::Fill { shell: Shell { frame: Frame { x: 40., y: 31., width: 176., height: 66. }, radii: [16.; 4], smooth: false }, color: [1.; 4] },
                });
                scene.glass.push((TableRange { start: 0, count: 1 }, plain_glass(Some(16.))));
                let mut batch = Batch::new(DisplayList::default(), true);
                page(&mut batch, RuntimeFrame { display: snapshot.display, resources: &Empty }, &scene, Affine::IDENTITY, 1.).ok()?;
                super::stage(|s| {
                    let shape = &s.frame.items.last()?.shape;
                    let host::Shape::Glass(glass) = shape else { return None };
                    let refraction = *glass_uniforms(shape)?.get(6)?;
                    let has_rim = glass.effect.steps.iter().any(|step| matches!(step, EffectStep::Draw { fragment: "rim_frag", .. }));
                    Some((refraction, has_rim, Rc::clone(&glass.effect), glass::cached_lens_totals()))
                })
            })
        }
        extern "C" fn draw(_: f32, _: f32, _: f32, _: f64) {
            CHECKED.with_borrow_mut(|c| c.push(draw_panel()));
        }
        let background = {
            let _guard = exclusive();
            glass::reset();
            let mut local = host::Stage::default();
            host::swap(&mut local);
            host::begin(host::rect(0., 0., 256., 128.), 1.);
            let out = draw_panel().unwrap();
            let _ = host::end();
            host::swap(&mut local);
            out
        };
        assert!(background.0 < 1. && !background.1 && background.3 == (1, 1), "{:?}", (background.0, background.1, background.3));
        capture_once("lens-key", draw);
        let seen = CHECKED.take();
        assert!(!seen.is_empty());
        assert!(seen.iter().all(|entry| matches!(entry, Some((r, true, eff, totals)) if *r > 10. && !Rc::ptr_eq(eff, &background.2) && *totals == (2, 2))));
        glass::reset();
    }
}
