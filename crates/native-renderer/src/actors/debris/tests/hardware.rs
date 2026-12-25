use super::*;
use crate::actors::{Identity, Kind, Sample};
use crate::gpu::{probe, WorldView};
use anyhow::{ensure, Result};

const SIZE: [u32; 2] = [1280, 800];

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan offscreen validation"]
fn impacts_fade_without_touching_depth() -> Result<()> {
    let (mut renderer, out) = probe::open("EXA_M9D_DIR", "particles")?;
    let reader = probe::Reader::new(&renderer);
    let mut shot = |name: &str, scene: &Actors, count: usize| {
        reader.capture(&out, name, SIZE, |encoder, color, depth| {
            let (draws, _, _) = renderer.encode_world(
                encoder,
                color,
                depth,
                WorldView {
                    camera: cam(),
                    size: SIZE,
                    seconds: 0.,
                    equipment: false,
                    actors: scene,
                },
            )?;
            ensure!(
                draws.particles == count,
                "{name} encoded {} of {count}",
                draws.particles
            );
            Ok(())
        })
    };
    let mut a = published(true, true);
    let empty = shot("rest", &a, 0)?;
    let plane = empty.len() / 2;
    let difference = |name: &str, raw: &[u8]| -> Result<usize> {
        ensure!(raw[plane..] == empty[plane..], "{name} changed depth");
        let pixels = raw[..plane]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(empty[..plane].as_chunks::<4>().0)
            .filter(|(a, b)| *a != *b)
            .count();
        eprintln!("{name} changed {pixels} pixels");
        Ok(pixels)
    };
    a.feedback(
        cam(),
        Feedback {
            contact: Some(Contact::Mine {
                cell: [0, 0, -1],
                item: "exa:dirt".into(),
            }),
            hurt: false,
        },
    );
    a.debris.step(Vec3::ZERO, 0.15);
    ensure!(difference("mine", &shot("mine", &a, 9)?)? > 1000);
    let poses: Vec<_> = a.debris.pieces.iter().map(Piece::center).collect();
    for (p, at) in a.debris.pieces.iter_mut().zip(&poses) {
        p.start = *at;
        p.age = 0.;
        p.velocity = Vec3::ZERO;
    }
    let full = shot("opaque", &a, 9)?;
    for p in &mut a.debris.pieces {
        p.age = p.life * 0.74;
        p.start.y += 0.5 * GRAVITY * p.age * p.age;
        p.angle = Quat::from_rotation_y(-p.age * 7.5) * p.angle;
    }
    let mid = shot("half", &a, 9)?;
    let energy = |image: &[u8]| {
        image[..plane]
            .iter()
            .zip(&empty[..plane])
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>()
    };
    let ratio = energy(&mid) as f32 / energy(&full) as f32;
    eprintln!("half fade contrast ratio {ratio}");
    ensure!(ratio > 0.25 && ratio < 0.8);
    a.debris.step(Vec3::ZERO, 1.);
    ensure!(shot("expired", &a, 0)? == empty);
    for (name, contact) in [
        (
            "place",
            Some(Contact::Place {
                cell: [0, 0, -1],
                item: "exa:grass".into(),
            }),
        ),
        (
            "pickup",
            Some(Contact::Pickup {
                position: [0.5, 0., -0.5],
            }),
        ),
        ("hurt", None),
    ] {
        a.feedback(
            cam(),
            Feedback {
                contact,
                hurt: name == "hurt",
            },
        );
        a.debris.step(Vec3::ZERO, 0.09);
        ensure!(difference(name, &shot(name, &a, 5)?)? > 90);
        a.debris.step(Vec3::ZERO, 1.);
    }
    a.track(
        Identity::Actor(72),
        Sample {
            kind: Kind::Player,
            feet: v(0.5, -0.5, 0.35),
            yaw: 0.,
            hp: 100,
            greeting: false,
        },
        cam().eye.into(),
        0.,
    );
    let front = shot("front", &a, 0)?;
    ensure!(front != empty);
    a.feedback(
        cam(),
        Feedback {
            contact: Some(Contact::Mine {
                cell: [0, 0, -1],
                item: "exa:stone".into(),
            }),
            hurt: false,
        },
    );
    ensure!(shot("occluded", &a, 9)? == front);
    Ok(())
}
