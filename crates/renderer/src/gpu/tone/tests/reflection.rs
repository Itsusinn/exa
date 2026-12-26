use super::*;
use crate::{
    actors::Actors,
    gpu::{Renderer, WorldView},
};
use anyhow::Context;
use exa_client_runtime::weather;
use std::path::Path;

fn mirror(r: &Renderer, reader: &probe::Reader, out: &Path) -> Result<()> {
    for (kind, label) in [(3, "wall"), (4, "rough"), (5, "miss")] {
        let off = contact::sample(r, reader, out, &format!("{label}-base"), kind, Some(false))?;
        let on = contact::sample(r, reader, out, label, kind, Some(true))?;
        if kind != 3 {
            ensure!(off == on, "Unexpected reflection for {label}");
            continue;
        }
        const PLANE: usize = 192 * 128 * 4;
        ensure!(off[PLANE..] == on[PLANE..], "Reflection changed depth");
        let mut red = 0;
        for (i, (a, b)) in off[..PLANE]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(on[..PLANE].as_chunks::<4>().0)
            .enumerate()
        {
            let (x, y) = (i % 192, i / 192);
            ensure!(a[3] == b[3]);
            if y < 82 {
                ensure!(a == b, "Reflected onto a wall at ({x},{y})");
            }
            // Twice the projected eye height at five meters is 35.24 pixels.
            // The mark occupies rows 42..61, so its image starts near row 102.
            if b[0] > b[1].saturating_add(24) {
                if y < 82 {
                    continue;
                }
                ensure!(
                    (64..128).contains(&x) && (98..126).contains(&y),
                    "Misplaced reflection at ({x},{y})"
                );
                red += 1;
            }
        }
        for y in 84..=99 {
            for x in 72..120 {
                let i = (y * 192 + x) * 4;
                for c in 0..3 {
                    ensure!(
                        on[i + c].abs_diff(on[i + c - 192 * 4]) <= 4,
                        "Striped reflection at ({x},{y})"
                    );
                }
            }
        }
        eprintln!("Red mirror pixels: {red}");
        ensure!(red > 450);
    }
    Ok(())
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M11J_DIR"]
fn reflected_wall_and_wet_ground() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M11J_DIR", "reflections")?;
    let reader = probe::Reader::new(&r);
    mirror(&r, &reader, &out)?;
    let mut game = probe::roaming(&mut r, &out)?;
    let actors = Actors::default();
    let mut camera = game.camera().context("Missing roaming camera")?;
    camera.view.pitch = -0.28;
    probe::settle(&mut r, camera, std::io::stderr())?;
    let terrain =
        exa_client_session::presentation::weather::sample(game.frame().world, [28, 6, 32])
            .context("Missing roaming surface")?;
    r.set_weather(Some(&weather::Projection {
        surface: &terrain,
        sample_revision: 1,
        exposure: 0.,
        weather: weather::Weather {
            seconds: 28801.25,
            cloud: 0.5,
            wind: 0.,
            rain: 0.,
            snow: 0.,
            wetness: 1.,
        },
        sky: weather::Sky::default(),
        atmosphere: None,
        particles: [0; 3],
        weather_time: 0.,
        water_daylight: Some(1.),
    }));
    const SIZE: [u32; 2] = [1024, 640];
    const PLANE: usize = 1024 * 640 * 4;
    let mut previous = None;
    for (round, count) in [1, 4, 1].into_iter().enumerate() {
        r.set_msaa(count, SIZE)?;
        let mut capture = |name: &str, active: bool| {
            r.omit_reflections = !active;
            reader.capture(
                &out,
                &format!("{round}-{name}-{count}"),
                SIZE,
                |enc, c, d| {
                    r.set_water_surface(d, 0.)?;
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
                        draw.screen_contacts
                            && draw.screen_reflections == active
                            && draw.samples == count
                            && draw.photo > 0
                            && items.drops > 0
                    );
                    Ok(())
                },
            )
        };
        let base = capture("sky", false)?;
        let image = capture("wet", true)?;
        ensure!(base[PLANE..] == image[PLANE..], "Wet ground depth changed");
        let mut changed = 0;
        for p in (0..PLANE).step_by(4) {
            ensure!(base[p + 3] == image[p + 3]);
            if base[PLANE + p..PLANE + p + 4] == [0; 4] {
                ensure!(base[p..p + 4] == image[p..p + 4], "Sky changed");
            }
            changed += usize::from((0..3).any(|c| base[p + c].abs_diff(image[p + c]) >= 3));
        }
        eprintln!("{count}x wet ground pixels: {changed}");
        ensure!(changed > 200 && changed < PLANE / 8);
        ensure!(image == capture("repeat", true)?);
        ensure!(base == capture("reset", false)?);
        if count == 1 {
            if let Some(original) = previous.replace(image.clone()) {
                ensure!(image == original, "Switching back changed roof coverage");
            }
        }
    }
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}
