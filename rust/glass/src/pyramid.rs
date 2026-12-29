use crate::numbers::Number;
use crate::pack::{blur_fill_opacities, shadow_vibrancy_contribution};
use crate::scene::{CaptureFormat, Inputs, Scene};
use crate::{Point, swift_max, swift_min};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Capture {
    pub origin_points: Point,
    pub width: i64,
    pub height: i64,
    pub texels_per_point: f64,
}

impl Capture {
    pub fn new(scene: &Scene) -> Self {
        Self::for_frame(scene.union_frame(), scene.margin_width, scene.backdrop_scale * scene.scale, scene.render_options.capture_snap)
    }

    pub fn for_frame(u: crate::Rect, m: f64, s: f64, snap: crate::Snap) -> Self {
        let x0 = snap.low((u.x - m) * s);
        let y0 = snap.low((u.y - m) * s);
        let x1 = snap.high((u.max_x() + m) * s);
        let y1 = snap.high((u.max_y() + m) * s);
        Self {
            origin_points: Point::new(x0 / s, y0 / s),
            width: ((x1 - x0).ceil() as i64).max(1),
            height: ((y1 - y0).ceil() as i64).max(1),
            texels_per_point: s,
        }
    }
}

#[repr(C)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PyramidPlan {
    pub c: f64,
    pub cpx: f64,
    pub downsample_capture: bool,
    pub y_up: bool,
    pub window_texels: [i64; 2],
    pub cap_origin: [i64; 2],
    pub cap_size: [i64; 2],
    pub l0_origin: [i64; 2],
    pub dst0: [i64; 2],
    pub no_base_mip: bool,
    pub mips: i64,
    pub n_top: i64,
    pub radius_l0: f64,
    pub apron: f64,
    pub grid: i64,
    pub capture_half: bool,
    pub extent: [f64; 2],
}

struct Span {
    window: i64,
    low: i64,
    high: i64,
}

impl PyramidPlan {
    pub fn max_blur_radius_points(i: &Inputs) -> f64 {
        let mut r = i.num(Number::BlurRadius);
        if i.num(Number::BleedOpacity) > 0.0 {
            r = swift_max(r, 0.5 * i.num(Number::BleedBlurRadius));
        }
        if i.num(Number::ShadowOpacity) * shadow_vibrancy_contribution(i) > 0.0 {
            r = swift_max(r, 0.5 * i.num(Number::ShadowBlurRadius));
        }
        let (lighten, darken, normal) = blur_fill_opacities(i);
        if lighten > 0.0 || darken > 0.0 || normal > 0.0 {
            r = swift_max(r, i.num(Number::BlurFillBlurRadius));
        }
        swift_max(0.0, r)
    }

    pub fn new(scene: &Scene) -> Self {
        Self::for_frame(scene, scene.union_frame())
    }

