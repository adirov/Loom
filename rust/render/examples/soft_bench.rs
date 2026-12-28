#![forbid(unsafe_code)]

use loom_render::{
    Frame, TableRange,
    list::{BoxShape, ColorStop, Command, DisplayList, Gradient, GradientPicture, Quad, Surface},
    runtime::Display,
    software::paint,
};
use std::time::Instant;

struct Scene {
    name: &'static str,
    quads: Vec<Quad>,
    gradients: Vec<GradientPicture>,
    stops: Vec<ColorStop>,
    commands: Vec<Command>,
}

fn shape(x: f64, y: f64, width: f64, height: f64, radius: f32) -> BoxShape {
    BoxShape {
        frame: Frame {
            x,
            y,
            width,
            height,
        },
        radii: [radius; 4],
        smooth: false,
    }
}

fn ramp(stops: &mut Vec<ColorStop>, colors: &[u32]) -> TableRange {
    let start = stops.len() as u32;
    let last = (colors.len() - 1).max(1) as f32;
    for (i, &color) in colors.iter().enumerate() {
        stops.push(ColorStop {
            at: i as f32 / last,
            color,
        });
    }
    TableRange {
        start,
        count: colors.len() as u32,
    }
}

const WIDTH: f64 = 390.;
const HEIGHT: f64 = 844.;

fn stories() -> Scene {
    let mut scene = Scene {
        name: "stories",
        quads: Vec::new(),
        gradients: Vec::new(),
        stops: Vec::new(),
        commands: Vec::new(),
    };
    let palettes: [&[u32]; 4] = [
        &[0x1d2b64ff, 0xf8cdda ^ 0xff, 0x6a11cbff],
        &[0xff512fff, 0xdd2476ff],
        &[0x00000000, 0x000000b0],
        &[0xffffff40, 0xffffff00, 0x000000a0],
    ];
    for (i, angle) in [180., 135., 0., 45.].into_iter().enumerate() {
        let stops = ramp(&mut scene.stops, palettes[i]);
        scene.commands.push(Command::Quad(scene.quads.len() as u32));
        scene.quads.push(Quad {
            shape: shape(0., 0., WIDTH, HEIGHT, 0.),
            gradient: Some(Gradient { angle, stops }),
            ..Quad::default()
        });
    }
    for row in 0..6 {
        let y = 80. + row as f64 * 120.;
        let stops = ramp(&mut scene.stops, &[0xffffff55, 0x4488ffcc, 0x00000066]);
        scene.commands.push(Command::Quad(scene.quads.len() as u32));
        scene.quads.push(Quad {
            shape: shape(16., y, WIDTH - 32., 100., 18.),
            color: 0x10203080,
            gradient: Some(Gradient {
                angle: 90. + row as f32 * 31.,
                stops,
            }),
            border: 1.,
            border_color: 0xffffff30,
        });
        scene.commands.push(Command::Quad(scene.quads.len() as u32));
        scene.quads.push(Quad {
            shape: shape(24., y + 8., WIDTH - 90., 40., 12.),
            color: 0x00000060,
            ..Quad::default()
        });
        scene.commands.push(Command::Quad(scene.quads.len() as u32));
        scene.quads.push(Quad {
            shape: shape(30., y + 56., 120., 30., 15.),
            color: 0xffffffc0,
            ..Quad::default()
        });
    }
    scene
}

fn groupcall() -> Scene {
    let mut scene = Scene {
        name: "groupcall",
        quads: Vec::new(),
        gradients: Vec::new(),
        stops: Vec::new(),
        commands: Vec::new(),
    };
    scene.commands.push(Command::Quad(0));
    scene.quads.push(Quad {
        shape: shape(0., 0., WIDTH, HEIGHT, 0.),
        color: 0x101820ff,
        ..Quad::default()
    });
    for i in 0..12 {
        let (x, y) = (12. + (i % 2) as f64 * 186., 60. + (i / 2) as f64 * 120.);
        for (inset, color, radius) in [
            (0., 0x2a3a50d0u32, 16.),
            (6., 0x4060a080, 14.),
            (20., 0xffffff30, 30.),
            (38., 0x30b050e0, 22.),
        ] {
            scene.commands.push(Command::Quad(scene.quads.len() as u32));
            scene.quads.push(Quad {
                shape: shape(x + inset, y + inset, 180. - 2. * inset, 108. - 2. * inset, radius),
                color,
                ..Quad::default()
            });
        }
    }
    scene
}

