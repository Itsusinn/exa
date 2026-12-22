//! Exercise R7 tank occupancy at a negative section boundary using virtual edits.
use super::*;
use crate::{components::Library, facility::Facility};
use exa_native_client::input::{Button, Capture, Edge, Event, Key};
use glam::Vec3;

type Point = [f32; 3];

fn aim(g: &mut Controller, p: Point) -> Result<Camera> {
    let c = g.camera().context("Missing player camera")?;
    ensure!(g.capture() == Capture::Captured);
    let [x, y, z] = (Vec3::from(p) - Vec3::from(c.eye)).to_array();
    let _ = g.event(
        Event::Motion {
            dx: f64::from(x.atan2(-z) - c.view.yaw) / 0.0025,
            dy: f64::from(c.view.pitch - y.atan2(x.hypot(z))) / 0.0025,
        },
        false,
    );
    g.camera().context("Camera lost after aiming")
}

fn click(g: &mut Controller, b: Button) -> Result<()> {
    let edit = g.capture() == Capture::Captured;
    let outcome = g.event(Event::Button(b, Edge::Press), false).dispatch;
    let release = g.event(Event::Button(b, Edge::Release), false);
    ensure!(outcome == edit.then_some(Ok(())) && release.dispatch.is_none());
    ensure!(g.capture() == Capture::Captured);
    Ok(())
}

fn tank_slot(g: &Controller) -> Option<u8> {
    g.frame()
        .world
        .inventory
        .slots
        .iter()
        .position(|s| {
            s.as_ref()
                .is_some_and(|i| i.item_id == "exa:tank" && i.quantity == 2)
        })
        .map(|i| i as u8)
}

fn select(t: &mut Trial) -> Result<()> {
    thread::sleep(Duration::from_millis(800));
    t.command("/industry kit")?;
    t.wait("kit", 10, |g, _| tank_slot(g).is_some())?;
    let slot = tank_slot(&t.game).context("No tank in kit")?;
    ensure!(slot < 9 && t.game.capture() == Capture::Free);
    click(&mut t.game, Button::Left)?;
    let key = Key::Digit(slot + 1);
    for edge in [Edge::Press, Edge::Release] {
        let out = t.game.event(
            Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers: Default::default(),
            },
            false,
        );
        ensure!(out.dispatch == (edge == Edge::Press).then_some(Ok(())));
    }
    t.wait("tank-slot", 10, |g, r| {
        guard(r)
            && g.industry()
                .is_some_and(|b| b.slot() == slot && b.quantity == 2 && b.tank.is_some())
    })
}

fn find(t: &mut Trial) -> Result<(Point, Camera)> {
    let here = Vec3::from(t.game.frame().world.body.position);
    let mut points: Vec<_> = t
        .renderer
        .terrain()
        .anchors()
        .flat_map(|(_, groups)| groups)
        .filter(|(name, _)| !matches!(*name, "pine" | "birch" | "broadleaf"))
        .flat_map(|(_, points)| points.iter().copied())
        .filter(|p| {
            p[1].fract() == 0.
                && (p[0].floor() as i32).rem_euclid(16) == 15
                && Vec3::from(*p).distance(here) < 6.
        })
        .collect();
    points.sort_by(|a, b| a[2].total_cmp(&b[2]));
    for [x, y, z] in points {
        let point = [x, y, z];
        let camera = aim(&mut t.game, [x, y - 0.1, z])?;
        let Some(p) = t.game.industry().and_then(|b| b.preview) else {
            continue;
        };
        if p.blocked.is_none() && p.device.origin == point.map(|n| n.floor() as i32) {
            ensure!(p.device.size() == [2, 3, 2]);
            eprintln!("Tank candidate {point:?} origin {:?}", p.device.origin);
            return Ok((point, camera));
        }
    }
    anyhow::bail!("No reachable cross-section tank site")
}

fn revisions(t: &Trial) -> (u64, u64) {
    let w = t.game.frame().world;
    (w.equipment_revision, w.equipment_geometry_revision)
}

// Freeze the stream after the authoritative edit. Drain the bounded queue before each comparison.
fn snapshot(
    t: &mut Trial,
    name: &str,
    camera: Camera,
    point: Point,
    expected: bool,
) -> Result<Vec<u8>> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let frame = t.renderer.update(&mut t.game)?;
        t.renderer.queue.submit([]);
        if frame.work.near_pending == 0 && frame.near_current() == 392 {
            break;
        }
        ensure!(Instant::now() < until, "Near mesh timeout at {name}");
        thread::sleep(Duration::from_millis(8));
    }
    settle(t, camera)?;
    let sources: Vec<_> = t
        .renderer
        .terrain()
        .anchor_sources()
        .filter_map(|(ticket, rev, groups)| {
            groups
                .iter()
                .find(|(_, pts)| pts.contains(&point))
                .map(|(kind, _)| (ticket, rev, *kind))
        })
        .collect();
    eprintln!("{name} revisions {:?} anchors {sources:?}", revisions(t));
    ensure!(
        sources.len() == usize::from(expected) && t.renderer.foliage.has_point(point) == expected
    );
    let frame = capture(t, name, camera, 0.)?;
    // Read only the central patch, so asynchronous horizon arrivals cannot affect the test.
    let mut depth = Vec::new();
    for y in 320..480 {
        let start = PLANE + (y * 1280 + 560) * 4;
        depth.extend_from_slice(&frame[start..start + 160 * 4]);
    }
    Ok(depth)
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count()
}

