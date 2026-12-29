use super::*;

impl Kick {
    pub fn offset(&self, time: f64, speed: f64) -> f64 {
        let since = time - self.delay * speed;
        self.amplitude
            * (self.kick.scaled(speed).unit(since)
                - self
                    .settle
                    .scaled(speed)
                    .unit(since - self.duration * speed))
    }
}

impl MorphSettings {
    pub fn share(&self, height: f64) -> f64 {
        min(
            1.,
            max(
                0.5,
                (height - self.kick_minimum_height)
                    / (self.kick_full_height - self.kick_minimum_height),
            ),
        )
    }
}

impl Morph {
    pub fn new(
        source: Rect,
        destination: Rect,
        destination_radius: f64,
        settings: MorphSettings,
        presented: bool,
    ) -> Self {
        let initial = Value::new(if presented { 1. } else { 0. });
        let mut v = Self {
            source,
            destination,
            destination_radius,
            settings,
            presented,
            progress: initial,
            presence: initial,
            retention: initial,
            ..Self::default()
        };
        v.rounding.current = Value::new(if presented {
            destination_radius
        } else {
            v.start_radius()
        });
        v
    }

    fn start_radius(&self) -> f64 {
        self.destination_radius
            + (self.destination.width() / 2. - self.destination_radius)
                * self.settings.corner_radius_reach
    }

    pub fn at_rest(&self) -> bool {
        self.progress.at_rest()
            && self.presence.at_rest()
            && (!self.presented || self.retention.at_rest())
            && self.neck.at_rest()
            && self.defocus.at_rest()
            && self.zoom.at_rest()
            && self.lens.at_rest()
            && (!self.presented || self.rounding.at_rest())
            && self.carried.at_rest()
            && self.source_carried.at_rest()
            && self.active().all(|i| self.time - i.start > 1.5)
    }

    fn active(&self) -> impl Iterator<Item = &Impulse> {
        self.impulses.iter().take(self.count.into())
    }

    fn kick(&self, source: bool, velocity: bool) -> f64 {
        let carried = if source {
            self.source_carried
        } else {
            self.carried
        };
        let start = if velocity {
            carried.velocity
        } else {
            carried.value
        };
        self.active()
            .filter(|i| i.source == source)
            .fold(start, |sum, i| {
                let offset = |delta: f64| {
                    i.kick
                        .offset(self.time - i.start + delta, self.settings.speed)
                };
                if velocity {
                    let step = 1e-4;
                    sum + i.weight * (offset(step) - offset(-step)) / (2. * step)
                } else {
                    sum + i.weight * offset(0.)
                }
            })
    }

    fn carry(&self, source: bool, spring: Spring) -> Value {
        Value {
            value: self.kick(source, false),
            velocity: self.kick(source, true),
            target: 0.,
            spring: spring.scaled(self.settings.speed),
        }
    }

