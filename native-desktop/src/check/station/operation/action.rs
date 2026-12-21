use super::*;
use winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};

#[derive(Default)]
pub(super) struct Click {
    hover: Option<Hit>,
    stable: usize,
    scroll: Option<u128>,
    pages: u8,
    pressed: bool,
    pub(super) released: bool,
    accepted: bool,
}

impl Send {
    pub(super) fn send(self, c: &mut Controls, keys: &mut Keys, dpi: f64) -> Result<Value> {
        ensure!(c.mode == Mode::Virtual && !c.ui.editing());
        match self {
            Self::Batch(b) => b.send(c, keys, dpi),
            Self::Walk(goal, e) => Input::Walk(goal, e).send(c, keys, dpi),
            Self::Page(k) => {
                ensure!(matches!(k, Key::PageUp | Key::PageDown));
                Batch::Key(k).send_utility_key(c, keys, dpi)
            }
            Self::Need(_) | Self::Remove => {
                ensure!(
                    c.focused
                        && !c.ui.consumes()
                        && c.ui.check_panel() == Panel::None
                        && c.game.capture() == Cursor::Captured
                );
                if let Self::Need(k) = self {
                    ensure!(matches!(k, Key::U | Key::H | Key::K));
                    for edge in [Edge::Press, Edge::Release] {
                        c.sync_ui(&NoPointer);
                        let used = c.translated(
                            Event::Key {
                                physical: k,
                                logical: k,
                                edge,
                                modifiers: Default::default(),
                            },
                            false,
                            false,
                            &NoPointer,
                        );
                        ensure!(used || edge == Edge::Release);
                    }
                    Ok(
                        json!({"virtual":"key","key":format!("{k:?}"),"edges":["down","up"],"ui_consumed":false}),
                    )
                } else {
                    for state in [ElementState::Pressed, ElementState::Released] {
                        c.route(
                            &WindowEvent::MouseInput {
                                device_id: DeviceId::dummy(),
                                button: MouseButton::Left,
                                state,
                            },
                            keys,
                            dpi,
                            &NoPointer,
                        );
                    }
                    Ok(json!({"virtual":"remove","edges":["down","up"]}))
                }
            }
        }
    }
}

impl Step {
    pub(super) fn label(self) -> Option<&'static str> {
        Some(match self {
            Single => "单人游戏",
            Survival => "生存世界",
            Home => "返回主菜单",
            Exit => "退出游戏",
            Capture => "视角",
            Adjust(label) | Verify(label) | Submit(_, label, _) => label,
            Control(3, true) => "全开",
            Control(3, false) => "全关",
            Control(2, true) => "启动泵",
            _ => return None,
        })
    }
    fn change(self) -> Result<Change> {
        Ok(match self {
            Control(3, true) => Change::Valve(1.),
            Control(3, false) => Change::Valve(0.),
            Control(2, true) => Change::Pump(true),
            _ => anyhow::bail!("Invalid control change"),
        })
    }
}

