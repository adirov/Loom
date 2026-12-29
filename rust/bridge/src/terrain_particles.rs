#![forbid(unsafe_code)]

use loom_terrain_particles::Mesh;

pub(crate) mod cloud;
pub(crate) mod confetti;
pub(crate) mod emitter;
pub(crate) mod grass;
pub(crate) mod particles;
pub(crate) mod primitives;
pub(crate) mod rig;
pub(crate) mod rules;
pub(crate) mod terrain;

fn together<T: Send>(first: impl FnOnce() -> T, mut second: impl FnMut() -> T + Send) -> (T, T) {
    let (a, b) = std::thread::scope(|scope| {
        let task = std::thread::Builder::new().spawn_scoped(scope, &mut second);
        (first(), task.ok().map(|worker| worker.join()))
    });
    let b = match b {
        Some(Ok(value)) => value,
        Some(Err(panic)) => std::panic::resume_unwind(panic),
        None => second(),
    };
    (a, b)
}

fn to_bytes(words: Vec<u32>) -> Option<Vec<u8>> {
    let length = words.len().checked_mul(4)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).ok()?;
    bytes.resize(length, 0);
    let (places, _) = bytes.as_chunks_mut::<4>();
    for (place, word) in places.iter_mut().zip(words) {
        *place = word.to_le_bytes();
    }
    Some(bytes)
}

fn mesh_words(mesh: &Mesh) -> Option<Vec<u32>> {
    let vertices = u32::try_from(mesh.vertices.len()).ok()?;
    let indices = u32::try_from(mesh.indices.len()).ok()?;
    let length = mesh
        .vertices
        .len()
        .checked_mul(5)?
        .checked_add(mesh.indices.len())?
        .checked_add(8)?;
    let mut words = Vec::new();
    words.try_reserve_exact(length).ok()?;
    words.extend([vertices, indices]);
    words.extend(mesh.lo.map(f32::to_bits));
    words.extend(mesh.hi.map(f32::to_bits));
    for vertex in &mesh.vertices {
        let [x, y, z] = vertex.position.map(f32::to_bits);
        words.extend_from_slice(&[x, y, z, vertex.normal, vertex.color]);
    }
    words.extend_from_slice(&mesh.indices);
    Some(words)
}
