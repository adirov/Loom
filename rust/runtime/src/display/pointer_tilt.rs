use super::{Affine, Ink, Stage, Theme, effects::Fields};
use crate::{
    hashing::Map,
    layout::page::label,
    model::{Frame, Value},
    session::Session,
    values::Result,
};
use loom_motion::transforms::Matrix;
use std::{f64::consts::{PI, TAU}, sync::Arc};

const MAX_COLORS: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tilt {
    pitch: f64,
    yaw: f64,
    perspective: f64,
    depth: f64,
    scale: f64,
    parallax: [f64; 2],
    spring: f64,
    origin: Option<[f64; 2]>,
    fit: bool,
    thickness: f64,
    shift: bool,
    shift_opacity: Option<f64>,
    rotate: f64,
    raw: bool,
    pub argument: Option<usize>,
    interval: f64,
    vertical_color: bool,
    colors: Arc<[Ink]>,
    pub reference: Option<u32>,
    roll: f64,
    suspended: bool,
    frozen: bool,
}

pub(crate) struct Look {
    pub matrix: Option<Matrix>,
    pub argument: Option<(usize, [f32; 4])>,
    pub is_visible: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    at: [f64; 3],
    velocity: [f64; 3],
}

#[derive(Default)]
struct State {
    reference: Option<u32>,
    pose: Pose,
    target: [f64; 3],
    seen: Option<f64>,
    waited: f64,
    argument: Option<[f32; 4]>,
}

#[derive(Default)]
pub(crate) struct Tilts {
    states: Map<u32, State>,
    aims: Map<u32, [f64; 3]>,
    point: Option<[f64; 2]>,
    rolls: Map<u32, f64>,
    frozen: bool,
    suspended: bool,
    changed: bool,
    running: bool,
}

fn within(session: &Session<'_>, mut index: usize, name: &str) -> Result<bool> {
    let values = session.values();
    loop {
        let Some(instance) = session.instances().get(index) else { return Ok(false) };
        let props = instance.properties.slice(session.properties()).unwrap_or_default();
        if let Some(id) = props.iter().rev().find(|p| p.key == 48 && p.action.is_none())
            && values.text(id.value)? == name
        {
            return Ok(true);
        }
        let Some(parent) = instance.parent.filter(|&i| (i as usize) < index) else { return Ok(false) };
        index = parent as usize;
    }
}

fn palette(fields: &Fields<'_>, colors: &[Value], theme: &mut Theme) -> Result<Arc<[Ink]>> {
    if !(1..=MAX_COLORS).contains(&colors.len()) {
        return Ok(Arc::default());
    }
    let mut inks = Vec::with_capacity(colors.len());
    for &color in colors {
        let Value::String(name) = color else { return Ok(Arc::default()) };
        let name = fields.values.string(name)?;
        if theme.resolve_color(name).is_none() {
            return Ok(Arc::default());
        }
        inks.push(theme.ink(name, true));
    }
    Ok(inks.into())
}

fn straight(matrix: Matrix, size: [f64; 2], anchor: [f64; 2]) -> Matrix {
    let m = matrix.0;
    if m[3] != 0. || m[7] != 0. || m[15] != 1. {
        return matrix;
    }
    let mut out = Matrix::IDENTITY;
    if size[0] > 0. && size[1] > 0. {
        let [across, down] = [size[0] / 2. - anchor[0], size[1] / 2. - anchor[1]];
        out.0[0] = m[0];
        out.0[5] = m[5];
        out.0[12] = m[12] + m[4] * down;
        out.0[13] = m[13] + m[1] * across;
    } else {
        (out.0[12], out.0[13]) = (m[12], m[13]);
    }
    out
}

