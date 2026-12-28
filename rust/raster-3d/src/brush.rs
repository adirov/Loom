use crate::Pass;
use crate::block::{Block, SIZE};
use crate::shader::Shades;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Tray {
    block: Box<Block>,
    pieces: Vec<Piece>,
    order: Vec<usize>,
    waiting: Vec<Waiting>,
    found: Vec<[u32; 2]>,
    pub mixed: Vec<Mixed>,
}

impl Tray {
    pub fn bytes(&self) -> usize {
        size_of::<Block>()
            + self.pieces.capacity() * size_of::<Piece>()
            + self.order.capacity() * size_of::<usize>()
            + self.waiting.capacity() * size_of::<Waiting>()
            + self.found.capacity() * size_of::<[u32; 2]>()
            + self.mixed.capacity() * size_of::<Mixed>()
    }
}

struct Piece {
    index: usize,
    kind: (u32, bool),
    x: usize,
    count: usize,
    start: usize,
}

struct Waiting {
    piece: usize,
    place: usize,
    slot: usize,
    sample: usize,
}

pub(crate) struct Mixed {
    pub x: usize,
    pub colors: [u32; 4],
    ids: [u32; 4],
}

pub(crate) struct Brush<'a> {
    frame: &'a Pass<'a>,
    y: usize,
    line: &'a mut [[u8; 4]],
    info: Option<&'a mut [[u8; 4]]>,
    painted: &'a [u32],
    shades: Option<(&'a Shades, usize)>,
    tray: &'a mut Tray,
}

impl<'a> Brush<'a> {
    pub fn new(frame: &'a Pass<'a>, y: usize, line: &'a mut [[u8; 4]], tray: &'a mut Tray) -> Self {
        tray.mixed.clear();
        tray.waiting.clear();
        tray.pieces.clear();
        Self { frame, y, line, info: None, painted: &[], shades: None, tray }
    }

    pub fn marking(mut self, info: &'a mut [[u8; 4]]) -> Self {
        self.info = Some(info);
        self
    }

    pub fn beside(mut self, painted: &'a [u32]) -> Self {
        self.painted = painted;
        self
    }

    pub fn primed(mut self, shades: &'a Shades, row: usize) -> Self {
        self.shades = Some((shades, row));
        self
    }

    pub fn row(mut self, owners: &[[u32; 4]], left: usize) {
        let mut x = left;
        for run in owners.chunk_by(|a, b| a == b) {
            let end = x + run.len();
            let ids = run[0];
            if ids == [ids[0]; 4] {
                self.run(ids[0], x..end);
            } else {
                (x..end).for_each(|x| self.mix(ids, x));
            }
            x = end;
        }
        self.finish();
    }

    pub fn run(&mut self, id: u32, places: Range<usize>) {
        if let Some(color) = self.known(id) {
            self.line[places].fill(color.to_le_bytes());
            return;
        }
        let index = id as usize - 1;
        if self.frame.is_plain(&self.frame.triangles[index]) {
            self.wait(index, places);
            return;
        }
        for x in places {
            if let Some(color) = self.shade([id; 4], id, x) {
                self.line[x] = color.to_le_bytes();
            } else {
                self.wait(index, x..x + 1);
            }
        }
    }

    fn known(&self, id: u32) -> Option<u32> {
        if id == 0 || self.painted.get(id as usize - 1).is_some_and(|&key| key != 0) {
            return Some(self.frame.clear);
        }
        self.frame.triangles[id as usize - 1].even
    }

    fn shade(&self, ids: [u32; 4], id: u32, x: usize) -> Option<u32> {
        let primed = self.shades.and_then(|(shades, row)| shades.found(self.frame, row + x, ids, id));
        primed.or_else(|| self.frame.shade(id as usize - 1, x, self.y))
    }

    fn mix(&mut self, ids: [u32; 4], x: usize) {
        let slot = self.tray.mixed.len();
        let mut colors = [0; 4];
        for (sample, &id) in ids.iter().enumerate() {
            if ids[..sample].contains(&id) {
                continue;
            }
            let color = self.known(id).or_else(|| self.shade(ids, id, x));
            if let Some(color) = color {
                colors[sample] = color;
            } else {
                let piece = self.wait(id as usize - 1, x..x + 1);
                let place = x - self.tray.pieces[piece].x;
                self.tray.waiting.push(Waiting { piece, place, slot, sample });
            }
        }
        self.tray.mixed.push(Mixed { x, colors, ids });
    }

    fn wait(&mut self, index: usize, places: Range<usize>) -> usize {
        let pieces = &mut self.tray.pieces;
        let recent = pieces.len().saturating_sub(4);
        for (i, piece) in pieces.iter_mut().enumerate().skip(recent) {
            if piece.index == index && piece.x + piece.count == places.start {
                piece.count += places.len();
                return i;
            }
        }
        let t = &self.frame.triangles[index];
        let kind = (t.surface, t.fog_base.is_some());
        pieces.push(Piece { index, kind, x: places.start, count: places.len(), start: 0 });
        pieces.len() - 1
    }

    pub fn finish(self) {
        let Tray { block, pieces, order, waiting, found, mixed } = self.tray;
        let mut total = 0;
        for piece in pieces.iter_mut() {
            piece.start = total;
            total += piece.count;
        }
        found.resize(total, [0; 2]);
        order.clear();
        order.extend(0..pieces.len());
        order.sort_by_key(|&i| pieces[i].kind);
        for group in order.chunk_by(|&a, &b| pieces[a].kind == pieces[b].kind) {
            let kind = pieces[group[0]].kind;
            for &i in group {
                let piece = &pieces[i];
                let mut done = 0;
                while done < piece.count {
                    if block.count == SIZE {
                        self.frame.paint(block, kind, found);
                    }
                    let count = (piece.count - done).min(SIZE - block.count);
                    self.frame.collect(block, piece.index, (piece.x + done, self.y), count, piece.start + done);
                    done += count;
                }
            }
            self.frame.paint(block, kind, found);
        }
        for piece in pieces.iter() {
            let found = &found[piece.start..piece.start + piece.count];
            for (pixel, [color, _]) in self.line[piece.x..].iter_mut().zip(found) {
                *pixel = color.to_le_bytes();
            }
        }
        if let Some(info) = self.info.filter(|_| !self.frame.linear) {
            for piece in pieces.iter().filter(|piece| !piece.kind.1) {
                let found = &found[piece.start..piece.start + piece.count];
                for (info, [_, mark]) in info[piece.x..].iter_mut().zip(found) {
                    *info = mark.to_le_bytes();
                }
            }
        }
        for wait in waiting.iter() {
            mixed[wait.slot].colors[wait.sample] = found[pieces[wait.piece].start + wait.place][0];
        }
        for Mixed { ids, colors, .. } in mixed.iter_mut() {
            for sample in 1..4 {
                if let Some(first) = ids[..sample].iter().position(|id| *id == ids[sample]) {
                    colors[sample] = colors[first];
                }
            }
        }
    }
}
