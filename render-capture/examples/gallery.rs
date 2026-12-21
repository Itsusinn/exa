//! CPU geometry acceptance only. Does not test facing, depth or pixel coverage.
use anyhow::{ensure, Context, Result};
use exa_render_capture::Dataset;
use exa_render_replay::Pose;
use std::collections::BTreeSet;

fn inside(pose: Pose, t: [f32; 3], p: [f32; 3]) -> bool {
    // Gallery yaw is zero. Inverse camera pitch, 1280 x 800 vertical FOV.
    let [x, y, z] = std::array::from_fn(|i| p[i] + t[i] - pose.eye[i]);
    let (s, c) = pose.pitch.sin_cos();
    let depth = s * y - c * z;
    let half_height = depth * (0.5 * pose.fov_y_deg.to_radians()).tan();
    (0.05..=2048.).contains(&depth)
        && x.abs() <= half_height * 1.6
        && (c * y + s * z).abs() <= half_height
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let data = Dataset::load(args.next().context("missing capture directory")?)?;
    let g = data.load_gallery(args.next().context("missing gallery directory")?)?;
    println!(
        "{} {:?} v5={} surface_detail={}",
        g.capture_id, g.key, g.v5_enabled, g.surface_detail
    );
    let mut materials = BTreeSet::new();
    let mut vertices = 0;
    let mut triangles = 0;
    let mut surfaces = 0;
    let mut with_uv = 0;
    for mesh in &g.meshes {
        for s in &mesh.surfaces {
            materials.insert(&s.material.name);
            vertices += s.positions.len();
            triangles += s.triangles().len();
            surfaces += 1;
            with_uv += usize::from(!s.uv.is_empty());
        }
    }
    println!("meshes={} surfaces={surfaces} with_uv={with_uv} vertices={vertices} triangles={triangles} materials={materials:?}", g.meshes.len());
    let mut total = 0;
    let mut contained = 0;
    for (i, instance) in g.instances.iter().enumerate() {
        let mesh = &g.meshes[instance.mesh];
        let mut count = 0;
        for surface in &mesh.surfaces {
            total += surface.triangles().len();
            count += surface
                .triangles()
                .filter(|tri| {
                    tri.iter()
                        .all(|&j| inside(g.key.pose, instance.translation, surface.positions[j]))
                })
                .count();
        }
        println!("instance={i} kind={} fully_inside={count}", mesh.kind);
        ensure!(
            count > 0,
            "instance {i} has no complete triangle in the frustum"
        );
        contained += count;
    }
    println!(
        "instances={} fully_inside={contained}/{total}",
        g.instances.len()
    );
    Ok(())
}
