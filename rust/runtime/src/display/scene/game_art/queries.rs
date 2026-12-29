use super::{Fields, GameQueries, integer, record};
use crate::host::LibraryCall;
use crate::model::{Trust, Value};
use crate::session::Input;
use crate::values::{Result, Values};
use loom_game::{Collision, MapObject, TileInfo};
use std::collections::BTreeMap;

fn list<'a>(values: Values<'a>, item: Value) -> Option<&'a [Value]> {
    let Value::List(range) = item else {
        return None;
    };
    values.list(range).ok()
}

fn polygon(values: Values<'_>, item: Value) -> Option<Vec<[f32; 2]>> {
    let points = list(values, item)?;
    if !(6..=16).contains(&points.len()) || points.len() % 2 != 0 {
        return None;
    }
    let coord = |v| {
        values
            .double(v)
            .filter(|x| x.is_finite())
            .map(|x| x.clamp(-1., 2.) as f32)
    };
    points
        .chunks_exact(2)
        .map(|p| Some([coord(p[0])?, coord(p[1])?]))
        .collect()
}

pub(super) fn tiles(f: &Fields<'_>) -> Option<BTreeMap<u32, TileInfo>> {
    let values = f.values;
    let rows = f.list("tiles").ok()?.unwrap_or_default();
    let mut result = BTreeMap::new();
    for &row in rows.iter().take(65_536) {
        let Some(&[id, kind, Value::String(trigger), raw]) = list(values, row) else {
            continue;
        };
        let Some(id) = values
            .integer(id)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&i| i <= loom_game::GID_MASK)
        else {
            continue;
        };
        let collision = match values.integer(kind) {
            Some(1) => Collision::Solid,
            Some(2) => Collision::OneWay,
            Some(3) => Collision::SlopeRight,
            Some(4) => Collision::SlopeLeft,
            Some(5) => Collision::Custom,
            _ => Collision::None,
        };
        let trigger = values.string(trigger).ok()?;
        let trigger = (!trigger.is_empty()).then(|| trigger.chars().take(256).collect());
        let shapes = list(values, raw)?
            .iter()
            .take(8)
            .filter_map(|&shape| polygon(values, shape))
            .collect();
        result.insert(
            id,
            TileInfo {
                collision,
                trigger,
                shapes,
            },
        );
    }
    Some(result)
}

pub(super) fn objects(f: &Fields<'_>) -> Option<Vec<MapObject>> {
    let mut objects = Vec::new();
    for &item in f
        .list("objects")
        .ok()?
        .unwrap_or_default()
        .iter()
        .take(loom_game::MAX_OBJECTS)
    {
        if !matches!(item, Value::Record(_)) {
            continue;
        }
        let object = record(f, item);
        let mut properties = BTreeMap::new();
        if let Some(Value::Record(id)) = object.find("props").ok()? {
            let (keys, values) = f.values.record(id).ok()?;
            for (&key, &value) in keys.iter().zip(values).take(64) {
                if let Value::String(text) = value {
                    properties.insert(
                        f.values.string(key).ok()?.chars().take(256).collect(),
                        f.values.string(text).ok()?.chars().take(256).collect(),
                    );
                }
            }
        }
        let number = |name| {
            object
                .input(name)
                .ok()?
                .double()
                .filter(|n| n.is_finite())
                .map(|n| n.clamp(-1e7, 1e7) as f32)
        };
        let text = |name| {
            object
                .input(name)
                .ok()?
                .text()
                .map(|v| v.chars().take(256).collect())
        };
        objects.push(MapObject {
            id: integer(&object, "id").unwrap_or_default(),
            name: text("name").unwrap_or_default(),
            kind: text("type").unwrap_or_default(),
            x: number("x").unwrap_or_default(),
            y: number("y").unwrap_or_default(),
            width: number("w").unwrap_or_default(),
            height: number("h").unwrap_or_default(),
            properties,
        });
    }
    Some(objects)
}

impl GameQueries {
    pub(super) fn map_objects(&self, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        let kind = match args.first() {
            Some(Value::String(id)) => Some(call.values().string(*id)?.to_owned()),
            _ => None,
        };
        let mut items = Vec::new();
        for map in &self.maps {
            let Ok(tiles) = map.lock() else { continue };
            let left = loom_game::MAX_OBJECTS - items.len();
            items.extend(
                tiles
                    .objects(kind.as_deref())
                    .take(left)
                    .map(|(item, rect)| (item.clone(), rect)),
            );
            if items.len() == loom_game::MAX_OBJECTS {
                break;
            }
        }
        let properties: Vec<Vec<_>> = items
            .iter()
            .map(|(item, _)| {
                item.properties
                    .iter()
                    .map(|(key, value)| (key.as_str(), Input::Text(value)))
                    .collect()
            })
            .collect();
        let records: Vec<_> = items
            .iter()
            .zip(&properties)
            .map(|((item, [x, y, w, h]), props)| {
                [
                    ("id", Input::Int(item.id)),
                    ("name", Input::Text(&item.name)),
                    ("type", Input::Text(&item.kind)),
                    ("x", Input::Double(*x)),
                    ("y", Input::Double(*y)),
                    ("w", Input::Double(*w)),
                    ("h", Input::Double(*h)),
                    ("props", Input::Record(props)),
                ]
            })
            .collect();
        let rows: Vec<_> = records.iter().map(|fields| Input::Record(fields)).collect();
        call.answer(Input::List(&rows))
    }

    pub(super) fn path(
        &self,
        args: &[Value],
        trust: Trust,
        call: &mut LibraryCall<'_, '_>,
    ) -> Result<()> {
        let values = call.values();
        let [a, b, c, d, rest @ ..] = args else {
            return call.answer(Input::Null);
        };
        let coord = |&v| values.double(v).filter(|n| n.is_finite() && n.abs() <= 1e7);
        let (Some(x), Some(y), Some(u), Some(v)) = (coord(a), coord(b), coord(c), coord(d)) else {
            return call.answer(Input::Null);
        };
        let diagonal = rest
            .first()
            .map(|&v| values.truth(v))
            .transpose()?
            .unwrap_or(true);
        let map = self
            .maps
            .iter()
            .find(|map| {
                map.lock()
                    .is_ok_and(|m| m.map().layers.iter().any(|l| l.collides))
            })
            .or_else(|| self.maps.first());
        let Some(mut tiles) = map.and_then(|m| m.lock().ok()) else {
            return call.answer(Input::Null);
        };
        let budget = match trust {
            Trust::Untrusted => loom_scene_2d::Trust::Untrusted,
            Trust::User => loom_scene_2d::Trust::User,
            Trust::App => loom_scene_2d::Trust::App,
        };
        let mut paths = self
            .paths
            .as_ref()
            .ok_or(crate::values::Error::PageFault)?
            .lock()
            .map_err(|_| crate::values::Error::PageFault)?;
        let Some(path) = paths.in_map(&mut tiles, [x, y], [u, v], diagonal, budget) else {
            return call.answer(Input::Null);
        };
        let points: Vec<_> = path
            .iter()
            .map(|&[x, y]| [Input::Double(x), Input::Double(y)])
            .collect();
        let route: Vec<_> = points.iter().map(|point| Input::List(point)).collect();
        call.answer(Input::List(&route))
    }
}