fn pictures() -> Scene {
    let mut scene = Scene {
        name: "pictures",
        quads: Vec::new(),
        gradients: Vec::new(),
        stops: Vec::new(),
        commands: Vec::new(),
    };
    for i in 0..6 {
        let stops = ramp(&mut scene.stops, &[0xff0000ff, 0xffff00ff, 0x00ff00ff, 0x0000ffc0]);
        scene.commands.push(Command::GradientPicture(scene.gradients.len() as u32));
        scene.gradients.push(GradientPicture {
            shape: shape(10., 10. + i as f64 * 130., 370., 120., if i % 2 == 0 { 0. } else { 24. }),
            gradient: Gradient {
                angle: i as f32 * 0.7,
                stops,
            },
            center: [0.5, 0.5],
            radius: if i < 3 { Some([0.5, 0.5]) } else { None },
        });
    }
    scene
}

fn everything() -> Scene {
    let mut scene = stories();
    scene.name = "worst";
    let base = scene.stops.len() as u32;
    let mut other = groupcall();
    let offset = scene.quads.len() as u32;
    for command in other.commands.drain(..) {
        if let Command::Quad(i) = command {
            scene.commands.push(Command::Quad(i + offset));
        }
    }
    scene.quads.append(&mut other.quads);
    let mut more = pictures();
    for gradient in &mut more.gradients {
        gradient.gradient.stops.start += base;
    }
    let first = scene.gradients.len() as u32;
    for command in more.commands.drain(..) {
        if let Command::GradientPicture(i) = command {
            scene.commands.push(Command::GradientPicture(i + first));
        }
    }
    scene.gradients.append(&mut more.gradients);
    scene.stops.append(&mut more.stops);
    scene
}

fn single(name: &'static str, angle: f32, radius: f32, colors: &[u32], solid: u32) -> Scene {
    let mut scene = Scene {
        name,
        quads: Vec::new(),
        gradients: Vec::new(),
        stops: Vec::new(),
        commands: vec![Command::Quad(0)],
    };
    let stops = ramp(&mut scene.stops, colors);
    scene.quads.push(Quad {
        shape: shape(0., 0., WIDTH, HEIGHT, radius),
        color: solid,
        gradient: if colors.is_empty() {
            None
        } else {
            Some(Gradient { angle, stops })
        },
        ..Quad::default()
    });
    scene
}

fn over_varied(name: &'static str, radius: f32, solid: u32) -> Scene {
    let mut scene = single(name, 135., 0., &[0x1d2b64ff, 0xf8cdda ^ 0xff, 0x6a11cbff], 0);
    scene.commands.push(Command::Quad(1));
    scene.quads.push(Quad {
        shape: shape(0., 0., WIDTH, HEIGHT, radius),
        color: solid,
        ..Quad::default()
    });
    scene
}

fn parts() -> Vec<Scene> {
    let opaque = [0x1d2b64ff, 0xf8cdda ^ 0xff, 0x6a11cbff];
    let faint = [0xffffff40, 0xffffff00, 0x000000a0];
    vec![
        single("diag_opaque", 135., 0., &opaque, 0),
        single("diag_alpha", 135., 0., &faint, 0),
        single("vertical_opaque", 180., 0., &opaque, 0),
        single("vertical_alpha", 180., 0., &faint, 0),
        single("horizontal_alpha", 90., 0., &faint, 0),
        single("diag_round", 135., 40., &faint, 0),
        single("solid_alpha", 0., 0., &[], 0x336699aa),
        single("solid_round", 0., 40., &[], 0x336699aa),
        over_varied("varied_under", 0., 0x00000000),
        over_varied("varied_alpha", 0., 0x336699aa),
        over_varied("varied_round", 40., 0x336699aa),
    ]
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("VmHWM:"))
                .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
        })
        .unwrap_or(0)
}

fn main() {
    let rounds: usize = std::env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(20);
    for scale in [1., 2.] {
        let mut all = vec![stories(), groupcall(), pictures(), everything()];
        all.extend(parts());
        for scene in all {
            let list = DisplayList {
                commands: &scene.commands,
                quads: &scene.quads,
                gradients: &scene.gradients,
                stops: &scene.stops,
                ..DisplayList::default()
            };
            let surface = Surface {
                width: WIDTH as f32,
                height: HEIGHT as f32,
                scale,
                effects: true,
            };
            let mut times = Vec::new();
            let mut sum = 0;
            for _ in 0..rounds {
                let start = Instant::now();
                let image = paint(surface, list, &Display::default()).unwrap();
                times.push(start.elapsed().as_micros());
                sum = hash(image.bgra());
            }
            times.sort_unstable();
            println!(
                "{} x{} hash={:016x} min_us={} median_us={} max_us={} peak_kib={}",
                scene.name,
                scale,
                sum,
                times[0],
                times[times.len() / 2],
                times[times.len() - 1],
                peak_kib()
            );
        }
    }
}
