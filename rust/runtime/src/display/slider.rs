use super::scene::Pen;
use super::{Cap, Effect, Grid, Ink, Join, Paint, Rgba, Shell, Step, Stroke, Theme};
use crate::controls::seek::VerticalTrack;
use crate::layout::page::input;
use crate::layout::style::Input;
use crate::layout::tree::Kind;
use crate::model::Frame;
use crate::session::EvaluatedProperty;
use crate::values::{Result, Values};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Bar,
    Plain,
    Vertical { width: f64, off: Ink },
    Line(f64),
    Knob { diameter: f64, origin: Option<f64> },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Slider {
    bar: Option<Box<super::linear_bar::Bar>>,
    form: Form,
    fraction: f64,
}

impl Slider {
    pub(super) fn is_linear(&self) -> bool {
        self.bar.is_some()
    }

    pub(super) fn read(
        values: Values<'_>,
        props: &[EvaluatedProperty],
        kind: Kind,
        theme: &mut Theme,
    ) -> Result<Option<Self>> {
        let (mut value, mut low, mut high) = (0., 0., 1.);
        let (mut line, mut diameter, mut origin) = (None, None, None);
        let mut off = Input::Null;
        let (mut vertical, mut linear, mut playback) = (false, None, None);
        for p in props.iter().filter(|p| p.action.is_none()) {
            let v = input(values, p.value)?;
            let number = v.double().filter(|n| !n.is_nan());
            let finite = || Some(v.finite()).filter(|n| n.is_finite());
            match p.key {
                30 | 37 => value = number.unwrap_or(0.),
                31 => low = number.unwrap_or(0.),
                32 => high = number.unwrap_or(1.),
                119 => line = finite(),
                154 => off = v,
                169 => linear = (v != Input::Null).then_some(p.value),
                170 => playback = (v != Input::Null).then_some(p.value),
                188 => vertical = v.truthy(),
                202 => diameter = finite().filter(|d| *d > 0.),
                203 => origin = finite(),
                _ => {}
            }
        }
        let fraction = |v: f64| {
            if high > low {
                ((v - low) / (high - low)).min(1.).max(0.)
            } else {
                0.
            }
        };
        let form = if kind == Kind::Progress {
            Form::Bar
        } else if vertical {
            Form::Vertical {
                width: line.unwrap_or(4.).max(0.),
                off: off.text().map_or(Ink::NONE, |s| theme.ink(s, false)),
            }
        } else if let Some(height) = line {
            Form::Line(height.max(0.))
        } else if let Some(diameter) = diameter {
            Form::Knob {
                diameter,
                origin: origin.map(fraction),
            }
        } else {
            Form::Plain
        };
        let bar = if let (Form::Line(_), Some(record)) = (form, linear) {
            Some(Box::new(super::linear_bar::Bar::read(
                values, record, playback, theme,
            )?))
        } else {
            None
        };
        Ok(Some(Self {
            bar,
            form,
            fraction: fraction(value),
        }))
    }

