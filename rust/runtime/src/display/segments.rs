use super::{
    effects::Fields,
    segment_icons::{Icons, SegmentIcon},
};
use crate::controls::{
    Point,
    segments::{Compact, Layout, Style},
    widgets::SegmentSelection,
};
use crate::identity::InstanceId;
use crate::layout::box_model::Size;
use crate::layout::page::{PageLayout, input};
use crate::layout::style::LayoutStyle;
use crate::layout::tree::bit;
use crate::model::{Frame, Value};
use super::theme::{Rgba, Theme};
use crate::session::EvaluatedProperty;
use crate::values::{Result, Values};

pub(crate) const DISABLED_OPACITY: f64 = 0.45;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SegmentTitles {
    pub labels: Vec<String>,
    pub keys: Vec<Option<crate::model::StringId>>,
    pub glass: Option<String>,
    pub icons: Vec<Vec<String>>,
    pub compact: bool,
    pub overlapping: bool,
    pub fit: bool,
    pub white: bool,
    pub tinted: bool,
    pub disabled: bool,
    pub value: f64,
    pub position: Option<f64>,
    pub custom: Option<Compact>,
}

pub(super) fn icons_width(count: usize) -> f64 {
    2. + count as f64 * 18. + (count as f64 - 1.)
}

impl SegmentTitles {
    pub(crate) fn read(values: Values<'_>, props: &[EvaluatedProperty], themed: Option<Compact>) -> Result<Self> {
        let mut output = Self::default();
        let mut opacity = 1.;
        let mut plain = true;
        for p in props.iter().filter(|p| p.action.is_none()) {
            let v = input(values, p.value)?;
            match p.key {
                30 | 37 => output.value = v.double().unwrap_or_default(),
                65 => {
                    output.labels.clear();
                    output.keys.clear();
                    output.icons.clear();
                    if let Value::List(range) = p.value {
                        for &record in values.list(range)? {
                            let fields = Fields { values, record };
                            let mut icons = Vec::new();
                            let key = fields.find("id")?;
                            let title = match (key, fields.find("title")?) {
                                (Some(Value::String(_)), Some(t @ Value::String(_))) => {
                                    let mut add = |v: Value| -> Result<()> {
                                        if let Value::String(_) = v {
                                            let name = values.text(v)?;
                                            if !name.is_empty() {
                                                icons.push(name);
                                            }
                                        }
                                        Ok(())
                                    };
                                    if let Some(list) = fields.list("icons")? {
                                        for &item in list {
                                            add(item)?;
                                        }
                                    } else if let Some(item) = fields.find("icon")? {
                                        add(item)?;
                                    }
                                    t
                                }
                                _ => record,
                            };
                            output.keys.push(match key.unwrap_or(title) {
                                Value::String(id) => Some(id),
                                _ => None,
                            });
                            output.labels.push(values.text(title)?);
                            output.icons.push(icons);
                        }
                    }
                }
                87 => {
                    plain = p.value == Value::Null;
                    let fields = Fields {
                        values,
                        record: p.value,
                    };
                    output.tinted = fields.find("tint")?.is_some_and(|v| v != Value::Null);
                    output.white =
                        output.tinted || fields.input("appearance")?.text() == Some("dark");
                }
                98 => output.compact = v.truthy(),
                193 => output.position = v.double().filter(|p| p.is_finite()),
                224 => output.overlapping = v.truthy(),
                22 => opacity = v.double().unwrap_or(1.),
                58 => output.disabled = v.truthy(),
                260 => output.fit = v.truthy(),
                261 => output.glass = v.text().filter(|name| !name.is_empty()).map(str::to_owned),
                _ => {}
            }
        }
        plain &= output.compact && !output.overlapping && output.glass.is_none();
        if output.disabled || opacity < 1. { output.glass = None; }
        let has_icons = output.icons.iter().any(|icons| !icons.is_empty());
        output.custom = themed.filter(|_| plain && !has_icons);
        output.fit |= has_icons;
        Ok(output)
    }

    pub fn item(&self, index: usize, text: Size) -> Size {
        let count = self.icons.get(index).map_or(0, Vec::len);
        if count == 0 {
            return text;
        }
        Size {
            width: text.width + icons_width(count),
            height: text.height.max(18.),
        }
    }

