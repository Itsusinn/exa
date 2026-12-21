use super::{Choice, Control, Pass};
use crate::theme::{display, ACCENT, BORDER, DANGER, GOOD, HOVER, INK, MUTED, PAPER, SURFACE};
use egui::{vec2, Align2, FontId, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use exa_native_client::inventory::{Drag, Slot, Stack};
use exa_protocol::{ItemKind, UseEffect, CONTAINER_SLOTS, HOTBAR_SLOTS, INVENTORY_SLOTS};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Block,
    Equipment,
    Tool,
    Supply,
    Stackable,
    Other,
    Unknown,
}

impl Filter {
    fn category(s: &Stack<'_>) -> Self {
        match s.definition.map(|d| &d.kind) {
            Some(ItemKind::Block(_)) => Self::Block,
            Some(ItemKind::Equipment(_)) => Self::Equipment,
            Some(ItemKind::Tool) => Self::Tool,
            Some(ItemKind::Supply) => Self::Supply,
            None => Self::Other,
        }
    }

    fn accepts(self, s: &Stack<'_>) -> bool {
        match self {
            Self::All => true,
            Self::Stackable => s.limit > 1,
            Self::Unknown => s.mass_g.is_none() || s.volume_ml.is_none(),
            _ => self == Self::category(s),
        }
    }
}

pub(super) fn measure(n: Option<u64>, unit: &str) -> String {
    n.map_or_else(
        || "未知".into(),
        |n| {
            let s = format!("{}.{:03}", n / 1000, n % 1000);
            format!("{} {unit}", s.trim_end_matches('0').trim_end_matches('.'))
        },
    )
}

fn number(slot: Slot) -> u8 {
    match slot {
        Slot::Player(i) if i >= HOTBAR_SLOTS as u8 => i + 1 - HOTBAR_SLOTS as u8,
        Slot::Player(i) | Slot::Chest(i) => i + 1,
    }
}

const CELL: f32 = 76.;
const GAP: f32 = 4.;
const GRID: f32 = (CELL + GAP) * HOTBAR_SLOTS as f32 - GAP;

