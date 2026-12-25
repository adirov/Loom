use super::{
    passes,
    shade::{Content, Shade},
    shader::{self, Color},
    shader_code::{Frame, Grid, Pictures, Program},
    shader_texture,
    stage::soft::round_channel,
    text::finite,
};
use safer_ffi::prelude::*;
use std::{array::from_fn, cell::RefCell, collections::{BTreeMap, HashMap}, rc::Rc, sync::{Arc, Mutex, MutexGuard, PoisonError}};

const MAX_PROGRAMS: usize = 256;
const MAX_WORK: u64 = 40_000_000;
const MOVING_WORK: u64 = 2_000_000;
const STILL_WORK: u64 = 6_000_000;
const CELLS: f32 = 6.;

#[derive(Default)]
struct Store {
    programs: HashMap<u32, Rc<Program>>,
    last: u32,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::default();
}

#[derive(Clone)]
struct Surface {
    program: Arc<Program>,
    inputs: shader_texture::Inputs,
}

static SURFACES: Mutex<BTreeMap<u32, Surface>> = Mutex::new(BTreeMap::new());

fn surfaces() -> MutexGuard<'static, BTreeMap<u32, Surface>> {
    SURFACES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn program(id: u32) -> Option<Rc<Program>> {
    STORE.with_borrow(|s| s.programs.get(&id).cloned())
}

fn draw(program: &Program, frame: &Frame, grid: &Grid, pictures: Pictures<'_>, each: impl Fn([f32; 4]) -> [f32; 4] + Sync, swaps: bool, covers: bool) -> Option<Vec<u8>> {
    (program.work(grid.columns, grid.rows) <= MAX_WORK).then(|| {
        program.draw(frame, grid, pictures, |color| {
            let [r, g, b, a] = each(color).map(|v| round_channel(v.clamp(0., 1.) * 255.));
            let most = if covers { a } else { 255 };
            let [r, g, b] = [r.min(most), g.min(most), b.min(most)];
            if swaps { [b, g, r, a] } else { [r, g, b, a] }
        })
    })
}

pub fn finest(id: u32, size: [f32; 2], moves: bool) -> f32 {
    let work = if moves { MOVING_WORK } else { STILL_WORK };
    program(id).map_or(f32::INFINITY, |program| (work as f32 / program.work_per_pixel() / (size[0] * size[1])).sqrt())
}

pub fn effect(id: u32, shade: &Shade<'_>, content: &Content<'_>) -> Option<Vec<u8>> {
    let program = program(id)?;
    let frame = Frame { size: shade.size, time: shade.time, arguments: shade.arguments };
    let grid = Grid { columns: content.columns, rows: content.rows, origin: content.origin, density: content.density };
    let moves = program.moves_pixels();
    draw(&program, &frame, &grid, Pictures { content: Some(content), source: Some(content), inputs: shade.inputs.each_ref().map(Option::as_ref) }, |color| if moves { content.sample([color[0], color[1]]) } else { color }, false, true)
}

#[ffi_export]
pub fn loom_program_open(words: c_slice::Ref<'_, u32>) -> u32 {
    STORE.with_borrow_mut(|s| {
        if s.programs.len() >= MAX_PROGRAMS {
            return 0;
        }
        let Some(program) = Program::new(&words).filter(|program| !program.is_surface) else { return 0 };
        s.last = s.last.checked_add(1).unwrap_or(1);
        s.programs.insert(s.last, Rc::new(program));
        s.last
    })
}

#[ffi_export]
pub fn loom_program_close(program: u32) {
    STORE.with_borrow_mut(|s| s.programs.remove(&program));
}

#[ffi_export]
pub fn loom_surface_open(words: c_slice::Ref<'_, u32>) -> u32 {
    let mut surfaces = surfaces();
    let Some(id) = (1..=MAX_PROGRAMS as u32).find(|id| !surfaces.contains_key(id)) else { return 0 };
    let Some(program) = Program::new(&words).filter(|program| program.is_surface && program.cost <= MAX_WORK) else { return 0 };
    surfaces.insert(id, Surface { program: Arc::new(program), inputs: Default::default() });
    id
}

