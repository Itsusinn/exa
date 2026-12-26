//! Keep the hotbar outside the changing pages. The host cursor selects the
//! visible row, so a keyboard activation always targets a visible cell.
use super::*;
use crate::theme::{fitted_line, DANGER};
use egui::{Color32, ScrollArea, UiBuilder};
use exa_client_runtime::input::Panel;

const BAR: u8 = HOTBAR_SLOTS as u8;
const BAG_END: u8 = INVENTORY_SLOTS as u8;
const CHEST_END: u8 = CONTAINER_SLOTS as u8;

trait Slice {
    fn split_left(&mut self, width: f32) -> Self;
    fn split_right(&mut self, width: f32) -> Self;
}

impl Slice for Rect {
    fn split_left(&mut self, width: f32) -> Self {
        let (left, rest) = self.split_left_right_at_x(self.left() + width);
        *self = rest;
        left
    }
    fn split_right(&mut self, width: f32) -> Self {
        let (rest, right) = self.split_left_right_at_x(self.right() - width);
        *self = rest;
        right
    }
}

fn top(rect: &mut Rect, height: f32) -> Rect {
    let mut row = *rect;
    rect.min.y += height;
    row.max.y = rect.min.y;
    row
}

pub(super) fn column(rect: Rect, i: usize, count: usize) -> Rect {
    let width = rect.width() / count as f32;
    Rect::from_min_size(
        rect.min + vec2(width * i as f32, 0.),
        vec2(width, rect.height()),
    )
}

fn line(ui: &Ui, rect: Rect, text: &str, color: Color32, size: f32) {
    fitted_line(ui.painter(), rect, text, color, size, rect.width() - 4.);
}

fn capacity(name: &str, free: usize, total: usize) -> String {
    if free == 0 {
        format!("{name} 已满 0/{total}")
    } else {
        format!("{name} 空 {free}/{total}")
    }
}

