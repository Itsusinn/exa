use super::{bag, change, Duration, Edge, Instant, Key, Run, IRON, PINE, STONE};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::input::{Capture, Panel};
use winit::event::{ElementState, MouseButton};

impl Run {
    pub(super) fn approach(&mut self, x: f32, z: f32) -> Result<()> {
        for _ in 0..160 {
            let [px, py, pz] = self.c.game.frame().world.body.position;
            let (dx, dz) = (x - px, z - pz);
            if dx.hypot(dz) < 0.09 {
                self.drain()?;
                let [ax, _, az] = self.c.game.frame().world.authoritative_body().position;
                ensure!((ax - x).hypot(az - z) < 0.09, "Arrival mismatch");
                return Ok(());
            }
            self.look(dx.atan2(-dz), 0.)?;
            let jump = px > 46. && py < 25.2;
            self.edge(Key::W, Edge::Press);
            if jump {
                self.edge(Key::Space, Edge::Press);
            }
            self.advance_input(1. / 30.)?;
            self.edge(Key::W, Edge::Release);
            if jump {
                self.edge(Key::Space, Edge::Release);
            }
        }
        anyhow::bail!(
            "Walk stalled at {:?} towards {x}, {z}",
            self.c.game.frame().world.body.position
        )
    }

    pub(super) fn grid_click(&mut self, index: usize) -> Result<()> {
        let n = if index < 9 { index + 1 } else { index - 8 };
        let point = self
            .frame()?
            .inventory_key(n, index < 9)
            .context("Missing complete inventory key")?;
        self.point(point);
        for state in [ElementState::Pressed, ElementState::Released] {
            ensure!(
                self.frame()?.inventory_key(n, index < 9) == Some(point),
                "Inventory key moved"
            );
            self.button(MouseButton::Left, state);
        }
        self.frame()?;
        Ok(())
    }

    pub(super) fn bare(&mut self) -> Result<()> {
        let mut after = self.c.game.frame().world.inventory.clone();
        if after.slots[7].is_some() {
            let dest = after
                .slots
                .iter()
                .enumerate()
                .skip(9)
                .find(|(_, s)| s.is_none())
                .context("No space for bare-hand mining")?
                .0;
            after.slots.swap(7, dest);
            after.revision += 1;
            self.tap(Key::Tab)?;
            ensure!(self.c.ui.world.ui.panel == Panel::Inventory);
            self.grid_click(7)?;
            self.grid_click(dest)?;
            self.wait("Move stack to backpack", |g| {
                g.frame().world.inventory == after
            })?;
            self.tap(Key::Tab)?;
            self.capture()?;
            eprintln!("Moved hotbar stack to slot {}", dest + 1);
        }
        if self.c.game.frame().world.inventory.selected != 7 {
            self.tap(Key::Digit(8))?;
            self.wait("Select bare hands", |g| {
                g.frame().world.inventory.selected == 7
            })?;
        }
        ensure!(
            self.c.game.capture() == Capture::Captured
                && self.c.game.frame().world.inventory.slots[7].is_none()
        );
        Ok(())
    }

    pub(super) fn mine(&mut self, cell: [i32; 3], expected: Option<&str>) -> Result<()> {
        self.bare()?;
        let until = Instant::now() + Duration::from_millis(260);
        while Instant::now() < until {
            self.frame()?;
        }
        let g = &self.c.game;
        let hit = g.block_target();
        ensure!(hit == Some(cell), "Ray hit {hit:?}, expected {cell:?}");
        let w = g.frame().world;
        ensure!(w.inventory.selected == 7 && w.inventory.slots[7].is_none() && !w.flying);
        let item = w
            .item_registry
            .as_ref()
            .and_then(|r| r.block_item_id(w.terrain.get(cell)))
            .context("Missing block item")?
            .to_owned();
        ensure!(
            expected.is_none_or(|id| id == item),
            "Unexpected block {item} at {cell:?}"
        );
        let mut after = bag(g);
        change(&mut after, &item, 1)?;
        let rev = w.inventory.revision + 1;
        self.button(MouseButton::Left, ElementState::Pressed);
        self.button(MouseButton::Left, ElementState::Released);
        let limit = Instant::now() + Duration::from_secs(4);
        loop {
            self.frame()?;
            let g = &self.c.game;
            let w = g.frame().world;
            ensure!(
                w.inventory.revision <= rev && Instant::now() < limit,
                "Missing or duplicate mine at {cell:?}, revision {}, expected {rev}",
                w.inventory.revision
            );
            if w.inventory.revision == rev
                && w.terrain.get(cell) == 0
                && g.block_target() != Some(cell)
            {
                ensure!(bag(g) == after, "Incorrect collection at {cell:?}");
                eprintln!("Mine {cell:?} {item}, revision {rev}");
                return Ok(());
            }
        }
    }

    pub(super) fn harvest(&mut self) -> Result<()> {
        self.bare()?;
        self.forward(0., 16)?;
        self.forward(std::f32::consts::FRAC_PI_2, 29)?;
        for i in 0..3 {
            if i == 2 {
                self.approach(40.5, 26.5)?;
                self.look(0., 1.45)?;
            } else {
                self.sight([40.01, 25.5 + i as f32, 26.5])?;
            }
            let cell = self.c.game.block_target().context("Missing pine")?;
            self.mine(cell, Some(PINE))?;
        }
        self.approach(41.5, 26.5)?;
        self.approach(49.5, 29.5)?;
        self.look(0., -1.45)?;
        for _ in 0..30 {
            if self.c.game.frame().world.body.position[1] < 9.1 {
                break;
            }
            let cell = self.c.game.block_target().context("Missing floor")?;
            ensure!(cell[0] == 49 && cell[2] == 29 && cell[1] >= 9);
            self.mine(cell, None)?;
            self.wait("Landing after mining", |g| {
                let body = g.frame().world.authoritative_body();
                body.grounded && body.position[1] < cell[1] as f32 + 0.1
            })?;
        }
        ensure!((self.c.game.frame().world.body.position[1] - 9.).abs() < 0.1);
        for depth in 0..5 {
            for dx in [0, -1, 1] {
                if depth == 0 && dx == 0 {
                    continue;
                }
                for dy in [1, 0, 2] {
                    let cell = [49 + dx, 9 + dy, 29 - depth];
                    self.sight(cell.map(|v| v as f32 + 0.5))?;
                    self.mine(cell, None)?;
                }
            }
        }
        let stock = bag(&self.c.game);
        eprintln!("Collected {stock:?}");
        ensure!(
            stock.get(IRON) == Some(&27)
                && stock.get(STONE) == Some(&10)
                && stock.get(PINE) == Some(&3)
        );
        Ok(())
    }
}
