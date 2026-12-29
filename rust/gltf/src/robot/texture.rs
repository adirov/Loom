const WIDTH: usize = 256;
const HEIGHT: usize = 128;

fn panel(pixels: &mut [u8], rect: [f64; 4], r: f64, color: u32) {
    let [x, y, w, h] = rect;
    let [b, g, red, _] = color.to_le_bytes();
    for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
        let x = (f64::from((i % WIDTH) as u32) + 0.5 - x - w * 0.5).abs() - (w * 0.5 - r);
        let y = (f64::from((i / WIDTH) as u32) + 0.5 - y - h * 0.5).abs() - (h * 0.5 - r);
        let outside = (x.max(0.).powi(2) + y.max(0.).powi(2)).sqrt();
        let coverage = (0.5 - (outside + x.max(y).min(0.) - r)).clamp(0., 1.);
        for (old, component) in pixel.iter_mut().zip([b, g, red]) {
            *old =
                (f64::from(component) * coverage + f64::from(*old) * (1. - coverage)).round() as u8;
        }
    }
}

pub(super) fn face() -> Vec<u8> {
    let (w, h) = (WIDTH as f64, HEIGHT as f64);
    let mut pixels = [0xee, 0xe4, 0xdd, 0xff].repeat(WIDTH * HEIGHT);
    panel(&mut pixels, [0., 0., w, 15.], 0., 0xc5cedb);
    panel(&mut pixels, [0., 102., w, 8.], 0., 0xff8a3d);
    panel(
        &mut pixels,
        [0.35 * w, 0.30 * h, 0.30 * w, 0.34 * h],
        14.,
        0x1a2333,
    );
    for u in [0.445, 0.555] {
        panel(
            &mut pixels,
            [(u - 0.028) * w, 0.39 * h, 0.056 * w, 0.11 * h],
            4.,
            0x4de8ff,
        );
    }
    panel(&mut pixels, [120., 71., 15., 3.], 0., 0x2c9db5);
    loom_wire_bytes::encode_png(WIDTH as u32, HEIGHT as u32, &pixels).expect("fixed robot face")
}
