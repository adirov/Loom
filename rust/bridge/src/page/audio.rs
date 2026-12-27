use super::{PageHandle, find, frame::Writer};
use loom_runtime::{
    model::{Trust, Value},
    page::Snapshot,
    session::EvaluatedProperty,
    values::Values,
};
use std::collections::BTreeMap;

const AUDIO: u16 = 221;
const SOUND: u16 = 220;

#[derive(Default)]
pub(super) struct Audio {
    emitters: BTreeMap<u64, Emitter>,
    next: u64,
    revision: Option<(u64, bool)>,
}

struct Emitter {
    key: String,
    name: String,
    looping: bool,
    trigger: Vec<u8>,
    volume: f64,
    pitch: f64,
    fade: f64,
    position: Option<[f64; 2]>,
}

fn property(props: &[EvaluatedProperty], key: u16) -> Value {
    props
        .iter()
        .rev()
        .find(|p| p.key == key && p.action.is_none())
        .map_or(Value::Null, |p| p.value)
}

fn field(values: Values<'_>, record: Value, name: &str) -> Option<Value> {
    let Value::Record(id) = record else {
        return None;
    };
    let (keys, fields) = values.record(id).ok()?;
    let i = keys
        .iter()
        .position(|&key| values.string(key) == Ok(name))?;
    fields.get(i).copied()
}

fn text<'a>(values: Values<'a>, value: Value) -> Option<&'a str> {
    let Value::String(id) = value else {
        return None;
    };
    values.string(id).ok()
}

fn point(snapshot: &Snapshot<'_, '_>, index: usize, offset: bool) -> Option<[f64; 3]> {
    let e = snapshot.layout.element(index)?;
    let [x, y] = snapshot.layout.element_origin(e);
    let f = snapshot.layout.layout.tree.nodes.get(e as usize)?.frame;
    let session = snapshot.session;
    let props = session
        .instances()
        .get(index)?
        .properties
        .slice(session.properties())?;
    let shift = |key| {
        if offset {
            session
                .values()
                .double(property(props, key))
                .filter(|n| n.is_finite())
                .unwrap_or(0.)
        } else {
            0.
        }
    };
    let result = [
        x + f.width / 2. + shift(44),
        y + f.height / 2. + shift(45),
        f.width.max(f.height),
    ];
    result
        .iter()
        .all(|&n| (n as f32).is_finite())
        .then_some(result)
}

fn stop(w: &mut Writer, key: &str, fade: f64) -> Option<()> {
    w.byte(0)?;
    w.string(key)?;
    w.floats(&[fade])
}

