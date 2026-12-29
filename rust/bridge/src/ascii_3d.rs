#![forbid(unsafe_code)]

pub(crate) mod tilt;

use crate::{LoomBridgeAnswer, find, keep, read};
use loom_ascii_3d::{
    Analyzer, Cell, Composer, Config, Frame, Glyphs, Grid, Image, MAX_FINE_CELLS, Masks,
};
use std::sync::Mutex;

#[derive(Default)]
struct Pass {
    analyzer: Analyzer,
    composer: Composer,
    coarse: Vec<Cell>,
}

pub(crate) fn make() -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(Pass::default())))
}

pub(crate) fn bytes(id: u64) -> Option<usize> {
    let pass = find::<Mutex<Pass>>(id)?;
    let pass = pass.lock().ok()?;
    Some(pass.analyzer.bytes() + pass.composer.bytes() + pass.coarse.capacity() * size_of::<Cell>())
}

pub(crate) fn grid(settings: &[u32], budget: usize, output: &mut [u32]) -> bool {
    let &[width, height, scale, x, y, ref extra @ ..] = settings else {
        return false;
    };
    let config = Config {
        cell: [x, y].map(f32::from_bits),
        ..Config::default()
    };
    let drawable = [width as usize, height as usize];
    let scale = f32::from_bits(scale);
    let grid = match extra {
        [] => Grid::desktop(drawable, scale, &config, budget),
        &[pixel] => Grid::surface(drawable, scale, &config, budget, pixel),
        _ => None,
    };
    let Some(grid) = grid.filter(|_| output.len() == 6) else {
        return false;
    };
    for (dst, src) in output
        .iter_mut()
        .zip([grid.cell, grid.size, grid.scene].into_iter().flatten())
    {
        *dst = src as u32;
    }
    true
}

pub(crate) fn fine(
    [cw, ch, cols, rows, w, h]: [usize; 6],
    input: &[f32],
    output: &mut [f32],
) -> Option<usize> {
    let (rects, rest) = input.as_chunks::<4>();
    let (result, tail) = output.as_chunks_mut::<4>();
    if !rest.is_empty() || !tail.is_empty() || rects.len() > 32 {
        return None;
    }
    let grid = Grid {
        cell: [cw, ch],
        size: [cols, rows],
        scene: [w, h],
    };
    Some(grid.fine_rects([w, h], rects, result.try_into().ok()?))
}

pub(crate) fn sample(
    pixels: &[u8],
    width: usize,
    height: usize,
    u: f32,
    v: f32,
    output: &mut [f32],
) -> bool {
    let frame = Frame {
        width,
        height,
        pixels,
        ..Frame::default()
    };
    let Ok(rgb) = frame.sample_rgb(u, v) else {
        return false;
    };
    if output.len() != rgb.len() {
        return false;
    }
    output.copy_from_slice(&rgb);
    true
}

fn take<const N: usize>(words: &mut &[u32]) -> Option<[u32; N]> {
    let (head, tail) = words.split_first_chunk()?;
    *words = tail;
    Some(*head)
}

fn vectors(words: &mut &[u32], count: u32, storage: &mut [[f32; 4]; 8]) -> Option<usize> {
    let count = count as usize;
    for value in storage.get_mut(..count)? {
        *value = take(words)?.map(f32::from_bits);
    }
    Some(count)
}

fn glyphs(word: u32) -> Option<Glyphs> {
    let [ramp, water, grass, stars] = word.to_le_bytes();
    let g = Glyphs {
        ramp,
        water,
        grass,
        stars,
    };
    g.validate().ok()?;
    Some(g)
}

fn unpack(bytes: &[u8], cells: &mut [Cell]) -> Option<()> {
    if bytes.len() != std::mem::size_of_val(cells) {
        return None;
    }
    for (cell, &[r, g, b, glyph, x, y, z, mode]) in cells.iter_mut().zip(bytes.as_chunks::<8>().0) {
        *cell = Cell {
            ink: [r, g, b],
            glyph,
            paper: [x, y, z],
            mode,
        };
    }
    Some(())
}

fn pack(cells: &[Cell], bytes: &mut [u8]) -> Option<()> {
    if bytes.len() != std::mem::size_of_val(cells) {
        return None;
    }
    for (cell, slot) in cells.iter().zip(bytes.as_chunks_mut::<8>().0) {
        let Cell {
            ink: [r, g, b],
            glyph,
            paper: [x, y, z],
            mode,
        } = *cell;
        *slot = [r, g, b, glyph, x, y, z, mode];
    }
    Some(())
}

