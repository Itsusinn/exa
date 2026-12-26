use super::*;
use crate::{
    actors::Actors,
    gpu::{probe, WorldView},
};
use anyhow::ensure;
use exa_client_runtime::{controller::Camera, input::View, settings::Shadow};

#[test]
fn history_requires_the_same_destination_and_source() {
    let source = Destination {
        key: (3, 7, Some(9)),
        feet: Vec3::new(-32., 10., 2.),
    };
    let mut next = source;
    for axis in 0..3 {
        next.feet = source.feet;
        next.feet[axis] -= 15.9;
        assert!(next.follows(source));
        next.feet[axis] = source.feet[axis] + 16.;
        assert!(!next.follows(source));
    }
    next = source;
    next.key.2 = None;
    assert!(!next.follows(source));
    next = source;
    next.key.1 += 1;
    assert!(!next.follows(source));
    next = source;
    next.key.0 += 1;
    assert!(!next.follows(source));
}

// Test one world-space probe at a negative X coordinate. Positive half
// floats sort by their raw bits, so this does not need a half codec.
fn cell(r: &mut Renderer, reader: &probe::Reader, material: u8, ceiling: bool) -> Result<[u16; 4]> {
    let v = r.indirect.as_mut().unwrap();
    v.history.as_mut().unwrap().sample = None;
    let mut tags = [[0i32; 4]; 512];
    let slot = cache::slot([-16, 0, 0]);
    tags[slot] = [-16, 0, 0, 1];
    let mut blocks = [0u8; 4096];
    blocks[..2048].fill(material);
    if ceiling {
        blocks[2304..].fill(material);
        for i in [8 + 16 * 7, 8 + 16 * 9, 7 + 16 * 8, 9 + 16 * 8] {
            blocks[2048 + i] = material;
        }
    }
    r.queue
        .write_buffer(&v.blocks, 0, bytemuck::cast_slice(&tags));
    r.queue
        .write_buffer(&v.blocks, cache::HEADER + 4096 * slot as u64, &blocks);
    let mut light = r.lighting.light;
    light[..3].copy_from_slice(&[0., 1., 0.]);
    let mut sample = Vec::new();
    for i in 0..16 {
        let encode = |v: &mut Volume, encoder: &mut w::CommandEncoder| {
            v.encode(&r.queue, encoder, Vec3::new(-8., 8., 8.), &light)
        };
        if i != 15 {
            let mut encoder = r.device.create_command_encoder(&Default::default());
            encode(v, &mut encoder);
            ensure!(r.queue.submit([encoder.finish()]).is_some());
            continue;
        }
        sample = reader.read(8, |encoder, buffer| {
            encode(v, encoder);
            let texture = v.maps[v.read].texture();
            let mut source = texture.as_image_copy();
            source.origin = w::Origin3d {
                x: 24,
                y: 24,
                z: 24,
            };
            encoder.copy_texture_to_buffer(
                source,
                w::TexelCopyBufferInfo {
                    buffer,
                    layout: Default::default(),
                },
                w::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            Ok(())
        })?;
    }
    let values = std::array::from_fn(|i| u16::from_le_bytes([sample[2 * i], sample[2 * i + 1]]));
    eprintln!("material={material} covered={ceiling} probe={values:?}");
    ensure!(values[3] > 0x3bf0 && values[..3].iter().all(|&x| (0x2800..0x4000).contains(&x)));
    Ok(values)
}

#[test]
#[ignore = "Requires hardware Vulkan and a fresh EXA_M10W_DIR"]
fn disconnect_retires_the_last_sample_without_disabling_lighting() -> Result<()> {
    let (mut r, out) = probe::open_images("EXA_M10W_DIR", "indirect-disconnect")?;
    let reader = probe::Reader::new(&r);
    r.set_shadows(Some(Shadow::High))?;
    r.set_indirect(true)?;
    let mut game = probe::roaming(&mut r, &out)?;
    let _ = r.update(&mut game)?;
    ensure!(r.indirect_ready(&game) && !r.diffuse(true).0.active);
    cell(&mut r, &reader, 1, false)?;
    ensure!(r.diffuse(true).0.frame == 16);
    let _ = game.disconnect();
    let _ = r.update(&mut game)?;
    ensure!(r.indirect.is_some() && !r.indirect_ready(&game));
    ensure!(!r.diffuse(true).0.active);
    r.faults.check()
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10W_DIR"]
fn roaming_bounce() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10W_DIR", "indirect")?;
    let reader = probe::Reader::new(&r);
    r.set_shadows(Some(Shadow::High))?;
    r.set_indirect(true)?;
    let mut game = probe::roaming(&mut r, &out)?;
    if !r.indirect_ready(&game) {
        let _ = r.update(&mut game)?;
    }
    ensure!(r.indirect_ready(&game));
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.55,
        },
        fov_degrees: 72.,
    };
    probe::settle(&mut r, camera, std::io::stderr())?;
    let actors = Actors::default();
    const SIZE: [u32; 2] = [640, 400];
    const PLANE: usize = 640 * 400 * 4;
    let shot = |r: &mut Renderer, name: &str, expected: u32| {
        reader.capture(&out, name, SIZE, |enc, c, d| {
            r.set_water_surface(d, 0.)?;
            let (scene, _, _) = r.encode_world(
                enc,
                c,
                d,
                WorldView {
                    camera,
                    size: SIZE,
                    actors: &actors,
                    seconds: 0.,
                    equipment: false,
                },
            )?;
            let s = scene.indirect;
            eprintln!("{name} {s:?}");
            ensure!(s.active == (expected > 0) && s.frame == expected);
            if expected <= 1 {
                ensure!(s.blend == 0.)
            }
            if expected > 36 {
                ensure!(s.blend == 1.)
            }
            Ok(())
        })
    };
    let direct = shot(&mut r, "direct", 1)?;
    ensure!(r.diffuse(true).0.uploads == 128);
    let _ = r.update(&mut game)?;
    ensure!(r.diffuse(true).0.uploads == 0);
    for frame in 2..=61 {
        if matches!(frame, 2 | 4 | 13 | 25 | 37 | 61) {
            let image = shot(&mut r, &format!("step-{frame}"), frame)?;
            ensure!(image[PLANE..] == direct[PLANE..]);
            let changed = image[..PLANE]
                .iter()
                .zip(&direct)
                .filter(|(a, b)| a.abs_diff(**b) > 5)
                .count();
            eprintln!("changed components={changed}");
            if frame >= 37 {
                ensure!(changed > 5000);
            }
        } else {
            let mut encoder = r.device.create_command_encoder(&Default::default());
            r.indirect.as_mut().unwrap().encode(
                &r.queue,
                &mut encoder,
                camera.eye.into(),
                &r.lighting.light,
            );
            ensure!(r.queue.submit([encoder.finish()]).is_some());
        }
    }
    r.set_indirect(false)?;
    ensure!(!r.indirect_ready(&game) && shot(&mut r, "off", 0)? == direct);
    r.set_indirect(true)?;
    r.set_shadows(Some(Shadow::Low))?;
    r.set_shadows(Some(Shadow::High))?;
    let _ = r.update(&mut game)?;
    ensure!(shot(&mut r, "restart", 1)? == direct);
    let sky = cell(&mut r, &reader, 0, false)?;
    let grass = cell(&mut r, &reader, 1, false)?;
    let soil = cell(&mut r, &reader, 2, false)?;
    let cave = cell(&mut r, &reader, 3, true)?;
    ensure!(grass[1] > sky[1] && grass[1] > grass[0] && soil[0] > soil[1] && soil[0] > grass[0]);
    ensure!(cave[..3].iter().all(|&x| x < 0x3000));
    r.reset(&mut game);
    ensure!(!r.indirect_ready(&game));
    r.faults.check()
}
