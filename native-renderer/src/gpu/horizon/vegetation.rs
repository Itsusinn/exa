//! R7 seed 12345 ecology sites and river bank. The camera never changes the simulation.
use super::*;
use crate::{
    actors::Actors,
    gpu::{MaterialOptions, WorldView},
};
use exa_native_client::input::View;
use std::collections::BTreeMap;

mod tags;
mod tank;
mod timing;

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;

fn pose(name: &str, [x, y, z]: [f32; 3]) -> Camera {
    let (eye, yaw, pitch) = match name {
        "grove" | "rejoin" => ([-191.5, 38.6, 11.5], 0., -0.24),
        "bank" => (
            [-69., 27., 155.],
            8f32.atan2(11.),
            (-2f32).atan2(8f32.hypot(11.)),
        ),
        "grass" => ([x, y - 15.4, z], -0.65, -0.64),
        "pine" => ([x, y - 7., z], -0.65, -0.64),
        _ => ([x, y - 14., z], 0.4, -0.36),
    };
    Camera {
        eye,
        view: View { yaw, pitch },
        fov_degrees: 72.,
    }
}

fn settle(t: &mut Trial, cam: Camera) -> Result<()> {
    let r = &mut t.renderer;
    let start = Instant::now();
    let mut uploaded = 0;
    for index in 1..=513 {
        r.foliage
            .prepare(&r.queue, &r.terrain, cam.eye.into(), r.material.options);
        let stats = r.foliage.residency();
        ensure!(stats.uploads <= 6 && stats.batches <= 512 && stats.instances <= 16384);
        uploaded += stats.uploads;
        if stats.uploads > 0 {
            ensure!(r.queue.submit([]).is_some());
        }
        if stats.pending == 0 {
            writeln!(
                t.images,
                "settled frames={index} uploads={uploaded} time={:?} {stats:?}",
                start.elapsed()
            )?;
            return r.faults.check();
        }
        ensure!(stats.uploads > 0);
    }
    anyhow::bail!("Vegetation queue did not converge")
}

fn capture(t: &mut Trial, name: &str, camera: Camera, seconds: f64) -> Result<Vec<u8>> {
    draw(t, name, camera, seconds, false)
}

fn draw(
    t: &mut Trial,
    name: &str,
    camera: Camera,
    seconds: f64,
    equipment: bool,
) -> Result<Vec<u8>> {
    let r = &mut t.renderer;
    let actors = Actors::new(true, true);
    t.reader.capture(&t.out, name, SIZE, |enc, color, depth| {
        r.set_water_surface(Some(depth), 7.)?;
        let view = WorldView {
            camera,
            size: SIZE,
            seconds,
            equipment,
            actors: &actors,
        };
        let (draws, _, devices) = r.encode_world(enc, color, depth, view)?;
        ensure!((devices.solid_parts > 0) == equipment && devices.preview_parts == 0);
        let stats = draws.vegetation;
        writeln!(
            t.images,
            "{name} {camera:?} solid={} {stats:?}",
            draws.solid
        )?;
        ensure!(draws.solid > 0 && draws.photo == draws.solid);
        ensure!(stats.pending == 0 && stats.uploads == 0);
        if !r.material.options.vegetation {
            ensure!(stats == Default::default());
        }
        Ok(())
    })
}

fn review(
    t: &mut Trial,
    name: &str,
    position: [f32; 3],
    all: &mut BTreeMap<&'static str, usize>,
) -> Result<()> {
    let mut counts = BTreeMap::new();
    let w = t.game.frame().world;
    ensure!(w.terrain.blocks.len() == 392);
    for (ticket, groups) in t.renderer.terrain().anchors() {
        let Ticket::Near { origin, .. } = ticket else {
            anyhow::bail!("Unexpected far anchors")
        };
        ensure!(w.terrain.blocks.contains_key(&origin));
        for (kind, points) in groups {
            *counts.entry(*kind).or_insert(0usize) += points.len();
            *all.entry(*kind).or_default() += points.len();
        }
    }
    writeln!(t.images, "{name} anchors={counts:?}")?;
    let camera = pose(name, position);
    let mut photo = |label: &str, vegetation, v4| {
        t.renderer.set_material_options(MaterialOptions {
            vegetation,
            v4,
            ..Default::default()
        });
        settle(t, camera)?;
        capture(t, &format!("{name}-{label}"), camera, 0.)
    };
    let off = photo("off", false, false)?;
    let legacy = photo("v3", true, false)?;
    let current = photo("v4", true, true)?;
    let mut covered = 0;
    for (a, b) in off[PLANE..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(legacy[PLANE..].as_chunks::<4>().0.iter())
    {
        let [a, b] = [a, b].map(|p| f32::from_le_bytes(*p));
        ensure!(b >= a, "Foliage erased terrain depth");
        covered += usize::from(b > a);
    }
    let moving = capture(t, &format!("{name}-wind"), camera, 0.7)?;
    let changed = current[PLANE..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(moving[PLANE..].as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    let repeat = capture(t, &format!("{name}-repeat"), camera, 0.)?;
    ensure!(repeat == current, "Static scene changed for {name}");
    eprintln!("{name} covered={covered} wind={changed} {counts:?}");
    if matches!(name, "grove" | "rejoin" | "grass" | "bank") {
        ensure!(
            covered > 0 && changed > 0,
            "Missing foliage coverage at {name}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "Requires exclusive Vulkan, EXA_M10I_DIR and an isolated local sandbox"]
fn ecology_sites() -> Result<()> {
    sandbox("EXA_M10I_DIR", |t, start| {
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 10, |g, _| g.frame().world.flying)?;
        let mut all = BTreeMap::new();
        let mut tags = tags::Audit::new(&t.renderer);
        for (site, position) in [
            ("grass", [-191.5, 54., 16.5]),
            ("pine", [0.5, 64., 192.5]),
            ("desert", DESERT),
            ("wetland", [-127.5, 43., 192.5]),
            ("snow", [192.5, 91., 0.5]),
            ("ice", [-383.5, 42., -591.5]),
            ("bank", [-63.5, 29., 151.5]),
            ("grove", FOREST),
        ] {
            t.teleport(site, position, false)?;
            tags.record(t, site)?;
            review(t, site, position, &mut all)?;
        }
        tags.finish()?;
        let source = t.game.frame().frontier_source.context("No source")?;
        t.stop(false)?;
        ensure!(t.renderer.foliage.residency() == Default::default());
        let _ = t.game.start(start, settings::Mode::Sandbox)?;
        t.wait("reopen", 60, |g, r| {
            guard(r) && g.frame().frontier_source.is_some_and(|next| next != source)
        })?;
        review(t, "rejoin", FOREST, &mut all)?;
        eprintln!("Anchor totals {all:?}");
        ensure!(all.len() == 11);
        Ok(())
    })
}
