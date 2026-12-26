//! Current-frame inspection. Selection supplies content only, painting never registers input regions.
use super::{display::reading, Capture, Frame, Panel, Target, View};
use crate::{
    icons,
    theme::{ACCENT, BORDER, DANGER, GOOD, INK, MUTED, PAPER},
    vitals,
};
use egui::{pos2, vec2, Color32, Rect, Stroke, StrokeKind, Ui};
use exa_native_client::industry::Harvest;

pub(super) struct Card<'a> {
    icon: &'a str,
    name: &'a str,
    summary: &'static str,
    tint: Color32,
    detail: Option<String>,
}

impl<'a> Card<'a> {
    pub(super) fn select(frame: &Frame<'a>, view: &View<'_>) -> Option<Self> {
        if frame.demo
            || !frame.connected
            || frame.seat_pending
            || view.capture != Capture::Captured
            || view.panel != Panel::None
            || view.hint.is_some()
            || vitals::driving(frame)
            || matches!(view.target, Some(Target::Equipment { .. }))
        {
            return None;
        }
        let hit = view.block?;
        let m = frame.world;
        let registry = m.item_registry.as_ref()?;
        let icon = registry.block_item_id(hit.block)?;
        let name = registry.get(icon)?.name.as_str();
        let (summary, tint) = match hit.harvest? {
            Harvest::Available => ("可采集 ×1", GOOD),
            Harvest::Floor => ("世界底层 · 不可采集", DANGER),
            Harvest::Full => ("背包已满 · 无法采集", DANGER),
            Harvest::EmptyFirst { bag_full: false } => ("取空后可拆回 ×1", ACCENT),
            Harvest::EmptyFirst { bag_full: true } => ("背包已满 · 拆前须取空", DANGER),
        };
        let detail = view.details.then(|| {
            let [x, y, z] = hit.cell;
            let count: u64 = m
                .inventory
                .iter()
                .filter(|entry| entry.item_id == icon)
                .map(|entry| u64::from(entry.quantity))
                .sum();
            format!("随身 {count}    坐标 {x}, {y}, {z}")
        });
        Some(Self {
            icon,
            name,
            summary,
            tint,
            detail,
        })
    }

    pub(super) fn paint(&self, ui: &Ui, area: Rect, compact: bool) -> Rect {
        let rows = if compact { 1 } else { 2 } + usize::from(self.detail.is_some());
        let height = match rows {
            1 => 30.,
            2 if compact => 40.,
            2 => 50.,
            _ => 70.,
        };
        let width = if compact {
            320_f32.min(area.width())
        } else {
            240.
        };
        let rect = Rect::from_min_size(
            pos2(area.center().x - width * 0.5, area.top()),
            vec2(width, height),
        );
        let p = ui.painter_at(rect);
        p.rect(
            rect,
            6,
            INK.gamma_multiply(0.92),
            Stroke::new(1., BORDER),
            StrokeKind::Inside,
        );
        let size = (height - 6.).min(40.);
        let icon = Rect::from_center_size(
            pos2(rect.left() + 6. + size * 0.5, rect.center().y),
            vec2(size, size),
        );
        icons::draw(&p, icon, self.icon, false);
        let mut text = rect.shrink2(vec2(6., 2.));
        text.min.x = icon.right() + 4.;
        let h = text.height() / rows as f32;
        let row = |i: usize| {
            Rect::from_min_size(text.min + vec2(0., i as f32 * h), vec2(text.width(), h))
        };
        let mut title = row(0);
        if self.detail.is_none() {
            let mut hint = title;
            hint.min.x = hint.right() - 70.;
            title.max.x = hint.left();
            reading(ui, hint, "Shift 详情", MUTED, 13.);
        }
        if compact {
            let (name, state) = title.split_left_right_at_fraction(0.38);
            reading(ui, name, self.name, PAPER, 16.);
            reading(ui, state, self.summary, self.tint, 14.);
        } else {
            reading(ui, title, self.name, PAPER, 18.);
            reading(ui, row(1), self.summary, self.tint, 15.);
        }
        if let Some(detail) = &self.detail {
            reading(ui, row(rows - 1), detail, MUTED, 14.);
        }
        rect
    }
}
