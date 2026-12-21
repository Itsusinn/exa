//! E 设备检查页的供电供水补充行。先短借控制器，再构造检查页和 HUD。
//! 页面持有目标、按下状态和单次派发权。这里只保存本地选择，确认计划留在控制器中。
use crate::inspection::{Inspection, Request, Row, Supplement};
use egui::{Event, PointerButton, Pos2, RawInput};
use exa_native_client::{
    utility::{self as model, UtilityStatus},
    CommandError, Controller,
};
use exa_protocol::EquipmentKind as Kind;

mod rows;
#[cfg(test)]
mod tests;

/// 同名按钮也要比较控制器签发的原动作。构造仅限本模块。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action<T = model::Action>(Click<T>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click<T> {
    Select(u8, T),
    Adjust(Step, T),
    Apply(T),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    One,
    LessTen,
    Less,
    More,
    MoreTen,
    Max,
}

impl Step {
    fn change(self, n: u32) -> u32 {
        match self {
            Self::One => 1,
            Self::LessTen => n.saturating_sub(10).max(1),
            Self::Less => (n - 1).max(1),
            Self::More => (n + 1).min(64),
            Self::MoreTen => (n + 10).min(64),
            Self::Max => 64,
        }
    }
}

#[derive(Default)]
enum Selection<T> {
    #[default]
    None,
    Fuel(u8, T),
    Batch(u32, T),
}

impl<T: Copy + Eq> Selection<T> {
    fn count(&self, key: T) -> u32 {
        match *self {
            Self::Batch(n, old) if old == key => n,
            _ => 1,
        }
    }

    fn take_action(&mut self, action: Action<T>) -> Option<T> {
        *self = match action.0 {
            Click::Select(slot, load) => Self::Fuel(slot, load),
            Click::Adjust(step, key) => Self::Batch(step.change(self.count(key)), key),
            Click::Apply(original) => {
                *self = Self::None;
                return Some(original);
            }
        };
        None
    }
}

#[derive(Default)]
pub struct Utility {
    selection: Selection<model::Action>,
    review_point: Option<Pos2>,
}

impl Utility {
    /// 失焦、关页或换世界时与 Inspection::reset 一起调用，并同步控制器焦点。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 每帧在借用 game.frame() 前调用一次。返回值交给 Inspection::begin_with。
    pub fn supplement(
        &mut self,
        game: &mut Controller,
        raw: &mut RawInput,
    ) -> Option<Supplement<Action>> {
        let Some(panel) = game.utility_panel().filter(|_| raw.focused) else {
            self.reset();
            return None;
        };
        Some(self.build(panel, raw))
    }

    fn build(&mut self, panel: model::Panel<'_>, raw: &mut RawInput) -> Supplement<Action> {
        let mut rows = Vec::new();
        let target = panel.target;
        let meters = &panel.meters;
        rows::feedback(&mut rows, panel.status, panel.error);
        if matches!(panel.status, Some(UtilityStatus::Pending { .. })) {
            self.reset();
        } else if let Some(check) = panel.confirmation {
            self.selection = Selection::None;
            self.guard_repeat(raw);
            rows::decision(
                &mut rows,
                check.loss,
                check.summary,
                check.cancel,
                check.confirm,
            );
        } else if let Some(c) = panel.controls {
            self.review_point = raw.events.iter().find_map(|event| match event {
                Event::PointerButton {
                    pos,
                    pressed: false,
                    button: PointerButton::Primary,
                    ..
                } => Some(*pos),
                _ => None,
            });
            if let Some(toggle) = c.toggle() {
                let label = if meters.enabled == Some(true) {
                    "停机"
                } else {
                    "启动"
                };
                rows::button(&mut rows, label, Some(Click::Apply(toggle)));
            }
            match meters.kind {
                Kind::Generator => {
                    self.selection
                        .fuels(&mut rows, c.fuels(), |slot| c.load(slot));
                    rows::review(&mut rows, false, c.review_loss());
                }
                Kind::WaterPurifier => self.selection.batch(&mut rows, |n| c.collect(n)),
                Kind::Tank => rows::review(&mut rows, true, c.review_loss()),
                _ => {}
            }
        } else {
            self.reset();
        }
        rows::hints(&mut rows, meters, panel.hints);
        Supplement { target, rows }
    }

    // 滚动和换行可能把确认键移到原按钮下。原地连击不算新的选择。
    // 鼠标移开后仍由 egui 判断按下和释放，键盘始终沿用检查页焦点。
    fn guard_repeat(&mut self, raw: &mut RawInput) {
        raw.events.retain(|e| {
            let Some(origin) = self.review_point else {
                return true;
            };
            match e {
                Event::PointerMoved(pos) | Event::PointerButton { pos, .. }
                    if origin.distance(*pos) > 6. =>
                {
                    self.review_point = None;
                }
                Event::PointerButton {
                    button: PointerButton::Primary,
                    ..
                } => return false,
                _ => {}
            }
            true
        });
    }

    /// run_with 和 finish 结束后，先消费唯一请求，再应用检查页返回的 Ui。
    pub fn dispatch(
        &mut self,
        request: Request<Action>,
        page: &mut Inspection<Action>,
        game: &mut Controller,
    ) -> Result<(), CommandError> {
        request.dispatch_with(page, game, |game, action| {
            if let Some(original) = self.selection.take_action(action) {
                game.apply_utility(original)?;
            }
            Ok(())
        })
    }
}
