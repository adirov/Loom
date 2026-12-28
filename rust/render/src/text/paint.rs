#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Paint {
    pub hosted: bool,
    pub isolated: bool,
    pub selection: bool,
    pub quotes: bool,
    pub backgrounds: bool,
    pub spoilers: bool,
    pub shown: bool,
    pub only: bool,
    pub piece: bool,
    pub strikes: bool,
    pub underlined: bool,
    pub images: bool,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Save = 1,
    Configure,
    Select,
    Quotes,
    Backgrounds,
    Host,
    Inside,
    Outside,
    Lines,
    Strikes,
    Underlines,
    Restore,
    Images,
}

impl Paint {
    pub fn walk(self, mut emit: impl FnMut(Step)) {
        use Step::*;
        let save = !self.isolated || self.images;
        if self.hosted {
            emit(Save);
            emit(Configure);
        }
        if self.selection {
            emit(Select);
        }
        if self.quotes && !(self.hosted && self.only) {
            emit(Quotes);
        }
        if self.hosted {
            emit(Host);
            emit(Restore);
            return;
        }
        if self.backgrounds {
            emit(Backgrounds);
        }
        if save {
            emit(Save);
        }
        if self.spoilers && !self.shown {
            emit(if self.only { Inside } else { Outside });
        }
        emit(Configure);
        emit(Lines);
        if !self.piece && self.strikes {
            emit(Strikes);
        }
        if self.underlined {
            emit(Underlines);
        }
        if save {
            emit(Restore);
        }
        if !self.piece && self.images {
            emit(Images);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Range {
    pub start: usize,
    pub length: usize,
}

pub fn ink(colors: &[Range], span: Range, token: bool) -> isize {
    if token {
        return -1;
    }
    colors
        .iter()
        .position(|c| {
            c.start <= span.start && c.start.saturating_add(c.length) >= span.start.saturating_add(span.length)
        })
        .map_or(-1, |i| i as isize)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Line {
    pub span: Range,
    pub top: f64,
    pub bottom: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub drifts: bool,
    pub truncated: bool,
    pub recolor: bool,
    pub native_inks: bool,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Skip,
    Line,
    Runs,
    Color,
    Split,
    Recolor,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinePaint {
    pub mode: Mode,
    pub index: isize,
    pub save: bool,
}

impl Line {
    pub fn paint(self, colors: &[Range]) -> LinePaint {
        let mut index = -1;
        let mode = if self.bottom < self.min_y || self.top > self.max_y {
            Mode::Skip
        } else if !colors.is_empty() {
            index = ink(colors, self.span, self.truncated || self.drifts);
            if index >= 0 { Mode::Color } else { Mode::Split }
        } else if self.recolor {
            Mode::Recolor
        } else if self.native_inks || self.drifts {
            Mode::Runs
        } else {
            Mode::Line
        };
        let save = matches!(mode, Mode::Color | Mode::Split) && !self.drifts;
        LinePaint { mode, index, save }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    pub fn image(
        self,
        pixels: [usize; 2],
        image_scale: f64,
        scale: f64,
        visible: bool,
        only: bool,
        spoiler: bool,
    ) -> Self {
        if (!visible && only != spoiler) || !image_scale.is_finite() || image_scale <= 0. {
            return Self::default();
        }
        let [width, height] = pixels.map(|v| v as f64 / image_scale);
        let scale = scale.abs().max(1.);
        let snap = |v: f64| (v * scale).floor() / scale;
        Self {
            x: snap(self.x + (self.width - width) / 2.),
            y: snap(self.y + (self.height - height) / 2. + 1.),
            width,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::*;

    fn collect(plan: Paint) -> Vec<Step> {
        let mut out = vec![];
        plan.walk(|step| out.push(step));
        out
    }

    #[test]
    fn clips_glyphs_after_marks_but_restores_before_inline_images() {
        let base = Paint {
            isolated: true,
            selection: true,
            quotes: true,
            backgrounds: true,
            spoilers: true,
            images: true,
            underlined: true,
            strikes: true,
            ..Paint::default()
        };
        assert_eq!(
            collect(base),
            [
                Select,
                Quotes,
                Backgrounds,
                Save,
                Outside,
                Configure,
                Lines,
                Strikes,
                Underlines,
                Restore,
                Images
            ]
        );
        assert_eq!(
            collect(Paint {
                only: true,
                piece: true,
                ..base
            }),
            [
                Select,
                Quotes,
                Backgrounds,
                Save,
                Inside,
                Configure,
                Lines,
                Underlines,
                Restore
            ]
        );
        assert_eq!(
            collect(Paint {
                isolated: true,
                shown: true,
                spoilers: true,
                ..Paint::default()
            }),
            [Configure, Lines]
        );
    }

    #[test]
    fn hosted_decorations_wrap_letters_without_repeating_inline_marks() {
        let base = Paint {
            hosted: true,
            quotes: true,
            selection: true,
            images: true,
            ..Paint::default()
        };
        assert_eq!(collect(base), [Save, Configure, Select, Quotes, Host, Restore]);
        assert_eq!(
            collect(Paint { only: true, ..base }),
            [Save, Configure, Select, Host, Restore]
        );
    }

    #[test]
    fn splits_overlapping_ink_and_truncation_without_coloring_tokens() {
        let span = Range { start: 2, length: 5 };
        let colors = [Range { start: 1, length: 3 }, span];
        let line = Line {
            span,
            ..Line::default()
        };
        assert_eq!(
            line.paint(&colors),
            LinePaint {
                mode: Mode::Color,
                index: 1,
                save: true
            }
        );
        assert_eq!(ink(&colors, span, true), -1);
        assert_eq!(line.paint(&colors[..1]).mode, Mode::Split);
        assert_eq!(
            Line {
                truncated: true,
                ..line
            }
            .paint(&colors)
            .mode,
            Mode::Split
        );
        let rtl = Line { drifts: true, ..line };
        assert_eq!(
            rtl.paint(&colors),
            LinePaint {
                mode: Mode::Split,
                index: -1,
                save: false
            }
        );
        assert_eq!(rtl.paint(&[]).mode, Mode::Runs);
        assert_eq!(Line { recolor: true, ..rtl }.paint(&[]).mode, Mode::Recolor);
    }

    #[test]
    fn a_line_touching_either_clip_edge_remains_visible() {
        let line = Line {
            top: 2.,
            bottom: 5.,
            min_y: 5.,
            max_y: 9.,
            ..Line::default()
        };
        assert_eq!(line.paint(&[]).mode, Mode::Line);
        assert_eq!(Line { bottom: 4.9, ..line }.paint(&[]).mode, Mode::Skip);
        assert_eq!(
            Line {
                top: 9.,
                bottom: 11.,
                ..line
            }
            .paint(&[])
            .mode,
            Mode::Line
        );
        assert_eq!(
            Line {
                top: 9.1,
                bottom: 11.,
                ..line
            }
            .paint(&[])
            .mode,
            Mode::Skip
        );
    }

    #[test]
    fn embedded_pixels_obey_spoilers_and_floor_to_backing_grid() {
        let frame = Bounds {
            x: -0.3,
            y: 1.7,
            width: 12.,
            height: 10.,
        };
        let place = |shown, only, spoiler| frame.image([20, 10], 2., -2., shown, only, spoiler);
        assert_eq!(place(false, false, true), Bounds::default());
        assert_eq!(place(false, true, false), Bounds::default());
        assert_eq!(
            place(true, false, true),
            Bounds {
                x: 0.5,
                y: 5.,
                width: 10.,
                height: 5.
            }
        );
        assert_eq!(place(false, true, true), place(false, false, false));
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    pub live: bool,
    pub visible: bool,
    pub background: bool,
    pub attached: bool,
}

pub fn playback(visible: bool, foreground: bool, covered: bool, background: bool, hosts: usize) -> Playback {
    let active = foreground && !covered;
    let visible = visible && (active || background);
    Playback {
        live: visible || !covered && hosts > 0,
        visible,
        background: visible && !active,
        attached: !covered,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Start {
    pub since: f64,
    pub budget: isize,
    pub held: bool,
    pub changed: bool,
}

pub fn start(
    playing: bool,
    playable: bool,
    leaves: bool,
    since: f64,
    now: f64,
    dwell: f64,
    budget: isize,
) -> Start {
    let mut state = Start {
        since: if playable { since } else { 0. },
        budget,
        changed: playing != playable,
        held: false,
    };
    if state.changed && playable && budget < isize::MAX {
        if state.since == 0. {
            state.since = now;
        }
        state.held = leaves || now - state.since < dwell || budget <= 0;
        state.changed = !state.held;
        state.budget -= isize::from(state.changed);
    }
    state
}

#[test]
fn playback_preserves_attached_hosts_and_respects_occlusion() {
    assert_eq!(playback(true, true, true, false, 1), Playback::default());
    let off = playback(false, true, false, false, 1);
    assert!(off.live && !off.visible && off.attached);
    assert!(playback(true, false, false, true, 0).background);
    assert!(!playback(false, true, false, true, 0).live);
}

#[test]
fn hosted_media_waits_for_dwell_and_capacity_and_stops_without_a_budget() {
    let held = start(false, true, false, 0., 10., 0.2, 1);
    assert!(held.held && !held.changed);
    let next = start(false, true, false, held.since, 10.3, 0.2, 1);
    assert!(next.changed && !next.held && next.budget == 0);
    assert!(start(false, true, true, held.since, 11., 0.2, 1).held);
    assert!(start(false, true, false, held.since, 11., 0.2, 0).held);
    let stopped = start(true, false, true, next.since, 11., 0.2, 0);
    assert!(stopped.changed && stopped.since == 0.);
}
