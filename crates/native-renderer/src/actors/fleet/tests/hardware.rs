use super::*;
use crate::gpu::{probe, WorldView};
use anyhow::{ensure, Result};
use exa_native_client::{controller::Camera, input::View};

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;
fn camera(eye: Vec3, target: Vec3, fov: f32) -> Camera {
    let dir = (target - eye).normalize();
    Camera {
        eye: eye.into(),
        view: View {
            yaw: dir.x.atan2(-dir.z),
            pitch: dir.y.asin(),
        },
        fov_degrees: fov,
    }
}

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan offscreen validation"]
fn seated_and_parked() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M9B_DIR", "fleet")?;
    let read = probe::Reader::new(&r);
    let mut scene = Actors::new(true, true);
    let mut shot =
        |name: &str, viewer, cart: Option<State>, camera: Camera, expected: [usize; 3]| {
            scene.begin(super::super::super::Source {
                generation: 1,
                connection: Some(2),
                player: viewer,
                life: None,
            });
            if let Some(state) = cart {
                scene.place(1, state);
            }
            scene.finish();
            let raw = read.capture(&out, name, SIZE, |encoder, c, d| {
                let (draws, _, _) = r.encode_world(
                    encoder,
                    c,
                    d,
                    WorldView {
                        camera,
                        size: SIZE,
                        seconds: 0.,
                        equipment: false,
                        actors: &scene,
                    },
                )?;
                let f = draws.fleet;
                eprintln!("{name} {f:?}");
                ensure!([f.riders, f.parts, f.calls] == expected);
                Ok(())
            })?;
            let covered = raw[PLANE..]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|d| **d != [0; 4])
                .count();
            eprintln!("covered={covered}");
            ensure!(if cart.is_some() {
                covered > 10000
            } else {
                covered == 0
            });
            Ok::<_, anyhow::Error>(raw)
        };
    let front = camera(vec3(2.8, 2.10, -3.75), Vec3::Y * 0.95, 35.);
    let parked = shot("parked", 2, Some(state(0)), front, [0, 10, 6])?;
    let remote = shot("remote", 2, Some(state(1)), front, [1, 26, 21])?;
    let local = shot("local", 1, Some(state(1)), front, [0, 13, 8])?;
    let different = |a: &[u8], b: &[u8]| {
        a[..PLANE]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b[..PLANE].as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count()
    };
    ensure!(different(&remote, &local) > 15000 && different(&parked, &local) > 500);
    let mut damaged = state(1);
    damaged.hp[0] = Some(0);
    damaged.hp[4] = Some(65);
    let impact = shot("impact", 2, Some(damaged), front, [1, 26, 23])?;
    ensure!(different(&impact, &remote) > 1000);
    let mut partial = state(0);
    partial.hp = [None; 5];
    shot("stands", 2, Some(partial), front, [0, 3, 2])?;
    let mut cart = state(1);
    let mut last = None;
    for i in 0..4 {
        cart.anchor.z = -1.25 * i as f32;
        let side = camera(
            cart.anchor + vec3(3.8, 1., -0.2),
            cart.anchor + Vec3::Y * 0.95,
            35.,
        );
        let image = shot(&format!("stroke-{i}"), 2, Some(cart), side, [1, 26, 21])?;
        if let Some(previous) = last.as_deref() {
            ensure!(different(&image, previous) > 1000);
        }
        last = Some(image);
    }
    let eye = camera(vec3(0., 1.88, 0.), vec3(0., 0.48, -0.4), 72.);
    shot("controls", 1, Some(state(1)), eye, [0, 13, 8])?;
    shot("retired", 1, None, eye, [0; 3])?;
    Ok(())
}
