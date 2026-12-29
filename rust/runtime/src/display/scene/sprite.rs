use super::game_art::{image, integer, pictures, record};
use super::{Affine, Effect, FRAME, Frame, Grid, Op, Pen, Step};
use crate::display::effects::Fields;
use crate::model::Value;
use loom_game::{self as game, SpriteAnimator, SpriteClip, SpriteSheet};
use loom_scene_2d::Pixels;
use std::sync::Arc;

#[derive(Clone)]
struct Play {
    name: String,
    clip: String,
    restart: bool,
}

#[derive(Clone, Default)]
pub(super) struct Plays {
    pending: Option<Arc<std::sync::Mutex<Vec<Play>>>>,
    current: Vec<Play>,
}

impl Plays {
    pub(super) fn begin(&mut self) {
        self.current.clear();
        if let Some(pending) = self.pending.as_ref()
            && let Ok(mut pending) = pending.lock()
        {
            std::mem::swap(&mut self.current, &mut pending);
        }
    }

    pub(super) fn play(&self, args: &[Value], values: crate::values::Values<'_>) -> bool {
        let [Value::String(id), Value::String(clip), extra @ ..] = args else {
            return false;
        };
        let (Ok(name), Ok(clip)) = (values.string(*id), values.string(*clip)) else {
            return false;
        };
        let Some(pending) = &self.pending else {
            return false;
        };
        let Ok(mut pending) = pending.lock() else {
            return false;
        };
        if pending.len() >= 256 || name.len() > 4096 || clip.len() > 4096 {
            return false;
        }
        let restart = extra
            .first()
            .is_some_and(|&r| values.truth(r).unwrap_or(false));
        pending.push(Play {
            name: name.to_owned(),
            clip: clip.to_owned(),
            restart,
        });
        true
    }
}

#[derive(Debug, PartialEq)]
enum Atlas {
    Embedded(Arc<Pixels>),
    Image(Arc<str>),
}

#[derive(Debug, PartialEq)]
pub(in crate::display) struct Sprite {
    name: String,
    atlas: Atlas,
    sheet: SpriteSheet,
    clip: i64,
    automatic: bool,
    flip: Option<bool>,
    speed: f32,
}

fn clip(fields: &Fields<'_>, item: Value) -> Option<SpriteClip> {
    let v = fields.values;
    let Value::List(range) = item else {
        return None;
    };
    let [
        Value::String(name),
        Value::List(frames),
        fps,
        repeats,
        Value::String(next),
        Value::List(events),
        rest @ ..,
    ] = v.list(range).ok()?
    else {
        return None;
    };
    let frames = v.list(*frames).ok()?;
    if frames.is_empty() || frames.len() > game::MAX_FRAMES_PER_CLIP {
        return None;
    }
    let frames = frames
        .iter()
        .map(|&item| i32::try_from(v.integer(item)?).ok())
        .collect::<Option<Vec<_>>>()?;
    let mut clip = SpriteClip::new(v.string(*name).ok()?, &frames, v.double(*fps)? as f32);
    let events = v.list(*events).ok()?;
    if events.len() > game::MAX_EVENTS_PER_CLIP {
        return None;
    }
    for &event in events {
        let Value::List(pair) = event else {
            return None;
        };
        let [Value::Int(frame), Value::String(id)] = v.list(pair).ok()? else {
            return None;
        };
        let frame = i32::try_from(*frame).ok()?;
        if frame < 0 || frame as usize >= frames.len() {
            return None;
        }
        clip.events.push(game::SpriteEvent {
            frame,
            name: v.string(*id).ok()?.to_owned(),
        });
    }
    clip.repeats = v.truth(*repeats).ok()?;
    let next = v.string(*next).ok()?;
    if !next.is_empty() {
        clip.next = Some(next.to_owned())
    }
    if let [Value::List(holds)] = rest {
        let holds = v.list(*holds).ok()?;
        if holds.len() != frames.len() {
            return None;
        }
        let durations = holds
            .iter()
            .map(|&v| fields.values.double(v))
            .collect::<Option<Vec<_>>>()?;
        clip = clip.with_holds(&durations);
    }
    Some(clip)
}

