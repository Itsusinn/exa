use super::*;
use crate::gpu::{probe, WorldView};
use anyhow::{ensure, Result};

// Use four-connected pixels to detect a detached hand even if depth and totals look plausible.
fn largest_region(depth: &[u8], w: usize) -> usize {
    let mut mask: Vec<_> = depth
        .as_chunks::<4>()
        .0
        .iter()
        .map(|d| *d != [0; 4])
        .collect();
    let mut largest = 0;
    let mut stack = Vec::new();
    for i in 0..mask.len() {
        if !std::mem::take(&mut mask[i]) {
            continue;
        }
        stack.push(i);
        let mut count = 0;
        while let Some(p) = stack.pop() {
            count += 1;
            for q in [p.wrapping_sub(w), p + w, p.wrapping_sub(1), p + 1] {
                if q < mask.len()
                    && (q / w == p / w || q % w == p % w)
                    && std::mem::take(&mut mask[q])
                {
                    stack.push(q);
                }
            }
        }
        largest = largest.max(count);
    }
    largest
}

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan offscreen validation"]
fn poses_depth_and_turns() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M9C_DIR", "hand")?;
    let reader = probe::Reader::new(&r);
    let mut a = Actors::new(true, true);
    let mut shot = |name: &str,
                    id: Option<&str>,
                    g: Option<Gesture>,
                    dt: f32,
                    cam: Camera,
                    size: [u32; 2],
                    detailed: bool| {
        a.articulated = detailed;
        a.hand = Hand::default();
        if let Some(item) = id {
            a.hand.previous = Some(Vec3::ZERO);
            a.hand.model = miniatures::item(item);
            a.hand.motion.step(dt, Vec3::ZERO, true, false, g, detailed);
            a.hand.joints = a.hand.motion.joints(detailed);
        }
        let expected = if !a.hand_visible() {
            0
        } else if a.held_item().is_some() {
            3
        } else {
            2
        };
        let raw = reader.capture(&out, name, size, |encoder, color, depth| {
            let (draws, _, _) = r.encode_world(
                encoder,
                color,
                depth,
                WorldView {
                    camera: cam,
                    size,
                    seconds: 0.,
                    equipment: false,
                    actors: &a,
                },
            )?;
            ensure!(
                draws.hand_calls == expected && draws.actor_calls == 0 && draws.fleet.calls == 0
            );
            Ok(())
        })?;
        let n = raw.len() / 2;
        let w = size[0] as usize;
        let mut count = 0;
        let mut left = w;
        let mut nearest = 1_f32;
        let mut deepest = 0_f32;
        for (index, d) in raw[n..].as_chunks::<4>().0.iter().enumerate() {
            let z = f32::from_le_bytes(*d);
            if z == 0. {
                continue;
            }
            let depth = NEAR / z;
            ensure!(depth > NEAR && depth < 0.18, "{name} depth {depth}");
            nearest = nearest.min(depth);
            deepest = deepest.max(depth);
            count += 1;
            left = left.min(index % w);
        }
        eprintln!("{name} calls={expected} pixels={count} left={left} depth={nearest}..{deepest}");
        ensure!(left > w * 52 / 100);
        let largest = largest_region(&raw[n..], w);
        ensure!(
            largest * 100 >= count * 99,
            "{name} disconnected silhouette: {largest} of {count}"
        );
        ensure!(if id.is_some() {
            count > 3000
        } else {
            count == 0
        });
        Ok::<_, anyhow::Error>(raw)
    };
    let size = [1280, 800];
    let front = camera(72.);
    let mut turned = front;
    turned.view = View {
        yaw: 4.7,
        pitch: 1.1,
    };
    turned.eye = [9000., 30., -2000.];
    let empty = shot("hidden", None, None, 0., front, size, true)?;
    let hand = shot("relaxed", Some(""), None, 0., front, size, true)?;
    let tool = Some("exa:crowbar");
    let grip = shot("grip", tool, None, 0., front, size, true)?;
    let look = shot("turn", tool, None, 0., turned, size, true)?;
    let plane = grip.len() / 2;
    let changed = |a: &[u8], b: &[u8]| {
        a[..plane]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b[..plane].as_chunks::<4>().0)
            .filter(|(x, y)| x != y)
            .count()
    };
    ensure!(changed(&hand, &grip) > 1000);
    let flipped = grip[plane..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(look[plane..].as_chunks::<4>().0)
        .filter(|(x, y)| (**x == [0; 4]) != (**y == [0; 4]))
        .count();
    ensure!(flipped < 80, "turn changed {flipped} silhouette pixels");
    for (name, id, g, dt) in [
        ("windup", "exa:crowbar", Gesture::Melee, 0.09),
        ("swing", "exa:crowbar", Gesture::Melee, 0.21),
        ("mine", "exa:craft/stone_hammer", Gesture::Mine, 0.16),
        ("place", "exa:tank", Gesture::Place, 0.12),
        ("pickup", "exa:field_supplies", Gesture::Pickup, 0.27),
    ] {
        let image = shot(name, Some(id), Some(g), dt, front, size, true)?;
        ensure!(changed(&image, &grip) > 1000);
    }
    shot(
        "knife",
        Some("exa:craft/stone_knife"),
        None,
        0.,
        front,
        size,
        true,
    )?;
    shot(
        "narrow",
        tool,
        Some(Gesture::Melee),
        0.24,
        camera(55.),
        [576, 768],
        false,
    )?;
    shot(
        "wide",
        Some("exa:stone"),
        None,
        0.,
        camera(100.),
        [1536, 640],
        true,
    )?;
    ensure!(
        shot(
            "recovered",
            tool,
            Some(Gesture::Place),
            0.4,
            front,
            size,
            true
        )? == grip
    );
    ensure!(shot("free", None, None, 0., front, size, true)? == empty);
    Ok(())
}
