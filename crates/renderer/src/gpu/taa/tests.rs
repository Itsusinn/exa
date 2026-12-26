use super::*;
use crate::{actors::Actors, gpu::probe};
use anyhow::Context;
use exa_client_runtime::{controller::Camera, input::View};
use std::path::Path;

fn edge(r: &mut Renderer, reader: &probe::Reader, out: &Path) -> Result<()> {
    let shader = r.device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("temporal edge"),
        source: w::ShaderSource::Wgsl(
            r#"
        @vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
            return vec4f(vec2f(f32(i&1u),f32(i>>1u))*4.-1.,0.,1.);
        }
        @fragment fn pixel()->@location(0) vec4f { return vec4f(1.,1.,1.,0.6); }
        "#
            .into(),
        ),
    });
    let line = r
        .device
        .create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("disocclusion"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(r.format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
    for (i, (name, left, z)) in [("edge", 31, 0.5), ("blend", 32, 0.5), ("reject", 33, 0.25)]
        .into_iter()
        .enumerate()
    {
        let shot = reader.capture(out, name, [64, 64], |enc, c, d| {
            r.set_taa(Some(d))?;
            let aa = r.aa.taa_mut().unwrap();
            let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &aa.source,
                    depth_slice: None,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&line);
            pass.set_scissor_rect(left, 0, 64 - left, 64);
            pass.draw(0..3, 0..1);
            drop(pass);
            drop(enc.begin_render_pass(&w::RenderPassDescriptor {
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: d,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(z),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            }));
            let step = Step {
                current: Frame {
                    publication: None,
                    seconds: 0.,
                    fov: 72.,
                    eye: glam::Vec3::ZERO,
                    clip: glam::Mat4::IDENTITY,
                },
                transform: glam::Mat4::IDENTITY,
                count: i,
            };
            ensure!(aa.resolve(&r.queue, enc, c, step) == (i > 0));
            Ok(())
        })?;
        let (pixels, depth) = shot.split_at(64 * 64 * 4);
        ensure!(depth
            .as_chunks::<4>()
            .0
            .iter()
            .all(|v| f32::from_le_bytes(*v) == z));
        for (index, &[red, g, b, a]) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let x = (index % 64) as u32;
            ensure!(red == g && red == b && a == if x >= left { 153 } else { 255 });
            if i == 1 && x == 31 {
                ensure!(
                    (186..=189).contains(&red),
                    "Expected an equal linear-light blend, got {red}"
                );
            } else {
                ensure!(
                    red == if x >= left { 255 } else { 0 },
                    "Unexpected history at {name} pixel {index}"
                );
            }
        }
    }
    r.set_taa(None)
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10Q_DIR"]
fn reprojection_and_roaming() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10Q_DIR", "taa")?;
    let reader = probe::Reader::new(&r);
    edge(&mut r, &reader, &out)?;
    let mut game = probe::roaming(&mut r, &out)?;
    let actors = Actors::default();
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.07,
        },
        ..game.camera().context("Missing camera")?
    };
    r.set_sky(Default::default());
    probe::settle(&mut r, camera, std::io::stderr())?;
    let shot = |r: &mut Renderer, name: &str, size, camera, enabled: bool, history| {
        reader.capture(&out, name, size, |enc, color, depth| {
            r.set_msaa(1, size)?;
            r.set_fxaa(None)?;
            r.set_taa(enabled.then_some(depth))?;
            r.set_water_surface(depth, 0.)?;
            let (draw, _, _) = r.encode_world(
                enc,
                color,
                depth,
                WorldView {
                    camera,
                    size,
                    actors: &actors,
                    equipment: false,
                    seconds: 0.,
                },
            )?;
            ensure!(draw.temporal_history == history && draw.samples == 1);
            ensure!(draw.solid > 0 && draw.vegetation.pending == 0);
            Ok(())
        })
    };
    const SIZE: [u32; 2] = [1024, 640];
    const PLANE: usize = 1024 * 640 * 4;
    let off = shot(&mut r, "off", SIZE, camera, false, false)?;
    let mut prev = shot(&mut r, "first", SIZE, camera, true, false)?;
    ensure!(prev == off);
    let mut drift = Vec::new();
    for i in 1..=16 {
        let next = shot(&mut r, &format!("frame{i}"), SIZE, camera, true, true)?;
        let delta = prev[..PLANE]
            .iter()
            .zip(&next[..PLANE])
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum::<u64>();
        drift.push(delta);
        ensure!(next[PLANE..] != prev[PLANE..]);
        prev = next;
    }
    eprintln!("Static color change by frame: {drift:?}");
    ensure!(drift[0] > 10000 && drift[8..].iter().sum::<u64>() < drift[..8].iter().sum());
    let shifted = Camera {
        eye: [33.4, 13., 39.],
        ..camera
    };
    let moved = shot(&mut r, "shift", SIZE, shifted, true, true)?;
    ensure!(moved != prev);
    let cut = Camera {
        view: View {
            yaw: 0.33,
            ..camera.view
        },
        ..shifted
    };
    let changed = shot(&mut r, "cut", SIZE, cut, true, false)?;
    let small = shot(&mut r, "small", [640, 400], cut, true, false)?;
    ensure!(small == shot(&mut r, "small-off", [640, 400], cut, false, false)?);
    ensure!(changed == shot(&mut r, "cut-off", SIZE, cut, false, false)?);
    ensure!(off == shot(&mut r, "restored", SIZE, camera, true, false)?);
    r.set_fxaa(Some(SIZE))?;
    ensure!(matches!(r.aa, Antialiasing::Fxaa(_)));
    shot(&mut r, "restart", SIZE, camera, true, false)?;
    r.set_msaa(1, SIZE)?;
    r.set_fxaa(None)?;
    ensure!(matches!(r.aa, Antialiasing::Taa(_)));
    let _ = game.disconnect();
    r.reset(&mut game);
    ensure!(matches!(r.aa, Antialiasing::Off));
    r.faults.check()
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10Q_DIR"]
fn desktop_filter_switches_keep_only_consecutive_history() -> Result<()> {
    use exa_client_runtime::settings::Antialiasing::{Fxaa, Msaa4, Off, Taa};
    let (mut r, out) = probe::open_images("EXA_M10Q_DIR", "filter-switch")?;
    let reader = probe::Reader::new(&r);
    let size = [256, 128];
    let actors = Actors::default();
    let mut previous = Off;
    for (index, mode) in [Taa, Taa, Fxaa, Taa, Msaa4, Off, Taa]
        .into_iter()
        .enumerate()
    {
        reader.capture(&out, &format!("frame{index}"), size, |enc, color, depth| {
            // Match the desktop's setter order. A disabled filter must not release another's target.
            let samples = if mode == Msaa4 { 4 } else { 1 };
            r.set_msaa(samples, size)?;
            r.set_fxaa((mode == Fxaa).then_some(size))?;
            r.set_taa((mode == Taa).then_some(depth))?;
            let view = WorldView {
                camera: Camera {
                    eye: [0.; 3],
                    view: View { yaw: 0., pitch: 0. },
                    fov_degrees: 72.,
                },
                size,
                actors: &actors,
                equipment: false,
                seconds: 0.,
            };
            let (draw, _, _) = r.encode_world(enc, color, depth, view)?;
            ensure!(draw.samples == samples);
            ensure!(draw.fxaa_resolved == (mode == Fxaa));
            ensure!(draw.taa_resolved == (mode == Taa));
            ensure!(draw.temporal_history == (mode == Taa && previous == Taa));
            Ok(())
        })?;
        previous = mode;
    }
    Ok(())
}
