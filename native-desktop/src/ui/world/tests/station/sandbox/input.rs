//! Route chat, aiming and process controls through virtual desktop input.
use super::*;
use exa_native_client::{
    input::{Capture, Edge, Key},
    inspection::{Change, Feedback},
};
use winit::keyboard::{Key as Logical, NamedKey};

impl Run {
    fn command_key(&mut self, key: Key, text: Option<&str>) -> Result<()> {
        let logical = match key {
            Key::Enter => Logical::Named(NamedKey::Enter),
            Key::Escape => Logical::Named(NamedKey::Escape),
            _ => Logical::Character(text.context("Missing key text")?.into()),
        };
        for edge in [Edge::Press, Edge::Release] {
            self.c.sync_ui(&Forbidden);
            let ui = &mut self.c.ui;
            if ui.consumes() {
                ui.input.key(
                    &logical,
                    text,
                    edge == Edge::Press,
                    false,
                    ui.editing(),
                    &ui.platform,
                );
            }
            self.edge(key, edge);
        }
        Ok(())
    }

    pub(super) fn issue(&mut self, command: &str, receipt: &str) -> Result<()> {
        self.travel(&[])?;
        let start = seconds(&self.c.game)?;
        self.wait("Command cooldown", |g| {
            seconds(g).is_ok_and(|now| now >= start + 2)
        })?;
        ensure!(
            !self
                .c
                .game
                .frame()
                .world
                .log
                .iter()
                .any(|line| line.text.contains(receipt)),
            "Unexpected old command receipt"
        );
        self.command_key(Key::Slash, Some("/"))?;
        self.frame()?;
        ensure!(
            self.c.ui.editing() && self.c.game.capture() == Capture::Free,
            "Chat did not receive focus"
        );
        self.command_key(Key::Other(0), Some(command))?;
        ensure!(
            self.frame()?.has(&format!("/{command}")),
            "Missing command draft"
        );
        self.command_key(Key::Enter, None)?;
        self.frame()?;
        self.wait("New command receipt", |g| {
            g.frame()
                .world
                .log
                .iter()
                .any(|line| line.text.contains(receipt))
        })?;
        let layout = self.frame()?;
        ensure!(layout.has(receipt), "Command receipt clipped or missing");
        self.command_key(Key::Escape, None)?;
        self.frame()?;
        ensure!(!self.c.ui.editing());
        Ok(())
    }

    pub(super) fn aim_flow_device(&mut self, id: u64) -> Result<()> {
        self.travel(&[])?;
        let p = match id {
            1 => [-3., 82.5, 17.],
            3 => [-0.5, 81.5, 16.5],
            4 => [0.5, 81.5, 16.5],
            _ => anyhow::bail!("Unexpected target #{id}"),
        };
        self.aim_at(p)?;
        ensure!(
            self.c
                .game
                .industry()
                .and_then(|b| b.target)
                .is_some_and(|d| d.id == id),
            "Aim missed device #{id}"
        );
        Ok(())
    }

    pub(super) fn inspect_flow_device(&mut self, id: u64) -> Result<()> {
        self.aim_flow_device(id)?;
        self.tap(Key::E)?;
        ensure!(
            self.c.game.capture() == Capture::Free
                && self.c.game.inspection_target().is_some_and(|p| p.id == id)
        );
        let layout = self.frame()?;
        ensure!(layout.has("设备检查"), "Missing inspection title");
        ensure!(
            !layout.has("排空原水") && !layout.has("整批领取"),
            "Survival buttons in sandbox"
        );
        if let Some(p) = self.c.game.utility_panel() {
            ensure!(p.controls.is_none() && p.confirmation.is_none() && p.status.is_none());
        }
        if id == 3 {
            ensure!(
                layout.has("泵向 +X") && layout.has("测试动力") && layout.has("反转泵向"),
                "Missing pump direction or test power"
            );
        }
        Ok(())
    }

    pub(super) fn switch_flow(&mut self, id: u64, change: Change) -> Result<()> {
        self.inspect_flow_device(id)?;
        let label = match &change {
            Change::Pump(true) => "启动泵",
            Change::Pump(false) => "停止泵",
            Change::Valve(v) if *v == 0. => "全关",
            Change::Valve(v) if *v == 0.25 => "25%",
            _ => anyhow::bail!("Unexpected sandbox control"),
        };
        let before = self
            .c
            .game
            .inspection_target()
            .context("No inspection target")?;
        self.choose(label, None)?;
        ensure!(
            self.c
                .game
                .inspection()
                .is_some_and(|p| p.feedback == &Feedback::Sent(change.clone())),
            "Edit not sent"
        );
        self.wait("Flow control echo", |g| {
            g.inspection().is_some_and(|p| !p.busy())
        })?;
        let p = self
            .c
            .game
            .inspection()
            .context("Inspection ended before control echo")?;
        ensure!(
            p.device.id == id
                && p.feedback == &Feedback::Confirmed(change)
                && p.device.revision > before.revision
        );
        eprintln!(
            "Control confirmed for #{id} at revision {}",
            p.device.revision
        );
        self.cooldown()
    }
}
