use super::Shell;
use super::effects::Fields;
use super::theme::{Ink, Rgba, Theme};
use crate::model::Value;
use crate::values::Result;

const CLEAR: Rgba = [0.0; 4];
const MATERIAL_BLUR: f64 = 30.0;
const PLAIN_TINT: f64 = 0.2;
const COVER_ALPHA: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    pub edge: f64,
    pub rises: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cover {
    Material(Rgba),
    Plain(Rgba),
    Unknown(Rgba),
    Fade(Fade),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropFilter {
    pub blur: f64,
    pub saturation: f64,
    pub brightness: f64,
    pub tone: Rgba,
    pub darken: Rgba,
    pub tint: Rgba,
    pub cover: Cover,
    pub corner: f64,
}

fn rgb(rgb: u32, alpha: f64) -> Rgba {
    let part = |at: u32| f64::from(rgb >> at & 0xff) / 255.0;
    [part(16), part(8), part(0), alpha]
}

struct Material {
    tone: Rgba,
    darken: Rgba,
    veil: Rgba,
    solid: Option<u32>,
}

fn material(name: &str, dark: bool) -> Option<Material> {
    let solid = |solid: u32, alpha: f64| Material { tone: rgb(solid, alpha), darken: CLEAR, veil: CLEAR, solid: Some(solid) };
    Some(match name {
        "window" | "hudWindow" | "titlebar" | "popover" => {
            Material { tone: CLEAR, darken: CLEAR, veil: [0.0, 0.0, 0.0, PLAIN_TINT], solid: None }
        }
        "light" => Material { tone: rgb(0xffffff, 0.3), darken: rgb(0xf0f0f0, 1.0), ..solid(0xf0f0f0, 0.0) },
        "dark" => solid(0x1e1e1e, 0.6),
        "ultraDark" => solid(0x0d0d0d, 0.7),
        "menu" | "selection" => solid(if dark { 0x282828 } else { 0xf6f6f6 }, 0.6),
        _ => return None,
    })
}

impl BackdropFilter {
    fn new(blur: f64, saturation: f64, brightness: f64, cover: Cover, corner: f64) -> Self {
        Self { blur, saturation, brightness, tone: CLEAR, darken: CLEAR, tint: CLEAR, cover, corner }
    }

    pub fn plate(&self) -> Option<Rgba> {
        if let Cover::Material(plate) = self.cover { Some(plate) } else { None }
    }

    pub fn fade(&self) -> Option<Fade> {
        if let Cover::Fade(fade) = self.cover { Some(fade) } else { None }
    }

    pub fn blurs(&self) -> bool {
        !matches!(self.cover, Cover::Unknown(_))
    }

    pub fn covered(&self, mut shell: Shell, reduced_transparency: bool) -> Option<(Shell, Rgba)> {
        let color = match self.cover {
            Cover::Material(plate) => plate,
            Cover::Plain(color) | Cover::Unknown(color) if reduced_transparency => color,
            Cover::Plain([r, g, b, a]) | Cover::Unknown([r, g, b, a]) => [r, g, b, a * COVER_ALPHA],
            Cover::Fade(_) => return None,
        };
        if self.corner > 0.0 && shell.radii == [0.0; 4] {
            let limit = shell.frame.width.min(shell.frame.height).max(0.0) / 2.0;
            shell.radii = [self.corner.min(limit); 4];
            shell.smooth = false;
        }
        Some((shell, color))
    }

    pub(super) fn read(fields: &Fields<'_>, value: Value, theme: &mut Theme, limit: f64) -> Result<Self> {
        let finite = |v| fields.values.double(v).filter(|v| v.is_finite());
        let number = |name| -> Result<_> { Ok(fields.find(name)?.and_then(finite)) };
        let elevated = theme.color_or(Ink::NONE, "elevatedBackground", "card");
        let corner = number("radius")?.or(number("cornerRadius")?).unwrap_or(0.0);
        if fields.find("material")?.is_none() {
            let blur = number("blur")?.or(number("value")?).or_else(|| finite(value)).unwrap_or(20.0);
            let (saturation, brightness) = (number("saturation")?.unwrap_or(1.0), number("brightness")?.unwrap_or(0.0));
            return Ok(Self::new(blur.clamp(0.0, limit), saturation, brightness, Cover::Plain(elevated), corner));
        }
        let name = fields.input("material")?;
        let unknown = Self::new(0.0, 1.0, 0.0, Cover::Unknown(elevated), corner);
        let Some(name) = name.text() else { return Ok(unknown) };
        if name == "variableBlur" {
            let blur = number("blur")?.or(number("radius")?).unwrap_or(1.0).clamp(0.0, limit);
            let edge = number("edgeSize")?.unwrap_or(f64::INFINITY).max(1.0);
            let rises = fields.input("fade")?.text() == Some("top");
            return Ok(Self::new(blur, 1.0, 0.0, Cover::Fade(Fade { edge, rises }), corner));
        }
        let dark = match fields.input("appearance")?.text() {
            Some("dark") => true,
            Some("light") => false,
            _ => theme.dark,
        };
        let Some(look) = material(name, dark) else { return Ok(unknown) };
        let solid = match look.solid {
            Some(solid) => rgb(solid, 1.0),
            None if dark == theme.dark => elevated,
            None if dark => [0.17, 0.17, 0.18, 1.0],
            None => [1.0; 4],
        };
        let tint = match fields.find("tint")? {
            None | Some(Value::Null) => look.veil,
            Some(tint) => {
                let ink = fields.ink(tint, theme)?;
                theme.color(ink, "clear")
            }
        };
        let mixed = |at: usize| solid[at] + (tint[at] - solid[at]) * tint[3];
        let saturation = if dark || matches!(name, "dark" | "ultraDark") { 2.4 } else { 2.2 };
        Ok(Self {
            tone: look.tone,
            darken: look.darken,
            tint,
            ..Self::new(MATERIAL_BLUR, saturation, 0.0, Cover::Material([mixed(0), mixed(1), mixed(2), 1.0]), corner)
        })
    }
}
