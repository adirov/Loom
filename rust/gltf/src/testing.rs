#[cfg(test)]
use super::{Options, Result, encoded_payload};
#[cfg(test)]
use loom_model_payload::Limits;

#[derive(Clone)]
pub struct Accessor {
    pub view: Option<usize>,
    pub component: usize,
    pub count: usize,
    pub kind: &'static str,
}

#[derive(Default)]
pub struct Writer {
    pub nodes: Vec<String>,
    pub meshes: Vec<String>,
    pub materials: Vec<String>,
    pub textures: Vec<String>,
    pub images: Vec<String>,
    pub animations: Vec<String>,
    pub accessors: Vec<Accessor>,
    pub views: Vec<(usize, usize)>,
    pub scene_nodes: Vec<usize>,
    pub extra: Vec<String>,
    pub bin: Vec<u8>,
    bounds: std::collections::BTreeMap<usize, String>,
    pub targets: std::collections::BTreeMap<usize, u32>,
}

pub fn components(kind: &str) -> usize {
    match kind {
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" | "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => 1,
    }
}

pub fn base64(data: &[u8]) -> String {
    let symbols = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut word = [0; 4];
        word[1..1 + chunk.len()].copy_from_slice(chunk);
        let n = u32::from_be_bytes(word);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(symbols[(n >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

pub fn list<T: ToString>(values: &[T]) -> String {
    let parts: Vec<_> = values.iter().map(T::to_string).collect();
    format!("[{}]", parts.join(","))
}

impl Writer {
    pub fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.views.push((self.bin.len(), bytes.len()));
        self.bin.extend_from_slice(bytes);
        self.views.len() - 1
    }

    pub(crate) fn accessor(
        &mut self,
        bytes: &[u8],
        component: usize,
        count: usize,
        kind: &'static str,
    ) -> usize {
        let view = Some(self.view(bytes));
        self.accessors.push(Accessor {
            view,
            component,
            count: count / components(kind),
            kind,
        });
        self.accessors.len() - 1
    }

    pub fn bounded(&mut self, values: &[f32], kind: &'static str) -> usize {
        let index = self.floats(values, kind);
        let width = components(kind);
        let mut lo = vec![f32::MAX; width];
        let mut hi = vec![f32::MIN; width];
        for row in values.chunks_exact(width) {
            for (i, &v) in row.iter().enumerate() {
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
        self.targets.insert(self.views.len() - 1, 34962);
        self.bounds.insert(
            index,
            format!(
                r#","min":{},"max":{}"#,
                list(&lo.into_iter().map(f64::from).collect::<Vec<_>>()),
                list(&hi.into_iter().map(f64::from).collect::<Vec<_>>())
            ),
        );
        index
    }

    pub fn floats(&mut self, values: &[f32], kind: &'static str) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(&bytes, 5126, values.len(), kind)
    }

    pub fn shorts(&mut self, values: &[u16]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(&bytes, 5123, values.len(), "SCALAR")
    }

    #[cfg(test)]
    pub fn triangle(indices: bool) -> Self {
        let mut w = Self::default();
        let positions = w.floats(&[0., 0., 0., 1., 0., 0., 0., 1., 0., 1., 1., 0.], "VEC3");
        let extra = if indices {
            format!(r#","indices":{}"#, w.shorts(&[0, 1, 2]))
        } else {
            String::new()
        };
        w.meshes = vec![format!(
            r#"{{"primitives":[{{"attributes":{{"POSITION":{positions}}}{extra}}}]}}"#
        )];
        w.nodes = vec![r#"{"mesh":0}"#.into()];
        w.scene_nodes = vec![0];
        w
    }

    pub fn document(&self, uri: bool) -> String {
        let generator = if self.targets.is_empty() {
            ""
        } else {
            r#","generator":"Loom GLTFWriter""#
        };
        let mut out = format!(
            r#"{{"asset":{{"version":"2.0"{generator}}},"scene":0,"scenes":[{{"nodes":{}}}]"#,
            list(&self.scene_nodes)
        );
        let accessors: Vec<_> = self
            .accessors
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let bounds = self.bounds.get(&i).map_or("", String::as_str);
                let view = a
                    .view
                    .map_or(String::new(), |v| format!(r#""bufferView":{v},"#));
                format!(
                    r#"{{{view}"componentType":{},"count":{},"type":"{}"{bounds}}}"#,
                    a.component, a.count, a.kind
                )
            })
            .collect();
        let views: Vec<_> = self
            .views
            .iter()
            .enumerate()
            .map(|(i, (at, len))| {
                let target = self
                    .targets
                    .get(&i)
                    .map_or_else(String::new, |t| format!(r#","target":{t}"#));
                format!(r#"{{"buffer":0,"byteOffset":{at},"byteLength":{len}{target}}}"#)
            })
            .collect();
        for (key, values) in [
            ("nodes", &self.nodes),
            ("meshes", &self.meshes),
            ("materials", &self.materials),
            ("textures", &self.textures),
            ("images", &self.images),
            ("animations", &self.animations),
            ("accessors", &accessors),
            ("bufferViews", &views),
        ] {
            if !values.is_empty() {
                out += &format!(r#","{key}":{}"#, list(values));
            }
        }
        for member in &self.extra {
            out += &format!(",{member}");
        }
        if !self.bin.is_empty() {
            let uri = if uri {
                format!(
                    r#","uri":"data:application/octet-stream;base64,{}""#,
                    base64(&self.bin)
                )
            } else {
                String::new()
            };
            out += &format!(r#","buffers":[{{"byteLength":{}{uri}}}]"#, self.bin.len());
        }
        out + "}"
    }

    pub fn glb(&self) -> Vec<u8> {
        let mut json = self.document(false).into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut body = self.bin.clone();
        body.resize(body.len().next_multiple_of(4), 0);
        let total = 20 + json.len() + if body.is_empty() { 0 } else { 8 + body.len() };
        let mut out = b"glTF".to_vec();
        for word in [2, total as u32, json.len() as u32] {
            out.extend(word.to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(json);
        if !body.is_empty() {
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(b"BIN\0");
            out.extend(body);
        }
        out
    }
}

#[cfg(test)]
pub fn standard() -> Options {
    Limits::STANDARD.into()
}

#[cfg(test)]
pub fn payload(data: &[u8]) -> Result<Vec<u8>> {
    encoded_payload(data, standard(), None)
}
