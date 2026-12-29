use super::{HashMap, Record};
use loom_raster_3d::{Filter, Gloss, GlossMap, Texture, WrapMode};

struct Image {
    name: String,
    transform: [f32; 4],
    wrap: WrapMode,
    filter: Filter,
}

impl Image {
    fn read(material: Record<'_>, field: &str) -> Option<Self> {
        let spec = Record::new(material.values, material.get(field)?);
        let name = material.text(field).or_else(|| spec.text("asset"))?;
        if name.is_empty() {
            return None;
        }
        let [u, v] = spec.range("scale", [1.; 2]);
        let [x, y] = spec.range("offset", [0.; 2]);
        Some(Self {
            name: name.chars().take(200).collect(),
            transform: [u, v, x, y],
            wrap: match spec.text("wrap") {
                Some("repeat") => WrapMode::Repeat,
                Some("mirror") => WrapMode::Mirror,
                Some("zero") => WrapMode::Zero,
                _ => WrapMode::Clamp,
            },
            filter: match spec.text("filter") {
                Some("nearest") => Filter::Nearest,
                Some("linear") => Filter::Linear,
                _ => Filter::Trilinear,
            },
        })
    }

    fn bind(&self, textures: &HashMap<String, Texture>) -> Option<GlossMap> {
        Some(GlossMap {
            texture: textures.get(&self.name)?.clone(),
            transform: self.transform,
            wrap: self.wrap,
            filter: self.filter,
        })
    }
}

pub(crate) struct Material {
    base: Gloss,
    texture: Option<Image>,
    emissive: Option<Image>,
}

impl Material {
    pub(super) fn read(spec: Record<'_>) -> Self {
        let texture = Image::read(spec, "texture");
        let emissive = Image::read(spec, "emissive");
        Self {
            base: Gloss {
                emission: spec.float("emission", f32::from(emissive.is_some())).clamp(0., 100.),
                metalness: spec.float("metalness", 0.).clamp(0., 1.),
                roughness: spec.float("roughness", 0.5).clamp(0., 1.),
                clearcoat: spec.float("clearcoat", 0.).clamp(0., 1.),
                coat_roughness: spec.float("coatRoughness", 0.).clamp(0., 1.),
                fill: spec.float("fill", 0.).clamp(0., 10.),
                ..Gloss::default()
            },
            texture,
            emissive,
        }
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.texture.iter().chain(&self.emissive).map(|image| image.name.as_str())
    }

    pub(crate) fn bind(&self, textures: &HashMap<String, Texture>) -> Option<Gloss> {
        let mut surface = self.base.clone();
        if let Some(image) = &self.texture {
            surface.texture = Some(image.bind(textures)?);
        }
        if let Some(image) = &self.emissive {
            surface.glow = Some(image.bind(textures)?);
        }
        Some(surface)
    }
}
