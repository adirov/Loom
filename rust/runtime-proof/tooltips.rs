use super::{Result, Session};
use loom_runtime::{
    controls::{
        Point,
        page::ControlPage,
        tooltip::{ShownTooltip, TooltipState},
    },
    layout::page::PageLayout,
};

#[derive(Default)]
pub(super) struct Tooltips {
    state: TooltipState,
    controls: ControlPage,
}

impl Tooltips {
    fn sync(&mut self, page: &mut PageLayout, session: &Session<'_>) -> Result<()> {
        self.controls
            .sync(session, page)
            .map_err(|e| format!("tooltip scene: {e:?}"))
    }

    pub fn hover(&mut self, page: &mut PageLayout, session: &Session<'_>, point: Point, now: f64) -> Result<()> {
        self.sync(page, session)?;
        let target = self.controls.tooltip_target_at(point);
        self.state.aim(target.map(|(id, _)| id), Some(point), now);
        Ok(())
    }

    pub fn shown(&mut self, page: &mut PageLayout, session: &Session<'_>, now: f64) -> Result<Option<ShownTooltip<'_>>> {
        if self.state.next_due().is_none() {
            return Ok(None);
        }
        self.sync(page, session)?;
        let Self { state, controls } = self;
        state.advance(now);
        state.follow(|id, point| controls.is_over(id, point));
        Ok(state.current(|id| controls.tooltip_for_identity(id).map(|(text, _)| text)))
    }
}