    pub fn contents(
        &self,
        layout: &Layout,
        index: usize,
        text: Size,
        origin: Frame,
        scale: f64,
        icon: Option<&SegmentIcon>,
    ) -> Frame {
        let item = self.item(index, text);
        let label = Point {
            x: item.width,
            y: item.height,
        };
        let frame = match icon {
            Some(icon) => icon.frame(layout.style, text.width, label, scale),
            None => layout.style.text_frame(
                Point {
                    x: text.width,
                    y: text.height,
                },
                label,
                scale,
            ),
        };
        Frame {
            x: origin.x + frame.x,
            y: origin.y + frame.y,
            ..frame
        }
    }

    pub fn font_size(&self) -> f32 {
        self.custom.map_or(if self.compact { 13. } else { 14. }, |c| c.font)
    }

    pub fn track(&self, theme: &Theme) -> Option<Rgba> {
        self.custom.map(|_| theme.token("segments.track"))
    }

    pub fn pill_color(&self, theme: &Theme, white: Rgba) -> Rgba {
        if self.custom.is_some() {
            return theme.token("segments.selection");
        }
        let mut wash = self.ink(theme, true, white);
        wash[3] = self.pill_alpha(theme.dark);
        wash
    }

    pub fn ink(&self, theme: &Theme, selected: bool, white: Rgba) -> Rgba {
        if self.white {
            white
        } else if self.custom.is_some() && !selected {
            theme.token("segments.inactiveText")
        } else {
            theme.token("text")
        }
    }

    pub(crate) fn measure(
        &self,
        style: &LayoutStyle,
        max_width: f64,
        mut width: impl FnMut(&str, f32) -> Option<f64>,
    ) -> Option<Size> {
        if let Some(custom) = self.custom {
            let mut sum = 0.;
            for label in &self.labels {
                sum += (width(label, custom.font)?.ceil() + custom.inset * 2.).max(custom.minimum);
            }
            return Some(Size {
                width: sum.min(max_width),
                height: custom.height,
            });
        }
        let height = if self.compact { 30. } else { 40. };
        if self.overlapping {
            let mut sum = 0.;
            for label in &self.labels {
                sum += width(label, self.font_size())? + 16.;
            }
            return Some(Size {
                width: if self.labels.is_empty() { 0. } else { sum + 8. },
                height,
            });
        }
        if !style.width.is_nan() || style.max_width == f64::INFINITY || !style.width_share.is_nan()
        {
            return None;
        }
        let mut needed = 6.;
        for label in &self.labels {
            needed += width(label, self.font_size())?.ceil() + 32.;
        }
        let standard = self.labels.len().max(1) as f64 * 68. + 6.;
        if !self.fit && needed <= standard {
            return None;
        }
        let available = if self.fit {
            max_width
        } else {
            max_width.max(standard)
        };
        Some(Size {
            width: needed.min(available),
            height,
        })
    }

    pub fn layout(&self, frame: Frame, rtl: bool, widths: &[f64]) -> Layout {
        let mut layout = Layout::default();
        layout.set(self.style(frame, rtl), widths);
        layout
    }

    pub(crate) fn style(&self, frame: Frame, rtl: bool) -> Style {
        Style {
            size: Point {
                x: frame.width,
                y: frame.height,
            },
            compact: self.compact,
            overlapping: self.overlapping,
            rtl: rtl || self.custom.is_some_and(|c| c.rtl),
            fills_height: true,
            custom: self.custom,
        }
    }

    pub fn picked(&self) -> Option<usize> {
        SegmentSelection::index(self.value, self.labels.len(), self.overlapping)
    }

    pub fn selected(&self, layout: &Layout) -> Option<Frame> {
        let position = self.position.or_else(|| self.picked().map(|i| i as f64))?;
        layout.pill(0., position)
    }

    pub fn label(&self, layout: &Layout, size: Size, slot: Frame, scale: f64) -> Frame {
        layout.style.label_frame(
            Point {
                x: size.width,
                y: size.height,
            },
            slot,
            scale,
        )
    }

    pub fn pill_alpha(&self, dark: bool) -> f64 {
        if self.tinted {
            0.15
        } else if self.white || dark {
            0.1
        } else {
            0.075
        }
    }
}

impl PageLayout {
    pub fn segment_titles(&self, element: u32) -> Option<(&SegmentTitles, bool)> {
        let titles = self.effects.get(&element)?.segments()?;
        let node = self.layout.tree.nodes.get(element as usize)?;
        Some((titles, node.has(bit::RTL)))
    }

    pub(crate) fn has_segment(&self, element: u32, index: usize) -> bool {
        self.segment_titles(element).is_some_and(|(titles, _)| index < titles.labels.len())
    }

