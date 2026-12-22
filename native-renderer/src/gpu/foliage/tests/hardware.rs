//! Equivalent coverage probes to vegetation_shader.gd, isolating distance from perspective.
use super::*;
use crate::gpu::{probe, Camera, Horizon, MaterialOptions, Renderer, DEPTH};
use crate::Projection;
use anyhow::{ensure, Result};
use exa_native_client::input::View;
use glam::camera::rh::proj::directx;
use std::path::Path;

struct Shot {
    kind: Kind,
    phase: f32,
    v4: bool,
    depth: f32,
    time: f32,
}

fn mask(r: &mut Renderer, out: &Path, name: &str, shot: Shot) -> Result<Vec<bool>> {
    let Shot {
        kind,
        phase,
        v4,
        depth,
        time,
    } = shot;
    let camera = Camera {
        eye: [0., 0.16, depth],
        view: View { yaw: 0., pitch: 0. },
        fov_degrees: 72.,
    };
    let mut p = Projection::new(camera, [320; 2])?;
    p.clip_from_relative = directx::orthographic(-0.325, 0.325, -0.325, 0.325, 60., 0.1);
    let groups = vec![(ASSETS[kind as usize].0, vec![[0.; 3]])];
    let sel = &mut r.foliage.selection;
    sel.select(std::iter::once((ticket(1), 0, &groups)), p.eye, v4);
    settle(sel);
    ensure!(sel.live.len() == 1);
    let slot = sel.live.values().next().unwrap().slot;
    let mut row = instance([0.; 3], kind);
    row[4..].copy_from_slice(&[0., 1., phase, 0.5]);
    r.queue.write_buffer(
        &r.foliage.instances,
        slot as u64 * (PER_BATCH * size_of::<Instance>()) as u64,
        bytemuck::cast_slice(&row),
    );
    r.lighting.wind_seconds = time;
    let pipes = &r.pipelines;
    pipes.set_camera(
        &r.queue,
        &p,
        MaterialOptions {
            v4,
            ..Default::default()
        }
        .bits(),
        Horizon::Clear,
        &r.lighting,
        &r.weather,
    );
    let data = probe::Reader::new(r).capture(out, name, [320; 2], |enc, c, d| {
        ensure!(d.texture().format() == DEPTH);
        let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: c,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                    store: w::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: d,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &pipes.camera, &[]);
        pass.set_bind_group(1, &r.shadows.group, &[]);
        let stats = r
            .foliage
            .draw(&mut pass, &pipes.foliage, |b| p.intersects(b));
        ensure!(stats.calls == 1 && stats.submitted == 1);
        Ok(())
    })?;
    let (rgba, z) = data.split_at(320 * 320 * 4);
    let occupied: Vec<_> = rgba.as_chunks::<4>().0.iter().map(|c| c[3] > 127).collect();
    ensure!(occupied.iter().copied().eq(z
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b) > 0.)));
    Ok(occupied)
}

#[test]
#[ignore = "Requires exclusive Vulkan and EXA_M10I_DIR"]
fn wind_and_fade() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10I_DIR", "foliage")?;
    let area = |s: &[bool]| s.iter().filter(|v| **v).count();
    let mut frame = |name, depth, time| {
        mask(
            &mut r,
            &out,
            name,
            Shot {
                kind: Grass,
                phase: 0.,
                v4: false,
                depth,
                time,
            },
        )
    };
    let a = frame("grass", 30., 0.)?;
    let b = frame("gust", 30., 0.7)?;
    let middle = frame("fade", 39., 0.7)?;
    let end = frame("limit", 46., 0.7)?;
    let changed = a.iter().zip(&b).filter(|(a, b)| a != b).count();
    let sizes = [area(&a), area(&b), area(&middle), area(&end)];
    eprintln!("V3 grass coverage {sizes:?} wind={changed}");
    ensure!(changed > 0 && sizes[1] > sizes[2] && sizes[2] > 0 && sizes[3] == 0);
    for (kind, limit) in [(Grass, 40.), (Pine, 42.)] {
        let mut sizes = Vec::new();
        for (i, (depth, phase)) in [
            (20., 0.),
            (limit - 9., 0.),
            (limit, 0.),
            (limit, 1.),
            (limit + 4., 1.),
        ]
        .into_iter()
        .enumerate()
        {
            sizes.push(area(&mask(
                &mut r,
                &out,
                &format!("{kind:?}-{i}"),
                Shot {
                    kind,
                    phase,
                    v4: true,
                    depth,
                    time: 0.,
                },
            )?));
        }
        eprintln!("V4 {kind:?} coverage {sizes:?}");
        ensure!(
            sizes[0] > sizes[1]
                && sizes[1] > sizes[3]
                && sizes[3] > 0
                && sizes[2] == 0
                && sizes[4] == 0
        );
    }
    let rock = |time| Shot {
        kind: Pebble,
        phase: 0.5,
        v4: true,
        depth: 20.,
        time,
    };
    let first = mask(&mut r, &out, "pebble", rock(0.))?;
    ensure!(area(&first) > 0 && first == mask(&mut r, &out, "pebble-still", rock(0.7))?);
    r.faults.check()
}
