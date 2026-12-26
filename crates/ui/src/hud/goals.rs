//! Only the learned preference survives a change of character. Supplies are always live.
use super::{utility, Capture, Frame, Panel, Pass};
use egui::{Event, Key, Ui};
use exa_client_runtime::item_name;
use exa_protocol::CraftStatus;

#[derive(Default)]
struct Supplies {
    wood: Option<&'static str>,
    plank: bool,
    stone: bool,
}

#[derive(Default, PartialEq, Eq)]
enum Tutorial {
    #[default]
    Learning,
    CraftingKnife(u64),
    Learned,
}

#[derive(Default)]
pub(super) struct Goals {
    pub daylight: super::survival::Daylight,
    origin: Option<[f32; 3]>,
    moved: bool,
    bag: bool,
    gathered: bool,
    boards: bool,
    supplies: Supplies,
    tutorial: Tutorial,
    pub folded: bool,
}

fn supplies(frame: &Frame<'_>) -> (Supplies, bool) {
    let world = frame.world;
    let mut supplies = Supplies::default();
    let mut knife = false;
    for entry in world.inventory.iter().filter(|e| e.quantity > 0) {
        match (entry.item_id.as_str(), entry.instance.is_some()) {
            ("exa:craft/stone_knife", true) => knife = true,
            ("exa:plank", false) => supplies.plank = true,
            ("exa:stone", false) => supplies.stone = true,
            ("exa:wood", false) => supplies.wood = Some("exa:wood"),
            ("exa:birch_wood", false) => supplies.wood = Some("exa:birch_wood"),
            ("exa:pine_wood", false) => supplies.wood = Some("exa:pine_wood"),
            _ => {}
        }
    }
    (supplies, knife)
}

