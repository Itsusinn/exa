//! Unit fitting mesh with smooth side normals, separate caps and a duplicate first column at the UV seam.
use super::*;
use std::sync::OnceLock;

#[derive(Default)]
struct Unit {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}
const SIDES: [u8; 7] = [6, 8, 12, 16, 20, 24, 32];
pub(super) fn data(mesh: Mesh) -> Result<(&'static [Vertex], &'static [u32])> {
    static BLOCK: OnceLock<Unit> = OnceLock::new();
    static DISCS: [OnceLock<Unit>; SIDES.len()] = [const { OnceLock::new() }; SIDES.len()];
    let unit = match mesh {
        Mesh::Block => BLOCK.get_or_init(block),
        Mesh::Cylinder(n) => {
            let slot = SIDES
                .iter()
                .position(|&s| s == n)
                .context("unsupported fitting side count")?;
            DISCS[slot].get_or_init(|| cylinder(n))
        }
        Mesh::Part(..) => anyhow::bail!("load original parts from the library"),
    };
    Ok((&unit.vertices, &unit.indices))
}
impl Unit {
    fn push(&mut self, p: Vec3, n: Vec3, uv: [f32; 2]) {
        self.vertices.push(Vertex {
            position: p.to_array(),
            normal: n.to_array(),
            uv,
        });
    }
}
fn block() -> Unit {
    let mut u = Unit::default();
    for n in WIRE_DIRECTIONS {
        let f = along(n);
        let a = u.vertices.len() as u32;
        for [x, y] in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
            u.push(f * v(0.5, x - 0.5, y - 0.5), n, [x, 1.0 - y]);
        }
        u.indices.extend([a, a + 1, a + 2, a, a + 2, a + 3]);
    }
    u
}
fn cylinder(sides: u8) -> Unit {
    let mut u = Unit::default();
    let n = u32::from(sides);
    let radial = |i: u32| {
        let (s, c) = (TAU * (i % n) as f32 / n as f32).sin_cos();
        v(s, 0.0, c)
    };
    for i in 0..=n {
        let r = radial(i);
        for t in [0.0, 1.0] {
            u.push(r + Y * (t - 0.5), r, [i as f32 / n as f32, 1.0 - t]);
        }
        if i < n {
            let a = i * 2;
            u.indices.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
        }
    }
    for normal in [Y, -Y] {
        let base = u.vertices.len() as u32;
        u.push(normal * 0.5, normal, [0.5; 2]);
        for i in 0..n {
            let r = radial(i);
            u.push(normal * 0.5 + r, normal, [r.x * 0.5 + 0.5, r.z * 0.5 + 0.5]);
            let a = base + 1 + i;
            let b = base + 1 + (i + 1) % n;
            u.indices.extend(if normal == Y {
                [base, a, b]
            } else {
                [base, b, a]
            });
        }
    }
    u
}

#[test]
fn cylinder_sides_and_caps_have_separate_normals() {
    for sides in SIDES {
        let unit = cylinder(sides);
        let (wall, caps) = unit.vertices.split_at(2 * (usize::from(sides) + 1));
        assert_eq!(caps.len(), 2 * (usize::from(sides) + 1));
        assert_eq!(unit.indices.len(), 12 * usize::from(sides));
        for vertex in wall {
            let p = Vec3::from_array(vertex.position);
            assert_eq!(Vec3::from_array(vertex.normal), v(p.x, 0., p.z));
        }
        for vertex in caps {
            assert_eq!(
                Vec3::from_array(vertex.normal),
                Y * vertex.position[1].signum()
            );
        }
    }
}
