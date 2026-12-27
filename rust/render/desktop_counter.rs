use super::{
    Error, TableRange,
    resources::{Face, Paragraphs, Row, ShapedText, Span},
};
use crate::desktop::text;
use loom_render::{
    Frame,
    list::TextLine,
    motion::{CounterLine, CounterRoll, segments},
    page_text::{TextOutput, TextRequest},
    runtime::DisplayLayer,
    text::Value,
};
use std::collections::HashMap;

const CAP_HEIGHT: f64 = 0.7;

#[derive(Default)]
pub(super) struct Counters {
    session: u64,
    previous: HashMap<u64, Counter>,
    current: HashMap<u64, Counter>,
}

struct Counter {
    text: String,
    block: ShapedText,
    look: (u32, u32, u32, u32, String),
    line: Option<CounterLine>,
    roll: Option<CounterRoll>,
    glyphs: HashMap<String, ShapedText>,
}

pub(super) fn property(request: &TextRequest<'_>, key: u16) -> Value {
    request
        .properties
        .iter()
        .rev()
        .find(|p| p.key == key && p.action.is_none())
        .map_or(Value::Null, |p| p.value)
}

pub(super) fn is_on(request: &TextRequest<'_>) -> Result<bool, Error> {
    match property(request, 131) {
        Value::String(id) => request.values.string(id).map(|mode| !mode.is_empty()),
        other => request.values.truth(other),
    }
    .map_err(|_| Error::Index)
}

pub(super) fn single(text: &str, face: Face<'_>, kern: f32) -> Result<ShapedText, Error> {
    let bytes = TableRange {
        start: 0,
        count: u32::try_from(text.len()).map_err(|_| Error::Limit)?,
    };
    let span = Span {
        bytes,
        face,
        gap: 0.,
        kern,
        attachment: None,
    };
    ShapedText::prepare(text, face, &[span], &[Row { bytes, cut: None }])
}