    pub(super) fn draw(
        &self,
        frame: Frame,
        padding: crate::layout::box_model::Insets,
        grid: Grid,
        paint: &Paint,
        theme: &Theme,
        motion: Option<super::linear_bar::Animation>,
        pen: &mut Pen<'_>,
    ) {
        if let (Some(bar), Form::Line(height)) = (&self.bar, self.form) {
            return bar.draw(
                frame,
                padding,
                height,
                self.fraction,
                grid,
                paint,
                theme,
                motion,
                pen,
            );
        }
        let bounds = super::list::inset(frame, padding);
        if let Form::Vertical { width, off } = self.form {
            let [track, fill, knob] = vertical(bounds, width, self.fraction, grid.density());
            put(pen, track, theme.color(paint.background, "track"));
            put(pen, fill, theme.color(paint.tint, "accent"));
            pen.put(Step::Shadow {
                shell: knob,
                offset: [0., 2.],
                radius: 5.,
                color: [0., 0., 0., 0.3],
            });
            put(pen, knob, theme.color(paint.foreground, "card"));
            let ring = if self.fraction == 0. {
                off.or(paint.border_ink)
            } else {
                paint.border_ink
            };
            pen.put(Step::Border {
                shell: knob,
                stroke: Stroke {
                    width: 2.,
                    color: theme.color(ring, "accent"),
                    dash: Default::default(),
                    phase: 0.,
                    trim: None,
                    cap: Cap::Butt,
                    join: Join::Miter,
                },
            });
            return;
        }
        let (w, h) = (bounds.width, bounds.height);
        let shell = |x, y, width, height, radius| Shell {
            frame: Frame {
                x: bounds.x + x,
                y: bounds.y + y,
                width,
                height,
            },
            radii: [radius; 4],
            smooth: false,
        };
        let scale = grid.density().max(1.);
        let snap = |x: f64| (x * scale).floor() / scale;
        let filled = self.fraction * w;
        let (track, fill, knob, tick) = match self.form {
            Form::Knob { diameter, origin } => {
                let inset = diameter / 2.;
                let width = (w - diameter).max(1.);
                let current = inset + width * self.fraction;
                let start = inset + width * origin.unwrap_or(0.);
                let y = ((h - 2.) / 2.).floor();
                (
                    shell(inset, y, width, 2., 0.),
                    shell(current.min(start), y, (current - start).abs(), 2., 0.),
                    Some(shell(
                        current - inset,
                        ((h - diameter) / 2.).floor(),
                        diameter,
                        diameter,
                        inset,
                    )),
                    origin.map(|_| shell(start - 2., ((h - 12.) / 2.).floor(), 4., 12., 0.)),
                )
            }
            form => {
                let (height, y, filled) = match form {
                    Form::Line(height) => (height, snap((h - height) / 2.), snap(filled)),
                    Form::Bar => (h, 0., filled),
                    _ => (4., (h - 4.) / 2., filled),
                };
                let r = height / 2.;
                let fill_radius = if form == Form::Plain {
                    r.min(filled / 2.)
                } else {
                    r
                };
                (
                    shell(0., y, w, height, r),
                    shell(0., y, filled, height, fill_radius),
                    (form != Form::Bar)
                        .then(|| shell((filled - h / 2.).min(w - h).max(0.), 0., h, h, h / 2.)),
                    None,
                )
            }
        };
        let line = matches!(self.form, Form::Line(_));
        let tint = if line {
            paint.tint
        } else {
            paint.tint.or(paint.foreground)
        };
        let accent = theme.color(tint, "accent");
        put(pen, track, theme.color(paint.background, "track"));
        let level = pen.level();
        if line {
            pen.open(Effect::Clip(track));
        }
        if matches!(self.form, Form::Knob { .. }) && fill.frame.width == 0. {
            pen.put(Step::Fill { shell: fill, color: accent });
        } else {
            put(pen, fill, accent);
        }
        pen.close(level);
        if let Some(tick) = tick {
            put(pen, tick, accent);
        }
        if let Some(knob) = knob {
            if line {
                put(pen, knob, theme.color(paint.border_ink, "separator"));
                let f = knob.frame;
                let disc = shell(
                    f.x - bounds.x + 1.,
                    f.y - bounds.y + 1.,
                    f.width - 2.,
                    f.height - 2.,
                    knob.radii[0] - 1.,
                );
                put(pen, disc, theme.color(paint.foreground, "card"));
            } else {
                let (dy, radius, alpha) = if matches!(self.form, Form::Knob { .. }) {
                    (0.5, 0.75, 0.5)
                } else {
                    (1., 2., 0.25)
                };
                pen.put(Step::Shadow {
                    shell: knob,
                    offset: [0., dy],
                    radius,
                    color: [0., 0., 0., alpha],
                });
                put(pen, knob, [1.; 4]);
            }
        }
    }
}

pub(super) fn put(pen: &mut Pen<'_>, shell: Shell, color: Rgba) {
    if shell.frame.width > 0. && shell.frame.height > 0. {
        pen.put(Step::Fill { shell, color });
    }
}

fn vertical(content: Frame, width: f64, fraction: f64, scale: f64) -> [Shell; 3] {
    let track = VerticalTrack::new(content);
    let device = scale.max(1.);
    let x = |w: f64| ((content.x + content.width / 2. - w / 2.) * device).floor() / device;
    let knob_y = ((track.top - content.width / 2. + (1. - fraction) * track.length) * device)
        .round()
        / device;
    let fill_y = knob_y + content.width / 2.;
    let pill = |w: f64, y: f64, height: f64| Shell {
        frame: Frame {
            x: x(w),
            y,
            width: w,
            height,
        },
        radii: [w / 2.; 4],
        smooth: false,
    };
    [
        pill(width, track.top, track.length),
        pill(width, fill_y, (track.top + track.length - fill_y).max(0.)),
        pill(content.width, knob_y, content.width),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vertical_slider_places_the_fill_at_the_rounded_thumb_center() {
        let content = Frame {
            x: 6.,
            y: 11.,
            width: 18.,
            height: 78.,
        };
        for (value, scale, y) in [
            (0., 1., 71.),
            (0.375, 1., 49.),
            (0.375, 2., 48.5),
            (1., 2., 11.),
        ] {
            let [track, fill, knob] = vertical(content, 4., value, scale);
            assert_eq!(
                track.frame,
                Frame {
                    x: 13.,
                    y: 20.,
                    width: 4.,
                    height: 60.
                }
            );
            assert_eq!(
                knob.frame,
                Frame {
                    x: 6.,
                    y,
                    width: 18.,
                    height: 18.
                }
            );
            assert_eq!(
                fill.frame,
                Frame {
                    x: 13.,
                    y: y + 9.,
                    width: 4.,
                    height: 71. - y
                }
            );
        }
    }
}
