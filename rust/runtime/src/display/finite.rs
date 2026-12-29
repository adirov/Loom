use super::{Loop, LoopPart};

#[derive(Debug, Default, PartialEq)]
pub(super) struct Tracks {
    pub rows: Vec<[f64; 7]>,
    pub end: f64,
    pub entrance: bool,
}

impl Tracks {
    pub fn scalar(&mut self, path: u8, start: f64, duration: f64, scale: f64, sample: impl Fn(f64) -> f64) {
        self.sample(path, start, duration, scale, |t| [sample(t)]);
    }

    pub fn sample<const N: usize>(&mut self, path: u8, start: f64, duration: f64, scale: f64, sample: impl Fn(f64) -> [f64; N]) {
        let at = self.rows.len();
        self.end = self.end.max(start + duration);
        self.rows.push([7., path.into(), 0., start, duration, 0., 1.]);
        let value = |t| sample(t * duration);
        let mut stack = [(0., [0.; N], 0., [0.; N], 0u8); 16];
        let mut top = 1usize;
        stack[0] = (0., value(0.), 1., value(1.), 0);
        let mut add = |time, v: [f64; N]| {
            let mut row = [8., time, 0., 0., 0., 1., 1.];
            row[2..2 + N].copy_from_slice(&v);
            self.rows.push(row);
        };
        add(0., stack[0].1);
        while top > 0 {
            top -= 1;
            let (a, from, b, to, depth) = stack[top];
            let mid = (a + b) * 0.5;
            let middle = value(mid);
            let split = |t: f64, point: [f64; N]| (0..N).any(|i| {
                let error = point[i] - (from[i] + (to[i] - from[i]) * t);
                error.abs() * scale > 0.04
            });
            if depth < 11 && (depth < 3 || split(0.5, middle) || split(0.25, value((a + mid) * 0.5)) || split(0.75, value((mid + b) * 0.5))) {
                stack[top] = (mid, middle, b, to, depth + 1);
                stack[top + 1] = (a, from, mid, middle, depth + 1);
                top += 2;
            } else {
                add(b, to);
            }
        }
        self.rows[at][2] = (self.rows.len() - at - 1) as f64;
    }

    pub fn pose<const N: usize>(&mut self, [start, end]: [f64; 2], size: f64, sample: impl Fn(f64) -> [f64; N]) {
        for (i, (path, scale)) in [(0, 255.), (1, size.max(1.)), (5, 1.), (6, 1.)].into_iter().take(N).enumerate() {
            let first = self.rows.len();
            self.scalar(path, start, end - start, scale, |t| sample(start + t)[i]);
            if self.rows[first + 1..].iter().all(|row| row[2] == self.rows[first + 1][2]) {
                self.rows.truncate(first);
            }
        }
    }

    pub fn play(self, part: LoopPart) -> Loop {
        Loop::finite(part, self)
    }
}