impl Route {
    pub(super) fn action(
        &mut self,
        start: &Startup,
        ui: &crate::ui::Overlay,
        panel: Panel,
    ) -> Result<&'static str> {
        let step = self.step()?;
        let request = ui.check_request();
        let action = ui.output.action.as_ref();
        if let Some(ticket) = self.pending_item.take() {
            ensure!(matches!(step, Need(..)) && self.sent && panel == Panel::None);
            ensure!(
                action.is_none() && request == "Other" && ui.check_items() == Some(&ticket),
                "Survival action mismatch"
            );
            return Ok("Items");
        }
        let up = self.click.released && !self.click.accepted;
        let inspection = up && matches!(step, Submit(..) | Adjust(_) | Control(..))
            || step == Close && self.sent && panel == Panel::Inspection;
        ensure!(
            request == if inspection { "Inspection" } else { "None" },
            "Unexpected dispatch: {request}"
        );
        Ok(match (step, up, action) {
            (Survival, true, Some(Action::Start(actual))) => {
                let mut wanted = start.clone();
                wanted.launch.mode = exa_native_client::settings::Mode::Survival;
                ensure!(panel == Panel::SinglePlayer && self.stops < 2 && **actual == wanted);
                "StartSurvival"
            }
            (Home, true, Some(Action::Disconnect)) if panel == Panel::Pause => "Disconnect",
            (Exit, true, Some(Action::RequestExit)) if panel == Panel::Home && self.stops == 2 => {
                "RequestExit"
            }
            (Survival | Home | Exit, true, _) => anyhow::bail!("Menu dispatch mismatch"),
            (_, _, None) => {
                if inspection {
                    "Inspection"
                } else {
                    "None"
                }
            }
            _ => anyhow::bail!("Unexpected menu action"),
        })
    }

    fn receipt(&mut self, step: Step, g: &Controller) -> Result<bool> {
        let id = match step {
            Submit(id, ..) | Control(id, _) => id,
            _ => return Ok(true),
        };
        let target = g.inspection_target().context("Missing inspection target")?;
        ensure!(target.id == id);
        if !self.click.accepted {
            match step {
                Submit(_, _, request_id) => {
                    ensure!(
                        self.requests + 1 == request_id
                            && g.utility_status() == &UtilityStatus::Pending { id, request_id },
                        "Device request not accepted"
                    );
                    self.requests = request_id;
                }
                _ => {
                    let change = step.change()?;
                    ensure!(g
                        .inspection()
                        .is_some_and(|v| v.feedback == &Feedback::Sent(change.clone())));
                }
            }
            self.click.accepted = true;
            return Ok(false);
        }
        match step {
            Submit(_, _, request_id) => {
                if matches!(g.utility_status(), UtilityStatus::Pending { .. }) {
                    return Ok(false);
                }
                let UtilityStatus::Finished(r) = g.utility_status() else {
                    anyhow::bail!("Missing receipt")
                };
                ensure!(
                    r.id == id && r.request_id == request_id && r.success && !r.message.is_empty()
                );
                if target.revision <= self.old {
                    return Ok(false);
                }
            }
            _ => {
                let page = g.inspection().context("Missing inspection page")?;
                if page.busy() {
                    return Ok(false);
                }
                ensure!(
                    target.revision > self.old
                        && page.feedback == &Feedback::Confirmed(step.change()?)
                );
            }
        }
        let tick = g
            .frame()
            .world
            .online()
            .and_then(|o| o.tick())
            .context("Missing tick")?;
        Ok(tick >= *self.until.get_or_insert(tick + 7))
    }

    pub(super) fn interact(&mut self, step: Step, p: &Page<'_>) -> Result<Option<Send>> {
        let g = &p.c.game;
        let name = step.label().context("Step has no control label")?;
        if self.click.released {
            if self.receipt(step, g)? {
                self.next();
            }
            return Ok(None);
        }
        let click = &mut self.click;
        if step == Capture {
            ensure!(p.layout.panel == Panel::None);
            if click.pressed {
                ensure!(g.capture() == Cursor::Captured);
                click.released = true;
                return Ok(Some(Send::Batch(Batch::Up(name))));
            }
            ensure!(g.capture() == Cursor::Free);
            if !p.ready
                || p.layout.consumes
                || p.c.ui.consumes()
                || !p.layout.has("左键开始控制视角")
            {
                return Ok(None);
            }
            click.pressed = click.stable > 0;
            click.stable += 1;
            return Ok(Some(Send::Batch(if click.pressed {
                Batch::Down(name, [640., 400.])
            } else {
                Batch::Hover(name, [640., 400.])
            })));
        }
        let panel = match step {
            Single | Exit => Panel::Home,
            Survival => Panel::SinglePlayer,
            Home => Panel::Pause,
            _ => Panel::Inspection,
        };
        ensure!(g.capture() == Cursor::Free && p.layout.panel == panel);
        if click
            .scroll
            .is_some_and(|t| p.us.saturating_sub(t) < 900_000)
        {
            return Ok(None);
        }
        if matches!(step, Verify(_)) && p.layout.has(name) {
            self.next();
            return Ok(None);
        }
        let hit = p.layout.find(name);
        if click.pressed {
            ensure!(
                hit == click.hover && hit.is_some(),
                "Control moved after press"
            );
            if let Submit(id, ..) | Control(id, _) = step {
                let t = g.inspection_target().context("Missing inspection target")?;
                ensure!(t.id == id);
                self.old = t.revision;
            }
            click.released = true;
            return Ok(Some(Send::Batch(Batch::Up(name))));
        }
        let Some(hit) = hit else {
            ensure!(
                panel == Panel::Inspection && click.pages < 4,
                "Control missing after paging"
            );
            click.pages += 1;
            click.hover = None;
            click.scroll = Some(p.us);
            return Ok(Some(Send::Page(if click.pages % 2 == 1 {
                Key::PageDown
            } else {
                Key::PageUp
            })));
        };
        let point = hit.center();
        if click.hover.as_ref() != Some(&hit) {
            click.hover = Some(hit);
            click.stable = 0;
            return Ok(Some(Send::Batch(Batch::Hover(name, point))));
        }
        click.stable += 1;
        if panel == Panel::Inspection && click.stable < 12 {
            return Ok(None);
        }
        click.pressed = true;
        Ok(Some(Send::Batch(Batch::Down(name, point))))
    }

    pub(super) fn walk(&mut self, p: &Page<'_>, goal: [f32; 2]) -> Result<Option<Send>> {
        let g = &p.c.game;
        let w = g.frame().world;
        let [x, _, z] = w.body.position;
        let [a, _, b] = w.authoritative_body().position;
        let dx = goal[0] - x;
        let dz = goal[1] - z;
        if dx.hypot(dz) > 0.09 {
            let edge = (!self.walking).then_some(Edge::Press);
            self.walking = true;
            let yaw = g.camera().context("Missing camera")?.view.yaw;
            if edge.is_none() && (dx.atan2(-dz) - yaw).abs() < 0.001 {
                return Ok(None);
            }
            return Ok(Some(Send::Walk(goal, edge)));
        }
        if self.walking {
            self.walking = false;
            return Ok(Some(Send::Walk(goal, Some(Edge::Release))));
        }
        if p.ready
            && (goal[0] - a).hypot(goal[1] - b) <= 0.09
            && !w
                .pending
                .iter()
                .any(|(_, i)| i.forward != 0. || i.strafe != 0.)
        {
            self.next()
        }
        Ok(None)
    }
}
