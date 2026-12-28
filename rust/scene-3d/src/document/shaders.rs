pub(crate) mod fills;
pub(crate) mod pictures;
use super::*;
use loom_raster_3d::SpriteLayer;
use loom_shader_program::{Kind, Machine, PlacedLayer, Placement, Program, Target, Value as Input};
use std::sync::Arc;

fn convert(values: Values<'_>, v: Value, depth: usize) -> Option<Input<'_>> {
    if depth > 64 {
        return None;
    }
    Some(match v {
        Value::Null => Input::Null,
        Value::Bool(b) => Input::Bool(b),
        Value::Int(n) => Input::Int(n),
        Value::Double(n) => Input::Double(n),
        Value::String(id) => Input::String(values.string(id).ok()?),
        Value::List(id) => Input::List(
            values
                .list(id)
                .ok()?
                .iter()
                .map(|v| convert(values, *v, depth + 1))
                .collect::<Option<_>>()?,
        ),
        Value::Record(id) => {
            let (keys, items) = values.record(id).ok()?;
            Input::Record(
                keys.iter()
                    .zip(items)
                    .map(|(key, v)| {
                        Some((values.string(*key).ok()?, convert(values, *v, depth + 1)?))
                    })
                    .collect::<Option<_>>()?,
            )
        }
        Value::Spans(_) => return None,
    })
}

#[derive(Default)]
pub(super) struct Programs {
    table: Option<Value>,
    pub(super) materials: HashMap<String, Arc<material::Executor>>,
    compiled: HashMap<String, Arc<Program>>,
    sprites: HashMap<String, Option<Arc<Machine<8>>>>,
}
impl Programs {
    pub(super) fn begin(&mut self, values: Values<'_>, meta: Option<Value>) {
        self.table = Record::new(values, meta.unwrap_or(Value::Null)).get("shaders");
        self.compiled.clear();
        self.materials.clear();
        self.sprites.clear();
    }
    pub(super) fn lookup(
        &mut self,
        values: Values<'_>,
        name: &str,
        kind: Kind,
    ) -> Option<Arc<Program>> {
        if name.is_empty() || name.len() > 200 {
            return None;
        }
        if let Some(p) = self.compiled.get(name) {
            return (p.kind == kind).then(|| Arc::clone(p));
        }
        let info = Record::new(values, Record::new(values, self.table?).get(name)?);
        let value = convert(values, info.get("program")?, 0)?;
        let program = Program::from_value(&value).ok()?;
        if program.kind != kind {
            return None;
        }
        let program = Arc::new(program);
        self.compiled.insert(name.to_owned(), program.clone());
        Some(program)
    }
    fn sprite(
        &mut self,
        values: Values<'_>,
        name: &str,
        kind: Kind,
    ) -> Option<Option<Arc<Machine<8>>>> {
        let program = self.lookup(values, name, kind)?;
        if let Some(machine) = self.sprites.get(name) {
            return Some(machine.clone());
        }
        let machine = Machine::without_steps(&program).ok().map(Arc::new);
        self.sprites.insert(name.to_owned(), machine.clone());
        Some(machine)
    }
}

pub(super) fn arguments(r: Record<'_>) -> [V4; 8] {
    let mut out = [[0.; 4]; 8];
    for (arg, &v) in out.iter_mut().zip(r.list("args").unwrap_or_default()) {
        match v {
            Value::List(id) => {
                if let Ok(items) = r.values.list(id) {
                    for (x, v) in arg.iter_mut().zip(items) {
                        *x = r.number(Some(*v), 0.);
                    }
                }
            }
            Value::String(_) => *arg = r.color(Some(v), 0).to_le_bytes().map(|n| n as f32 / 255.),
            _ => arg[0] = r.number(Some(v), 0.),
        }
    }
    out
}

pub(crate) struct Sprites {
    order: usize,
    count: usize,
    front: bool,
    args: [V4; 8],
    fragment: Option<Arc<Machine<8>>>,
    placer: Option<Arc<Machine<8>>>,
}
impl Sprites {
    pub(super) fn read(
        order: usize,
        r: Record<'_>,
        programs: &mut Programs,
        trust: Trust,
    ) -> Option<Self> {
        let count =
            r.float("instances", 0.)
                .clamp(0., if trust == Trust::App { 16384. } else { 512. }) as usize;
        let fragment = programs.sprite(r.values, r.text("name")?, Kind::Instance)?;
        let placer = programs.sprite(r.values, r.text("place")?, Kind::Place)?;
        Some(Self {
            order,
            count,
            front: r.text("depth") != Some("back"),
            args: arguments(r),
            fragment,
            placer,
        })
    }
}

pub(crate) fn draw(
    sprites: &HashMap<u64, Sprites>,
    snapshot: &Snapshot<'_>,
    scene: &mut loom_raster_3d::Scene,
    size: [f32; 2],
    dimensions: Option<[usize; 2]>,
) {
    let detail = &mut scene.detail;
    detail.sprites_behind = None;
    detail.sprites_in_front = None;
    if sprites.is_empty() || scene.view.ascii {
        return;
    }
    let [width, height] = dimensions.unwrap_or_else(|| size.map(|s| (s as usize).clamp(1, 1024)));
    if width > 2048 || height > 2048 {
        return;
    }
    let mut ordered: Vec<_> = sprites.iter().collect();
    ordered.sort_unstable_by_key(|(_, s)| s.order);
    let mut layers: [Option<PlacedLayer>; 2] = [None, None];
    for (&key, s) in ordered.into_iter().take(8) {
        if s.count == 0
            || !snapshot
                .authored(key)
                .and_then(|id| snapshot.get(id))
                .is_some_and(|n| n.shown)
        {
            continue;
        }
        let Some(mut fragment) = s.fragment.as_deref().cloned() else {
            continue;
        };
        let Some(mut placer) = s.placer.as_deref().cloned() else {
            continue;
        };
        let layer = &mut layers[usize::from(s.front)];
        if layer.is_none() {
            *layer = PlacedLayer::new(width, height);
        }
        if let Some(layer) = layer {
            Placement {
                width,
                height,
                size,
                time: (detail.time % 3600.) as f32,
                arguments: &s.args,
                count: s.count,
            }
            .draw(
                &mut fragment,
                &mut placer,
                Target::Layer(layer),
                &mut |_, _, _| [0.; 4],
            );
        }
    }
    let [back, front] = layers.map(|layer| {
        layer.map(|l| {
            let mut entries = Vec::new();
            l.for_each_pixel(|i, p| entries.push((i as u32, p)));
            SpriteLayer::Sparse(entries.into())
        })
    });
    detail.sprites_behind = back;
    detail.sprites_in_front = front;
}

#[test]
fn a_changed_layer_of_sprites_keeps_its_compiled_shaders() {
    let source = r#"
shader spark """
LOOM_INSTANCE(spark) { return half4(instance.args); }
"""
shader seat """
LOOM_PLACE(seat) { return float4x4(float4(1), u.args[0], float4(0), float4(0)); }
"""
Scene3D() { Sprites3D("spark", instances: 1, place: "seat") }
"#;
    let libraries = loom_compiler::libraries::Libraries::standard();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let compiled = loom_compiler::compile(source, &options).unwrap_or_else(|e| panic!("{e:?}"));
    let bytes = compiled.document.encoded().unwrap();
    let document =
        loom_runtime::document::decode(&bytes, loom_runtime::binary::DecodeProfile::Bundled)
            .unwrap();
    let session = Session::open(document, loom_runtime::model::Trust::App).unwrap();
    let (values, meta) = (session.values(), session.document().meta);
    let mut programs = Programs::default();
    programs.begin(values, meta);
    let mut machine = |name, kind| {
        programs
            .sprite(values, name, kind)
            .map(|machine| machine.unwrap())
    };
    let (spark, seat) = (
        machine("spark", Kind::Instance).unwrap(),
        machine("seat", Kind::Place).unwrap(),
    );
    assert!(Arc::ptr_eq(
        &spark,
        &machine("spark", Kind::Instance).unwrap()
    ));
    assert!(Arc::ptr_eq(&seat, &machine("seat", Kind::Place).unwrap()));
    assert!(machine("spark", Kind::Place).is_none());
    assert!(machine("other", Kind::Instance).is_none());
    programs.begin(values, meta);
    let again = programs
        .sprite(values, "spark", Kind::Instance)
        .unwrap()
        .unwrap();
    assert!(!Arc::ptr_eq(&spark, &again));
}
