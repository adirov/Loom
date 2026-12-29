use super::{PageHandle, find, frame::Writer};
use loom_runtime::{
    model::{Trust, Value},
    page::Snapshot,
    session::EvaluatedProperty,
    session::Input,
    values::Values,
};
use std::collections::BTreeMap;

const AUDIO: u16 = 221;
const SOUND: u16 = 220;

#[derive(Default)]
pub(super) struct Audio {
    emitters: BTreeMap<u64, Emitter>,
    attached: BTreeMap<String, Attached>,
    next: u64,
    revision: Option<(u64, bool)>,
    settings: Vec<u8>,
    wants_loop: bool,
}

struct Attached {
    target: u64,
    volume: f64,
    pitch: f64,
    position: Position,
}

struct Emitter {
    key: String,
    name: String,
    looping: bool,
    trigger: Vec<u8>,
    volume: f64,
    pitch: f64,
    fade: f64,
    position: Option<Position>,
}

#[derive(Clone, Copy, PartialEq)]
enum Position {
    Flat([f64; 2]),
    Space([f32; 3]),
}

fn write_position(w: &mut Writer, point: Option<Position>) -> Option<()> {
    match point {
        Some(Position::Space(xyz)) => {
            w.byte(2)?;
            w.floats(&xyz.map(f64::from))
        }
        Some(Position::Flat(xy)) => {
            w.byte(1)?;
            w.floats(&xy)
        }
        None => {
            w.byte(0)?;
            w.floats(&[0.; 2])
        }
    }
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

pub(super) fn physics_paused(snapshot: &Snapshot<'_, '_>) -> bool {
    if snapshot.display.drawing().is_some_and(|scene| scene.physics_paused()) {
        return true;
    }
    let session = snapshot.session;
    let values = session.values();
    let config = session.instances().iter().find_map(|instance| {
        let value = property(instance.properties.slice(session.properties())?, 152);
        (value != Value::Null).then_some(value)
    });
    config.and_then(|v| field(values, v, "paused"))
        .is_some_and(|v| values.truth(v) == Ok(true))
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
    let [dx, dy] = if offset {
        snapshot
            .display
            .drawing()
            .and_then(|scene| scene.body_displacement(session.instances()[index].identity))
            .unwrap_or_default()
    } else {
        [0.; 2]
    };
    let result = [
        x + f.width / 2. + shift(44) + dx,
        y + f.height / 2. + shift(45) + dy,
        f.width.max(f.height),
    ];
    result
        .iter()
        .all(|&n| (n as f32).is_finite())
        .then_some(result)
}

fn position(snapshot: &Snapshot<'_, '_>, index: usize) -> Option<Position> {
    let id = snapshot.session.instances().get(index)?.identity.0;
    snapshot
        .session
        .sound_position(id)
        .map(Position::Space)
        .or_else(|| point(snapshot, index, true).map(|[x, y, _]| Position::Flat([x, y])))
}

fn target(snapshot: &Snapshot<'_, '_>, name: &str) -> Option<(u64, Position)> {
    if name.is_empty() {
        return None;
    }
    let session = snapshot.session;
    for (i, instance) in session.instances().iter().enumerate() {
        let props = instance.properties.slice(session.properties())?;
        if text(session.values(), property(props, 48)) == Some(name) {
            return Some((instance.identity.0, position(snapshot, i)?));
        }
    }
    None
}

fn limit(trust: Trust) -> usize {
    match trust {
        Trust::Untrusted => 8,
        Trust::User => 64,
        Trust::App => 256,
    }
}

fn stop(w: &mut Writer, key: &str, fade: f64) -> Option<()> {
    w.byte(0)?;
    w.string(key)?;
    w.floats(&[fade])
}

impl Audio {
    pub(super) fn emitter_key(&self, id: u64) -> Option<&str> {
        self.emitters.get(&id).map(|e| e.key.as_str())
    }

    fn frame(&mut self, snapshot: Snapshot<'_, '_>, permission: Option<bool>) -> Option<Vec<u8>> {
        let allowed = permission.unwrap_or_else(|| self.revision.is_some_and(|(_, old)| old));
        let stamp = (snapshot.revision, allowed);
        if self.revision == Some(stamp) {
            return Some(if self.wants_loop && permission.is_none() {
                vec![255]
            } else {
                Vec::new()
            });
        }
        let mut serial = self.next;
        let mut wants_loop = false;
        let mut w = Writer(Vec::new());
        let session = snapshot.session;
        let values = session.values();
        let instances = session.instances();
        let props = |i: usize| instances.get(i)?.properties.slice(session.properties());
        let limit = limit(session.trust());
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
        let mut camera = session.scene_listener();
        if let Some(listener) = field(values, config, "listener")
            .and_then(|v| text(values, v))
            .filter(|s| !s.is_empty())
        {
            for i in 0..instances.len() {
                if text(values, property(props(i)?, 48)) == Some(listener) {
                    if let Some((axes, _)) = &mut camera
                        && let Some(at) = session.sound_position(instances[i].identity.0)
                    {
                        axes[0] = at;
                    } else if let Some([x, y, _]) = point(&snapshot, i, true) {
                        origin[..2].copy_from_slice(&[x, y]);
                    }
                    break;
                }
            }
        }
        w.value(values, config, 0)?;
        if camera.is_some() {
            origin[2] = -1.;
        }
        w.floats(&origin)?;
        let paused = camera.is_some_and(|(_, paused)| paused)
            || physics_paused(&snapshot);
        w.byte(paused.into())?;
        if let Some((axes, _)) = camera {
            for vector in axes {
                w.floats(&vector.map(f64::from))?;
            }
        }
        let header = w.0.len();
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
                serial = serial.checked_add(1)?;
                format!("~r{serial}")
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
            let playing = flag("playing", true) && !name.is_empty();
            let repeat = playing && flag("loop", false);
            let trigger_edge = playing
                && !repeat
                && old.map_or(value.is_none(), |o| {
                    value.is_some() && o.trigger != trigger.0
                });
            if permission.is_none() && (repeat || trigger_edge) {
                return Some(vec![255]);
            }
            wants_loop |= repeat;
            let looping = allowed && repeat;
            let fire = allowed && trigger_edge;
            let volume = number("volume", 1.);
            let pitch = number("pitch", 1.);
            let fade = number("fade", 0.05).clamp(0., 10.);
            let position = if flag("spatial", true) {
                position(&snapshot, i)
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
                write_position(&mut w, position)?;
            } else if looping
                && was.is_some_and(|o| (o.volume, o.pitch, o.position) != (volume, pitch, position))
            {
                w.byte(1)?;
                w.string(&key)?;
                w.floats(&[volume, pitch])?;
                write_position(&mut w, position)?;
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
        if !self.attached.is_empty() {
            let indices: BTreeMap<_, _> = instances
                .iter()
                .enumerate()
                .map(|(i, instance)| (instance.identity.0, i))
                .collect();
            for (key, voice) in &mut self.attached {
                if let Some(&i) = indices.get(&voice.target)
                    && let Some(at) = position(&snapshot, i)
                    && at != voice.position
                {
                    voice.position = at;
                    voice.update(&mut w, key)?;
                }
            }
            self.attached
                .retain(|_, voice| indices.contains_key(&voice.target));
        }
        self.next = serial;
        self.wants_loop = wants_loop;
        self.emitters = next;
        let permission_changed = self.revision.is_none_or(|(_, old)| old != allowed);
        self.revision = Some(stamp);
        if !permission_changed && self.settings == w.0 {
            return Some(Vec::new());
        }
        self.settings.clear();
        if header <= 64 << 10 {
            self.settings.extend_from_slice(&w.0[..header]);
        }
        Some(w.0)
    }
}

fn finite(item: &Input<'_>) -> Option<f64> {
    match item {
        Input::Int(n) => Some(*n as f64),
        Input::Double(n) if (*n as f32).is_finite() => Some(*n),
        _ => None,
    }
}

impl Attached {
    fn update(&self, w: &mut Writer, key: &str) -> Option<()> {
        w.byte(1)?;
        w.string(key)?;
        w.floats(&[self.volume, self.pitch])?;
        write_position(w, Some(self.position))
    }
}

impl Audio {
    pub(super) fn command(
        &mut self,
        s: &Snapshot<'_, '_>,
        name: &str,
        args: &[Input<'_>],
    ) -> Option<Vec<u8>> {
        let mut w = Writer(Vec::new());
        let number = |index: usize, default| args.get(index).and_then(finite).unwrap_or(default);
        let text = |index: usize| match args.get(index) {
            Some(Input::Text(text)) => *text,
            _ => "",
        };
        match name {
            "audio.play" | "audio.playAt" => {
                let point = if name == "audio.playAt" {
                    let Some(Input::List(items)) = args.get(1) else {
                        return Some(w.0);
                    };
                    if items.len() < 2 {
                        return Some(w.0);
                    }
                    let coordinate = |i: usize| match items.get(i) {
                        Some(Input::Double(v)) if !(*v as f32).is_finite() => None,
                        item => Some(item.and_then(finite).unwrap_or(0.)),
                    };
                    let (Some(x), Some(y), Some(z)) = (coordinate(0), coordinate(1), coordinate(2))
                    else {
                        return Some(w.0);
                    };
                    Some(
                        if items.len() >= 3 && s.session.scene_listener().is_some() {
                            Position::Space([x as f32, y as f32, z as f32])
                        } else {
                            Position::Flat([x, y])
                        },
                    )
                } else {
                    None
                };
                let vol = number(if point.is_some() { 2 } else { 1 }, 1.);
                let pan = if point.is_some() { 0. } else { number(2, 0.) };
                let pitch = number(3, 1.);
                w.byte(2)?;
                w.string("")?;
                w.string(text(0))?;
                w.floats(&[vol, pitch, pan, 0.])?;
                w.byte(4)?;
                w.byte(((pitch - 1.).abs() > 0.001).into())?;
                write_position(&mut w, point)?;
            }
            "audio.playOn" | "audio.start" => {
                let looping = name == "audio.start";
                let key = if looping { text(0) } else { "" };
                if looping && (key.is_empty() || key.len() > 1024) {
                    return Some(w.0);
                }
                let binding = target(s, text(if looping { 4 } else { 0 }));
                if !looping && binding.is_none() {
                    return Some(w.0);
                }
                let volume = number(2, 1.);
                let pitch = number(3, 1.);
                w.byte(2)?;
                w.string(key)?;
                w.string(text(1))?;
                w.floats(&[volume, pitch, 0., 0.])?;
                w.byte(if looping { 16 } else { 4 })?;
                w.byte((looping || (pitch - 1.).abs() > 0.001).into())?;
                write_position(&mut w, binding.map(|(_, at)| at))?;
                if looping {
                    self.attached.remove(key);
                    if let Some((target, position)) = binding
                        && self.attached.len() < limit(s.session.trust())
                    {
                        self.attached.insert(
                            key.to_owned(),
                            Attached {
                                target,
                                volume,
                                pitch,
                                position,
                            },
                        );
                    }
                }
            }
            "audio.set" => {
                let voice = self.attached.get_mut(text(0))?;
                voice.volume = number(1, voice.volume);
                voice.pitch = number(2, voice.pitch);
                voice.update(&mut w, text(0))?;
            }
            "audio.stop" => {
                self.attached.remove(text(0));
                stop(&mut w, text(0), number(1, 0.05).clamp(0., 10.))?;
            }
            "audio.preload" => {
                if let Some(Input::List(items)) = args.first() {
                    for item in items.iter().take(32) {
                        if let Input::Text(name) = item {
                            w.byte(3)?;
                            w.string(name)?;
                        }
                    }
                }
            }
            "audio.stopAll" | "audio.pause" | "audio.resume" => {
                w.byte(match name {
                    "audio.stopAll" => {
                        self.attached.clear();
                        4
                    }
                    "audio.pause" => 5,
                    _ => 6,
                })?;
                w.string("")?;
            }
            _ => return None,
        }
        Some(w.0)
    }
}

#[test]
fn named_playback_tracks_the_same_instance_until_stopped() {
    let id = super::motion_tests::test_page(r#"Rect().frame(width: 80, height: 80).id("hero")"#);
    crate::with_page_snapshot(id, |s| {
        let mut audio = Audio::default();
        let clip = Input::Text("motor");
        let hero = Input::Text("hero");
        let key = Input::Text("drive");
        assert!(
            audio
                .command(&s, "audio.playOn", &[Input::Text("missing"), clip])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            audio.command(&s, "audio.playOn", &[hero, clip]).unwrap()[0],
            2
        );
        assert!(audio.attached.is_empty());
        let start = [key, clip, Input::Double(0.7), Input::Int(2), hero];
        assert_eq!(audio.command(&s, "audio.start", &start).unwrap()[0], 2);
        assert_eq!(
            audio
                .command(&s, "audio.set", &[key, Input::Int(1)])
                .unwrap()[0],
            1
        );
        assert_eq!(audio.attached["drive"].volume, 1.);
        assert_eq!(audio.attached["drive"].pitch, 2.);
        assert_eq!(audio.command(&s, "audio.stop", &[key]).unwrap()[0], 0);
        assert!(audio.attached.is_empty());
    })
    .unwrap();
    assert!(crate::free(id));
}

#[test]
fn host_audio_actions_use_the_emitter_protocol_and_keep_asset_lookups_bounded() {
    let id = super::motion_tests::test_page("Rect().frame(width: 80, height: 80)");
    crate::with_page_snapshot(id, |s| {
        let point = [Input::Int(5), Input::Double(4.)];
        let data = Audio::default()
            .command(
                &s,
                "audio.playAt",
                &[
                    Input::Text("clip"),
                    Input::List(&point),
                    Input::Double(0.75),
                ],
            )
            .unwrap();
        assert_eq!(data[0], 2);
        assert_eq!(data[data.len() - 17], 1);
        assert_eq!(&data[data.len() - 8..], &4f64.to_le_bytes());
        assert!(data.windows(8).any(|v| v == 0.75f64.to_le_bytes()));
        let names = [Input::Text("effect"); 100];
        let items = Audio::default()
            .command(&s, "audio.preload", &[Input::List(&names)])
            .unwrap();
        assert_eq!(items.windows(6).filter(|v| *v == b"effect").count(), 32);
        let data = Audio::default()
            .command(&s, "audio.stop", &[Input::Text("k"), Input::Int(22)])
            .unwrap();
        assert_eq!(&data[data.len() - 8..], &10f64.to_le_bytes());
    })
    .unwrap();
    assert!(crate::free(id));
}

pub(crate) fn orders(id: u64, allowed: impl Into<Option<bool>>) -> crate::LoomBridgeAnswer {
    crate::bytes(|| {
        let handle = find::<PageHandle>(id)?;
        let mut guard = handle.try_lock().ok()?;
        let live = guard.as_mut()?;
        live.audio.frame(live.page.snapshot().ok()?, allowed.into())
    })
}

#[test]
fn a_sibling_changing_size_does_not_resend_unchanged_audio_settings() {
    use super::{Output, motion_tests};
    let id = motion_tests::test_page(
        r#"
state show = true
ZStack {
    Rect().frame(width: 80, height: 80).audio(volume: 0.25)
    if show { Rect().frame(width: 20, height: 20) }
}
"#,
    );
    let read = || {
        let command = orders(id, true);
        assert_eq!(command.state, crate::DONE);
        assert!(crate::free(command.id));
        command.length
    };
    assert!(read() > 0);
    let result = super::step(
        id,
        Some(&motion_tests::packet(Some(false), None)),
        Output::Advance,
    );
    assert_eq!(result.state, crate::DONE);
    assert_eq!(read(), 0);
    assert!(crate::free(id));
}

#[test]
fn loops_stop_when_muted_or_removed_and_one_shots_only_play_on_trigger_edges() {
    use super::{Output, motion_tests};
    let page = motion_tests::test_page(
        r#"
state show = true
VStack {
    if show { Rect().frame(width: 18, height: 18).sound("loop", loop: true).id("motor") }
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
    let probe = || {
        let result = orders(page, None);
        assert_eq!(result.state, crate::DONE);
        let data = find::<Vec<u8>>(result.id).unwrap();
        assert!(crate::free(result.id));
        data
    };
    assert_eq!(&**probe(), &[255]);
    let first = read(true);
    let emitter = || super::queries::query(page, &[Input::Text("audioEmitter"), Input::Text("motor")]);
    let key = emitter().unwrap();
    assert!(first.windows(key.len()).any(|bytes| bytes == key));
    assert_eq!(&first[25..27], &[0, 2]);
    assert!(first.windows(4).any(|b| b == b"loop"));
    assert!(!first.windows(3).any(|b| b == b"pop"));
    assert!(read(true).is_empty());
    assert_eq!(&**probe(), &[255]);
    assert_eq!(read(false)[26], 0);
    assert_eq!(&**probe(), &[255]);
    assert_eq!(read(true)[26], 2);
    let changed = super::step(
        page,
        Some(&motion_tests::packet(Some(false), None)),
        Output::Advance,
    );
    assert_eq!(changed.state, crate::DONE);
    assert_eq!(&**probe(), &[255]);
    let removed = read(true);
    assert!(emitter().is_none());
    assert!(removed.windows(3).any(|b| b == b"pop"));
    assert_eq!(removed[removed.len() - 16], 0);
    assert!(read(true).is_empty());
    assert!(probe().is_empty());
    assert!(crate::free(page));
}
