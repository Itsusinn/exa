use super::*;
use crate::{
    actors::Actors,
    gpu::{probe, WorldView},
};
use exa_native_client::{
    controller::Camera,
    input::View,
    settings::Shadow,
    weather::{Sky, Weather},
};

const SIZE: [u32; 2] = [1024, 640];
const PLANE: usize = 1024 * 640 * 4;

fn changes(base: &[u8], shadow: &[u8]) -> Result<usize> {
    ensure!(
        base[PLANE..] == shadow[PLANE..],
        "Lighting changed scene depth"
    );
    let mut dim = 0;
    for (a, b) in base[..PLANE]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shadow[..PLANE].as_chunks::<4>().0)
    {
        ensure!(a[3] == b[3]);
        ensure!(
            (0..3).all(|i| b[i] <= a[i].saturating_add(1)),
            "Light leak {a:?} to {b:?}"
        );
        dim += usize::from((0..3).any(|i| a[i].saturating_sub(b[i]) > 5));
    }
    Ok(dim)
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10R_DIR"]
fn directional_light() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10R_DIR", "shadows")?;
    let reader = probe::Reader::new(&r);
    let mut game = probe::roaming(&mut r, &out)?;
    let actors = Actors::new(true, true);
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.07,
        },
        ..game.camera().context("Missing camera")?
    };
    r.install_equipment(Arc::new(Library::load()?))?;
    probe::settle(&mut r, camera, std::io::stderr())?;
    let shot = |r: &mut Renderer, name: &str, level: Option<Shadow>, sky: Sky| {
        r.set_shadows(level)?;
        r.set_sky(sky);
        reader.capture(&out, name, SIZE, |enc, c, d| {
            r.set_water_surface(Some(d), 0.)?;
            let camera = if name.starts_with("floor") {
                Camera {
                    view: View {
                        pitch: -0.55,
                        ..camera.view
                    },
                    ..camera
                }
            } else {
                camera
            };
            let (draw, _, equipment) = r.encode_world(
                enc,
                c,
                d,
                WorldView {
                    camera,
                    size: SIZE,
                    actors: &actors,
                    equipment: true,
                    seconds: 0.,
                },
            )?;
            let stats = draw.shadows;
            let layers = level.map_or(0, |s| usize::from(s.cascades().0));
            eprintln!("{name} {stats:?} {equipment:?}");
            ensure!(stats.layers as usize == layers);
            for i in 0..4 {
                ensure!((stats.terrain[i] > 0) == (i < layers));
                ensure!(stats.machines[i] == if i < layers { equipment.solid_calls } else { 0 });
            }
            if name == "preview" {
                ensure!(equipment.preview_parts > 0 && equipment.solid_parts == 0)
            }
            if name == "tank" {
                ensure!(equipment.solid_parts > 0 && equipment.preview_parts == 0)
            }
            Ok(())
        })
    };
    let sun = Sky::default();
    let base = shot(&mut r, "off", None, sun)?;
    let high = Some(Shadow::High);
    for (name, level) in [
        ("low", Shadow::Low),
        ("medium", Shadow::Medium),
        ("high", Shadow::High),
        ("ultra", Shadow::Ultra),
    ] {
        let shaded = shot(&mut r, name, Some(level), sun)?;
        let dim = changes(&base, &shaded)?;
        eprintln!("{name} darker pixels: {dim}");
        ensure!((2000..PLANE / 8).contains(&dim));
    }
    let moon = Sky::from(Weather {
        seconds: 72000.,
        cloud: 0.,
        wind: 0.,
        rain: 0.,
        snow: 0.,
        wetness: 0.,
    });
    ensure!(moon.moon);
    let bare = shot(&mut r, "moon-off", None, moon)?;
    let night = shot(&mut r, "moon", high, moon)?;
    let dim = changes(&bare, &night)?;
    eprintln!("Moon darker pixels: {dim}");
    ensure!(dim > 1000);
    ensure!(base == shot(&mut r, "reset", None, sun)?);
    r.set_msaa(4, SIZE)?;
    let empty = shot(&mut r, "empty", high, sun)?;
    let mut f = Facility::default();
    let mut world = world(7);
    let tank = device(1, K::Tank, [29, 10, 33]);
    world
        .model
        .receive_aux(
            world.connection,
            ServerMessage::Chunk3d {
                origin: [16, 0, 32],
                blocks: vec![exa_protocol::AIR; 4096],
            },
        )
        .unwrap();
    publish(&mut world, &mut f, &[])?;
    f.test_guides(
        &world.model,
        Some(Preview {
            device: tank.clone(),
            wire_faces: 0,
            blocked: None,
        }),
        &route(),
    )?;
    r.update_equipment(&f, true)?;
    let preview = shot(&mut r, "preview", high, sun)?;
    publish(&mut world, &mut f, &[tank])?;
    f.test_guides(&world.model, None, &route())?;
    r.update_equipment(&f, true)?;
    let tank = shot(&mut r, "tank", high, sun)?;
    ensure!(tank[PLANE..] != preview[PLANE..] && preview[PLANE..] == empty[PLANE..]);
    let mut projected = 0;
    for offset in (0..PLANE).step_by(4) {
        let z = PLANE + offset;
        if tank[z..z + 4] == empty[z..z + 4]
            && preview[offset..offset + 4] == empty[offset..offset + 4]
            && empty[offset].saturating_sub(tank[offset]) > 8
        {
            projected += 1;
        }
    }
    eprintln!("Darkened pixels outside the installed device and preview: {projected}");
    ensure!(projected > 150);
    let dim = changes(&shot(&mut r, "tank-off", None, sun)?, &tank)?;
    eprintln!("Multisampled darker pixels: {dim}");
    ensure!(dim > 1000);
    publish(&mut world, &mut f, &[])?;
    r.update_equipment(&f, true)?;
    let ground = shot(&mut r, "floor", high, sun)?;
    publish(&mut world, &mut f, &[device(1, K::Tank, [29, 7, 33])])?;
    r.update_equipment(&f, true)?;
    let installed = shot(&mut r, "floor-tank", high, sun)?;
    let mut contact = 0;
    for offset in (0..PLANE).step_by(4) {
        let z = PLANE + offset;
        if installed[z..z + 4] == ground[z..z + 4]
            && ground[offset].saturating_sub(installed[offset]) > 8
        {
            contact += 1;
        }
    }
    eprintln!("Darker ground pixels with unchanged depth: {contact}");
    ensure!(contact > 200);
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}
