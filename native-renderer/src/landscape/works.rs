//! Use the radii, heads and spacing from industry_models.gd for the menu exhibit.
//! Assemble generic geometry only. Ignore ports, inventory and collision rules.
use super::mesh::{paint, radial, Mesh};
use glam::{vec3, Vec3};
use std::f32::consts::TAU;

const STEEL: u32 = 0xbac7c7;
const GRAPHITE: u32 = 0x40505a;
const BRASS: u32 = 0xe5a557;
const PIPE: u32 = 0x547272;

fn flange(mesh: &mut Mesh, at: Vec3, axis: Vec3, r: f32) {
    let d = axis * r * 0.27;
    mesh.tube(at - d, at + d, [r; 2], 20, paint(BRASS, 6));
    let u = axis.any_orthonormal_vector();
    for i in 0..8 {
        let angle = i as f32 * TAU / 8.;
        let p = at + (u * angle.cos() + axis.cross(u) * angle.sin()) * r * 0.8;
        mesh.tube(
            p - d * 1.4,
            p + d * 1.4,
            [r * 0.09; 2],
            6,
            paint(GRAPHITE, 5),
        );
    }
}

fn walkway(mesh: &mut Mesh, at: Vec3) {
    let frame = paint(GRAPHITE, 5);
    let rail = paint(BRASS, 6);
    // Annular maintenance deck and double rails with an opening for the front ladder.
    mesh.tube(at - Vec3::Y * 0.11, at, [1.8; 2], 48, frame);
    let post = |i: u32| at + radial(i as f32 * TAU / 20.) * 1.74;
    for i in 0..20 {
        if i == 5 {
            continue;
        }
        let p = post(i);
        mesh.tube(p, p + Vec3::Y * 0.77, [0.026; 2], 6, rail);
        if i != 4 {
            for h in [0.38, 0.77] {
                let rise = Vec3::Y * h;
                mesh.tube(p + rise, post(i + 1) + rise, [0.022; 2], 6, rail);
            }
        }
        if i % 2 == 0 {
            let foot = at.lerp(p, 0.72) - Vec3::Y * 0.61;
            mesh.tube(foot, p - Vec3::Y * 0.08, [0.04; 2], 6, frame);
        }
    }
}

pub(super) fn vessel(mesh: &mut Mesh, x: f32, tower: bool) {
    let base = if tower {
        vec3(x, 1.5, -3.5)
    } else {
        vec3(x, 1.5, -2.)
    };
    let at = |h| base + Vec3::Y * h;
    let steel = paint(STEEL, 5);
    let dark = paint(GRAPHITE, 5);
    let height = if tower { 10. } else { 5. };
    let shoulder = height - 0.45;
    mesh.tube(base, at(0.15), [1.47; 2], 48, dark);
    mesh.tube(at(0.15), at(shoulder), [1.37; 2], 64, steel);
    let mut radius = 1.37;
    for i in 0..6 {
        let angle = |j: u32| j as f32 * TAU / 24.;
        let next = (1.37 * angle(i + 1).cos()).max(0.025);
        mesh.tube(
            at(shoulder + 0.28 * angle(i).sin()),
            at(shoulder + 0.28 * angle(i + 1).sin()),
            [radius, next],
            64,
            steel,
        );
        radius = next;
    }
    mesh.tube(at(height - 0.19), at(height), [0.21; 2], 24, dark);
    for h in [0.18, shoulder - 0.1] {
        mesh.tube(at(h), at(h + 0.07), [1.42; 2], 64, dark);
    }
    for i in 1..if tower { 9 } else { 3 } {
        let h = if tower {
            i as f32 + 0.46
        } else {
            1.5 * i as f32
        };
        let c = if tower && i == 4 {
            paint(BRASS, 6)
        } else {
            dark
        };
        mesh.tube(
            at(h),
            at(h + if tower { 0.06 } else { 0.023 }),
            [1.397; 2],
            64,
            c,
        );
    }
    for h in (1..height as i32 - 1).step_by(3) {
        let dir = vec3(-0.8, 0., 0.6);
        let port = at(h as f32) + dir * 1.32;
        mesh.tube(port, port + dir * 0.18, [0.16; 2], 20, dark);
        flange(mesh, port + dir * 0.1, dir, 0.21);
    }
    // The small front gauge and needle are decorative.
    let dial = at(1.08) + vec3(-0.55, 0., 1.31);
    mesh.tube(dial - Vec3::Z * 0.2, dial, [0.15; 2], 24, dark);
    mesh.tube(
        dial,
        dial + Vec3::Z * 0.02,
        [0.12; 2],
        24,
        paint(0xfff7db, 5),
    );
    let pivot = dial + Vec3::Z * 0.03;
    mesh.tube(pivot, pivot + vec3(-0.066, 0.065, 0.), [0.016; 2], 6, dark);
    if tower {
        for h in [4.18, 9.28] {
            walkway(mesh, at(h));
        }
        mesh.tube(
            at(4.5) - Vec3::X,
            at(4.5) - Vec3::X * 1.8,
            [0.17; 2],
            24,
            dark,
        );
        flange(mesh, at(4.5) - Vec3::X * 1.68, Vec3::X, 0.25);
        let outlet = at(7.85) + Vec3::X * 2.06;
        let foot = base + Vec3::X * 2.06;
        mesh.tube(
            at(7.85) + Vec3::X,
            outlet + Vec3::X * 0.11,
            [0.115; 2],
            16,
            dark,
        );
        flange(mesh, at(7.85) + Vec3::X * 1.62, Vec3::X, 0.21);
        mesh.tube(foot, outlet + Vec3::Y * 0.1, [0.11; 2], 16, paint(PIPE, 5));
        for y in [0.18, 3.85, 7.38] {
            flange(mesh, foot + Vec3::Y * y, Vec3::Y, 0.19);
        }
    }
    // Attach ladder rails to the shell and extend handles above the top deck.
    let depth = if tower { 1.86 } else { 1.52 };
    let front = base + Vec3::Z * depth;
    for side in [-0.24, 0.24] {
        let rail = front + Vec3::X * side;
        mesh.tube(rail, rail + Vec3::Y * height, [0.035; 2], 8, dark);
        for i in 0..height as i32 {
            let p = rail + Vec3::Y * (0.27 + i as f32);
            mesh.tube(p, p - Vec3::Z * (depth - 1.3), [0.023; 2], 6, dark);
        }
    }
    for i in 1..(height / 0.29) as i32 - 1 {
        let p = front + Vec3::Y * (i as f32 * 0.29);
        mesh.tube(
            p - Vec3::X * 0.24,
            p + Vec3::X * 0.24,
            [0.024; 2],
            8,
            paint(BRASS, 6),
        );
    }
}

pub(super) fn foundation(mesh: &mut Mesh) {
    mesh.block(vec3(6., 1.25, -3.5), vec3(10., 0.5, 7.), paint(0xb5afa4, 7));
    let pipe = paint(PIPE, 5);
    for y in [2.2, 2.62] {
        mesh.tube(vec3(3.5, y, -1.5), vec3(8., y, -1.5), [0.1; 2], 16, pipe);
        for x in [4.2, 7.3] {
            flange(mesh, vec3(x, y, -1.5), Vec3::X, 0.19);
        }
    }
    mesh.tube(vec3(2.4, 6., -3.5), vec3(4., 6., -3.5), [0.1; 2], 16, pipe);
    mesh.tube(vec3(2.5, 6., -3.6), vec3(2.5, 6., -3.), [0.1; 2], 16, pipe);
    flange(mesh, vec3(2.5, 6., -3.27), Vec3::Z, 0.18);
}
