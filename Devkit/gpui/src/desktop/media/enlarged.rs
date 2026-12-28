use super::super::{
    image_cache::{premultiplied, sweep_vec},
    stage::snapped,
};
use gpui::{Along, Axis, Bounds, DevicePixels, Pixels, RenderImage, Size, Window, point, px};
use std::{ops::Range, sync::Arc};

const LEAST_PIXELS: usize = 1 << 14;
const MOST_PIXELS: usize = 1 << 22;
const LEAST_GROWTH: f32 = 2.;
const STILL_FRAMES: u32 = 8;

struct Side {
    texels: usize,
    start: f32,
    extent: f32,
}

impl Side {
    fn new(visible: [Pixels; 2], image: [Pixels; 2], texels: usize) -> Self {
        let [start, extent] = [visible[0] - image[0], visible[1]].map(|length| length / image[1] * texels as f32);
        Self { texels, start, extent }
    }

    fn cuts_a_texel(&self) -> bool {
        let (end, texels) = (self.start + self.extent, self.texels as f32);
        self.start < texels - 0.5 && end > 0.5 && (self.start.fract() != 0. || end.fract() != 0.)
    }

    fn whole_texels(&self) -> Range<usize> {
        let start = (self.start.round() as usize).min(self.texels - 1);
        start..start + (self.extent.round() as usize).clamp(1, self.texels - start)
    }
}

struct Position {
    first: usize,
    second: usize,
    weight: u32,
}

#[derive(PartialEq)]
struct Span {
    texels: Range<usize>,
    place: Range<i32>,
    seen: Range<i32>,
}

impl Span {
    fn both(bounds: Bounds<Pixels>, image: Bounds<Pixels>, texels: Size<DevicePixels>, scale: f32) -> [Self; 2] {
        let visible = bounds.intersect(&image);
        let sides = [Axis::Horizontal, Axis::Vertical].map(|axis| {
            let side = |area: Bounds<Pixels>| [area.origin.along(axis), area.size.along(axis)];
            let [place, near] = [image, bounds].map(side).map(|[start, length]| snapped(start, scale) as i32..snapped(start + length, scale) as i32);
            let seen = near.start.max(place.start)..near.end.min(place.end);
            (Side::new(side(visible), side(image), texels.along(axis).0 as usize), place, seen)
        });
        let whole = visible == image || sides.iter().any(|(side, ..)| side.cuts_a_texel());
        sides.map(|(side, place, seen)| match whole {
            true => Self { texels: 0..side.texels, place, seen },
            false => Self { texels: side.whole_texels(), place: seen.clone(), seen },
        })
    }

    fn positions(&self) -> impl Iterator<Item = Position> {
        let (count, length) = (self.texels.len(), self.place.len() as f32);
        self.seen.clone().map(move |pixel| {
            let at = (pixel as f32 + 0.5 - self.place.start as f32) / length * count as f32;
            let fixed = (at.clamp(0.5, count as f32 - 0.5) * 256.) as usize - 128;
            let first = fixed >> 8;
            Position { first: self.texels.start + first, second: self.texels.start + (first + 1).min(count - 1), weight: fixed as u32 & 255 }
        })
    }
}

fn mix(one: u32, other: u32, weight: u32) -> u32 {
    let pair = |one: u32, other: u32| (((one & 0xff_00ff) * (256 - weight) + (other & 0xff_00ff) * weight + 0x80_0080) >> 8) & 0xff_00ff;
    pair(one, other) | (pair(one >> 8, other >> 8) << 8)
}

fn enlarge(texels: &[u32], width: usize, [across, down]: &[Span; 2]) -> Vec<u8> {
    let columns: Vec<_> = across.positions().collect();
    let wide = |row: usize| -> Vec<u8> {
        let texels = &texels[row * width..][..width];
        columns.iter().flat_map(|at| mix(texels[at.first], texels[at.second], at.weight).to_le_bytes()).collect()
    };
    let mut bytes = vec![0; columns.len() * down.seen.len() * 4];
    let mut rows = (usize::MAX, [Vec::new(), Vec::new()]);
    for (at, line) in down.positions().zip(bytes.chunks_exact_mut((columns.len() * 4).max(1))) {
        if rows.0 != at.first {
            rows = (at.first, [at.first, at.second].map(wide));
        }
        let ([above, below], weight) = (&rows.1, at.weight as u16);
        for ((byte, above), below) in line.iter_mut().zip(above).zip(below) {
            *byte = ((u16::from(*above) * (256 - weight) + u16::from(*below) * weight + 128) >> 8) as u8;
        }
    }
    bytes
}

fn grows(source: &RenderImage, image: Bounds<Pixels>, scale: f32) -> bool {
    let size = source.size(0);
    let grows = |length: Pixels, texels: DevicePixels| texels.0 > 0 && f32::from(length) * scale >= texels.0 as f32 * LEAST_GROWTH;
    grows(image.size.width, size.width) && grows(image.size.height, size.height)
}