    pub fn present(&mut self, presented: bool) {
        if self.presented == presented {
            return;
        }
        let reopening = !self.progress.at_rest();
        self.presented = presented;
        let s = &self.settings;
        let speed = s.speed;
        let goal = if presented { 1. } else { 0. };
        self.progress.move_to(
            goal,
            if presented {
                s.main_eject_spring
            } else {
                s.main_absorb_spring
            }
            .scaled(speed),
        );
        self.presence
            .move_to(goal, s.content_fade_spring.scaled(speed));
        if !presented {
            self.retention.move_to(0., s.dismiss_fade_spring);
        } else if self.progress.value < 0.01 {
            self.retention.place(1.);
        } else {
            self.retention
                .move_to(1., s.content_fade_spring.scaled(speed));
        }

        self.rounding.reset();
        if presented {
            let full = self.start_radius();
            if reopening {
                self.rounding
                    .current
                    .move_to(full, s.corner_radius_restart_spring.scaled(speed));
            } else {
                self.rounding.current.place(full);
            }
            let delay = if reopening {
                s.corner_radius_reopen_delay
            } else {
                s.corner_radius_delay
            };
            self.rounding.move_to(
                self.time,
                self.destination_radius,
                s.corner_radius_spring.scaled(speed),
                delay * speed,
            );
        } else {
            self.rounding.current.move_to(
                self.destination.width() / 2.,
                s.main_absorb_spring.scaled(speed),
            );
        }

        self.neck.reset();
        self.neck
            .current
            .move_to(s.gaussian_radius, s.smooth_on_spring.scaled(speed));
        let off = if presented {
            s.smooth_off_delay_eject
        } else {
            s.smooth_off_delay_absorb
        };
        self.neck.move_to(
            self.time,
            0.,
            s.smooth_off_spring.scaled(speed),
            off * speed,
        );

        let target = if presented {
            self.destination
        } else {
            self.source
        };
        let share =
            unit((target.height() - s.blur_out_scale_from_height) / s.blur_out_scale_height_span);
        let scale = s.blur_out_max_scale + (s.blur_out_min_scale - s.blur_out_max_scale) * share;
        let depth = s.lens_displacement
            * min(
                1.,
                min(target.width(), target.height()) / s.lens_displacement_side,
            );
        let delay = if presented {
            s.blur_in_delay_eject
        } else {
            s.blur_in_delay_absorb
        };
        for (channel, value) in [(&mut self.defocus, 1.), (&mut self.zoom, scale - 1.)] {
            channel.reset();
            channel
                .current
                .move_to(value, s.blur_out_spring.scaled(speed));
            channel.move_to(self.time, 0., s.blur_in_spring.scaled(speed), delay * speed);
        }

        self.lens.reset();
        let (on, off, on_delay, off_delay) = if presented {
            (
                s.lens_on_spring_eject,
                s.lens_off_spring_eject,
                s.lens_on_delay_eject,
                s.lens_off_delay_eject,
            )
        } else {
            (
                s.lens_on_spring_absorb,
                s.lens_off_spring_absorb,
                0.,
                s.lens_off_delay_absorb,
            )
        };
        self.lens
            .move_to(self.time, depth, on.scaled(speed), on_delay * speed);
        self.lens
            .move_to(self.time, 0., off.scaled(speed), off_delay * speed);

        if !presented {
            self.carried = self.carry(false, s.kick_carry_spring);
        }
        self.source_carried = self.carry(true, s.source_kick_carry_spring);
        let down = if self.destination.mid_y() >= self.source.mid_y() {
            1.
        } else {
            -1.
        };
        let weight = down * s.share(self.destination.height());
        let start = self.time;
        if presented {
            let index = usize::from(self.count != 0 && !self.impulses[0].source);
            self.impulses[index] = Impulse {
                start,
                kick: s.kick_ejectee,
                weight,
                source: false,
            };
            self.count = (index + 1) as u8;
        } else {
            self.impulses = [
                Impulse {
                    start,
                    kick: s.kick_absorbee,
                    weight,
                    source: false,
                },
                Impulse {
                    start,
                    kick: s.kick_source,
                    weight: -down * s.share(self.source.height()) / 0.5,
                    source: true,
                },
            ];
            self.count = 2;
        }
    }

    pub fn advance(&mut self, delta: f64) {
        let previous = self.time;
        self.time += max(0., delta);
        for value in [
            &mut self.progress,
            &mut self.presence,
            &mut self.retention,
            &mut self.carried,
            &mut self.source_carried,
        ] {
            value.advance(self.time - previous);
        }
        for channel in [
            &mut self.rounding,
            &mut self.neck,
            &mut self.defocus,
            &mut self.lens,
            &mut self.zoom,
        ] {
            channel.advance(previous, self.time);
        }
    }

    pub fn frame(&self, destination: Rect) -> MorphFrame {
        let p = self.progress.value;
        let from = self.source;
        let between = |share: f64, offset: f64| Point {
            x: from.mid_x() + (destination.mid_x() - from.mid_x()) * share,
            y: from.mid_y() + (destination.mid_y() - from.mid_y()) * share + offset,
        };
        let width = destination.width();
        let height = width + (destination.height() - width) * p;
        let start = from.height() * self.settings.starting_shape_ratio / width;
        let scale = max(0., start + (1. - start) * p);
        let radius = min(
            min(width, height) / 2.,
            max(0., self.rounding.current.value),
        );
        let kick = self.kick(false, false);
        let source_kick = self.kick(true, false);
        let shape = Shape {
            center: between(p, kick),
            size: Size {
                width: width * scale,
                height: height * scale,
            },
            radius: radius * scale,
            scale,
        };
        let ratio = self.settings.growing_intermediate_shape_ratio;
        let small = max(0., 1. - (1. - ratio) * p);
        let source = Shape {
            center: between(ratio * p, source_kick),
            size: Size {
                width: from.width() * small,
                height: from.height() * small,
            },
            radius: min(from.width(), from.height()) * small / 2.,
            scale: small,
        };
        MorphFrame {
            progress: p,
            shape,
            source,
            kick,
            source_kick,
            outline_blur: max(0., self.neck.current.value),
            lens_scale: 1. + self.zoom.current.value,
            lens_blur: self.settings.lens_blur_radius * max(0., self.defocus.current.value),
            lens_depth: max(0., self.lens.current.value),
            presence: self.presence.value,
            retention: self.retention.value,
            elevation: if self.presented {
                1.
            } else {
                unit(self.retention.value)
            },
        }
    }
}
