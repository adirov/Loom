use loom_animation_clock::{
    Change, Curve, Frames, Easing, FramePacer, Keyframe, LayerState, Output, Property, Timeline, Key, Kind, Preset, RateMode, RatePreference, ScalarTrack, Segment, StrokeKeyframes,
    Timing, Values, FrameClockRegistry, bezier, clamped_bench_rate, clamped_frame_period, clamped_requested_fps, desired_timer_rate, divisor,
    paced_rate, remaining, residual_spring, should_pace, snapping_bezier, top_rate,
};
use std::fmt::Write as _;
use std::io::{self, BufRead, BufWriter, Write};
use std::sync::Arc;

struct Fields<'a>(std::str::Split<'a, char>);

impl Fields<'_> {
    fn word(&mut self) -> Result<&str, Box<dyn std::error::Error>> {
        Ok(self.0.next().ok_or("field")?)
    }

    fn number(&mut self) -> Result<f64, Box<dyn std::error::Error>> {
        Ok(f64::from_bits(u64::from_str_radix(self.word()?, 16)?))
    }

    fn single(&mut self) -> Result<f32, Box<dyn std::error::Error>> {
        Ok(f32::from_bits(u32::from_str_radix(self.word()?, 16)?))
    }

    fn optional_single(&mut self) -> Result<Option<f32>, Box<dyn std::error::Error>> {
        Ok(if self.word()? == "n" { None } else { Some(f32::from_bits(u32::from_str_radix(self.word()?, 16)?)) })
    }

    fn count(&mut self) -> Result<usize, Box<dyn std::error::Error>> {
        Ok(self.word()?.parse()?)
    }

    fn numbers(&mut self) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
        let count = self.count()?;
        (0..count).map(|_| self.number()).collect()
    }
}

fn put(out: &mut String, value: f64) {
    write!(out, " {:016x}", value.to_bits()).unwrap();
}

fn flag(out: &mut String, value: bool) {
    out.push_str(if value { " 1" } else { " 0" });
}

fn optional(out: &mut String, value: Option<f64>) {
    match value {
        Some(value) => put(out, value),
        None => out.push_str(" n"),
    }
}

fn timing(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let kind = match fields.word()? {
        "s" => Kind::Timing(Preset::named(fields.word()?)),
        "p" => Kind::Spring {
            mass: fields.number()?,
            stiffness: fields.number()?,
            damping: fields.number()?,
            spring_duration: fields.number()?,
        },
        _ => Kind::Bezier(fields.number()?, fields.number()?, fields.number()?, fields.number()?),
    };
    let (duration, delay) = (fields.number()?, fields.number()?);
    let timing = Timing::new(kind, duration, delay);
    report(&timing, fields.numbers()?, out);
    Ok(())
}

fn report(timing: &Timing, elapsed: Vec<f64>, out: &mut String) {
    flag(out, timing.is_playable());
    flag(out, timing.is_linear());
    put(out, timing.playing_duration());
    for at in elapsed {
        put(out, timing.progress(at));
    }
}

fn factory(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let timing = Timing::spring(fields.number()?, fields.number()?, fields.number()?);
    put(out, timing.duration);
    put(out, timing.delay);
    if let Kind::Spring { mass, stiffness, damping, spring_duration } = timing.kind {
        for value in [mass, stiffness, damping, spring_duration] {
            put(out, value);
        }
    }
    report(&timing, fields.numbers()?, out);
    Ok(())
}

fn curves(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let (x1, y1, x2, y2) = (fields.number()?, fields.number()?, fields.number()?, fields.number()?);
    for x in fields.numbers()? {
        put(out, bezier(x1, y1, x2, y2, x));
        put(out, snapping_bezier(x1, y1, x2, y2, x));
    }
    Ok(())
}

fn settling(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let (mass, stiffness, damping) = (fields.number()?, fields.number()?, fields.number()?);
    put(out, Timing::settling(mass, stiffness, damping));
    put(out, Timing::settling_duration(mass, stiffness, damping));
    Ok(())
}

fn residual(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let (a, b, c, velocity) = (fields.number()?, fields.number()?, fields.number()?, fields.number()?);
    for time in fields.numbers()? {
        put(out, remaining(a, b, velocity, time));
        put(out, residual_spring(a, b, c, velocity, time));
    }
    Ok(())
}