#[test]
#[ignore = "Requires exclusive Vulkan, EXA_M10K_DIR and a fresh TLS sandbox"]
fn cross_section_occupancy() -> Result<()> {
    sandbox("EXA_M10K_DIR", |t, _| {
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 10, |g, _| g.frame().world.flying)?;
        t.teleport("tank", [-191.5, 37., 11.5], false)?;
        select(t)?;
        let (point, camera) = find(t)?;
        let [x, y, z] = point.map(|n| n.floor() as i32);
        let ground = [x, y - 1, z];
        ensure!(t.game.block_target() == Some(ground));
        let original = snapshot(t, "initial", camera, point, true)?;
        let before = revisions(t);
        click(&mut t.game, Button::Right)?;
        t.wait("build", 10, |g, r| {
            guard(r) && g.frame().world.terrain.equipment.len() == 1
        })?;
        let tank = t
            .game
            .frame()
            .world
            .terrain
            .equipment
            .values()
            .next()
            .context("Tank missing")?;
        let id = tank.id;
        ensure!(
            tank.origin == [x, y, z]
                && tank.contents.is_empty()
                && tank.kind.item_id() == "exa:tank"
        );
        let built = revisions(t);
        ensure!(built.0 > before.0 && built.1 > before.1);
        // Exclude equipment from the depth pair. The tank must suppress the anchor itself.
        let cleared = snapshot(t, "occupied", camera, point, false)?;
        let impact = changed(&original, &cleared);
        ensure!(impact > 0, "No visible anchor removed");
        aim(&mut t.game, [x as f32 + 1., y as f32 + 1.4, z as f32 + 1.])?;
        ensure!(t
            .game
            .industry()
            .and_then(|b| b.target)
            .is_some_and(|d| d.id == id));
        let mut scene = Facility::default();
        t.renderer.install_equipment(Library::load()?.into())?;
        // Release capture before recording the device so the next placement preview is hidden.
        let _ = t.game.release();
        ensure!(t.game.capture() == Capture::Free);
        scene.update(&t.game)?;
        ensure!(t.renderer.update_equipment(&scene, true)?.devices == 1);
        draw(t, "tank", camera, 0., true)?;
        click(&mut t.game, Button::Left)?;
        let mut previous = built.0;
        for (label, cmd, full) in [
            ("filled", format!("/industry fill {id} 10 293.15"), true),
            ("drained", format!("/industry drain {id}"), false),
        ] {
            thread::sleep(Duration::from_millis(800));
            t.command(&cmd)?;
            t.wait(label, 10, |g, _| {
                let w = g.frame().world;
                w.equipment_revision > previous
                    && w.terrain
                        .equipment
                        .get(&id)
                        .is_some_and(|d| d.contents.is_empty() != full)
            })?;
            previous = revisions(t).0;
            ensure!(revisions(t).1 == built.1);
            ensure!(
                snapshot(t, label, camera, point, false)? == cleared,
                "Occupancy changed with tank contents"
            );
        }
        thread::sleep(Duration::from_millis(300));
        ensure!(t
            .game
            .industry()
            .and_then(|b| b.target)
            .is_some_and(|d| d.id == id));
        click(&mut t.game, Button::Left)?;
        t.wait("remove", 10, |g, r| {
            guard(r) && g.frame().world.terrain.equipment.is_empty() && tank_slot(g).is_some()
        })?;
        let removed = revisions(t);
        ensure!(removed.0 > previous && removed.1 > built.1);
        ensure!(
            snapshot(t, "restored", camera, point, true)? == original,
            "Restored depth mismatch"
        );
        thread::sleep(Duration::from_millis(300));
        aim(&mut t.game, [point[0], point[1] - 0.1, point[2]])?;
        ensure!(t.game.block_target() == Some(ground));
        let w = t.game.frame().world;
        let inventory = w.inventory.revision;
        ensure!(w.terrain.get(ground) != exa_protocol::AIR);
        click(&mut t.game, Button::Left)?;
        t.wait("mine", 10, |g, r| {
            let w = g.frame().world;
            guard(r)
                && w.inventory.revision > inventory
                && w.terrain.get(ground) == exa_protocol::AIR
        })?;
        let mined = snapshot(t, "mined", camera, point, false)?;
        let dug = changed(&original, &mined);
        ensure!(dug > 0 && revisions(t) == removed);
        eprintln!("Occupancy changed {impact} depth pixels, mining changed {dug}");
        Ok(())
    })
}
