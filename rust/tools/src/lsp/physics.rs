use super::entries::{Entry, Parameter};

const LABELS: &[(&str, &[&str])] = &[
    (
        "Physics",
        &[
            "alignment",
            "bounds",
            "camera",
            "continuous",
            "eventPairs",
            "fields",
            "gravity",
            "hz",
            "inertia",
            "layers",
            "maxBodies",
            "pauseAnimations",
            "paused",
            "scale",
            "seed",
            "substeps",
            "tickHz",
            "timeScale",
            "world",
        ],
    ),
    (
        "Scene3D",
        &[
            "ascii",
            "background",
            "camera",
            "cloudShadows",
            "contactShadows",
            "exposure",
            "fields",
            "fog",
            "fogColor",
            "frost",
            "gravity",
            "gust",
            "hoverPaused",
            "idleFps",
            "layers",
            "linear",
            "mist",
            "paused",
            "perspective",
            "seed",
            "shadowAmbient",
            "shadowStrength",
            "shadows",
            "tickBudget",
            "tickFps",
            "tickHz",
            "ticks",
            "tiltShift",
            "timeScale",
            "vignette",
            "wetness",
        ],
    ),
    (
        "Tilemap",
        &[
            "collide",
            "collidesWith",
            "draw",
            "friction",
            "layer",
            "scale",
        ],
    ),
    ("Sprite", &["clip", "flip", "playing", "scale", "speed"]),
    (
        "follow",
        &[
            "bounds",
            "deadZone",
            "lookAhead",
            "lookAheadSmoothing",
            "offset",
            "shake",
            "shakeDecay",
            "smoothing",
            "zoom",
        ],
    ),
    ("fixed", &["at", "bounds", "shake", "shakeDecay", "zoom"]),
    (
        "body",
        &[
            "acceleration",
            "airControl",
            "airJumps",
            "angularDamping",
            "breakImpulse",
            "buffer",
            "bullet",
            "category",
            "collide",
            "collidesWith",
            "compressibility",
            "coyote",
            "density",
            "drag",
            "events",
            "fallGravity",
            "fixedRotation",
            "friction",
            "gravityScale",
            "jumpHeight",
            "keys",
            "layer",
            "linearDamping",
            "lowJumpGravity",
            "mask",
            "material",
            "maxFall",
            "minArea",
            "oneWay",
            "particles",
            "pinned",
            "pressure",
            "radius",
            "restitution",
            "rolling",
            "sensor",
            "shape",
            "slope",
            "snap",
            "speed",
            "spin",
            "stiffness",
            "tear",
            "type",
            "velocity",
        ],
    ),
    (
        "body3d",
        &[
            "angularDamping",
            "brake",
            "breakImpulse",
            "bullet",
            "category",
            "collide",
            "collidesWith",
            "compressibility",
            "damping",
            "density",
            "drag",
            "drive",
            "engine",
            "events",
            "fixedRotation",
            "friction",
            "gravityScale",
            "grip",
            "hertz",
            "inertia",
            "jump",
            "layer",
            "linearDamping",
            "mask",
            "mass",
            "material",
            "minVolume",
            "particles",
            "pinned",
            "pressure",
            "restitution",
            "sensor",
            "shape",
            "slope",
            "spin",
            "steer",
            "step",
            "stiffness",
            "tear",
            "travel",
            "type",
            "vehicle",
            "velocity",
        ],
    ),
    (
        "joint",
        &[
            "anchor",
            "at",
            "axis",
            "breakImpulse",
            "collide",
            "color",
            "damping",
            "force",
            "hertz",
            "kind",
            "length",
            "links",
            "lower",
            "max",
            "min",
            "motor",
            "pulleyAnchor",
            "ratio",
            "to",
            "torque",
            "upper",
            "width",
        ],
    ),
    (
        "joint3d",
        &[
            "anchor",
            "at",
            "axis",
            "breakImpulse",
            "collide",
            "damping",
            "force",
            "hertz",
            "kind",
            "length",
            "lower",
            "max",
            "min",
            "motor",
            "pulleyAnchor",
            "ratio",
            "to",
            "upper",
        ],
    ),
    (
        "buoyancy",
        &["center", "mask", "radius", "size", "strength", "vector"],
    ),
    (
        "drag",
        &["center", "mask", "radius", "size", "strength", "vector"],
    ),
    (
        "gravity",
        &["center", "mask", "radius", "size", "strength", "vector"],
    ),
    (
        "magnet",
        &["center", "mask", "radius", "size", "strength", "vector"],
    ),
    (
        "vortex",
        &["center", "mask", "radius", "size", "strength", "vector"],
    ),
    (
        "wind",
        &["center", "mask", "radius", "size", "strength", "vector"],
    ),
];

