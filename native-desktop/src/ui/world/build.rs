//! B 只编辑本地建造规格。旋转、铺管、取消和放置始终由控制器解释。
use super::{Controls, Panel, Pointer, Request, Scope, Status, Ui};
use exa_native_client::{
    audio::Cue,
    controller::{Effects, Intent},
    input::Command,
    inventory::Target,
    Controller,
};
use exa_native_ui::{
    build::{self, Hints, Specs},
    egui,
    hud::{Hint, View},
    Output,
};
use std::time::Duration;

mod reader;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::ui) struct Page {
    specs: Specs,
    opening: bool,
    leaving: Option<(Scope, Panel)>,
    pub editing: bool,
    layout: u64,
    unpresented: bool,
    staged_import: bool,
    reader: reader::Reader,
}

pub(crate) enum Action {
    Apply(build::Request),
    Import(build::Import),
    Leave(Ui),
}

impl Controls {
    pub fn open_build(&mut self, intent: &Intent<'_>, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() {
            return;
        }
        let Some(ui) = Specs::open(&self.game, intent) else {
            self.ui
                .warn("请先选中储罐或蒸馏塔，再按 B 调整规格。".into());
            return;
        };
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(ui);
        self.ui.world.build.opening = true;
        let effects = self.game.set_ui(ui);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

impl Page {
    pub fn reset(&mut self) {
        self.specs.reset();
        self.leaving = None;
        self.opening = false;
        self.editing = false;
        self.unpresented = false;
        self.staged_import = false;
        self.layout = self.layout.wrapping_add(1);
        // 关页不释放读盘名额。旧任务即使尚未返回，也不能借重开页面再派一个。
        self.reader.invalidate();
    }

    fn discard_unpresented(&mut self) {
        if std::mem::take(&mut self.unpresented) {
            self.specs
                .discard_unpresented(std::mem::take(&mut self.staged_import));
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        // 新帧的键盘意图会先于 begin 到达，先清理旧帧，不能把新按键一起清掉。
        self.discard_unpresented();
        if self.leaving.is_some() || intent.inventory.is_some() {
            return;
        }
        self.specs.intent(intent);
        // 首次 begin 前 Specs 尚无选中项，仍须记住同批的第一次离页。
        let panel = match intent.command {
            Command::Close(Panel::Build) => Panel::None,
            Command::Open(Panel::Inventory) => Panel::Inventory,
            _ => return,
        };
        self.leaving = Some((intent.scope, panel));
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut egui::RawInput,
        sound: bool,
    ) -> build::Pass<'a> {
        self.discard_unpresented();
        self.layout = self.layout.wrapping_add(1);
        self.unpresented = true;
        if self.leaving.is_some() {
            raw.events.clear();
        }
        self.specs.begin(game, raw, sound)
    }

    pub fn collect(
        &mut self,
        result: build::Output,
        output: &mut Output,
        sound: bool,
    ) -> Option<Request> {
        output.consumed |= result.consumed;
        // 改变 Controller 焦点会更换操作作用域。数字框只切换平台文本输入。
        self.editing = output.full.platform_output.ime.is_some();
        let opening = std::mem::take(&mut self.opening);
        let leave = self.leaving.take().filter(|(s, _)| *s == result.scope);
        output.cue = result.cue.or_else(|| {
            (sound && (opening || leave.is_some()) && result.error.is_none()).then_some(Cue::Click)
        });
        let action = if let Some(ui) = result.ui {
            Action::Leave(ui)
        } else if let Some((_, panel)) = leave {
            Action::Leave(Ui {
                panel,
                ..Default::default()
            })
        } else if let Some(apply) = result.request {
            Action::Apply(apply)
        } else {
            let import = result.import?;
            self.staged_import = true;
            Action::Import(import)
        };
        Some(Request::Build(result.scope, self.layout, Box::new(action)))
    }
}

impl Status {
    pub(super) fn dispatch_build(
        &mut self,
        game: &mut Controller,
        scope: Scope,
        layout: u64,
        action: Action,
    ) -> Effects<'static> {
        if !self.focused
            || self.menu.visible()
            || self.world.ui.panel != Panel::Build
            || self.world.hud.consumes(None)
            || game.frame().scope != scope
            || !self.world.build.unpresented
            || self.world.build.layout != layout
        {
            return Effects::default();
        }
        let page = &mut self.world.build;
        let ui = match action {
            Action::Apply(request) => match request.dispatch(&mut page.specs, game) {
                Ok(ui) => ui,
                Err(error) => {
                    // Specs 在页内展示错误，保留输入，避免第二次提示。
                    eprintln!("建造规格未应用 {error:?}");
                    return Effects::default();
                }
            },
            Action::Import(import) => {
                page.staged_import = false;
                page.reader
                    .start(scope, import, &self.paths, &mut page.specs, game);
                return Effects::default();
            }
            Action::Leave(ui) => ui,
        };
        self.input.reset(&self.context);
        self.world.page(ui);
        self.blocked = ui.panel == Panel::None;
        game.set_ui(ui)
    }

    /// 本帧的离页、失焦或断线先结算。读取结果不会插在按钮采样和派发之间。
    pub(in crate::ui) fn poll_build(&mut self, game: &mut Controller) {
        let current = self.focused
            && self.world.ui.panel == Panel::Build
            && !self.menu.visible()
            && !self.world.hud.consumes(None);
        let page = &mut self.world.build;
        if page.staged_import {
            // 宿主放弃了导入请求，不能把按钮留在等待状态。
            page.discard_unpresented();
        } else if std::mem::take(&mut page.unpresented) {
            page.specs.presented();
        }
        if let Err(error) = page.reader.poll(current, &mut page.specs, game) {
            self.warn(error);
        }
    }
}

#[derive(Default)]
pub(super) struct Prompts {
    hints: Hints,
    combined: String,
}

pub(super) fn hint<'a>(
    prompts: &'a mut Prompts,
    game: &Controller,
    view: &mut View<'a>,
    now: Duration,
) {
    let Some(hint) = prompts.hints.update(game, view.panel, now) else {
        return;
    };
    let f = game.frame();
    if f.seat_pending
        || f.world
            .online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(f.world.player_id))
            .is_some()
    {
        return;
    }
    // 管线工具接管右键，否则保留 V 页提示。设备提示已含 E 和阻挡原因。
    let container = matches!(view.target, Some(Target::Container(_)));
    if (view.hint.is_some() || container)
        && !game
            .industry()
            .is_some_and(|b| b.route.active || b.route.pending.is_some())
    {
        if view.hint.is_none() {
            prompts.combined = format!("E 打开容器    {}", hint.text);
            view.hint = Some(Hint {
                text: &prompts.combined,
                invalid: hint.invalid,
            });
        }
        return;
    }
    view.hint = Some(hint);
}
