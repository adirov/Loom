use crate::{
    Frame,
    list::{BoxShape, Picture, Quad, TextLine},
    page_text::tokens::Ink,
    search_icon::{IconMark, SearchIcon},
};
use loom_motion::Curve;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Layer {
    pub field: TokenField,
    pub view: View,
    pub editor: Frame,
    pub icon: Option<crate::page_images::ImageAsset>,
}

pub struct PresentedChip {
    pub id: i64,
    pub part: u32,
    pub leaving: bool,
    pub moving: bool,
    pub position: [f64; 2],
    pub scale: f64,
    pub opacity: f64,
    pub shake: Option<f64>,
}

impl Layer {
    pub fn presented(&self) -> impl Iterator<Item = PresentedChip> + '_ {
        let time = self.view.time;
        let chip = move |item: &Item, leaving| {
            let (scale, opacity) = item.appearance(time, leaving);
            PresentedChip {
                id: item.chip.id,
                part: item.chip.part,
                leaving,
                moving: item.travel.is_some() || item.fade.is_some(),
                position: item.position(time),
                scale,
                opacity,
                shake: item.shake(time, self.view.reduced),
            }
        };
        self.field.items.iter().map(move |i| chip(i, false))
            .chain(self.field.leaving.iter().map(move |i| chip(i, true)))
    }
}

const SMALL: f64 = 0.6;
const FADE: f64 = 0.2;
const SHAKE: f64 = 0.32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    pub id: i64,
    pub part: u32,
    pub frame: Frame,
    pub block: u32,
    pub label: [f64; 2],
    pub clear: f64,
    pub failed: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Colors {
    pub accent: u32,
    pub selected: u32,
    pub red: u32,
    pub selected_red: u32,
    pub text: u32,
    pub clear: u32,
}

