use crate::builder::{Builder, Glass, Mask, Parts, pad};
use crate::control_scenes;
use crate::displacement::Displacement;
use crate::layout::COUNT;
use crate::lens::LensState;
use crate::plan::Plan;
use crate::press::Press;
use crate::program::{Binding, Blend, Entry, Format, Shader, Target};
use crate::program_controls::{Vibrant, clone_needs_offscreen, layer_opacity, offset};
use crate::recipe::Recipe;
use crate::rect_ops;
use crate::scene::{Scene, ShapeTransform};
use crate::segments::SegmentedLayout;
use crate::{Point, Rect, Size, pack};

pub const PLATTER_PAD: f64 = 12.0;
pub const LENS_PAD: f64 = 4.0;

#[derive(Clone, Debug)]
pub struct Segmented {
    pub layout: SegmentedLayout,
    pub state: LensState,
    pub dark: bool,
    pub key: bool,
    pub origin: Point,
}

impl Segmented {
    pub fn pill_offset(&self) -> f64 {
        if self.dark { 0.08 } else { -0.08 }
    }

    pub fn label_offset(&self) -> f64 {
        match (self.dark, self.key) {
            (true, true) => 0.95,
            (true, false) => 0.2,
            (false, true) => -1.0,
            (false, false) => -0.3,
        }
    }

    pub fn flexed_point(&self, p: Point) -> Point {
        let size = self.layout.control_size;
        let flex = self.state.platter.scale;
        let center = Point::new(
            self.origin.x + size.width / 2.0,
            self.origin.y + size.height / 2.0,
        );
        Point::new(
            center.x + flex * (p.x - size.width / 2.0),
            center.y + flex * (p.y - size.height / 2.0),
        )
    }

    pub fn flexed(&self, r: Rect) -> Rect {
        let a = self.flexed_point(Point::new(r.x, r.y));
        let flex = self.state.platter.scale;
        Rect::new(
            a.x,
            a.y,
            rect_ops::width(r) * flex,
            rect_ops::height(r) * flex,
        )
    }

    pub fn plan(&self, canvas: Size, scale: f64, zoom: f64, gamma: f64) -> Option<(Plan, Scene)> {
        let base = control_scenes::segment_platter(self.layout.size, self.dark, self.key)?;
        self.plan_for(base, canvas, scale, zoom, gamma)
    }

    pub fn plan_for(
        &self,
        mut platter: Scene,
        canvas: Size,
        scale: f64,
        zoom: f64,
        gamma: f64,
    ) -> Option<(Plan, Scene)> {
        let size = self.layout.control_size;
        let pr = self.flexed(Rect::new(0.0, 0.0, size.width, size.height));
        platter.canvas = canvas;
        platter.scale = scale * zoom;
        platter.elements[0].frame = pr;
        platter.elements[0].corner_radius = rect_ops::height(pr) / 2.0;
        platter.render_options.target_gamma = gamma;
        let edge = Recipe::edge_highlight(scale);
        let numbers = &mut platter.inputs.numbers;
        numbers.set(crate::Number::KeyFillHighlightHeight, edge);
        numbers.set(crate::Number::KeyFillHighlightEffectOffset, -edge);
        if scale > 2.0 {
            let bias = numbers
                .get(crate::Number::KeyFillHighlightColorBias)
                .unwrap_or(0.0);
            numbers.set(crate::Number::KeyFillHighlightColorBias, bias * 1.2);
        }
        let mut fixed = platter.clone();
        fixed.elements[0].frame = Rect::new(self.origin.x, self.origin.y, size.width, size.height);
        let shared = Plan::new(&fixed, PLATTER_PAD)?;
        Some((shared.sharing(&platter), platter))
    }

    fn label_rect(&self, raster: Rect) -> Rect {
        self.flexed(Rect::new(
            rect_ops::min_x(raster) - self.origin.x,
            rect_ops::min_y(raster) - self.origin.y,
            rect_ops::width(raster),
            rect_ops::height(raster),
        ))
    }

