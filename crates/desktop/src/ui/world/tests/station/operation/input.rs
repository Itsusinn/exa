//! Reuse construction checks for full glyphs and stable hit points. Send egui key events separately for paging.
use super::*;
use exa_client_runtime::{
    input::{Capture, Edge},
    inspection::{Change, Feedback},
    utility::UtilityStatus,
};
use winit::{
    event::{ElementState, MouseButton},
    keyboard::{Key as Logical, NamedKey},
};

impl Run {
    pub(in super::super) fn travel(&mut self, points: &[(f32, f32)]) -> Result<()> {
        if self.c.game.inspection().is_some() {
            self.tap(Key::Escape)?;
        }
        if self.c.game.capture() != Capture::Captured {
            self.capture()?;
        }
        for &(x, z) in points {
            self.walk(x, z)?;
        }
        Ok(())
    }

    pub(super) fn select_bar(&mut self, i: u8) -> Result<()> {
        self.tap(Key::Digit(i + 1))?;
        self.wait("Select hotbar slot", |g| {
            g.frame().world.inventory.selected == i
        })
    }

    pub(in super::super) fn aim_at(&mut self, p: [f32; 3]) -> Result<()> {
        let eye = self.c.game.camera().context("Missing camera")?.eye;
        let [x, y, z]: [f32; 3] = std::array::from_fn(|i| p[i] - eye[i]);
        self.look(x.atan2(-z), y.atan2(x.hypot(z)))?;
        self.frame()?;
        Ok(())
    }

    pub(super) fn target(&mut self, id: u64) -> Result<()> {
        self.travel(&[])?;
        let [x, y, z] = self
            .c
            .game
            .frame()
            .world
            .terrain
            .equipment
            .get(&id)
            .context("Missing target")?
            .origin;
        self.aim_at([
            x as f32 + 0.5,
            y as f32 + if matches!(id, 6 | 8) { 0.65 } else { 0.5 },
            z as f32 + 0.5,
        ])?;
        ensure!(
            self.c
                .game
                .industry()
                .and_then(|b| b.target)
                .is_some_and(|d| d.id == id),
            "Crosshair missed #{id}"
        );
        Ok(())
    }

    pub(super) fn remove_target(&mut self, id: u64) -> Result<()> {
        self.target(id)?;
        self.button(MouseButton::Left, ElementState::Pressed);
        self.button(MouseButton::Left, ElementState::Released);
        self.frame()?;
        Ok(())
    }

    pub(in super::super) fn inspect_device(&mut self, id: u64) -> Result<()> {
        self.target(id)?;
        self.tap(Key::E)?;
        ensure!(
            self.c.game.capture() == Capture::Free
                && self.c.game.inspection_target().is_some_and(|t| t.id == id)
        );
        ensure!(self.frame()?.has("设备检查"), "Missing inspection title");
        Ok(())
    }

    fn page(&mut self, up: bool) -> Result<()> {
        let (key, named) = if up {
            (Key::PageUp, NamedKey::PageUp)
        } else {
            (Key::PageDown, NamedKey::PageDown)
        };
        let logical = Logical::Named(named);
        for edge in [Edge::Press, Edge::Release] {
            self.c.sync_ui(&Forbidden);
            let ui = &mut self.c.ui;
            ensure!(ui.consumes() && ui.focused && !ui.blocked);
            ui.input.key(
                &logical,
                logical.to_text(),
                edge == Edge::Press,
                false,
                ui.editing(),
                &ui.platform,
            );
            self.edge(key, edge);
        }
        self.frame()?;
        Ok(())
    }

    pub(in super::super) fn visible(&mut self, label: &str, button: bool) -> Result<()> {
        for step in 0..26 {
            let layout = self.frame()?;
            if if button {
                layout.hit(label).is_some()
            } else {
                layout.has(label)
            } {
                return Ok(());
            }
            self.page(step < 10)?;
        }
        anyhow::bail!("Incomplete inspection text")
    }

    pub(in super::super) fn click_device(&mut self, id: u64, label: &str) -> Result<()> {
        let t = self
            .c
            .game
            .inspection_target()
            .context("Inspection page closed")?;
        ensure!(t.id == id);
        self.visible(label, true)?;
        ensure!(self.c.game.inspection_target() == Some(t));
        self.choose(label, None)?;
        ensure!(self
            .c
            .game
            .inspection_target()
            .is_some_and(|a| a.id == id && a.scope == t.scope));
        Ok(())
    }

    pub(in super::super) fn cooldown(&mut self) -> Result<()> {
        let until = self
            .c
            .game
            .frame()
            .world
            .online()
            .and_then(|o| o.tick())
            .context("Missing tick")?
            + 7;
        self.wait("Device edit interval", |g| {
            g.frame()
                .world
                .online()
                .and_then(|o| o.tick())
                .is_some_and(|t| t >= until)
        })
    }

    pub(in super::super) fn submit(&mut self, id: u64, label: &str, request_id: u64) -> Result<()> {
        let before = self
            .c
            .game
            .inspection_target()
            .context("Missing inspection target")?;
        self.click_device(id, label)?;
        ensure!(self.c.game.utility_status() == &UtilityStatus::Pending { id, request_id });
        self.wait("Local device receipt", |g| {
            !matches!(g.utility_status(), UtilityStatus::Pending { .. })
        })?;
        let UtilityStatus::Finished(r) = self.c.game.utility_status() else {
            anyhow::bail!("Missing local device receipt")
        };
        ensure!(r.success && r.id == id && r.request_id == request_id && !r.message.is_empty());
        self.wait("Device revision", |g| {
            g.inspection_target().is_some_and(|t| {
                t.scope == before.scope && t.id == id && t.revision > before.revision
            })
        })?;
        self.visible(&format!("上次本人请求 #{request_id} 已完成"), false)?;
        eprintln!("Local device request #{request_id} completed for device #{id}");
        self.cooldown()
    }

    pub(super) fn control(&mut self, id: u64, on: bool) -> Result<()> {
        let (label, change) = match (id, on) {
            (2, true) => ("启动泵", Change::Pump(true)),
            (3, false) => ("全关", Change::Valve(0.)),
            (3, true) => ("全开", Change::Valve(1.)),
            _ => anyhow::bail!("Unexpected control"),
        };
        let old = self
            .c
            .game
            .inspection_target()
            .context("Missing control target")?;
        self.click_device(id, label)?;
        ensure!(self
            .c
            .game
            .inspection()
            .is_some_and(|p| p.feedback == &Feedback::Sent(change.clone())));
        self.wait("Authoritative pump and valve readback", |g| {
            g.inspection().is_some_and(|p| !p.busy())
        })?;
        let p = self
            .c
            .game
            .inspection()
            .context("Inspection target disappeared")?;
        ensure!(
            p.feedback == &Feedback::Confirmed(change)
                && p.device.id == id
                && p.device.revision > old.revision
        );
        ensure!(if id == 2 {
            p.device.enabled && !p.device.pump_reversed
        } else {
            p.device.opening == if on { 1. } else { 0. }
        });
        self.cooldown()
    }
}
