//! 检查页沿用建站驱动的完整字形与连续同点检查，翻页另送 egui 键盘事件。
use super::*;
use exa_native_client::{
    input::{Capture, Edge},
    inspection::{Change, Feedback},
    utility::UtilityStatus,
};
use winit::{
    event::{ElementState, MouseButton},
    keyboard::{Key as Logical, NamedKey},
};

impl Run {
    pub(super) fn travel(&mut self, points: &[(f32, f32)]) -> Result<()> {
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
        self.wait("选中快捷栏", |g| {
            g.frame().world.inventory.selected == i
        })
    }

    pub(super) fn aim_at(&mut self, p: [f32; 3]) -> Result<()> {
        let eye = self.c.game.camera().context("缺相机")?.eye;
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
            .context("缺目标")?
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
            "准星未命中 #{id}"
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

    pub(super) fn inspect_device(&mut self, id: u64) -> Result<()> {
        self.target(id)?;
        self.tap(Key::E)?;
        ensure!(
            self.c.game.capture() == Capture::Free
                && self.c.game.inspection_target().is_some_and(|t| t.id == id)
        );
        ensure!(self.frame()?.has("设备检查"));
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

    pub(super) fn visible(&mut self, label: &str, button: bool) -> Result<()> {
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
        anyhow::bail!("检查页未显示完整文字 {label}")
    }

    pub(super) fn click_device(&mut self, id: u64, label: &str) -> Result<()> {
        let t = self.c.game.inspection_target().context("检查页已关闭")?;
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

    pub(super) fn cooldown(&mut self) -> Result<()> {
        let until = self
            .c
            .game
            .frame()
            .world
            .online()
            .and_then(|o| o.tick())
            .context("缺时刻")?
            + 7;
        self.wait("设备编辑间隔", |g| {
            g.frame()
                .world
                .online()
                .and_then(|o| o.tick())
                .is_some_and(|t| t >= until)
        })
    }

    pub(super) fn submit(&mut self, id: u64, label: &str, request_id: u64) -> Result<()> {
        let before = self.c.game.inspection_target().context("缺检查目标")?;
        self.click_device(id, label)?;
        ensure!(self.c.game.utility_status() == &UtilityStatus::Pending { id, request_id });
        self.wait("本人设备回执", |g| {
            !matches!(g.utility_status(), UtilityStatus::Pending { .. })
        })?;
        let UtilityStatus::Finished(r) = self.c.game.utility_status() else {
            anyhow::bail!("缺本人设备回执")
        };
        ensure!(r.success && r.id == id && r.request_id == request_id && !r.message.is_empty());
        self.wait("设备修订", |g| {
            g.inspection_target().is_some_and(|t| {
                t.scope == before.scope && t.id == id && t.revision > before.revision
            })
        })?;
        self.visible(&format!("上次本人请求 #{request_id} 已完成"), false)?;
        eprintln!("本人设备请求 #{request_id} 设备 #{id} {label} 已完成");
        self.cooldown()
    }

    pub(super) fn control(&mut self, id: u64, on: bool) -> Result<()> {
        let (label, change) = match (id, on) {
            (2, true) => ("启动泵", Change::Pump(true)),
            (3, false) => ("全关", Change::Valve(0.)),
            (3, true) => ("全开", Change::Valve(1.)),
            _ => anyhow::bail!("意外控制"),
        };
        let old = self.c.game.inspection_target().context("缺控制目标")?;
        self.click_device(id, label)?;
        ensure!(self
            .c
            .game
            .inspection()
            .is_some_and(|p| p.feedback == &Feedback::Sent(change.clone())));
        self.wait("泵阀权威回读", |g| {
            g.inspection().is_some_and(|p| !p.busy())
        })?;
        let p = self.c.game.inspection().context("检查目标消失")?;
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
