use super::widgets::{Control, Kind};
use crate::model::TableRange;

pub const SHIFT: u32 = 1 << 17;
pub const CONTROL: u32 = 1 << 18;
pub const OPTION: u32 = 1 << 19;
pub const COMMAND: u32 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChord {
    pub key: String,
    pub code: u16,
    pub character: char,
    pub modifiers: u32,
}

impl KeyChord {
    pub fn parse(text: &str) -> Option<Self> {
        let lower = text.to_lowercase();
        let mut parts = lower.split('+').filter(|s| !s.is_empty());
        let key = parts.next_back()?;
        let (code, character) = match key {
            "tab" => (48, '\t'),
            "space" => (49, ' '),
            "return" => (36, '\r'),
            "enter" => (76, '\r'),
            "escape" => (53, '\x1b'),
            "left" => (123, '\u{f702}'),
            "right" => (124, '\u{f703}'),
            "down" => (125, '\u{f701}'),
            "up" => (126, '\u{f700}'),
            "delete" => (51, '\x7f'),
            "pageup" => (116, '\u{f72c}'),
            "pagedown" => (121, '\u{f72d}'),
            "home" => (115, '\u{f729}'),
            "end" => (119, '\u{f72b}'),
            "forwarddelete" => (117, '\u{f728}'),
            _ if key.len() == 1 && key != "_" => {
                let i = "asdfhgzxcv_bqweryt123465_97_80_ou_ip_lj_k____nm".find(key)?;
                (i as u16, key.as_bytes()[0] as char)
            }
            _ => return None,
        };
        let mut modifiers = 0;
        for part in parts {
            modifiers |= match part {
                "shift" => SHIFT,
                "cmd" => COMMAND,
                "ctrl" => CONTROL,
                "option" => OPTION,
                _ => return None,
            };
        }
        Some(Self {
            key: key.into(),
            code,
            character,
            modifiers,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyResult {
    Pass,
    Consume,
    Clear,
    Activate,
    Adjust(i32),
    Select(bool),
}

pub fn focused_key(key: &str, control: Control) -> KeyResult {
    match key {
        "escape" => KeyResult::Clear,
        "space" | "return" | "enter" => {
            let takes = !matches!(
                control.kind,
                Kind::Segments
                    | Kind::Chart
                    | Kind::ChartLegend
                    | Kind::ChartPreview
                    | Kind::PieChart
            );
            if takes && control.can_activate() {
                KeyResult::Activate
            } else {
                KeyResult::Consume
            }
        }
        "left" | "right" if matches!(control.kind, Kind::Slider | Kind::StepSlider) => {
            if control.busy || control.disabled {
                KeyResult::Consume
            } else {
                KeyResult::Adjust(if (key == "right") != control.mirrored {
                    1
                } else {
                    -1
                })
            }
        }
        "up" | "down" if control.kind == Kind::Slider && control.vertical => {
            if control.busy || control.disabled {
                KeyResult::Consume
            } else {
                KeyResult::Adjust(if key == "up" { 1 } else { -1 })
            }
        }
        "left" | "right" if control.kind == Kind::Segments => {
            if control.busy || control.disabled { KeyResult::Consume } else { KeyResult::Select(key == "right") }
        }
        "left" | "right" if control.busy => KeyResult::Consume,
        _ => KeyResult::Pass,
    }
}

pub fn scroll_step(key: &str, back: bool, page: f64, arrows: bool) -> Option<f64> {
    if key.eq_ignore_ascii_case("pageup") {
        Some(-page)
    } else if key.eq_ignore_ascii_case("pagedown") {
        Some(page)
    } else if key.eq_ignore_ascii_case("space") {
        Some(if back { -page } else { page })
    } else if key.eq_ignore_ascii_case("home") {
        Some(-f64::MAX)
    } else if key.eq_ignore_ascii_case("end") {
        Some(f64::MAX)
    } else if arrows && key.eq_ignore_ascii_case("up") {
        Some(-40.)
    } else if arrows && key.eq_ignore_ascii_case("down") {
        Some(40.)
    } else {
        None
    }
}

#[derive(Default, Debug)]
pub struct FocusNode {
    pub children: TableRange,
    pub kind: Kind,
    pub interactive: bool,
    pub silent: bool,
    pub disabled: bool,
    pub hidden: bool,
    pub skips_tab: bool,
}

#[derive(Default, Debug)]
pub struct FocusOrder {
    items: Vec<u32>,
    left_out: Vec<(u32, u32)>,
    pending: Vec<(u32, bool)>,
}

impl FocusOrder {
    pub fn items(&self) -> &[u32] {
        &self.items
    }

    pub fn left_out(&self) -> &[(u32, u32)] {
        &self.left_out
    }

    pub fn rebuild(
        &mut self,
        nodes: &[FocusNode],
        logical_children: &[u32],
        root: u32,
        kept: Option<u32>,
        fields_only: bool,
    ) -> Option<&[u32]> {
        self.items.clear();
        self.left_out.clear();
        self.pending.clear();
        self.pending.push((root, false));
        let mut budget = nodes.len();
        while let Some((id, silent)) = self.pending.pop() {
            budget = budget.checked_sub(1)?;
            let node = nodes.get(id as usize)?;
            if node.hidden || node.skips_tab {
                continue;
            }
            let silent = node.silent || silent;
            if kept == Some(id)
                || !node.disabled
                    && (node.kind == Kind::Field || !silent && !fields_only && node.interactive)
            {
                self.items.push(id);
                if node.kind == Kind::Button && !node.disabled {
                    continue;
                }
            } else {
                self.left_out.push((id, self.items.len() as u32));
            }
            let children = node.children.slice(logical_children)?;
            if children.len() + self.pending.len() > budget {
                return None;
            }
            for &child in children.iter().rev() {
                if child <= id {
                    return None;
                }
                self.pending.push((child, silent));
            }
        }
        Some(&self.items)
    }

    pub fn step(
        items: &[u32],
        left_out: &[(u32, u32)],
        from: Option<u32>,
        forward: bool,
    ) -> Option<u32> {
        match from.and_then(|id| left_out.iter().find(|place| place.0 == id)) {
            Some(&(_, at)) if !items.is_empty() => {
                let at = at as usize + if forward { 0 } else { items.len() - 1 };
                Some(items[at % items.len()])
            }
            _ => Self::next(items, from, forward),
        }
    }

    pub fn next(items: &[u32], after: Option<u32>, forward: bool) -> Option<u32> {
        let Some(at) = after.and_then(|id| items.iter().position(|x| *x == id)) else {
            return if forward { items.first() } else { items.last() }.copied();
        };
        let next = if forward {
            (at + 1) % items.len()
        } else if at == 0 {
            items.len() - 1
        } else {
            at - 1
        };
        Some(items[next])
    }
}

impl FocusOrder {
    pub fn first_scroll(
        &mut self,
        nodes: &[FocusNode],
        children: &[u32],
        root: u32,
        matches: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        self.pending.clear();
        self.pending.push((root, false));
        let mut remaining = nodes.len();
        while let Some((id, _)) = self.pending.pop() {
            remaining = remaining.checked_sub(1)?;
            let node = nodes.get(id as usize)?;
            if node.hidden {
                continue;
            }
            if matches(id) {
                return Some(id);
            }
            let kids = node.children.slice(children)?;
            if kids.len() > remaining.saturating_sub(self.pending.len()) {
                return None;
            }
            for &kid in kids.iter().rev() {
                if kid <= id {
                    return None;
                }
                self.pending.push((kid, false));
            }
        }
        None
    }
    pub fn fields_after(items: &[u32], control: Option<u32>, is_input: bool) -> &[u32] {
        if is_input {
            return &[];
        }
        control
            .and_then(|id| items.iter().position(|&e| e == id))
            .map_or(&[], |i| &items[i + 1..])
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct FocusAncestor {
    pub parent: Option<u32>,
    pub layout_parent: Option<u32>,
    pub transparent: bool,
    pub chosen: Option<Option<u32>>,
    pub hidden: bool,
    pub skips_tab: bool,
    pub withheld: bool,
    pub field_id: Option<u32>,
}
pub struct FocusAncestry<'a> {
    pub nodes: &'a [FocusAncestor],
    pub root: u32,
}
impl FocusAncestry<'_> {
    fn chain(&self, id: u32, layout: bool) -> impl Iterator<Item = (u32, &FocusAncestor)> {
        std::iter::successors(Some(id), move |&id| {
            let n = self.nodes.get(id as usize)?;
            if layout { n.layout_parent } else { n.parent }.filter(|&p| p < id)
        })
        .map_while(|id| Some((id, self.nodes.get(id as usize)?)))
    }
    pub fn visible(&self, id: u32, for_tab: bool) -> bool {
        for (child, n) in self.chain(id, false) {
            if n.hidden || for_tab && n.skips_tab {
                return false;
            }
            if child == self.root {
                return true;
            }
            if !n.transparent
                && let Some(owner) = n.layout_parent.and_then(|i| self.nodes.get(i as usize))
                && owner.chosen.is_some_and(|page| page != Some(child))
            {
                return false;
            }
        }
        false
    }
    pub fn selected(&self, id: u32) -> bool {
        self.chain(id, true).all(|(child, n)| {
            n.layout_parent
                .and_then(|p| self.nodes.get(p as usize))
                .is_none_or(|owner| owner.chosen.is_none_or(|page| page == Some(child)))
        })
    }
    pub fn speaks(&self, focused: Option<u32>, row: u32) -> bool {
        let Some(focused) = focused.filter(|&id| id != row) else {
            return false;
        };
        for (id, n) in self.chain(focused, false) {
            if id == row {
                return true;
            }
            if n.hidden || n.withheld {
                return false;
            }
        }
        false
    }
    pub fn withheld(&self, id: u32) -> bool {
        self.chain(id, false).any(|(_, n)| n.hidden || n.withheld)
    }
    pub fn field_id(&self, id: u32) -> Option<u32> {
        self.chain(id, false).find_map(|(_, n)| n.field_id)
    }
}
pub fn reveal_delta(
    frame: crate::model::Frame,
    viewport: crate::model::Frame,
    horizontal: bool,
    top: f64,
    bottom: f64,
) -> Option<f64> {
    let (start, end, low, high) = if horizontal {
        (
            frame.x,
            frame.x + frame.width,
            viewport.x,
            viewport.x + viewport.width,
        )
    } else {
        let top = top.max(0.);
        let bottom = viewport.height - bottom.max(0.);
        let (top, bottom) = if top < bottom {
            (top, bottom)
        } else {
            (0., viewport.height)
        };
        (
            frame.y,
            frame.y + frame.height,
            viewport.y + top,
            viewport.y + bottom,
        )
    };
    if start < low {
        Some(start - low - 8.)
    } else if start > low && end > high {
        Some(super::swift_min(end - high + 8., start - low))
    } else {
        None
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn vertical_reveal_falls_back_to_full_viewport_when_insets_leave_no_room() {
        let viewport = crate::model::Frame {
            width: 100.,
            height: 100.,
            ..Default::default()
        };
        let frame = crate::model::Frame {
            y: 55.,
            height: 10.,
            ..Default::default()
        };

        assert_eq!(reveal_delta(frame, viewport, false, 60., 50.), None);

        let frame = crate::model::Frame {
            y: 95.,
            height: 10.,
            ..Default::default()
        };
        assert_eq!(reveal_delta(frame, viewport, false, 60., 50.), Some(13.));
    }

    #[test]
    fn return_activates_and_escape_clears() {
        let button = Control {
            kind: Kind::Button,
            ..Default::default()
        };
        for name in ["space", "return", "enter"] {
            assert_eq!(focused_key(name, button), KeyResult::Activate);
        }
        assert_eq!(focused_key("escape", button), KeyResult::Clear);
        for name in ["tab", "left", "up", "home"] {
            assert_eq!(focused_key(name, button), KeyResult::Pass);
        }
    }
    #[test]
    fn horizontal_keys_follow_slider_direction() {
        for kind in [Kind::Slider, Kind::StepSlider] {
            for mirrored in [false, true] {
                let c = Control {
                    kind,
                    mirrored,
                    ..Default::default()
                };
                let dir = if mirrored { -1 } else { 1 };
                assert_eq!(focused_key("left", c), KeyResult::Adjust(-dir));
                assert_eq!(focused_key("right", c), KeyResult::Adjust(dir));
            }
        }
    }
    #[test]
    fn only_vertical_sliders_claim_up_and_down() {
        for kind in [Kind::Slider, Kind::StepSlider] {
            let c = Control {
                kind,
                ..Default::default()
            };
            assert_eq!(focused_key("up", c), KeyResult::Pass);
        }
        let c = Control {
            kind: Kind::Slider,
            vertical: true,
            ..Default::default()
        };
        assert_eq!(focused_key("up", c), KeyResult::Adjust(1));
        assert_eq!(focused_key("down", c), KeyResult::Adjust(-1));
    }
}
