use super::*;
use crate::{
    actors::Actors,
    gpu::{probe, WorldView},
};
use anyhow::Context;
use exa_native_client::{controller::Camera, input::View};
use std::path::Path;

fn edges(r: &mut Renderer, out: &Path, reader: &probe::Reader) -> Result<()> {
    const SIZE: [u32; 2] = [256, 128];
    r.set_fxaa(Some(SIZE))?;
    let aa = r.fxaa.as_ref().unwrap();
    let shader = r.device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("edge pattern"),
        source: w::ShaderSource::Wgsl(
            r#"
            @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                return vec4f(vec2f(f32(i&1u),f32(i>>1u))*4.0-1.0,0.,1.);
            }
            @fragment fn fragment(@builtin(position) p: vec4f) -> @location(0) vec4f {
                let x = u32(p.x);
                let y = u32(p.y);
                return vec4f(vec3f(select(0., 1., x >= 32u + y/2u && x < 192u)), 0.6);
            }
        "#
            .into(),
        ),
    });
    let pattern = r
        .device
        .create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("steps"),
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
    let data = reader.capture(out, "edges", SIZE, |enc, color, depth| {
        let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &aa.source,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pattern);
        pass.draw(0..3, 0..1);
        drop(pass);
        drop(enc.begin_render_pass(&w::RenderPassDescriptor {
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.5),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        aa.resolve(enc, color);
        Ok(())
    })?;
    let (pixels, z) = data.split_at(256 * 128 * 4);
    ensure!(z
        .as_chunks::<4>()
        .0
        .iter()
        .all(|v| f32::from_le_bytes(*v) == 0.5));
    let mut blended = 0;
    for (i, &[red, g, b, alpha]) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let x = i % 256;
        let edge = 32 + i / 256 / 2;
        ensure!(red == g && red == b && alpha == 153);
        if x == edge || x + 1 == edge {
            blended += usize::from((1..255).contains(&red));
        } else {
            ensure!(
                red == if (edge..192).contains(&x) { 255 } else { 0 },
                "Unexpected blur at {i}, value {red}"
            );
        }
    }
    eprintln!("Blended staircase pixels: {blended}");
    ensure!(blended >= 120);
    Ok(())
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10O_DIR"]
fn edges_and_roaming() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10O_DIR", "fxaa")?;
    let reader = probe::Reader::new(&r);
    let mut game = probe::roaming(&mut r, &out)?;
    let actors = Actors::new(true, true);
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.07,
        },
        ..game.camera().context("Missing roaming camera")?
    };
    r.set_sky(Default::default());
    probe::settle(&mut r, camera, std::io::stderr())?;
    let shot = |r: &mut Renderer, name: &str, size| {
        reader.capture(&out, name, size, |enc, color, depth| {
            r.set_water_surface(Some(depth), 0.)?;
            let (draws, items, _) = r.encode_world(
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
            ensure!(draws.photo == draws.solid && draws.solid > 0);
            ensure!(draws.vegetation.pending == 0 && draws.vegetation.uploads == 0);
            eprintln!("{name} {draws:?} {items:?}");
            Ok(())
        })
    };
    const SIZE: [u32; 2] = [1024, 640];
    const PLANE: usize = 1024 * 640 * 4;
    let off = shot(&mut r, "off", SIZE)?;
    edges(&mut r, &out, &reader)?;
    let before = r.fxaa.as_ref().unwrap().pipeline.clone();
    ensure!(r.set_fxaa(Some([0, 1])).is_err());
    r.set_fxaa(Some(SIZE))?;
    ensure!(r.fxaa.as_ref().unwrap().pipeline == before);
    let on = shot(&mut r, "on", SIZE)?;
    ensure!(off[PLANE..] == on[PLANE..]);
    let delta = off[..PLANE]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(on[..PLANE].as_chunks::<4>().0)
        .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(x, y)| x.abs_diff(*y) > 5))
        .count();
    eprintln!("Changed pixels above five levels: {delta}");
    ensure!((1000..PLANE / 8).contains(&delta));
    let original = r.fxaa.as_ref().unwrap().source.clone();
    r.set_fxaa(Some(SIZE))?;
    ensure!(r.fxaa.as_ref().unwrap().source == original);
    ensure!(shot(&mut r, "repeat", SIZE)? == on);
    r.set_fxaa(Some([640, 399]))?;
    ensure!(r.fxaa.as_ref().unwrap().source != original);
    shot(&mut r, "small", [640, 399])?;
    r.set_fxaa(None)?;
    ensure!(r.fxaa.is_none() && shot(&mut r, "restored", SIZE)? == off);
    r.set_fxaa(Some(SIZE))?;
    let _ = game.disconnect();
    r.reset(&mut game);
    ensure!(r.fxaa.is_none());
    r.faults.check()
}