#[ffi_export]
pub fn loom_surface_close(surface: u32) {
    surfaces().remove(&surface);
}

#[ffi_export]
pub fn loom_surface_clear(surface: u32) {
    if let Some(surface) = surfaces().get_mut(&surface) {
        surface.inputs = Default::default();
    }
}

#[ffi_export]
pub fn loom_surface_level(surface: u32, slot: u32, wrap: u32, linear: bool, columns: u32, rows: u32, rgba: c_slice::Ref<'_, u8>, numbers: c_slice::Ref<'_, f32>) -> bool {
    surfaces().get_mut(&surface).and_then(|surface| surface.inputs.get_mut(slot as usize)).is_some_and(|held| shader_texture::Texture::add(held, wrap, linear, [columns as usize, rows as usize], &rgba, &numbers))
}

#[ffi_export]
pub fn loom_surface_colors(surface: u32, settings: c_slice::Ref<'_, f32>, values: c_slice::Ref<'_, f32>, mut rgb: c_slice::Mut<'_, f32>) -> bool {
    let held = surfaces().get(&surface).cloned();
    held.is_some_and(|held| held.program.surface(&held.inputs, &settings, &values, &mut rgb))
}

#[ffi_export]
pub fn loom_program_cost(id: u32) -> f32 {
    program(id).map_or(f32::INFINITY, |program| program.work_per_pixel())
}

#[ffi_export]
pub fn loom_program_work_done(id: u32, columns: u32, rows: u32) -> f32 {
    program(id).map_or(0., |program| program.work_done(columns as usize, rows as usize))
}

#[ffi_export]
pub fn loom_program_picture(id: u32, time: f32, across: f32, down: f32, columns: u32, height: u32, top: u32, before: c_slice::Ref<'_, u8>, before_columns: u32, covers: bool, mut bgra: c_slice::Mut<'_, u8>) -> bool {
    let (size, arguments, inputs) = ([across, down].map(finite), shader::arguments(), shader_texture::inputs());
    let columns = columns as usize;
    let rows = bgra.len() / 4 / columns.max(1);
    if columns == 0 || rows == 0 || bgra.len() != columns * rows * 4 || (top as usize).saturating_add(rows) > height as usize || !size.iter().all(|v| *v > 0.) {
        return false;
    }
    let grid = Grid { columns, rows, origin: [0., -(top as f32)], density: [columns as f32 / size[0], height as f32 / size[1]] };
    let frame = Frame { size, time: finite(time), arguments };
    let pixels: Vec<[u8; 4]> = before.as_chunks::<4>().0.iter().map(|[b, g, r, a]| [*r, *g, *b, *a]).collect();
    let before = content(&pixels, before_columns as usize, size);
    let shown = program(id).and_then(|program| {
        let moves = program.moves_pixels();
        let pictures = Pictures { content: before.as_ref(), source: None, inputs: inputs.each_ref().map(Option::as_ref) };
        draw(&program, &frame, &grid, pictures, |color| if moves { before.as_ref().map_or([0.; 4], |before| before.sample([color[0], color[1]])) } else { color }, true, covers)
    });
    let Some(shown) = shown else { return false };
    bgra.copy_from_slice(&shown);
    true
}

fn content(pixels: &[[u8; 4]], columns: usize, size: [f32; 2]) -> Option<Content<'_>> {
    let rows = pixels.len().checked_div(columns)?;
    (rows > 0 && rows * columns == pixels.len()).then(|| Content { pixels, columns, rows, origin: [0.; 2], density: [columns as f32 / size[0], rows as f32 / size[1]] })
}

