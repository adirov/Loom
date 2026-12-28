use crate::{
    Frame, TableRange,
    geometry::Affine,
    list::{BoxShape, Command, DisplayList, Path, PathStyle, Surface},
    runtime::Display,
    software::paint,
};
use loom_runtime::layout::box_model::Size;

const SIDE: usize = 8192;
const PIXELS: usize = 1 << 24;

pub struct StandIn {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl StandIn {
    pub fn dot(size: Size, scale: f64, color: u32) -> Option<Self> {
        let sides = [size.width, size.height].map(|side| side * scale);
        let [width, height] = sides.map(f64::trunc);
        let fits = [width, height].iter().all(|side| (1. ..=SIDE as f64).contains(side));
        if !fits || width * height > PIXELS as f64 {
            return None;
        }
        let circle = BoxShape {
            frame: Frame { width: 1., height: 1., ..Default::default() },
            radii: [0.5; 4],
            smooth: false,
        };
        let (mut verbs, mut coordinates) = (Vec::new(), Vec::new());
        crate::glass::rounded_contour(circle, 0., |verb, points| {
            verbs.push(verb);
            coordinates.extend(points.iter().map(|&at| at as f32));
        });
        let path = Path {
            verbs: TableRange { start: 0, count: verbs.len() as u32 },
            coordinates: TableRange { start: 0, count: coordinates.len() as u32 },
            transform: Affine {
                a: sides[0] * 0.6,
                d: sides[1] * 0.6,
                tx: sides[0] * 0.2,
                ty: sides[1] * 0.2,
                ..Affine::IDENTITY
            },
            style: PathStyle::Fill { even_odd: false },
            color,
            gradient: None,
        };
        let list = DisplayList {
            commands: &[Command::Path(0)],
            paths: &[path],
            verbs: &verbs,
            coordinates: &coordinates,
            ..Default::default()
        };
        let surface = Surface { width: width as f32, height: height as f32, scale: 1., effects: true };
        let image = paint(surface, list, &Display::default()).ok()?;
        Some(Self { width: width as u32, height: height as u32, bgra: image.bgra().to_vec() })
    }
}
