use super::{
    Affine, BLACK, Batch, BoxShape, Canvas, Error, Frame, clipped, host, layer, moved, packed,
};
use loom_render::drawing::glass_wave::{Sample, WavePath};

struct Path(Affine);
impl Path {
    fn point(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        let (x, y) = self.0.apply(x, y);
        [x as f32, y as f32]
    }
}

impl WavePath for Path {
    fn begin(&mut self, p: [f64; 2]) {
        let [x, y] = self.point(p);
        host::loom_path_begin();
        host::loom_path_move(x, y);
    }
    fn line(&mut self, x: f64, y: f64) {
        let [x, y] = self.point([x, y]);
        host::loom_path_line(x, y);
    }
    fn cubic(&mut self, a: [f64; 2], b: [f64; 2], end: [f64; 2]) {
        let [ax, ay] = self.point(a);
        let [bx, by] = self.point(b);
        let [x, y] = self.point(end);
        host::loom_path_cubic(ax, ay, bx, by, x, y);
    }
    fn shadow_fill(&mut self, alpha: f64) {
        host::loom_path_close();
        host::loom_path_fill(packed(BLACK, alpha), false);
    }
}

fn paint(batch: &mut Batch<'_>, canvas: Canvas, frame: Frame, wave: &Sample) -> Result<(), Error> {
    clipped(
        batch,
        canvas,
        BoxShape {
            frame,
            ..Default::default()
        },
        |_| {
            let mut path = Path(moved(frame.x, frame.y).then(canvas.t));
            let angle = canvas.t.b.atan2(canvas.t.a) * 180. / std::f64::consts::PI + 90.;
            let [mut first, mut last] = wave.colors;
            first[3] = 1.;
            last[3] = 1.;
            for (i, crest) in wave.crests.iter().enumerate() {
                if !path.crest(wave, i, crest, frame.width, canvas.alpha) { continue; }
                host::loom_path_close();
                let [from, to] = crest.range;
                let span = (to - from).max(0.001);
                let alpha = crest.opacity * canvas.alpha;
                host::loom_gradient(angle as f32);
                host::loom_gradient_stop((-from / span) as f32, packed(first, alpha));
                host::loom_gradient_stop(
                    ((frame.width * 2. - from) / span) as f32,
                    packed(last, alpha),
                );
                host::loom_path_fill(0, false);
            }
            Ok(())
        },
    )
}

pub(super) fn draw(
    batch: &mut Batch<'_>,
    canvas: Canvas,
    frame: Frame,
    wave: &Sample,
) -> Result<(), Error> {
    if frame.width <= 0. || frame.height <= 0. {
        return Ok(());
    }
    if canvas.alpha < 1. && layer::loom_fade_begin() {
        let result = paint(
            batch,
            Canvas {
                alpha: 1.,
                ..canvas
            },
            frame,
            wave,
        );
        let done = layer::loom_fade_end(canvas.alpha as f32);
        result?;
        if done {
            return Ok(());
        }
    }
    paint(batch, canvas, frame, wave)
}