pub struct Ground<'a> {
    source: &'a RenderImage,
    spans: [Span; 2],
}

impl<'a> Ground<'a> {
    pub fn new(area: Bounds<Pixels>, source: &'a RenderImage, bounds: Bounds<Pixels>, image: Bounds<Pixels>, scale: f32) -> Option<Self> {
        if !grows(source, image, scale) {
            return None;
        }
        let mut spans = Span::both(bounds, image, source.size(0), scale);
        for (span, axis) in spans.iter_mut().zip([Axis::Horizontal, Axis::Vertical]) {
            let start = area.origin.along(axis);
            let [start, end] = [start, start + area.size.along(axis)].map(|edge| snapped(edge, scale) as i32);
            if start < span.seen.start || end > span.seen.end {
                return None;
            }
            (span.place, span.seen) = (span.place.start - start..span.place.end - start, 0..end - start);
        }
        Some(Self { source, spans })
    }

    pub fn size(&self) -> [u32; 2] {
        self.spans.each_ref().map(|span| span.seen.len() as u32)
    }

    pub fn key(&self) -> Vec<u32> {
        self.spans.iter().flat_map(|Span { texels, place, seen }| [texels.start as u32, texels.end as u32, place.start as u32, place.end as u32, seen.end as u32]).collect()
    }

    pub fn colors(&self) -> Option<Vec<u8>> {
        let texels = self.source.as_bytes(0)?.as_chunks::<4>().0;
        if texels.iter().any(|texel| texel[3] != 255) {
            return None;
        }
        let texels: Vec<_> = texels.iter().map(|texel| u32::from_le_bytes(*texel)).collect();
        Some(enlarge(&texels, self.source.size(0).width.0 as usize, &self.spans))
    }
}

struct Held {
    source: Arc<RenderImage>,
    spans: [Span; 2],
    image: Option<Arc<RenderImage>>,
    frames: u32,
    painted: bool,
}

impl Held {
    fn pixels(&self) -> usize {
        self.spans.iter().map(|span| span.seen.len()).product()
    }

    fn enlarge(&self) -> Option<Arc<RenderImage>> {
        let texels = self.source.as_bytes(0)?.as_chunks::<4>().0;
        if texels.iter().any(|texel| texel[3] != 255) {
            return None;
        }
        let texels: Vec<_> = texels.iter().map(|texel| u32::from_le_bytes(*texel)).collect();
        let width = self.source.size(0).width.0 as usize;
        let [across, down] = self.spans.each_ref().map(|span| span.seen.len() as u32);
        premultiplied(across, down, enlarge(&texels, width, &self.spans))
    }
}

#[derive(Default)]
pub struct Enlarged {
    held: Vec<Held>,
    wanted: Option<bool>,
}

impl Enlarged {
    pub fn sweep(&mut self, retired: &mut Vec<Arc<RenderImage>>) {
        sweep_vec(&mut self.held, |held| std::mem::take(&mut held.painted), |held| retired.extend(held.image));
    }

    pub fn ask(&mut self, window: &Window) -> bool {
        if self.wanted.is_none() {
            self.wanted = window.gpu_specs().map(|specs| specs.driver_name == "gpui_renderer_cpu");
        }
        self.is_wanted()
    }

    pub fn is_wanted(&self) -> bool {
        self.wanted == Some(true)
    }

    pub fn find(&mut self, source: &Arc<RenderImage>, bounds: Bounds<Pixels>, image: Bounds<Pixels>, window: &Window) -> Option<(Bounds<Pixels>, Arc<RenderImage>)> {
        let scale = window.scale_factor();
        if !self.ask(window) || !grows(source, image, scale) {
            return None;
        }
        let spans = Span::both(bounds, image, source.size(0), scale);
        let Some(at) = self.held.iter().position(|held| Arc::ptr_eq(&held.source, source) && held.spans == spans) else {
            let held = Held { source: Arc::clone(source), spans, image: None, frames: 1, painted: true };
            if (LEAST_PIXELS..=MOST_PIXELS).contains(&held.pixels()) {
                self.held.push(held);
            }
            return None;
        };
        let used: usize = self.held.iter().filter(|held| held.image.is_some()).map(Held::pixels).sum();
        let held = &mut self.held[at];
        if !std::mem::replace(&mut held.painted, true) {
            held.frames = held.frames % STILL_FRAMES + 1;
            if held.frames == STILL_FRAMES && held.image.is_none() && used + held.pixels() <= MOST_PIXELS {
                held.image = held.enlarge();
            }
        }
        let image = Arc::clone(held.image.as_ref()?);
        let [across, down] = held.spans.each_ref().map(|span| &span.seen);
        let corner = |x: i32, y: i32| point(px(x as f32 / scale), px(y as f32 / scale));
        Some((Bounds::from_corners(corner(across.start, down.start), corner(across.end, down.end)), image))
    }
}

