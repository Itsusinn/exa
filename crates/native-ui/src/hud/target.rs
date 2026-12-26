//! Current-frame inspection. Selection supplies content only, painting never registers input regions.
use super::{display::reading, ActorHint, Capture, Frame, Panel, Target, View};
use crate::{
    icons,
    theme::{ACCENT, BORDER, DANGER, GOOD, INK, MUTED, PAPER},
    vitals,
};
use egui::{pos2, vec2, Color32, Rect, Stroke, StrokeKind, Ui};
use exa_native_client::{industry::Harvest, inventory::Preview};
use exa_protocol::CONTAINER_SLOTS;

mod device;

enum Content<'a> {
    Device(device::Readout<'a>),
    Block {
        icon: &'a str,
        summary: &'static str,
        tint: Color32,
    },
    Zombie {
        hp: i32,
        max_hp: i32,
    },
}

pub(super) struct Card<'a> {
    name: &'a str,
    content: Content<'a>,
    storage: Option<(String, Color32)>,
    detail: Option<String>,
}

fn storage(frame: &Frame<'_>, view: &View<'_>, cell: [i32; 3]) -> (String, Color32) {
    let capacity = CONTAINER_SLOTS;
    if frame.world.flying {
        return (format!("{capacity} 格 · 飞行中 Shift 下降"), MUTED);
    }
    if view.target != Some(Target::Container(cell)) {
        return (format!("{capacity} 格 · 靠近后按住 Shift 预览"), MUTED);
    }
    if !view.details {
        return (format!("{capacity} 格 · 按住 Shift 预览"), ACCENT);
    }
    match view.preview {
        Some(Preview::Contents {
            position,
            used,
            first,
        }) if position == cell => {
            let Some((name, quantity)) = first else {
                return (format!("空 · 0/{capacity} 格"), GOOD);
            };
            let mut label = format!("{used}/{capacity} 格 · {name} ×{quantity}");
            if used > 1 {
                label.push_str(&format!(" · 还有 {} 项", used - 1));
            }
            (label, GOOD)
        }
        Some(Preview::Requesting) => (format!("{capacity} 格 · 请求预览中…"), MUTED),
        Some(Preview::Aiming) => (format!("{capacity} 格 · 保持瞄准以预览"), ACCENT),
        Some(Preview::Failed) => (format!("{capacity} 格 · 访问失败，松开再试"), DANGER),
        _ => (format!("{capacity} 格 · 松开再按 Shift 预览"), MUTED),
    }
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
        {
            return None;
        }
        if let Some(actor) = view.actor {
            let ActorHint::Zombie {
                hp,
                max_hp,
                distance,
            } = actor
            else {
                return None;
            };
            return Some(Self {
                name: "丧尸",
                storage: None,
                content: Content::Zombie { hp, max_hp },
                detail: view.details.then(|| format!("距目标表面 {distance:.2} 米")),
            });
        }
        if let Some(Target::Equipment { id, .. }) = view.target {
            let m = frame.world;
            let d = m.terrain.equipment.get(&id)?;
            let icon = d.kind.item_id();
            return Some(Self {
                name: &m.item_registry.as_ref()?.get(icon)?.name,
                content: Content::Device(device::Readout::new(frame, d, view.details)),
                storage: None,
                detail: None,
            });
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
            name,
            storage: matches!(hit.harvest, Some(Harvest::EmptyFirst { .. }))
                .then(|| storage(frame, view, hit.cell)),
            content: Content::Block {
                icon,
                summary,
                tint,
            },
            detail,
        })
    }

    pub(super) fn paint(&self, ui: &Ui, area: Rect, compact: bool) -> Rect {
        let rows = if compact { 1 } else { 2 }
            + usize::from(self.detail.is_some())
            + usize::from(self.storage.is_some());
        let (width, height) = if let Content::Device(data) = &self.content {
            data.size(area, compact)
        } else {
            let height = match rows {
                1 => 30.,
                2 if compact => 40.,
                2 => 50.,
                3 if compact => 58.,
                4 => 90.,
                _ => 70.,
            };
            let width = if compact {
                320_f32.min(area.width())
            } else if self.storage.is_some() {
                282.
            } else {
                240.
            };
            (width, height)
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
        let mut text = rect.shrink2(vec2(6., 2.));
        text.min.x = icon.right() + 4.;
        let h = text.height() / rows as f32;
        let row = |i: usize| {
            Rect::from_min_size(text.min + vec2(0., i as f32 * h), vec2(text.width(), h))
        };
        let caption = |fraction| {
            let mut title = row(0);
            if self.detail.is_none() && self.storage.is_none() {
                let mut hint = title;
                hint.min.x = hint.right() - 70.;
                title.max.x = hint.left();
                reading(ui, hint, "Shift 详情", MUTED, 13.);
            }
            let (name, state) = if compact {
                title.split_left_right_at_fraction(fraction)
            } else {
                (title, row(1))
            };
            reading(ui, name, self.name, PAPER, if compact { 16. } else { 18. });
            state
        };
        match self.content {
            Content::Device(ref data) => {
                icons::draw(&p, icon, data.icon, false);
                data.paint(ui, text, self.name);
                return rect;
            }
            Content::Block {
                icon: id,
                summary,
                tint,
            } => {
                icons::draw(&p, icon, id, false);
                reading(
                    ui,
                    caption(0.38),
                    summary,
                    tint,
                    if compact { 14. } else { 15. },
                )
            }
            Content::Zombie { hp, max_hp } => {
                zombie(&p, icon);
                let state = caption(0.25);
                let mut value = state;
                value.min.x = state.right() - 60_f32.min(state.width() * 0.52);
                let bar = Rect::from_center_size(
                    pos2((state.left() + value.left()) * 0.5, state.center().y),
                    vec2((value.left() - state.left() - 6.).max(0.), 9.),
                );
                p.rect_filled(bar, 2, Color32::from_rgb(86, 54, 53));
                let mut fill = bar;
                fill.max.x = bar.left() + bar.width() * hp as f32 / max_hp as f32;
                p.rect_filled(fill, 2, DANGER);
                reading(ui, value, &format!("{hp}/{max_hp}"), PAPER, 15.);
            }
        }
        if let Some((storage, tint)) = &self.storage {
            reading(ui, row(if compact { 1 } else { 2 }), storage, *tint, 15.);
        }
        if let Some(detail) = &self.detail {
            reading(ui, row(rows - 1), detail, MUTED, 14.);
        }
        rect
    }
}

