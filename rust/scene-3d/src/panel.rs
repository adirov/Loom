use super::*;
type XY = [f64; 2];
type D4 = [f64; 4];
#[derive(Clone, Copy)]
pub struct Panel {
    pub size: XY,
    pub width: f32,
    pub frame: D4,
    pub view: Matrix,
    pub world: Matrix,
    pub centre: V,
    pub eye: V,
    pub shown: bool,
    pub depth: u8,
    pub mode: u8,
}
#[derive(Clone, Copy)]
pub struct Placement {
    pub matrix: Matrix,
    pub visible: bool,
    pub depth: f32,
    pub behind: bool,
    pub texture: bool,
}
impl Panel {
    pub fn place(self, occluded: impl FnOnce(V, f32) -> bool) -> Placement {
        let [w, h] = self.size.map(|n| n.max(1.) as f32);
        let [x, y, fw, fh] = self.frame;
        let units = if self.width > 0. {
            self.width / fw.max(1.) as f32
        } else {
            0.01
        };
        let viewport = [
            [w / 2., 0., 0., 0.],
            [0., -h / 2., 0., 0.],
            [0., 0., 0.001, 0.],
            [
                w / 2. - (x + fw / 2.) as f32,
                h / 2. - (y + fh / 2.) as f32,
                0.,
                1.,
            ],
        ];
        let mut local = IDENTITY;
        local[0][0] = units;
        local[1][1] = -units;
        local[2][2] = units;
        let matrix = multiply(multiply(multiply(viewport, self.view), self.world), local);
        let corners = multiply(self.view, self.world);
        let a = fw as f32 / 2. * units;
        let b = fh as f32 / 2. * units;
        let visible = self.shown
            && self.size.iter().all(|n| *n > 0.)
            && [[-a, -b], [a, -b], [-a, b], [a, b]]
                .iter()
                .all(|&[x, y]| transform(corners, [x, y, 0., 1.])[3] > 1e-3);
        let depth = length(sub(self.centre, self.eye));
        let behind = match self.depth {
            1 => false,
            2 => true,
            _ => visible && occluded(self.centre, depth),
        };
        Placement {
            matrix,
            visible,
            depth,
            behind,
            texture: self.mode == 1,
        }
    }
}
impl Placement {
    pub fn hittable(self) -> bool {
        self.visible && !self.behind
    }
    pub fn sort<T>(panels: &mut [(T, Self)]) {
        panels.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth))
    }
}
pub struct Slots {
    front: f64,
    back: f64,
}
impl Default for Slots {
    fn default() -> Self {
        Self {
            front: 1.,
            back: -1000.,
        }
    }
}
impl Slots {
    pub fn next(&mut self, behind: bool) -> f64 {
        let v = if behind {
            &mut self.back
        } else {
            &mut self.front
        };
        let result = *v;
        *v += 1.;
        result
    }
}
pub struct PanelProjection {
    across: D4,
    down: D4,
    origin: D4,
}
impl PanelProjection {
    pub fn new(m: Matrix, [x, y, w, h]: D4) -> Self {
        let [a, b, _, c] = m.map(|v| v.map(f64::from));
        let moved = |[i, j, k, l]: D4| [i + (x + w / 2.) * l, j + (y + h / 2.) * l, k, l];
        Self {
            across: moved(a),
            down: moved(b),
            origin: moved(std::array::from_fn(|i| {
                c[i] - a[i] * (w / 2.) - b[i] * (h / 2.)
            })),
        }
    }
    fn image(&self, [x, y]: XY) -> D4 {
        std::array::from_fn(|i| self.across[i] * x + self.down[i] * y + self.origin[i])
    }
    pub fn project(&self, p: XY) -> Option<(XY, f64)> {
        let [x, y, _, w] = self.image(p);
        (w > 1e-6).then(|| ([x / w, y / w], w))
    }
    pub fn depth(&self, p: XY) -> f64 {
        let [_, _, z, w] = self.image(p);
        z / w
    }
    fn derivatives(&self, [x, y]: XY) -> D4 {
        let (u, v) = (self.across, self.down);
        [
            u[0] - x * u[3],
            u[1] - y * u[3],
            v[0] - x * v[3],
            v[1] - y * v[3],
        ]
    }
    pub fn unproject(&self, p: XY) -> Option<XY> {
        let [a, b, c, d] = self.derivatives(p);
        let [x, y, _, w] = self.origin;
        let (e, f, area) = (p[0] * w - x, p[1] * w - y, a * d - b * c);
        if area.abs() <= 1e-12 {
            return None;
        }
        let q = [(e * d - c * f) / area, (a * f - e * b) / area];
        (q.into_iter().all(f64::is_finite) && self.image(q)[3] > 1e-6).then_some(q)
    }
    pub fn tangent(&self, p: XY) -> Option<[f64; 6]> {
        let (q, w) = self.project(p)?;
        let [a, b, c, d] = self.derivatives(q).map(|v| v / w);
        ([a, b, c, d].into_iter().all(f64::is_finite) && (a * d - b * c).abs() > 1e-12).then(|| {
            [
                a,
                b,
                c,
                d,
                q[0] - a * p[0] - c * p[1],
                q[1] - b * p[0] - d * p[1],
            ]
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PanelStyle {
    pub element: usize,
    pub width: f32,
    pub depth: u8,
    pub texture: bool,
    pub bevel: f32,
    pub shade: f32,
    pub color: u32,
    pub lit: bool,
    pub casts: bool,
    pub receives: bool,
}
#[derive(Clone, Copy)]
pub struct PanelView {
    style: PanelStyle,
    pub id: Id,
    pub element: usize,
    pub placement: Placement,
    pub frame: [f64; 4],
    pub pixels: Option<[usize; 2]>,
    pub scale: f64,
}
impl PanelView {
    pub fn hit(&self, point: [f64; 2]) -> Option<([f64; 2], f64)> {
        if !self.placement.hittable() {
            return None;
        }
        let projection = PanelProjection::new(self.placement.matrix, self.frame);
        let p = projection.unproject(point)?;
        (p[0] >= 0. && p[0] < self.frame[2] && p[1] >= 0. && p[1] < self.frame[3])
            .then(|| (p, projection.depth(p)))
    }
}

pub(crate) struct PagePanels {
    pub views: Vec<PanelView>,
    pictures: std::collections::HashMap<Id, loom_raster_3d::Texture>,
    bytes: usize,
    cap: usize,
}
impl PagePanels {
    pub fn new(trust: Trust) -> Self {
        let mb = match trust {
            Trust::App => 64,
            Trust::User => 32,
            Trust::Untrusted => 8,
        };
        Self {
            views: vec![],
            pictures: Default::default(),
            bytes: 0,
            cap: mb << 20,
        }
    }
    pub fn install(&mut self, id: Id, image: Option<&loom_raster_3d::Texture>) {
        let cost =
            |p: &loom_raster_3d::Texture| p.width().saturating_mul(p.height()).saturating_mul(8);
        if let Some(old) = self.pictures.remove(&id) {
            self.bytes -= cost(&old);
        }
        if let Some(p) =
            image.filter(|p| p.width().max(p.height()) <= 16384 && cost(p) <= self.cap - self.bytes)
        {
            self.bytes += cost(p);
            self.pictures.insert(id, p.clone());
        }
    }
    pub fn compose(
        &mut self,
        s: &Snapshot<'_>,
        size: [f32; 2],
        layout: Option<&loom_runtime::layout::page::PageLayout>,
        picture: &mut loom_raster_3d::Scene,
    ) {
        self.views.clear();
        picture.detail.panels.clear();
        for &id in s.removed {
            self.install(id, None);
        }
        let Some(layout) = layout else { return };
        let mut area = 0.;
        for &(id, style) in s.panels() {
            let Some(p) = s.get(id) else { continue };
            let Some(i) = layout
                .element(style.element)
                .filter(|&i| layout.layout.tree.is_live(i))
            else {
                continue;
            };
            let r = layout.layout.tree.n(i).frame;
            let frame = [r.x, r.y, r.width, r.height];
            let eye = picture.view.eye;
            let panel = Panel {
                size: size.map(f64::from),
                width: style.width,
                frame,
                view: picture.view.view_proj,
                world: p.world,
                centre: xyz(p.world[3]),
                eye,
                shown: p.shown,
                depth: style.depth,
                mode: u8::from(style.texture),
            };
            let placement = panel.place(|centre, dist| {
                let delta = sub(centre, eye);
                dist > 0.0001
                    && s.pick(eye, delta.map(|v| v / dist), |_| true)
                        .is_some_and(|(_, hit)| length(sub(hit, eye)) < dist - 0.02)
            });
            if p.shown && style.texture {
                area += r.width * r.height;
            }
            self.views.push(PanelView {
                style,
                id,
                element: style.element,
                placement,
                frame,
                pixels: None,
                scale: 1.,
            });
        }
        let backing = layout.layout.scale;
        let mut scale = if backing.is_finite() {
            backing.clamp(0.25, 8.)
        } else {
            1.
        };
        let cap = self.cap as f64;
        if area * 8. * scale * scale > cap {
            scale = (cap / (area * 8.)).sqrt().max(0.25);
        }
        let mut left = cap + 1.;
        for view in &mut self.views {
            let Some(p) = s.get(view.id) else { continue };
            let style = view.style;
            let [_, _, w, h] = view.frame;
            if !p.shown || !style.texture || w < 1. || h < 1. {
                continue;
            }
            let [px, py] = [w, h].map(|v| (v * scale).ceil());
            let bytes = w * h * scale * scale * 8.;
            if !(1. ..=16384.).contains(&px)
                || !(1. ..=16384.).contains(&py)
                || px * py * 8. > cap
                || bytes > left
            {
                continue;
            }
            left -= bytes;
            view.pixels = Some([px as usize, py as usize]);
            view.scale = scale;
            let Some(img) = self.pictures.get(&view.id) else {
                continue;
            };
            let units = if style.width > 0. {
                style.width / w as f32
            } else {
                0.01
            };
            let mut card = loom_raster_3d::Panel::new(img.clone());
            if view.pixels == Some([img.width(), img.height()]) {
                card.extent = [w, h].map(|side| (side * scale) as f32);
            }
            card.world = p.world;
            card.world[0] = card.world[0].map(|x| x * (w as f32 * units));
            card.world[1] = card.world[1].map(|x| x * (h as f32 * units));
            card.bevel = (style.bevel / (w as f32 * units).max(1e-6)).min(0.5);
            card.shade = style.shade;
            card.color = style.color;
            card.lit = style.lit;
            card.casts = style.casts;
            card.receives = style.receives;
            picture.detail.panels.push(card);
        }
    }
}