impl Audio {
    fn frame(&mut self, snapshot: Snapshot<'_, '_>, allowed: bool) -> Option<Vec<u8>> {
        let stamp = (snapshot.revision, allowed);
        if self.revision == Some(stamp) {
            return Some(Vec::new());
        }
        let mut w = Writer(Vec::new());
        let session = snapshot.session;
        let values = session.values();
        let instances = session.instances();
        let props = |i: usize| instances.get(i)?.properties.slice(session.properties());
        let limit = match session.trust() {
            Trust::Untrusted => 8,
            Trust::User => 64,
            Trust::App => 256,
        };
        let mut config = Value::Null;
        let mut origin = [0.; 3];
        if let Some((size, _)) = snapshot.display.surface() {
            origin = [
                size.width / 2.,
                size.height / 2.,
                size.width.max(size.height),
            ];
        }
        for i in 0..instances.len() {
            config = property(props(i)?, AUDIO);
            if config != Value::Null {
                origin = point(&snapshot, i, false).unwrap_or(origin);
                break;
            }
        }
        if let Some(listener) = field(values, config, "listener")
            .and_then(|v| text(values, v))
            .filter(|s| !s.is_empty())
        {
            for i in 0..instances.len() {
                if text(values, property(props(i)?, 48)) == Some(listener)
                    && let Some([x, y, _]) = point(&snapshot, i, true)
                {
                    origin[..2].copy_from_slice(&[x, y]);
                    break;
                }
            }
        }
        w.value(values, config, 0)?;
        w.floats(&origin)?;
        let mut next = BTreeMap::new();
        let mut trigger_bytes = 0usize;
        for i in (1..instances.len()).chain(0..instances.len().min(1)) {
            if next.len() >= limit {
                break;
            }
            let record = property(props(i)?, SOUND);
            if !matches!(record, Value::Record(_)) {
                continue;
            }
            let field = |key| field(values, record, key);
            let number = |key, default| {
                field(key)
                    .and_then(|v| values.double(v))
                    .filter(|&n| (n as f32).is_finite())
                    .unwrap_or(default)
            };
            let flag = |key, default| {
                field(key)
                    .and_then(|v| values.truth(v).ok())
                    .unwrap_or(default)
            };
            let id = instances[i].identity.0;
            let old = self.emitters.get(&id);
            let key = if let Some(old) = old {
                old.key.clone()
            } else {
                self.next = self.next.checked_add(1)?;
                format!("~r{}", self.next)
            };
            let name = field("name")
                .and_then(|v| text(values, v))
                .filter(|s| s.len() <= 200)
                .unwrap_or("");
            let mut trigger = Writer(Vec::new());
            let value = field("trigger");
            trigger.value(values, value.unwrap_or(Value::Null), 0)?;
            trigger_bytes = trigger_bytes.checked_add(trigger.0.len())?;
            if trigger_bytes > 1 << 20 {
                return None;
            }
            let playing = allowed && flag("playing", true) && !name.is_empty();
            let looping = playing && flag("loop", false);
            let fire = playing
                && !looping
                && old.map_or(value.is_none(), |o| {
                    value.is_some() && o.trigger != trigger.0
                });
            let volume = number("volume", 1.);
            let pitch = number("pitch", 1.);
            let fade = number("fade", 0.05).clamp(0., 10.);
            let position = if flag("spatial", true) {
                point(&snapshot, i, true).map(|[x, y, _]| [x, y])
            } else {
                None
            };
            let was = old.filter(|o| o.looping);
            if was.is_some_and(|o| !looping || o.name != name) {
                stop(&mut w, &key, if looping { 0. } else { fade })?;
            }
            if fire || looping && was.is_none_or(|o| o.name != name) {
                w.byte(2)?;
                w.string(if looping { &key } else { "" })?;
                w.string(name)?;
                w.floats(&[
                    volume,
                    pitch,
                    number("pan", 0.),
                    number("range", 0.).max(0.),
                ])?;
                w.byte(if looping {
                    16
                } else {
                    number("voices", 4.).clamp(1., 16.) as u8
                })?;
                w.byte(field("pitch").is_some().into())?;
                w.byte(position.is_some().into())?;
                w.floats(&position.unwrap_or_default())?;
            } else if looping
                && was.is_some_and(|o| (o.volume, o.pitch, o.position) != (volume, pitch, position))
            {
                w.byte(1)?;
                w.string(&key)?;
                w.floats(&[volume, pitch])?;
                w.byte(position.is_some().into())?;
                w.floats(&position.unwrap_or_default())?;
            }
            next.insert(
                id,
                Emitter {
                    key,
                    name: name.to_owned(),
                    looping,
                    trigger: trigger.0,
                    volume,
                    pitch,
                    fade,
                    position,
                },
            );
        }
        for (id, old) in &self.emitters {
            if old.looping && !next.contains_key(id) {
                stop(&mut w, &old.key, old.fade)?;
            }
        }
        self.emitters = next;
        self.revision = Some(stamp);
        Some(w.0)
    }
}

pub(crate) fn orders(id: u64, allowed: bool) -> crate::LoomBridgeAnswer {
    crate::bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        live.audio.frame(live.page.snapshot().ok()?, allowed)
    })
}

#[test]
fn loops_stop_when_muted_or_removed_and_one_shots_only_play_on_trigger_edges() {
    use super::{Output, motion_tests};
    let page = motion_tests::test_page(
        r#"
state show = true
VStack {
    if show { Rect().frame(width: 18, height: 18).sound("loop", loop: true) }
    Rect().frame(width: 8, height: 8).sound("pop", trigger: show)
}
"#,
    );
    let read = |allowed| {
        let result = orders(page, allowed);
        assert_eq!(result.state, crate::DONE);
        let data = find::<Vec<u8>>(result.id).unwrap();
        assert!(crate::free(result.id));
        data
    };
    let first = read(true);
    assert_eq!(first[25], 2);
    assert!(first.windows(4).any(|b| b == b"loop"));
    assert!(!first.windows(3).any(|b| b == b"pop"));
    assert!(read(true).is_empty());
    assert_eq!(read(false)[25], 0);
    assert_eq!(read(true)[25], 2);
    let changed = super::step(
        page,
        Some(&motion_tests::packet(Some(false), None)),
        Output::Advance,
    );
    assert_eq!(changed.state, crate::DONE);
    let removed = read(true);
    assert!(removed.windows(3).any(|b| b == b"pop"));
    assert_eq!(removed[removed.len() - 16], 0);
    assert!(read(true).is_empty());
    assert!(crate::free(page));
}
