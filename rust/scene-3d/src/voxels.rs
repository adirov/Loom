use loom_terrain_particles::{Mesh, Vertex};
pub fn voxel_mesh(size: [usize; 3], cells: &[u8], palette: &[u32], scale: f32, ao: bool) -> Mesh {
    let mut mesh = Mesh::default();
    if !size.iter().all(|n| (1..=64).contains(n))
        || cells.len() != size.iter().product::<usize>()
        || !(1..=64).contains(&palette.len())
        || cells.iter().any(|&v| v as usize >= palette.len())
    {
        return mesh;
    }
    let scale = if scale > 0. && scale <= 100. {
        scale
    } else {
        1. / 16.
    };
    let [sx, sy, sz] = size;
    let origin = [-(sx as f32) / 2., 0., -(sz as f32) / 2.];
    let stride = [1, sx * sz, sx];
    let mut solids = [
        vec![0u64; sx * sz],
        vec![0u64; sy * sx],
        vec![0u64; sz * sy],
    ];
    let mut occupied = [0u64; 3];
    for y in 0..sy {
        for z in 0..sz {
            let start = (y * sz + z) * sx;
            let mut bits = 0;
            for (x, &v) in cells[start..start + sx].iter().enumerate() {
                if v != 0 {
                    bits |= 1u64 << x;
                    solids[0][x * sz + z] |= 1 << y;
                    solids[1][y * sx + x] |= 1 << z
                }
            }
            if bits != 0 {
                occupied[0] |= bits;
                occupied[1] |= 1u64 << y;
                occupied[2] |= 1u64 << z;
                solids[2][z * sy + y] = bits;
            }
        }
    }
    let mut keys = vec![0u16; (sx * sy).max(sx * sz).max(sy * sz)];
    let mut open = [0u64; 64];
    for (axis, solid) in solids.iter().enumerate() {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (w, h) = (size[u], size[v]);
        let used = occupied[axis];
        if used == 0 {
            return mesh;
        }
        let lo = used.trailing_zeros() as usize;
        let hi = 64 - used.leading_zeros() as usize;
        mesh.lo[axis] = (origin[axis] + lo as f32) * scale;
        mesh.hi[axis] = (origin[axis] + hi as f32) * scale;
        for positive in [true, false] {
            let mut normal = [0.; 3];
            normal[axis] = if positive { 1. } else { -1. };
            let packed = Vertex::pack_normal(normal);
            let mut slices = used;
            while slices != 0 {
                let s = slices.trailing_zeros() as usize;
                slices &= slices - 1;
                let next = if positive {
                    Some(s + 1)
                } else {
                    s.checked_sub(1)
                };
                let faces = next
                    .filter(|&k| k < size[axis])
                    .map(|k| &solid[k * h..k * h + h])
                    .unwrap_or(&[]);
                for j in 0..h {
                    let row = faces.get(j).copied().unwrap_or(0);
                    let mut bits = solid[s * h + j] & !row;
                    open[j] = bits;
                    if bits == 0 {
                        continue;
                    }
                    let below = faces.get(j.wrapping_sub(1)).copied().unwrap_or(0);
                    let above = faces.get(j + 1).copied().unwrap_or(0);
                    let corners = [
                        (row << 1, below, below << 1),
                        (row >> 1, below, below >> 1),
                        (row >> 1, above, above >> 1),
                        (row << 1, above, above << 1),
                    ]
                    .map(|(a, b, c)| (!(a | b | c) | (a ^ b) & c, !(a & b | (a | b) & c)));
                    while bits != 0 {
                        let i = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        let mut key =
                            cells[s * stride[axis] + i * stride[u] + j * stride[v]] as u16;
                        if ao {
                            for (k, (a, b)) in corners.iter().enumerate() {
                                key |= (((a >> i) & 1 | ((b >> i) & 1) << 1) as u16) << (8 + 2 * k)
                            }
                        } else {
                            key |= 0xff00
                        }
                        keys[j * w + i] = key
                    }
                }
                for j in 0..h {
                    while open[j] != 0 {
                        let i = open[j].trailing_zeros() as usize;
                        let start = j * w + i;
                        let key = keys[start];
                        let mut width = 1;
                        let mut height = 1;
                        let length = (open[j] >> i).trailing_ones() as usize;
                        while width < length && keys[start + width] == key {
                            width += 1
                        }
                        let run = (u64::MAX >> (64 - width)) << i;
                        open[j] &= !run;
                        while j + height < h && open[j + height] & run == run {
                            let p = start + height * w;
                            if !keys[p..p + width].iter().all(|&x| x == key) {
                                break;
                            }
                            open[j + height] &= !run;
                            height += 1
                        }
                        let color = palette[(key & 255) as usize] & 0xffffff;
                        let shades = [8, 10, 12, 14].map(|k| ((key >> k) & 3) as usize);
                        let xy = [
                            (i, j),
                            (i + width, j),
                            (i + width, j + height),
                            (i, j + height),
                        ];
                        let mut vertices = std::array::from_fn(|k| {
                            let mut p = origin;
                            p[axis] += (s + positive as usize) as f32;
                            p[u] += xy[k].0 as f32;
                            p[v] += xy[k].1 as f32;
                            Vertex::from_packed(
                                p.map(|n| n * scale),
                                packed,
                                color | [140, 183, 221, 255][shades[k]] << 24,
                            )
                        });
                        if !positive {
                            vertices.swap(1, 3)
                        }
                        if mesh
                            .quad_vertices(vertices, shades[0] + shades[2] < shades[1] + shades[3])
                            .is_err()
                        {
                            return Mesh::default();
                        }
                    }
                }
            }
        }
    }
    mesh
}
