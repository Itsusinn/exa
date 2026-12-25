use super::*;
use crate::{
    actors::Actors,
    gpu::{probe, WorldView},
};
use anyhow::Context;
use exa_native_client::{controller::Camera, input::View};
use std::path::Path;

fn coverage(r: &Renderer, out: &Path, reader: &probe::Reader) -> Result<()> {
    let m = r.msaa.as_ref().unwrap();
    let shader = r.device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("partial sample mask"),
        source: w::ShaderSource::Wgsl(
            r#"
            @vertex fn vertex(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
                return vec4f(vec2f(f32(i&1u),f32(i>>1u))*4.0-1.0,0.75,1.);
            }
            @fragment fn fragment() -> @location(0) vec4f {
                return vec4f(1.0);
            }
        "#
            .into(),
        ),
    });
    let masks = [1, 2, 4, 8, 3, 7, 15];
    let pipes = masks.map(|mask| {
        r.device
            .create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some("sample coverage pattern"),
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
                    targets: &[Some(crate::gpu::tone::HDR.into())],
                }),
                primitive: Default::default(),
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(w::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: w::MultisampleState {
                    count: m.count,
                    mask,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
    });
    r.faults.check()?;
    eprintln!("Testing fixed {}x coverage masks", m.count);
    let data = reader.capture(
        out,
        &format!("mask-{}", m.count),
        m.size,
        |enc, color, depth| {
            let target = r.tone.target(&r.device, color, None)?;
            let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &m.color,
                    resolve_target: Some(&target.view),
                    depth_slice: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &m.depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(0.25),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            for (i, pipe) in pipes.iter().enumerate() {
                pass.set_pipeline(pipe);
                pass.set_scissor_rect((i as u32 + 1) * 32, 0, 32, m.size[1]);
                pass.draw(0..3, 0..1);
            }
            drop(pass);
            m.resolve_depth(enc, depth);
            r.tone.resolve(enc, &target, color);
            Ok(())
        },
    )?;
    let (colors, z) = data.split_at(data.len() / 2);
    let mut samples = [None; 5];
    for (i, (&[red, g, b, alpha], d)) in colors
        .as_chunks::<4>()
        .0
        .iter()
        .zip(z.as_chunks::<4>().0)
        .enumerate()
    {
        let stripe = i % m.size[0] as usize / 32;
        let mask = if stripe == 0 { 0 } else { masks[stripe - 1] };
        let hits = (mask & ((1u64 << m.count) - 1)).count_ones() as usize;
        ensure!(red == g && red == b && alpha == 255);
        ensure!(*samples[hits].get_or_insert(red) == red);
        ensure!(
            f32::from_le_bytes(*d) == if hits == 0 { 0.25 } else { 0.75 },
            "Incorrect nearest sample at {i}"
        );
    }
    let levels: Vec<_> = samples.into_iter().flatten().collect();
    eprintln!("{} samples: {levels:?}", m.count);
    ensure!(
        levels.len() == m.count as usize + 1
            && levels[0] == 0
            && levels.last() == Some(&255)
            && levels.windows(2).all(|n| n[0] < n[1])
    );
    Ok(())
}

#[test]
#[ignore = "Requires guarded Vulkan with native 2x and 4x MSAA and a fresh EXA_M10P_DIR"]
fn coverage_and_world() -> Result<()> {
    let (mut r, out) = probe::open_with("EXA_M10P_DIR", "msaa", EXTENDED)?;
    let reader = probe::Reader::new(&r);
    let mut game = probe::roaming(&mut r, &out)?;
    r.prepare_msaa()?;
    ensure!(r.msaa.is_none() && r.programs.iter().all(Option::is_some));
    let reference = [r.program(2)?, r.program(4)?];
    r.prepare_msaa()?;
    let actors = Actors::new(true, true);
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.07,
        },
        ..game.camera().context("Missing roaming camera")?
    };
    probe::settle(&mut r, camera, std::io::stderr())?;
    r.set_sky(Default::default());
    const SIZE: [u32; 2] = [1024, 640];
    const PLANE: usize = 1024 * 640 * 4;
    let shot = |r: &mut Renderer, name: &str, optical: bool| {
        reader.capture(&out, name, SIZE, |enc, c, d| {
            r.set_water_surface(optical.then_some(d), 0.)?;
            let (draw, items, _) = r.encode_world(
                enc,
                c,
                d,
                WorldView {
                    camera,
                    size: SIZE,
                    actors: &actors,
                    equipment: false,
                    seconds: 0.,
                },
            )?;
            ensure!(draw.samples == r.msaa.as_ref().map_or(1, |m| m.count));
            ensure!(
                draw.solid > 0 && draw.solid == draw.photo && items.drops == 1 && draw.water == 0
            );
            ensure!(
                draw.vegetation.calls > 0
                    && draw.vegetation.uploads == 0
                    && draw.vegetation.pending == 0
            );
            Ok(())
        })
    };
    ensure!(r.set_msaa(3, SIZE).is_err());
    let base = shot(&mut r, "off", true)?;
    let mut prev = base.clone();
    for count in [2, 4] {
        r.set_msaa(count, [256, 17])?;
        coverage(&r, &out, &reader)?;
        let scene = r.msaa.as_ref().unwrap().scene.photo.clone();
        r.set_msaa(count, SIZE)?;
        ensure!(r.msaa.as_ref().unwrap().scene.photo == scene);
        let a = shot(&mut r, &format!("split-{count}"), true)?;
        let b = shot(&mut r, &format!("opaque-{count}"), false)?;
        ensure!(a == b, "Split pass changed a dry view");
        let differences = |x: &[u8], y: &[u8]| {
            x.as_chunks::<4>()
                .0
                .iter()
                .zip(y.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count()
        };
        let color = differences(&a[..PLANE], &prev[..PLANE]);
        let depth = differences(&a[PLANE..], &prev[PLANE..]);
        eprintln!("{count}x changed {color} colors and {depth} depths");
        ensure!(color > 1000 && depth > 1000);
        prev = a;
    }
    r.set_fxaa(Some(SIZE))?;
    ensure!(r.msaa.is_none());
    r.set_msaa(4, SIZE)?;
    ensure!(r.fxaa.is_none());
    ensure!(shot(&mut r, "repeat", true)? == prev);
    for (count, (scene, resolve)) in [2, 4].into_iter().zip(reference) {
        r.set_msaa(count, SIZE)?;
        let current = r.msaa.as_ref().unwrap();
        ensure!(std::sync::Arc::ptr_eq(&scene, &current.scene) && resolve == current.resolve);
    }
    r.set_msaa(1, SIZE)?;
    ensure!(r.msaa.is_none() && shot(&mut r, "restored", true)? == base);
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}
