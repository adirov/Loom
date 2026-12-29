#![forbid(unsafe_code)]

use loom_gpui::runtime_render::{DesktopMeasurer, DesktopPictures, NativePage, with_glyphs};
use loom_render::{
    Frame, TableRange,
    list::{Command, DisplayList, Surface},
    picture_layer::PictureLayer,
    scene_drawing::SceneDrawing,
    software::{GlyphSource, paint_on_background},
};
use loom_tools::{
    runner::{
        Fonts, LayoutHost, previews,
        shot::{self, HostedShot, PageSnapshot},
    },
    scenario::Scenario,
};
use std::process::ExitCode;

fn main() -> ExitCode {
    loom_tools::driver::with_deep_stack(run)
}

fn run() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    loom_tools::driver::run_with_desktop(
        &args,
        |command| {
            with_glyphs(|glyphs| {
                command(
                    Fonts::Host(fonts),
                    Some(&|surface, snapshot| paint(surface, snapshot, glyphs, None)),
                )
            })
        },
        |args| {
            shot::command_with_host(args, |shot| {
                hosted(shot, |shot, host, glyphs| {
                    shot.capture(host, |surface, snapshot| {
                        paint(surface, snapshot, glyphs, None)
                    })
                })
            })
        },
        |args| {
            previews::command_with_host(args, |shot| {
                hosted(shot, |shot, host, glyphs| {
                    let background = shot.background();
                    shot.preview_raster(host, |surface, snapshot| {
                        paint(surface, snapshot, glyphs, background)
                    })
                })
            })
        },
    )
}

fn fonts(scenario: &Scenario) -> Box<dyn LayoutHost> {
    Box::new(measurer(scenario, HostedShot::BACKING))
}

fn measurer(scenario: &Scenario, backing: f64) -> DesktopMeasurer {
    let mut host = DesktopMeasurer::new(backing);
    host.proof(scenario.theme.as_deref() == Some("dark"));
    host
}

fn hosted<T>(
    shot: HostedShot<'_>,
    capture: impl FnOnce(HostedShot<'_>, &mut DesktopMeasurer, &dyn GlyphSource) -> Result<T, String>,
) -> Result<T, String> {
    with_glyphs(|glyphs| {
        let mut host = measurer(shot.scenario, shot.backing());
        capture(shot, &mut host, glyphs)
    })
}

fn paint(
    surface: Surface,
    snapshot: PageSnapshot<'_, '_>,
    glyphs: &dyn GlyphSource,
    background: Option<[f32; 4]>,
) -> Result<PictureLayer, String> {
    let mut native = NativePage::default();
    let prepared = native.shot_scene(&snapshot)?;
    let runtime = prepared.frame();
    let (width, height) = if background.is_some() {
        (snapshot.viewport.width, snapshot.viewport.height)
    } else {
        (surface.width.into(), surface.height.into())
    };
    let viewport = Frame {
        width,
        height,
        ..Frame::default()
    };
    let pixels = if let Some(scene) = snapshot.display.drawing() {
        let drawing = SceneDrawing::new(scene, viewport, runtime.resources, snapshot.display)
            .map_err(|error| format!("could not prepare screenshot: {error:?}"))?;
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
        paint_on_background(surface, list, runtime, glyphs, &DesktopPictures, background)
    };
    pixels.map_err(|error| format!("could not paint screenshot: {error:?}"))
}
