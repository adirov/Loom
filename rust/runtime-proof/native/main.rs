#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "../session.rs"]
mod session;

use loom_gpui::runtime_render::{Capture, DesktopMeasurer, NativePage};
use std::{
    io::{self, Write},
    path::Path,
};

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    let [_, bundle, hosts, scale] = &args[..] else {
        return Err("expected BUNDLE HOSTS SCALE".into());
    };
    let scale: f64 = scale
        .to_str()
        .and_then(|s| s.parse().ok())
        .filter(|s| [1., 1.25, 1.5, 2., 2.5].contains(s))
        .ok_or("invalid scale")?;
    let factor = if scale.fract() == 0. { scale } else { scale * 100. } as u32;
    let background = std::env::var_os("LOOM_PROOF_WHITE_HOST").map(|_| 0xffffffff);
    let audit = std::env::var("LOOM_PROOF_SLOT_AUDIT").as_deref() == Ok("1");
    let model = Path::new(bundle).join("sample.tgm");
    let mut page = if model.is_file() {
        NativePage::proof_with_model("sample", &std::fs::read(model).map_err(|e| e.to_string())?)?
    } else {
        NativePage::default()
    };
    let mut history = Default::default();
    let _fonts = Capture::open(1., 1., scale as f32).map_err(|e| format!("open: {e:?}"))?;
    let mut measure = DesktopMeasurer::new(scale);
    measure.proof(false);
    let mut out = io::stdout().lock();
    session::project::replay(
        Path::new(bundle),
        "project",
        Path::new(hosts),
        scale,
        &mut measure,
        Some(session::project::Pictures {
            size: DesktopMeasurer::proof_image_size,
            draws_symbol: DesktopMeasurer::proof_draws_symbol,
        }),
        Some(&mut |step, size, snapshot| {
            let mut capture = Capture::open_on(
                size.width as f32, size.height as f32, scale as f32, background,
            ).map_err(|e| format!("frame {step}: open: {e:?}"))?;
            let mut unbound = |name: &str| {
                let bundled_lottie =
                    name.starts_with("lottie:") && !name.starts_with("lottie:data:");
                if !audit || bundled_lottie || name.len() > 4096 {
                    return Err(format!("hosted slot {name}"));
                }
                out.write_all(b"SLT1")
                    .and_then(|_| out.write_all(&(name.len() as u32).to_le_bytes()))
                    .and_then(|_| out.write_all(name.as_bytes()))
                    .map_err(|e| e.to_string())
            };
            let scene = page.proof_scene_with_slots(snapshot, &mut unbound)
                .map_err(|cause| format!("frame {step}: {cause}"))?;
            let picture = match capture
                .render_checkpoint(&mut history, scene.revision(), scene.frame())
                .map_err(|e| {
                    if e == loom_render::list::Error::Effect
                        && let Some(drawing) = snapshot.display.drawing()
                    {
                        if drawing.guarded {
                            return format!("frame {step}: guarded display");
                        }
                        if let Some(&(element, property)) = drawing.missing.first() {
                            return format!("frame {step}: missing display property {property} on element {element}");
                        }
                    }
                    format!("frame {step}: gpui display presentation: {e:?}")
                })?
            {
                Some(image) => image,
                None => capture.expose().map_err(|e| format!("expose: {e:?}"))?,
            };
            let paint = loom_render::page_paint::PagePaint::new(snapshot.session);
            for layer in capture.retried_media() {
                let slot = paint.media_slot(&layer).map_err(|e| format!("frame {step}: retried slot: {e:?}"))?;
                if let Some(slot) = slot.filter(|slot| !slot.source.is_empty()) {
                    unbound(&slot.source).map_err(|cause| format!("frame {step}: {cause}"))?;
                }
            }
            for source in capture.swapped_media() {
                unbound(&source).map_err(|cause| format!("frame {step}: {cause}"))?;
            }
            let dimensions = [(size.width, picture.width()), (size.height, picture.height())];
            for (points, pixels) in dimensions {
                let extent = points * scale;
                if !(extent.floor()..=extent.ceil()).contains(&f64::from(pixels)) {
                    return Err(format!("frame {step} dimensions differ from the requested viewport"));
                }
            }
            let mut header = Vec::from(if background.is_some() { *b"LPXW" } else { *b"LPX1" });
            for n in [
                u32::try_from(step).map_err(|_| "too many steps")?,
                factor,
                picture.width(),
                picture.height(),
            ] {
                header.extend_from_slice(&n.to_le_bytes());
            }
            out.write_all(&header)
                .and_then(|_| out.write_all(picture.as_raw()))
                .map_err(|e| e.to_string())
        }),
    )?;
    Ok(())
}
