#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaSource<'a> {
    kind: &'a str,
    name: &'a str,
    is_data: bool,
    flags: Vec<&'a str>,
    from: Option<usize>,
    to: Option<usize>,
    replay: Option<&'a str>,
    triggers: Vec<usize>,
    times: Option<usize>,
    ends_first: bool,
    ends_last: bool,
}

impl<'a> MediaSource<'a> {
    pub fn read(source: &'a str) -> Option<Self> {
        let mut parts = source.split(':').peekable();
        let kind = parts.next().filter(|kind| !kind.is_empty())?;
        parts.peek()?;
        let is_data = parts.clone().count() >= 2 && parts.next_if_eq(&"data").is_some();
        let name = parts.next().filter(|name| !name.is_empty())?;
        let flags: Vec<_> = parts.collect();
        let (mut from, mut to, mut replay, mut triggers, mut times, mut ends_first, mut ends_last) = (None, None, None, Vec::new(), None, false, false);
        for (key, value) in flags.iter().filter_map(|flag| flag.split_once('=')) {
            let frame = |text: &str| text.parse::<i64>().ok();
            match key {
                "from" => from = frame(value).map(|frame| frame.max(0) as usize),
                "to" => to = frame(value).map(|frame| frame.max(0) as usize),
                "play" => replay = Some(value),
                "count" => times = frame(value).map(|count| count.max(1) as usize),
                "end" => (ends_first, ends_last) = (value == "first", value == "last"),
                "at" => triggers.extend(value.split(',').filter_map(frame).filter(|&frame| frame >= 0).map(|frame| frame as usize)),
                _ => {}
            }
        }
        triggers.sort_unstable();
        triggers.dedup();
        Some(Self { kind, name, is_data, flags, from, to, replay, triggers, times, ends_first, ends_last })
    }

    pub fn rate(&self) -> Option<u32> {
        self.flags.iter().find_map(|flag| flag.strip_prefix("rate=")?.parse().ok())
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains(&flag)
    }

    pub fn identity(&self) -> String {
        format!("{}:{}{}", self.kind, if self.is_data { "data:" } else { "" }, self.name)
    }

    pub fn controls_playback(&self) -> bool {
        self.is_data || !self.triggers.is_empty() || self.is_cut()
            || ["loop", "once", "still", "last", "paused", "manual"].iter().any(|flag| self.has(flag))
    }

    fn is_cut(&self) -> bool {
        self.from.is_some() || self.to.is_some() || self.replay.is_some() || self.times.is_some()
    }

    pub fn repeats(&self) -> bool {
        self.has("loop") || !(self.is_data || self.is_cut() || ["once", "last", "manual"].iter().any(|flag| self.has(flag)))
    }

    pub(crate) fn passes(&self) -> u32 {
        u32::try_from(self.times.unwrap_or(1)).unwrap_or(u32::MAX)
    }

    pub(crate) fn resting(&self, (first, last): (usize, usize)) -> Option<usize> {
        let is_unstarted = self.kind == "frames" && self.replay == Some("0");
        let is_still = self.has("still") || self.has("last") || self.has("manual") && self.replay.is_none();
        let ends = self.kind == "frames" && self.has("still") && self.ends_last;
        (is_still || is_unstarted).then_some(if ends { last } else { first })
    }