fn taps(from: usize, to: usize, goes_on: bool) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    (0..to).map(|at| {
        if from <= to {
            let place = (at as f32 + 0.5) * step - 0.5;
            let place = if goes_on { place } else { place.clamp(0., (from - 1) as f32) };
            let first = (place as usize).min(from.saturating_sub(2));
            let right = place - first as f32;
            return (first, if from == 1 { vec![1.] } else { vec![1. - right, right] });
        }
        let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
        let first = (start as usize).min(from - 1);
        let last = (end.ceil() as usize).clamp(first + 1, from);
        let covered: Vec<f32> = (first..last).map(|i| (end.min((i + 1) as f32) - start.max(i as f32)).max(0.)).collect();
        let sum: f32 = covered.iter().sum();
        (first, covered.into_iter().map(|part| part / sum).collect())
    }).collect()
}

pub fn resized(cells: Vec<Color>, columns: usize, [wide, high]: [usize; 2], goes_on: bool) -> Vec<Color> {
    let rows = cells.len() / columns;
    if (columns, rows) == (wide, high) {
        return cells;
    }
    let across = taps(columns, wide, goes_on);
    let mut lines: Vec<Color> = Vec::with_capacity(wide * rows);
    for row in cells.chunks_exact(columns) {
        lines.extend(across.iter().map(|(first, weights)| -> Color { from_fn(|i| weights.iter().zip(&row[*first..]).map(|(weight, cell)| weight * cell[i]).sum()) }));
    }
    taps(rows, high, goes_on).iter().flat_map(|(first, weights)| {
        let lines = &lines[first * wide..];
        (0..wide).map(move |x| -> Color { from_fn(|i| weights.iter().zip(lines[x..].iter().step_by(wide)).map(|(weight, line)| weight * line[i]).sum()) })
    }).collect()
}