impl Tilt {
    pub fn read(session: &Session<'_>, index: usize, record: Value, theme: &mut Theme) -> Result<Option<Self>> {
        if !matches!(record, Value::Record(_)) {
            return Ok(None);
        }
        let fields = Fields { values: session.values(), record };
        let mut reference = None;
        if let Some(Value::String(name)) = fields.find("reference")? {
            let name = fields.values.string(name)?;
            if !within(session, index, name)? {
                return Ok(None);
            }
            reference = label(name);
        }
        Self::parse(&fields, reference, theme).map(Some)
    }

    fn parse(fields: &Fields<'_>, reference: Option<u32>, theme: &mut Theme) -> Result<Self> {
        let double = |name| -> Result<Option<f64>> {
            Ok(fields.find(name)?.and_then(|v| fields.values.double(v)).filter(|v| v.is_finite()))
        };
        let number = |name, rest, low: f64, high: f64| -> Result<f64> {
            Ok(double(name)?.map_or(rest, |v| v.clamp(low, high)))
        };
        let holds = |name| -> Result<bool> { Ok(fields.input(name)?.truthy()) };
        let argument = number("shaderArgument", -1., -1., 8.)?;
        let rate = number("shaderFps", 0., 0., 480.)?;
        let colors = match fields.list("colors")? {
            Some(colors) => palette(fields, colors, theme)?,
            None => Arc::default(),
        };
        Ok(Self {
            pitch: number("pitch", 0., -180., 180.)? * PI / 180.,
            yaw: number("yaw", 0., -180., 180.)? * PI / 180.,
            perspective: number("perspective", 0., 0., 65536.)?,
            depth: number("translateZ", 0., -4096., 4096.)?,
            scale: number("scale", 1., 0.01, 16.)?,
            parallax: [number("parallaxX", 0., -4096., 4096.)?, number("parallaxY", 0., -4096., 4096.)?],
            spring: number("returnSpring", 0.3, 0., 4.)?,
            origin: fields.point("origin")?.map(|at| at.map(|v| v.clamp(-4., 4.))),
            fit: holds("fit")?,
            thickness: number("thickness", 0., -4096., 4096.)?,
            shift: holds("shift")?,
            shift_opacity: double("shiftOpacity")?.map(|v| v.max(0.)),
            rotate: number("rotate", 0., -720., 720.)? * PI / 180.,
            raw: holds("raw")?,
            argument: ((0. ..8.).contains(&argument) && argument.fract() == 0.).then_some(argument as usize),
            interval: if rate > 0. { 1. / rate } else { 0. },
            vertical_color: number("colorAxis", 0., 0., 1.)? >= 0.5,
            colors,
            reference,
            roll: number("roll", 0., -PI, PI)?,
            suspended: holds("suspended")?,
            frozen: holds("frozen")?,
        })
    }

    fn at(&self, pose: [f64; 3]) -> [f64; 2] {
        let [x, y, z] = pose;
        if self.raw { [x, y] } else { [x * z, y * z] }
    }

    fn argument(&self, pose: [f64; 3], roll: f64) -> [f32; 4] {
        let [x, y] = self.at(pose);
        [x as f32, y as f32, pose[2] as f32, roll as f32]
    }

    fn color(&self, pose: [f64; 3]) -> Option<Ink> {
        let last = self.colors.len().checked_sub(1)?;
        let place = self.argument(pose, self.roll)[usize::from(self.vertical_color)];
        let index = ((place + 1.) * (last as f32 / 2.)).round();
        let index = if index.is_finite() { index.clamp(0., last as f32) as usize } else { self.colors.len() / 2 };
        self.colors.get(index).copied()
    }