    pub(crate) fn segment_layout(&self, element: u32) -> Option<Layout> {
        let (titles, rtl) = self.segment_titles(element)?;
        let widths = self.segment_widths.get(&element).filter(|widths| widths.len() == titles.labels.len())?;
        Some(titles.layout(self.layout.n(element).frame, rtl, widths))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themed_compact_titles_take_the_theme_height_slot_widths_pill_inset_and_direction() {
        let metrics = [26., 12., 62., 11., 2., 0.35, 0.];
        let titles = SegmentTitles {
            labels: vec!["Auto".into(), "Chat Completions".into(), "Responses".into()],
            compact: true,
            custom: Compact::read(metrics),
            ..SegmentTitles::default()
        };
        let widths = [26.4, 103.2, 63.5];
        let mut measured = widths.iter().copied();
        let size = titles.measure(&LayoutStyle::default(), 400., |_, font| measured.next().filter(|_| font == 12.)).unwrap();
        assert_eq!((size.width, size.height), (274., 26.));
        let frame = Frame { x: 0., y: 0., width: 274., height: 26. };
        let layout = titles.layout(frame, false, &widths);
        let slots: Vec<_> = layout.slots(0.).map(|slot| [slot.x, slot.y, slot.width, slot.height]).collect();
        assert_eq!(slots, [[0., 0., 62., 26.], [62., 0., 126., 26.], [188., 0., 86., 26.]]);
        let pill = titles.selected(&layout).unwrap();
        assert_eq!([pill.x, pill.y, pill.width, pill.height], [2., 2., 58., 22.]);
        let mirrored = SegmentTitles { custom: Compact::read([26., 12., 62., 11., 2., 0.35, 1.]), ..titles.clone() };
        let slots: Vec<_> = mirrored.layout(frame, false, &widths).slots(0.).map(|slot| slot.x).collect();
        assert_eq!(slots, [212., 86., 0.]);
        let theme = Theme::standard(true);
        assert_eq!(titles.ink(&theme, true, [1.; 4]), theme.token("text"));
        assert_eq!(titles.ink(&theme, false, [1.; 4]), theme.token("segments.inactiveText"));
        assert_eq!(titles.track(&theme), Some(theme.token("segments.track")));
        assert_eq!(SegmentTitles { custom: None, ..titles.clone() }.track(&theme), None);
        for broken in [[f64::NAN, 12., 62., 11., 2., 0.35, 0.], [26., 12., 62., 11., 13., 0.35, 0.], [26., 0., 62., 11., 2., 0.35, 0.], [26., 12., -1., 11., 2., 0.35, 0.]] {
            assert_eq!(Compact::read(broken), None);
        }
    }

    #[test]
    fn fitted_titles_measure_and_follow_the_fractional_selection() {
        let titles = SegmentTitles {
            labels: vec!["Day".into(), "Night".into()],
            fit: true,
            position: Some(0.25),
            ..Default::default()
        };
        let size = titles.measure(&LayoutStyle::default(), 200., |_, size| {
            assert_eq!(size, 14.);
            Some(31.25)
        });
        assert_eq!(
            size,
            Some(Size {
                width: 134.,
                height: 40.
            })
        );
        let rect = Frame {
            x: 0.,
            y: 0.,
            width: 134.,
            height: 40.,
        };
        for (rtl, x) in [(false, 19.), (true, 51.)] {
            let layout = titles.layout(rect, rtl, &[32., 32.]);
            let pill = titles.selected(&layout).unwrap();
            assert_eq!((pill.x, pill.width), (x, 64.));
        }
    }

    #[test]
    fn overlapping_segments_allow_no_selection() {
        let titles = SegmentTitles {
            overlapping: true,
            compact: true,
            value: -1.,
            labels: vec!["One".into(), "Two".into()],
            ..Default::default()
        };
        let size = titles.measure(&LayoutStyle::default(), 20., |_, _| Some(24.));
        assert_eq!(
            size,
            Some(Size {
                width: 88.,
                height: 30.
            })
        );
        let layout = titles.layout(Frame::default(), false, &[24., 24.]);
        assert_eq!(titles.selected(&layout), None);
    }
}

use super::motion::{Paces, Track};
use crate::controls::segments::{Change, Segments, Touch, Transition};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Default)]
pub(super) struct Strip {
    state: Segments,
    glass: std::sync::OnceLock<Vec<Frame>>,
    track: Option<Track<f64>>,
    previous_destination: Option<(f64, Frame)>,
    position: Option<f64>,
    icons: Vec<Icons>,
    widths: Vec<f64>,
    released: Option<f64>,
}