const KINDS: &[(&str, &[&str])] = &[
    ("material", &["ice", "jelly", "metal", "rubber", "wood"]),
    (
        "body",
        &[
            "box",
            "breakable",
            "capsule",
            "chain",
            "circle",
            "cloth",
            "custom",
            "dynamic",
            "fluid",
            "kinematic",
            "particles",
            "platformer",
            "rope",
            "rounded",
            "sensor",
            "soft",
            "static",
        ],
    ),
    (
        "body3d",
        &[
            "box",
            "breakable",
            "capsule",
            "chain",
            "character",
            "cloth",
            "custom",
            "dynamic",
            "hull",
            "kinematic",
            "rope",
            "sensor",
            "soft",
            "sphere",
            "static",
            "vehicle",
            "wheel",
        ],
    ),
    (
        "joint",
        &[
            "distance",
            "gear",
            "motor",
            "mouse",
            "prismatic",
            "pulley",
            "revolute",
            "rope",
            "spring",
            "weld",
            "wheel",
        ],
    ),
    (
        "joint3d",
        &[
            "ball",
            "distance",
            "fixed",
            "gear",
            "hinge",
            "motor",
            "mouse",
            "prismatic",
            "pulley",
            "revolute",
            "rope",
            "slider",
            "spring",
            "weld",
            "wheel",
        ],
    ),
    (
        "fields",
        &["buoyancy", "drag", "gravity", "magnet", "vortex", "wind"],
    ),
];