fn track(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let curve = match fields.word()? {
        "l" => Curve::Linear,
        "o" => Curve::EaseOut,
        _ => Curve::EaseInOut,
    };
    let repeats = fields.word()? == "1";
    let duration = fields.number()?;
    let values = if fields.word()? == "t" {
        Values::Tween(fields.number()?, fields.number()?)
    } else {
        let count = fields.count()?;
        Values::Keyframes((0..count).map(|_| Ok(Key { at: fields.number()?, value: fields.number()? })).collect::<Result<_, Box<dyn std::error::Error>>>()?)
    };
    let track = ScalarTrack::new(values, duration, curve, repeats);
    flag(out, track.is_valid());
    for elapsed in fields.numbers()? {
        optional(out, track.sample(elapsed));
    }
    Ok(())
}

fn stroke(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let times = fields.numbers()?;
    let values = fields.numbers()?;
    let count = fields.count()?;
    let mut segments = Vec::with_capacity(count);
    for _ in 0..count {
        segments.push(match fields.word()? {
            "h" => Segment::Hold,
            "l" => Segment::Linear,
            "i" => Segment::Eased(Easing::EASE_IN),
            "o" => Segment::Eased(Easing::EASE_OUT),
            "b" => Segment::Eased(Easing::EASE_IN_OUT),
            _ => match Easing::new(fields.number()?, fields.number()?, fields.number()?, fields.number()?) {
                Some(easing) => Segment::Eased(easing),
                None => {
                    out.push_str(" bad");
                    return Ok(());
                }
            },
        });
    }
    let Some(keys) = StrokeKeyframes::new(times, values, segments) else {
        out.push_str(" none");
        return Ok(());
    };
    out.push_str(" keys");
    for progress in fields.numbers()? {
        match keys.segment_index(progress) {
            Some(index) => write!(out, " {index}").unwrap(),
            None => out.push_str(" n"),
        }
        optional(out, keys.value(progress));
    }
    Ok(())
}

fn segment(fields: &mut Fields) -> Result<Option<Segment>, Box<dyn std::error::Error>> {
    Ok(Some(match fields.word()? {
        "h" => Segment::Hold,
        "l" => Segment::Linear,
        "i" => Segment::Eased(Easing::EASE_IN),
        "o" => Segment::Eased(Easing::EASE_OUT),
        "b" => Segment::Eased(Easing::EASE_IN_OUT),
        _ => Segment::Eased(match Easing::new(fields.number()?, fields.number()?, fields.number()?, fields.number()?) {
            Some(easing) => easing,
            None => return Ok(None),
        }),
    }))
}

fn change_timing(fields: &mut Fields) -> Result<Option<Timing>, Box<dyn std::error::Error>> {
    Ok(match fields.word()? {
        "n" => None,
        "s" => {
            let preset = Preset::named(fields.word()?);
            Some(Timing::new(Kind::Timing(preset), fields.number()?, fields.number()?))
        }
        "p" => {
            let kind = Kind::Spring { mass: fields.number()?, stiffness: fields.number()?, damping: fields.number()?, spring_duration: fields.number()? };
            Some(Timing::new(kind, fields.number()?, fields.number()?))
        }
        "b" => {
            let kind = Kind::Bezier(fields.number()?, fields.number()?, fields.number()?, fields.number()?);
            Some(Timing::new(kind, fields.number()?, fields.number()?))
        }
        _ => Some(Timing::spring(fields.number()?, fields.number()?, fields.number()?)),
    })
}

