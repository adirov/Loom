use super::{Batch, Error, Frame, Painter, host, placement, stage, unclipped};
use loom_render::{geometry::Edges, motion::scroll_bend::ALPHAS, scroll_bend::ScrollBend};

pub(in super::super) struct Bending {
    source: Frame,
    refused: bool,
}

fn push(frame: Frame) {
    let [x, y, w, h] = placement(frame);
    host::loom_clip_push(x, y, w, h);
}

impl Bending {
    pub(in super::super) fn stop(&mut self, area: Frame, reach: f64) -> bool {
        let (area, source) = (Edges::frame(area), Edges::frame(self.source));
        let touches = area.left - reach <= source.right
            && area.right + reach >= source.left
            && area.top - reach <= source.bottom
            && area.bottom + reach >= source.top;
        self.refused |= touches;
        touches
    }
}

impl Painter<'_> {
    pub(super) fn stops_bend(&self, batch: &mut Batch<'_>, area: Frame, reach: f64) -> bool {
        if let Some(bending) = &mut batch.bending {
            return bending.stop(area, reach);
        }
        if batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty() {
            batch.stops.push((stage(|s| s.frame.items.len()), area, reach));
        }
        false
    }

    pub(super) fn bent(
        &mut self,
        batch: &mut Batch<'_>,
        bend: ScrollBend,
        mut draw: impl FnMut(&mut Self, &mut Batch<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if let Some(outer) = batch.bending.as_mut().filter(|outer| bend.meets(outer.source)) {
            outer.refused = true;
            return Ok(());
        }
        let first = batch.sources.len();
        let had_edge = std::mem::replace(&mut batch.has_edge, true);
        let bends = batch.bending.is_some() || self.curve(batch, &bend, &mut draw)?;
        let second = batch.sources.len();
        if bends {
            push(bend.head);
        }
        let result = draw(self, batch);
        if bends {
            host::loom_clip_pop();
        }
        batch.has_edge = had_edge;
        super::super::exit_groups::join(&mut batch.sources, first, second);
        result
    }

    fn curve(
        &mut self,
        batch: &mut Batch<'_>,
        bend: &ScrollBend,
        draw: &mut impl FnMut(&mut Self, &mut Batch<'_>) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let (sources, marks, swaps) = (batch.sources.len(), batch.marks.count(), batch.swapped.len());
        let (lenses, joined) = (batch.lenses.len(), batch.joined.len());
        let (arrivals, waves, wholes) = (batch.arrivals.len(), batch.waves.len(), batch.wholes.len());
        let start = stage(|s| s.frame.items.len());
        let departing = self.departing.clone();
        push(bend.edge);
        host::soft::loom_bend_begin();
        push(bend.source);
        batch.bending = Some(Bending { source: bend.source, refused: false });
        let result = unclipped(batch, |batch| draw(self, batch));
        host::loom_clip_pop();
        let flat = batch.bending.take().is_none_or(|bending| bending.refused) || result.is_err();
        super::super::exit_groups::preserve(&mut batch.sources[sources..]);
        let depth = if flat { 0. } else { bend.edge.height as f32 };
        let above = bend.head.height as f32;
        let done = host::soft::loom_bend_end(depth, bend.fade, above, bend.geometry.as_slice().into(), ALPHAS.as_slice().into());
        host::loom_clip_pop();
        result?;
        self.departing = departing;
        batch.marks.truncate(marks);
        batch.lenses.truncate(lenses);
        batch.joined.truncate(joined);
        batch.arrivals.truncate(arrivals);
        batch.waves.truncate(waves);
        batch.wholes.truncate(wholes);
        batch.exit_drops.retain(|&at, _| at < start);
        super::super::exit_groups::forget_blurs(batch, start);
        batch.exit_alphas.truncate(start);
        if !done {
            batch.sources.truncate(sources);
            batch.swapped.truncate(swaps);
        }
        Ok(done)
    }
}