    fn content_label_rect(&self, raster: Rect) -> Rect {
        let placed = self.label_rect(raster);
        let anchor = (self.origin.x.floor() + self.origin.x + self.layout.control_size.width) / 2.0;
        Rect::new(
            anchor + self.state.platter.scale * (rect_ops::min_x(raster) - anchor),
            rect_ops::min_y(placed),
            rect_ops::width(placed),
            rect_ops::height(placed),
        )
    }

    fn clone_rect(&self, rect: Rect, index: usize) -> Rect {
        let k = self.state.label_scale();
        let c = self.flexed_point(self.layout.clone_anchor(index));
        Rect::new(
            c.x + k * (rect_ops::min_x(rect) - c.x),
            c.y + k * (rect_ops::min_y(rect) - c.y),
            rect_ops::width(rect) * k,
            rect_ops::height(rect) * k,
        )
    }
}

struct LensShape {
    frame: Rect,
    radius: f64,
    unflexed: Rect,
    transform: Option<ShapeTransform>,
}

impl LensShape {
    fn new(f: &Segmented) -> Self {
        let flex = f.state.platter.scale;
        let stretch = f.state.lens_scale;
        let frame = f.flexed(f.state.rect);
        let stretched = (stretch.width - 1.0).abs() > 1e-5 || (stretch.height - 1.0).abs() > 1e-5;
        let size = if stretched {
            Size::new(
                rect_ops::width(frame) / stretch.width,
                rect_ops::height(frame) / stretch.height,
            )
        } else {
            Size::new(rect_ops::width(frame), rect_ops::height(frame))
        };
        let origin = Point::new(rect_ops::min_x(frame) / flex, rect_ops::min_y(frame) / flex);
        Self {
            frame,
            radius: rect_ops::height(frame) / 2.0,
            unflexed: Rect::new(origin.x, origin.y, size.width / flex, size.height / flex),
            transform: stretched.then_some(ShapeTransform {
                origin,
                scale: stretch,
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Pass {
    Displacement(Box<Displacement>),
    Vibrant(Box<Vibrant>, Option<usize>),
}

#[derive(Clone, Debug)]
pub struct LensPass {
    pub scene: Scene,
    pub foreground_aspect: f64,
    pub opacity: f64,
}

#[derive(Clone, Debug, Default)]
pub struct SegmentedPasses {
    pub platter: Vec<Pass>,
    pub clones: Vec<Pass>,
    pub lens: Option<Box<LensPass>>,
}

impl SegmentedPasses {
    pub fn new(f: &Segmented, root: &Scene, labels: &[Option<Rect>]) -> Self {
        let state = &f.state;
        let flex = state.platter.scale;
        let shape = LensShape::new(f);
        let outline = f.flexed(Rect::new(
            0.0,
            0.0,
            f.layout.control_size.width,
            f.layout.control_size.height,
        ));
        let ink = offset(f.label_offset());
        let placed: Vec<(usize, Rect)> = labels
            .iter()
            .take(f.layout.count())
            .enumerate()
            .filter_map(|(i, rect)| rect.map(|r| (i, r)))
            .collect();
        let mut passes = Self::default();
        if state.lifted && state.p > 0.0 {
            passes.lens = passes.add_lens(f, &shape, root);
        }
        let pill = if state.lifted {
            layer_opacity(1.0 - state.p)
        } else {
            1.0
        };
        if pill > 0.0 {
            let vibrant = Vibrant {
                opacity: pill,
                shape: Some((shape.frame, shape.radius)),
                clip: Some((outline, rect_ops::height(outline) / 2.0)),
                ..Vibrant::new(offset(f.pill_offset()))
            };
            for _ in 0..state.pill_layers.max(1) {
                passes
                    .platter
                    .push(Pass::Vibrant(Box::new(vibrant.clone()), None));
            }
        }
        if !state.lifted
            && let Some(&(index, rect)) = placed.iter().find(|(index, _)| *index == state.selected)
        {
            let vibrant = Vibrant {
                mask: Some(f.content_label_rect(rect)),
                ..Vibrant::new(ink)
            };
            passes
                .platter
                .push(Pass::Vibrant(Box::new(vibrant), Some(index)));
        }
        for &(index, rect) in &placed {
            let vibrant = Vibrant {
                mask: Some(f.content_label_rect(rect)),
                knock: Some((shape.frame, shape.radius)),
                offscreen8: true,
                ..Vibrant::new(ink)
            };
            passes
                .platter
                .push(Pass::Vibrant(Box::new(vibrant), Some(index)));
        }
        let glows = Vibrant::glows(
            &state.platter,
            outline,
            |p| f.flexed_point(p),
            flex,
            None,
            f.dark,
        );
        passes.platter.extend(
            glows
                .into_iter()
                .map(|glow| Pass::Vibrant(Box::new(glow), None)),
        );

        if !state.lifted {
            return passes;
        }
        passes.clones = placed
            .iter()
            .map(|&(index, rect)| {
                let text = f.clone_rect(f.flexed(f.layout.label_text_box(index)), index);
                let offscreen =
                    state.clones_grouped || clone_needs_offscreen(text, shape.frame, shape.radius);
                let vibrant = Vibrant {
                    mask: Some(f.clone_rect(f.label_rect(rect), index)),
                    clip: Some((shape.frame, shape.radius)),
                    offscreen8: offscreen,
                    ..Vibrant::new(ink)
                };
                Pass::Vibrant(Box::new(vibrant), Some(index))
            })
            .collect();
        passes
    }

    #[inline(never)]
    fn add_lens(&mut self, f: &Segmented, shape: &LensShape, root: &Scene) -> Option<Box<LensPass>> {
        let flex = f.state.platter.scale;
        let canvas = Size::new(root.canvas.width / flex, root.canvas.height / flex);
        let mut scene = control_scenes::lens(shape.unflexed, canvas, root.scale * flex)?;
        if let Some(transform) = shape.transform {
            scene.shape_transform = Some(transform);
        }
        let amount = (9.0 * f.state.p * root.scale * flex) as f32;
        let mut displacement = Box::new(Displacement::new(
            scene.clone(),
            shape.frame,
            f.layout.size.displacement_height(),
            amount,
            flex as f32,
        ));
        displacement.scene.elements[0].gradient_ovalization = 0.5;
        self.platter.push(Pass::Displacement(displacement));
        scene.render_options.target_gamma = root.render_options.target_gamma;
        let source = Press::lens_source_size(shape.frame, root.scale);
        Some(Box::new(LensPass {
            scene,
            foreground_aspect: source.width / source.height,
            opacity: layer_opacity(f.state.p),
        }))
    }
}

impl Builder {
    pub fn segmented(&mut self, f: &Segmented, plan: &Plan, labels: &[Option<Mask>]) -> bool {
        let scene = &plan.root;
        let rects: Vec<Option<Rect>> = labels.iter().map(|m| m.as_ref().map(|m| m.rect)).collect();
        let passes = SegmentedPasses::new(f, scene, &rects);
        let canvas = scene.canvas;
        let gamma = scene.render_options.target_gamma;
        let put = |b: &mut Builder, pass: &Pass| match pass {
            Pass::Displacement(d) => b.displacement(plan, d, false),
            Pass::Vibrant(vibrant, label) => {
                let mut mask = label.and_then(|i| labels.get(i)).cloned().flatten();
                if let (Some(rect), Some(mask)) = (vibrant.mask, mask.as_mut()) {
                    mask.rect = rect;
                }
                b.vibrant(Vibrant::clone(vibrant), mask, canvas, scene.scale, gamma)
            }
        };
        let glass = Glass::new(plan.clone());
        if !self.glass(
            &glass,
            Some(&|b| passes.platter.iter().all(|pass| put(b, pass))),
        ) || !passes.clones.iter().all(|pass| put(self, pass))
        {
            return false;
        }
        let Some(lens) = &passes.lens else {
            return true;
        };
        let mut base = plan.clone();
        let flex = f.state.platter.scale;
        base.canvas = [
            base.canvas[0] / flex,
            base.canvas[1] / flex,
            base.canvas[2] / flex,
            base.canvas[3] / flex,
        ];
        let lens_glass = Glass {
            foreground_aspect: Some(lens.foreground_aspect),
            opacity: Some(lens.opacity),
            ..Glass::new(base.sharing(&lens.scene))
        };
        self.glass(&lens_glass, None)
    }

    pub fn displacement(
        &mut self,
        plan: &Plan,
        displacement: &Displacement,
        replaces: bool,
    ) -> bool {
        let scale = plan.root.scale;
        let Some(area) = self.pixel_box(displacement.lens, scale, 1, true) else {
            return true;
        };
        let origin = Point::new(
            self.frame.origin_pixels[0] as f64,
            self.frame.origin_pixels[1] as f64,
        );
        let mut scene = displacement.scene.clone();
        scene.origin_px = origin;
        let clip = (!(displacement.inside || replaces))
            .then(|| self.texture(area.width, area.height, Format::Rgba8Unorm, 1));
        let lens_uniforms = pad::<COUNT>(&pack::pack(&scene, &plan.pyramid.geometry()));
        let no_values = [0.0f32; 52];
        if let Some(clip) = clip {
            let platter_uniforms = self.uniforms(plan, [0, 0], None);
            let params = self.control_parameters(&[], None, Some(area), [0.0, 0.0]);
            let bindings = self.control_bindings(
                Binding::Frame,
                Some(&platter_uniforms),
                &no_values,
                &params,
                None,
                None,
            );
            self.draw(
                Shader::Controls,
                Entry::ClipFrag,
                &bindings,
                Target::Texture(clip, 0),
                Blend::Replace,
                None,
            );
        }
        let mut d = [0.0f32; 23];
        d[..8].copy_from_slice(&displacement.parameters(scale));
        d[8] = if replaces { 1.0 } else { 0.0 };
        d[22] = scale as f32;
        let params = self.control_parameters(&d, Some(area), None, [0.0, 0.0]);
        let bindings = self.control_bindings(
            Binding::Frame,
            Some(&lens_uniforms),
            &no_values,
            &params,
            clip.map(Binding::Texture),
            None,
        );
        self.draw(
            Shader::Controls,
            Entry::DisplaceFrag,
            &bindings,
            Target::Frame,
            Blend::Replace,
            Some(area),
        );
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LensDraw {
    pub rect: Rect,
    pub canvas: Size,
    pub scale: f64,
    pub progress: f64,
    pub dark: bool,
    pub draws_pill: bool,
    pub follows_tabs: bool,
    pub parts: Parts,
}

impl Builder {
    pub fn lens(&mut self, draw: LensDraw, plan: &Plan) -> bool {
        let LensDraw {
            rect,
            canvas,
            scale,
            progress,
            dark,
            draws_pill,
            follows_tabs,
            parts,
        } = draw;
        if draws_pill && progress < 1.0 {
            let pill = Vibrant {
                opacity: 1.0 - progress,
                shape: Some((rect, rect_ops::height(rect) / 2.0)),
                ..Vibrant::new(offset(if dark { 0.08 } else { -0.08 }))
            };
            if !self.vibrant(pill, None, canvas, scale, 2.2) {
                return false;
            }
        }
        if progress
            .partial_cmp(&0.001)
            .is_none_or(|order| order.is_le())
        {
            return true;
        }
        let source = if draws_pill {
            Press::lens_source_size(rect, scale)
        } else {
            Press::tab_lens_source_size(
                rect,
                plan.root.shape_transform.map(|t| t.scale),
                canvas,
                scale,
            )
        };
        let glass = Glass {
            foreground_aspect: Some(source.width / source.height),
            opacity: (!follows_tabs).then_some(progress),
            parts,
            ..Glass::new(plan.clone())
        };
        self.glass(&glass, None)
    }
}

pub fn lens_plan(rect: Rect, canvas: Size, scale: f64) -> Option<Plan> {
    let mut lens = control_scenes::lens(rect, canvas, scale)?;
    lens.render_options.target_gamma = 2.2;
    Plan::new(&lens, LENS_PAD)
}
