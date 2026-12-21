//! J 页只负责桌面输入、呈现确认和后台文件任务。求解与建造使用点击时的原操作。
use super::{Controls, Panel, Pointer, Request, Scope, Status, Ui};
use exa_desktop::Shutdown;
use exa_native_client::{
    audio::Cue,
    controller::{Effects, Intent},
    input::{Command, Focus},
    settings::Paths,
    CommandError, Controller,
};
use exa_native_ui::{
    design::{self, Designer, Error, FileReply, Operation},
    egui, Output,
};

mod files;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::ui) struct Page {
    ui: Designer,
    files: files::Files,
    opening: bool,
    leaving: Option<(Scope, Panel)>,
    cycle: Option<Intent<'static>>,
    layout: u64,
    unpresented: bool,
    file_started: bool,
    pub editing: bool,
}

pub(crate) struct Action {
    layout: u64,
    scope: Scope,
    next: Option<Ui>,
    request: Option<design::Request>,
}

impl Controls {
    pub fn open_design(&mut self, intent: &Intent<'_>, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() {
            return;
        }
        let effects = match self.game.open_design(intent) {
            Ok(effects) => effects,
            Err(CommandError::Stale) => return,
            Err(_) => {
                self.ui.warn("暂时无法打开蒸馏设计器，请稍后重试。".into());
                return;
            }
        };
        self.apply(effects, pointer);
        let ui = Ui {
            panel: Panel::Design,
            focus: Focus::Control,
            ..Ui::default()
        };
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(ui);
        self.ui.world.design.opening = true;
        let effects = self.game.set_ui(ui);
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

impl Page {
    pub fn reset(&mut self) {
        self.ui.reset();
        self.clear_frame();
        self.editing = false;
        // 保留文件名额。Designer 已撤销回交资格，晚到的导入不能作用于新页面。
    }

    fn clear_frame(&mut self) {
        self.opening = false;
        self.leaving = None;
        self.cycle = None;
        self.unpresented = false;
        self.file_started = false;
    }

    pub(super) fn discard_unpresented(&mut self) {
        if self.unpresented {
            // 作废未呈现的命中、导航和操作。数字框可接着输入，已受理任务仍能回交。
            self.ui.discard_unpresented();
            self.clear_frame();
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        self.discard_unpresented();
        if self.leaving.is_some() || intent.inventory.is_some() {
            return;
        }
        let handled = self.ui.intent(intent);
        let next = match intent.command {
            Command::Close(Panel::Design) => Panel::None,
            Command::Open(Panel::Inventory) => Panel::Inventory,
            Command::Cycle { backwards } if !handled && self.cycle.is_none() => {
                // 首帧还没有控件列表。只保留本次导航的原作用域和视角，不缓存激活。
                self.cycle = Some(Intent {
                    scope: intent.scope,
                    view: intent.view,
                    command: Command::Cycle { backwards },
                    inventory: None,
                });
                return;
            }
            _ => return,
        };
        self.leaving = Some((intent.scope, next));
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        paths: &Paths,
        raw: &mut egui::RawInput,
        sound: bool,
    ) -> design::Pass<'a> {
        self.discard_unpresented();
        self.layout = self.layout.wrapping_add(1);
        self.unpresented = true;
        if self.leaving.is_some() {
            raw.events.clear();
        }
        self.ui.begin(game, paths, raw, sound)
    }

    pub fn collect(
        &mut self,
        result: design::Output,
        output: &mut Output,
        sound: bool,
    ) -> Option<Request> {
        output.consumed |= result.consumed;
        // 控制器始终使用 Control，只有桌面文本服务跟随数字框。set_ui 会换作用域。
        self.editing = output.full.platform_output.ime.is_some();
        let opening = std::mem::take(&mut self.opening);
        let leave = self.leaving.take().filter(|(s, _)| *s == result.scope);
        let next = result.ui.or_else(|| {
            leave.map(|(_, panel)| Ui {
                panel,
                ..Ui::default()
            })
        });
        output.cue = result.cue.or_else(|| {
            (sound && result.error.is_none() && (opening || leave.is_some())).then_some(Cue::Click)
        });
        if let Some(cycle) = self.cycle.take().filter(|_| next.is_none()) {
            self.ui.intent(&cycle);
        }
        if next.is_none() && result.request.is_none() {
            return None;
        }
        Some(Request::Design(Box::new(Action {
            layout: self.layout,
            scope: result.scope,
            next,
            request: result.request,
        })))
    }

    fn reply(&mut self, saving: bool, reply: FileReply, game: &mut Controller, paths: &Paths) {
        // 原页已显示文件错误。离页或改稿后的保存失败只记一次，不在新页提示。
        let diagnostic = reply.error().filter(|_| saving).map(ToString::to_string);
        match reply.dispatch(&mut self.ui, game, paths) {
            Err(Error::Command(CommandError::Stale)) => {
                if let Some(error) = diagnostic {
                    eprintln!("此前确认的蒸馏设计保存失败 {error}");
                }
            }
            Err(Error::Command(error)) => eprintln!("未应用导入的设计 {error:?}"),
            Ok(()) | Err(Error::File(_)) => {}
        }
    }
}

impl Status {
    /// None 表示本次 pump 在关停处返回，保留原时钟和下次 tick。
    pub(crate) fn design_shutdown(&self, world: Shutdown) -> Option<Shutdown> {
        self.world.design.files.shutdown(world)
    }

    fn designing(&self) -> bool {
        self.focused
            && !self.menu.visible()
            && self.world.ui.panel == Panel::Design
            && !self.world.hud.consumes(None)
    }

    pub(super) fn dispatch_design(
        &mut self,
        game: &mut Controller,
        action: Action,
    ) -> Effects<'static> {
        if !self.designing()
            || game.frame().scope != action.scope
            || !self.world.design.unpresented
            || self.world.design.layout != action.layout
        {
            return Effects::default();
        }
        if let Some(next) = action.next {
            self.input.reset(&self.context);
            self.world.page(next);
            self.blocked = next.panel == Panel::None;
            return game.set_ui(next);
        }
        let Some(request) = action.request else {
            return Effects::default();
        };
        let saving = request.operation() == Operation::Save;
        let page = &mut self.world.design;
        match request.dispatch(&mut page.ui, game, &self.paths) {
            Ok(Some(task)) => {
                if let Some(reply) = page.files.start(task, saving) {
                    page.reply(saving, reply, game, &self.paths);
                } else {
                    page.file_started = true;
                }
            }
            Ok(None) | Err(Error::Command(CommandError::Stale) | Error::File(_)) => {}
            Err(Error::Command(error)) => eprintln!("设计操作未受理 {error:?}"),
        }
        Effects::default()
    }

    /// 当前页只在 finish_ui 最后回交，不能插入本批编辑、按下和派发之间。
    /// 离页后由 sync_ui 回收，最小化、失焦和等待退出期间不依赖绘制。
    pub(in crate::ui) fn poll_design(&mut self, game: &mut Controller, presented: bool) {
        // 启动帧只收取结果。即使后台立即结束，也要等已受理的操作显示后再应用。
        let deliver = !self.designing()
            || presented
                && !self.world.design.file_started
                && !self.input.has_pending()
                && !self.input.composing()
                && !self.context.input(|i| i.pointer.primary_down());
        let page = &mut self.world.design;
        if presented {
            page.unpresented = false;
            page.file_started = false;
        }
        if let Some((saving, reply)) = page.files.poll(deliver) {
            page.reply(saving, reply, game, &self.paths);
        }
    }
}