    fn matrix(&self, pose: [f64; 3], size: [f64; 2], scale: f64, roll: f64) -> (Matrix, bool) {
        let [x, y, z] = pose;
        let rolled = if self.yaw != 0. { roll } else { 0. };
        let turns = |matrix: Matrix| {
            let matrix = if self.pitch != 0. { matrix.rotated(-self.pitch * y * z, [1., 0., 0.]) } else { matrix };
            if self.yaw != 0. { matrix.rotated(self.yaw * x * z + rolled, [0., 1., 0.]) } else { matrix }
        };
        let mut matrix = Matrix::IDENTITY;
        if self.perspective > 0. {
            let strength = z.max(if rolled != 0. { 1. } else { 0. });
            let toward = -strength / self.perspective.max(1.);
            matrix.0[11] = toward;
            if let Some([left, top]) = self.origin {
                matrix.0[8] = (left - 0.5) * size[0] * toward;
                matrix.0[9] = (top - 0.5) * size[1] * toward;
            }
        }
        let [px, py] = self.at(pose);
        let zoom = 1. + (self.scale - 1.) * z;
        matrix = turns(matrix).translated(px * self.parallax[0], py * self.parallax[1], z * self.depth).scaled(zoom, zoom, 1.);
        if self.rotate != 0. {
            matrix = matrix.rotated(self.rotate * px, [0., 0., 1.]);
        }
        if !self.fit && self.thickness == 0. {
            return (matrix, self.shift_opacity.is_none());
        }
        let turned = turns(Matrix::IDENTITY).0;
        let edge = [-self.thickness * turned[8], -self.thickness * turned[9]];
        let half = size.map(|side| side / 2.);
        let mut fitted = 1.;
        if self.fit && half[0] > 0. {
            let m = matrix.0;
            let corners = [[-1., -1.], [1., -1.], [-1., 1.], [1., 1.]].map(|[a, b]| [a * half[0], b * half[1]]);
            let reach = corners.into_iter().fold(0_f64, |reach, [cx, cy]| {
                let w = cx * m[3] + cy * m[7] + m[15];
                let shown = (cx * m[0] + cy * m[4] + m[12]) / if w.abs() < 0.0001 { 0.0001 } else { w };
                reach.max(shown.abs()).max((shown + edge[0]).abs())
            });
            if reach > half[0] {
                fitted = half[0] / reach;
            }
        }
        if fitted != 1. {
            matrix = matrix.concat(Matrix::IDENTITY.scaled(fitted, fitted, 1.));
        }
        if self.shift {
            matrix = matrix.concat(Matrix::IDENTITY.translated(edge[0] * fitted, edge[1] * fitted, 0.));
        }
        (matrix, self.shift_opacity.is_none_or(|least| edge[0].hypot(edge[1]) * scale > least))
    }

    pub(super) fn tracks_pointer(&self) -> bool {
        !self.suspended && !self.frozen
    }
}

impl State {
    fn moves(&self) -> bool {
        self.pose != Pose { at: self.target, velocity: [0.; 3] }
    }

    fn step(&mut self, spring: f64, seconds: f64) {
        self.waited += seconds;
        let Pose { at, velocity } = &mut self.pose;
        let returns = self.target[2] == 0.;
        if returns && spring > 0. {
            let omega = TAU / spring.max(0.01);
            let decay = (-omega * seconds).exp();
            for (at, velocity) in at.iter_mut().zip(velocity.iter_mut()) {
                let slope = *velocity + omega * *at;
                *at = (*at + slope * seconds) * decay;
                *velocity = (*velocity - omega * slope * seconds) * decay;
            }
            if at.iter().chain(velocity.iter()).all(|v| v.abs() < 0.0005) {
                self.pose = Pose::default();
            }
            return;
        }
        let kept = [if returns { 0.9_f64 } else { 0.8 }, if returns { 0.9 } else { 0.8 }, 0.9];
        for i in 0..3 {
            let left = self.target[i] - at[i];
            let near = if i == 2 { 0.005 } else { 0.0005 };
            at[i] = if left.abs() < near { self.target[i] } else { at[i] + left * (1. - kept[i].powf(seconds * 60.)) };
        }
        *velocity = [0.; 3];
    }

