use super::*;
use crate::{
    actors::Actors,
    gpu::{Camera, Renderer, WorldView, DEPTH},
    Projection,
};
use anyhow::Context;
use exa_native_client::input::View;
use std::path::Path;

const SIZE: [u32; 2] = [192, 128];

pub(super) fn sample(
    r: &Renderer,
    reader: &probe::Reader,
    out: &Path,
    name: &str,
    kind: u32,
    effect: Option<bool>,
) -> Result<Vec<u8>> {
    let device = &r.device;
    let shader = device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("screen space depth profiles"),
        source: w::ShaderSource::Wgsl(
            r#"
        struct Vertex {
            @builtin(position) clip: vec4f,
            @location(0) @interpolate(flat) kind: u32,
        }
        @vertex fn vertex(@builtin(vertex_index) i:u32, @builtin(instance_index) kind:u32) -> Vertex {
            return Vertex(vec4f(vec2f(f32(i&1u),f32(i>>1u))*4.-1.,0.5,1.), kind);
        }
        struct Sample {
            @location(0) color: vec4f,
            @location(1) ambient: vec4f,
            @builtin(frag_depth) depth: f32,
        }
        @fragment fn fragment(v: Vertex) -> Sample {
            if v.kind >= 3u {
                // A floor one meter below the eye, a wall five meters ahead.
                let y = v.clip.y - 64.;
                let focal = 64. / tan(radians(36.));
                let floor_z = focal / max(y, 0.001);
                if floor_z < 5. {
                    let rough = v.kind == 4u;
                    return Sample(vec4f(0.24,0.24,0.24,1.), vec4f(0.,0.,0.,select(0.2,1.,rough)), 0.05/floor_z);
                }
                let mark = abs(v.clip.x - 96.) < 28. && y < -3. && y > -22.;
                let color = select(vec3f(0.2), vec3f(2.,0.,0.), mark);
                return Sample(vec4f(color,1.),vec4f(0.,0.,0.,1.),select(0.01,0.,v.kind == 5u));
            }
            let gap = select(0.15, 1., v.kind == 1u);
            let z = select(4., 4.-gap, v.clip.x >= 96.);
            let ambient = select(0.18, 0., v.kind == 2u);
            return Sample(vec4f(0.25,0.25,0.25,1.), vec4f(vec3f(ambient),1.), 0.05 / z);
        }"#
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("surface samples"),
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
            targets: &attachments(HDR, false),
        }),
        primitive: Default::default(),
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(w::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let p = Projection::new(
        Camera {
            eye: [0.; 3],
            view: View { yaw: 0., pitch: 0. },
            fov_degrees: 72.,
        },
        SIZE,
    )?;
    r.pipelines
        .set_camera(&r.queue, &p, 0, r.active_horizon(), &r.lighting, &r.weather);
    reader.capture(out, name, SIZE, |enc, c, d| {
        let target = r.tone.target(
            device,
            c,
            effect.map(|reflect| (d, &r.pipelines.uniform, reflect)),
        )?;
        let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &target.colors(None, false, true),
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
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, kind..kind + 1);
        drop(pass);
        r.tone.trace(enc, &target);
        r.tone.resolve(enc, &target, c);
        Ok(())
    })
}

// Isolate the depth profiles in different frames so diagonal taps cannot
// cross from the wide gap into the near step.
fn step(r: &Renderer, reader: &probe::Reader, out: &Path) -> Result<()> {
    let capture = |name: &str, active: bool, kind: u32| {
        sample(r, reader, out, name, kind, active.then_some(false))
    };
    for (kind, label) in [(1, "gap"), (2, "direct")] {
        let off = capture(&format!("{label}-base"), false, kind)?;
        let on = capture(label, true, kind)?;
        ensure!(on == off, "False contact for {label}");
    }
    let base = capture("flat", false, 0)?;
    let shade = capture("step", true, 0)?;
    let plane = (SIZE[0] * SIZE[1] * 4) as usize;
    ensure!(base[plane..] == shade[plane..], "Step depth changed");
    let mut dark = 0;
    for (i, (a, b)) in base[..plane]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shade[..plane].as_chunks::<4>().0)
        .enumerate()
    {
        let (x, y) = (i % 192, i / 192);
        if !(90..96).contains(&x) || y == 0 || y == 127 {
            ensure!(a == b, "False contact at ({x},{y}): {a:?} -> {b:?}");
        } else {
            ensure!(
                b[0] <= a[0] && b[0] == b[1] && b[1] == b[2] && b[3] == 255,
                "Unexpected shade at ({x},{y}): {a:?} -> {b:?}"
            );
            dark += usize::from(a[0] - b[0] >= 3);
        }
    }
    eprintln!("Nearby step: {dark} contact pixels");
    ensure!(dark > 200);
    Ok(())
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M11I_DIR"]
fn corners_and_roaming() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M11I_DIR", "contacts")?;
    let reader = probe::Reader::new(&r);
    r.omit_reflections = true;
    step(&r, &reader, &out)?;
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
    probe::settle(&mut r, camera, std::io::stderr())?;
    r.set_sky(Default::default());
    const SIZE: [u32; 2] = [1024, 640];
    const PLANE: usize = 1024 * 640 * 4;
    for count in [1, 4] {
        r.set_msaa(count, SIZE)?;
        let mut capture = |name: &str, active: bool| {
            r.omit_contacts = !active;
            reader.capture(&out, &format!("{name}-{count}"), SIZE, |enc, c, d| {
                r.set_water_surface(Some(d), 0.)?;
                let (draw, items, _) = r.encode_world(
                    enc,
                    c,
                    d,
                    WorldView {
                        camera,
                        actors: &actors,
                        equipment: false,
                        size: SIZE,
                        seconds: 0.,
                    },
                )?;
                ensure!(
                    draw.screen_contacts == active
                        && draw.samples == count
                        && draw.photo > 0
                        && draw.vegetation.calls > 0
                        && items.drops > 0
                );
                Ok(())
            })
        };
        let base = capture("base", false)?;
        let shaded = capture("shaded", true)?;
        ensure!(base[PLANE..] == shaded[PLANE..]);
        let mut dim = 0;
        for p in (0..PLANE).step_by(4) {
            ensure!(base[p + 3] == shaded[p + 3]);
            if base[PLANE + p..PLANE + p + 4] == [0; 4] {
                ensure!(base[p..p + 4] == shaded[p..p + 4]);
            }
            dim += usize::from(base[p + 1].saturating_sub(shaded[p + 1]) > 2);
        }
        eprintln!("{count}x roaming: {dim} contact pixels");
        ensure!(dim > 500 && dim < PLANE / 8);
        ensure!(shaded == capture("repeat", true)?);
        ensure!(base == capture("off", false)?);
    }
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}