fn animation(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let mut timeline = Timeline::new();
    let layers = fields.count()?;
    let mut ids = Vec::new();
    for _ in 0..layers {
        ids.push(timeline.make_layer(LayerState { position_x: fields.number()?, position_y: fields.number()?, opacity: fields.number()? }));
    }
    let properties = [Property::PositionX, Property::PositionY, Property::Opacity];
    let mut frozen: Vec<Option<Vec<f64>>> = vec![None; layers];
    let mut output = Output::default();
    for _ in 0..fields.count()? {
        output.clear();
        match fields.word()? {
            "a" => timeline.advance(fields.number()?, &mut output),
            "r" => {
                let at: usize = fields.word()?.parse()?;
                if timeline.is_attached(ids[at]) {
                    frozen[at] = Some(properties.iter().flat_map(|&p| [timeline.model(ids[at], p).unwrap(), timeline.presentation(ids[at], p).unwrap()]).collect());
                }
                timeline.remove(ids[at], &mut output);
            }
            _ => {
                let time = fields.number()?;
                let mut owned = Vec::new();
                for _ in 0..fields.count()? {
                    let layer = ids[fields.word()?.parse::<usize>()?];
                    let property = match fields.word()? {
                        "x" => Property::PositionX,
                        "y" => Property::PositionY,
                        _ => Property::Opacity,
                    };
                    let destination = fields.number()?;
                    let timing = change_timing(&mut fields)?;
                    let keyframes: Vec<Keyframe> = (0..fields.count()?).map(|_| Ok(Keyframe { time: fields.number()?, value: fields.number()? })).collect::<Result<_, Box<dyn std::error::Error>>>()?;
                    let segments = match fields.word()? {
                        "n" => Some(None),
                        count => {
                            let mut list = Vec::new();
                            let mut valid = true;
                            for _ in 0..count.parse::<usize>()? {
                                match segment(&mut fields)? {
                                    Some(segment) => list.push(segment),
                                    None => valid = false,
                                }
                            }
                            valid.then_some(Some(list))
                        }
                    };
                    let token = match fields.word()? {
                        "n" => None,
                        text => Some(text.parse()?),
                    };
                    owned.push((layer, property, destination, timing, keyframes, segments, token));
                }
                let changes: Vec<Change> = owned
                    .into_iter()
                    .filter_map(|(layer, property, destination, timing, keyframes, segments, token)| {
                        let segments = segments?;
                        let frames = (!keyframes.is_empty() || segments.is_some()).then(|| Arc::new(Frames { keyframes, segments }));
                        Some(Change { layer, property, destination, timing, frames, token })
                    })
                    .collect();
                timeline.commit(time, &changes, &mut output);
            }
        }
        write!(out, " u {}", output.updates.len()).unwrap();
        for update in &output.updates {
            write!(out, " {} {}", update.layer.index(), update.property as u8).unwrap();
            put(out, update.value);
        }
        write!(out, " k {}", output.completions.len()).unwrap();
        for completion in &output.completions {
            write!(out, " {} {}", completion.token, u8::from(completion.finished)).unwrap();
        }
        write!(out, " |").unwrap();
        for (index, &layer) in ids.iter().enumerate() {
            flag(out, timeline.is_attached(layer));
            match &frozen[index] {
                Some(values) => values.iter().for_each(|&value| put(out, value)),
                None => {
                    for property in properties {
                        put(out, timeline.model(layer, property).unwrap());
                        put(out, timeline.presentation(layer, property).unwrap());
                    }
                }
            }
        }
        flag(out, timeline.has_animations());
        out.push_str(" ;");
    }
    Ok(())
}

fn registry(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = FrameClockRegistry::new();
    let mut effects: Vec<(char, f64)> = Vec::new();
    for _ in 0..fields.count()? {
        let mut now = f64::NAN;
        let mut ticks: Vec<(usize, f64, bool)> = Vec::new();
        match fields.word()? {
            "add" => {
                let (fps, fast) = (fields.number()?, fields.word()? == "1");
                let initial = match fields.word()? {
                    "n" => None,
                    text => Some(f64::from_bits(u64::from_str_radix(text, 16)?)),
                };
                let kind = fields.word()?.chars().next().ok_or("effect")?;
                effects.push((kind, fields.number()?));
                registry.add(fps, fast, initial);
            }
            "remove" => registry.remove(fields.word()?.parse()?),
            "reset" => {
                let value = match fields.word()? {
                    "n" => None,
                    text => Some(f64::from_bits(u64::from_str_radix(text, 16)?)),
                };
                registry.reset_last_timestamps(value);
            }
            "pause" => registry.pause(fields.number()?),
            _ => {
                now = fields.number()?;
                let ids = registry.begin_delivery();
                for id in ids {
                    let Some(due) = registry.notify(id, now) else { continue };
                    ticks.push((id, due.dt, due.fast));
                    let (kind, value) = effects.get(id).copied().unwrap_or(('n', 0.0));
                    match kind {
                        'r' => registry.remove(value as usize),
                        't' => registry.reset_last_timestamps(if value.is_nan() { None } else { Some(value) }),
                        'p' => registry.pause(value),
                        'a' => {
                            registry.add(value, false, None);
                            effects.push(('n', 0.0));
                        }
                        _ => {}
                    }
                }
                registry.end_delivery();
            }
        }
        write!(out, " t {}", ticks.len()).unwrap();
        for (id, dt, fast) in ticks {
            write!(out, " {id}").unwrap();
            put(out, dt);
            flag(out, fast);
        }
        write!(out, " | {}", registry.count()).unwrap();
        flag(out, registry.is_empty());
        single(out, registry.max_rate());
        flag(out, registry.wants_fast());
        single(out, registry.requested_rate(120.0));
        optional(out, registry.next_tick(if now.is_nan() { 10.0 } else { now }));
        out.push_str(" ;");
    }
    Ok(())
}