impl Strip {
    pub fn place(&mut self, titles: &SegmentTitles, frame: Frame, rtl: bool, widths: &[f64]) {
        let style = titles.style(frame, rtl);
        if self.state.layout.style == style && self.widths == widths {
            return;
        }
        self.previous_destination = self.track.as_ref().filter(|track| track.runs()).and_then(|track| {
            let position = *track.target();
            self.state.layout.pill(self.state.scroll_offset, position).map(|frame| (position, frame))
        });
        self.state.layout.set(style, widths);
        self.widths.clear();
        self.widths.extend_from_slice(widths);
    }

    fn move_icons(&mut self, titles: &SegmentTitles, animated: bool, time: Option<f64>) -> bool {
        let style = self.state.layout.style;
        self.icons.resize_with(titles.icons.len(), Icons::default);
        let mut moves = false;
        for (tab, (icons, wanted)) in self.icons.iter_mut().zip(&titles.icons).enumerate() {
            icons.update(wanted, animated, time.unwrap_or_default());
            let width = self.widths.get(tab).copied();
            moves |= icons.advance(time, |slot| {
                width.map(|width| titles.icon_x(style, tab, slot, width))
            });
        }
        moves
    }

    pub fn update(&mut self, titles: &SegmentTitles, time: Option<f64>) -> bool {
        self.advance(titles, time) || self.interval().is_some()
    }

    pub fn interval(&self) -> Option<[f64; 2]> {
        self.track.as_ref()?.interval()
    }

    pub fn advance(&mut self, titles: &SegmentTitles, time: Option<f64>) -> bool {
        self.glass.take();
        let count = titles.labels.len();
        let overlaps = titles.overlapping;
        let mut index = SegmentSelection::index(titles.value, count, overlaps);
        if self.released.is_some() && self.released == time {
            index = self.state.choice.index;
        }
        if titles.disabled {
            let cancelled = self.state.cancel();
            self.perform(cancelled, time);
        }
        let options = overlaps.then(|| {
            let mut options = DefaultHasher::new();
            (&titles.keys, &titles.labels, &titles.icons).hash(&mut options);
            options.finish()
        });
        let (resets, change) = self.state.follow(options, overlaps, index, count);
        self.perform(change, time);
        self.state.layout.style.overlapping = overlaps;
        let moves = self.move_icons(
            titles,
            self.state.choice.index.is_some() && time.is_some(),
            time,
        );
        let change = self.state.apply(
            index,
            titles.position,
            count,
            resets,
            SegmentSelection::allows_none(titles.value, overlaps),
        );
        self.perform(change, time.filter(|_| !resets));
        self.state.fit_viewport();
        if let Some((position, before)) = self.previous_destination.take()
            && self.track.as_ref().is_some_and(|track| track.runs() && *track.target() == position)
            && self.state.layout.pill(self.state.scroll_offset, position) != Some(before)
        {
            self.track = Some(Track::new(position));
        }
        self.position = self
            .track
            .as_mut()
            .zip(self.state.position)
            .map(|(track, target)| track.aim(target, None, false, time.unwrap_or_default()));
        moves
    }

    fn touch(&mut self, touch: Touch, time: Option<f64>) {
        self.released = time.filter(|_| matches!(touch, Touch::Release(_)));
        let change = self.state.touch(touch);
        self.perform(change, time);
    }

    fn perform(&mut self, change: Change, time: Option<f64>) {
        let now = time.unwrap_or_default();
        if let Change::Selection(target, animated) = change {
            let movement =
                self.state
                    .select(target, animated && time.is_some(), now, time.is_none());
            if let (Some(track), Transition::Spring(duration)) =
                (&mut self.track, movement.transition)
            {
                let curve = loom_motion::slide_curve(duration);
                track.aim(target, Paces::of(Some(curve), now), false, now);
            } else {
                self.track = Some(Track::new(target));
            }
        } else if self.state.position.is_none() || time.is_none() {
            self.track = self.state.position.map(Track::new);
        }
    }
}

impl super::Scene {
    pub(crate) fn touch_titles(&mut self, id: InstanceId, touch: Touch, time: Option<f64>) {
        if let Some(strip) = self.strips.get_mut(id) {
            strip.touch(touch, time);
        }
    }

