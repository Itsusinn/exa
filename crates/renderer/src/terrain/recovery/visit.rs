//! Shared streaming checks for visits to generated sites.
use super::*;
use exa_client_runtime::input::{Edge, Event, Key as Physical};
use exa_client_session::presentation::near::terrain_surfaces;
use exa_protocol::column_at;
use std::collections::BTreeSet;

pub(super) fn key(g: &mut Controller, key: Physical, edge: Edge) {
    let _ = g.event(
        Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        false,
    );
}

impl Trial {
    pub(super) fn reopen_at(&mut self, start: &Startup, pos: [f32; 3]) -> Result<()> {
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing session")?;
        let identity = fs::read(self.dir.join("client.uuid"))?;
        let bag = self.game.frame().world.inventory.clone();
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("rejoin", |g, r| {
            g.frame().world.authoritative_body().grounded && r.near_current == 392
        })?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && fs::read(self.dir.join("client.uuid"))? == identity
        );
        let w = f.world;
        ensure!(
            !w.flying
                && w.authoritative_body()
                    .position
                    .into_iter()
                    .zip(pos)
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        ensure!(bag.slots == w.inventory.slots && bag.selected == w.inventory.selected);
        self.verify_near("reopened")?;
        Ok(())
    }

    pub(super) fn enter_world(&mut self) -> Result<()> {
        let _ = self.game.focus(true);
        let _ = self.game.menu_presented();
        let _ = self.game.menu_presented();
        self.wait("birth", |g, r| {
            g.frame().connected && g.frame().local_running && r.near_current == 392
        })
    }
    pub(super) fn travel(&mut self, site: &str, [x, y, z]: [f32; 3], hold: usize) -> Result<()> {
        thread::sleep(Duration::from_millis(620));
        self.command(&format!("/tp {x} {y} {z}"))?;
        self.wait(site, |g, r| {
            let w = g.frame().world;
            w.flying
                && w.authoritative_body().position == [x, y, z]
                && w.distant.center == column_at([x, y, z])
                && r.near_current == 392
        })?;
        let mut frames = 0;
        self.wait("hold", |g, r| {
            let w = g.frame().world;
            frames += 1;
            frames >= hold && w.authoritative_body().position == [x, y, z] && r.near_current == 392
        })
    }

    pub(super) fn verify_near(&mut self, site: &str) -> Result<BTreeSet<u8>> {
        let frame = self.terrain.update(&mut self.game, |v| Ok(Rc::from(v)))?;
        ensure!(frame.destination_ready() && frame.near_current() == 392);
        let w = self.game.frame().world;
        let mut cells = BTreeSet::new();
        let mut origins = BTreeSet::new();
        let mut faces = 0;
        let mut liquid = 0;
        for &(ticket, show) in &self.terrain.visible {
            let Ticket::Near { origin, .. } = ticket else {
                continue;
            };
            ensure!(show && origins.insert(origin));
            let section = w
                .terrain
                .blocks
                .get(&origin)
                .context("Retained unloaded section")?;
            cells.extend(section.iter().copied());
            let (solid, water, anchors) = terrain_surfaces(w, origin);
            faces += solid.faces.len();
            liquid += water.vertices.len();
            let data = Geometry::Near {
                solid,
                water,
                anchors: anchors
                    .into_groups()
                    .map(|(kind, points)| (kind, points.collect()))
                    .collect(),
            };
            let expected = Packet::upload(&data, |v| Ok(v.to_vec()))?;
            let actual = &self.terrain.resident[&ticket];
            ensure!(
                actual.split == expected.split
                    && actual.count == expected.count
                    && actual.buffer.as_deref() == expected.buffer.as_deref()
                    && actual.anchors == expected.anchors,
                "Stale section at {origin:?} in {site}"
            );
        }
        ensure!(origins.len() == 392 && faces > 0);
        eprintln!("{site}: 392 matching sections, {faces} faces, {liquid} water vertices, blocks {cells:?}");
        Ok(cells)
    }
}
