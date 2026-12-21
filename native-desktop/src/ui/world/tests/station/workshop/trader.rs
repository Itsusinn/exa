use super::{Channel, Run, Status};
use anyhow::{ensure, Context, Result};

// Same indoor segment and contact tolerance as the authoritative patrol.
fn on_route(index: u32, id: u32, [x, y, z]: [f32; 3]) -> bool {
    const EPS: f32 = 0.004;
    let home = 0x8200_0000 | ((index + 2048) << 12) | 2048;
    id == home
        && (x - (8.5 + 16. * index as f32)).abs() <= EPS
        && (7.0..=7. + EPS).contains(&y)
        && (8.5 - EPS..=9.5 + EPS).contains(&z)
}

#[test]
fn tracking_checks_contact_offset_and_home_identity() {
    let id = 0x8280_1800;
    assert!(on_route(1, id, [24.5, 7.002, 9.1]));
    assert!(!on_route(1, id, [24.5, 7.005, 9.1]));
    assert!(!on_route(1, id, [24.5, 7., 9.6]));
    assert!(!on_route(1, id + 1, [24.5, 7., 9.1]));
}

impl Run {
    pub(super) fn verify_privacy(&mut self) -> Result<()> {
        let layout = self.frame()?;
        let p = self
            .c
            .game
            .frame()
            .world
            .online()
            .and_then(|o| o.private())
            .context("Missing builder state")?;
        ensure!(p.tracking.total == 0 && p.tracking.rows.is_empty() && p.receipt.is_none());
        ensure!(
            matches!(self.receipt(Channel::Resident), Status::Idle)
                && matches!(self.receipt(Channel::Page), Status::Idle)
        );
        ensure!(layout.has("共 0 项"), "Builder tracking summary missing");
        Ok(())
    }

    fn page_state(&mut self, id: u64) -> Result<()> {
        let layout = self.frame()?;
        let p = self
            .c
            .game
            .frame()
            .world
            .online()
            .and_then(|o| o.private())
            .context("Missing trader state")?;
        let page = &p.tracking;
        let tail = id == 1;
        ensure!(page.total == 17 && page.request_id == id && page.next_after.is_some() != tail);
        ensure!(page.rows.len() == if tail { 1 } else { 16 });
        for (i, r) in page.rows.iter().enumerate() {
            let index = if tail { 17 } else { 1 + i as u32 };
            ensure!(
                on_route(index, r.id, r.position) && r.generation == 1,
                "Wrong patrol for row {index}: {:?} at {:?}",
                r.id,
                r.position
            );
        }
        ensure!(
            layout.has("共 17 项") && layout.hit("下一页").is_some() != tail,
            "Incorrect tracking controls"
        );
        // A moving patrol can cross a rounding boundary by a few ULPs.
        let [x, y, z] = page.rows[0].position;
        let first = format!("({x:.0}, {y:.0}, {z:.0})");
        if !layout.has(&first) {
            anyhow::bail!(
                "First tracking row missing for page request #{id} at {:?}",
                page.rows[0].position
            );
        }
        ensure!(
            matches!(self.receipt(Channel::Resident), Status::Completed(2, _))
                && p.vehicle_result.is_none()
        );
        eprintln!(
            "Trader tracking #{id}, {} of 17, first at {:?}",
            page.rows.len(),
            page.rows[0].position
        );
        Ok(())
    }

    pub(super) fn verify_trade(&mut self) -> Result<()> {
        self.page_state(2)?;
        let w = self.c.game.frame().world;
        let p = w
            .online()
            .and_then(|o| o.private())
            .context("Missing trade state")?;
        ensure!(p
            .receipt
            .as_ref()
            .is_some_and(|r| r.success && r.request_id == 2));
        ensure!(matches!(
            self.receipt(Channel::Page),
            Status::Completed(2, _)
        ));
        ensure!(w.inventory.revision == 1 && w.inventory.slots[9].is_none());
        ensure!(
            w.inventory
                .slots
                .iter()
                .flatten()
                .filter(|s| s.item_id == "exa:bandage")
                .map(|s| s.quantity)
                .sum::<u32>()
                == 3
        );
        Ok(())
    }

    pub(super) fn trade_and_page(&mut self) -> Result<()> {
        self.click_request(Channel::Resident, 1, "与居民交谈", true)?;
        let mut expected = self.c.game.frame().world.inventory.clone();
        ensure!(expected.slots[9]
            .take()
            .is_some_and(|s| s.item_id == "exa:plank" && s.quantity == 3));
        let stack = expected
            .slots
            .iter_mut()
            .flatten()
            .find(|s| s.item_id == "exa:bandage")
            .context("Missing bandage stack")?;
        ensure!(stack.quantity == 2);
        stack.quantity += 1;
        expected.revision += 1;
        self.click_request(Channel::Resident, 2, "木板 × 3 换 绷带 × 1", true)?;
        ensure!(
            self.c.game.frame().world.inventory == expected,
            "Incorrect trade inventory"
        );
        self.page_state(0)?;
        self.click_request(Channel::Page, 1, "下一页", true)?;
        self.page_state(1)?;
        self.click_request(Channel::Page, 2, "刷新首页", true)?;
        self.verify_trade()?;
        ensure!(
            self.frame()?.has("(24, 7,"),
            "Unexpected first coordinate after refresh"
        );
        Ok(())
    }
}
