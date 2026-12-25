use super::{craft::Ledger, driver::Run, plan::*};
use crate::ui::tests::Forbidden;
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    industry::equipment_ports,
    input::{Capture, Edge, Event, Key},
    utility::UtilityInventory,
    Controller,
};
use exa_native_renderer::facility::Facility;
use std::time::{Duration, Instant};

pub(super) fn devices(g: &Controller, count: usize) -> Result<()> {
    let w = g.frame().world;
    let mut scene = Facility::default();
    scene.update(g)?;
    let map = &w.terrain.equipment;
    ensure!(map.len() == count && scene.devices().len() == count);
    for (i, &(x, z, slot, _, _)) in PLAN[..count].iter().enumerate() {
        let id = i as u64 + 1;
        let d = map.get(&id).context("Missing authoritative device")?;
        ensure!(d.id == id && d.kind.item_id() == BAR[slot] && d.origin == [x, 48, z]);
        ensure!(d.valid() && d.axis == 0 && d.is_empty() && !d.enabled && !d.unit_enabled);
        ensure!(!d.pump_reversed && d.contents.is_empty() && d.internal_energy_j == 0.);
        let instance = scene
            .devices()
            .get(&id)
            .context("Missing published device")?;
        ensure!(instance.origin == d.origin && instance.device() == d);
        match id {
            1 | 5 => {
                let size = d.tank_size_or_default();
                ensure!((size.diameter, size.height) == (2, 3));
            }
            3 => ensure!(d.opening == 1.),
            8 => ensure!(d.utility == Some(UtilityInventory::DrinkingWater(0))),
            15 => ensure!(d.utility == Some(UtilityInventory::Fuel(0))),
            _ => {}
        }
        if (2..=5).contains(&id) {
            let left = equipment_ports(map.get(&(id - 1)).context("Missing upstream device")?);
            let right = equipment_ports(d);
            let a = left.get(1).context("Missing outlet")?;
            let b = right.first().context("Missing inlet")?;
            ensure!(a.position == [27. + id as f32, 48.5, 40.5] && a.position == b.position);
            ensure!(a.normal == [1, 0, 0] && b.normal == [-1, 0, 0]);
        }
    }
    if count == PLAN.len() {
        for (id, mask) in [
            (7, 32),
            (9, 34),
            (10, 2),
            (11, 34),
            (12, 18),
            (13, 2),
            (14, 32),
        ] {
            ensure!(scene.devices()[&id].leads.faces == mask);
        }
    }
    Ok(())
}

impl Run {
    pub(super) fn look(&mut self, yaw: f32, pitch: f32) -> Result<()> {
        let c = &mut self.c;
        ensure!(c.game.capture() == Capture::Captured && !c.ui.consumes());
        let view = c.game.camera().context("Missing camera")?.view;
        c.translated(
            Event::Motion {
                dx: f64::from(yaw - view.yaw) / 0.0025,
                dy: f64::from(view.pitch - pitch) / 0.0025,
            },
            false,
            false,
            &Forbidden,
        );
        Ok(())
    }

    pub(super) fn walk(&mut self, x: f32, z: f32) -> Result<()> {
        self.walk_at(x, 48., z)
    }

