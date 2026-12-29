#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Block {
    pub start: isize,
    pub length: isize,
    pub id: isize,
    pub padding: f64,
    pub trailing: f64,
    pub header: f64,
    pub header_width: f64,
    pub measured: bool,
}

impl Block {
    fn end(&self) -> isize {
        self.start.saturating_add(self.length)
    }

    fn inset(&self) -> f64 {
        self.padding * 2. + self.trailing
    }

    fn minimum(&self) -> f64 {
        if self.measured { self.header_width + self.inset() } else { 0. }
    }
}

struct Blocks<'a> {
    items: &'a [Block],
    ordered: bool,
}

impl<'a> Blocks<'a> {
    fn new(items: &'a [Block]) -> Self {
        let ordered = items.iter().all(|b| b.length > 0) && items.windows(2).all(|p| p[0].end() <= p[1].start);
        Self { items, ordered }
    }

    fn at(&self, position: isize) -> Option<usize> {
        let contains = |b: &Block| b.start <= position && position < b.end();
        if !self.ordered {
            return self.items.iter().position(contains);
        }
        let i = self.items.partition_point(|b| b.end() <= position);
        self.items.get(i).filter(|b| contains(b)).map(|_| i)
    }

    fn behind(&self, start: isize, end: isize) -> Option<usize> {
        let overlaps = |b: &Block| b.length > 0 && b.start < end && b.end() > start;
        if !self.ordered {
            return self.items.iter().rposition(overlaps);
        }
        let i = self.items.partition_point(|b| b.start < end).checked_sub(1)?;
        overlaps(&self.items[i]).then_some(i)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Options {
    pub length: isize,
    pub limit: isize,
    pub width: f64,
    pub line_height: f64,
    pub spacing: f64,
    pub lift: f64,
    pub offset: f64,
    pub flush: f64,
    pub cut_width: f64,
    pub cut_height: f64,
    pub leading_cut: bool,
    pub has_cut: bool,
    pub quote: bool,
    pub clips: bool,
    pub text_view: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Backdrop {
    pub index: isize,
    pub start: isize,
    pub length: isize,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Slot {
    pub start: isize,
    pub index: isize,
    pub baseline: f64,
    pub leading: f64,
    pub room: f64,
    pub extra: f64,
    pub minimum: f64,
    pub opens: bool,
    pub fit: bool,
    pub skip_break: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Flow {
    pub slot: Slot,
    pub backdrop: Backdrop,
    pub rows: isize,
    pub width: f64,
    pub height: f64,
    pub inset: f64,
    pub box_width: f64,
    pub line_width: f64,
    pub flush: f64,
    pub ordered: bool,
    pub changed: bool,
    pub merged: bool,
    pub done: bool,
    pub truncated: bool,
}

impl Flow {
    pub fn new(options: &Options, blocks: &[Block]) -> Self {
        let blocks = Blocks::new(blocks);
        let mut flow = Self {
            ordered: blocks.ordered,
            backdrop: Backdrop { index: -1, ..Default::default() },
            ..Default::default()
        };
        flow.prepare(options, &blocks, 0, None);
        flow
    }

    fn open(&mut self, o: &Options, block: Block, fit: bool) {
        let top = block.padding + o.spacing;
        if o.text_view {
            self.height += top;
            self.height += block.header;
        } else {
            self.height += top + if o.quote && fit { 0. } else { block.header };
        }
    }

    fn prepare(&mut self, o: &Options, blocks: &Blocks, start: isize, previous: Option<Block>) {
        if !o.quote && start >= o.length {
            if o.text_view
                && start == o.length
                && let Some(i) = blocks.at(start - 1)
                && previous.map(|b| b.id) != Some(blocks.items[i].id)
            {
                self.open(o, blocks.items[i], false);
            }
            self.finish(o);
            return;
        }
        let position = if o.quote { start.min(o.length.saturating_sub(1)) } else { start };
        let index = if o.length > 0 { blocks.at(position) } else { None };
        let block = index.map(|i| blocks.items[i]);
        let opens = (o.quote || block.is_some()) && block.map(|b| b.id) != previous.map(|b| b.id);
        let fit = self.rows == o.limit.saturating_sub(1) && !o.clips;
        let mut slot = Slot { start, index: index.map_or(-1, |i| i as isize), opens, fit, ..Default::default() };
        if let Some(b) = block {
            if opens {
                self.open(o, b, fit);
            }
            self.inset = b.inset();
            slot.leading = b.padding * 2.;
            slot.extra = self.inset;
            if !o.quote {
                slot.minimum = b.minimum();
            }
        } else if o.quote {
            self.inset = 0.;
        }
        slot.baseline = o.offset + (self.height + o.line_height - o.spacing * 2.).floor() + o.lift;
        if self.rows > 0 {
            slot.baseline += o.spacing;
        }
        slot.room = o.width - self.inset;
        if o.has_cut && slot.baseline < o.cut_height + o.spacing && slot.baseline + o.line_height > -o.spacing {
            slot.leading = if o.leading_cut { o.cut_width } else { 0. };
            slot.room = (o.width - o.cut_width).max(1.) - self.inset;
            slot.extra = o.cut_width;
        }
        slot.skip_break = fit && start < o.length && slot.room > 0. && (!o.quote || slot.room.is_finite());
        self.slot = slot;
    }

    fn finish(&mut self, o: &Options) {
        if self.rows > 0 {
            self.height += o.spacing;
        } else if o.quote {
            self.height = o.line_height + o.spacing;
        }
        self.done = true;
    }

    pub fn advance(&mut self, o: &Options, items: &[Block], count: isize, width: f64, rtl: bool) {
        self.changed = false;
        self.merged = false;
        if self.done {
            return;
        }
        if count <= 0 {
            self.finish(o);
            return;
        }
        let slot = self.slot;
        self.line_width = width.ceil();
        self.flush = if rtl && (o.flush == 0. || o.flush == 1.) { 1. - o.flush } else { o.flush };
        let extra = if !o.quote && slot.fit && rtl { 0. } else { slot.extra };
        self.width = self.width.max(self.line_width + extra).max(slot.minimum);
        if self.rows > 0 {
            self.height += o.spacing;
        }
        self.rows = self.rows.saturating_add(1);
        if slot.fit {
            if o.quote || o.text_view {
                self.height += o.line_height + o.spacing;
            } else {
                self.height += o.line_height;
                self.height += o.spacing;
            }
            self.done = true;
            return;
        }
        self.height += o.line_height;
        let blocks = Blocks { items, ordered: self.ordered };
        let end = slot.start.saturating_add(count);
        if let Some(index) = blocks.behind(slot.start, end) {
            self.add_box(o, items, index, count);
        }
        let previous = items.get(slot.index as usize).copied();
        if let Some(b) = previous
            && ((o.quote && end >= o.length) || blocks.at(end).map(|i| items[i].id) != Some(b.id))
        {
            self.height += if o.quote { b.padding + b.padding / 2. } else { b.padding * 1.5 };
        }
        if o.clips && self.rows == o.limit {
            self.truncated = end < o.length;
            self.done = true;
            return;
        }
        self.prepare(o, &blocks, end, previous);
    }

    fn add_box(&mut self, o: &Options, items: &[Block], index: usize, count: isize) {
        let b = items[index];
        let top = if self.slot.opens { b.header } else { 0. };
        let minimum = if o.quote { b.minimum() } else { self.slot.minimum };
        let width = (self.line_width + b.inset().max(self.slot.extra)).max(minimum);
        self.box_width = self.box_width.max(width);
        if o.quote {
            self.width = self.width.max(width);
        }
        let y = self.slot.baseline - o.line_height - top;
        let height = o.line_height + b.padding * 2. + top;
        self.changed = true;
        let last = &mut self.backdrop;
        if items.get(last.index as usize).is_some_and(|p| p.id == b.id)
            && (o.quote || (last.y <= y + height && y <= last.y + last.height))
        {
            let bottom = (last.y + last.height).max(y + height);
            last.y = last.y.min(y);
            last.height = bottom - last.y;
            last.width = last.width.max(width);
            self.merged = true;
        } else {
            *last = Backdrop { index: index as isize, start: self.slot.start, length: count, y, width, height };
        }
    }
}

#[cfg(test)]
mod tests;