    pub(crate) fn range(&self, count: usize) -> Option<(usize, usize)> {
        let end = count.checked_sub(1)?;
        let (a, b) = (self.from.unwrap_or(0).min(end), self.to.unwrap_or(end).min(end));
        let (first, last) = (a.min(b), a.max(b));
        Some((if self.has("last") { last } else { first }, last))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaTimeline {
    pub starts: Vec<f64>,
    pub duration: f64,
}

impl MediaTimeline {
    pub fn is_animated(&self) -> bool {
        self.starts.len() > 1 && self.duration > 0. && self.duration.is_finite()
    }

    fn end(&self, frame: usize) -> f64 {
        self.starts.get(frame + 1).copied().unwrap_or(self.duration)
    }

    pub fn frame(&self, time: f64) -> usize {
        self.starts.partition_point(|&start| start <= time).saturating_sub(1)
    }

    pub fn time(&self, frame: usize) -> f64 {
        let Some(&start) = self.starts.get(frame) else { return 0. };
        let end = self.end(frame);
        (end - ((end - start) / 2.).min(0.0001)).max(0.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaEvent {
    Loaded { frames: usize },
    Reached { frame: usize },
    Looped { frame: usize },
    Ended { frame: usize },
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaShown {
    pub frame: usize,
    pub moves: bool,
    pub events: Vec<MediaEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    identity: String,
    range: (usize, usize),
    replay: Option<String>,
    repeats: bool,
    times: usize,
}

#[derive(Clone, Debug, Default)]
pub struct MediaClock {
    run: Option<Run>,
    loaded: Option<String>,
    start: f64,
    held: Option<f64>,
    seen: usize,
}

impl MediaClock {
    pub(crate) fn elapsed(&self, now: f64) -> f64 {
        self.held.unwrap_or((now - self.start).max(0.))
    }

    pub fn show(&mut self, source: &MediaSource<'_>, timeline: &MediaTimeline, now: f64, in_active_window: bool) -> MediaShown {
        let frames = timeline.starts.len();
        let Some(range @ (first, last)) = source.range(frames) else {
            return MediaShown { frame: 0, moves: false, events: Vec::new() };
        };
        let mut events = Vec::new();
        let identity = source.identity();
        if self.loaded.as_ref() != Some(&identity) {
            self.loaded = Some(identity.clone());
            events.push(MediaEvent::Loaded { frames });
        }
        let from = timeline.starts[first];
        let length = timeline.end(last) - from;
        let resting = source.resting(range);
        if !timeline.is_animated() || length <= 0. || resting.is_some() {
            self.run = None;
            return MediaShown { frame: resting.unwrap_or(first), moves: false, events };
        }
        let repeats = source.repeats();
        let times = source.times.unwrap_or(1);
        let next = Run { identity, range, replay: source.replay.map(str::to_owned), repeats, times };
        if self.run.as_ref() != Some(&next) {
            self.run = Some(next);
            (self.start, self.held, self.seen) = (now, None, 0);
        }
        let plays = !source.has("paused") && in_active_window;
        if !plays {
            self.hold(now);
        } else if let Some(held) = self.held.take() {
            self.start = now - held;
        }
        let elapsed = self.held.unwrap_or((now - self.start).max(0.));
        let pass = (elapsed / length).floor();
        let ended = !repeats && elapsed >= length * times as f64;
        let playing = timeline.frame(from + elapsed - pass * length).clamp(first, last);
        let count = last - first + 1;
        let total = times.saturating_mul(count);
        let reached = if ended { total } else { pass.min(1e9) as usize * count + playing - first };
        let frame = match ended {
            true if source.ends_first => first,
            true => last,
            false => playing,
        };
        for step in self.seen.max((reached + 1).saturating_sub(count))..=reached {
            let frame = first + step % count;
            if step > 0 && frame == first {
                let is_end = !repeats && step == total;
                events.push(if is_end { MediaEvent::Ended { frame: last } } else { MediaEvent::Looped { frame: last } });
                if is_end {
                    break;
                }
            }
            if source.triggers.binary_search(&frame).is_ok() {
                events.push(MediaEvent::Reached { frame });
            }
        }
        self.seen = self.seen.max(reached + 1);
        MediaShown { frame, moves: plays && !ended, events }
    }

    pub fn leave_sight(&mut self, now: f64) {
        if self.run.as_ref().is_some_and(|run| run.repeats) {
            self.hold(now);
        }
    }

    fn hold(&mut self, now: f64) {
        self.held.get_or_insert((now - self.start).max(0.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave() -> MediaTimeline {
        MediaTimeline { starts: vec![0., 0.1, 0.3, 0.6], duration: 1. }
    }

    fn names(events: &[MediaEvent]) -> String {
        let names: Vec<_> = events.iter().map(|event| match event {
            MediaEvent::Loaded { frames } => format!("load{frames}"),
            MediaEvent::Reached { frame } => format!("frame{frame}"),
            MediaEvent::Looped { frame } => format!("loop{frame}"),
            MediaEvent::Ended { frame } => format!("end{frame}"),
            MediaEvent::Failed => "failed".to_owned(),
        }).collect();
        names.join(",")
    }

    fn show(clock: &mut MediaClock, flags: &str, now: f64, active: bool) -> String {
        let name = format!("gif:wave{flags}");
        let shown = clock.show(&MediaSource::read(&name).unwrap(), &wave(), now, active);
        format!("{}{}{}", shown.frame, if shown.moves { ">" } else { "|" }, names(&shown.events))
    }

    fn play(steps: &[(f64, &str)]) -> Vec<String> {
        let mut clock = MediaClock::default();
        steps.iter().map(|&(now, flags)| show(&mut clock, flags, now, true)).collect()
    }

    #[test]
    fn a_picture_plays_repeats_and_reports_as_in_swift() {
        let range = ":from=2:to=1";
        let looped = ":from=2:to=1:loop";
        let at = ":loop:at=0,2";
        for (steps, shown) in [
            (&[(10., ":once"), (10.35, ":once"), (11., ":once"), (12., ":once")][..], &["0>load4", "2>", "3|end3", "3|"][..]),
            (&[(0., ":loop"), (0.95, ":loop"), (1.05, ":loop"), (9.2, ":loop")], &["0>load4", "3>", "0>loop3", "1>loop3"]),
            (&[(0., range), (0.19, range), (0.21, range), (0.6, range)], &["1>load4", "1>", "2>", "2|end2"]),
            (&[(0., looped), (0.55, looped)], &["1>load4", "1>loop2"]),
            (&[(0., ":loop"), (0.35, ":loop:paused"), (5., ":loop:paused"), (6., ":loop"), (6.3, ":loop")], &["0>load4", "2|", "2|", "2>", "3>"]),
            (&[(0., ":once:paused"), (9., ":once:paused"), (9.5, ":once"), (9.65, ":once")], &["0|load4", "0|", "0>", "1>"]),
            (&[(0., ":play=1"), (2., ":play=1"), (3., ":play=2"), (3.2, ":play=2")], &["0>load4", "3|end3", "0>", "1>"]),
            (&[(0., ":manual:from=1"), (5., ":manual:from=1"), (6., ":manual:from=1:play=a"), (6.3, ":manual:from=1:play=a")], &["1|load4", "1|", "1>", "2>"]),
            (&[(0., ":still:from=2"), (5., ":still:from=2")], &["2|load4", "2|"]),
            (&[(0., ":last"), (5., ":last")], &["3|load4", "3|"]),
            (&[(0., ":last:to=2"), (5., ":last:to=2")], &["2|load4", "2|"]),
            (&[(0., ":from=0"), (0.35, ":from=0"), (2., ":from=0"), (3., ":from=0")], &["0>load4", "2>", "3|end3", "3|"]),
            (&[(0., at), (0.05, at), (0.7, at), (1.02, at), (1.9, at)], &["0>load4,frame0", "0>", "3>frame2", "0>loop3,frame0", "3>frame2"]),
            (&[(0., ":once:at=3,8"), (4., ":once:at=3,8")], &["0>load4", "3|frame3,end3"]),
        ] {
            assert_eq!(play(steps), shown, "{steps:?}");
        }
    }

    #[test]
    fn a_picture_that_isnt_seen_holds_its_frame() {
        let mut clock = MediaClock::default();
        let shown = [(10., true), (10.2, true), (10.25, false), (60., false), (90., true), (90.1, true)].map(|(now, active)| show(&mut clock, ":loop", now, active));
        assert_eq!(shown, ["0>load4", "1>", "1|", "1|", "1>", "2>"]);
        let mut clock = MediaClock::default();
        let once = ":once:at=2";
        let shown = [(0., false), (9., false), (20., true), (20.4, true), (21., true)].map(|(now, active)| show(&mut clock, once, now, active));
        assert_eq!(shown, ["0|load4", "0|", "0>", "2>frame2", "3|end3"]);
        let mut clock = MediaClock::default();
        clock.leave_sight(5.);
        assert_eq!([10., 10.2].map(|now| show(&mut clock, ":loop:at=2", now, true)), ["0>load4", "1>"]);
        clock.leave_sight(10.25);
        clock.leave_sight(40.);
        assert_eq!([90., 90.1].map(|now| show(&mut clock, ":loop:at=2", now, true)), ["1>", "2>frame2"]);
        let mut clock = MediaClock::default();
        show(&mut clock, ":once", 0., true);
        clock.leave_sight(0.1);
        assert_eq!(show(&mut clock, ":once", 9., true), "3|end3");
    }

    #[test]
    fn frames_keep_their_own_length() {
        let wave = wave();
        assert_eq!([-1., 0., 0.09, 0.1, 0.29, 0.3, 0.6, 5.].map(|time| wave.frame(time)), [0, 0, 0, 1, 1, 2, 3, 3]);
        assert!((0..4).all(|frame| wave.frame(wave.time(frame)) == frame));
        assert_eq!(wave.time(9), 0.);
        let still = MediaTimeline { starts: vec![0.], duration: 0. };
        let mut clock = MediaClock::default();
        let source = MediaSource::read("gif:a:once").unwrap();
        assert_eq!(clock.show(&source, &still, 1., true), MediaShown { frame: 0, moves: false, events: vec![MediaEvent::Loaded { frames: 1 }] });
        assert_eq!(clock.show(&source, &MediaTimeline::default(), 1., true).events, []);
    }

    #[test]
    fn a_name_without_flags_is_left_to_the_host() {
        for (name, controls, repeats) in [
            ("gif:a", false, true), ("gif:a:tint", false, true), ("gif:a:loop", true, true), ("gif:a:paused", true, true), ("gif:a:once", true, false),
            ("gif:a:play=1", true, false), ("gif:a:at=2", true, true), ("gif:a:from=1:loop", true, true), ("lottie:data:a", true, false),
        ] {
            let source = MediaSource::read(name).unwrap();
            assert_eq!((source.controls_playback(), source.repeats()), (controls, repeats), "{name}");
        }
        assert_eq!(["", "gif", ":a", "gif:", "gif:data:"].map(MediaSource::read), [const { None }; 5]);
        assert_eq!(MediaSource::read("lottie:data").unwrap().identity(), "lottie:data");
        assert_eq!(MediaSource::read("lottie:data:a:loop").unwrap().identity(), "lottie:data:a");
    }

    #[test]
    fn a_picture_plays_a_number_of_times_and_ends_on_the_frame_asked() {
        for (flags, shown) in [
            (":count=2", ["0>load4", "0>loop3", "3|end3", "3|"]),
            (":once:count=2:end=first", ["0>load4", "0>loop3", "0|end3", "0|"]),
            (":once:end=first", ["0>load4", "0|end3", "0|", "0|"]),
            (":once:from=1:to=2:end=first", ["1>load4", "1|end2", "1|", "1|"]),
        ] {
            let steps = [(0., flags), (1.05, flags), (3., flags), (4., flags)];
            let mut clock = MediaClock::default();
            let got: Vec<_> = steps.iter().map(|&(now, flags)| show(&mut clock, flags, now, true)).collect();
            assert_eq!(got, shown, "{flags}");
        }
        assert!(!MediaSource::read("frames:a:count=2").unwrap().repeats());
    }

    #[test]
    fn a_picture_not_started_rests_until_its_number_changes_and_a_still_one_may_rest_on_its_end() {
        for (name, shown, moves) in [
            ("frames:a:still", "0|load4", false),
            ("frames:a:still:end=first", "0|load4", false),
            ("frames:a:still:end=last", "3|load4", false),
            ("frames:a:once:end=first:play=0", "0|load4", false),
            ("frames:a:once:end=first:from=1:play=0", "1|load4", false),
            ("frames:a:once:play=1", "0|load4", true),
            ("gif:a:once:play=0", "0|load4", true),
        ] {
            let got = MediaClock::default().show(&MediaSource::read(name).unwrap(), &wave(), 5., true);
            assert_eq!((format!("{}|{}", got.frame, names(&got.events)), got.moves), (shown.to_owned(), moves), "{name}");
        }
    }
}
