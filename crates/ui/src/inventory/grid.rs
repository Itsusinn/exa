use super::{Choice, Control, Pass};
use crate::theme::{display, ACCENT, BORDER, GOOD, HOVER, INK, MUTED, PAPER, SURFACE};
use crate::{icons, vitals};
use egui::{vec2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use exa_client_runtime::inventory::{Drag, Slot, Stack};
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
    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Block => "方块",
            Self::Equipment => "设备",
            Self::Tool => "工具",
            Self::Supply => "补给",
            Self::Stackable => "可堆叠",
            Self::Other => "其他",
            Self::Unknown => "数据不全",
        }
    }

    fn category(s: &Stack<'_>) -> Self {
        match s.definition.and_then(exa_client_runtime::item_category) {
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

mod board;

impl<'a> Pass<'a> {
    fn stack(&self, slot: Slot) -> Option<Stack<'a>> {
        match slot {
            Slot::Player(_) => self.items.as_ref()?.stack(slot),
            Slot::Chest(i) => {
                let model = self.frame.world;
                let entry = model.container.as_ref()?.items.get(usize::from(i))?;
                Some(Stack::from_entry(model, entry))
            }
        }
    }

    fn filters(&mut self, ui: &mut Ui, rect: Rect, storage: bool) {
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
        let options = [All, Block, Equipment, Tool, Supply, Stackable]
            .into_iter()
            .chain(other.then_some(Other))
            .chain(unknown.then_some(Unknown));
        let count = options.clone().count();
        for (i, filter) in options.enumerate() {
            self.tile(
                ui,
                board::column(rect, i, count),
                filter.label(),
                Control::Filter(filter),
                Some(Choice::Filter(filter)),
                self.state.filter == filter,
            );
        }
    }

    fn section(
        &mut self,
        ui: &mut Ui,
        grid: Rect,
        columns: usize,
        slots: impl ExactSizeIterator<Item = Slot>,
        hovered: &mut Option<Slot>,
    ) {
        let rows = slots.len().div_ceil(columns);
        let step = grid.height() / rows as f32;
        let stride = grid.width() / columns as f32;
        let gap = if stride < 48. || step < 48. { 2. } else { 4. };
        for (i, slot) in slots.enumerate() {
            let x = (i % columns) as f32 * stride;
            let y = (i / columns) as f32 * step;
            let rect =
                Rect::from_min_size(grid.min + vec2(x, y), vec2(stride, step)).shrink(gap * 0.5);
            let id = ui.make_persistent_id((
                "slot",
                matches!(slot, Slot::Chest(_)),
                number(slot),
                matches!(slot, Slot::Player(i) if i < HOTBAR_SLOTS as u8),
            ));
            let response = ui.interact(rect, id, Sense::click_and_drag());
            let hover = response.hovered() && !self.state.keyboard;
            if hover && self.stack(slot).is_some() {
                *hovered = Some(slot);
            }
            let focus = self.items.as_ref().and_then(|v| v.cursor()) == Some(slot);
            self.cell(
                ui,
                slot,
                rect,
                !self.state.keyboard && response.contains_pointer(),
                focus,
            );
            self.track(Control::Cell(slot), &response, None);
            if hover && self.state.press.is_none() {
                if let Some(s) = self.stack(slot) {
                    response.on_hover_ui(|ui| {
                        ui.label(format!("{} ×{}", s.name, s.entry.quantity));
                        if let Some(item) = s.entry.instance {
                            let id = u128::from_be_bytes(item.uuid);
                            ui.colored_label(
                                icons::condition(&s),
                                format!("{}  ·  #{:06x}", icons::detail(&s), id >> 104),
                            );
                        }
                        ui.label(format!(
                            "重量 {}   体积 {}",
                            measure(s.mass_g, "kg"),
                            measure(s.volume_ml, "L")
                        ));
                    });
                }
            }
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
        if selected {
            p.rect_filled(
                Rect::from_min_size(rect.min + vec2(6., 0.), vec2(18., 3.)),
                1,
                ACCENT,
            );
        }
        icons::Cell {
            key: &format!("{:02}", number(slot)),
            selected,
            dim,
            held: held.map(Drag::quantity),
        }
        .paint_slot(&p, rect, stack.as_ref());
    }

    fn details(&mut self, ui: &mut Ui, slot: Slot) {
        let stack = self.stack(slot);
        summary(ui, slot, stack.as_ref());
        let Some(s) = stack else { return };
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
        let portion = self
            .frame
            .world
            .survival
            .as_ref()
            .and_then(|owner| s.portion(&owner.needs));
        if let (Slot::Player(index), Some(p)) = (slot, portion) {
            let verb = match p.effect {
                UseEffect::Food(_) => "食用一份",
                UseEffect::Water(_) => "饮用一份",
            };
            let action = self
                .items
                .as_ref()
                .and_then(|v| v.use_stack(index))
                .map(Choice::Submit);
            let tint = if p.overflow > 0 { ACCENT } else { GOOD };
            ui.colored_label(tint, vitals::preview(p));
            // Keep the hit target stable as the hundredths change.
            self.button(ui, verb, Control::Use(index), action, p.overflow == 0);
        }
        ui.label(format!("整组重量    {}", measure(s.mass_g, "kg")));
        ui.label(format!("整组体积    {}", measure(s.volume_ml, "L")));
        if let Some(instance) = s.entry.instance {
            let max = s
                .definition
                .and_then(|d| d.durability_max)
                .map_or_else(|| "未知".into(), |n| n.to_string());
            ui.colored_label(
                icons::condition(&s),
                format!("耐久    {} / {max}", instance.durability),
            );
            ui.colored_label(
                MUTED,
                format!("实例  {:032x}", u128::from_be_bytes(instance.uuid)),
            );
        }
    }
}

fn summary(ui: &mut Ui, slot: Slot, stack: Option<&Stack<'_>>) {
    let section = match slot {
        Slot::Player(i) if i < HOTBAR_SLOTS as u8 => "快捷栏",
        Slot::Player(_) => "背包",
        Slot::Chest(_) => "容器",
    };
    let mut origin = format!("{section}  {:02}", number(slot));
    if let Some(s) = stack {
        origin.push_str("  ·  ");
        origin.push_str(Filter::category(s).label());
    }
    ui.colored_label(ACCENT, origin);
    let Some(s) = stack else {
        ui.label("空位");
        return;
    };
    ui.horizontal_wrapped(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(36., 36.), Sense::hover());
        icons::draw(ui.painter(), rect, &s.entry.item_id, false);
        ui.label(RichText::new(s.name.as_ref()).font(display(20.)));
    });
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
}

#[cfg(test)]
mod tests;