    fn is_due(&mut self, interval: f64, moves: bool) -> bool {
        if interval <= 0. || !moves {
            self.waited = 0.;
            return true;
        }
        if self.waited + 0.001 < interval {
            return false;
        }
        self.waited = (self.waited - interval).min(interval);
        true
    }
}

impl Tilts {
    pub(crate) fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    pub fn forget(&mut self, e: u32) {
        if !self.states.is_empty() {
            self.states.remove(&e);
        }
    }

    pub(crate) fn target_of(&self, e: u32) -> Option<[f64; 3]> {
        self.states.get(&e).map(|state| state.target)
    }

    pub(crate) fn point(&self) -> Option<[f64; 2]> {
        self.point
    }

    pub fn point_at(&mut self, point: Option<[f64; 2]>) -> bool {
        let point = point.filter(|_| !self.suspended);
        let changed = self.point != point;
        self.point = point;
        changed && !self.frozen && !self.states.is_empty()
    }

    #[cfg(test)]
    pub fn apply_roll(&self, tilt: &mut Arc<Tilt>) {
        let roll = self.roll(tilt);
        if tilt.roll != roll { Arc::make_mut(tilt).roll = roll; }
    }

    fn roll(&self, tilt: &Tilt) -> f64 {
        let offset = tilt.reference.and_then(|key| self.rolls.get(&key)).copied().unwrap_or_default();
        (tilt.roll + offset).clamp(-PI, PI)
    }

    pub fn pose(&self, e: u32, tilt: &Tilt) -> Option<[f64; 6]> {
        let [x, y, hover] = self.states.get(&e)?.pose.at;
        let roll = self.roll(tilt);
        let yaw = if tilt.yaw == 0. { 0. } else { tilt.yaw * x * hover + roll };
        Some([x * hover, y * hover, hover, roll, -tilt.pitch * y * hover, yaw])
    }

    pub fn flags(&self) -> (bool, bool) { (self.frozen, self.suspended) }

    pub fn control(&mut self, action: crate::page::PointerTransform<'_>) -> (bool, bool) {
        use crate::page::PointerTransform;
        match action {
            PointerTransform::Frame => (std::mem::take(&mut self.changed), self.running),
            PointerTransform::Roll(name, roll) => {
                let Some(key) = label(name) else { return (false, false) };
                let roll = if roll.is_finite() { roll.clamp(-PI, PI) } else { 0. };
                let old = if roll == 0. { self.rolls.remove(&key) } else { self.rolls.insert(key, roll) };
                let changed = old.unwrap_or_default() != roll && self.states.values().any(|s| s.reference == Some(key));
                (changed, changed)
            }
            PointerTransform::Freeze(value) => {
                self.frozen = value;
                if value {
                    self.running = false;
                    for state in self.states.values_mut() { state.seen = None; }
                }
                (false, !value && (self.point.is_some() || self.states.values().any(State::moves)))
            }
            PointerTransform::Suspend(value) => {
                self.suspended = value;
                (false, value && self.point_at(None))
            }
            PointerTransform::Reset => {
                let moved = self.states.values().any(|s| s.pose != Pose::default());
                self.point = None;
                self.running = false;
                for state in self.states.values_mut() {
                    *state = State { reference: state.reference, ..State::default() };
                }
                (moved, moved)
            }
        }
    }

    pub fn begin(&mut self) {
        self.running = false;
        self.aims.clear();
    }

    pub fn aims(&self) -> bool {
        self.point.is_some() && !self.states.is_empty()
    }

    pub fn aim(&mut self, name: u32, frame: Frame, place: Affine) {
        self.aims.insert(name, self.target(frame, place));
    }

    fn target(&self, frame: Frame, place: Affine) -> [f64; 3] {
        let Some(([x, y], back)) = self.point.zip(place.inverse()) else { return [0.; 3] };
        let at = [back.a * x + back.c * y + back.tx - frame.x, back.b * x + back.d * y + back.ty - frame.y];
        let holds = |at: f64, side: f64| side > 0. && (0. ..side).contains(&at);
        if holds(at[0], frame.width) && holds(at[1], frame.height) {
            [(at[0] - frame.width / 2.) * 2. / frame.width, (at[1] - frame.height / 2.) * 2. / frame.height, 1.]
        } else {
            [0.; 3]
        }
    }

