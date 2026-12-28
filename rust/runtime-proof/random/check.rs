use loom_runtime::{
    display::{Effect, GradientShape, Op, Outline, Step},
    model::Frame,
    page::Snapshot,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn ok_f64(v: f64) -> bool {
    v.is_finite()
}

fn ok_f32(v: f32) -> bool {
    v.is_finite()
}

fn ok_frame(f: Frame) -> bool {
    ok_f64(f.x) && ok_f64(f.y) && ok_f64(f.width) && ok_f64(f.height)
}

fn ok_rgba(c: [f64; 4]) -> bool {
    c.into_iter().all(ok_f64)
}

fn ok_op(op: &Op) -> bool {
    match *op {
        Op::Fill { frame, color, radius, .. } => ok_frame(frame) && ok_rgba(color) && ok_f64(radius),
        Op::Corners { frame, color } => ok_frame(frame) && ok_rgba(color),
        Op::Stroke { frame, color, width, radius } => {
            ok_frame(frame) && ok_rgba(color) && ok_f64(width) && ok_f64(radius)
        }
        Op::Text { frame, color, .. } => ok_frame(frame) && ok_rgba(color),
        Op::Picture { frame, radius } => ok_frame(frame) && ok_f64(radius),
        Op::Vector { frame, color, tint, .. } => {
            ok_frame(frame) && ok_rgba(color) && tint.is_none_or(ok_rgba)
        }
    }
}

pub fn check_snapshot(snapshot: &Snapshot<'_, '_>) -> Result<(), String> {
    let layout = snapshot.layout;
    let session = snapshot.session;
    let instances = session.instances();
    for (index, instance) in instances.iter().enumerate() {
        let Some(e) = layout.element(index) else {
            return Err(format!("missing layout element for instance {index}"));
        };
        let node = layout.layout.n(e);
        if !ok_frame(node.frame) {
            return Err(format!(
                "non-finite layout frame {:?} on element {e} ({:?})",
                node.frame, node.kind
            ));
        }
        if node.kind as u8 != instance.kind {
            return Err(format!(
                "layout kind {:?} disagrees with instance kind {} at {index}",
                node.kind, instance.kind
            ));
        }
        let offset = layout.layout.offset(e);
        let content = layout.layout.content(e);
        if !ok_f64(offset.x)
            || !ok_f64(offset.y)
            || !ok_f64(content.width)
            || !ok_f64(content.height)
        {
            return Err(format!(
                "non-finite scroll offset/content ({:?}, {:?}) on element {e}",
                offset, content
            ));
        }
    }

    let display = snapshot.display;
    if !display.is_complete() {
        return Err("display overflowed / incomplete".into());
    }
    for (i, layer) in display.layers.iter().enumerate() {
        if !ok_frame(layer.frame) || !ok_frame(layer.clip) || !ok_f64(layer.opacity) {
            return Err(format!(
                "non-finite DisplayLayer[{i}] frame={:?} clip={:?} opacity={}",
                layer.frame, layer.clip, layer.opacity
            ));
        }
    }
    for (i, op) in display.ops.iter().enumerate() {
        if !ok_op(op) {
            return Err(format!("non-finite Display Op[{i}] {op:?}"));
        }
    }
    if let Some(scene) = display.drawing() {
        if let Some(wake) = scene.next_wake()
            && (!ok_f64(wake) || wake < 0.0)
        {
            return Err(format!("invalid scene wake {wake}"));
        }
        for (i, cmd) in scene.commands.iter().enumerate() {
            let ok = match cmd.step {
                Step::Shadow { shell, offset, radius, color } => {
                    ok_frame(shell.frame)
                        && shell.radii.into_iter().all(ok_f64)
                        && offset.into_iter().all(ok_f64)
                        && ok_f64(radius)
                        && ok_rgba(color)
                }
                Step::Fill { shell, color } => {
                    ok_frame(shell.frame) && shell.radii.into_iter().all(ok_f64) && ok_rgba(color)
                }
                Step::Shade { shell, .. } => {
                    ok_frame(shell.frame) && shell.radii.into_iter().all(ok_f64)
                }
                Step::Border { shell, stroke } => {
                    ok_frame(shell.frame)
                        && shell.radii.into_iter().all(ok_f64)
                        && ok_f64(stroke.width)
                        && ok_rgba(stroke.color)
                        && ok_f64(stroke.phase)
                        && stroke.trim.is_none_or(|t| t.into_iter().all(ok_f64))
                }
                Step::Path { frame, fill, stroke, .. } => {
                    ok_frame(frame)
                        && fill.is_none_or(ok_rgba)
                        && stroke.is_none_or(|s| {
                            ok_f64(s.width)
                                && ok_rgba(s.color)
                                && ok_f64(s.phase)
                                && s.trim.is_none_or(|t| t.into_iter().all(ok_f64))
                        })
                }
                Step::Backdrop { shell, filter } => {
                    ok_frame(shell.frame)
                        && shell.radii.into_iter().all(ok_f64)
                        && ok_f64(filter.blur)
                        && ok_f64(filter.saturation)
                        && ok_f64(filter.brightness)
                        && ok_rgba(filter.tone)
                        && ok_rgba(filter.darken)
                        && ok_rgba(filter.tint)
                        && filter.covered(shell, false).is_none_or(|(_, color)| ok_rgba(color))
                        && filter.fade().is_none_or(|f| !f.edge.is_nan() && f.edge > 0.0)
                }
                Step::Shader { shell, .. } => {
                    ok_frame(shell.frame) && shell.radii.into_iter().all(ok_f64)
                }
                Step::Pixels { shell, frame, .. } | Step::Pattern { shell, frame, .. } => {
                    ok_frame(shell.frame) && shell.radii.into_iter().all(ok_f64) && ok_frame(frame)
                }
                Step::Content(op) => ok_op(&op),
                Step::Spark { spot, scale, side, tint, color, .. } => {
                    spot.into_iter().all(ok_f64)
                        && ok_f64(scale)
                        && ok_f64(side)
                        && tint.is_none_or(ok_rgba)
                        && ok_rgba(color)
                }
                Step::Dust { frame, opacity, .. } => ok_frame(frame) && ok_f64(opacity),
                Step::Letters { frame, color, .. } => ok_frame(frame) && ok_rgba(color),
                Step::Control { frame, .. } | Step::RowLabel { frame, .. } => ok_frame(frame),
                Step::Group { effect, .. } => match effect {
                    Effect::Transform(a) => {
                        [a.a, a.b, a.c, a.d, a.tx, a.ty].into_iter().all(ok_f64)
                    }
                    Effect::Replica { transform: a, opacity } => {
                        [a.a, a.b, a.c, a.d, a.tx, a.ty].into_iter().all(ok_f64) && ok_f64(opacity)
                    }
                    Effect::Project { anchor, .. } => anchor.into_iter().all(ok_f64),
                    Effect::AlphaFilter(_) | Effect::Mix(_) => true,
                    Effect::Replicate { copies, frame } => {
                        ok_frame(frame)
                            && copies.offset.into_iter().all(ok_f64)
                            && ok_f64(copies.rotation)
                            && ok_f64(copies.scale)
                            && ok_f64(copies.delay)
                            && ok_f64(copies.opacity_step)
                    }
                    Effect::Composite(frame) | Effect::Capture(frame) => ok_frame(frame),
                    Effect::Opacity(v) | Effect::Blur(v) => ok_f64(v),
                    Effect::Shader { shell, .. } | Effect::Clip(shell) | Effect::Viewport(shell) => {
                        ok_frame(shell.frame) && shell.radii.into_iter().all(ok_f64)
                    }
                    Effect::Shadow { offset, radius, color } => {
                        offset.into_iter().all(ok_f64) && ok_f64(radius) && ok_rgba(color)
                    }
                    Effect::Mask { bounds, .. } => ok_frame(bounds),
                    Effect::TextReveal { frame, reveal } => {
                        ok_frame(frame)
                            && ok_f64(reveal.from)
                            && ok_f64(reveal.to)
                            && ok_f64(reveal.progress)
                    }
                },
            };
            if !ok {
                return Err(format!("non-finite Scene Command[{i}] {:?}", cmd.step));
            }
        }
        for (i, m) in scene.matrices.iter().enumerate() {
            if !m.0.iter().copied().all(ok_f64) {
                return Err(format!("non-finite Scene matrix[{i}] {:?}", m.0));
            }
        }
        for (i, g) in scene.gradients.iter().enumerate() {
            let ok = match g.shape {
                GradientShape::Linear { angle } => ok_f64(angle),
                GradientShape::Radial { center, radius } => {
                    center.into_iter().all(ok_f64) && radius.into_iter().all(ok_f64)
                }
                GradientShape::Conic { center, angle } => {
                    center.into_iter().all(ok_f64) && ok_f64(angle)
                }
            };
            if !ok {
                return Err(format!("non-finite Scene gradient[{i}] {:?}", g.shape));
            }
        }
        for (i, (pos, color)) in scene.stops.iter().enumerate() {
            if !ok_f64(*pos) || !ok_rgba(*color) {
                return Err(format!("non-finite Scene stop[{i}] {pos} {color:?}"));
            }
        }
        for (i, d) in scene.dashes.iter().enumerate() {
            if !ok_f64(*d) {
                return Err(format!("non-finite Scene dash[{i}] {d}"));
            }
        }
        for (i, s) in scene.specks.iter().enumerate() {
            if ![s.x, s.y, s.side, s.alpha].into_iter().all(ok_f64) {
                return Err(format!("non-finite Scene speck[{i}] {s:?}"));
            }
        }
        for i in 0..scene.paths.len() {
            if let Some(Outline::Drawn { points, .. }) = scene.outline(i as u32) {
                for (j, p) in points.iter().enumerate() {
                    if !ok_f64(p[0]) || !ok_f64(p[1]) {
                        return Err(format!("non-finite Scene path[{i}].point[{j}] {p:?}"));
                    }
                }
            }
        }
        for (idx, inst) in instances.iter().enumerate() {
            if let Some(w) = scene.wave(idx as u32) {
                let colors_ok = w.colors.into_iter().all(ok_rgba);
                let crests_ok = w.crests.iter().all(|c| {
                    c.range.into_iter().all(ok_f64)
                        && ok_f64(c.opacity)
                        && c.arcs.iter().all(|a| {
                            a.start.into_iter().all(ok_f64)
                                && a.end.into_iter().all(ok_f64)
                                && a.out.into_iter().all(ok_f64)
                                && a.into.into_iter().all(ok_f64)
                        })
                });
                if !colors_ok || !ok_f64(w.rest) || !ok_f64(w.edge) || !crests_ok {
                    return Err(format!("non-finite Scene wave[{idx}]"));
                }
            }
            if let Some(pose) = scene.checkmark_pose(inst.identity)
                && !pose.into_iter().all(ok_f64)
            {
                return Err(format!("non-finite Scene checkmark_pose[{idx}] {pose:?}"));
            }
        }
        for (i, f) in scene.filters.iter().enumerate() {
            if !ok_f64(f.radius)
                || !ok_f64(f.blur)
                || !ok_rgba(f.tint)
                || !ok_frame(f.frame)
                || f.threshold.is_some_and(|t| !t.into_iter().all(ok_f64))
            {
                return Err(format!("non-finite Scene filter[{i}] {f:?}"));
            }
        }
        for (i, s) in scene.shaders.iter().enumerate() {
            let args_ok = s.arguments.iter().flatten().copied().all(ok_f32);
            let blurs_ok = s.blurs.iter().all(|b| {
                b.radius.into_iter().all(ok_f32)
                    && b.scale.into_iter().all(ok_f32)
                    && b.within.into_iter().all(ok_f32)
            });
            let starts_ok = s.starts.iter().copied().all(ok_f32);
            if !ok_f32(s.seconds) || !args_ok || !blurs_ok || !starts_ok {
                return Err(format!("non-finite Scene shader[{i}] {}", s.name));
            }
        }
        for (i, (_, band)) in scene.mask_bands.iter().enumerate() {
            if ![band.center, band.reach, band.middle, band.rest]
                .into_iter()
                .all(ok_f64)
            {
                return Err(format!("non-finite Scene mask_band[{i}] {band:?}"));
            }
        }
        for (i, sample) in scene.exits.samples.iter().enumerate() {
            if !ok_frame(sample.frame)
                || !ok_f64(sample.time)
                || !ok_f64(sample.pose.opacity)
                || !ok_f64(sample.pose.scale)
                || !ok_f64(sample.pose.offset.x)
                || !ok_f64(sample.pose.offset.y)
                || !ok_f64(sample.pose.blur_radius)
                || sample.zoom.is_some_and(|(z, p)| !ok_f64(z) || !p.into_iter().all(ok_f64))
            {
                return Err(format!("non-finite ExitSample[{i}]"));
            }
        }
    }
    for (i, node) in snapshot.access.iter().enumerate() {
        if let Some(n) = node.number
            && !ok_f64(n)
        {
            return Err(format!("non-finite AccessNode[{i}].number {n}"));
        }
    }
    Ok(())
}

fn hash_f64(h: &mut DefaultHasher, v: f64) {
    v.to_bits().hash(h);
}

fn hash_frame(h: &mut DefaultHasher, f: Frame) {
    hash_f64(h, f.x);
    hash_f64(h, f.y);
    hash_f64(h, f.width);
    hash_f64(h, f.height);
}

pub fn visual_fingerprint(snapshot: &Snapshot<'_, '_>) -> u64 {
    let mut h = DefaultHasher::new();
    let layout = snapshot.layout;
    let count = snapshot.session.instances().len();
    count.hash(&mut h);
    for i in 0..count {
        if let Some(e) = layout.element(i) {
            let n = layout.layout.n(e);
            (n.kind as u8).hash(&mut h);
            hash_frame(&mut h, n.frame);
            let off = layout.layout.offset(e);
            hash_f64(&mut h, off.x);
            hash_f64(&mut h, off.y);
        }
    }
    let display = snapshot.display;
    display.layers.len().hash(&mut h);
    for l in &display.layers {
        hash_frame(&mut h, l.frame);
        hash_frame(&mut h, l.clip);
        hash_f64(&mut h, l.opacity);
        l.ops.hash(&mut h);
    }
    display.ops.len().hash(&mut h);
    for op in &display.ops {
        format!("{op:?}").hash(&mut h);
    }
    if let Some(scene) = display.drawing() {
        scene.commands.len().hash(&mut h);
        for c in &scene.commands {
            format!("{:?}", c.step).hash(&mut h);
        }
        scene.matrices.len().hash(&mut h);
        for m in &scene.matrices {
            for v in m.0 {
                hash_f64(&mut h, v);
            }
        }
        scene.stops.len().hash(&mut h);
        for &(p, rgba) in &scene.stops {
            hash_f64(&mut h, p);
            for c in rgba {
                hash_f64(&mut h, c);
            }
        }
        scene.shaders.len().hash(&mut h);
        for s in &scene.shaders {
            s.name.hash(&mut h);
            s.seconds.to_bits().hash(&mut h);
            s.moving.hash(&mut h);
            for slot in s.arguments {
                for v in slot {
                    v.to_bits().hash(&mut h);
                }
            }
        }
        scene.exits.samples.len().hash(&mut h);
        for sample in &scene.exits.samples {
            hash_frame(&mut h, sample.frame);
            hash_f64(&mut h, sample.pose.opacity);
            hash_f64(&mut h, sample.pose.scale);
            hash_f64(&mut h, sample.pose.offset.x);
            hash_f64(&mut h, sample.pose.offset.y);
            hash_f64(&mut h, sample.pose.blur_radius);
        }
        scene.masks.len().hash(&mut h);
        for m in &scene.masks {
            if let Some(band) = m.at(200.0, snapshot.seconds) {
                hash_f64(&mut h, band.center);
                hash_f64(&mut h, band.reach);
                hash_f64(&mut h, band.middle);
                hash_f64(&mut h, band.rest);
            }
        }
        scene.swaps().len().hash(&mut h);
        for swap in scene.swaps() {
            format!("{swap:?}").hash(&mut h);
        }
        scene.paths.len().hash(&mut h);
        for i in 0..scene.paths.len() {
            if let Some(outline) = scene.outline(i as u32) {
                match outline {
                    Outline::Text(text) => {
                        0u8.hash(&mut h);
                        text.hash(&mut h);
                    }
                    Outline::Drawn { verbs, points, whole } => {
                        1u8.hash(&mut h);
                        verbs.hash(&mut h);
                        whole.hash(&mut h);
                        for p in points {
                            hash_f64(&mut h, p[0]);
                            hash_f64(&mut h, p[1]);
                        }
                    }
                }
            }
        }
        scene.gradients.len().hash(&mut h);
        for g in &scene.gradients {
            match g.shape {
                GradientShape::Linear { angle } => {
                    0u8.hash(&mut h);
                    hash_f64(&mut h, angle);
                }
                GradientShape::Radial { center, radius } => {
                    1u8.hash(&mut h);
                    hash_f64(&mut h, center[0]);
                    hash_f64(&mut h, center[1]);
                    hash_f64(&mut h, radius[0]);
                    hash_f64(&mut h, radius[1]);
                }
                GradientShape::Conic { center, angle } => {
                    2u8.hash(&mut h);
                    hash_f64(&mut h, center[0]);
                    hash_f64(&mut h, center[1]);
                    hash_f64(&mut h, angle);
                }
            }
        }
        scene.dashes.len().hash(&mut h);
        for &d in &scene.dashes {
            hash_f64(&mut h, d);
        }
        scene.specks.len().hash(&mut h);
        for s in &scene.specks {
            hash_f64(&mut h, s.x);
            hash_f64(&mut h, s.y);
            hash_f64(&mut h, s.side);
            hash_f64(&mut h, s.alpha);
        }
        scene.filters.len().hash(&mut h);
        for f in &scene.filters {
            hash_f64(&mut h, f.radius);
            hash_f64(&mut h, f.blur);
            hash_frame(&mut h, f.frame);
            for c in f.tint {
                hash_f64(&mut h, c);
            }
        }
        for (idx, inst) in snapshot.session.instances().iter().enumerate() {
            if let Some(w) = scene.wave(idx as u32) {
                idx.hash(&mut h);
                hash_f64(&mut h, w.rest);
                hash_f64(&mut h, w.edge);
                w.disc.hash(&mut h);
                for color in w.colors {
                    for c in color {
                        hash_f64(&mut h, c);
                    }
                }
                w.crests.len().hash(&mut h);
                for c in &w.crests {
                    hash_f64(&mut h, c.range[0]);
                    hash_f64(&mut h, c.range[1]);
                    hash_f64(&mut h, c.opacity);
                    for a in &c.arcs {
                        for p in [a.start, a.end, a.out, a.into] {
                            hash_f64(&mut h, p[0]);
                            hash_f64(&mut h, p[1]);
                        }
                    }
                }
            }
            if let Some(pose) = scene.checkmark_pose(inst.identity) {
                idx.hash(&mut h);
                hash_f64(&mut h, pose[0]);
                hash_f64(&mut h, pose[1]);
            }
            if let Some(active) = layout.active_field(idx as u32)
                && active.key_window
                && active.edit.selection().is_empty()
                && display.layers.iter().any(|l| {
                    l.instance == idx as u32
                        && l.frame.width > 0.0
                        && l.frame.height > 0.0
                        && l.clip.width > 0.0
                        && l.clip.height > 0.0
                        && l.opacity > 0.0
                })
            {
                idx.hash(&mut h);
                ((snapshot.seconds * 2.0).floor() as i64).hash(&mut h);
            }
        }
    }
    h.finish()
}

pub fn moves_on_reason(snapshot: &Snapshot<'_, '_>) -> String {
    let mut parts = Vec::new();
    let l = snapshot.layout;
    if l.is_moving() {
        parts.push("scroll_moving");
    }
    if l.awaits_rows() {
        parts.push("awaits_rows");
    }
    if l.has_entrances() {
        parts.push("has_entrances");
    }
    if l.asks_for_more() {
        parts.push("asks_for_more");
    }
    if let Some(scene) = snapshot.display.drawing()
        && let Some(wake) = scene.next_wake()
    {
        parts.push("scene_wake");
        let mut detail = format!("{} (wake={wake:.4} cmds={} layers={}", parts.join("+"), scene.commands.len(), snapshot.display.layers.len());
        let mut movers = Vec::new();
        for i in 0..snapshot.session.instances().len() {
            if let Some(e) = l.element(i) && l.moves(e) {
                let n = l.layout.n(e);
                let orig = l.element_origin(e);
                movers.push(format!("{e}:{:?}@({:.0},{:.0})({:.0},{:.0},{:.0}x{:.0})", n.kind, orig[0], orig[1], n.frame.x, n.frame.y, n.frame.width, n.frame.height));
                if movers.len() >= 4 {
                    break;
                }
            }
        }
        if !movers.is_empty() {
            detail.push_str(&format!(" movers=[{}]", movers.join(",")));
        }
        let sh: Vec<String> = scene.shaders.iter().filter(|s| s.moving).take(3).map(|s| format!("{}({:.2})", s.name, s.seconds)).collect();
        if !sh.is_empty() {
            detail.push_str(&format!(" shaders=[{}]", sh.join(",")));
        }
        if movers.is_empty() && sh.is_empty() {
            let cs: Vec<String> = scene.commands.iter().take(6).map(|c| format!("{:?}", c.step)).collect();
            detail.push_str(&format!(" masks={} bands={} cmds=[{}]", scene.masks.len(), scene.mask_bands.len(), cs.join("; ")));
        }
        detail.push(')');
        return detail;
    }
    if parts.is_empty() && snapshot.moves_on {
        parts.push("content_or_slides_moving");
    }
    parts.join("+")
}
