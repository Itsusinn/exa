//! Revisit the seed 12345 biome, ice and cave sites used by the graphics fixture.
use super::*;
use exa_client::presentation::near::terrain_surfaces;
use exa_protocol::{
    column_at, AIR, BASALT, BIRCH_LEAVES, BIRCH_WOOD, CLAY, COAL_ORE, COPPER_ORE, GRAVEL, ICE,
    IRON_ORE, MOSS_STONE, PINE_LEAVES, PINE_WOOD, SAND, SANDSTONE, SNOW, WATER,
};
use std::collections::BTreeSet;

const SITES: [(&str, [f32; 3]); 8] = [
    ("grassland", [-191.5, 54., 16.5]),
    ("forest", [-191.5, 53., 0.5]),
    ("taiga", [0.5, 64., 192.5]),
    ("desert", [192.5, 88., 16.5]),
    ("wetland", [-127.5, 43., 192.5]),
    ("snow", [192.5, 91., 0.5]),
    ("ice", [-383.5, 42., -591.5]),
    ("cave", [328.5, 14., 327.5]),
];

impl Trial {
    fn travel(&mut self, site: &str, [x, y, z]: [f32; 3]) -> Result<()> {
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
            frames >= 75 && w.authoritative_body().position == [x, y, z] && r.near_current == 392
        })
    }

    fn verify_near(&mut self, site: &str) -> Result<BTreeSet<u8>> {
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

    fn explore(&mut self, start: &Startup) -> Result<()> {
        let _ = self.game.focus(true);
        let _ = self.game.menu_presented();
        let _ = self.game.menu_presented();
        self.wait("birth", |g, r| {
            g.frame().connected && g.frame().local_running && r.near_current == 392
        })?;
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing session")?;
        let identity = fs::read(self.dir.join("client.uuid"))?;
        self.command("/fly on")?;
        self.wait("flight", |g, _| g.frame().world.flying)?;
        let mut all = BTreeSet::new();
        for (site, p) in SITES {
            self.travel(site, p)?;
            let cells = self.verify_near(site)?;
            let grid = &self.game.frame().world.terrain;
            let [x, y, z] = p.map(|v| v.floor() as i32);
            if site == "ice" {
                ensure!((0..y).any(|level| grid.get([x, level, z]) == ICE));
            }
            if site == "cave" {
                ensure!(
                    grid.get([x, y - 1, z]) != AIR
                        && (y + 4..128).any(|level| grid.get([x, level, z]) != AIR)
                );
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        ensure!((y..y + 4).all(|level| grid.get([x + dx, level, z + dz]) == AIR));
                    }
                }
            }
            all.extend(cells);
        }
        for id in [
            SAND,
            SANDSTONE,
            GRAVEL,
            CLAY,
            SNOW,
            ICE,
            MOSS_STONE,
            BASALT,
            BIRCH_WOOD,
            BIRCH_LEAVES,
            PINE_WOOD,
            PINE_LEAVES,
            COAL_ORE,
            IRON_ORE,
            COPPER_ORE,
            WATER,
        ] {
            ensure!(all.contains(&id), "Missing block {id}");
        }
        let cave = self.game.frame().world.terrain.blocks.clone();
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("rejoin", |g, r| {
            let w = g.frame().world;
            !w.flying && w.authoritative_body().grounded && r.near_current == 392
        })?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && fs::read(self.dir.join("client.uuid"))? == identity
        );
        ensure!(f
            .world
            .authoritative_body()
            .position
            .into_iter()
            .zip(SITES[7].1)
            .all(|(a, b)| (a - b).abs() < 0.1));
        ensure!(f.world.terrain.blocks == cave);
        self.verify_near("reopened cave")?;
        Ok(())
    }
}

#[test]
#[ignore = "Requires a fresh EXA_TERRAIN_RUN and exclusive sandbox loopback"]
fn biome_streaming() -> Result<()> {
    isolated(Trial::explore)
}
