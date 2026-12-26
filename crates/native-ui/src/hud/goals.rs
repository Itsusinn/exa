//! Only the learned preference survives a change of character. Supplies are always live.
use super::{utility, Capture, Frame, Panel, Pass};
use egui::{Event, Key, Ui};
use exa_native_client::item_name;
use exa_protocol::CraftStatus;

#[derive(Default)]
struct Supplies {
    wood: Option<&'static str>,
    plank: bool,
    stone: bool,
}

#[derive(Default)]
pub(super) struct Goals {
    origin: Option<[f32; 3]>,
    moved: bool,
    bag: bool,
    gathered: bool,
    boards: bool,
    supplies: Supplies,
    knife_action: Option<u64>,
    pub complete: bool,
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
    pub fn observe(&mut self, frame: &Frame<'_>, panel: Panel, learned: bool) {
        if self.complete {
            return;
        }
        let world = frame.world;
        // A success can also mean "started" or a profession choice. Only the exact
        // active knife job can prove completion if the output has already left the bag.
        let craft = world.craft_view();
        let active = craft.and_then(|v| v.active.as_ref());
        let finished = active.is_none()
            && craft.and_then(|v| v.result.as_ref()).is_some_and(|r| {
                r.status == CraftStatus::Success && self.knife_action == Some(r.request_id)
            });
        self.knife_action = active
            .filter(|a| a.recipe_id == "exa:craft_stone_knife")
            .map(|a| a.action_id);
        let (supplies, knife) = supplies(frame);
        if learned || knife || finished {
            self.complete = true;
            self.folded = true;
            return;
        }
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
        if self.complete {
            [true; 5]
        } else {
            [self.moved, self.gathered, self.bag, self.boards, false]
        }
    }
}

impl Pass<'_, '_> {
    pub(super) fn goal_tip(&self) -> Option<String> {
        let g = &self.hud.goals;
        let panel = self.view.panel;
        if !utility::eligible(self.frame)
            || self.hud.journal.open
            || !matches!(panel, Panel::None | Panel::Inventory | Panel::Craft)
        {
            return None;
        }
        if g.folded {
            return (panel == Panel::None).then(|| {
                if g.complete {
                    "F1 开局回顾"
                } else {
                    "F1 开局目标"
                }
                .into()
            });
        }
        if g.complete {
            return Some("备好食水和绷带，天黑前找有屋顶的庇护处".into());
        }
        let world = self.frame.world;
        let craft = world.craft_view();
        let tip = if self.view.craft_pending {
            "等待制作确认，先别移动".into()
        } else if self.view.craft_prepared {
            "核对材料和次数，确认开工或撤销准备".into()
        } else if craft.is_some_and(|v| v.active.is_some()) {
            "请站稳等候，移动或受伤会打断制作".into()
        } else if panel == Panel::None && !g.moved {
            match self.view.capture {
                Capture::Captured => "按 WASD 或方向键，向附近的树移动".into(),
                _ => "左键控制视角，按 WASD 向树走几步".into(),
            }
        } else if g.supplies.plank && !g.supplies.stone {
            "下一步 · 采集石块，用石块和木板各 1 块做石刀".into()
        } else if !g.supplies.plank && g.supplies.wood.is_none() {
            match panel {
                _ if g.boards => "做石刀还缺木板，取回 1 块或采木再制板".into(),
                _ if g.gathered => "随身没有木料，取回 1 块或再点树干采木".into(),
                Panel::None if self.view.capture == Capture::Captured => {
                    "靠近树，瞄准树干点左键，采一块木料".into()
                }
                Panel::None => "左键控制视角，靠近并瞄准树干再点左键".into(),
                _ => "按 Tab 返回，左键控制视角，再点树干采木".into(),
            }
        } else if !g.bag {
            "按 Tab 打开背包，查看随身物品".into()
        } else if craft.is_none() {
            "制作暂不可用，请等配方就绪".into()
        } else if g.supplies.plank {
            match panel {
                Panel::Inventory => "按 C 进入制作，选「石刀」，准备后开始".into(),
                Panel::Craft => "选「石刀」，点准备，再点开始".into(),
                _ => "材料已齐，Tab → C 选「石刀」，准备后开始".into(),
            }
        } else {
            let wood = item_name(world, g.supplies.wood?);
            match panel {
                Panel::Inventory => format!("按 C 进入制作，选「木板 ×4 · {wood}」"),
                Panel::Craft => format!("选「木板 ×4 · {wood}」，点准备，再点开始"),
                _ => format!("Tab → C 选「木板 ×4 · {wood}」，准备后开始"),
            }
        };
        Some(tip)
    }
}
