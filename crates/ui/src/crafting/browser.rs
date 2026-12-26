use super::{
    details::title, Book, Button, Crafting, Drawing, Frame, Recipe, RecipeOperation, RecipeOutput,
    Tab,
};
use crate::theme;
use egui::{TextEdit, Ui};
use exa_client_runtime::item_name;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Category {
    #[default]
    All,
    Basics,
    Furniture,
    Equipment,
    Vehicles,
}

impl Category {
    fn of(row: &Recipe) -> Self {
        match row.id.as_str() {
            id if id.starts_with("exa:utility_") => Self::Equipment,
            id if id.starts_with("exa:vehicle_") => Self::Vehicles,
            _ => match &row.operation {
                RecipeOperation::Craft { outputs }
                    if matches!(
                        outputs.first(), Some(RecipeOutput::Ordinary(item))
                        if item.item_id == "exa:chest" || item.item_id.starts_with("exa:furniture/")
                    ) =>
                {
                    Self::Furniture
                }
                _ => Self::Basics,
            },
        }
    }
}

fn matches_query(frame: &Frame<'_>, row: &Recipe, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let mut text = title(frame, row);
    let mut append = |id| {
        text.push(' ');
        text.push_str(item_name(frame.world, id));
    };
    for m in &row.materials {
        append(&m.item_id);
    }
    for t in &row.tools {
        append(&t.item_id);
    }
    if let RecipeOperation::Craft { outputs } | RecipeOperation::Dismantle { outputs, .. } =
        &row.operation
    {
        for output in outputs {
            append(match output {
                RecipeOutput::Ordinary(item) => &item.item_id,
                RecipeOutput::NewTool { item_id } => item_id,
            });
        }
    }
    let text = text.to_lowercase();
    query.split_whitespace().all(|part| text.contains(part))
}

impl Crafting {
    pub(super) fn visible(&self, book: &Book<'_>) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        let mut indices: Vec<_> = book
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                Tab::of(row) == self.tab
                    && (self.category == Category::All || Category::of(row) == self.category)
                    && matches_query(&book.frame, row, &query)
            })
            .map(|(i, _)| i)
            .collect();
        indices.sort_by_key(|&i| {
            let row = &book.rows[i];
            (row.reason.is_some(), self.goal != Some(row.id.as_str()))
        });
        indices
    }

    pub(super) fn browse(&mut self, tab: Tab, row: Option<usize>) {
        self.tab = tab;
        self.query.clear();
        self.category = Category::All;
        self.row = row;
        self.controls.top(true);
        self.controls.list = row.is_none() && tab != Tab::Skills;
        self.target = None;
        self.profession = None;
        self.extra = 0;
    }

    pub(super) fn recommend(&mut self, book: &Book<'_>, learned: bool) {
        let goal = (!learned)
            .then(|| crate::hud::opening_recipe(&book.frame))
            .flatten();
        if self.goal != goal {
            self.goal = goal;
            if let Some(i) = book
                .rows
                .iter()
                .position(|r| Some(r.id.as_str()) == goal && r.prepare.is_some())
            {
                self.browse(Tab::Make, Some(i));
                self.controls.list = true;
                self.controls.focus = None;
            }
        }
    }
}

impl Drawing {
    pub(super) fn filters(&mut self, ui: &mut Ui, page: &Crafting) {
        ui.horizontal(|ui| {
            let id = ui.make_persistent_id("recipe-search");
            if page.controls.search == super::controls::Search::Requested {
                ui.memory_mut(|m| m.request_focus(id));
            }
            let field = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(id)
                    .hint_text("搜索名称、材料或工具")
                    .char_limit(48)
                    .desired_width((ui.available_width() - 58.).max(40.)),
            );
            let rect = field.rect.intersect(ui.clip_rect());
            self.hits.push((Button::Search, rect));
            if self.focus == Some(Button::Search) {
                if self.reveal {
                    field.scroll_to_me(None);
                }
                ui.painter().rect_stroke(
                    field.rect,
                    2,
                    (1., theme::PAPER),
                    egui::StrokeKind::Inside,
                );
            }
            if field.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::F6) || i.key_pressed(egui::Key::Tab))
            {
                field.surrender_focus();
            }
            self.editing = field.has_focus();
            self.button(ui, "重置", Some(Button::Reset), false);
        });
        if page.tab == Tab::Make {
            ui.horizontal_wrapped(|ui| {
                use Category::*;
                for (category, label) in [
                    (All, "全部"),
                    (Basics, "基础"),
                    (Furniture, "家具"),
                    (Equipment, "设备"),
                    (Vehicles, "车辆"),
                ] {
                    self.button(
                        ui,
                        label,
                        Some(Button::Filter(category)),
                        page.category == category,
                    );
                }
            });
        }
    }
}
