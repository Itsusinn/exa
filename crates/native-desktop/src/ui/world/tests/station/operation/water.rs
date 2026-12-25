use super::*;
use exa_native_renderer::facility::Facility;
const EAST: (f32, f32) = (35.5, 34.5);
const SOUTH: (f32, f32) = (35.5, 43.5);
const VALVE: (f32, f32) = (30.5, 43.5);
const PUMP: (f32, f32) = (29.5, 43.5);
const MAIN: (f32, f32) = (30.5, 41.5);

fn status(g: &Controller, id: u64, text: &str) -> bool {
    g.frame()
        .world
        .terrain
        .equipment
        .get(&id)
        .and_then(|d| d.reading.as_ref())
        .is_some_and(|r| r.status.contains(text))
}

pub(super) fn stopped(g: &Controller) -> bool {
    [2, 6, 8].into_iter().all(|id| {
        status(g, id, "供电不足")
            || id == 8
                && status(g, 8, "库存已满")
                && Balance::read(g).is_ok_and(|b| b.stock == 64)
                && !g.frame().world.terrain.equipment[&15].enabled
    })
}

fn pumping(g: &Controller) -> bool {
    status(g, 6, "取水中")
        && status(g, 8, "净水中")
        && g.frame().world.terrain.equipment[&2]
            .reading
            .as_ref()
            .is_some_and(|r| r.flow_m3_s > 0.)
        && Balance::read(g).is_ok_and(|b| b.right > 1. && b.stock >= 4)
}

impl Run {
    pub(super) fn supply(&mut self, book: &mut Book) -> Result<()> {
        self.travel(&[NORTH])?;
        self.inspect_device(15)?;
        for (slot, request, label) in [(10, 1, "load-slot-9"), (15, 2, "load-slot-14")] {
            self.click_device(15, &format!("第 {slot} 格 ·"))?;
            self.submit(15, &format!("装入第 {slot} 格"), request)?;
            book.mark(&self.c.game, label)?;
        }
        self.submit(15, "启动", 3)?;
        ensure!(self.c.game.frame().world.terrain.equipment[&15].enabled);
        self.stable(book, "no-load")?;
        self.submit(15, "停机", 4)?;
        ensure!(!self.c.game.frame().world.terrain.equipment[&15].enabled);
        for (id, x, request, fault, label) in [
            (6, 27.5, 5, "供电不足", "without-power-6"),
            (8, 32.5, 6, "原水不足", "without-power-8"),
        ] {
            self.travel(&[(x, 34.5), (x, 36.5)])?;
            self.inspect_device(id)?;
            self.submit(id, "启动", request)?;
            self.wait(fault, |g| status(g, id, fault))?;
            self.visible(fault, false)?;
            book.mark(&self.c.game, label)?;
            self.travel(&[(x, 34.5)])?;
        }
        self.stable(book, "unpowered")?;
        self.travel(&[NORTH])?;
        self.inspect_device(15)?;
        self.submit(15, "启动", 7)?;
        self.wait("Water intake", |g| {
            status(g, 6, "取水中") && Balance::read(g).is_ok_and(|b| b.left > 0.)
        })?;
        book.mark(&self.c.game, "powered")
    }