const GAME: &[(&str, &str, &str, &str)] = &[
    (
        "Physics",
        "camera",
        "Camera2D",
        ".follow(\"id\", smoothing:, deadZone:, lookAhead:, bounds:, zoom:, shake:) or .fixed(at: [x, y]): the game camera over the container.",
    ),
    (
        "Physics",
        "world",
        "[number]",
        "Level size [w, h] in points; bounds the camera and the edge walls.",
    ),
    (
        "Physics",
        "timeScale",
        "number",
        "Game time multiplier 0…8: 0.25 is slow motion, 0 stops the loop.",
    ),
    (
        "Physics",
        "tickHz",
        "number",
        "Rate of on fixedTick(dt) on game time. Default 60.",
    ),
    (
        "Physics",
        "layers",
        "[string]",
        "Collision layer names in bit order for .body(layer:, collidesWith:).",
    ),
    (
        "Scene3D",
        "timeScale",
        "number",
        "Game time multiplier 0…8 for physics and on fixedTick.",
    ),
    (
        "Scene3D",
        "tickHz",
        "number",
        "Rate of on fixedTick(dt) on game time. Default 60.",
    ),
    (
        "Scene3D",
        "idleFps",
        "number",
        "Frame rate 1…60 of a quiet scene: while it is set, on tick, on fixedTick, physics, panels and the camera no longer hold the display's full rate, and only input brings it back for 1.5 s. 0 or nil keeps the default cadence. Set it while the document knows nothing is happening.",
    ),
    (
        "Scene3D",
        "layers",
        "[string]",
        "Collision layer names in bit order for .body3d(layer:, collidesWith:).",
    ),
    (
        "body",
        "layer",
        "string | [string]",
        "Collision layer(s) of this body, named in Physics(layers:).",
    ),
    (
        "body",
        "collidesWith",
        "[string]",
        "Layers this body touches and senses; both sides must list each other.",
    ),
    (
        "body",
        "speed",
        "number",
        "Platformer run speed in points per second. Default 220.",
    ),
    (
        "body",
        "acceleration",
        "number",
        "Platformer ground acceleration in points per second squared. Default 2400.",
    ),
    (
        "body",
        "airControl",
        "number",
        "Fraction 0…1 of the acceleration available in the air. Default 0.65.",
    ),
    (
        "body",
        "jumpHeight",
        "number",
        "Platformer jump apex in points; the jump speed follows from gravity. Default 80.",
    ),
    (
        "body",
        "coyote",
        "number",
        "Seconds after walking off a ledge a jump still works. Default 0.1.",
    ),
    (
        "body",
        "buffer",
        "number",
        "Seconds a jump press before landing is remembered. Default 0.12.",
    ),
    (
        "body",
        "slope",
        "number",
        "Steepest walkable slope in degrees. Default 50.",
    ),
    (
        "body",
        "airJumps",
        "int",
        "Extra jumps in the air (2 = triple jump). Default 0.",
    ),
    (
        "body",
        "keys",
        "bool",
        "Read arrows / WASD / space directly. Default true.",
    ),
    (
        "body",
        "snap",
        "number",
        "Points the platformer sticks down to the ground on steps and slopes. Default 8.",
    ),
    (
        "body",
        "fallGravity",
        "number",
        "Gravity multiplier while falling. Default 1.7.",
    ),
    (
        "body",
        "lowJumpGravity",
        "number",
        "Gravity multiplier while rising with jump released (variable jump height). Default 2.6.",
    ),
    (
        "body",
        "maxFall",
        "number",
        "Terminal fall speed in points per second. Default 1200.",
    ),
    (
        "body3d",
        "layer",
        "string | [string]",
        "Collision layer(s) of this body, named in Scene3D(layers:).",
    ),
    (
        "body3d",
        "collidesWith",
        "[string]",
        "Layers this body touches and senses; characters cast only against these.",
    ),
    (
        "Tilemap",
        "scale",
        "number",
        "Points per map pixel. Default 1.",
    ),
    (
        "Tilemap",
        "layer",
        "string",
        "Collision layer of the tile colliders.",
    ),
    (
        "Tilemap",
        "collidesWith",
        "[string]",
        "Layers the tiles collide with.",
    ),
    (
        "Tilemap",
        "friction",
        "number",
        "Friction of the tile colliders. Default 0.6.",
    ),
    (
        "Tilemap",
        "draw",
        "[string]",
        "Map layers to draw. Default all visible layers.",
    ),
    (
        "Tilemap",
        "collide",
        "bool",
        "Build colliders, one-way platforms and triggers. Default true.",
    ),
    (
        "Sprite",
        "clip",
        "string",
        "Clip to play; without it a platformer body picks idle, run, jump or fall.",
    ),
    (
        "Sprite",
        "flip",
        "bool",
        "Mirror horizontally; a platformer sprite follows its facing by default.",
    ),
    (
        "Sprite",
        "speed",
        "number",
        "Playback speed multiplier. Default 1.",
    ),
    ("Sprite", "playing", "bool", "Advance frames. Default true."),
    (
        "Sprite",
        "scale",
        "number",
        "Points per sheet pixel. Default 1.",
    ),
    (
        "follow",
        "smoothing",
        "number",
        "Seconds the camera takes to catch up (time constant); 0 snaps.",
    ),
    (
        "follow",
        "deadZone",
        "[number]",
        "Box around the centre ([w, h] in 2D, [x, y, z] in 3D) the target moves in without moving the camera.",
    ),
    (
        "follow",
        "lookAhead",
        "[number] | number",
        "Leads the camera by velocity × seconds.",
    ),
    (
        "follow",
        "lookAheadSmoothing",
        "number",
        "Time constant of the look-ahead. Default 0.3.",
    ),
    (
        "follow",
        "bounds",
        "[number]",
        "Level rectangle [x, y, w, h] in 2D or [[min], [max]] in 3D the view stays inside.",
    ),
    ("follow", "zoom", "number", "2D zoom 0.1…8. Default 1."),
    (
        "follow",
        "shake",
        "number",
        "Shake amplitude (points in 2D, units in 3D) at full trauma.",
    ),
    (
        "follow",
        "shakeDecay",
        "number",
        "Trauma lost per second. Default 1.6.",
    ),
    (
        "follow",
        "offset",
        "[number]",
        "3D eye offset from the followed node.",
    ),
    (
        "fixed",
        "at",
        "[number]",
        "Point [x, y] the camera centres on.",
    ),
    ("fixed", "zoom", "number", "2D zoom 0.1…8. Default 1."),
    (
        "fixed",
        "shake",
        "number",
        "Shake amplitude in points at full trauma.",
    ),
    (
        "fixed",
        "shakeDecay",
        "number",
        "Trauma lost per second. Default 1.6.",
    ),
    (
        "fixed",
        "bounds",
        "[number]",
        "Level rectangle [x, y, w, h] the view stays inside.",
    ),
];

