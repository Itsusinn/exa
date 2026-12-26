use super::{bag, change, Duration, Instant, Key, Run, AXLE, FRAME, SEAT};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{frontier::Status, input::Panel};

fn displacement(origin: f32, feet: f32, anchor: f32, ack: u32, last: u32) -> bool {
    last > ack && feet < origin - 0.2 && (feet - anchor).abs() < 0.01
}

impl Run {
    fn garage_command(&mut self, label: &str, request: u64, part: Option<&str>) -> Result<()> {
        let until = Instant::now() + Duration::from_millis(260);
        while Instant::now() < until {
            self.frame()?;
        }
        let mut expected = bag(&self.c.game);
        let mut rev = self.c.game.frame().world.inventory.revision;
        if let Some(id) = part {
            change(&mut expected, id, -1)?;
            rev += 1;
        }
        self.choose(label, Some(340.))
            .with_context(|| format!("Vehicle button #{request}"))?;
        let limit = Instant::now() + Duration::from_secs(3);
        loop {
            self.frame()?;
            match &self.c.ui.world.frontier.ui.feedback().vehicle {
                Status::Completed(id, _) if *id == request => break,
                Status::Rejected(..) | Status::Unsent => {
                    anyhow::bail!("Vehicle request #{request} rejected")
                }
                _ => ensure!(Instant::now() < limit, "Vehicle receipt #{request} missing"),
            }
        }
        let w = self.c.game.frame().world;
        ensure!(
            w.inventory.revision == rev && bag(&self.c.game) == expected,
            "Vehicle debit mismatch #{request}"
        );
        let rows = w
            .online()
            .and_then(|o| o.scene())
            .context("Missing vehicle scene")?
            .rows()
            .vehicles();
        let [v] = rows else {
            anyhow::bail!("Expected exactly one vehicle")
        };
        let installed = request.min(4) as usize - 1;
        ensure!(v
            .durability
            .iter()
            .enumerate()
            .all(|(i, hp)| *hp == (i < installed).then_some(100)));
        ensure!(
            v.fuel_millijoules == 0
                && v.driver.map(|d| d.player_id) == (request == 6).then_some(w.player_id)
        );
        eprintln!(
            "Vehicle receipt #{request}, inventory {rev}, vehicle #{} v{}, modules {:?}",
            v.target.id, v.target.revision, v.durability
        );
        Ok(())
    }

    pub(super) fn assemble_and_drive(&mut self) -> Result<()> {
        self.sight([49.5, 9., 27.5])?;
        for _ in 0..6 {
            self.advance_input(1. / 30.)?;
        }
        self.tap(Key::V)?;
        ensure!(self.c.ui.world.ui.panel == Panel::Frontier);
        self.garage_command("放置车架 · 背包 ", 1, Some(FRAME))?;
        self.choose("装配与维护", None)?;
        self.garage_command("安装前轴 · 背包 ", 2, Some(AXLE))?;
        self.garage_command("安装后轴 · 背包 ", 3, Some(AXLE))?;
        self.garage_command("安装车座 · 背包 ", 4, Some(SEAT))?;
        self.choose("返回车辆", None)?;
        self.garage_command("检查车辆", 5, None)?;
        self.garage_command("上车", 6, None)?;
        self.tap(Key::Escape)?;
        self.capture()?;
        let w = self.c.game.frame().world;
        let origin = w.authoritative_body().position;
        let ack = w.last_ack();
        let id = w
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(w.player_id))
            .context("Missing seated driver")?
            .0
            .target
            .id;
        self.forward(0., 14)?;
        for _ in 0..36 {
            self.advance_input(1. / 30.)?;
        }
        self.drain()?;
        let w = self.c.game.frame().world;
        let (v, _) = w
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(w.player_id))
            .context("Driver missing after movement")?;
        let feet = w.authoritative_body().position;
        eprintln!(
            "Pedal drive {origin:?} -> {feet:?}, vehicle #{} at {:?}, ack {ack} -> {}, pending {}",
            v.target.id,
            v.anchor,
            w.last_ack(),
            w.pending.len()
        );
        ensure!(v.target.id == id && v.driver.is_some_and(|d| d.player_id == w.player_id));
        ensure!(
            w.pending.is_empty()
                && displacement(origin[2], feet[2], v.anchor[2], ack, w.last_ack())
        );
        Ok(())
    }
}

#[test]
fn drive_requires_acknowledged_motion_with_matching_anchor() {
    assert!(displacement(27.5, 27.1, 27.1, 14, 15));
    assert!(!displacement(27.5, 27.1, 27.1, 14, 14));
    assert!(!displacement(27.5, 27.4, 27.4, 14, 15));
    assert!(!displacement(27.5, 27.1, 27.5, 14, 15));
}