    pub fn follow(&mut self, e: u32, tilt: &Tilt, stage: Option<Stage>, frame: Frame, place: Affine) -> bool {
        let target = match tilt.reference {
            _ if tilt.suspended => [0.; 3],
            Some(name) => self.aims.get(&name).copied().unwrap_or_default(),
            None => self.target(frame, place),
        };
        if self.states.get(&e).is_none_or(|state| state.reference != tilt.reference) {
            let peers = self.states.values();
            let pose = peers.filter(|peer| peer.reference.is_some() && peer.reference == tilt.reference).map(|peer| peer.pose).next();
            self.states.insert(e, State { reference: tilt.reference, pose: pose.unwrap_or_default(), ..State::default() });
        }
        let roll = self.roll(tilt);
        let Some(state) = self.states.get_mut(&e) else { return false };
        state.target = target;
        let Some(stage) = stage.filter(|stage| !stage.reduces_motion) else {
            *state = State { reference: tilt.reference, ..State::default() };
            return false;
        };
        let frozen = self.frozen || tilt.frozen;
        let previous = state.pose.at;
        if frozen || !state.moves() {
            state.seen = None;
        } else {
            if let Some(seen) = state.seen.filter(|&seen| stage.time > seen) {
                state.step(tilt.spring, (stage.time - seen).min(0.1));
            }
            state.seen = Some(stage.time);
        }
        let moves = !frozen && state.moves();
        self.changed |= previous != state.pose.at;
        self.running |= moves;
        if tilt.argument.is_some() && (state.is_due(tilt.interval, moves) || state.argument.is_none()) {
            state.argument = Some(tilt.argument(state.pose.at, roll));
        }
        moves
    }

    pub fn color(&self, e: u32, tilt: &Tilt) -> Option<Ink> {
        tilt.color(self.states.get(&e).map_or([0.; 3], |state| state.pose.at))
    }