#[ffi_export]
pub fn loom_program_blur(across: f32, down: f32, pass: c_slice::Ref<'_, f32>, columns: u32, before: c_slice::Ref<'_, u8>, before_columns: u32, mut out: c_slice::Mut<'_, u8>) -> bool {
    let size = [across, down].map(finite);
    let (before, columns, before_columns) = (before.as_chunks::<4>().0, columns as usize, before_columns as usize);
    let rows = out.len() / 4 / columns.max(1);
    let whole = |bytes: usize, columns: usize| {
        let rows = bytes / 4 / columns.max(1);
        shader_texture::fits(columns, rows) && bytes == columns * rows * 4
    };
    if !whole(before.len() * 4, before_columns) || !whole(out.len(), columns) || !size.iter().all(|v| *v > 0.) {
        return false;
    }
    let pass_values: Vec<f32> = pass.iter().copied().map(finite).collect();
    let mut passes = passes::read(&pass_values);
    let Some(pass) = passes.first_mut() else { return false };
    let radius = [pass_values.first(), pass_values.get(1)].map(|radius| radius.copied().unwrap_or(0.).clamp(0., 100.));
    let enough = from_fn(|axis| [columns, rows][axis].min((CELLS * size[axis] / radius[axis]).ceil().max(1.) as usize) as u32);
    let small = pass.fill_size(size, enough).map(|side| side as usize);
    let density = from_fn(|axis| small[axis] as f32 / size[axis]);
    let mut cells: Vec<Color> = before.iter().map(|pixel| pixel.map(|v| f32::from(v) / 255.)).collect();
    pass.prepare(&mut cells, before_columns, size);
    let soft = passes::run(resized(cells, before_columns, small, false), small[0], [0.; 2], density, size, &passes, true);
    out.copy_from_slice(&passes::bytes(&resized(soft, small[0], [columns, rows], true)));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::shade::Kind;

    const STILL: [u32; 30] = [1, 48, 44, 4, 1, 0x10000, 44, 0x3f80_0000, 0, 0, 0x10000, 45, 0, 0, 0, 0x10000, 46, 0, 0, 0, 0x10000, 47, 0x3f80_0000, 0, 0, 13, 0x10001, 44, 44, 0];

    fn red() -> Vec<u32> {
        [STILL.as_slice(), &[0, 13]].concat()
    }

    fn endless() -> Vec<u32> {
        let mut words = STILL.to_vec();
        words[1] = 49;
        words.extend([0].into_iter().chain([8, 48, 0, 1024, 1].repeat(4)).chain([13; 5]));
        words
    }

    fn picture(words: &[u32], columns: u32, length: usize, size: f32) -> Option<Vec<u8>> {
        let id = loom_program_open(words.into());
        assert!(id > 0);
        let mut out = vec![7; length];
        let drawn = loom_program_picture(id, 0., size, size, columns, (length / 4 / columns.max(1) as usize) as u32, 0, [].as_slice().into(), 0, true, out.as_mut_slice().into());
        loom_program_close(id);
        assert!(!loom_program_picture(id, 0., size, size, columns, (length / 4 / columns.max(1) as usize) as u32, 0, [].as_slice().into(), 0, true, out.as_mut_slice().into()));
        drawn.then_some(out)
    }

    #[test]
    fn a_fill_is_written_as_blue_green_red_alpha() {
        assert_eq!(picture(&red(), 3, 24, 5.), Some([0, 0, 255, 255].repeat(6)));
    }

    #[test]
    fn unusable_pictures_and_endless_programs_are_refused() {
        for (columns, length, size) in [(0, 24, 5.), (3, 23, 5.), (3, 0, 5.), (7, 24, 5.), (3, 24, 0.), (3, 24, f32::NAN)] {
            assert!(picture(&red(), columns, length, size).is_none(), "{columns} {length} {size}");
        }
        assert!(picture(&endless(), 2, 16, 5.).is_none());
        assert_eq!(loom_program_cost(0), f32::INFINITY);
        assert_eq!(loom_program_open([1_u32, 2].as_slice().into()), 0);
    }

    #[test]
    fn a_blur_between_passes_takes_any_smaller_size() {
        let halves: Vec<u8> = (0..8 * 4).flat_map(|at| if at % 8 < 4 { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
        let blur = |radius: f32, columns: u32, length: usize, before: &[u8], before_columns: u32| {
            let mut out = vec![7; length];
            let pass = [radius, radius, 1., 0., 0., 0., 0.];
            loom_program_blur(8., 4., pass.as_slice().into(), columns, before.into(), before_columns, out.as_mut_slice().into()).then_some(out)
        };
        assert_eq!(blur(0., 8, 128, &halves, 8), Some(halves.clone()));
        assert_eq!(blur(0., 4, 32, &halves, 8), Some([[0, 0, 255, 255], [0, 0, 255, 255], [255, 0, 0, 255], [255, 0, 0, 255]].concat().repeat(2)));
        let middle = blur(0., 3, 12, &halves, 8).unwrap()[4..8].to_vec();
        assert!(middle.iter().zip([128_u8, 0, 128, 255]).all(|(a, b)| a.abs_diff(b) <= 1), "{middle:?}");
        let soft = blur(1., 8, 128, &halves, 8).unwrap();
        assert!(soft.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255 && (254..=256).contains(&(u32::from(pixel[0]) + u32::from(pixel[2])))));
        assert!(soft[0] < 5 && (50..128).contains(&soft[12]) && soft[28] > 250);
        for (columns, length, before, before_columns) in [(4096, 65_536, 128, 8), (0, 32, 128, 8), (4, 31, 128, 8), (4, 0, 128, 8), (4, 32, 127, 8), (4, 32, 128, 7), (4, 32, 128, 0), (4, 32, 0, 8)] {
            assert!(blur(1., columns, length, &halves[..before], before_columns).is_none(), "{columns} {length} {before} {before_columns}");
        }
    }

    fn blurred(columns: usize, rows: usize, radius: [f32; 2], linear: bool, color: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let pixels: Vec<u8> = (0..columns * rows).flat_map(|at| [color(at % columns, at / columns); 3].into_iter().chain([255])).collect();
        let mut out = vec![0; pixels.len()];
        let pass = [radius[0], radius[1], if linear { 3. } else { 1. }, 0., 0., 0., 0.];
        assert!(loom_program_blur(columns as f32, rows as f32, pass.as_slice().into(), columns as u32, pixels.as_slice().into(), columns as u32, out.as_mut_slice().into()));
        out.into_iter().step_by(4).collect()
    }

    #[test]
    fn a_wide_blur_counts_every_pixel_of_odd_sides_and_of_one_axis() {
        for (columns, rows, linear) in [(101, 100, false), (100, 101, false), (101, 101, false), (1023, 7, false), (640, 64, false), (101, 100, true), (100, 101, true), (1023, 7, true)] {
            let grey = if linear { 188 } else { 128 };
            for radius in [[100., 100.], [100., 0.], [60., 0.]] {
                let shown = blurred(columns, rows, radius, linear, |x, _| if x % 2 == 0 { 255 } else { 0 });
                assert!(shown.iter().all(|v| v.abs_diff(grey) <= 6), "{columns} {rows} {radius:?} {:?} {:?}", shown.iter().min(), shown.iter().max());
                let shown = blurred(rows, columns, [radius[1], radius[0]], linear, |_, y| if y % 2 == 0 { 255 } else { 0 });
                assert!(shown.iter().all(|v| v.abs_diff(grey) <= 6), "{rows} {columns} {radius:?} {:?} {:?}", shown.iter().min(), shown.iter().max());
            }
        }
    }

    #[test]
    fn a_wide_blur_keeps_the_edges_of_its_rectangle() {
        let (columns, rows) = (640, 64);
        let pixels: Vec<[u8; 4]> = (0..columns * rows).map(|at| if (103..297).contains(&(at % columns)) { [(at % columns - 103) as u8, 90, 200, 255] } else { [255; 4] }).collect();
        for values in [[40., 40., 5., 103., 0., 194., 64.], [90., 0., 7., 103., 5., 194., 40.], [40., 40., 4., 103., 0., 194., 64.], [30., 20., 0., 0., 0., 0., 0.]] {
            let sharp = passes::draw(&pixels, columns, [0.; 2], [1.; 2], [640., 64.], &passes::read(&values));
            let mut quick = vec![0; sharp.len()];
            assert!(loom_program_blur(640., 64., values.as_slice().into(), 640, pixels.as_flattened().into(), 640, quick.as_mut_slice().into()));
            let worst = sharp.iter().zip(&quick).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(4), "{worst:?} {values:?}");
        }
    }

    #[test]
    fn a_blurred_step_has_the_colors_of_metal() {
        let step = |linear: bool| blurred(8, 1, [1., 0.], linear, |x, _| if x < 4 { 0 } else { 255 });
        for (shown, expected) in [(step(false), [0, 1, 15, 77, 178, 240, 254, 255]), (step(true), [0, 14, 68, 149, 218, 248, 255, 255])] {
            assert!(shown.iter().zip(expected).all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 1), "{shown:?} {expected:?}");
        }
    }

    #[test]
    fn an_effect_that_never_ends_leaves_the_content() {
        let pixels = [[9, 9, 9, 255]; 16];
        let content = Content { pixels: &pixels, columns: 4, rows: 4, origin: [0.; 2], density: [1.; 2] };
        let draw = |words: &[u32]| {
            let id = loom_program_open(words.into());
            let kind = Kind::new((1 << 16) + id).unwrap();
            let shown = Shade { kind, time: 0., size: [4.; 2], arguments: [[0.; 4]; 8], starts: &[], columns: 0, passes: &[], inputs: shader_texture::Inputs::default() }.draw(&content);
            loom_program_close(id);
            shown
        };
        assert_eq!(draw(&red()), Some([255, 0, 0, 255].repeat(16)));
        assert!(draw(&endless()).is_none());
    }
}