impl Colors {
    fn fill(self, selected: bool, failed: bool) -> u32 {
        match Ink::new(selected, failed) {
            Ink::Accent => self.accent,
            Ink::AccentSelected => self.selected,
            Ink::Failed => self.red,
            Ink::FailedSelected => self.selected_red,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Drawing {
    pub frame: Frame,
    pub fill: u32,
    pub line: TextLine,
    pub clear: Frame,
}

pub enum Cross {
    Picture(Picture),
    Mark(IconMark),
}

impl Cross {
    pub const MARK_OPACITY: f64 = 0.7;
}

impl Drawing {
    pub fn plate(self) -> Quad {
        Quad {
            shape: BoxShape {
                frame: self.frame,
                radii: [(self.frame.height / 2.) as f32; 4],
                smooth: false,
            },
            color: self.fill,
            ..Default::default()
        }
    }
}

impl Layer {
    pub fn cross(&self, chip: Drawing) -> Cross {
        let frame = chip.clear;
        match &self.icon {
            Some(icon) => Cross::Picture(Picture {
                handle: icon.handle,
                time: icon.time,
                shape: BoxShape {
                    frame,
                    ..Default::default()
                },
                image: frame,
                tint: icon.tint,
                opacity: 1.,
                grows: icon.grows,
            }),
            None => Cross::Mark(IconMark {
                icon: SearchIcon::Clear,
                frame,
                color: self.view.colors.text,
            }),
        }
    }
}

#[derive(Clone, Copy)]
struct Travel {
    from: [f64; 2],
    start: f64,
    reduced: bool,
}

#[derive(Clone, Copy)]
struct Fade {
    start: f64,
    opacity: f64,
    scale: f64,
    reduced: bool,
}

#[derive(Clone, Copy)]
struct Item {
    chip: Chip,
    travel: Option<Travel>,
    fade: Option<Fade>,
    shake: Option<f64>,
}

fn spring() -> Curve {
    Curve::stiff(1., 420., 30., 0.)
}

fn ease() -> Curve {
    Curve::named("easeOut", FADE, 0.)
}

fn mix(a: f64, b: f64, progress: f64) -> f64 {
    a + (b - a) * progress
}

impl Item {
    fn position(self, now: f64) -> [f64; 2] {
        let Frame { x, y, .. } = self.chip.frame;
        let Some(travel) = self.travel else {
            return [x, y];
        };
        let curve = if travel.reduced { ease() } else { spring() };
        let progress = curve.progress(now - travel.start);
        [
            mix(travel.from[0], x, progress),
            mix(travel.from[1], y, progress),
        ]
    }

    fn appearance(self, now: f64, leaving: bool) -> (f64, f64) {
        let Some(fade) = self.fade else {
            return (1., 1.);
        };
        let elapsed = now - fade.start;
        let opacity = mix(
            fade.opacity,
            if leaving { 0. } else { 1. },
            ease().progress(elapsed),
        );
        let scale = if fade.reduced {
            1.
        } else if leaving {
            mix(
                fade.scale,
                SMALL,
                Curve::named("easeIn", FADE, 0.).progress(elapsed),
            )
        } else {
            mix(SMALL, 1., spring().progress(elapsed))
        };
        (scale, opacity)
    }

    fn shake(self, now: f64, reduced: bool) -> Option<f64> {
        let elapsed = now - self.shake.filter(|_| self.chip.failed && !reduced)?;
        (0.0..SHAKE).contains(&elapsed).then(|| {
            let phase = (elapsed / 0.04) % 2.;
            3. * (1. - 2. * (phase - 1.).abs())
        })
    }

    fn draw(self, view: View, leaving: bool) -> Option<Drawing> {
        let chip = self.chip;
        let [mut x, mut y] = self.position(view.time);
        x += view.origin[0];
        y += view.origin[1];
        x += self.shake(view.time, view.reduced).unwrap_or_default();
        let (scale, opacity) = self.appearance(view.time, leaving);
        let w = chip.frame.width;
        let frame = Frame {
            x: x + w * (1. - scale) / 2.,
            y: y + 11. * (1. - scale),
            width: w * scale,
            height: 22. * scale,
        };
        let bounds = view.bounds;
        if opacity <= 0.
            || frame.x >= bounds.x + bounds.width
            || frame.y >= bounds.y + bounds.height
            || frame.x + frame.width <= bounds.x
            || frame.y + frame.height <= bounds.y
        {
            return None;
        }
        Some(Drawing {
            frame,
            fill: view
                .colors
                .fill(view.selected == Some((chip.id, chip.part)), chip.failed),
            line: TextLine {
                block: chip.block,
                line: 0,
                x: (frame.x + chip.label[0] * scale) as f32,
                baseline: (frame.y + chip.label[1] * scale) as f32,
                scale: scale as f32,
                opacity: opacity as f32,
                tint: Some(view.colors.text),
            },
            clear: Frame {
                x: frame.x + chip.clear * scale,
                y: frame.y + 4.5 * scale,
                width: 13. * scale,
                height: 13. * scale,
            },
        })
    }
}

#[derive(Default, Clone, Copy)]
pub struct View {
    pub origin: [f64; 2],
    pub bounds: Frame,
    pub time: f64,
    pub reduced: bool,
    pub colors: Colors,
    pub selected: Option<(i64, u32)>,
}

#[derive(Default)]
pub struct TokenField {
    width: Option<f64>,
    items: Vec<Item>,
    leaving: Vec<Item>,
    moving: bool,
}

impl TokenField {
    pub fn update(&mut self, chips: &[Chip], width: f64, time: f64, reduced: bool) {
        if self.width == Some(width) && self.items.iter().map(|item| &item.chip).eq(chips) {
            return;
        }
        let old_width = self.width.replace(width);
        let mut previous = HashMap::with_capacity(self.items.len());
        for (i, item) in self.items.iter().enumerate() {
            previous.insert((item.chip.id, item.chip.part), i);
        }
        let mut next = Vec::with_capacity(chips.len());
        for &chip in chips {
            let prior = previous
                .remove(&(chip.id, chip.part))
                .map(|i| self.items[i]);
            let mut item = Item {
                chip,
                travel: None,
                fade: None,
                shake: None,
            };
            if let Some(old) = prior {
                item.fade = old.fade;
                if old_width == Some(width) {
                    item.travel =
                        if (chip.frame.x, chip.frame.y) == (old.chip.frame.x, old.chip.frame.y) {
                            old.travel
                        } else {
                            Some(Travel {
                                from: old.position(time),
                                start: time,
                                reduced,
                            })
                        };
                }
            } else if old_width.is_some() {
                item.fade = Some(Fade {
                    start: time,
                    opacity: 0.,
                    scale: SMALL,
                    reduced,
                });
            }
            if chip.failed && !reduced {
                item.shake = match prior {
                    Some(old) if old.chip.failed => old.shake,
                    _ => Some(time),
                };
            }
            next.push(item);
        }
        for mut old in self.items.drain(..) {
            if previous.contains_key(&(old.chip.id, old.chip.part)) {
                let (scale, opacity) = old.appearance(time, false);
                old.fade = Some(Fade {
                    start: time,
                    opacity,
                    scale,
                    reduced,
                });
                self.leaving.push(old);
            }
        }
        if !self.leaving.is_empty() {
            let failed: HashSet<_> = chips
                .iter()
                .filter(|chip| chip.failed)
                .map(|chip| chip.id)
                .collect();
            for item in &mut self.leaving {
                item.chip.failed = failed.contains(&item.chip.id);
            }
        }
        self.items = next;
        self.moving = true;
        self.advance(time);
    }

    pub fn advance(&mut self, time: f64) -> bool {
        if !self.moving {
            return false;
        }
        let before = self.leaving.len();
        self.leaving
            .retain(|item| item.fade.is_some_and(|f| time < f.start + FADE));
        self.moving = !self.leaving.is_empty();
        let end = spring().duration;
        for item in &mut self.items {
            if item
                .travel
                .is_some_and(|t| time >= t.start + if t.reduced { FADE } else { end })
            {
                item.travel = None;
            }
            if item
                .fade
                .is_some_and(|f| time >= f.start + if f.reduced { FADE } else { end })
            {
                item.fade = None;
            }
            if item.shake.is_some_and(|start| time >= start + SHAKE) {
                item.shake = None;
            }
            self.moving |= item.travel.is_some() || item.fade.is_some() || item.shake.is_some();
        }
        self.leaving.len() != before
    }

    pub fn chip(&self, part: u32) -> Option<(i64, u32)> {
        let mut chips = self.items.iter().chain(&self.leaving).map(|item| (item.chip.id, item.chip.part));
        chips.find(|chip| chip.1 == part)
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    pub fn blocks(&self) -> impl Iterator<Item = u32> + '_ {
        self.leaving
            .iter()
            .chain(&self.items)
            .map(|item| item.chip.block)
    }

    pub fn visible(&self, view: View) -> impl Iterator<Item = Drawing> + '_ {
        let mut items = self.items.as_slice();
        if !self.moving {
            let top = view.bounds.y - view.origin[1];
            let bottom = top + view.bounds.height;
            items = &items[items.partition_point(|item| item.chip.frame.y + 22. <= top)..];
            items = &items[..items.partition_point(|item| item.chip.frame.y < bottom)];
        }
        self.leaving
            .iter()
            .filter_map(move |item| item.draw(view, true))
            .chain(items.iter().filter_map(move |item| item.draw(view, false)))
    }
}