fn single(out: &mut String, value: f32) {
    write!(out, " {:08x}", value.to_bits()).unwrap();
}

fn state(pacer: &FramePacer, out: &mut String) {
    let reason = pacer.reason;
    write!(out, " {} {} {reason}", pacer.divisor, pacer.transitions).unwrap();
    for value in [pacer.recovery_delay, pacer.level, pacer.trend, pacer.peak] {
        put(out, value);
    }
    for count in [pacer.late_frames(), pacer.missed_frames(), pacer.overrun_frames(), pacer.overdue_frames(), pacer.hot_frames(), pacer.observed_frames()] {
        write!(out, " {count}").unwrap();
    }
    flag(out, pacer.probing());
}

fn pacing(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let mut pacer = FramePacer::default();
    for _ in 0..fields.count()? {
        match fields.word()? {
            "f" => {
                let (timestamp, period, end, work, native) = (fields.number()?, fields.number()?, fields.number()?, fields.number()?, fields.number()?);
                flag(out, pacer.frame(timestamp, period, end, work, native));
            }
            "r" => pacer.resume(fields.number()?),
            _ => {
                let (demand, native) = (fields.number()?, fields.number()?);
                write!(out, " {}", pacer.fitting(demand, native)).unwrap();
            }
        }
        state(&pacer, out);
    }
    Ok(())
}

fn policy(mut fields: Fields, out: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    match fields.word()? {
        "pref" => {
            let (fast, paced, max, screen) = (fields.word()? == "1", fields.optional_single()?, fields.single()?, fields.single()?);
            match RatePreference::resolve(fast, paced, max, screen, fields.word()? == "1") {
                Some(p) => {
                    for value in [p.minimum, p.maximum, p.preferred] {
                        single(out, value);
                    }
                }
                None => out.push_str(" n"),
            }
        }
        "period" => put(out, clamped_frame_period(fields.number()?)),
        "fps" => put(out, clamped_requested_fps(fields.number()?, fields.word()? == "1")),
        "bench" => write!(out, " {}", clamped_bench_rate(fields.word()?.parse()?)).unwrap(),
        "top" => single(out, top_rate(fields.single()?, fields.single()?)),
        "div" => {
            let (screen, paced) = (fields.single()?, fields.single()?);
            let fixed = match fields.word()? {
                "n" => None,
                text => Some(text.parse()?),
            };
            let (capped, pacer) = (fields.word()? == "1", fields.word()?.parse()?);
            write!(out, " {}", divisor(screen, paced, fixed, capped, pacer)).unwrap();
        }
        "paced" => {
            let divisor = fields.word()?.parse()?;
            match paced_rate(divisor, fields.single()?, fields.single()?) {
                Some(rate) => single(out, rate),
                None => out.push_str(" n"),
            }
        }
        "pace" => {
            let auto = fields.word()? == "1";
            flag(out, should_pace(auto, fields.single()?, fields.single()?, fields.single()?, fields.single()?));
        }
        "timer" => {
            let fast = fields.word()? == "1";
            put(out, desired_timer_rate(fast, fields.single()?, fields.single()?, fields.optional_single()?));
        }
        _ => {
            let setting = String::from_utf8(fields.word()?.as_bytes().chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)).collect::<Result<_, _>>()?)?;
            let top = fields.number()?;
            match RateMode::parse(&setting) {
                None => out.push_str(" n"),
                Some(mode) => {
                    match mode {
                        RateMode::Auto => out.push_str(" auto"),
                        RateMode::Native => out.push_str(" native"),
                        RateMode::Fixed(rate) => put(out, rate),
                    }
                    match mode.divisor(top) {
                        Some(divisor) => write!(out, " {divisor}").unwrap(),
                        None => out.push_str(" n"),
                    }
                }
            }
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = BufWriter::new(io::stdout().lock());
    let mut text = String::new();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut fields = Fields(line.split(' '));
        text.clear();
        match fields.word()? {
            "timing" => timing(fields, &mut text)?,
            "spring" => factory(fields, &mut text)?,
            "bezier" => curves(fields, &mut text)?,
            "settling" => settling(fields, &mut text)?,
            "residual" => residual(fields, &mut text)?,
            "track" => track(fields, &mut text)?,
            "stroke" => stroke(fields, &mut text)?,
            "timeline" => animation(fields, &mut text)?,
            "registry" => registry(fields, &mut text)?,
            "pacer" => pacing(fields, &mut text)?,
            "policy" => policy(fields, &mut text)?,
            _ => return Err("mode".into()),
        }
        writeln!(output, "{}", text.trim_start())?;
    }
    Ok(())
}