    pub(super) fn transfer(&mut self, book: &mut Book) -> Result<()> {
        self.travel(&[EAST, SOUTH, VALVE])?;
        self.inspect_device(3)?;
        self.control(3, false)?;
        book.mark(&self.c.game, "control-3-false")?;
        self.travel(&[PUMP])?;
        self.inspect_device(2)?;
        self.control(2, true)?;
        book.mark(&self.c.game, "control-2-true")?;
        let start = Balance::read(&self.c.game)?;
        self.travel(&[VALVE])?;
        self.inspect_device(3)?;
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let b = Balance::read(&self.c.game)?;
            ensure!(b.right == 0. && b.stock == 0 && Instant::now() < end);
            if b.left >= 1350.
                && b.left + 1e-8 >= start.left + 50.
                && status(&self.c.game, 6, "取水中")
            {
                break;
            }
            self.frame()?;
        }
        book.mark(&self.c.game, "closed-valve")?;
        self.control(3, true)?;
        book.mark(&self.c.game, "control-3-true")?;
        self.travel(&[PUMP])?;
        self.inspect_device(2)?;
        self.wait("Pumping and purification", pumping)?;
        book.mark(&self.c.game, "pumping")
    }

    pub(super) fn disconnect_wire(&mut self, book: &mut Book) -> Result<()> {
        self.travel(&[VALVE, MAIN])?;
        let w = self.c.game.frame().world;
        let geometry = w.equipment_geometry_revision;
        let spares = w.inventory.slots.clone();
        ensure!(
            pumping(&self.c.game)
                && Balance::read(&self.c.game)?.stock < 64
                && w.terrain.equipment[&12].origin == [30, 48, 38]
        );
        self.remove_target(12)?;
        self.wait("Production stopped after cable removal", |g| {
            let w = g.frame().world;
            w.inventory.revision == 3
                && w.equipment_geometry_revision > geometry
                && w.terrain.equipment.len() == 14
                && !w.terrain.equipment.contains_key(&12)
                && stopped(g)
        })?;
        let lost = Balance::read(&self.c.game)?;
        ensure!(lost.stock < 64 && lost.right > 0.5);
        let frozen = facts!(&self.c.game);
        book.mark(&self.c.game, "wire-cut")?;
        self.travel(&[VALVE, PUMP])?;
        self.inspect_device(2)?;
        self.visible("供电不足", false)?;
        self.stable(book, "outage")?;
        self.travel(&[VALVE, MAIN])?;
        self.select_bar(6)?;
        self.aim_at([30.5, 48., 38.5])?;
        let layout = self.frame()?;
        let g = &mut self.c.game;
        ensure!(facts!(g) == frozen && stopped(g));
        let build = g.industry().context("Missing wiring preview")?;
        let geometry = build.geometry_revision;
        ensure!(
            build.target.is_none()
                && build.slot() == 6
                && build.quantity == 18
                && build.inventory_revision() == 3
        );
        let p = build.preview.context("Missed cable gap")?;
        ensure!(
            p.blocked.is_none()
                && p.device.origin == [30, 48, 38]
                && p.device.kind.item_id() == super::super::plan::CABLE
                && p.wire_faces == 19
        );
        let mut scene = Facility::default();
        scene.update(g)?;
        let ghost = scene
            .overlay()
            .placement
            .as_ref()
            .context("Missing reconnection preview")?;
        ensure!(
            ghost.origin == p.device.origin && ghost.blocked.is_none() && ghost.leads.faces == 19
        );
        let h = g
            .utility_preview_hints()
            .context("Missing adjacent cable hint")?;
        ensure!(
            h.power
                .contains("相邻电缆 2 段，同网可见 1 台发电机，开启且有燃料 1 台")
                && h.water.is_none()
                && h.server_status.is_none(),
            "Powered cable hint mismatch"
        );
        layout.hints(None, Some(&h.power))?;
        self.right();
        self.wait("Power restored", |g| {
            let w = g.frame().world;
            w.inventory.revision == 4
                && w.equipment_geometry_revision > geometry
                && w.terrain.equipment.len() == 15
                && w.terrain.equipment.contains_key(&16)
                && pumping(g)
                && Balance::read(g).is_ok_and(|b| {
                    b.stock >= lost.stock + 2
                        && b.left + b.right > lost.left + lost.right
                        && b.fuel < lost.fuel
                })
        })?;
        let w = self.c.game.frame().world;
        ensure!(w.inventory.slots == spares && !w.terrain.equipment.contains_key(&12));
        let cable = &w.terrain.equipment[&16];
        ensure!(cable.origin == [30, 48, 38] && cable.kind.item_id() == super::super::plan::CABLE);
        scene.update(&self.c.game)?;
        ensure!(scene.devices()[&16].leads.faces == 18 && !scene.devices().contains_key(&12));
        book.mark(&self.c.game, "restored")?;
        self.select_bar(2)?;
        self.target(16)
    }

    pub(super) fn protect(&mut self, book: &mut Book) -> Result<()> {
        self.travel(&[VALVE, SOUTH, EAST, NORTH])?;
        self.inspect_device(15)?;
        self.submit(15, "停机", 8)?;
        self.wait("Generator shutdown", stopped)?;
        self.stable(book, "generator-off")?;
        let w = self.c.game.frame().world;
        ensure!(
            !w.terrain.equipment[&15].enabled
                && !w.terrain.equipment[&15].is_empty()
                && w.container_error.is_empty()
        );
        let before = facts!(&self.c.game);
        self.remove_target(15)?;
        self.wait("Reject removal of nonempty generator", |g| {
            g.frame()
                .world
                .container_error
                .contains("仍有物料，不能拆除")
        })?;
        ensure!(
            facts!(&self.c.game) == before && self.c.game.frame().world.inventory.revision == 4
        );
        self.cooldown()
    }
}
