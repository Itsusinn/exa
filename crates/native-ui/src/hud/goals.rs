//! Opening goals are local to one live character. Only published inventory and position count.
use super::{utility, Capture, Frame, Panel, Pass};
use egui::{Event, Key, Ui};
use exa_native_client::item_name;

#[derive(Default)]
pub(super) struct Goals {
    origin: Option<[f32; 3]>,
    moved: bool,
    bag: bool,
    wood: Option<&'static str>,
    boards: bool,
    pub folded: bool,
}

impl Goals {
    pub fn observe(&mut self, frame: &Frame<'_>, panel: Panel) {
        let world = frame.world;
        let position = world.authoritative_body().position;
        let [x, _, z] = *self.origin.get_or_insert(position);
        self.moved |= (position[0] - x).hypot(position[2] - z) >= 0.5;
        self.bag |= panel == Panel::Inventory;

        // Logs can leave the bag before crafting. Boards already in hand bypass gathering,
        // regardless of their source. Spending them later does not restart the tutorial.
        if !self.boards {
            self.wood = None;
            for entry in world
                .inventory
                .iter()
                .filter(|e| e.quantity > 0 && e.instance.is_none())
            {
                match entry.item_id.as_str() {
                    "exa:plank" => self.boards = true,
                    "exa:wood" => self.wood = Some("exa:wood"),
                    "exa:birch_wood" => self.wood = Some("exa:birch_wood"),
                    "exa:pine_wood" => self.wood = Some("exa:pine_wood"),
                    _ => {}
                }
            }
        }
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

    pub fn steps(&self) -> [bool; 4] {
        [
            self.moved,
            self.wood.is_some() || self.boards,
            self.bag,
            self.boards,
        ]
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
            return (panel == Panel::None).then(|| "F1 开局目标".into());
        }
        let world = self.frame.world;
        let craft = world.craft_view();
        let tip = if self.view.craft_pending {
            "等待制作确认，先别移动".into()
        } else if craft.is_some_and(|v| v.active.is_some()) {
            "请站稳等候，移动或受伤会打断制作".into()
        } else if panel == Panel::None && !g.moved {
            match self.view.capture {
                Capture::Captured => "按 WASD 或方向键，向附近的树移动".into(),
                _ => "左键控制视角，按 WASD 向树走几步".into(),
            }
        } else if g.boards && g.bag {
            "下一步 · 采集石块，用石块和木板各 1 块做石刀".into()
        } else if !g.boards && g.wood.is_none() {
            match panel {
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
        } else {
            let wood = item_name(world, g.wood?);
            match panel {
                Panel::Inventory => format!("按 C 进入制作，选「木板 ×4 · {wood}」"),
                Panel::Craft => format!("滚动列表选「木板 ×4 · {wood}」，点准备，再点开始"),
                _ => format!("Tab → C 选「木板 ×4 · {wood}」，准备后开始"),
            }
        };
        Some(tip)
    }
}