    pub(crate) fn let_titles_go(&mut self, held: Option<InstanceId>, time: Option<f64>) -> bool {
        let mut changed = false;
        for (id, strip) in self.strips.iter_mut() {
            if strip.state.tracking() && Some(id) != held {
                strip.touch(Touch::Cancel, time);
                changed = true;
            }
        }
        changed
    }

    pub fn moved_selection(&self, page: &PageLayout, element: u32) -> Option<f64> {
        let (titles, _) = page.segment_titles(element)?;
        let position = self.strips.get(page.identity(element))?.position?;
        (titles.position.is_none() && titles.picked().map(|i| i as f64) != Some(position)).then_some(position)
    }

    pub fn show_glass_segments(&self, id: InstanceId, slots: impl Iterator<Item = Frame>) {
        if let Some(strip) = self.strips.get_drawn(id) {
            strip.glass.get_or_init(|| slots.collect());
        }
    }

    pub(crate) fn strip_scroll(&self, id: InstanceId) -> Option<(f64, f64)> {
        let strip = self.strips.get_drawn(id)?;
        if strip.glass.get().is_some() {
            return Some((0., 0.));
        }
        Some((strip.state.scroll_offset, strip.state.layout.maximum))
    }

    pub fn strip_limit(&self, id: InstanceId) -> Option<f64> {
        self.strip_scroll(id).map(|(_, limit)| limit)
    }

    pub(crate) fn turn_strip(&mut self, id: InstanceId, x: f64, y: f64, shift: bool) -> Option<bool> {
        if self.strip_limit(id)? <= 0. {
            return None;
        }
        let change = self.strips.get_mut(id)?.state.wheel(x, y, shift)?;
        Some(!matches!(change, Change::None))
    }

    pub(crate) fn strip_slot(&self, id: InstanceId, x: f64) -> Option<usize> {
        let strip = self.strips.get_drawn(id)?;
        if let Some(slots) = strip.glass.get() {
            return slots.iter().position(|s| x >= s.x && x < s.x + s.width);
        }
        strip.state.layout.slots(strip.state.scroll_offset).position(|s| x >= s.x && x < s.x + s.width)
    }

    pub(crate) fn request_segment(&mut self, id: InstanceId, key: crate::model::StringId) -> Option<()> {
        self.strips.get_mut(id)?.state.request(Some(key));
        Some(())
    }

    pub fn strip_state(&self, id: InstanceId) -> Option<&Segments> {
        self.strips.get(id).filter(|_| self.strips.is_drawn(id)).map(|strip| &strip.state)
    }

    pub fn strip_selection(&self, id: InstanceId) -> Option<(Option<usize>, Option<Frame>, bool)> {
        let strip = self.strips.get(id).filter(|_| self.strips.is_drawn(id))?;
        let pill = strip.position.and_then(|p| strip.state.layout.pill(strip.state.scroll_offset, p));
        Some((strip.state.choice.index, pill, strip.track.as_ref().is_some_and(Track::runs)))
    }

    pub(crate) fn strip_slots(&self, id: InstanceId) -> Option<Vec<Frame>> {
        let strip = self.strips.get_drawn(id)?;
        if let Some(slots) = strip.glass.get() {
            return Some(slots.clone());
        }
        Some(strip.state.layout.slots(strip.state.scroll_offset).collect())
    }

    pub(crate) fn reveal_segment(&mut self, page: &PageLayout, element: u32, index: usize) -> f64 {
        let Some((titles, rtl)) = page.segment_titles(element) else { return 0. };
        let view = page.view(element);
        let is_drawn = self.strips.is_drawn(view.id);
        let strip = self.strips.of(view);
        let widths = page.segment_widths.get(&element).filter(|widths| widths.len() == titles.labels.len());
        if !is_drawn && let Some(widths) = widths {
            strip.place(titles, page.layout.tree.n(element).frame, rtl, widths);
            strip.update(titles, None);
        }
        strip.state.reveal(index as f64);
        strip.state.scroll_offset
    }

    pub fn segment_offset(&self, page: &PageLayout, element: u32) -> f64 {
        if page.segment_titles(element).is_none() {
            return 0.;
        }
        self.strips
            .get(page.identity(element))
            .map_or(0., |strip| strip.state.scroll_offset)
    }