pub(crate) fn render(
    id: u64,
    mut words: &[u32],
    depth: &[f32],
    [pixels, info, alpha, small, parents, children]: [&[u8]; 6],
    output: &mut [u8],
) -> Option<()> {
    let [action, width, height, cols, rows] = take(&mut words)?.map(|v| v as usize);
    let [cw, ch, level, w, h, sw, sh] = take(&mut words)?.map(|v| v as usize);
    let [main, fine, flags, levels] = take(&mut words)?;
    let [background, fog_color, base, horizon, fog, outline_color] = take(&mut words)?;
    let [time, vignette, stars, hue_shift, shade] = take(&mut words)?.map(f32::from_bits);
    let [exposure, edge_threshold, glow, quiet, outline] = take(&mut words)?.map(f32::from_bits);
    let [focus, ground_dim, aerial, near, far, start, end] = take(&mut words)?.map(f32::from_bits);
    let [ns, nt, nr] = take(&mut words)?;
    let mut sets = [[0.; 4]; 8];
    let mut tints = [[0.; 4]; 8];
    let mut rects = [[0.; 4]; 8];
    let ns = vectors(&mut words, ns, &mut sets)?;
    let nt = vectors(&mut words, nt, &mut tints)?;
    let nr = vectors(&mut words, nr, &mut rects)?;
    if words.len() > 16 || levels > 64 || flags > 511 || !(1..=4).contains(&level) || action > 5 {
        return None;
    }
    let config = Config {
        edges: flags & 1 != 0,
        animate: flags & 2 != 0,
        crisp: flags & 4 != 0,
        background: (flags & 8 != 0).then_some(base),
        horizon: (flags & 16 != 0).then_some(horizon),
        fog_color: (flags & 32 != 0).then_some(fog),
        outline_color: (flags & 64 != 0).then_some(outline_color),
        fog: (flags & 128 != 0).then_some([near, far]),
        aerial_range: (flags & 256 != 0).then_some([start, end]),
        levels: levels as u8,
        palette: words,
        vignette,
        stars,
        hue_shift,
        shade,
        exposure,
        edge_threshold,
        glow,
        quiet,
        outline,
        focus,
        ground_dim,
        aerial,
        ..Config::default()
    };
    let (info, tail) = info.as_chunks::<4>();
    if !tail.is_empty() {
        return None;
    }
    let frame = Frame {
        width,
        height,
        cols,
        rows,
        cell: [cw, ch],
        time,
        background,
        fog_color,
        fine_level: level,
        pixels,
        info,
        depth,
        sets: &sets[..ns],
        tints: &tints[..nt],
        fine_rects: &rects[..nr],
        config,
    };
    let pass = find::<Mutex<Pass>>(id)?;
    let main = glyphs(main)?;
    if action == 5 {
        let block = frame.uniforms(main, [w, h]);
        let (bytes, tail) = output.as_chunks_mut::<4>();
        if !tail.is_empty() || bytes.len() != block.len() * 4 {
            return None;
        }
        for (dst, value) in bytes.iter_mut().zip(block.into_iter().flatten()) {
            *dst = value.to_ne_bytes();
        }
        return Some(());
    }
    frame.validate().ok()?;
    let fine = if fine == 0 { None } else { Some(glyphs(fine)?) };
    let mut pass = pass.lock().ok()?;
    let Pass {
        analyzer,
        composer,
        coarse,
    } = &mut *pass;
    let count = cols * rows;
    coarse
        .try_reserve_exact(count.saturating_sub(coarse.len()))
        .ok()?;
    coarse.resize(count, Cell::default());
    let mut supplied = Vec::new();
    let (coarse, detail) = match action {
        0 => {
            let detail = analyzer.analyze_detail(&frame, main, fine, coarse).ok()?;
            (&coarse[..], detail)
        }
        1 => {
            analyzer.analyze_cells(&frame, main, coarse).ok()?;
            return pack(coarse, output);
        }
        2 => {
            let table = analyzer.analyze(&frame, main, None, coarse).ok()?;
            return read(table.edges, output).then_some(());
        }
        3 => {
            unpack(parents, coarse)?;
            return pack(analyzer.refine(&frame, main, coarse).ok()?, output);
        }
        4 => {
            unpack(parents, coarse)?;
            let count = children.len() / 8;
            if count > MAX_FINE_CELLS * level * level {
                return None;
            }
            supplied.try_reserve_exact(count).ok()?;
            supplied.resize(count, Cell::default());
            unpack(children, &mut supplied)?;
            (&coarse[..], &supplied[..])
        }
        _ => return None,
    };
    let image = Image {
        frame: &frame,
        coarse,
        detail,
        atlas: Masks {
            slot: frame.cell,
            alpha,
        },
        fine: fine.map(|_| Masks {
            slot: [sw, sh],
            alpha: small,
        }),
    };
    composer.compose(&image, w, h, output).ok()
}