#[cfg(test)]
pub(in crate::desktop) mod tests {
    use super::{super::{Draw, pixels, tests::exclusive}, *};
    use gpui::{AnyWindowHandle, AppContext, Context, Corners, Empty, IntoElement, Render, Styled, TestAppContext, canvas, size};
    use gpui_renderer_cpu::CpuHeadlessRenderer;
    use std::{cell::RefCell, rc::Rc};

    pub struct Random(pub u32);

    impl Random {
        pub fn below(&mut self, limit: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) % limit
        }

        pub fn between(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * self.below(10_000) as f32 / 10_000.
        }

        pub fn picture(&mut self, width: u32, height: u32) -> Arc<RenderImage> {
            let bytes = (0..width * height).flat_map(|_| [self.below(256) as u8, self.below(256) as u8, self.below(256) as u8, 255]).collect();
            picture(width, height, bytes)
        }
    }

    fn picture(width: u32, height: u32, bytes: Vec<u8>) -> Arc<RenderImage> {
        crate::desktop::image_cache::straight(width, height, bytes).unwrap()
    }

    fn area([x, y, width, height]: [f32; 4]) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn draw(data: &Arc<RenderImage>, bounds: [f32; 4], image: [f32; 4]) -> Draw {
        Draw { bounds: area(bounds), image: area(image), radii: Corners::default(), opacity: 1., data: Arc::clone(data) }
    }

    struct Screen(Rc<RefCell<Vec<Draw>>>);

    impl Render for Screen {
        fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
            let draws = Rc::clone(&self.0);
            canvas(|_, _, _| Empty, move |_, _, window, _| draws.borrow().iter().for_each(|draw| draw.paint(window))).size_full()
        }
    }

    pub struct Shown {
        cx: TestAppContext,
        window: AnyWindowHandle,
        draws: Rc<RefCell<Vec<Draw>>>,
    }

    impl Shown {
        pub fn new(scale: f32, wanted: bool) -> Self {
            pixels::reset();
            want(wanted);
            let draws = Rc::default();
            let cx = TestAppContext::builder().with_renderer_factory(|| Ok(Some(Box::new(CpuHeadlessRenderer::new())))).build();
            let screen = Screen(Rc::clone(&draws));
            let window = cx.open_headless_window(size(px(180.), px(170.)), |_, cx| cx.new(|_| screen)).unwrap().into();
            let mut shown = Self { cx, window, draws };
            shown.scale(scale);
            shown
        }

        fn scale(&mut self, scale: f32) {
            self.cx.platform().window(self.window).unwrap().simulate_scale_factor_change(scale);
        }

        pub fn frame(&mut self, draws: Vec<Draw>) -> Vec<u8> {
            self.draws.replace(draws);
            self.cx.update_window(self.window, |_, window, cx| {
                super::super::sweep(cx, window);
                window.refresh();
                window.draw(cx).clear(cx);
                window.render_to_image().unwrap().into_bytes()
            }).unwrap()
        }
    }

    fn settle(shown: &mut Shown, draws: impl Fn() -> Vec<Draw>) -> Vec<Vec<u8>> {
        let frames = (0..STILL_FRAMES + 2).map(|_| shown.frame(draws())).collect();
        assert!(shown.frame(draws()) == shown.frame(draws()));
        frames
    }

    pub fn want(wanted: bool) {
        pixels::with_enlarged(|enlarged| enlarged.wanted = Some(wanted));
    }

    fn sizes() -> Vec<usize> {
        pixels::with_enlarged(|enlarged| enlarged.held.iter().filter(|held| held.image.is_some()).map(Held::pixels).collect())
    }

    #[test]
    fn a_still_picture_looks_the_same_enlarged_once_as_enlarged_by_the_renderer() {
        let _guard = exclusive();
        let mut random = Random(7);
        for case in 0..80 {
            let scale = [1., 1.25, 1.5, 2.][case % 4];
            let mut shown = Shown::new(scale, true);
            let least = if case % 3 == 2 { 6 } else { 1 };
            let (width, height) = (least + random.below(24), least + random.below(24));
            let data = random.picture(width, height);
            let whole = [random.between(-40., 30.), random.between(-40., 30.), random.between(200., 240.), random.between(200., 240.)];
            let bounds = match case % 3 {
                0 => whole,
                1 => [random.between(0., 30.), random.between(0., 30.), random.between(130., 200.), random.between(130., 200.)],
                _ => {
                    let cell = [whole[2] / width as f32, whole[3] / height as f32];
                    [whole[0] + cell[0], whole[1] + cell[1], whole[2] - 2. * cell[0], whole[3] - 2. * cell[1]]
                }
            };
            let frames = settle(&mut shown, || vec![draw(&data, bounds, whole)]);
            assert_eq!(sizes().len(), 1, "case {case}");
            assert!(frames.iter().all(|frame| *frame == frames[0]), "case {case}: {width} x {height} at {whole:?} in {bounds:?}, scale {scale}");
        }
        pixels::reset();
    }

    #[test]
    fn only_a_picture_that_stays_is_enlarged_and_it_goes_with_the_picture() {
        let _guard = exclusive();
        let mut shown = Shown::new(1., true);
        let data = Random(3).picture(12, 16);
        let at = |x: f32, width: f32| vec![draw(&data, [0., 0., 200., 200.], [x, -9., width, 230.])];
        for step in 0..3 {
            for _ in 1..STILL_FRAMES {
                shown.frame(at(-10. - step as f32, 220.));
            }
            assert!(sizes().is_empty());
        }
        for step in 0..3 * STILL_FRAMES {
            shown.frame(at(-10., 230. + step as f32));
            assert!(sizes().is_empty());
        }
        settle(&mut shown, || at(-10., 220.));
        assert_eq!(sizes(), [200 * 200]);
        shown.scale(2.);
        settle(&mut shown, || at(-10., 220.));
        assert_eq!(sizes(), [400 * 400]);
        shown.frame(Vec::new());
        assert_eq!(pixels::sweep().len(), 1);
        assert!(pixels::with_enlarged(|enlarged| enlarged.held.is_empty()));
        pixels::reset();
    }

    #[test]
    fn new_colors_at_the_same_place_are_shown_at_once() {
        let _guard = exclusive();
        let mut random = Random(5);
        let place = [0., 0., 200., 200.];
        let (first, second) = (random.picture(9, 9), random.picture(9, 9));
        let expected = Shown::new(1., false).frame(vec![draw(&second, place, place)]);
        let mut shown = Shown::new(1., true);
        settle(&mut shown, || vec![draw(&first, place, place)]);
        assert!(settle(&mut shown, || vec![draw(&second, place, place)]).iter().all(|frame| *frame == expected));
        assert_eq!(sizes().len(), 1);
        pixels::reset();
    }

    #[test]
    fn a_faded_picture_under_a_rounded_one_looks_the_same() {
        let _guard = exclusive();
        let data = Random(11).picture(10, 10);
        let place = [0., 0., 200., 200.];
        let draws = || {
            let faded = Draw { opacity: 0.4, ..draw(&data, place, [-7., -7., 214., 214.]) };
            let rounded = Draw { radii: Corners::all(px(30.)), ..draw(&data, [40., 40., 150., 150.], [40., 40., 150., 150.]) };
            vec![draw(&data, place, place), faded, rounded]
        };
        let expected = Shown::new(1., false).frame(draws());
        let mut shown = Shown::new(1., true);
        assert!(settle(&mut shown, draws).iter().all(|frame| *frame == expected));
        assert_eq!(sizes().len(), 2);
        pixels::reset();
    }

    #[test]
    fn equal_pictures_share_one_and_many_stay_within_the_limit() {
        let _guard = exclusive();
        let mut random = Random(13);
        let place = [0., 0., 200., 200.];
        let data = random.picture(8, 8);
        settle(&mut Shown::new(1., true), || vec![draw(&data, place, place), draw(&data, place, place)]);
        assert_eq!(sizes(), [200 * 200]);
        let many: Vec<_> = (0..5).map(|_| draw(&random.picture(8, 8), [0., 0., 300., 260.], [0., 0., 300., 260.])).collect();
        let mut shown = Shown::new(4., true);
        shown.cx.update_window(shown.window, |_, window, cx| {
            for _ in 0..STILL_FRAMES {
                super::super::sweep(cx, window);
                many.iter().for_each(|draw| drop(pixels::enlarged(draw, window)));
            }
        }).unwrap();
        assert_eq!(sizes(), [1200 * 1040; 3]);
        assert!(sizes().iter().sum::<usize>() <= MOST_PIXELS);
        pixels::reset();
    }

    #[test]
    fn small_shrunk_and_clear_pictures_and_other_renderers_keep_nothing() {
        let _guard = exclusive();
        let mut random = Random(17);
        let place = [0., 0., 200., 200.];
        let clear = picture(2, 1, vec![9, 9, 9, 255, 0, 0, 0, 254]);
        for (data, place, wanted) in [
            (random.picture(8, 8), [0., 0., 90., 90.], true),
            (random.picture(150, 150), place, true),
            (clear, place, true),
            (random.picture(8, 8), place, false),
        ] {
            let mut shown = Shown::new(1., wanted);
            settle(&mut shown, || vec![draw(&data, place, place)]);
            assert!(sizes().is_empty());
        }
        pixels::reset();
    }
}
