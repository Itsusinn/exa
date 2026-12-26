use super::*;
use crate::gpu::{probe, WorldView};
use anyhow::{ensure, Result};
use exa_client_runtime::{controller::Camera, input::View};
use std::f32::consts::PI;

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;

fn publish(actors: &mut Actors, rows: &[(Kind, f32, f32)], phase: usize) {
    actors.begin(source());
    for (i, &(kind, x, z)) in rows.iter().enumerate() {
        let id = i as u32 + 8;
        let mut s = sample(kind);
        s.feet = vec3(x, 0., z);
        s.yaw = PI + (i as f32 - 1.5) * 0.12;
        if phase > 0 {
            s.greeting = kind == Kind::Aid;
            if kind == Kind::Zombie && phase >= 5 {
                s.hp -= 1;
            }
            if kind == Kind::Player {
                s.feet.z += phase as f32 * 0.07;
            }
        }
        actors.track(
            if kind.resident() {
                Identity::Resident(id)
            } else {
                Identity::Actor(id)
            },
            s,
            Vec3::Y,
            0.08,
        );
    }
    actors.finish();
}

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan offscreen validation"]
fn visible_poses_and_depth() -> Result<()> {
    let (mut renderer, out) = probe::open_images("EXA_M9A_DIR", "actors")?;
    let reader = probe::Reader::new(&renderer);
    let camera = Camera {
        eye: [0., 1., 0.],
        view: View { yaw: 0., pitch: 0. },
        fov_degrees: 50.,
    };
    let mut take = |name: &str, actors: &Actors, counts: Counts, calls: usize| {
        reader.capture(&out, name, SIZE, |encoder, color, depth| {
            let view = WorldView {
                camera,
                size: SIZE,
                seconds: 0.,
                equipment: false,
                actors,
            };
            let (d, _, _) = renderer.encode_world(encoder, color, depth, view)?;
            eprintln!("{name} {d:?}");
            ensure!(d.actors == counts && d.actor_calls == calls);
            Ok(())
        })
    };
    let mut scene = Actors::default();
    let empty = take("empty", &scene, Counts::default(), 0)?;
    let cast = [
        (Kind::Player, -1.74, -3.96),
        (Kind::Zombie, -0.58, -3.6),
        (Kind::Aid, 0.58, -3.6),
        (Kind::Crew, 1.74, -3.6),
        (Kind::Zombie, 0., 9.),
    ];
    let counts = Counts {
        players: 1,
        zombies: 1,
        residents: 2,
        distant: 0,
    };
    publish(&mut scene, &cast, 0);
    let idle = take("idle", &scene, counts, 40)?;
    for i in 1..=6 {
        publish(&mut scene, &cast, i);
    }
    let action = take("action", &scene, counts, 40)?;
    for image in [&idle, &action] {
        for y in 0..800 {
            for x in [0, 1279] {
                ensure!(
                    image[PLANE + 4 * (y * 1280 + x)..][..4] == [0; 4],
                    "clipped actor at {x},{y}"
                );
            }
        }
    }
    for (i, center) in [263, 502, 778, 1055].into_iter().enumerate() {
        let mut covered = 0;
        let mut changed = 0;
        for y in 0..800 {
            for x in center - 130..center + 130 {
                let off = (y * 1280 + x) * 4;
                if idle[PLANE + off..][..4] != [0; 4] {
                    covered += 1;
                    changed += usize::from(action[off..][..3] != idle[off..][..3]);
                }
            }
        }
        eprintln!("body={i} covered={covered} changed={changed}");
        ensure!(covered > 20000 && (i == 3 || changed > 1000));
    }
    let group = [
        (Kind::Player, 0., -3.),
        (Kind::Player, 0., -7.),
        (Kind::Zombie, 0., -32.),
    ];
    let mut layers = Vec::new();
    for (n, name) in ["near", "pair", "distant"].into_iter().enumerate() {
        // Restart the animation clock so only occluder count varies, not chest expansion.
        scene.clear();
        publish(&mut scene, &group[..=n], 0);
        let counts = Counts {
            players: (n + 1).min(2),
            zombies: usize::from(n == 2),
            residents: 0,
            distant: usize::from(n == 2),
        };
        layers.push(take(name, &scene, counts, 10 + counts.distant)?);
        let d = f32::from_le_bytes(layers[n][PLANE + 4 * (400 * 1280 + 640)..][..4].try_into()?);
        eprintln!("{name} center depth={d}");
    }
    let center = 4 * (400 * 1280 + 640);
    let z = f32::from_le_bytes(layers[0][PLANE + center..][..4].try_into()?);
    ensure!((0.014..0.022).contains(&z));
    for shot in &layers[1..] {
        for plane in [0, PLANE] {
            for y in 355..445 {
                let start = plane + 4 * (1280 * y + 610);
                ensure!(shot[start..][..240] == layers[0][start..][..240]);
            }
        }
    }
    let crowd: Vec<_> = (0..32)
        .map(|i| {
            (
                Kind::Zombie,
                (i % 8) as f32 * 1.1 - 3.85,
                -6. - (i / 8) as f32 * 2.,
            )
        })
        .collect();
    scene.clear();
    publish(&mut scene, &crowd, 0);
    let batch = take(
        "crowd",
        &scene,
        Counts {
            zombies: 32,
            ..Counts::default()
        },
        10,
    )?;
    ensure!(
        batch[PLANE..]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|z| **z != [0; 4])
            .count()
            > 100_000
    );
    scene.clear();
    ensure!(empty == take("retired", &scene, Counts::default(), 0)?);
    Ok(())
}
