//! Check shared depth during roaming. Exercise paging and remains via in-memory publication without a server.
use super::*;
use crate::NEAR;
use anyhow::Context;
use exa_native_client::{
    controller::Camera,
    input::{Mode, View},
    settings::{Mode as Launch, Startup},
    Controller,
};
use std::time::{Duration, Instant};

#[path = "probe.rs"]
mod probe;
use probe::{Probe, COLOR};

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan offscreen validation"]
fn ground_items() -> Result<()> {
    let mut p = Probe::new()?;
    demo(&mut p)?;
    staggered(&mut p)?;
    small(&mut p)?;
    batched(&mut p)?;
    for mixed in [false, true] {
        stress(&mut p, mixed)?;
    }
    p.renderer.faults.check()?;
    eprintln!("items=PASS");
    Ok(())
}

fn camera([x, y, z]: [f32; 3]) -> Camera {
    Camera {
        eye: [x, y + 0.28, z + 1.5],
        view: View { yaw: 0., pitch: 0. },
        fov_degrees: 48.,
    }
}

fn demo(p: &mut Probe) -> Result<()> {
    let out = std::path::PathBuf::from(std::env::var("EXA_M3E3_DIR")?).join("items");
    let start = Startup::resolve(["--fov", "72"], &out, Some(&out), |k| {
        (k == "EXA_SAVE_PATH").then(|| out.join("world.bin").into_os_string())
    })?;
    let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
    ensure!(game.set_identity_path(out.join("identity")));
    let _ = game.start(&start, Launch::Demo)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut g = Ground::default();
    loop {
        let _ = game.tick(1. / 60.);
        g.update(&game.frame().render());
        if p.renderer.update(&mut game)?.near_current() == 128 {
            break;
        }
        ensure!(Instant::now() < deadline, "roaming terrain timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
    ensure!(game.frame().demo && g.len() == 1);
    let (kind, first) = g.get(1).context("missing roaming supplies")?;
    ensure!(kind == "exa:supplies" && first.position == [27., 7., 29.]);
    ensure!(p.sync(&g, true)?.drop_writes == 1);
    p.audit("demo", &g)?;
    let front = camera(first.position);
    let bare = p.capture("bare", front, None)?;
    let item = p.capture("demo", front, Some(0.))?;
    ensure!(item.depth() > bare.depth() && item.rgb() != bare.rgb());
    ensure!(p.sync(&g, true)?.instance_bytes() == 0);
    let rotated = p.capture("rotated", front, Some(1.8))?;
    ensure!(rotated != item && (rotated.depth() - item.depth()).abs() > 1e-5);
    let mut behind = front;
    behind.eye[2] = 16.;
    behind.view.yaw = std::f32::consts::PI;
    let wall = p.capture("wall", behind, None)?;
    ensure!((wall.depth() - NEAR / 2.).abs() < 1e-5);
    ensure!(wall == p.capture("occluded", behind, Some(0.))?);
    p.renderer.reset(&mut game);
    ensure!(p.renderer.items.cache.batches().count() == 0 && p.renderer.items.meshes.is_empty());
    ensure!(p.sync(&g, true)?.uploaded_meshes == 1);
    let _ = game.disconnect();
    g.update(&game.frame().render());
    ensure!(p.renderer.update(&mut game)?.visible().count() == 0);
    ensure!(p.sync(&g, true)?.released_batches == 1);
    ensure!(p.capture("disconnected", front, Some(0.))?.covered() == 0);
    Ok(())
}

fn small(p: &mut Probe) -> Result<()> {
    let mut g = Ground::default();
    let mut w = World::new(2, 1);
    let mut data = rows(1, false);
    data[0].item_id = BANDAGE.into();
    w.inline(&data);
    g.update(&w.frame().render());
    let eye = camera(BODY);
    ensure!(p.sync(&g, true)?.drop_writes == 1);
    let bandage = p.capture("bandage", eye, Some(0.))?;
    check_bandage(&bandage)?;
    ensure!(p.sync(&g, false)?.drop_writes == 1);
    let old = p.capture("legacy", eye, Some(0.))?;
    ensure!(old.covered() > 0 && old != bandage);
    ensure!(p.capture("legacy-later", eye, Some(3.))? == old);
    // Keep an item outside the frustum to verify that moving the bag leaves ground batches intact.
    let mut w = World::new(3, 1);
    data[0].position[2] += 6.;
    w.bags.push(bag(BODY));
    w.inline(&data);
    g.update(&w.frame().render());
    let s = p.sync(&g, false)?;
    ensure!(s.drops == 1 && s.bag_writes == 1 && s.released_batches == 1);
    p.audit("bag", &g)?;
    let bag = p.capture("bag", eye, Some(0.))?;
    // The central ray at 0.28 m first hits the 0.36 m wide bag flap.
    ensure!((bag.depth() - NEAR / (1.5 - 0.18)).abs() < 1e-5);
    let [r, green, b] = bag.rgb();
    ensure!(r > green && green > b);
    let switched = p.sync(&g, true)?;
    ensure!(switched.drop_writes == 1 && switched.bag_writes == 0);
    ensure!(bag == p.capture("bag-later", eye, Some(7.))?);
    w.bags[0].position[0] += 0.6;
    w.inline(&data);
    g.update(&w.frame().render());
    let moved = p.sync(&g, true)?;
    ensure!(moved.bag_writes == 1 && moved.drop_writes == 0);
    p.audit("bag-moved", &g)?;
    let shifted = p.capture("bag-moved", eye, Some(7.))?;
    ensure!(shifted.depth() == 0. && shifted.covered() > 0);
    w.bags.clear();
    w.inline(&[]);
    g.update(&w.frame().render());
    ensure!(p.sync(&g, true)?.released_batches == 2);
    ensure!(p.capture("bag-empty", eye, Some(7.))?.covered() == 0);
    Ok(())
}

fn staggered(p: &mut Probe) -> Result<()> {
    // Protocol 37 only permits removal. Add another roaming instance to test independent spawn clocks.
    let mut host = Host::default();
    host.enter(Destination::Demo);
    let mut session = exa_client::session::Session::default();
    session.load_demo();
    let mut data = rows(2, false);
    for i in &mut data {
        i.item_id = BANDAGE.into();
    }
    data[1].position[0] += 4.;
    let mut g = Ground::default();
    for (count, t) in [(1, 2.), (2, 3.8)] {
        session.model.items = data[..count].to_vec();
        g.update(
            &Frame {
                world: &session.model,
                ..host.frame()
            }
            .render(),
        );
        let s = p.renderer.update_items(&g, true, t)?;
        ensure!(s.drop_batches == 1 && s.drop_writes == count);
    }
    p.audit("staggered", &g)?;
    let old = p.capture("older", camera(BODY), Some(3.8))?;
    let latest = p.capture("newborn", camera(data[1].position), Some(3.8))?;
    check_bandage(&latest)?;
    ensure!(old.depth() > 0. && (old.depth() - latest.depth()).abs() > 1e-5);
    ensure!(p.renderer.update_items(&g, true, 5.)?.instance_bytes() == 0);
    Ok(())
}

fn check_bandage(shot: &probe::Shot) -> Result<()> {
    // The green strap on +Z faces away from the sun. Check ambient light independently in standard sRGB.
    let depth = NEAR / (1.5 - 0.38 * 0.25);
    ensure!((shot.depth() - depth).abs() < 1e-5);
    let pigment = [51., 125., 121.];
    let ambient = [0.54, 0.63, 0.76];
    let radiance = std::array::from_fn(|i| {
        ((pigment[i] / 255. + 0.055_f64) / 1.055).powf(2.4) * ambient[i] * 0.77
    });
    for (c, actual) in crate::gpu::tone::reference(radiance)
        .into_iter()
        .zip(shot.rgb())
    {
        let encoded = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        ensure!(actual.abs_diff((encoded * 255.).round() as u8) <= 2);
    }
    Ok(())
}

fn batched(p: &mut Probe) -> Result<()> {
    let mut g = Ground::default();
    let mut data = rows(1026, true);
    // Only the first row is visible. Its replacement must leave the centre clear.
    for item in &mut data {
        item.position = [BODY[0], BODY[1], BODY[2] + 6.];
    }
    data[0].position = BODY;
    let mut w = paged(&data, &mut g);
    let eye = camera(BODY);
    let s = p.sync(&g, true)?;
    ensure!((s.drop_batches, s.drop_writes, s.uploaded_meshes) == (4, 1026, 4));
    p.audit("batches", &g)?;
    check_bandage(&p.capture("batches", eye, Some(0.))?)?;
    w.delta(vec![data[0].id]);
    g.update(&w.frame().render());
    let s = p.sync(&g, true)?;
    ensure!((s.removals, s.drop_writes, s.drops) == (1, 1, 1025));
    p.audit("patched", &g)?;
    ensure!(p.capture("patched", eye, Some(0.))?.covered() == 0);
    w.inline(&data[2..]);
    g.update(&w.frame().render());
    let s = p.sync(&g, true)?;
    ensure!(s.drop_writes == 1024 && s.released_batches == 4);
    p.audit("inline", &g)?;
    ensure!(p.capture("inline", eye, Some(0.))?.covered() == 0);
    Ok(())
}

fn stress(p: &mut Probe, mixed: bool) -> Result<()> {
    let mut g = Ground::default();
    let data = rows(MAX_ITEMS, mixed);
    let mut w = paged(&data, &mut g);
    let name = if mixed { "scattered" } else { "coincident" };
    // Read back large sets without drawing. Mixed groups force multiple keys to reuse the same legacy model.
    let s = p.sync(&g, !mixed)?;
    ensure!(s.drop_batches == if mixed { 4 } else { 1 });
    ensure!(s.instance_bytes() == 20 * MAX_ITEMS && s.uploaded_meshes == 1);
    p.audit(name, &g)?;
    ensure!(p.sync(&g, !mixed)?.instance_bytes() == 0);
    w.delta(data[..4].iter().map(|d| d.id).collect());
    g.update(&w.frame().render());
    let s = p.sync(&g, !mixed)?;
    ensure!((s.drops, s.removals, s.instance_bytes()) == (MAX_ITEMS - 4, 4, 80));
    p.audit(&format!("{name}-patch"), &g)?;
    for d in &data[4..6] {
        w.delta(vec![d.id]);
        g.update(&w.frame().render());
    }
    ensure!(p.sync(&g, !mixed)?.drop_writes == MAX_ITEMS - 6);
    p.audit(&format!("{name}-skipped"), &g)?;
    // Rebuild resources on the same device without simulating driver loss.
    let r = &p.renderer;
    p.renderer = Renderer::new(&r.device, &r.queue, r.faults.clone(), COLOR)?;
    ensure!(p.sync(&g, !mixed)?.drop_writes == MAX_ITEMS - 6);
    p.audit(&format!("{name}-rebuilt"), &g)?;
    g.update(
        &Frame {
            connected: false,
            ..w.frame()
        }
        .render(),
    );
    ensure!(p.sync(&g, !mixed)?.released_batches == s.drop_batches);
    ensure!(p.renderer.items.meshes.is_empty());
    Ok(())
}