/// Pixel portrait with a torn brow, sunken eyes and a chipped jaw.
fn zombie(p: &egui::Painter, rect: Rect) {
    let unit = rect.width() / 16.;
    let patch = |x: u8, y: u8, w: u8, h: u8, color| {
        p.rect_filled(
            Rect::from_min_size(
                rect.min + vec2(f32::from(x), f32::from(y)) * unit,
                vec2(f32::from(w), f32::from(h)) * unit,
            ),
            0,
            color,
        );
    };
    let skin = Color32::from_rgb(164, 193, 121);
    let shade = Color32::from_rgb(97, 134, 96);
    let hair = Color32::from_rgb(61, 86, 72);
    patch(1, 2, 14, 11, shade);
    patch(3, 12, 10, 3, shade);
    patch(2, 2, 11, 10, skin);
    patch(1, 1, 10, 2, hair);
    patch(1, 2, 3, 3, hair);
    patch(5, 3, 3, 1, hair);
    patch(11, 1, 3, 2, DANGER);
    patch(10, 3, 2, 2, Color32::from_rgb(140, 75, 61));
    patch(2, 6, 5, 3, INK);
    patch(9, 5, 5, 4, INK);
    patch(4, 7, 2, 1, ACCENT);
    patch(10, 6, 2, 2, ACCENT);
    patch(7, 9, 2, 1, shade);
    patch(4, 11, 8, 3, INK);
    for x in [4, 6, 10] {
        patch(x, 11, 1, 2, PAPER);
    }
    patch(8, 13, 1, 1, PAPER);
}