pub(crate) fn opening_recipe(frame: &Frame<'_>) -> Option<&'static str> {
    let (items, knife) = supplies(frame);
    if knife {
        return None;
    }
    if items.plank {
        return items.stone.then_some("exa:craft_stone_knife");
    }
    match items.wood? {
        "exa:wood" => Some("exa:plank_from_oak_log"),
        "exa:birch_wood" => Some("exa:plank_from_birch_log"),
        "exa:pine_wood" => Some("exa:plank_from_pine_log"),
        _ => None,
    }
}

impl Goals {
    pub fn complete(&self) -> bool {
        self.tutorial == Tutorial::Learned
    }

    pub fn observe(&mut self, frame: &Frame<'_>, panel: Panel, learned: bool) {
        if let Some((_, clock)) = frame.world.calendar {
            self.daylight.observe(clock);
        }
        if self.complete() {
            return;
        }
        let world = frame.world;
        // A success can also mean "started" or a profession choice. Only the exact
        // active knife job can prove completion if the output has already left the bag.
        let craft = world.craft_view();
        let active = craft.and_then(|v| v.active.as_ref());
        let finished = active.is_none()
            && craft.and_then(|v| v.result.as_ref()).is_some_and(|r| {
                r.status == CraftStatus::Success
                    && self.tutorial == Tutorial::CraftingKnife(r.request_id)
            });
        let (supplies, knife) = supplies(frame);
        if learned || knife || finished {
            self.tutorial = Tutorial::Learned;
            self.folded = true;
            return;
        }
        self.tutorial = match active {
            Some(job) if job.recipe_id == "exa:craft_stone_knife" => {
                Tutorial::CraftingKnife(job.action_id)
            }
            _ => Tutorial::Learning,
        };
        self.supplies = supplies;
        self.boards |= self.supplies.plank;
        self.gathered |= self.supplies.wood.is_some() || self.boards;
        let position = world.authoritative_body().position;
        let [x, _, z] = *self.origin.get_or_insert(position);
        self.moved |= self.gathered || (position[0] - x).hypot(position[2] - z) >= 0.5;
        self.bag |= self.boards || matches!(panel, Panel::Inventory | Panel::Craft);
    }

    pub fn shortcut(&mut self, ui: &Ui) {
        if ui.input(|i| {
            i.events.iter().any(|event| {
                matches!(event,
                    Event::Key { key: Key::F1, pressed: true, repeat: false, modifiers, .. }
                        if modifiers.is_none()
                )
            })
        }) {
            self.folded = !self.folded;
        }
    }

    pub fn steps(&self) -> [bool; 5] {
        if self.complete() {
            [true; 5]
        } else {
            [self.moved, self.gathered, self.bag, self.boards, false]
        }
    }
}

impl Pass<'_, '_> {
    /// Draw the same live checklist whether the compact HUD is folded or expanded.
    pub(crate) fn tasks(&self, ui: &mut Ui) {
        use crate::theme::MUTED;
        if !utility::eligible(self.frame) {
            ui.heading("任务");
            ui.colored_label(
                MUTED,
                if self.frame.demo {
                    "离线漫游仅供探索。进入生存世界后可以查看开局教学和居民委托。"
                } else {
                    "沙盒中可自由建造和探索。开局教学和居民委托仅在生存世界开放。"
                },
            );
            return;
        }
        if ui.available_width() >= 790. {
            ui.columns(2, |columns| {
                self.checklist(&mut columns[0]);
                self.plans(&mut columns[1]);
            });
        } else {
            self.checklist(ui);
            ui.separator();
            self.plans(ui);
        }
    }

    fn checklist(&self, ui: &mut Ui) {
        use crate::theme::{ACCENT, GOOD, MUTED, PAPER};
        use egui::{ProgressBar, RichText};
        let goals = &self.hud.goals;
        let steps = goals.steps();
        let done = steps.iter().filter(|&&s| s).count();
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!("开局目标  {done}/5"));
            ui.add(
                ProgressBar::new(done as f32 / 5.)
                    .desired_width(108.)
                    .desired_height(8.)
                    .fill(GOOD),
            );
        });
        ui.add_space(6.);
        if goals.complete() {
            ui.colored_label(GOOD, "已学会制作石刀");
        } else if let Some(tip) = self.next_goal(Panel::Inventory) {
            ui.colored_label(ACCENT, format!("下一步　{tip}"));
        }
        ui.add_space(8.);
        for (index, (title, text)) in [
            ("移动", "左击画面控制视角，用 WASD 走向树木。"),
            ("采木", "靠近树干，瞄准原木后点左键。"),
            ("查看背包", "按 Tab 查看随身物品和快捷栏。"),
            ("制板", "按 C 进入制作，选对应木料的木板配方，准备后开始。"),
            ("制作石刀", "采集石块，带上木板和石块各一块，制作石刀。"),
        ]
        .into_iter()
        .enumerate()
        {
            let (mark, tint) = if steps[index] {
                ("已完成", GOOD)
            } else {
                ("待完成", MUTED)
            };
            ui.horizontal(|ui| {
                ui.colored_label(tint, mark);
                ui.label(RichText::new(title).color(PAPER).strong());
            });
            ui.indent(index, |ui| {
                ui.colored_label(MUTED, self.view.settings.bindings.hint(text));
            });
            ui.add_space(4.);
        }
        ui.colored_label(MUTED, "回到游戏按 F1 收起或回看提示。");
    }

    fn plans(&self, ui: &mut Ui) {
        use crate::theme::{ACCENT, MUTED};
        if let Some(n) = self.needs() {
            let (state, action) = self.survival_plan(n);
            ui.heading(self.hud.goals.daylight.phase());
            ui.label(state);
            ui.colored_label(ACCENT, self.view.settings.bindings.hint(action));
        }
        if let Some(summary) = exa_client_runtime::frontier::tracking_summary(self.frame) {
            ui.add_space(12.);
            ui.separator();
            ui.heading("居民委托");
            ui.label(summary);
            ui.colored_label(
                MUTED,
                self.view
                    .settings
                    .bindings
                    .hint("回到游戏按 V 刷新委托或翻页。"),
            );
        }
    }

    pub(super) fn goal_tip(&self) -> Option<String> {
        let g = &self.hud.goals;
        let panel = self.view.panel;
        if !utility::eligible(self.frame)
            || self.hud.journal.is_open()
            || !matches!(panel, Panel::None | Panel::Inventory | Panel::Craft)
        {
            return None;
        }
        if g.complete() {
            return None;
        }
        if g.folded {
            return (panel == Panel::None).then(|| "F1 开局目标".into());
        }
        self.next_goal(panel)
    }

    fn next_goal(&self, panel: Panel) -> Option<String> {
        let g = &self.hud.goals;
        let world = self.frame.world;
        let craft = world.craft_view();
        let tip = if self.view.craft_pending {
            "等待制作确认，保持站立".into()
        } else if self.view.craft_prepared {
            "核对材料和次数，确认开工或撤销准备".into()
        } else if craft.is_some_and(|v| v.active.is_some()) {
            "站稳等候，避免受伤".into()
        } else if panel == Panel::None && !g.moved {
            "按 WASD 向树走几步".into()
        } else if g.supplies.plank && !g.supplies.stone {
            "采集石块做石刀".into()
        } else if !g.supplies.plank && g.supplies.wood.is_none() {
            match panel {
                _ if g.boards => "还缺木板，取回或再制 1 块".into(),
                _ if g.gathered => "取回木料或再点树干采木".into(),
                Panel::None if self.view.capture == Capture::Captured => "左键点击树干采木".into(),
                Panel::None => "靠近树干，左键采木".into(),
                _ => "按 Tab 返回，左键控制视角，再点树干采木".into(),
            }
        } else if !g.bag {
            "按 Tab 打开背包".into()
        } else if craft.is_none() {
            "制作暂不可用，请等配方就绪".into()
        } else if g.supplies.plank {
            match panel {
                Panel::Inventory => "按 C 进入制作，选「石刀」，准备后开始".into(),
                Panel::Craft => "选「石刀」，点准备，再点开始".into(),
                _ => "材料已齐，Tab → C 做石刀".into(),
            }
        } else {
            let wood = item_name(world, g.supplies.wood?);
            match panel {
                Panel::Inventory => format!("按 C 进入制作，选「木板 ×4 · {wood}」"),
                Panel::Craft => format!("选「木板 ×4 · {wood}」，点准备，再点开始"),
                _ => format!("Tab → C 制木板 ×4 · {wood}"),
            }
        };
        Some(self.view.settings.bindings.hint(&tip))
    }
}
