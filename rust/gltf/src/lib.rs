#![forbid(unsafe_code)]

mod draco;
mod json;
use Error::{LimitExceeded, Malformed, Unsupported};
use json::{Fields, Object};
use loom_model_payload::Limits;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, PartialEq)]
pub enum Error {
    NotGltf,
    Malformed(String),
    LimitExceeded(String),
    Unsupported(String),
}

#[derive(Clone, Copy)]
pub struct Options {
    pub limits: Limits,
    pub json_bytes: usize,
    pub depth: usize,
    pub nodes: usize,
    pub accessors: usize,
    pub views: usize,
    pub buffers: usize,
    pub images: usize,
    pub animations: usize,
    pub channels: usize,
    pub node_depth: usize,
    pub morph_targets: usize,
    pub morph_bytes: usize,
    pub buffer_bytes: usize,
    pub image_bytes: usize,
    pub source_pixels: usize,
    pub components: usize,
}
impl From<Limits> for Options {
    fn from(limits: Limits) -> Self {
        let file = limits.file_bytes;
        let accessors = limits.meshes.saturating_mul(16).clamp(1024, 65536);
        Self {
            limits,
            json_bytes: file.clamp(4096, 16 << 20),
            depth: 48,
            nodes: limits.meshes.saturating_mul(8).clamp(1024, 65536),
            accessors,
            views: accessors,
            buffers: 64,
            images: limits.textures.saturating_mul(4).max(8),
            animations: limits.clips.max(1),
            channels: limits
                .joints
                .saturating_mul(limits.clips)
                .saturating_mul(3)
                .clamp(256, 65536),
            node_depth: 256,
            morph_targets: 64,
            morph_bytes: limits.payload_bytes / 2,
            buffer_bytes: file.saturating_mul(2).max(4096),
            image_bytes: file.max(4096),
            source_pixels: 64 << 20,
            components: limits.payload_bytes.max(1 << 16),
        }
    }
}
pub fn is_glb(data: &[u8]) -> bool {
    data.len() >= 12 && data.starts_with(b"glTF")
}
pub fn looks_like_json(data: &[u8]) -> bool {
    data.strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(data)
        .iter()
        .find(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        == Some(&b'{')
}
fn glb(data: &[u8], options: Options) -> Result<(&[u8], Option<&[u8]>)> {
    let Some((header, mut rest)) = data.split_first_chunk::<12>() else {
        return Err(Error::NotGltf);
    };
    if rest.len() < 8 {
        return Err(Malformed("GLB header is truncated".into()));
    }
    if header[4..8] != 2u32.to_le_bytes() {
        return Err(Unsupported("GLB container version is not 2".into()));
    }
    if header[8..12]
        != u32::try_from(data.len())
            .map_err(|_| Malformed("GLB length does not match the file".into()))?
            .to_le_bytes()
    {
        return Err(Malformed("GLB length does not match the file".into()));
    }
    let mut json = None;
    let mut bin = None;
    let mut index = 0;
    while !rest.is_empty() {
        let (size, tail) = rest
            .split_first_chunk()
            .ok_or_else(|| Malformed("GLB chunk header is truncated".into()))?;
        let (kind, body) = tail
            .split_first_chunk::<4>()
            .ok_or_else(|| Malformed("GLB chunk header is truncated".into()))?;
        let (chunk, tail) = body
            .split_at_checked(u32::from_le_bytes(*size) as usize)
            .ok_or_else(|| Malformed("GLB chunk runs past the file".into()))?;
        if index == 0 {
            if kind != b"JSON" {
                return Err(Malformed("GLB does not start with a JSON chunk".into()));
            }
            if chunk.len() > options.json_bytes {
                return Err(LimitExceeded(format!(
                    "JSON chunk is larger than {} bytes",
                    options.json_bytes
                )));
            }
            json = Some(chunk);
        } else if index == 1 && kind == b"BIN\0" {
            bin = Some(chunk)
        }
        rest = tail;
        index += 1;
        if index > 64 {
            return Err(LimitExceeded("GLB has too many chunks".into()));
        }
    }
    Ok((
        json.ok_or_else(|| Malformed("GLB has no JSON chunk".into()))?,
        bin,
    ))
}
struct Container<'a> {
    root: Object<'a>,
    bin: Option<&'a [u8]>,
}
fn container(data: &[u8], options: Options) -> Result<Container<'_>> {
    if data.len() > options.limits.file_bytes {
        return Err(LimitExceeded(format!(
            "file is larger than {} bytes",
            options.limits.file_bytes
        )));
    }
    let (text, bin) = if is_glb(data) {
        glb(data, options)?
    } else {
        if !looks_like_json(data) {
            return Err(Error::NotGltf);
        }
        if data.len() > options.json_bytes {
            return Err(LimitExceeded(format!(
                "JSON is larger than {} bytes",
                options.json_bytes
            )));
        }
        (data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data), None)
    };
    let root = json::parse(text, options.depth)?;
    let asset = root.object("asset");
    let version = asset
        .and_then(|a| a.string("version"))
        .ok_or_else(|| Malformed("asset.version is missing".into()))?;
    if !version.starts_with("2.") {
        return Err(Unsupported(format!(
            "glTF version {} is not 2.x",
            version.chars().take(16).collect::<String>()
        )));
    }
    if let Some(min) = asset.and_then(|a| a.string("minVersion"))
        && min != "2.0"
    {
        return Err(Unsupported(format!(
            "glTF minVersion {} is not supported",
            min.chars().take(16).collect::<String>()
        )));
    }
    Ok(Container { root, bin })
}

mod buffers;
mod meshopt;
use buffers::ResourceSource;
pub use buffers::{Accessor, BoundedResolver, Resolver, Store};

pub fn read_buffers<'a>(
    data: &'a [u8],
    options: Options,
    resolve: Option<&Resolver<'_>>,
) -> Result<Store<'a>> {
    let input = container(data, options)?;
    Store::new(
        &input.root,
        input.bin,
        options,
        resolve.map(ResourceSource::Local),
    )
}
pub fn ask_for_buffers(data: &[u8], options: Options, resolve: &Resolver<'_>) -> Result<()> {
    let input = container(data, options)?;
    buffers::ask_ahead(
        &input.root,
        input.bin,
        options,
        ResourceSource::Local(resolve),
    )
}
mod math;
mod scene;
pub use scene::{Instances, Node, Scene, Skin};

pub fn read_scene(data: &[u8], options: Options, resolve: Option<&Resolver<'_>>) -> Result<Scene> {
    let input = container(data, options)?;
    let mut store = Store::new(
        &input.root,
        input.bin,
        options,
        resolve.map(ResourceSource::Local),
    )?;
    Scene::new(&input.root, &mut store, options)
}
mod model;
mod morph;
pub use model::{
    Block, Picture, encoded_payload, encoded_payload_with_budget, payload_with_pictures_apart,
};
mod animation;
mod image;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod meshopt_tests;
mod skin;
mod slerp;
mod testing;
mod robot;
pub use robot::robot;
mod texture;
