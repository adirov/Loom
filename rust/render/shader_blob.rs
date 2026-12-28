use super::super::{host, packed};
use super::{Canvas, Shell, placement};
use loom_render::{
    shader_blob::{hold, lengths, opacity},
    shader_fills::positive,
};

pub(super) fn paint(arguments: &[[f32; 4]; 8], time: f32, shell: Shell, canvas: Canvas) {
    let frame = shell.frame;
    let [x, y, w, h] = placement(canvas.t.bounds(frame));
    if w <= 0. || h <= 0. {
        return;
    }
    let [r, g, b, a] = if arguments[0][3] > 0. {
        arguments[0].map(f64::from)
    } else {
        [1.; 4]
    };
    let alpha = f64::from(positive(arguments[2][2], 0.35).min(1.));
    let rounded = shell.radii != [0.; 4];
    let detail = if rounded { 28. } else { 7. };
    let samples = lengths(
        arguments[1],
        arguments[2],
        detail * frame.width.max(frame.height).sqrt(),
        time,
    );
    host::loom_clip_push(x, y, w, h);
    for depth in 0..4 {
        if !samples.iter().any(|sample| sample[depth] > 0.) {
            break;
        }
        host::loom_path_begin();
        for (i, sample) in samples.iter().enumerate() {
            let angle = std::f64::consts::TAU * i as f64 / samples.len() as f64;
            let length = f64::from(sample[depth]);
            let point = [
                frame.width * (0.5 + length * angle.cos()),
                frame.height * (0.5 - length * angle.sin()),
            ];
            let [dx, dy] = if rounded {
                hold(point, [frame.width, frame.height], shell.radii)
            } else {
                point
            };
            let (px, py) = canvas.t.apply(frame.x + dx, frame.y + dy);
            if i == 0 {
                host::loom_path_move(px as f32, py as f32);
            } else {
                host::loom_path_line(px as f32, py as f32);
            }
        }
        host::loom_path_close();
        host::loom_path_fill(
            packed([r, g, b, opacity(depth, alpha, a * canvas.alpha)], 1.),
            false,
        );
    }
    host::loom_clip_pop();
}