const COMMON: &[(&str, &str, &str)] = &[
    (
        "pressure",
        "number",
        "Target area or enclosed volume as a multiple of rest size. Default 1.",
    ),
    (
        "compressibility",
        "number",
        "Gas compliance. Larger values allow greater deformation under load.",
    ),
    (
        "minArea",
        "number",
        "Minimum attempted area, expressed as a fraction of the starting area.",
    ),
    (
        "minVolume",
        "number",
        "Minimum attempted volume, expressed as a fraction of the starting volume.",
    ),
    (
        "stiffness",
        "number",
        "Strength of the distance and shape correction, from 0.05 to 1.",
    ),
    (
        "particles",
        "int",
        "Maximum particle count for this body, up to 96.",
    ),
    (
        "tear",
        "number",
        "Tear an edge at this multiple of its rest length. Values at or below 1 disable tearing.",
    ),
    (
        "pinned",
        "bool",
        "Pin the first rope or chain vertex, or both top corners of a cloth.",
    ),
    (
        "material",
        "PhysicsMaterial",
        "Physics preset .rubber, .ice, .wood, .metal or .jelly. Explicit coefficients override it.",
    ),
    (
        "category",
        "int",
        "Unsigned 32-bit collision category. Default 1.",
    ),
    (
        "mask",
        "int",
        "Unsigned 32-bit set of categories this body or field can affect.",
    ),
    (
        "oneWay",
        "bool",
        "Let bodies pass upward through a horizontal static platform.",
    ),
    (
        "breakImpulse",
        "number",
        "Remove this rigid body or joint when its solver impulse reaches the threshold.",
    ),
    ("force", "number", "Maximum motor or drag constraint force."),
    (
        "ratio",
        "number",
        "Lever ratio in the gear angle or pulley cable-length equation.",
    ),
    (
        "pulleyAnchor",
        "[number]",
        "Second pulley guide position in container points.",
    ),
    (
        "fields",
        "[PhysicsField]",
        "Up to 16 gravity, wind, magnet, drag, buoyancy or vortex regions.",
    ),
    (
        "eventPairs",
        "[[int]]",
        "Up to 16 [categoriesA, categoriesB] pairs; contact events (collide, physicsContactBegin, End, Impulse) run only for bodies whose categories match a pair. Empty reports every contact.",
    ),
    (
        "seed",
        "int",
        "Initial seed for repeatable physics effects.",
    ),
    ("drag", "bool", "Allow the pointer to grab this body."),
    ("gravity", "[number]", "World acceleration vector."),
    ("center", "[number]", "Field centre in world coordinates."),
    (
        "size",
        "[number]",
        "Full size of the field's axis-aligned box.",
    ),
    (
        "radius",
        "number",
        "Radius of a round field, or a rounded body shape.",
    ),
    (
        "vector",
        "[number]",
        "Replacement acceleration for gravity, acceleration for wind, or the spin axis of a 3D vortex.",
    ),
    (
        "strength",
        "number",
        "Magnitude or multiplier. A negative magnet strength repels.",
    ),
    (
        "type",
        "BodyKind",
        "Rigid, sensor, breakable or deformable body kind.",
    ),
    (
        "kind",
        "JointKind",
        "The constraint equation that links the bodies.",
    ),
    ("to", "string", "ID of the other physics body."),
    (
        "shape",
        "BodyShape",
        "Shape used by the rigid collision solver.",
    ),
    ("at", "[number]", "Local attachment point on this body."),
    (
        "anchor",
        "[number]",
        "Attachment point on the other body, or a world anchor.",
    ),
    ("axis", "[number]", "Axis of sliding or rotation."),
    ("bounds", "bool", "Enable container edge walls."),
    ("scale", "number", "Points per solver metre."),
    ("paused", "bool", "Pause the physics clock."),
];