impl<'a> Pass<'a> {
    fn stack(&self, slot: Slot) -> Option<Stack<'a>> {
        self.items.as_ref()?.stack(slot)
    }

    pub(super) fn inventory(&mut self, ui: &mut Ui) {
        let storage = self.items.as_ref().and_then(|i| i.container()).is_some();
        let selected = Slot::Player(self.frame.world.inventory.selected);
        let cursor = self.items.as_ref().and_then(|v| v.cursor());
        let held = self.items.as_ref().and_then(|v| v.held());
        if cursor.is_none() {
            self.state.focus = None;
        }
        if let Some(load) = self.items.as_ref().and_then(|v| v.load()) {
            let mut label = format!(
                "随身合计    {}    ·    {}",
                measure(Some(load.mass_g), "kg"),
                measure(Some(load.volume_ml), "L")
            );
            if load.unmeasured > 0 {
                label.push_str(&format!("    ·    {} 件数据不全", load.unmeasured));
            }
            ui.colored_label(GOOD, label);
        } else if self.frame.demo {
            ui.colored_label(MUTED, "离线漫游仅供查看。进入单人或多人世界后可整理物品。");
        } else {
            ui.colored_label(MUTED, "尚无重量和体积数据");
        }
        if !self.frame.demo {
            self.filters(ui, storage);
        }
        let wide = ui.available_width() >= GRID + 234.;
        let mut hovered = None;
        ui.horizontal_top(|ui| {
            let width = if wide { GRID } else { ui.available_width() };
            ui.vertical(|ui| {
                ui.set_width(width);
                ScrollArea::horizontal()
                    .min_scrolled_width(1.)
                    .animated(false)
                    .show(ui, |ui| {
                        ui.set_width(GRID);
                        if storage {
                            let name = self
                                .items
                                .as_ref()
                                .and_then(|v| v.container_name())
                                .unwrap_or("容器");
                            self.section(
                                ui,
                                name,
                                8,
                                (0..CONTAINER_SLOTS as u8).map(Slot::Chest),
                                &mut hovered,
                            );
                        }
                        let bar = HOTBAR_SLOTS as u8;
                        self.section(
                            ui,
                            "背包",
                            bar,
                            (bar..INVENTORY_SLOTS as u8).map(Slot::Player),
                            &mut hovered,
                        );
                        self.section(ui, "快捷栏", bar, (0..bar).map(Slot::Player), &mut hovered);
                        ui.add_space(12.);
                    });
            });
            if wide {
                ui.vertical(|ui| {
                    self.details(
                        ui,
                        held.map(Drag::source)
                            .or(hovered)
                            .or(cursor)
                            .unwrap_or(selected),
                    )
                });
            }
        });
        if !wide {
            self.details(
                ui,
                held.map(Drag::source)
                    .or(hovered)
                    .or(cursor)
                    .unwrap_or(selected),
            );
        }
        // 横向滚动区会消费格子的滚动请求，纵向位置另交给外层面板。
        if let Some(row) = self.reveal_row.take() {
            ui.scroll_to_rect(row, None);
        }
        if self.frame.demo {
            return;
        }
        if storage {
            ui.colored_label(MUTED, "存入时自动合并，取出时可指定随身格。");
        }
        ui.colored_label(
            MUTED,
            "左键或拖放移动、合并或交换。右键取半组或放一个。按住 Shift 点击快速转移。",
        );
        ui.colored_label(
            MUTED,
            "方向键选格，Enter 选取或放入，空格相当于右键。Shift + Enter 快移，Esc 先取消选择。",
        );
    }

    fn filters(&mut self, ui: &mut Ui, storage: bool) {
        use Filter::*;
        let present = |f: Filter| {
            (0..INVENTORY_SLOTS as u8)
                .map(Slot::Player)
                .chain((0..if storage { CONTAINER_SLOTS as u8 } else { 0 }).map(Slot::Chest))
                .any(|slot| self.stack(slot).is_some_and(|s| f.accepts(&s)))
        };
        let other = present(Other);
        let unknown = present(Unknown);
        if self.state.filter == Other && !other || self.state.filter == Unknown && !unknown {
            self.state.filter = All;
        }
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "高亮");
            for (filter, label) in [
                (All, "全部"),
                (Block, "方块"),
                (Equipment, "设备"),
                (Tool, "工具"),
                (Supply, "补给"),
                (Stackable, "可堆叠"),
                (Other, "其他"),
                (Unknown, "数据不全"),
            ] {
                if filter == Other && !other || filter == Unknown && !unknown {
                    continue;
                }
                self.button(
                    ui,
                    label,
                    Control::Filter(filter),
                    Some(Choice::Filter(filter)),
                    self.state.filter == filter,
                );
            }
        });
    }

    fn section(
        &mut self,
        ui: &mut Ui,
        label: &str,
        columns: u8,
        slots: impl ExactSizeIterator<Item = Slot> + Clone,
        hovered: &mut Option<Slot>,
    ) {
        let free = slots.clone().filter(|&s| self.stack(s).is_none()).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).font(display(17.)));
            ui.colored_label(
                if free == 0 { ACCENT } else { GOOD },
                format!("空位  {free} / {}", slots.len()),
            );
        });
        let rows = slots.len().div_ceil(usize::from(columns));
        let (grid, _) = ui.allocate_exact_size(vec2(GRID, rows as f32 * 61. - GAP), Sense::hover());
        let stride = (GRID + GAP) / f32::from(columns);
        for (i, slot) in slots.enumerate() {
            let x = (i % usize::from(columns)) as f32 * stride;
            let y = (i / usize::from(columns)) as f32 * 61.;
            let rect = Rect::from_min_size(grid.min + vec2(x, y), vec2(stride - GAP, 57.));
            let id = ui.make_persistent_id((label, i));
            let response = ui.interact(rect, id, Sense::click_and_drag());
            if response.hovered() && self.stack(slot).is_some() {
                *hovered = Some(slot);
            }
            let focus = self.items.as_ref().and_then(|v| v.cursor()) == Some(slot);
            if focus {
                if self.state.focus != Some(Control::Cell(slot)) {
                    self.reveal_row = Some(rect);
                }
                self.reveal(Control::Cell(slot), &response);
            }
            self.cell(ui, slot, rect, response.contains_pointer(), focus);
            self.track(Control::Cell(slot), &response, None);
        }
    }

    fn cell(&self, ui: &Ui, slot: Slot, rect: Rect, hover: bool, focus: bool) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let stack = self.stack(slot);
        let held = self
            .items
            .as_ref()
            .and_then(|v| v.held())
            .filter(|d| d.source() == slot);
        let selected = slot == Slot::Player(self.frame.world.inventory.selected);
        let dim = stack
            .as_ref()
            .is_some_and(|s| !self.state.filter.accepts(s));
        let edge = if held.is_some() {
            GOOD
        } else if focus {
            ACCENT
        } else if hover {
            PAPER
        } else {
            BORDER
        };
        let p = ui.painter_at(rect);
        let fill = if hover {
            HOVER
        } else if dim {
            INK
        } else {
            SURFACE
        };
        p.rect(
            rect,
            5,
            fill,
            Stroke::new(if focus || held.is_some() { 2. } else { 1. }, edge),
            StrokeKind::Inside,
        );
        let font = FontId::proportional(14.);
        p.text(
            rect.min + vec2(5., 4.),
            Align2::LEFT_TOP,
            format!("{:02}", number(slot)),
            font.clone(),
            if selected { ACCENT } else { MUTED },
        );
        if selected {
            p.rect_filled(
                Rect::from_min_size(rect.min + vec2(6., 0.), vec2(18., 3.)),
                1,
                ACCENT,
            );
        }
        if let Some(s) = stack {
            let quantity = held.map_or(s.entry.quantity, Drag::quantity);
            let tint = if s.worn() {
                DANGER
            } else if dim {
                MUTED
            } else {
                PAPER
            };
            p.text(
                rect.right_top() + vec2(-5., 4.),
                Align2::RIGHT_TOP,
                format!("×{quantity}"),
                font,
                if held.is_some() { GOOD } else { tint },
            );
            let mut name = s.name.chars().take(4).collect::<String>();
            if s.name.chars().count() > 4 {
                name.truncate(name.char_indices().nth(3).unwrap().0);
                name.push('…');
            }
            p.text(
                rect.left_bottom() + vec2(5., -7.),
                Align2::LEFT_BOTTOM,
                name,
                FontId::proportional(16.),
                tint,
            );
            if let (Some(item), Some(max)) = (
                s.entry.instance,
                s.definition.and_then(|d| d.durability_max),
            ) {
                let width = (rect.width() - 10.) * item.durability as f32 / max.max(1) as f32;
                p.rect_filled(
                    Rect::from_min_size(rect.left_bottom() + vec2(5., -5.), vec2(width, 3.)),
                    1,
                    if s.worn() { DANGER } else { GOOD },
                );
            }
        }
    }

    fn details(&mut self, ui: &mut Ui, slot: Slot) {
        let section = match slot {
            Slot::Player(i) if i < HOTBAR_SLOTS as u8 => "快捷栏",
            Slot::Player(_) => "背包",
            Slot::Chest(_) => "容器",
        };
        ui.colored_label(ACCENT, format!("{section}  {:02}", number(slot)));
        let Some(s) = self.stack(slot) else {
            ui.label("空位");
            return;
        };
        ui.label(RichText::new(s.name).font(display(20.)));
        let limit = if matches!(slot, Slot::Chest(_)) {
            format!(
                "库存 / 单次可取    {} / {}",
                s.entry.quantity,
                s.limit.min(s.entry.quantity)
            )
        } else {
            format!("数量 / 上限    {} / {}", s.entry.quantity, s.limit)
        };
        ui.label(limit);
        if let Some(items) = &self.items {
            if let Some(held) = items.held() {
                let clear = items.clear_selection();
                self.button(
                    ui,
                    &format!("已选 {} 个  ·  取消选择", held.quantity()),
                    Control::Clear,
                    Some(Choice::Submit(clear)),
                    true,
                );
            }
        }
        if let (Slot::Player(index), Some(effect)) = (slot, s.definition.and_then(|d| d.effect)) {
            let (verb, stat, value) = match effect {
                UseEffect::Food(n) => ("食用", "饱食", n),
                UseEffect::Water(n) => ("饮用", "水分", n),
            };
            let action = self.items.as_ref().and_then(|v| v.use_stack(index));
            if let Some(action) = action {
                self.button(
                    ui,
                    &format!("{verb}一份  ·  {stat} +{:.1}%", f32::from(value) / 100.),
                    Control::Use(index),
                    Some(Choice::Submit(action)),
                    true,
                );
            }
        }
        ui.label(format!("整组重量    {}", measure(s.mass_g, "kg")));
        ui.label(format!("整组体积    {}", measure(s.volume_ml, "L")));
        if let Some(instance) = s.entry.instance {
            let max = s
                .definition
                .and_then(|d| d.durability_max)
                .map_or_else(|| "未知".into(), |n| n.to_string());
            ui.colored_label(
                if s.worn() { DANGER } else { GOOD },
                format!("耐久    {} / {max}", instance.durability),
            );
            ui.colored_label(
                MUTED,
                format!("实例  {:032x}", u128::from_be_bytes(instance.uuid)),
            );
        }
    }
}