impl Counters {
    pub(super) fn begin(&mut self, session: u64) {
        self.previous.clear();
        if self.session == session {
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        self.current.clear();
        self.session = session;
    }

    pub(super) fn finish(&mut self) {
        self.previous.clear();
    }

    pub(super) fn tracked(layer: &DisplayLayer, request: &TextRequest<'_>) -> Result<bool, Error> {
        Ok(layer.opacity > 0. && request.text.len() <= 4800 && request.spans == Value::Null && is_on(request)?)
    }

    fn line(
        cache: &mut Paragraphs,
        request: &TextRequest<'_>,
        face: Face<'_>,
        lines: &[TextLine],
        origin: f64,
    ) -> Result<Option<CounterLine>, Error> {
        let [line] = lines else { return Ok(None) };
        if text::loom_text_right_to_left(line.block, line.line) {
            return Ok(None);
        }
        let count = match property(request, 132) {
            Value::Null => None,
            other => Some(request.values.text(other).map_err(|_| Error::Index)?),
        };
        let mut chars = request.text.char_indices();
        let mut end = 0;
        let mut breaks = Vec::new();
        for cluster in cache.clusters(&request.text, face, 0., true)?.iter() {
            let mut units = 0;
            while units < cluster.length {
                let (byte, ch) = chars.next().ok_or(Error::Index)?;
                units += ch.len_utf16() as u32;
                end = byte + ch.len_utf8();
            }
            breaks.push(end);
        }
        let found = segments(
            &request.text,
            count.as_deref().unwrap_or(&request.text),
            &breaks,
        );
        let mut at = 0;
        let mut edges = vec![0.];
        for segment in &found {
            at += segment.text.len();
            edges.push(f64::from(text::loom_text_x(line.block, line.line, at as u32)));
        }
        Ok(CounterLine::new(found, edges, origin))
    }

    pub(super) fn prepare(
        &mut self,
        cache: &mut Paragraphs,
        request: &TextRequest<'_>,
        frame: Frame,
        local: Frame,
        time: Option<f64>,
        block: ShapedText,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        let face = super::face(request)?;
        let lines = output.take_lines();
        let look = (
            face.size.to_bits(),
            face.weight.to_bits(),
            face.flags,
            face.color,
            face.family.to_owned(),
        );
        let origin = lines
            .first()
            .map_or(0., |line| f64::from(line.x) - frame.x + local.x);
        let key = request.identity.0;
        let next = if block.truncated {
            None
        } else {
            Self::line(cache, request, face, &lines, origin)?
        };
        let (mut roll, mut glyphs) = (None, HashMap::new());
        if let (Some(old), Some(now)) = (self.previous.remove(&key), time)
            && old.look == look
        {
            roll = old.roll.filter(|roll| roll.is_running(now));
            glyphs = old.glyphs;
            if old.text != request.text {
                roll = match (old.line, &next) {
                    (Some(from), Some(to)) => {
                        let mut roll = roll.unwrap_or_else(|| CounterRoll::new(from));
                        let reversed = request
                            .values
                            .truth(property(request, 134))
                            .map_err(|_| Error::Index)?;
                        roll.change(to.clone(), reversed, now);
                        Some(roll)
                    }
                    _ => None,
                };
            }
        }
        if let (Some(roll), Some(now), [line]) = (&roll, time, lines.as_slice()) {
            let kern = request
                .values
                .double(property(request, 271))
                .filter(|kern| kern.is_finite())
                .unwrap_or(0.)
                .clamp(-100., 100.) as f32;
            let metrics = Face {
                flags: face.flags & !1,
                ..face
            }
            .metrics()?;
            let height = f64::from(metrics.ascent) + f64::from(metrics.descent);
            let mut used = HashMap::new();
            for glyph in roll.glyphs(now) {
                let shaped = match glyphs.remove(glyph.text) {
                    Some(shaped) => used.entry(glyph.text.to_owned()).or_insert(shaped),
                    None => match used.entry(glyph.text.to_owned()) {
                        std::collections::hash_map::Entry::Occupied(known) => known.into_mut(),
                        std::collections::hash_map::Entry::Vacant(place) => {
                            place.insert(single(glyph.text, face, kern)?)
                        }
                    },
                };
                let pose = glyph.pose;
                if pose.opacity <= 0. {
                    continue;
                }
                let left = f64::from(line.x) + glyph.x;
                let baseline = f64::from(line.baseline);
                let center = [
                    left + glyph.advance / 2.,
                    baseline - f64::from(face.size) * CAP_HEIGHT / 2.,
                ];
                output.line(TextLine {
                    block: shaped.handle(),
                    line: 0,
                    x: (center[0] + (left - center[0]) * pose.scale) as f32,
                    baseline: (center[1]
                        + pose.offset * height
                        + (baseline - center[1]) * pose.scale) as f32,
                    scale: pose.scale as f32,
                    opacity: line.opacity * pose.opacity as f32,
                    tint: line.tint,
                })?;
            }
            glyphs = used;
        } else {
            glyphs.clear();
            for line in lines {
                output.line(line)?;
            }
        }
        self.current.insert(
            key,
            Counter {
                text: request.text.clone(),
                block,
                look,
                line: next,
                roll,
                glyphs,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_render::{
        list::Trust,
        page_text::PageText,
        runtime::{Page, PageEvent, PageSurface, Size},
    };

    #[test]
    fn a_counter_rolls_only_between_lines_without_right_to_left_letters() {
        crate::desktop::text::tests::install_bundled();
        let hex = "4c4f4f4d04000900016e05476966742008d8a3d8b2d8b1d98205506561636808d8a3d8add985d8b109d987d8afd98ad8a9200e4769667420d987d8afd98ad8a92002676f000101030200070300050201000a020701000003020605080600050307070005040701000003020605080600050407070005030701000003020605080600050307070005050300050601000a020300050701000a02010003040101000006070300030001001900031a830002000300030001011900031a830002000300030001021900031a830002000300030001031900031a830002000300030001041900031a830002000300030001051900031a8300020000000101000308060001020304050601080000000700";
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = |now| PageSurface { viewport: Size { width: 300., height: 200. }, now, ..PageSurface::default() };
        let mut measure = super::super::DesktopMeasurer::new(1.);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut measure).unwrap();
        let mut counters = Counters::default();
        let mut cache = Paragraphs::default();
        let mut travels = 0;
        for (now, turn, latin) in [(1., false, false), (2., true, true), (2.1, false, true), (9., false, false)] {
            let events = [PageEvent::Handler("go", &[])];
            page.step(&events[..usize::from(turn)], &[], surface(now), &mut measure).unwrap();
            let snapshot = page.snapshot().unwrap();
            let mut rolls = Vec::new();
            counters.begin(snapshot.session_id);
            PageText::default()
                .prepare_layers(&snapshot, |layer, field, request, output| {
                    let mut theme = snapshot.layout.theme.clone();
                    let (block, _) = super::super::desktop_rows::shape(
                        &mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., |_| Ok(()), |_, _| Ok(()),
                    )?;
                    let whole = block.handle();
                    counters.prepare(&mut cache, &request, layer.frame, layer.frame, snapshot.layout.counter_time(), block, output)?;
                    rolls.push(output.written_lines().iter().all(|line| line.block != whole));
                    if let (false, Some(roll)) = (cfg!(target_os = "macos"), &counters.current[&request.identity.0].roll) {
                        let face = super::super::face(&request)?;
                        let size = f64::from(face.size);
                        let still = output.written_lines().iter().find(|line| line.scale == 1.).unwrap().baseline;
                        let up = size * CAP_HEIGHT / 2.;
                        let shown = roll.glyphs(now).filter(|glyph| glyph.pose.opacity > 0.);
                        for (glyph, line) in shown.zip(output.written_lines()).filter(|(glyph, _)| glyph.pose.offset != 0.) {
                            let moved = f64::from(line.baseline - still) + up - up * glyph.pose.scale;
                            assert!((moved / glyph.pose.offset - size * 2444. / 2048.).abs() < 0.01, "{moved} {}", glyph.pose.offset);
                            travels += 1;
                        }
                    }
                    Ok(())
                })
                .unwrap();
            counters.finish();
            assert_eq!(rolls, [latin, false, false, false, false, false], "{now}");
        }
        assert!(cfg!(target_os = "macos") || travels > 1);
    }
}