impl Pass<'_> {
    pub(super) fn tile(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        text: &str,
        control: Control,
        choice: Option<Choice>,
        active: bool,
    ) {
        let rect = rect.shrink(1.5);
        let rect = Rect::from_center_size(rect.center(), rect.size().min(vec2(rect.width(), 45.)));
        let response = ui.allocate_rect(rect, Sense::click());
        let enabled = choice.is_some();
        let fill = if active && enabled {
            ACCENT
        } else if response.hovered() && enabled {
            HOVER
        } else {
            SURFACE
        };
        ui.painter().rect_filled(rect, 4, fill);
        let color = if !enabled {
            MUTED
        } else if active {
            INK
        } else {
            PAPER
        };
        let size = if rect.width() < 72. || rect.height() < 29. {
            13.
        } else {
            16.
        };
        line(ui, rect, text, color, size);
        self.track(control, &response, choice);
    }

    fn title(
        &mut self,
        ui: &mut Ui,
        mut row: Rect,
        storage: bool,
        feedback: Option<&(Color32, String)>,
    ) {
        let small = row.width() < 535.;
        let close = row.split_right(52.);
        let action = self
            .items
            .as_ref()
            .and_then(|v| v.close())
            .map_or(Choice::Page(Panel::None), Choice::Submit);
        self.tile(
            ui,
            close,
            "关闭",
            Control::Page(Panel::None),
            Some(action),
            false,
        );
        if storage {
            let name = self
                .items
                .as_ref()
                .and_then(|v| v.container_name())
                .unwrap_or("容器");
            line(
                ui,
                row.split_left(if small { 72. } else { 90. }),
                name,
                PAPER,
                20.,
            );
            if let Some((color, text)) = feedback {
                line(ui, row, text, *color, if small { 12. } else { 15. });
            } else if let Some(c) = self.items.as_ref().and_then(|v| v.container()) {
                let [x, y, z] = c.position;
                line(ui, row, &format!("位置  {x}，{y}，{z}"), MUTED, 14.);
            }
        } else {
            self.tabs(ui, &mut row);
            if row.width() >= 280. && self.feedback().is_some() {
                line(ui, row, &self.load_text(), GOOD, 14.);
            }
        }
    }

    pub(in crate::inventory) fn panel_tabs(&mut self, ui: &mut Ui, mut row: Rect) -> bool {
        let close = row.split_right(52.);
        self.tile(
            ui,
            close,
            "关闭",
            Control::Page(Panel::None),
            Some(Choice::Page(Panel::None)),
            false,
        );
        self.tabs(ui, &mut row);
        if self.panel() == Panel::Body && row.width() >= 230. {
            line(ui, row.split_left(118.), "身体状况", PAPER, 20.);
            if !self.frame.demo {
                line(
                    ui,
                    row,
                    &format!("生命  {} / 100", self.frame.world.hp),
                    ACCENT,
                    16.,
                );
            }
            return true;
        }
        false
    }

    fn tabs(&mut self, ui: &mut Ui, row: &mut Rect) {
        let small = row.width() < 515.;
        let current = self.panel();
        let bag = match current {
            Panel::Body => "返回背包  B",
            Panel::Tasks => "返回背包  T",
            _ => "随身物品",
        };
        let log = if self.frame.demo {
            "行动记录"
        } else {
            "行动记录与聊天"
        };
        let short_width = row.width() / 5.;
        for (page, wide, short, width) in [
            (Panel::Inventory, bag, "背包", 108.),
            (Panel::Body, "状态  B", "状态", 90.),
            (Panel::Tasks, "任务  T", "任务", 90.),
            (Panel::Craft, "随身制作  C", "制作", 114.),
            (Panel::Journal, log, "记录", 136.),
        ] {
            let enabled = page != Panel::Craft || self.frame.world.craft_view().is_some();
            let r = row.split_left(if small {
                short_width
            } else {
                width * (short_width * 5. / 538.).min(1.)
            });
            self.tile(
                ui,
                r,
                if small || page == current && matches!(page, Panel::Body | Panel::Tasks) {
                    short
                } else {
                    wide
                },
                Control::Page(page),
                enabled.then_some(Choice::Page(page)),
                page == current,
            );
        }
    }

    fn feedback(&mut self) -> Option<(Color32, String)> {
        if let Some(text) = self.state.notice {
            return Some((DANGER, text.into()));
        }
        let world = self.frame.world;
        if !world.container_error.is_empty() {
            return Some((DANGER, world.container_error.clone()));
        }
        let items = self.items.as_ref()?;
        if items.provision_pending() {
            return Some((ACCENT, "等待补给确认…".into()));
        }
        if items.container().is_some() {
            return self
                .state
                .transfer
                .as_mut()?
                .feedback(&self.frame)
                .map(|s| (ACCENT, s));
        }
        let needs = items.body()?.needs;
        (!needs.feedback.is_empty()).then(|| {
            (
                ACCENT,
                format!(
                    "行动 #{}  {}",
                    needs.request_id,
                    self.bindings.hint(&vitals::receipt(&needs.feedback))
                ),
            )
        })
    }

    fn load_text(&self) -> String {
        if self.frame.demo {
            return "离线漫游 · 只读".into();
        }
        let Some(load) = self.items.as_ref().and_then(|v| v.load()) else {
            return "尚无重量和体积数据".into();
        };
        let mut label = format!(
            "随身合计  {} · {}",
            measure(Some(load.mass_g), "kg"),
            measure(Some(load.volume_ml), "L")
        );
        if load.unmeasured > 0 {
            label.push_str(&format!(" · {} 件数据不全", load.unmeasured));
        }
        label
    }

    pub(in crate::inventory) fn inventory(&mut self, ui: &mut Ui, mut area: Rect) {
        if self.state.board.replace(area) != Some(area) {
            self.state.press = None;
        }
        let storage = self.panel() == Panel::Chest;
        let split = storage && area.width() >= 870.;
        let sidebar = !storage && area.width() >= 920. && area.height() >= 410.;
        let short = area.height() < 306.;
        let tall = area.height() >= 460.;
        // Leave at least 30 points per cell in the smallest supported safe
        // area (430 × 370 at 125% with a three-line warning banner).
        let [heading, filters, titles, bar_title, help, mut details] = if short {
            [33., 24., 24., 22., 0., 39.].map(|h| h * (area.height() / 204.).min(1.))
        } else if tall {
            [42., 38., 35., 34., 56., 78.]
        } else {
            [33., 31., 26., 23., 0., 59.]
        };
        if sidebar {
            details = 0.;
        }
        let feedback = self.feedback();
        let separate = area.width() >= 690.;
        let head = top(&mut area, heading);
        self.title(ui, head, storage, feedback.as_ref().filter(|_| !separate));
        let mut tools = top(&mut area, filters);
        if separate {
            let status = tools.split_right((tools.width() - 410.).min(530.));
            let (color, text) = feedback.clone().unwrap_or_else(|| (GOOD, self.load_text()));
            line(ui, status, &text, color, 15.);
        }
        if self.frame.demo {
            line(ui, tools, "漫游时背包和快捷栏始终为空", MUTED, 14.);
        } else {
            if tools.width() > 375. {
                line(ui, tools.split_left(54.), "高亮", MUTED, 14.);
            }
            self.filters(ui, tools, storage);
        }

        let cursor = self.items.as_ref().and_then(|v| v.cursor());
        if let Some(s @ Slot::Chest(_)) | Some(s @ Slot::Player(BAR..)) = cursor {
            self.state.page_slot = Some(s);
        }
        let page = self.state.page_slot.unwrap_or(if storage {
            Slot::Chest(0)
        } else {
            Slot::Player(BAR)
        });
        let chest = matches!(page, Slot::Chest(_));
        let row = if short {
            match page {
                Slot::Chest(i) => i / 8,
                Slot::Player(i) => (i - BAR) / BAR,
            }
        } else {
            0
        };
        let rows = if short { 1 } else { 3 };
        let cell = (area.height() - titles - bar_title - details - help) / (rows + 1) as f32;
        let side = if sidebar {
            Some(area.split_right(255.))
        } else {
            None
        };
        let mut labels = top(&mut area, titles);
        let grid = top(&mut area, cell * rows as f32);
        let mut hovered = None;
        let bag_free = (BAR..BAG_END)
            .filter(|&i| self.stack(Slot::Player(i)).is_none())
            .count();
        let bar_free = (0..BAR)
            .filter(|&i| self.stack(Slot::Player(i)).is_none())
            .count();
        let bag_label = capacity("背包", bag_free, INVENTORY_SLOTS - HOTBAR_SLOTS);
        if storage {
            let used = self
                .frame
                .world
                .container
                .as_ref()
                .map_or(0, |c| c.items.len());
            let box_label = capacity(
                "容器",
                CONTAINER_SLOTS.saturating_sub(used),
                CONTAINER_SLOTS,
            );
            for (i, label, target, full) in [
                (0, box_label, Slot::Chest(row * 8), used == CONTAINER_SLOTS),
                (1, bag_label, Slot::Player(BAR + row * BAR), bag_free == 0),
            ] {
                let rect = column(labels, i, 2);
                if split {
                    line(ui, rect, &label, if full { ACCENT } else { GOOD }, 17.);
                } else {
                    self.browse(ui, rect, &label, target, chest == (i == 0));
                }
            }
        } else {
            if !separate && !self.frame.demo {
                let status = labels.split_right(labels.width() - 114.);
                let (color, text) = feedback.unwrap_or_else(|| (MUTED, self.load_text()));
                line(ui, status, &text, color, 13.);
            }
            line(
                ui,
                labels,
                &bag_label,
                if bag_free == 0 { ACCENT } else { GOOD },
                16.,
            );
        }
        let region = |i| {
            if split {
                column(grid, i, 2).shrink2(vec2(5., 0.))
            } else {
                grid
            }
        };
        if storage && (split || chest) {
            let start = row * 8;
            self.section(
                ui,
                region(0),
                8,
                (start..if short { start + 8 } else { CHEST_END }).map(Slot::Chest),
                &mut hovered,
            );
        }
        if !storage || split || !chest {
            let start = BAR + row * BAR;
            self.section(
                ui,
                region(1),
                9,
                (start..if short { start + BAR } else { BAG_END }).map(Slot::Player),
                &mut hovered,
            );
        }
        let info = top(&mut area, details);
        let mut bar = top(&mut area, bar_title);
        if short {
            let mut pages = bar.split_right(160.);
            for (label, next) in [("上排", (row + 2) % 3), ("下排", (row + 1) % 3)] {
                let slot = if chest {
                    Slot::Chest(next * 8)
                } else {
                    Slot::Player(BAR + next * BAR)
                };
                self.browse(ui, pages.split_left(50.), label, slot, false);
            }
            line(ui, pages, &format!("{}/3", row + 1), MUTED, 14.);
        }
        line(
            ui,
            bar,
            &capacity("快捷栏", bar_free, HOTBAR_SLOTS),
            if bar_free == 0 { ACCENT } else { GOOD },
            15.,
        );
        let hotbar = top(&mut area, cell);
        self.section(
            ui,
            hotbar,
            HOTBAR_SLOTS,
            (0..BAR).map(Slot::Player),
            &mut hovered,
        );
        let held = self.items.as_ref().and_then(|v| v.held());
        let slot = held
            .map(Drag::source)
            .or(hovered)
            .or(cursor)
            .unwrap_or(Slot::Player(self.frame.world.inventory.selected));
        if let Some(rect) = side {
            let rect = rect.shrink2(vec2(10., 0.));
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            child.set_clip_rect(rect);
            ScrollArea::vertical()
                .id_salt("stack")
                .show(&mut child, |ui| {
                    self.details(ui, slot);
                });
        } else {
            self.strip(ui, info, slot);
        }
        if tall && !self.frame.demo {
            let first = if storage {
                "存入自动合并 · 取出可指定随身格 · Shift 点击快速存取"
            } else {
                "左键或拖放移动、合并或交换 · 右键取半组或放一个 · Shift 点击快移"
            };
            line(ui, top(&mut area, 28.), first, MUTED, 15.);
            line(
                ui,
                area,
                "方向键选格 · Enter 选取或放入 · 空格同右键 · Shift + Enter 快移 · Esc 取消",
                MUTED,
                15.,
            );
        }
    }

    fn strip(&mut self, ui: &mut Ui, mut rect: Rect, slot: Slot) {
        let storage = self.panel() == Panel::Chest;
        let held = self.items.as_ref().and_then(|v| v.held());
        let stack = self.stack(slot);
        let small = rect.width() < 490.;
        let section = match slot {
            Slot::Player(i) if i < BAR => "快捷栏",
            Slot::Player(_) => "背包",
            Slot::Chest(_) => "容器",
        };
        let mut source = format!("{section} {:02}", number(slot));
        let mut detail;
        let mut portion = None;
        if let Some(s) = &stack {
            source.push_str(&format!(" · {} ×{}", s.name, s.entry.quantity));
            detail = format!(
                "{} · {}",
                measure(s.mass_g, "kg"),
                measure(s.volume_ml, "L")
            );
            if s.entry.instance.is_some() {
                detail = format!("{} · {detail}", icons::detail(s));
            } else if matches!(slot, Slot::Chest(_)) {
                detail = format!("单次可取 {} · {detail}", s.limit.min(s.entry.quantity));
            } else {
                detail = format!("上限 {} · {detail}", s.limit);
            }
            if let (Slot::Player(i), Some(p)) = (
                slot,
                self.frame
                    .world
                    .survival
                    .as_ref()
                    .and_then(|owner| s.portion(&owner.needs)),
            ) {
                portion = Some((i, p));
            }
        } else {
            source.push_str(" · 空位");
            detail = self.load_text();
        }
        if let Some(drag) = held {
            let n = drag.quantity();
            source = format!(
                "已选 {section} {:02} · {} ×{n}",
                number(slot),
                stack.as_ref().map_or("", |s| s.name.as_ref())
            );
            if let Some(stack) = &stack {
                if stack.entry.quantity > n {
                    source.push_str(&format!("/{}", stack.entry.quantity));
                }
            }
            if let Some(items) = &self.items {
                let clear = items.clear_selection();
                self.tile(
                    ui,
                    rect.split_right(if small { 42. } else { 72. }),
                    "取消",
                    Control::Clear,
                    Some(Choice::Submit(clear)),
                    false,
                );
            }
            if storage {
                let verb = if matches!(slot, Slot::Chest(_)) {
                    "取到随身"
                } else {
                    "存入容器"
                };
                let action = self
                    .items
                    .as_ref()
                    .and_then(|v| v.transfer_held())
                    .map(Choice::Submit);
                self.tile(
                    ui,
                    rect.split_right(if small { 68. } else { 104. }),
                    verb,
                    Control::Transfer,
                    action,
                    true,
                );
            }
        }
        let mut tint = MUTED;
        if let Some((i, p)) = portion.filter(|_| !storage || held.is_none() || !small) {
            let verb = match p.effect {
                UseEffect::Food(_) => "食用一份",
                UseEffect::Water(_) => "饮用一份",
            };
            let action = self
                .items
                .as_ref()
                .and_then(|v| v.use_stack(i))
                .map(Choice::Submit);
            self.tile(
                ui,
                rect.split_right(if small { 68. } else { 100. }),
                verb,
                Control::Use(i),
                action,
                p.overflow == 0,
            );
            detail = vitals::preview(p);
            tint = if p.overflow > 0 { ACCENT } else { GOOD };
        }
        let (first, second) = rect.split_top_bottom_at_fraction(0.5);
        line(
            ui,
            first,
            &source,
            if held.is_some() { GOOD } else { PAPER },
            if small { 14. } else { 17. },
        );
        line(ui, second, &detail, tint, if small { 13. } else { 15. });
    }

    fn browse(&mut self, ui: &mut Ui, rect: Rect, label: &str, target: Slot, active: bool) {
        let focus = self
            .items
            .as_ref()
            .and_then(|v| v.focus_slot(target))
            .map(Choice::Submit);
        let focus = focus.or_else(|| self.frame.demo.then_some(Choice::Preview(target)));
        self.tile(ui, rect, label, Control::Browse(target), focus, active);
    }
}
