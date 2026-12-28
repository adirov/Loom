use super::{Effect, Grid, Ink, Paint, Shell, Step, Theme, effects::Fields, scene::Pen, slider::put};
use crate::{
    layout::{box_model::Insets, page::input, style::COORDINATE},
    model::{Frame, Value},
    values::{Result, Values},
};
use loom_motion::{
    Align, Curve, LinearGeometry, LinearGlide, LinearOptions, LinearParts, LinearPlayback,
    Playback, Range, Rect,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bar {
    options: LinearOptions,
    playback: Option<Playback>,
    scrubber: std::sync::Arc<str>,
    fetching: Ink,
    preview: Ink,
}

pub(super) struct Animation {
    pub view: super::View,
    pub time: f64,
    pub media: f64,
    pub curve: Option<Curve>,
    pub target: Frame,
}

#[derive(Default)]
pub(super) struct Motion {
    scrubbed: Option<f64>,
    run: LinearPlayback,
    pub(super) shown: Option<LinearParts>,
    pub(super) ranges: Vec<Rect>,
    pub(super) wait: Option<f64>,
    end: Option<LinearParts>,
    glide: Option<LinearGlide>,
}

impl Motion {
    pub(super) fn preview(&mut self, fraction: Option<f64>) -> bool {
        if self.scrubbed == fraction {
            return false;
        }
        *self = Self { scrubbed: fraction, ..Self::default() };
        true
    }

    pub(super) fn keep_playback(&mut self) {
        *self = Self { run: std::mem::take(&mut self.run), ..Self::default() };
    }

    fn sample(
        &mut self,
        mut parts: LinearParts,
        target: LinearParts,
        curve: Option<Curve>,
        time: f64,
        scale: f64,
    ) -> LinearParts {
        if self.end != Some(target) {
            let from = self
                .shown
                .map(|p| self.glide.map_or(p, |g| g.place(p, time)));
            self.glide = LinearGlide::new(from.as_ref(), &target, curve, time);
            self.end = Some(target);
        }
        if self.glide.is_some_and(|g| g.is_over(time)) {
            self.glide = None;
        }
        if let Some(glide) = self.glide {
            parts = glide.place(parts, time);
            parts.progress.size.width = (parts.progress.width() * scale).floor() / scale;
        }
        self.shown = Some(parts);
        parts
    }
}

impl Bar {
    fn read_playback(values: Values<'_>, record: Option<Value>) -> Result<Option<Playback>> {
        let Some(record @ Value::Record(_)) = record else {
            return Ok(None);
        };
        let fields = Fields { values, record };
        let Some(duration) = fields.input("duration")?.double() else {
            return Ok(None);
        };
        let begin = fields.input("begin")?.double();
        let offset = fields.input("offset")?.double().unwrap_or(0.);
        let speed = fields.input("speed")?.double().unwrap_or(1.) as f32;
        let seek = fields.input("seek")?.double().and_then(|v| {
            let t = v.trunc();
            (t.is_finite() && t >= i64::MIN as f64 && t < -(i64::MIN as f64)).then_some(t as i64)
        });
        Ok(Some(Playback {
            duration,
            begin,
            offset,
            speed,
            seek,
        }))
    }

    pub fn read(
        values: Values<'_>,
        record: Value,
        playback: Option<Value>,
        theme: &mut Theme,
    ) -> Result<Self> {
        let fields = Fields { values, record };
        let color =
            |name, theme: &mut Theme| fields.ink(fields.find(name)?.unwrap_or(Value::Null), theme);
        let mut options = LinearOptions {
            align: match fields.input("align")?.text() {
                Some("center") => Align::Center,
                Some("top") => Align::Top,
                _ => Align::Bottom,
            },
            round: fields.input("round")?.truthy(),
            radius: fields.input("radius")?.double(),
            minimum: fields.input("minimum")?.truthy(),
            fetching: fields.input("fetching")?.double().unwrap_or(0.),
            preview: fields.input("preview")?.double(),
            ..Default::default()
        };
        let coordinate = |v| -> Result<Option<f64>> {
            Ok(input(values, v)?
                .double()
                .filter(|v| !v.is_nan())
                .map(|v| v.clamp(-COORDINATE, COORDINATE)))
        };
        for item in fields.list("ranges")?.unwrap_or_default() {
            if let Value::List(pair) = item
                && let &[a, b] = values.list(*pair)?
                && let (Some(start), Some(end)) = (coordinate(a)?, coordinate(b)?)
                && start <= end
            {
                options.ranges.push(Range { start, end });
            }
        }
        Ok(Self {
            options,
            playback: Self::read_playback(values, playback)?,
            scrubber: fields.input("scrubber")?.text().unwrap_or_default().into(),
            fetching: color("fetchingColor", theme)?,
            preview: color("previewColor", theme)?,
        })
    }

    pub fn draw(
        &self,
        frame: Frame,
        padding: Insets,
        height: f64,
        fraction: f64,
        grid: Grid,
        paint: &Paint,
        theme: &Theme,
        animation: Option<Animation>,
        pen: &mut Pen<'_>,
    ) {
        let scale = grid.density().max(1.);
        let geometry = LinearGeometry {
            height,
            options: self.options.clone(),
            insets: loom_motion::Insets {
                leading: padding.leading,
                trailing: padding.trailing,
                ..Default::default()
            },
        };
        let visible = !pen.unseen;
        let view = animation.as_ref().map(|a| a.view);
        let motion = animation.map(|a| {
            let state = pen.bar(a.view);
            (a, state)
        });
        let scrubbed = motion.as_ref().and_then(|(_, state)| state.scrubbed);
        let fraction = scrubbed.unwrap_or(fraction);
        let layout =
            |f: Frame| geometry.parts(fraction, &Rect::new(0., 0., f.width, f.height), scale, None);
        let mut parts = layout(frame);
        let mut playback_center = None;
        if let Some((animation, state)) = motion {
            state.wait = None;
            if scrubbed.is_some() {
                state.shown = Some(parts);
            } else if let Some(playback) = self.playback {
                let _ = state.run.apply(
                    &playback,
                    animation.media,
                    0.,
                    Rect::default(),
                    state.run.is_running(animation.media),
                );
                parts = parts.played(state.run.fraction(animation.media));
                playback_center = Some(parts.container.min_x() + parts.progress.width());
                parts.progress.size.width = (parts.progress.width() * scale).floor() / scale;
                let wait = state
                    .run
                    .wait(animation.media, parts.container.width() * scale);
                state.glide = None;
                state.end = None;
                state.shown = Some(parts);
                state.wait = wait.filter(|_| visible);
            } else {
                state.run = LinearPlayback::default();
                let target = if frame.width == animation.target.width
                    && frame.height == animation.target.height
                {
                    parts
                } else {
                    layout(animation.target)
                };
                parts = state.sample(parts, target, animation.curve, animation.time, scale);
                if visible && state.glide.is_some() {
                    state.wait = Some(super::motion::FRAME);
                }
            }
            state.ranges.clear();
            if let Some(wait) = state.wait {
                pen.again(wait);
            }
        }
        let track = parts.container;
        let shell = |x: f64, y: f64, rect: Rect, radius: f64| Shell {
            frame: Frame {
                x: x + rect.min_x(),
                y: y + rect.min_y(),
                width: rect.width(),
                height: rect.height(),
            },
            radii: [radius
                .max(0.)
                .min(rect.size.width.min(rect.size.height).max(0.) / 2.); 4],
            smooth: false,
        };
        if track.width() > 0. && track.height() > 0. {
            let radius = geometry.radius();
            let clip = shell(frame.x, frame.y, track, radius);
            let level = pen.level();
            pen.open(Effect::Clip(clip));
            if let Some(ink) = paint.background.shown() {
                put(pen, clip, theme.rgba(ink));
            }
            let fill = |rect, radius| shell(clip.frame.x, clip.frame.y, rect, radius);
            let loaded = theme.color(self.fetching, "disabledTrack");
            put(pen, fill(parts.fetching, radius), loaded);
            for range in geometry.visible_ranges(fraction) {
                let rect = geometry.range_frame(range, &track, scale);
                if let Some(view) = view {
                    pen.bar(view).ranges.push(rect);
                }
                put(pen, fill(rect, radius), loaded);
            }
            if let Some(preview) = parts.preview
                && let Some(ink) = self.preview.shown()
            {
                put(pen, fill(preview, 0.), theme.rgba(ink));
            }
            let progress = fill(parts.progress, geometry.progress_radius());
            let color = theme.color(paint.tint, "accent");
            if pen.native_cycle() {
                pen.put(Step::Fill { shell: progress, color });
            } else {
                put(pen, progress, color);
            }
            pen.close(level);
        }
        if !self.scrubber.is_empty() {
            pen.scrubber(
                Scrubber {
                    name: self.scrubber.clone(),
                    frame,
                    track,
                    progress: parts.progress.width(),
                    playback_center,
                    scale,
                },
                frame,
            );
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Scrubber {
    name: std::sync::Arc<str>,
    frame: Frame,
    track: Rect,
    progress: f64,
    playback_center: Option<f64>,
    scale: f64,
}

impl super::Scene {
    pub fn scrubber_name(&self, element: u32) -> Option<&str> {
        Some(&self.scrubbers.get(&element)?.name)
    }

    pub fn scrubber_frame(
        &self,
        element: u32,
        size: crate::layout::box_model::Size,
    ) -> Option<Frame> {
        let part = self.scrubbers.get(&element)?;
        let f = part.frame;
        let placed = LinearGeometry::default().scrubber(
            loom_motion::Size {
                width: size.width,
                height: size.height,
            },
            part.progress,
            &part.track,
            &Rect::new(0., 0., f.width, f.height),
            part.scale,
        );
        Some(Frame {
            x: f.x + part.playback_center.map_or(placed.origin.x, |center| center - size.width / 2.),
            y: f.y + placed.origin.y,
            width: size.width,
            height: size.height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::Constants, session::Input, values::Arena};

    #[test]
    fn linear_bar_retargets_from_its_current_width_and_stops_at_the_end() {
        let geometry = LinearGeometry::default();
        let bounds = Rect::new(0., 0., 101., 4.);
        let curve = Some(Curve::named("linear", 1., 0.));
        for scale in [1., 2.] {
            let mut state = Motion::default();
            let mut show = |time, value| {
                let parts = geometry.parts(value, &bounds, scale, None);
                state
                    .sample(parts, parts, curve, time, scale)
                    .progress
                    .width()
            };
            assert_eq!(show(0., 1.), 101.);
            assert_eq!(show(1., 0.), 101.);
            let middle = (50.5 * scale).floor() / scale;
            assert_eq!(show(1.5, 0.), middle);
            assert_eq!(show(1.5, 1.), middle);
            assert_eq!(show(2., 1.), (75.75 * scale).floor() / scale);
            assert_eq!(show(2.5, 1.), 101.);
            assert!(state.glide.is_none());
        }
    }

    #[test]
    fn scrubber_stays_inside_the_track_and_snaps_the_vertical_center() {
        use crate::{display::Scene, layout::box_model::Size};
        let mut scene = Scene::default();
        let size = Size {
            width: 8.,
            height: 8.,
        };
        for (progress, x) in [(0., 12.), (15.5, 25.5), (38., 44.)] {
            scene.scrubbers.insert(
                3,
                Scrubber {
                    name: "scrubber".into(),
                    frame: Frame {
                        x: 12.,
                        y: 3.,
                        width: 40.,
                        height: 15.,
                    },
                    track: Rect::new(2., 5., 38., 5.),
                    progress,
                    playback_center: None,
                    scale: 2.,
                },
            );
            assert_eq!(scene.scrubber_name(3), Some("scrubber"));
            assert_eq!(
                scene.scrubber_frame(3, size),
                Some(Frame {
                    x,
                    y: 6.5,
                    width: 8.,
                    height: 8.
                })
            );
        }
        assert!(scene.scrubber_frame(5, size).is_none());
    }

    #[test]
    fn linear_tracks_preserve_valid_buffered_intervals_and_preview_ink() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let ranges = [
            Input::List(&[Input::Double(0.2), Input::Double(0.7)]),
            Input::List(&[Input::Double(0.7), Input::Double(0.1)]),
            Input::List(&[Input::Int(0)]),
            Input::List(&[Input::Null, Input::Int(1)]),
        ];
        let record = Input::Record(&[
            ("align", Input::Text("center")),
            ("round", Input::Bool(true)),
            ("radius", Input::Int(0)),
            ("preview", Input::Double(0.6)),
            ("previewColor", Input::Text("#ff0000")),
            ("ranges", Input::List(&ranges)),
        ])
        .value(&constants, &mut arena)
        .unwrap();
        let mut theme = Theme::standard(false);
        let bar = Bar::read(
            Values {
                constants: &constants,
                arena: &arena,
            },
            record,
            None,
            &mut theme,
        )
        .unwrap();
        assert_eq!(bar.options.align, Align::Center);
        assert!(bar.options.round);
        assert_eq!(bar.options.radius, Some(0.));
        assert_eq!(
            bar.options.ranges,
            [Range {
                start: 0.2,
                end: 0.7
            }]
        );
        assert_eq!(bar.options.preview, Some(0.6));
        assert_eq!(theme.rgba(bar.preview), [1., 0., 0., 1.]);
    }

    #[test]
    fn linear_playback_clamps_before_begin_and_advances_on_media_clock() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let linear = Input::Record(&[("align", Input::Text("center")), ("round", Input::Bool(true))])
            .value(&constants, &mut arena)
            .unwrap();
        let clock = Input::Record(&[
            ("duration", Input::Double(180.)),
            ("begin", Input::Int(100)),
            ("offset", Input::Int(10)),
            ("speed", Input::Int(1)),
            ("seek", Input::Int(1)),
        ])
        .value(&constants, &mut arena)
        .unwrap();
        let mut theme = Theme::standard(false);
        let bar = Bar::read(
            Values {
                constants: &constants,
                arena: &arena,
            },
            linear,
            Some(clock),
            &mut theme,
        )
        .unwrap();
        assert_eq!(
            bar.playback,
            Some(Playback {
                duration: 180.,
                begin: Some(100.),
                offset: 10.,
                speed: 1.,
                seek: Some(1),
            })
        );
        let mut scene = crate::display::Scene::default();
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 180.,
            height: 12.,
        };
        let draw_at = |scene: &mut crate::display::Scene, media: f64| {
            scene.commands.clear();
            let mut pen = scene.pen(0, 0);
            bar.draw(
                frame,
                Insets::default(),
                4.,
                0.5,
                Grid { backing: 1., factor: 1. },
                &Paint::default(),
                &theme,
                Some(Animation {
                    view: super::super::View { element: 1, id: crate::identity::InstanceId(1) },
                    time: 0.,
                    media,
                    curve: None,
                    target: frame,
                }),
                &mut pen,
            );
            scene.commands.iter().rev().find_map(|c| match c.step {
                crate::display::Step::Fill { shell, .. } => Some(shell.frame.width),
                _ => None,
            })
        };
        assert_eq!(draw_at(&mut scene, 0.), None);
        assert_eq!(draw_at(&mut scene, 100.), Some(10.));
        assert_eq!(draw_at(&mut scene, 120.), Some(30.));
    }

    #[test]
    fn playback_centers_the_scrubber_before_snapping_the_progress_fill() {
        use crate::{display::Scene, layout::box_model::Size};
        let bar = Bar {
            options: LinearOptions { align: Align::Center, ..Default::default() },
            playback: Some(Playback {
                duration: 4.,
                begin: Some(0.),
                offset: 0.,
                speed: 1.,
                seek: None,
            }),
            scrubber: "knob".into(),
            fetching: Ink::NONE,
            preview: Ink::NONE,
        };
        let frame = Frame { x: 119., y: 307., width: 109., height: 12. };
        let theme = Theme::standard(false);
        for backing in [1., 2.] {
            let mut scene = Scene::default();
            for (media, center, fill) in [(0., 123.5, 0.), (1.25, 154.75, 31.), (4., 223.5, 100.)] {
                scene.commands.clear();
                bar.draw(
                    frame,
                    Insets { leading: 4.5, trailing: 4.5, ..Default::default() },
                    5.,
                    0.5,
                    Grid { backing, factor: 1. },
                    &Paint::default(),
                    &theme,
                    Some(Animation {
                        view: super::super::View { element: 1, id: crate::identity::InstanceId(1) },
                        time: 0.,
                        media,
                        curve: None,
                        target: frame,
                    }),
                    &mut scene.pen(3, 3),
                );
                assert_eq!(scene.scrubbers[&3].progress, fill);
                for side in [8., 16.] {
                    let size = Size { width: side, height: side };
                    let knob = scene.scrubber_frame(3, size).unwrap();
                    assert_eq!(knob.x, center - side / 2.);
                    assert_eq!(knob.y, 313. - side / 2.);
                }
            }
        }
    }

    #[test]
    fn zero_width_bar_keeps_its_scrubber() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(&[("scrubber", Input::Text("knob"))])
            .value(&constants, &mut arena)
            .unwrap();
        let mut theme = Theme::standard(false);
        let bar = Bar::read(Values { constants: &constants, arena: &arena }, record, None, &mut theme).unwrap();
        let mut scene = crate::display::Scene::default();
        let frame = Frame { x: 65., y: 307., width: 0., height: 12. };
        let mut pen = scene.pen(4, 4);
        bar.draw(frame, Insets { leading: 4.5, trailing: 4.5, ..Default::default() }, 5., 0.25, Grid { backing: 1., factor: 1. }, &Paint::default(), &theme, None, &mut pen);
        assert_eq!(scene.scrubber_name(4), Some("knob"));
        assert!(scene.commands.iter().any(|c| matches!(c.step, crate::display::Step::Group { effect: Effect::Clip(shell), .. } if shell.radii == [0.; 4])));
        assert!(scene.commands.iter().any(|c| matches!(c.step, crate::display::Step::Fill { shell, .. } if shell.frame.x == 60.5 && shell.frame.width == 2.)));
        assert!(scene.commands.iter().any(|c| matches!(c.step, crate::display::Step::Content(_))));
    }
}