    pub(super) fn walk_at(&mut self, x: f32, height: f32, z: f32) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(12);
        let mut moving = false;
        loop {
            ensure!(Instant::now() < end, "Could not walk to ({x}, {z})");
            let w = self.c.game.frame().world;
            let [px, y, pz] = w.body.position;
            ensure!(w.body.grounded && (y - height).abs() < 0.01 && !w.flying);
            let (dx, dz) = (x - px, z - pz);
            let advance = dx.hypot(dz) > 0.09;
            if !advance
                && !moving
                && w.pending
                    .iter()
                    .all(|(_, input)| input.forward == 0. && input.strafe == 0.)
            {
                let [ax, ay, az] = w.authoritative_body().position;
                if (ax - x).hypot(az - z) <= 0.09 && (ay - height).abs() < 0.01 {
                    break;
                }
            }
            if advance {
                self.look(dx.atan2(-dz), -0.2)?;
            }
            if moving != advance {
                self.edge(Key::W, if advance { Edge::Press } else { Edge::Release });
                moving = advance;
            }
            self.frame()?;
        }
        Ok(())
    }

    fn preview(&mut self, i: usize) -> Result<()> {
        let (x, z, slot, adjacent, faces) = PLAN[i];
        let [a, b, c] = self.c.game.camera().context("Missing eye position")?.eye;
        let (dx, dz) = (x as f32 + 0.5 - a, z as f32 + 0.5 - c);
        self.look(dx.atan2(-dz), (48. - b).atan2(dx.hypot(dz)))?;
        let layout = self.frame()?;
        let g = &mut self.c.game;
        // Check where the view hits the F0 markers, then use shared preview to reject obstruction and invalid placement.
        let camera = g.camera().context("Missing preview camera")?;
        let [ex, ey, ez] = camera.eye;
        let distance = (48. - ey) / camera.view.pitch.tan();
        ensure!(distance > 0.);
        ensure!((ex + camera.view.yaw.sin() * distance).floor() == x as f32);
        ensure!((ez - camera.view.yaw.cos() * distance).floor() == z as f32);
        let terrain = &g.frame().world.terrain;
        // Stable block IDs from model/src/block.rs for plank and sandstone lines and shoreline water.
        let floor = if matches!(z, 40 | 37) { 7 } else { 10 };
        ensure!(terrain.get([x, 47, z]) == floor && terrain.get([x, 48, z]) == 0);
        ensure!(terrain.get([26, 47, 39]) == 6);
        let build = g.industry().context("Missing construction state")?;
        ensure!(build.target.is_none() && !build.route.active && build.route.pending.is_none());
        ensure!(build.slot() as usize == slot && build.inventory_revision() == 15 + i as u64);
        ensure!(build.error.is_empty() && build.axis == 0 && build.quantity > 0);
        let p = build.preview.context("Missed build surface")?;
        ensure!(p.blocked.is_none() && p.device.origin == [x, 48, z] && p.device.axis == 0);
        ensure!(p.device.kind.item_id() == BAR[slot] && build.selected == Some(p.device.kind));
        ensure!(p.wire_faces == faces);
        let mut scene = Facility::default();
        scene.update(g)?;
        let ghost = scene
            .overlay()
            .placement
            .as_ref()
            .context("Missing preview model")?;
        ensure!(
            ghost.origin == p.device.origin
                && ghost.blocked.is_none()
                && ghost.leads.faces == faces
        );
        let label = g.frame().world.item_label(BAR[slot]);
        ensure!(
            layout.has(&format!("{label} · 右键建造")),
            "Incomplete construction hints"
        );
        let hints = g.utility_preview_hints();
        if adjacent < 0 {
            ensure!(hints.is_none());
            return layout.hints(None, None);
        }
        let h = hints.context("Missing shared preview hints")?;
        let water = match i + 1 {
            6 => Some("近区常压罐 #1 · 水源 (26, 47, 39)"),
            8 => Some("近区常压罐 #5 · 使用罐内原水"),
            _ => None,
        };
        ensure!(h.server_status.is_none() && h.water.as_deref() == water);
        ensure!(
            h.power.starts_with(&format!(
                "近区推断（范围外接线未知，以服务端为准）· 相邻电缆 {adjacent} 段，"
            )),
            "Nearby cable count mismatch"
        );
        let summary = if BAR[slot] == CABLE || adjacent > 0 {
            "同网未见发电机。"
        } else {
            "未见接线，需与电缆面相邻。"
        };
        ensure!(h.power.ends_with(summary));
        layout.hints(water, Some(&h.power))
    }

    pub fn construct(&mut self, book: &mut Ledger) -> Result<()> {
        for (i, &(x, z, slot, _, _)) in PLAN.iter().enumerate() {
            let id = i as u64 + 1;
            if id == 6 {
                self.walk(35.5, 43.5)?;
                self.walk(35.5, 36.5)?;
            }
            self.walk(x as f32 + 0.5, z as f32 + if id <= 5 { 3.5 } else { -2.5 })?;
            self.tap(Key::Digit(slot as u8 + 1))?;
            self.wait("Select slot", |g| {
                g.frame().world.inventory.selected as usize == slot
            })?;
            self.preview(i)
                .with_context(|| format!("Preview item {id}"))?;
            let w = self.c.game.frame().world;
            let geometry = w.equipment_geometry_revision;
            let mut expected = w.inventory.slots.clone();
            let item = expected[slot].as_mut().context("Missing device item")?;
            ensure!(item.item_id == BAR[slot] && item.quantity > 0);
            item.quantity -= 1;
            if item.quantity == 0 {
                expected[slot] = None;
            }
            self.right();
            self.wait("Placement confirmation", |g| {
                let w = g.frame().world;
                w.inventory.revision == 15 + id
                    && w.equipment_geometry_revision > geometry
                    && w.terrain.equipment.contains_key(&id)
            })?;
            let w = self.c.game.frame().world;
            ensure!(w.inventory.slots == expected && w.inventory.selected as usize == slot);
            devices(&self.c.game, i + 1)?;
            book.change(BAR[slot], -1)?;
            book.audit(&self.c.game, 15 + id, 15)?;
            let tick = w
                .online()
                .and_then(|o| o.tick())
                .context("Missing authoritative tick")?;
            self.wait("Build cooldown", |g| {
                g.frame()
                    .world
                    .online()
                    .and_then(|o| o.tick())
                    .is_some_and(|n| n >= tick + 7)
            })?;
            eprintln!("Item {id} {} confirmed at ({x}, 48, {z})", BAR[slot]);
        }
        book.final_stock(&self.c.game)?;
        self.walk(30.5, 31.75)?;
        self.walk(34.5, 33.5)?;
        self.walk(30.5, 34.5)
    }
}