    pub fn segment_icons(&self, page: &PageLayout, element: u32) -> Vec<SegmentIcon> {
        let Some((titles, _)) = page.segment_titles(element) else {
            return Vec::new();
        };
        if let Some(strip) = self.strips.get(page.identity(element)) {
            let icons = strip.icons.iter().enumerate();
            return icons.flat_map(|(tab, icons)| icons.placed(tab)).collect();
        }
        let tabs = titles.icons.iter().enumerate();
        tabs.flat_map(|(tab, names)| {
            let names = names.iter().enumerate();
            names.map(move |(slot, name)| SegmentIcon::resting(tab, slot, name))
        })
        .collect()
    }

    pub fn selection_playback(&self, page: &PageLayout, element: u32, layout: &Layout) -> Option<(Frame, super::Loop)> {
        if !self.native_loops { return None; }
        let strip = self.strips.get(page.identity(element))?;
        let track = strip.track.as_ref()?;
        let [start, end] = track.interval()?;
        let offset = strip.state.scroll_offset;
        let target = layout.pill(offset, *track.target())?;
        let sample = |t| layout.pill(offset, track.value(start + t)).unwrap_or(target);
        let mut tracks = super::finite::Tracks::default();
        tracks.scalar(5, start, end - start, 1., |t| sample(t).x - target.x);
        if layout.slots(offset).any(|r| r.width != target.width) {
            tracks.sample(19, start, end - start, 1., |t| [sample(t).width, target.height]);
        }
        Some((target, tracks.play(super::LoopPart::Turn)))
    }

    pub fn shown_segment(&self, page: &PageLayout, element: u32) -> Option<usize> {
        let (titles, _) = page.segment_titles(element)?;
        let position = match self.strips.get(page.identity(element)) {
            Some(strip) => strip.state.position?,
            None => titles.position.or_else(|| titles.picked().map(|i| i as f64))?,
        };
        (position.round() >= 0.).then_some(position.round() as usize)
    }

    pub fn selection_pill(
        &self,
        page: &PageLayout,
        element: u32,
        layout: &Layout,
    ) -> Option<Frame> {
        let (titles, _) = page.segment_titles(element)?;
        if let Some(strip) = self.strips.get(page.identity(element)) {
            layout.pill(strip.state.scroll_offset, strip.position?)
        } else {
            titles.selected(layout)
        }
    }
}

#[test]
fn pill_slides_from_visible_selection_and_tracks_fractional_positions_immediately() {
    let mut titles = SegmentTitles {
        labels: vec!["A".into(), "B".into()],
        value: 1.,
        ..Default::default()
    };
    let mut strip = Strip::default();
    assert!(!strip.update(&titles, Some(0.)));
    assert_eq!(strip.position, Some(1.));
    titles.value = 0.;
    assert!(strip.update(&titles, Some(0.)));
    assert_eq!(strip.position, Some(1.));
    assert!(strip.update(&titles, Some(0.1)));
    assert!(strip.position.is_some_and(|p| p > 0. && p < 1.));
    titles.position = Some(0.25);
    assert!(!strip.update(&titles, Some(0.1)));
    assert_eq!(strip.position, Some(0.25));
    titles.value = -1.;
    assert!(!strip.update(&titles, Some(0.1)));
    assert_eq!(strip.position, None);
}

#[test]
fn the_slide_uses_the_destination_after_scroll_clamping() {
    let frame = Frame { width: 150., height: 40., ..Default::default() };
    for (shorter, keeps_sliding) in [(0, true), (3, false)] {
        let mut titles = SegmentTitles { labels: vec!["Tab".into(); 4], value: 3., ..Default::default() };
        let mut strip = Strip::default();
        let mut widths = [36.; 4];
        strip.place(&titles, frame, false, &widths);
        strip.update(&titles, Some(0.));
        let point = Point { x: 45., y: 20. };
        strip.touch(Touch::Press(point), Some(1.));
        strip.touch(Touch::Release(point), Some(1.));
        titles.value = 2.;
        assert!(strip.update(&titles, Some(1.05)));
        let target = strip.state.layout.pill(strip.state.scroll_offset, 2.).unwrap();
        widths[shorter] = 24.;
        strip.place(&titles, frame, false, &widths);
        let moving = strip.update(&titles, Some(1.1));
        let expected = if keeps_sliding { target } else { Frame { x: target.x + 12., ..target } };
        assert_eq!(strip.state.layout.pill(strip.state.scroll_offset, 2.), Some(expected));
        assert_eq!(moving, keeps_sliding);
    }
}

