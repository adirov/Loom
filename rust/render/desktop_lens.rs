use super::super::exit_groups::Lens;
use super::{Affine, Batch, Canvas, Frame, GlassStyle, Painter, Step, stage};
use crate::desktop::{glass, window};

impl Painter<'_> {
    pub(super) fn lens_zoom(&self, batch: &Batch<'_>, canvas: Canvas) -> Option<f64> {
        let zoom = if (canvas.t.a - 1.).abs() < 1e-6 {
            1.
        } else {
            canvas.t.a
        };
        let is_drawn = batch.effects
            && self.scene.allows_lenses()
            && !canvas.flat
            && canvas.t.straight()
            && (canvas.t.a - canvas.t.d).abs() < 1e-6
            && zoom > 1e-3
            && glass::loom_glass_supported()
            && std::env::var_os("LOOM_GLASS").is_none_or(|value| value != "flat");
        is_drawn.then_some(zoom)
    }

    pub(super) fn lens(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        range: std::ops::Range<usize>,
        style: GlassStyle,
    ) -> bool {
        let Some(zoom) = self.lens_zoom(batch, canvas).filter(|_| style.lens) else {
            return false;
        };
        let Some((lens, screen)) = self.single_lens(canvas.t, canvas.alpha, zoom, range, style) else {
            return false;
        };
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
        };
        let boxes = [glass::LensBox {
            frame: [lens.frame.x, lens.frame.y, lens.frame.width, lens.frame.height]
                .map(f64::to_bits),
            radius: lens.radius.to_bits(),
        }];
        let paths = [lens.path.as_deref()];
        let Some(resolved) = glass::resolve_lens(head, &boxes, &paths, || lens.program(1.)) else {
            return false;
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
        super::host::glass(resolved);
        if let Some(index) = start
            && stage(|s| s.frame.items.len()) > index
        {
            batch.lenses.push((index, std::rc::Rc::new(lens)));
        }
        if clips {
            super::host::loom_clip_pop();
        }
        true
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
                Step::Fill { shell, .. } => Some((shell.frame, shell.radii[0], None)),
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
            viewport,
            scale,
            zoom,
            active: window::loom_host_active(),
            alpha,
            path: path.cloned(),
        };
        Some((lens, screen))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Presenter, Shape, Surface, desktop_page::DesktopMeasurer};
    use crate::desktop::{glass, media::tests::exclusive};
    use loom_render::{
        bindings::{PageResources, Prepared},
        list::Trust,
        runtime::{Grid, Page, PageSurface, Scroll, Size},
    };
    use std::rc::Rc;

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
}