    pub fn for_frame(scene: &Scene, frame: crate::Rect) -> Self {
        let options = &scene.render_options;
        let i = &scene.inputs;
        let c = scene.scale * scene.backdrop_scale;
        let cpx = 1.0 / scene.backdrop_scale;
        let downsample_capture = cpx > 2.0 + 1e-9;
        let eps = 1e-6;
        let y_up = options.pyramid_y_up;
        let mut u = [frame.x, frame.y, frame.width, frame.height];
        if let Some(x) = scene.shape_transform.filter(|x| {
            options.pyramid_covers_stretch && x.scale.width > 0.0 && x.scale.height > 0.0
        }) {
            u = [
                x.origin.x + (u[0] - x.origin.x) * x.scale.width,
                x.origin.y + (u[1] - x.origin.y) * x.scale.height,
                u[2] * x.scale.width,
                u[3] * x.scale.height,
            ];
        }
        if y_up {
            u[1] = scene.canvas.height - u[1] - u[3];
        }
        let m = scene.margin_width + options.pyramid_extra_outset;
        let reach = options.pyramid_reach;
        let span = |k: usize, canvas: f64| {
            let window = (canvas * c + eps).floor() as i64;
            Span {
                window,
                low: ((((u[k] - m - reach) * c - eps).ceil()) as i64).max(0),
                high: window.min((((u[k] + u[k + 2] + m + reach) * c + eps).floor()) as i64),
            }
        };
        let across = span(0, scene.canvas.width);
        let down = span(1, scene.canvas.height);
        let cap_size = [
            (across.high - across.low).max(1),
            (down.high - down.low).max(1),
        ];
        let ops = [
            i.num(Number::BlurOpacity0),
            i.num(Number::BlurOpacity1),
            i.num(Number::BlurOpacity2),
            i.num(Number::BlurOpacity3),
        ];
        let interior = {
            let mut low = swift_min(swift_min(ops[0], ops[1]), ops[2]);
            if ops[3] < low {
                low = ops[3];
            }
            low
        };
        let shadow_vibrancy = i.num(Number::ShadowOpacity) * shadow_vibrancy_contribution(i) > 0.0;
        let no_base_mip = if options.pyramid_no_base_mip >= 0 {
            options.pyramid_no_base_mip == 1
        } else {
            !shadow_vibrancy
                && i.num(Number::BackdropClarity) <= 0.0
                && 1.6 * c * i.num(Number::BlurRadius) * interior >= 2.0
        };
        let capture_half = match options.pyramid_capture_format {
            CaptureFormat::Eight => false,
            CaptureFormat::Half => true,
            CaptureFormat::Auto => {
                downsample_capture && !no_base_mip && i.num(Number::MaxHeadroom) < 9999.0
            }
        };
        let radius_l0 = 1.6 * c * Self::max_blur_radius_points(i);
        let n_top = if radius_l0 > 2.0 {
            ((radius_l0.log2() - 1e-9).ceil() as i64).max(1)
        } else {
            1
        };
        let mips = (n_top + 1 - i64::from(no_base_mip)).max(1);
        let grid = ((2f64.powf((n_top + 1) as f64).min(64.0)
            / 2f64.powf((cpx.log2() + 1e-9).floor()))
        .round() as i64)
            .max(1);
        let apron = options.pyramid_apron_k * radius_l0;
        let q = 64 * if no_base_mip { 2 } else { 1 };
        let level = |s: &Span| {
            let origin = (((s.low as f64 - apron) / grid as f64 + eps).floor() as i64) * grid;
            let extent = s.high as f64 + apron - origin as f64;
            (
                origin,
                extent,
                q.max((((extent / q as f64 - eps).ceil()) as i64) * q),
            )
        };
        let (x, y) = (level(&across), level(&down));
        Self {
            c,
            cpx,
            downsample_capture,
            y_up,
            window_texels: [across.window, down.window],
            cap_origin: [across.low, down.low],
            cap_size,
            l0_origin: [x.0, y.0],
            dst0: [x.2, y.2],
            no_base_mip,
            mips,
            n_top,
            radius_l0,
            apron,
            grid,
            capture_half,
            extent: [x.1, y.1],
        }
    }

    pub fn skips_pyramid(&self) -> bool {
        self.radius_l0 <= 0.0
    }

    pub fn pyramid_bounds(&self) -> [i64; 2] {
        self.extent
            .map(|e| ((e / self.grid as f64 - 1e-6).ceil() as i64) * self.grid)
    }

    pub fn lossy_bounds(b: [i64; 2]) -> bool {
        b[0] % 16 == 0 && b[1] % 4 == 0
    }

    pub fn capture_lossy_by_rule(&self) -> bool {
        !self.capture_half && Self::lossy_bounds(self.cap_size)
    }

    pub fn pyramid_lossy_by_rule(&self) -> bool {
        let bounds = self.pyramid_bounds();
        Self::lossy_bounds(if self.no_base_mip {
            bounds.map(|b| b / 2)
        } else {
            bounds
        })
    }

    pub fn tex_coord_base(&self) -> [i64; 2] {
        [
            self.l0_origin[0] - self.cap_origin[0],
            self.l0_origin[1] - self.cap_origin[1],
        ]
    }

    pub fn cap_origin_canvas(&self) -> [i64; 2] {
        if self.y_up {
            [
                self.cap_origin[0],
                self.window_texels[1] - self.cap_origin[1] - self.cap_size[1],
            ]
        } else {
            self.cap_origin
        }
    }

    pub fn l0_origin_canvas(&self) -> [i64; 2] {
        if self.y_up {
            [
                self.l0_origin[0],
                self.window_texels[1] - self.l0_origin[1] - self.dst0[1],
            ]
        } else {
            self.l0_origin
        }
    }

    pub fn stored_size(&self) -> [i64; 2] {
        if self.no_base_mip {
            [self.dst0[0] / 2, self.dst0[1] / 2]
        } else {
            self.dst0
        }
    }

    pub fn geometry(&self) -> Capture {
        let c = self.c;
        if self.skips_pyramid() {
            let origin = self.cap_origin_canvas();
            return Capture {
                origin_points: Point::new(origin[0] as f64 / c, origin[1] as f64 / c),
                width: self.cap_size[0],
                height: self.cap_size[1],
                texels_per_point: c,
            };
        }
        let origin = self.l0_origin_canvas();
        let size = self.stored_size();
        Capture {
            origin_points: Point::new(origin[0] as f64 / c, origin[1] as f64 / c),
            width: size[0],
            height: size[1],
            texels_per_point: if self.no_base_mip { c / 2.0 } else { c },
        }
    }
}