#[test]
fn the_clicked_pill_keeps_its_spring_only_until_its_target_frame_changes() {
    let mut titles = SegmentTitles {
        labels: vec!["All".into(), "New".into()],
        ..Default::default()
    };
    let frame = Frame { width: 206., height: 40., ..Default::default() };
    let mut strip = Strip::default();
    strip.place(&titles, frame, false, &[24., 24.]);
    strip.update(&titles, Some(0.));
    let point = Point { x: 150., y: 20. };
    strip.touch(Touch::Press(point), Some(1.));
    strip.touch(Touch::Release(point), Some(1.));
    let spring = strip.interval().unwrap();
    titles.value = 1.;
    strip.place(&titles, frame, false, &[30., 24.]);
    assert!(strip.update(&titles, Some(1.1)));
    assert_eq!(strip.interval(), Some(spring));
    assert!(strip.position.is_some_and(|p| p > 0. && p < 1.));
    titles.labels[1] = "New messages".into();
    strip.place(&titles, frame, false, &[30., 106.]);
    assert!(!strip.update(&titles, Some(1.1)));
    assert_eq!(strip.position, Some(1.));
    assert_eq!(strip.interval(), None);
}

#[test]
fn replacing_the_layout_before_following_titles_still_cancels_a_press_on_shrink() {
    for (counts, holds) in [(&[2][..], false), (&[3], true), (&[4], true), (&[4, 3], false)] {
        let mut titles = SegmentTitles {
            labels: vec!["One".into(), "Two".into(), "Three".into()],
            ..Default::default()
        };
        let frame = Frame { width: 400., height: 40., ..Default::default() };
        let mut strip = Strip::default();
        strip.place(&titles, frame, false, &[24.; 3]);
        strip.update(&titles, None);
        let point = Point { x: 200., y: 20. };
        strip.touch(Touch::Press(point), None);
        assert!(strip.state.tracking());
        titles.labels[2] = "Renamed".into();
        for &count in counts {
            titles.labels.resize(count, "New".into());
            strip.place(&titles, frame, false, &[24.; 4][..count]);
            strip.update(&titles, None);
        }
        assert_eq!(strip.state.tracking(), holds, "{counts:?}");
        assert_eq!(strip.position, Some(if holds { 1. } else { 0. }));
        strip.touch(Touch::Release(point), None);
        assert_eq!(strip.state.choice.index, Some(usize::from(holds)));
    }
}

#[test]
fn releasing_a_removed_title_leaves_the_fractional_pill_at_rest() {
    let mut titles = SegmentTitles {
        labels: vec!["All".into(), "Missed".into(), "Outgoing".into()],
        position: Some(0.5),
        ..Default::default()
    };
    let frame = Frame { width: 400., height: 40., ..Default::default() };
    let mut strip = Strip::default();
    strip.place(&titles, frame, false, &[24.; 3]);
    strip.update(&titles, Some(1.));
    let point = Point { x: 330., y: 20. };
    strip.touch(Touch::Press(point), Some(1.));
    assert!(strip.state.tracking());
    assert_eq!(strip.state.position, Some(2.));
    titles.labels.pop();
    strip.place(&titles, frame, false, &[24.; 2]);
    strip.update(&titles, Some(1.1));
    strip.touch(Touch::Release(point), Some(1.1));
    assert!(!strip.update(&titles, Some(1.1)));
    assert_eq!(strip.state.choice.index, Some(0));
    assert_eq!(strip.position, Some(0.5));
    assert_eq!(strip.interval(), None);
    assert!(!strip.update(&titles, Some(2.1)));
    assert_eq!(strip.position, Some(0.5));
}

#[test]
fn narrow_strip_reveals_the_selection_then_clamps_when_resized() {
    let mut titles = SegmentTitles {
        labels: vec!["Item".into(); 6],
        value: 5.,
        ..Default::default()
    };
    for rtl in [false, true] {
        let mut strip = Strip::default();
        let frame = Frame {
            width: 120.,
            height: 40.,
            ..Default::default()
        };
        titles.value = 5.;
        strip.place(&titles, frame, rtl, &[60.; 6]);
        strip.update(&titles, Some(0.));
        assert!(strip.state.scroll_offset > 0.);
        assert_eq!(strip.state.scroll_offset, strip.state.layout.maximum);
        titles.value = 0.;
        strip.update(&titles, Some(0.1));
        assert_eq!(strip.state.scroll_offset, 0.);
        strip.place(
            &titles,
            Frame {
                width: 800.,
                ..frame
            },
            rtl,
            &[60.; 6],
        );
        strip.update(&titles, Some(0.5));
        assert_eq!(strip.state.layout.maximum, 0.);
    }
}

