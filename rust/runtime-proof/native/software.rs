#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "../session.rs"]
mod session;

use loom_gpui::runtime_render::{DesktopMeasurer, DesktopPictures, NativePage, with_glyphs};
use loom_render::{
    Frame, TableRange,
    list::{Command, DisplayList, Surface},
    picture_layer::PictureLayer,
    scene_drawing::SceneDrawing,
    software::{PaintError, paint_on_background},
};
use std::{path::Path, process::ExitCode};

fn compare(image: &PictureLayer, reference: &[u8], scale: u32) -> Result<(), String> {
    let area = image.area();
    let width = (area.columns.end - area.columns.start) as usize;
    let height = (area.rows.end - area.rows.start) as usize;
    let mut header = Vec::from(*b"LPX1");
    for field in [0, scale, width as u32, height as u32] {
        header.extend_from_slice(&field.to_le_bytes());
    }
    let pixels = reference
        .strip_prefix(header.as_slice())
        .filter(|data| data.len() == image.bgra().len())
        .ok_or("invalid Swift frame or dimensions")?;
    let mut changed = 0;
    let mut peak = 0;
    let mut position = 0;
    let mut colors = [0; 2];
    for (i, (&[b, g, r, a], &expected)) in image
        .bgra()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pixels.as_chunks::<4>().0)
        .enumerate()
    {
        let actual = [r, g, b, a];
        if actual != expected {
            changed += 1;
            for channel in 0..4 {
                let delta = actual[channel].abs_diff(expected[channel]);
                if delta > peak {
                    peak = delta;
                    position = i;
                    colors = [expected, actual].map(u32::from_be_bytes);
                }
            }
        }
    }
    let [swift, rust] = colors;
    let x = position % width;
    let y = position / width;
    println!("{width} {height} {changed} {peak} {x} {y} {swift:08x} {rust:08x}");
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    let [_, bundle, hosts, scale, theme, reference] = &args[..] else {
        return Err("expected BUNDLE HOSTS SCALE THEME SWIFT_FRAME".into());
    };
    let scale: u32 = scale
        .to_str()
        .and_then(|s| s.parse().ok())
        .filter(|s| [1, 2].contains(s))
        .ok_or("invalid scale")?;
    let mut measure = DesktopMeasurer::new(scale.into());
    measure.proof(theme == "dark");
    with_glyphs(|glyphs| {
        session::project::replay(
            Path::new(bundle),
            "project",
            Path::new(hosts),
            scale.into(),
            &mut measure,
            Some(session::project::Pictures {
                size: DesktopMeasurer::proof_image_size,
                draws_symbol: DesktopMeasurer::proof_draws_symbol,
            }),
            Some(&mut |step, size, snapshot| {
                if step != 0 {
                    return Err("expected just the opening frame".into());
                }
                let mut native = NativePage::default();
                let prepared = native
                    .proof_scene(snapshot)
                    .map_err(|error| format!("resources: {error}"))?;
                let runtime = prepared.frame();
                let surface = Surface {
                    width: size.width as f32,
                    height: size.height as f32,
                    scale: scale as f32,
                    effects: false,
                };
                let background = Some([0., 0., 0., 1.]);
                let image = if let Some(scene) = snapshot.display.drawing() {
                    let viewport = Frame {
                        width: size.width,
                        height: size.height,
                        ..Frame::default()
                    };
                    let drawing =
                        SceneDrawing::new(scene, viewport, runtime.resources, snapshot.display)
                            .map_err(|error| format!("scene: {error:?}"))?;
                    paint_on_background(
                        surface,
                        drawing.list(),
                        drawing.frame(runtime),
                        glyphs,
                        &DesktopPictures,
                        background,
                    )
                } else {
                    let count = runtime.display.layers.len() as u32;
                    let commands = [Command::Layers(TableRange { start: 0, count })];
                    let list = DisplayList {
                        commands: if count == 0 { &[] } else { &commands },
                        ..Default::default()
                    };
                    paint_on_background(
                        surface,
                        list,
                        runtime,
                        glyphs,
                        &DesktopPictures,
                        background,
                    )
                }
                .map_err(|error| match error {
                    PaintError::Unsupported(reason) => format!("paint: {reason}"),
                    PaintError::Invalid(reason) => format!("paint: invalid {reason:?}"),
                })?;
                let bytes = std::fs::read(reference).map_err(|e| e.to_string())?;
                compare(&image, &bytes, scale)
            }),
        )
    })?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