impl Sprite {
    pub(in crate::display) fn read(f: &Fields<'_>, name: &str) -> Option<Self> {
        if f.input("kind").ok()?.text()? != "sprite" {
            return None;
        }
        let fields = record(f, f.find("sheet").ok()??);
        let clips = fields.list("clips").ok()??;
        if clips.len() > game::MAX_CLIPS {
            return None;
        }
        let clips = clips
            .iter()
            .map(|&item| clip(&fields, item))
            .collect::<Option<Vec<_>>>()?;
        let mut sheet = SpriteSheet::new(
            fields.input("image").ok()?.text()?,
            [integer(&fields, "fw")?, integer(&fields, "fh")?],
            integer(&fields, "cols")?,
            clips,
        );
        sheet.margin = integer(&fields, "margin")?;
        sheet.spacing = integer(&fields, "spacing")?;
        let clip_field = f.input("clip").ok()?;
        let clip_name = clip_field.text();
        let automatic = clip_name.is_none();
        let clip = clip_name
            .and_then(|name| sheet.clip_index(name))
            .unwrap_or(0) as i64;
        let flip = match f.find("flip").ok()? {
            None | Some(Value::Null) => None,
            Some(v) => Some(f.values.truth(v).ok()?),
        };
        let playing = f
            .find("playing")
            .ok()?
            .is_none_or(|v| f.values.truth(v).unwrap_or(false));
        let speed = if playing {
            f.input("speed")
                .ok()?
                .double()
                .filter(|s| s.is_finite())
                .unwrap_or(1.)
                .clamp(0., 16.) as f32
        } else {
            0.
        };
        let atlas = match fields.find("pixels").ok()? {
            Some(Value::Null) | None if !sheet.image.is_empty() => Atlas::Image(sheet.image.as_str().into()),
            _ => Atlas::Embedded(image(&fields)?.into()),
        };
        Some(Self {
            name: name.to_owned(),
            atlas,
            sheet,
            clip,
            automatic,
            flip,
            speed,
        })
    }

    pub(super) fn draw(
        &self,
        frame: Frame,
        grid: Grid,
        id: super::InstanceId,
        now: Option<f64>,
        pen: &mut Pen<'_>,
    ) {
        let motion = pen.into.simulations.lock().ok().and_then(|s| s.sprite_motion(id));
        let now = motion.map(|(time, _, _)| time).or(now);
        let flip = self
            .flip
            .unwrap_or_else(|| motion.is_some_and(|(_, _, left)| left));
        let track = pen
            .into
            .sprites
            .entry(id)
            .or_insert_with(|| Track::new(self.clip));
        track.drawn = true;
        if track.clip != self.clip || now < track.time {
            track.animator = SpriteAnimator::new(self.clip);
            track.clip = self.clip;
            track.time = None;
        }
        let plays = &mut pen.into.game.clips;
        if !self.name.is_empty() {
            plays.pending.get_or_insert_with(Default::default);
            for play in &plays.current {
                if self.name == play.name
                    && let Some(clip) = self.sheet.clip_index(&play.clip)
                {
                    let clip = clip as i64;
                    if play.restart || track.animator.clip() != clip {
                        track.animator.play(clip, play.restart);
                        track.time = None;
                    }
                }
            }
        }
        if track.time.is_some() && track.animator.speed == 0. && self.speed > 0. {
            track.time = now;
        }
        track.animator.speed = self.speed;
        let prior_notes = pen.into.sprite_notes.len();
        let notes = std::cell::RefCell::new(&mut pen.into.sprite_notes);
        let notify = |index: i64, event: Option<&str>| {
            let Some(clip) = self.sheet.clips.get(index as usize) else {
                return;
            };
            let mut notes = notes.borrow_mut();
            if notes.len() < 16 {
                notes.push(Note {
                    instance: pen.instance,
                    id,
                    clip: clip.name.clone(),
                    name: self.name.clone(),
                    event: event.map(str::to_owned),
                });
            }
        };
        if track.time.is_none() && now.is_some() {
            track
                .animator
                .start(&self.sheet, |i, name| notify(i, Some(name)));
        }
        if let (Some(previous), Some(now)) = (track.time, now)
            && now > previous
        {
            if self.automatic
                && let Some((_, mode, _)) = motion
                && loom_scene_2d::follow_body_clip(
                    &mut track.animator,
                    &self.sheet,
                    self.sheet.clip_index(mode),
                )
            {
                track
                    .animator
                    .start(&self.sheet, |i, name| notify(i, Some(name)));
            }
            track.animator.advance(
                (now - previous).min(0.25),
                &self.sheet,
                |i, name| notify(i, Some(name)),
                |i| notify(i, None),
            );
        }
        track.time = now;
        let playing = !track.animator.finished()
            && self.sheet.clips.get(track.animator.clip() as usize).is_some_and(SpriteClip::is_animated);
        if now.is_some() && self.speed > 0. && (playing || pen.into.sprite_notes.len() > prior_notes) {
            pen.into.wake = Some(pen.into.wake.map_or(FRAME, |w| w.min(FRAME)));
        }
        let source = self.sheet.source_rect(track.animator.frame(&self.sheet));
        match &self.atlas {
            Atlas::Embedded(pixels) => pictures::sprite(frame, grid.density(), pen, id, pixels, source, flip),
            Atlas::Image(name) if source.width > 0 && source.height > 0 => {
                let part = Frame { x: source.x as f64, y: source.y as f64, width: source.width as f64, height: source.height as f64 };
                pen.into.breaks += 1;
                pen.into.sprite_images.insert(pen.element, (name.clone(), part));
                let level = pen.level();
                if flip {
                    pen.open(Effect::Transform(Affine::scaled(-1., 1.).then(Affine::moved(2. * frame.x + frame.width, 0.))));
                }
                pen.put(Step::Content(Op::Picture { frame, radius: 0. }));
                pen.close(level);
            }
            Atlas::Image(_) => (),
        }
    }
}