#[test]
fn icon_strip_extends_the_title_and_mirrors_as_one_item() {
    let titles = SegmentTitles {
        labels: vec!["Tab".into()],
        icons: vec![vec!["a".into(), "b".into()]],
        ..Default::default()
    };
    let text = Size {
        width: 30.,
        height: 17.,
    };
    let size = titles.item(0, text);
    assert_eq!(
        size,
        Size {
            width: 69.,
            height: 18.
        }
    );
    for (rtl, x) in [(false, 32.), (true, 19.)] {
        let layout = titles.layout(Frame::default(), rtl, &[size.width]);
        let icon = SegmentIcon::resting(0, 0, "a");
        let icon = titles.contents(&layout, 0, text, Frame::default(), 2., Some(&icon));
        assert_eq!((icon.x, icon.width), (x, 18.));
    }
}

#[test]
fn overlapping_pill_leaves_the_platter_visible_around_it() {
    for (overlapping, inset) in [(false, 3.), (true, 3.)] {
        let titles = SegmentTitles {
            labels: vec!["All".into()],
            overlapping,
            ..Default::default()
        };
        let frame = Frame { width: 54., height: 40., ..Default::default() };
        let layout = titles.layout(frame, false, &[30.]);
        let pill = titles.selected(&layout).unwrap();
        assert_eq!((pill.x, pill.y, pill.height), (inset, inset, 34.));
    }
}

#[test]
fn a_new_icon_pops_in_and_an_old_one_shrinks_away_where_it_stood() {
    let names = |icons: &[&str]| vec![vec![], icons.iter().map(|&name| name.to_owned()).collect()];
    let text = Size { width: 30., height: 17. };
    for rtl in [false, true] {
        let mut titles = SegmentTitles {
            labels: vec!["Posts".into(), "Gifts".into()],
            icons: names(&["star"]),
            ..Default::default()
        };
        let mut strip = Strip::default();
        let shown = |strip: &mut Strip, titles: &SegmentTitles, time| {
            let frame = Frame { width: 200., height: 40., ..Default::default() };
            let widths = [30., titles.item(1, text).width];
            strip.place(titles, frame, rtl, &widths);
            let moves = strip.update(titles, time);
            let layout = titles.layout(frame, rtl, &widths);
            let icons: Vec<_> = strip.icons[1]
                .placed(1)
                .map(|icon| {
                    let at = titles.contents(&layout, 1, text, Frame::default(), 2., Some(&icon));
                    (icon.name, icon.opacity, at.x + at.width / 2., at.width)
                })
                .collect();
            (icons, moves)
        };
        let icon = |name: &str, opacity, middle, width| (name.to_owned(), opacity, middle, width);
        let at = |slot: f64, count: f64| {
            if rtl { count * 19. - slot * 19. - 10. } else { 41. + slot * 19. }
        };
        assert_eq!(shown(&mut strip, &titles, Some(1.)), (vec![icon("star", 1., at(0., 1.), 18.)], false));

        titles.icons = names(&["star", "new"]);
        let (icons, moves) = shown(&mut strip, &titles, Some(2.));
        assert_eq!((icons[0].clone(), icons[1].1, moves), (icon("star", 1., at(0., 2.), 18.), 0., true));
        let (icons, moves) = shown(&mut strip, &titles, Some(2.1));
        assert!((icons[1].1 - 0.5).abs() < 1e-9 && (icons[1].2 - at(1., 2.)).abs() < 1e-9, "{icons:?}");
        assert!((icons[1].3 - 9.09).abs() < 1e-9 && moves);
        assert_eq!(shown(&mut strip, &titles, Some(2.25)), (vec![icon("star", 1., at(0., 2.), 18.), icon("new", 1., at(1., 2.), 18.)], false));

        titles.icons = names(&["new"]);
        let (icons, moves) = shown(&mut strip, &titles, Some(3.));
        assert_eq!((icons, moves), (vec![icon("star", 1., at(0., 2.), 18.), icon("new", 1., at(0., 1.), 18.)], true));
        let (icons, moves) = shown(&mut strip, &titles, Some(3.125));
        assert!(moves && (icons[0].1 - 0.5).abs() < 1e-9 && (icons[0].2 - at(0., 2.)).abs() < 1e-9, "{icons:?}");
        assert_eq!(shown(&mut strip, &titles, Some(3.25)), (vec![icon("new", 1., at(0., 1.), 18.)], false));

        titles.icons = names(&[]);
        assert_eq!(shown(&mut strip, &titles, None), (vec![], false));
    }
}