    pub fn look(&self, e: u32, tilt: &Tilt, size: [f64; 2], scale: f64, anchor: [f64; 2]) -> Look {
        let state = self.states.get(&e);
        let pose = state.map_or([0.; 3], |state| state.pose.at);
        let roll = self.roll(tilt);
        let (matrix, is_visible) = tilt.matrix(pose, size, scale, roll);
        let matrix = if tilt.rotate == 0. { straight(matrix, size, [anchor[0] * size[0], anchor[1] * size[1]]) } else { matrix };
        let argument = state.and_then(|state| state.argument).unwrap_or_else(|| tilt.argument(pose, roll));
        Look {
            matrix: (matrix != Matrix::IDENTITY).then_some(matrix),
            argument: tilt.argument.map(|slot| (slot, argument)),
            is_visible,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::Constants, session::Input, values::{Arena, Values}};

    fn still() -> Tilt {
        let (constants, arena) = (Constants::default(), Arena::default());
        let fields = Fields { values: Values { constants: &constants, arena: &arena }, record: Value::Null };
        Tilt::parse(&fields, None, &mut Theme::standard(false)).unwrap()
    }

    const CARD: Frame = Frame { x: 0., y: 0., width: 100., height: 100. };

    #[test]
    fn a_card_leans_to_the_pointer_and_returns_when_it_leaves() {
        let tilt = Tilt { yaw: 1., perspective: 500., spring: 0.3, ..still() };
        let place = Affine::moved(10., 0.);
        let mut tilts = Tilts::default();
        assert!(!tilts.follow(1, &tilt, Some(Stage::at(0.)), CARD, place));
        assert!(tilts.look(1, &tilt, [100.; 2], 2., [0.5; 2]).matrix.is_none());
        assert!(tilts.point_at(Some([85., 50.])) && !tilts.point_at(Some([85., 50.])));
        for frame in 1..200 {
            let moves = tilts.follow(1, &tilt, Some(Stage::at(f64::from(frame) / 60.)), CARD, place);
            assert!(moves || frame > 20);
        }
        assert_eq!(tilts.states.get(&1).unwrap().pose.at, [0.5, 0., 1.]);
        let matrix = tilts.look(1, &tilt, [100.; 2], 2., [0.5; 2]).matrix.unwrap();
        assert!((matrix.0[0] - 0.5_f64.cos()).abs() < 1e-9);
        assert!(tilts.point_at(None));
        for frame in 200..300 {
            tilts.follow(1, &tilt, Some(Stage::at(f64::from(frame) / 60.)), CARD, place);
        }
        assert!(tilts.look(1, &tilt, [100.; 2], 2., [0.5; 2]).matrix.is_none());
    }

    #[test]
    fn a_host_observes_the_rendered_pose_and_continues_from_a_freeze() {
        use crate::page::PointerTransform::*;
        let mut tilt = Arc::new(Tilt { pitch: 0.6, yaw: 0.4, reference: label("card"), roll: 0.1, ..still() });
        let mut tilts = Tilts::default();
        let frame = |tilts: &mut Tilts, n: i32| {
            tilts.begin();
            tilts.aim(label("card").unwrap(), CARD, Affine::moved(0., 0.));
            tilts.follow(1, &tilt, Some(Stage::at(f64::from(n) / 60.)), CARD, Affine::moved(0., 0.))
        };
        assert!(!frame(&mut tilts, 0));
        assert!(tilts.point_at(Some([75., 25.])));
        for n in 1..200 { frame(&mut tilts, n); }
        assert_eq!(tilts.control(Frame), (true, false));
        assert_eq!(tilts.control(Frame), (false, false));
        let held = tilts.pose(1, &tilt).unwrap();
        assert_eq!(&held[..5], &[0.5, -0.5, 1., 0.1, 0.3]);
        tilts.control(Freeze(true));
        assert!(!tilts.point_at(Some([25., 75.])));
        assert!(!frame(&mut tilts, 200));
        assert_eq!(tilts.pose(1, &tilt), Some(held));
        assert_eq!(tilts.control(Freeze(false)), (false, true));
        for n in 201..400 { frame(&mut tilts, n); }
        assert_eq!(&tilts.pose(1, &tilt).unwrap()[..3], &[-0.5, 0.5, 1.]);
        assert_eq!(tilts.control(Suspend(true)), (false, true));
        for n in 401..600 { frame(&mut tilts, n); }
        assert_eq!(&tilts.pose(1, &tilt).unwrap()[..3], &[0.; 3]);
        assert!(!tilts.point_at(Some([75., 25.])));
        tilts.control(Suspend(false));
        assert!(!frame(&mut tilts, 600));
        assert_eq!(tilts.control(Roll("card", 0.2)), (true, true));
        assert_eq!(tilts.control(Roll("card", 0.2)), (false, false));
        let yaw = tilts.pose(1, &tilt).unwrap()[5];
        tilts.apply_roll(&mut tilt);
        assert_eq!(tilt.roll, yaw);
        assert!((yaw - 0.3).abs() < 1e-12);
    }

    fn settled(tilt: &Tilt, point: [f64; 2]) -> Tilts {
        let mut tilts = Tilts::default();
        tilts.follow(1, tilt, Some(Stage::at(0.)), CARD, Affine::moved(0., 0.));
        tilts.point_at(Some(point));
        for frame in 1..200 {
            tilts.follow(1, tilt, Some(Stage::at(f64::from(frame) / 60.)), CARD, Affine::moved(0., 0.));
        }
        tilts
    }

    #[test]
    fn a_card_turned_without_perspective_only_scales_and_keeps_its_centre_where_the_turn_puts_it() {
        let tilt = Tilt { pitch: 0.4, yaw: 0.5, parallax: [3., 2.], ..still() };
        let tilts = settled(&tilt, [75., 75.]);
        let pose = tilts.states.get(&1).unwrap().pose.at;
        let raw = tilt.matrix(pose, [100.; 2], 2., tilt.roll).0.0;
        assert!(raw[1] != 0. || raw[4] != 0.);
        for anchor in [[0.5; 2], [0., 0.], [1., 0.25]] {
            let m = tilts.look(1, &tilt, [100.; 2], 2., anchor).matrix.unwrap().0;
            assert_eq!((m[1], m[4], m[3], m[7], m[15]), (0., 0., 0., 0., 1.));
            assert_eq!((m[0], m[5]), (raw[0], raw[5]));
            let [rx, ry] = [50. - anchor[0] * 100., 50. - anchor[1] * 100.];
            let want = [raw[0] * rx + raw[4] * ry + raw[12], raw[1] * rx + raw[5] * ry + raw[13]];
            assert!((m[0] * rx + m[12] - want[0]).abs() < 1e-9);
            assert!((m[5] * ry + m[13] - want[1]).abs() < 1e-9);
        }
    }

    #[test]
    fn a_turned_card_with_a_rotation_or_a_perspective_keeps_its_whole_matrix() {
        for tilt in [
            Tilt { pitch: 0.4, yaw: 0.5, rotate: 0.3, ..still() },
            Tilt { pitch: 0.4, yaw: 0.5, perspective: 300., ..still() },
        ] {
            let tilts = settled(&tilt, [75., 75.]);
            let pose = tilts.states.get(&1).unwrap().pose.at;
            let raw = tilt.matrix(pose, [100.; 2], 2., tilt.roll).0;
            assert_eq!(tilts.look(1, &tilt, [100.; 2], 2., [0.; 2]).matrix, Some(raw));
        }
    }

    #[test]
    fn a_roll_from_the_page_turns_a_card_without_a_pointer() {
        let tilt = Tilt { yaw: 0.1, roll: 0.2, argument: Some(1), ..still() };
        let mut tilts = Tilts::default();
        assert!(!tilts.follow(1, &tilt, Some(Stage::at(0.)), CARD, Affine::moved(0., 0.)));
        let look = tilts.look(1, &tilt, [100.; 2], 2., [0.5; 2]);
        assert!((look.matrix.unwrap().0[0] - 0.2_f64.cos()).abs() < 1e-9);
        assert_eq!(look.argument, Some((1, [0., 0., 0., 0.2])));
    }

    #[test]
    fn a_centered_pointer_rounds_half_steps_up_and_rejects_incomplete_palettes() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let names = ["#ff0000", "#00ff00", "#0000ff", "#ffffff"];
        let colors = names.map(|s| Input::Text(s).value(&constants, &mut arena).unwrap());
        let fields = Fields { values: Values { constants: &constants, arena: &arena }, record: Value::Null };
        let mut theme = Theme::standard(false);
        assert_eq!(palette(&fields, &vec![colors[0]; MAX_COLORS], &mut theme).unwrap().len(), MAX_COLORS);
        for refused in [vec![], vec![colors[0]; MAX_COLORS + 1], vec![Value::Null, colors[0]]] {
            assert!(palette(&fields, &refused, &mut theme).unwrap().is_empty());
        }
        for (count, expected) in [(1, [1., 0., 0., 1.]), (2, [0., 1., 0., 1.]), (3, [0., 1., 0., 1.]), (4, [0., 0., 1., 1.])] {
            let tilt = Tilt { colors: palette(&fields, &colors[..count], &mut theme).unwrap(), ..still() };
            assert_eq!(theme.rgba(tilt.color([0.; 3]).unwrap()), expected);
        }
    }
}