const SUMMARIES: &[(&str, &str)] = &[
    (
        "soft",
        "Pressurised particle ring in 2D or closed surface mesh in 3D.",
    ),
    (
        "chain",
        "Linked particles with additional bending constraints.",
    ),
    (
        "rope",
        "Slack length constraint or a simulated strand of linked particles.",
    ),
    (
        "cloth",
        "A tearable grid with structural and diagonal support.",
    ),
    (
        "fluid",
        "A 2D droplet system with local density and cohesion.",
    ),
    ("particles", "A capped collection of repelling 2D grains."),
    ("sensor", "A static trigger volume that reports overlaps."),
    (
        "breakable",
        "A dynamic rigid body destroyed on a sufficiently strong collision.",
    ),
    ("wheel", "A motorised rotating joint for a wheel."),
    (
        "pulley",
        "A fixed weighted sum of cable lengths to the two world guides.",
    ),
    ("gear", "A fixed weighted sum of two body angles."),
    (
        "motor",
        "A powered constraint with limited force or torque.",
    ),
    ("mouse", "A damped spring toward a declarative anchor."),
    ("gravity", "Replaces the gravity vector inside the region."),
    ("wind", "Adds a directional acceleration inside the region."),
    ("magnet", "Attracts or repels bodies radially."),
    ("drag", "Damps velocity inside the region."),
    (
        "buoyancy",
        "Adds acceleration opposite gravity and damps velocity inside the region.",
    ),
    (
        "vortex",
        "Swirls bodies around the centre; a positive strength turns clockwise on screen in 2D.",
    ),
    (
        "platformer",
        "A kinematic character controller: run, jump with coyote time, jump buffer and variable height, slopes, one-way platforms and moving platforms.",
    ),
    (
        "kinematic",
        "Moves at its velocity, unaffected by forces; enters static sensors.",
    ),
];

fn row(table: &'static [(&str, &[&str])], call: &str) -> &'static [&'static str] {
    table
        .iter()
        .find(|(name, _)| *name == call)
        .map_or(&[], |(_, words)| words)
}

pub fn labels(call: &str) -> &'static [&'static str] {
    row(LABELS, call)
}

pub fn kinds(call: &str, label: Option<&str>) -> &'static [&'static str] {
    let has_material = matches!(call, "body" | "body3d") && label == Some("material");
    row(KINDS, if has_material { "material" } else { call })
}

pub fn game_label(call: &str, label: &str) -> bool {
    GAME.iter().any(|row| row.0 == call && row.1 == label)
}

fn info(call: &str, label: &str) -> Option<(&'static str, &'static str)> {
    let game = GAME
        .iter()
        .find(|row| row.0 == call && row.1 == label)
        .map(|row| (row.2, row.3));
    game.or_else(|| {
        let found = COMMON.iter().find(|row| row.0 == label);
        found.map(|row| (row.1, row.2))
    })
}

pub fn parameters(call: &str) -> Vec<Parameter> {
    labels(call)
        .iter()
        .map(|label| {
            let info = info(call, label);
            Parameter {
                ty: info.map(|i| i.0.into()),
                summary: info.map(|i| i.1.into()),
                is_optional: true,
                ..Parameter::new(label)
            }
        })
        .collect()
}

pub fn label(call: &str, label: &str) -> Option<Entry> {
    labels(call).iter().find(|l| **l == label)?;
    let (signature, summary) = match info(call, label) {
        Some((ty, summary)) => (format!("{label}: {ty}"), summary.into()),
        None => (
            format!("{label}:"),
            format!("The {label} option of {call}."),
        ),
    };
    Some(Entry::new(label, "field", "Physics", signature, summary))
}

pub fn kind(call: &str, label: Option<&str>, name: &str) -> Option<Entry> {
    if call == "material" {
        return None;
    }
    kinds(call, label).iter().find(|k| **k == name)?;
    let summary = SUMMARIES.iter().find(|row| row.0 == name).map_or_else(
        || format!("The .{name} option of {call}."),
        |row| row.1.into(),
    );
    Some(Entry::new(
        name,
        "enumCase",
        "Physics",
        format!(".{name}"),
        summary,
    ))
}
