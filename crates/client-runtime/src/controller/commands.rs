//! Route input edges and panel tickets with the scope and view sampled for this event.
use super::{
    feedback, input, ActionNotice, Capture, Controller, Effects, Gesture, Intent, Panel, Scope,
    Shortcut, View,
};
use crate::{host::DispatchFailure, Command, CommandError};
use exa_client_session::session::{ActionFailure, EditFailure, SubmittedEdit};
use input::Command as Key;
use std::time::Instant;

fn problem(error: &DispatchFailure, editing: bool) -> &'static str {
    use DispatchFailure::{Command, Edit};
    match error {
        Edit(EditFailure::NoTarget) => "未发送 · 靠近并瞄准方块表面",
        Edit(EditFailure::MissingDesign) => "未发送 · 按 J 准备塔体设计",
        Command(CommandError::Unavailable)
        | Edit(EditFailure::Action(ActionFailure::Unavailable))
            if editing =>
        {
            "未发送 · 等快捷栏同步后再试"
        }
        Command(CommandError::Stale) => "未发送 · 目标或物品已变化，请重选",
        _ => "未发送 · 检查连接，稍后重试",
    }
}

impl Controller {
    pub fn dispatch(&mut self, scope: Scope, command: Command) -> Effects<'static> {
        let allowed = match command {
            Command::Craft(_) => self.context.panel == Panel::Craft,
            Command::EditBlock { .. } | Command::SelectSlot(_) => {
                self.capture() == Capture::Captured
            }
            _ => true,
        };
        let result = if self.context.focused && allowed {
            self.submit(scope, command)
        } else {
            Err(CommandError::Unavailable)
        };
        Effects {
            dispatch: Some(result),
            ..self.sync()
        }
    }

    fn submit(&mut self, scope: Scope, command: Command) -> Result<(), CommandError> {
        if scope != self.host.frame().scope || self.capture() != Capture::Captured {
            return self.host.dispatch(scope, command);
        }
        let edit = match &command {
            Command::EditBlock { .. } => true,
            Command::Inventory(action) if action.world_request() => false,
            _ => return self.host.dispatch(scope, command),
        };
        let result = self.host.dispatch_with_edit(scope, command);
        let now = Instant::now();
        match result {
            Err(error) => {
                self.observer
                    .report(ActionNotice::Problem(problem(&error, edit)), now);
                return Err(error.into());
            }
            Ok(Some(SubmittedEdit::Block {
                target,
                face,
                place,
                yaw,
            })) => {
                self.observer.observe(
                    &self.host.frame(),
                    feedback::Intent::Edit {
                        target,
                        face,
                        place,
                        yaw,
                    },
                    now,
                );
            }
            Ok(Some(SubmittedEdit::Equipment)) => self
                .observer
                .report(ActionNotice::Waiting("设备操作已提交，等待同步…"), now),
            Ok(None) => self
                .observer
                .report(ActionNotice::Waiting("行动已提交，等待确认…"), now),
        }
        Ok(())
    }

    pub(super) fn consume<'a>(&mut self, out: input::Output<'a>) -> Effects<'a> {
        // Every input event and sync (including each tick) ends the shared HUD/renderer query.
        self.crosshair.take();
        self.preview_suppressed = self.input.shift_held()
            && (self.preview_suppressed || out.command.is_some() || self.frame().world.flying);
        self.update_preview(false);
        if out.release_controls {
            self.gesture = None;
            self.observer = Default::default();

            self.host.release_inputs();
        } else if out.cancel_route {
            self.host.cancel_route();
        }
        if self.context.route_active {
            self.host.sync_route(&mut self.input, &mut self.context);
        }
        let mut effects = Effects {
            cursor: out.cursor,
            cancel_route: out.cancel_route,
            ..Effects::default()
        };
        let Some(command) = out.command else {
            return effects;
        };
        let scope = self.host.frame().scope;
        let view = self.input.view();
        match command {
            // The read-only demo suppresses editing gestures and retry notices.
            Key::Mine | Key::Place | Key::SelectSlot(_) | Key::TogglePipe | Key::Rotate
                if self.context.world.is_some_and(|world| world.demo) => {}
            Key::TogglePipe | Key::PipePoint | Key::Rotate => {
                effects.dispatch = Some(self.host.industry_key(view, command));
                self.host.sync_route(&mut self.input, &mut self.context);
            }
            Key::Mine | Key::Place => {
                let place = command == Key::Place;
                self.gesture = Some(if place { Gesture::Place } else { Gesture::Mine });
                let edit = Command::EditBlock {
                    yaw: view.yaw,
                    pitch: view.pitch,
                    place,
                };
                effects.dispatch = Some(self.submit(scope, edit));
            }
            Key::SelectSlot(slot) => {
                effects.dispatch = Some(self.submit(scope, Command::SelectSlot(slot)));
                self.host.sync_slot(&mut self.input);
            }
            _ => effects.intent = self.intent(scope, view, command),
        }
        effects
    }

    fn intent<'a>(&mut self, scope: Scope, view: View, command: Key<'a>) -> Option<Intent<'a>> {
        let mut intent = Intent {
            scope,
            view,
            command,
            inventory: None,
        };
        let Some(items) = self.host.inventory(view) else {
            return Some(intent);
        };
        intent.inventory = items.shortcut(self.context.panel, command);
        if self.context.panel == Panel::None && intent.inventory == Some(Shortcut::Unavailable) {
            let reason = match command {
                Key::Gather | Key::ClaimProvisions | Key::UseSlot(_)
                    if items.provision_pending() =>
                {
                    return None
                }
                Key::UseSlot(i) if items.portion(i).is_some_and(|p| p.gain == 0) => {
                    "已经满了，无需使用。"
                }
                Key::Interact => "未找到目标 · 靠近并瞄准容器或设备再按 E",
                Key::Gather => "未找到采集点 · 瞄准近处水面、草地或树叶再按 H",
                Key::UseSlot(_) => "快捷栏为空 · 选中食物或饮用水再按 U",
                _ => "当前无法操作，请稍后重试",
            };
            self.observer
                .report(ActionNotice::Problem(reason), Instant::now());
        }
        Some(intent)
    }
}
