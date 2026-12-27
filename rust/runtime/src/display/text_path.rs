use super::{Stage, effects::Fields};
use crate::{hashing::Map, layout::page::PageLayout, values::Result};
use loom_vectors::{geometry::Rect, text_path::{Place, RoundedPath}};

const FAR: f64 = 1e6;

#[derive(Clone, Debug, PartialEq)]
pub struct TextPath {
    pub rect: Option<[f64; 4]>,
    pub radius: f64,
    pub offset: f64,
    pub speed: f64,
    pub inset: f64,
    pub is_centered: bool,
    pub copies: usize,
    pub tracking: f64,
}

impl TextPath {
    pub(super) fn read(fields: &Fields<'_>) -> Result<Self> {
        let known = |name| Ok(fields.input(name)?.double().filter(|v| v.is_finite()));
        let number = |name| known(name).map(|v| v.unwrap_or(0.));
        let rect = match fields.list("rect")? {
            Some(&[x, y, w, h]) => {
                let side = |value| fields.values.double(value).filter(|v| v.abs() <= FAR);
                match (side(x), side(y), side(w), side(h)) {
                    (Some(x), Some(y), Some(w), Some(h)) if w > 0. && h > 0. => Some([x, y, w, h]),
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(Self {
            rect,
            radius: number("radius")?.max(0.),
            offset: number("offset")?,
            speed: number("speed")?.clamp(0., 10_000.),
            inset: number("inset")?,
            is_centered: fields.input("anchor")?.text() == Some("center"),
            copies: known("repeat")?.unwrap_or(1.).clamp(1., 8.) as usize,
            tracking: number("tracking")?.clamp(-1000., 1000.),
        })
    }

    pub fn places(&self, size: [f64; 2], travelled: f64) -> impl Fn(f64, usize) -> Place + '_ {
        let [x, y, width, height] = self.rect.unwrap_or([0., 0., size[0], size[1]]);
        let path = RoundedPath::new(&Rect { x, y, width, height }, self.radius);
        let spacing = path.length() / self.copies as f64;
        move |distance, copy| path.place(distance + self.offset + travelled + copy as f64 * spacing, self.inset)
    }
}

struct Track {
    path: TextPath,
    last: Option<f64>,
    travelled: f64,
}

#[derive(Default)]
pub(crate) struct TextPaths {
    tracks: Map<u32, Track>,
    pub(super) moving: bool,
}

impl TextPaths {
    pub(crate) fn update(&mut self, element: u32, path: Option<&TextPath>) {
        let Some(path) = path else {
            if !self.tracks.is_empty() {
                self.tracks.remove(&element);
            }
            return;
        };
        if self.tracks.get(&element).is_none_or(|track| track.path != *path) {
            self.tracks.insert(element, Track { path: path.clone(), last: None, travelled: 0. });
        }
    }

    pub(super) fn move_on(&mut self, by: f64, moves: impl Fn(u32) -> bool) {
        for (&e, track) in &mut self.tracks {
            if let Some(last) = track.last.as_mut().filter(|_| moves(e)) {
                *last -= by;
            }
        }
    }

    pub(super) fn tick(&mut self, stage: Stage) -> bool {
        let mut changed = false;
        self.moving = false;
        for track in self.tracks.values_mut() {
            if stage.reduces_motion || !stage.time.is_finite() {
                track.last = None;
                continue;
            }
            let step = track.last.map_or(0., |last| (stage.time - last).max(0.) * track.path.speed);
            track.last = Some(stage.time);
            track.travelled += step;
            changed |= step != 0.;
            self.moving |= track.path.speed > 0.;
        }
        changed
    }
}

impl PageLayout {
    pub fn text_path(&self, element: u32) -> Option<(&TextPath, f64)> {
        self.text_paths.tracks.get(&element).map(|track| (&track.path, track.travelled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(speed: f64) -> TextPath {
        TextPath { rect: Some([0., 0., 100., 50.]), radius: 0., offset: 0., speed, inset: 0., is_centered: false, copies: 2, tracking: 0. }
    }

    #[test]
    fn a_text_on_a_path_travels_with_the_time_and_starts_again_with_a_new_path() {
        let mut paths = TextPaths::default();
        paths.update(3, Some(&path(10.)));
        assert!(!paths.tick(Stage::at(1.)) && paths.moving);
        assert!(paths.tick(Stage::at(1.5)));
        paths.update(3, Some(&path(10.)));
        assert!(paths.tick(Stage::at(2.)));
        assert_eq!(paths.tracks[&3].travelled, 10.);
        assert!(!paths.tick(Stage::at(1.)));
        assert!(!paths.tick(Stage { reduces_motion: true, ..Stage::at(2.) }) && !paths.moving);
        assert!(!paths.tick(Stage::at(5.)));
        assert_eq!(paths.tracks[&3].travelled, 10.);
        paths.update(3, Some(&path(0.)));
        assert!(!paths.tick(Stage::at(6.)) && !paths.moving);
        assert_eq!(paths.tracks[&3].travelled, 0.);
        paths.update(3, None);
        assert!(paths.tracks.is_empty());
    }

    #[test]
    fn a_text_on_a_path_leaps_with_its_clock_and_never_goes_back() {
        let mut paths = TextPaths::default();
        paths.update(3, Some(&path(10.)));
        paths.tick(Stage::at(1.));
        paths.move_on(2., |element| element == 3);
        paths.move_on(9., |element| element == 4);
        paths.tick(Stage::at(1.5));
        assert_eq!(paths.tracks[&3].travelled, 25.);
        paths.move_on(-2., |_| true);
        paths.tick(Stage::at(2.));
        paths.tick(Stage::at(2.5));
        assert_eq!(paths.tracks[&3].travelled, 30.);
    }

    #[test]
    fn copies_stand_evenly_along_the_edge() {
        let path = path(0.);
        let place = path.places([10., 10.], 20.);
        assert_eq!((place(5., 0).point, place(5., 0).angle), ([25., 0.], 0.));
        let (at, angle) = (place(5., 1).point, place(5., 1).angle);
        assert!((at[0] - 75.).abs() < 1e-9 && (at[1] - 50.).abs() < 1e-9);
        assert_eq!(angle, std::f64::consts::PI);
        let own = TextPath { rect: None, ..path.clone() };
        assert_eq!(own.places([10., 10.], 0.)(5., 0).point, [5., 0.]);
    }
}
