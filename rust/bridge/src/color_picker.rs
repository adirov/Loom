use crate::{scroll::ControlRect, vectors::LoomVectorPoint};
use loom_runtime::controls::{
    Point,
    pickers::{ColorComponents, ColorGeometry, ColorPart, ColorPicker, Hsv},
};
use loom_runtime::display::PickerRGB;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Color {
    hue: f64,
    saturation: f64,
    brightness: f64,
}

impl Color {
    pub fn unpack(rgb: u32) -> Self {
        PickerRGB.unpack(rgb).into()
    }

    pub fn pack(self) -> u32 {
        PickerRGB.pack(self.into())
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Hex {
    pub digits: [u8; 7],
}

impl From<Color> for Hsv {
    fn from(c: Color) -> Self {
        Self { hue: c.hue, saturation: c.saturation, brightness: c.brightness }
    }
}

impl From<Hsv> for Color {
    fn from(c: Hsv) -> Self {
        Self { hue: c.hue, saturation: c.saturation, brightness: c.brightness }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Selection {
    color: Color,
    shown: u32,
    result: u32,
    part: u8,
}

impl Selection {
    pub fn new() -> Self {
        Self::snapshot(ColorPicker::default(), None)
    }

    fn snapshot(picker: ColorPicker, result: Option<u32>) -> Self {
        let (shown, tracking) = picker.tracking();
        let part = match tracking {
            None => 0,
            Some(ColorPart::Plane) => 1,
            Some(ColorPart::Brightness) => 2,
        };
        Self {
            color: picker.color.into(),
            shown: shown.unwrap_or(u32::MAX),
            result: result.unwrap_or(u32::MAX),
            part,
        }
    }

    fn update(self, run: impl FnOnce(&mut ColorPicker) -> Option<u32>) -> Self {
        let part = match self.part {
            1 => Some(ColorPart::Plane),
            2 => Some(ColorPart::Brightness),
            _ => None,
        };
        let mut picker = ColorPicker::restore(self.color.into(), (self.shown != u32::MAX).then_some(self.shown), part);
        let result = run(&mut picker);
        Self::snapshot(picker, result)
    }

    pub fn show(self, rgb: u32) -> Self {
        self.update(|picker| picker.show_rgb(rgb, &PickerRGB).then_some(rgb))
    }

    pub fn press(self, x: f64, y: f64, width: f64, height: f64, pointer: Option<ControlRect>) -> Self {
        self.update(|p| Some(p.press(Point { x, y }, &ColorGeometry::new(width, height), pointer.map(Into::into), &PickerRGB)))
    }

    pub fn drag(self, x: f64, y: f64, width: f64, height: f64) -> Self {
        self.update(|p| p.drag(Point { x, y }, &ColorGeometry::new(width, height), &PickerRGB))
    }

    pub fn end(self, cancel: bool) -> Self {
        self.update(|p| if cancel { p.cancel(); None } else { p.release(&PickerRGB) })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    plane: ControlRect,
    bar: ControlRect,
}

impl Layout {
    pub fn new(width: f64, height: f64) -> Self {
        let g = ColorGeometry::new(width, height);
        Self { plane: g.plane.into(), bar: g.bar.into() }
    }

    pub fn geometry(self) -> ColorGeometry {
        ColorGeometry { plane: self.plane.into(), bar: self.bar.into() }
    }

    pub fn on_bar(self, x: f64, y: f64, pointer: ControlRect) -> bool {
        self.geometry().part(Point { x, y }, pointer.into()) == ColorPart::Brightness
    }

    pub fn pick(self, bar: bool, x: f64, y: f64, color: Color) -> Color {
        let part = if bar { ColorPart::Brightness } else { ColorPart::Plane };
        self.geometry().pick(part, Point { x, y }, color.into()).into()
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Triangles {
    points: [[LoomVectorPoint; 3]; 2],
}

pub fn triangles(frame: ControlRect) -> Triangles {
    let points = ColorGeometry::triangles(frame.into()).map(|row| row.map(|p| LoomVectorPoint { x: p.x, y: p.y }));
    Triangles { points }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_a_selection_preserves_the_part_and_shown_color_independently() {
        let red = Selection::new().show(0xff0000);
        assert_eq!(red.result, 0xff0000);
        assert_eq!(red.show(0xff0000).result, u32::MAX);
        let plane = red.press(175., 41., 350., 122., None);
        assert_eq!(plane.result, 0x80ffff);
        assert_eq!(plane.drag(175., 41., 350., 122.).result, u32::MAX);
        assert_eq!(plane.end(true).end(false).result, u32::MAX);
        assert_eq!(plane.end(false).result, 0x80ffff);
        let bar = red.press(175., 97., 350., 122., None);
        assert_eq!(bar.drag(241.5, 10., 350., 122.).result, 0x400000);
        let black = bar.drag(500., 97., 350., 122.).show(0);
        assert_eq!(black.result, u32::MAX);
        assert_eq!(black.color.saturation, 1.);
        assert_eq!(black.end(false).result, 0);
        assert_eq!(red.end(false).result, u32::MAX);
    }
}
