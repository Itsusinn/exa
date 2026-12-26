use super::{Menu, Navigation};
use crate::theme::{self, Role, DANGER, MUTED};
use egui::{Event, RawInput, Ui};
use exa_client_runtime::input::{Binding, Bindings, Key, ACTIONS};

pub(super) struct Capture {
    pub action: Binding,
    pub notice: String,
}

impl Menu {
    pub fn cancel_binding(&mut self) {
        self.listening = None;
    }

    pub(super) fn capture_binding(&mut self, raw: &mut RawInput) {
        let Some(capture) = &self.listening else {
            return;
        };
        let action = capture.action;
        let mut captured = false;
        raw.events.retain(|event| {
            let Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat,
                modifiers,
            } = event
            else {
                return !matches!(event, Event::Text(_));
            };
            if captured || *repeat {
                return false;
            }
            captured = true;
            if *key == egui::Key::Escape {
                self.cancel_binding();
                return false;
            }
            let key = physical_key.unwrap_or(*key);
            let Some(next) = Key::bind_key(key.name()).filter(|_| modifiers.is_none()) else {
                self.listening = Some(Capture {
                    action,
                    notice: "请单独按 A–Z 或空格键，Esc 取消".into(),
                });
                return false;
            };
            match self.settings.bindings.assign(action, next) {
                Ok(()) => self.cancel_binding(),
                Err(other) => {
                    self.listening = Some(Capture {
                        action,
                        notice: format!("已用于「{other}」，请换一个键"),
                    });
                }
            }
            false
        });
    }
}

pub(super) fn rows(
    ui: &mut Ui,
    nav: &mut Navigation,
    keys: &mut Bindings,
    listening: &mut Option<Capture>,
) {
    ui.colored_label(MUTED, "选择操作后按 A–Z 或空格键，立即生效。");
    ui.add_space(6.);
    for action in ACTIONS {
        let pending = listening.as_ref().is_some_and(|wait| wait.action == action);
        let key = keys.key(action.default).bind_name().unwrap();
        let shown = if pending { "按下新键…" } else { key };
        let response = ui
            .push_id(action.id, |ui| {
                theme::button(ui, action.label, Role::Normal, Some(shown))
            })
            .inner;
        nav.record(action.label, &response, false);
        if response.clicked() && ui.ctx().current_pass_index() == 0 {
            *listening = (!pending).then_some(Capture {
                action,
                notice: String::new(),
            });
        }
        if let Some(wait) = listening
            .as_ref()
            .filter(|wait| wait.action == action && !wait.notice.is_empty())
        {
            ui.colored_label(DANGER, &wait.notice).scroll_to_me(None);
        }
    }
    ui.separator();
    ui.label("固定操作");
    for line in [
        "Tab 面板　B 状态　T 任务　C 制作",
        "Esc 菜单或返回　F1 开局提示　/ 聊天",
        "方向键 移动　Ctrl 加速　Shift 详情或飞行下降",
        "1–9 或滚轮 快捷栏　左键采集　右键放置",
    ] {
        ui.colored_label(MUTED, line);
    }
    ui.add_space(6.);
    let response = theme::button(ui, "恢复默认按键", Role::Normal, None);
    nav.record("恢复默认按键", &response, false);
    if response.clicked() && ui.ctx().current_pass_index() == 0 {
        *keys = Bindings::default();
        *listening = None;
    }
}
