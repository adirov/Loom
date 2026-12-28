use std::num::NonZero;
use std::sync::Mutex;
use std::thread::{Builder, Scope};

const AREA_PER_WORKER: usize = 1 << 18;
const MOST_WORKERS: usize = 8;

pub(crate) type Block<T, const LANES: usize> = [[T; 4]; LANES];

pub fn workers(area: usize, lines: usize) -> usize {
    let wanted = (area / AREA_PER_WORKER).min(lines).min(MOST_WORKERS);
    if wanted < 2 { 1 } else { wanted.min(std::thread::available_parallelism().map_or(1, NonZero::get)) }
}

pub fn share<T: Send>(parts: impl ExactSizeIterator<Item = T> + Send, workers: usize, work: impl Fn(T) + Sync) {
    if workers < 2 {
        return parts.for_each(work);
    }
    let helpers = parts.len().saturating_sub(1);
    let parts = Mutex::new(parts);
    let run = || {
        while let Some(part) = parts.lock().ok().and_then(|mut parts| parts.next()) {
            work(part);
        }
    };
    std::thread::scope(|scope| {
        let _ = (0..helpers).try_for_each(|_| start(scope, run));
        run();
    });
}

fn start<'scope>(scope: &'scope Scope<'scope, '_>, work: impl FnOnce() + Send + 'scope) -> std::io::Result<()> {
    #[cfg(test)]
    if !tests::granted() {
        return Err(std::io::ErrorKind::WouldBlock.into());
    }
    Builder::new().spawn_scoped(scope, work).map(drop)
}

fn strip_workers(pixels: usize, lines: usize, taps: usize) -> usize {
    let work = pixels.saturating_mul(2 + taps / 8);
    let strips = (pixels / (AREA_PER_WORKER / 2)).max(1);
    workers(work, lines.min(2 * strips))
}

pub(crate) fn across<T: Copy + Default + Send, const LANES: usize>(
    pixels: &mut [[T; 4]],
    width: usize,
    (before, after): (usize, usize),
    work: impl Fn(&mut [Block<T, LANES>], usize) + Sync,
) {
    let height = pixels.len() / width;
    let workers = strip_workers(pixels.len(), height.div_ceil(LANES), before + 1 + after);
    let share_of_lines = height.div_ceil(LANES).div_ceil(workers) * LANES;
    share(pixels.chunks_mut(share_of_lines * width), workers, |part| {
        let mut strip = vec![[[T::default(); 4]; LANES]; before + width + after];
        for lines in part.chunks_mut(LANES * width) {
            for (lane, line) in lines.chunks_exact(width).enumerate() {
                strip[before..].iter_mut().zip(line).for_each(|(block, &pixel)| block[lane] = pixel);
            }
            work(&mut strip, width);
            for (lane, line) in lines.chunks_exact_mut(width).enumerate() {
                line.iter_mut().zip(&strip).for_each(|(pixel, block)| *pixel = block[lane]);
            }
        }
    });
}

pub(crate) fn down<T: Copy + Default + Send, const LANES: usize>(
    pixels: &mut [[T; 4]],
    width: usize,
    (before, after): (usize, usize),
    work: impl Fn(&mut [Block<T, LANES>], usize) + Sync,
) {
    let height = pixels.len() / width;
    let workers = strip_workers(pixels.len(), width.div_ceil(LANES), before + 1 + after);
    let share_of_columns = width.div_ceil(LANES).div_ceil(workers) * LANES;
    let mut parts: Vec<Vec<&mut [[T; 4]]>> = Vec::new();
    parts.resize_with(width.div_ceil(share_of_columns), || Vec::with_capacity(height));
    for line in pixels.chunks_exact_mut(width) {
        parts.iter_mut().zip(line.chunks_mut(share_of_columns)).for_each(|(part, piece)| part.push(piece));
    }
    let copy = |out: &mut [[T; 4]], input: &[[T; 4]]| {
        if let (Some(out), Some(input)) = (out.first_chunk_mut::<LANES>(), input.first_chunk()) {
            *out = *input;
        } else {
            out.copy_from_slice(input);
        }
    };
    share(parts.into_iter(), workers, |mut part| {
        let mut strip = vec![[[T::default(); 4]; LANES]; before + height + after];
        for left in (0..part[0].len()).step_by(LANES) {
            let columns = left..(left + LANES).min(part[0].len());
            for (block, line) in strip[before..].iter_mut().zip(&part) {
                copy(&mut block[..columns.len()], &line[columns.clone()]);
            }
            work(&mut strip, height);
            for (line, block) in part.iter_mut().zip(&strip) {
                copy(&mut line[columns.clone()], &block[..columns.len()]);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    thread_local! {
        static GRANTED: Cell<usize> = const { Cell::new(usize::MAX) };
    }

    pub(super) fn granted() -> bool {
        GRANTED.with(|left| {
            let allowed = left.get() > 0;
            left.set(left.get().saturating_sub(1));
            allowed
        })
    }

    #[test]
    fn every_part_runs_once_whenever_the_system_refuses() {
        for given in [0, 1, 3, 7, usize::MAX] {
            GRANTED.with(|left| left.set(given));
            let runs: Vec<AtomicUsize> = (0..8).map(|_| AtomicUsize::new(0)).collect();
            super::share(runs.iter(), 8, |run| _ = run.fetch_add(1, Ordering::Relaxed));
            assert!(runs.iter().all(|run| run.load(Ordering::Relaxed) == 1), "{given} threads");
        }
    }
}