pub(super) struct Track {
    pub drawn: bool,
    time: Option<f64>,
    clip: i64,
    animator: SpriteAnimator,
}
impl Track {
    fn new(clip: i64) -> Self {
        Self {
            drawn: false,
            time: None,
            clip,
            animator: SpriteAnimator::new(clip),
        }
    }
}

pub(crate) struct Note {
    pub instance: u32,
    pub id: super::InstanceId,
    pub clip: String,
    pub name: String,
    pub event: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{display::Scene, identity::InstanceId};

    fn sprite() -> Sprite {
        let mut clip = SpriteClip::new("slide", &[0, 1], 10.);
        clip.repeats = false;
        clip.events.push(game::SpriteEvent {
            frame: 0,
            name: "begin".into(),
        });
        Sprite {
            name: "tile".into(),
            atlas: Atlas::Embedded(Pixels::new(
                [4, 1],
                vec![9, 8, 7, 255, 6, 5, 4, 255, 3, 2, 1, 255, 11, 12, 13, 255],
            )
            .unwrap().into()),
            sheet: SpriteSheet::new("art", [2, 1], 2, vec![clip]),
            clip: 0,
            automatic: false,
            flip: Some(true),
            speed: 1.,
        }
    }
    fn draw(sprite: &Sprite, scene: &mut Scene, id: u64, time: f64) {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 2.,
            height: 1.,
        };
        let mut pen = Pen {
            unseen: false,
            element: 0,
            instance: 1,
            into: scene,
        };
        sprite.draw(frame, Grid::default(), InstanceId(id), Some(time), &mut pen);
    }

    #[test]
    fn named_sheets_request_the_current_region_and_flip_at_the_sprite() {
        let mut sprite = sprite();
        sprite.atlas = Atlas::Image("tiles".into());
        let mut scene = Scene::default();
        draw(&sprite, &mut scene, 2, 0.);
        let (name, part) = &scene.sprite_images[&0];
        assert_eq!(&**name, "tiles");
        assert_eq!((part.x, part.width), (0., 2.));
        assert!(matches!(scene.commands[0].step, Step::Group { effect: Effect::Transform(_), .. }));
        assert!(matches!(scene.commands[1].step, Step::Content(Op::Picture { .. })));
        draw(&sprite, &mut scene, 2, 0.11);
        assert_eq!(scene.sprite_images[&0].1.x, 2.);
        assert!(scene.pixels.is_empty());
    }

    #[test]
    fn sprite_frames_flip_within_the_clip_and_fire_once() {
        let sprite = sprite();
        let mut scene = Scene::default();
        draw(&sprite, &mut scene, 2, 0.);
        assert_eq!(scene.pixels[0].bgra, [4, 5, 6, 255, 7, 8, 9, 255]);
        assert_eq!(scene.sprite_notes.len(), 1);
        let note = &scene.sprite_notes[0];
        assert_eq!(note.event.as_deref(), Some("begin"));
        assert_eq!(note.name, "tile");
        assert_eq!(note.clip, "slide");
        draw(&sprite, &mut scene, 2, 0.);
        draw(&sprite, &mut scene, 2, 0.11);
        assert_eq!(scene.pixels[2].bgra, [13, 12, 11, 255, 1, 2, 3, 255]);
        assert_eq!(scene.sprite_notes.len(), 1);
        draw(&sprite, &mut scene, 2, 0.22);
        draw(&sprite, &mut scene, 2, 0.35);
        assert_eq!(scene.sprite_notes.len(), 2);
        assert_eq!(scene.sprite_notes[1].event, None);
    }

    #[test]
    fn the_physics_event_limit_applies_to_sprite_notes() {
        let sprite = sprite();
        let mut scene = Scene::default();
        for id in 1..=17 {
            draw(&sprite, &mut scene, id, 0.);
        }
        assert_eq!(scene.sprite_notes.len(), 16);
    }
}
