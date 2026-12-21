//! Construction readings belong only to this frame. The client owns validation and near wiring caches.
use super::{Capture, Controller, Panel};
use crate::theme::{INK, PAPER};
use egui::{vec2, FontId, Rect, Ui};
use exa_protocol::{EquipmentKind as Kind, GameMode};

pub struct Utility {
    pub(super) water: Option<String>,
    pub(super) power: String,
}

impl Utility {
    /// Read before borrowing the layout frame. Copy only two strings and never retain previews across frames.
    pub fn read(game: &mut Controller, panel: Panel, focused: bool) -> Option<Self> {
        if !focused || panel != Panel::None || game.capture() != Capture::Captured {
            return None;
        }
        if !eligible(&game.frame()) {
            return None;
        }
        let build = game.industry()?;
        let preview = build.preview?;
        if build.route.active
            || build.route.pending.is_some()
            || !candidate(build.selected, preview.device.kind, preview.blocked)
        {
            return None;
        }
        let hints = game.utility_preview_hints()?;
        Some(Self {
            water: hints.water.clone().filter(|s| !s.is_empty()),
            power: hints.power.clone(),
        })
    }

    /// Use free space between primary hint and held name. Extra text has no hit area.
    pub(super) fn paint(&self, ui: &Ui, space: Rect) {
        if space.width() <= 12. || space.height() <= 4. {
            return;
        }
        let painter = ui.painter_at(space);
        let width = space.width() - 12.;
        // Try full text first. Only generator examples can be elided. Preserve the count at sentence end.
        let summary = self.power.split_once("。#").map(|(s, _)| format!("{s}。…"));
        for size in [16., 15., 14., 13., 12., 11., 10.] {
            let layout = |text: &str| {
                painter.layout(text.to_owned(), FontId::proportional(size), PAPER, width)
            };
            let water = self.water.as_deref().map(layout);
            let offset = water.as_ref().map_or(0., |g| g.size().y);
            for text in std::iter::once(self.power.as_str()).chain(summary.as_deref()) {
                let power = layout(text);
                let height = offset + power.size().y + 4.;
                if height > space.height() {
                    continue;
                }
                let w = power
                    .size()
                    .x
                    .max(water.as_ref().map_or(0., |g| g.size().x));
                if w > width {
                    continue;
                }
                let center = space.center().x;
                let top = space.top();
                let rect = Rect::from_min_size(
                    egui::pos2(center - w * 0.5 - 6., top),
                    vec2(w + 12., height),
                );
                painter.rect_filled(rect, 5, INK.gamma_multiply(0.94));
                let mut y = top + 2.;
                for row in water.iter().chain(std::iter::once(&power)) {
                    let pos = egui::pos2(center - row.size().x * 0.5, y);
                    painter.galley(pos, row.clone(), PAPER);
                    y += row.size().y;
                }
                return;
            }
        }
    }
}

pub(super) fn eligible(frame: &super::Frame<'_>) -> bool {
    let m = frame.world;
    frame.flow == super::Flow::World
        && frame.connected
        && !frame.demo
        && !frame.seat_pending
        && m.ready
        && m.hp > 0
        && !m.dead()
        && matches!(m.calendar, Some((GameMode::Survival, _)))
        && m.survival.as_ref().is_some_and(|s| s.life.generation > 0)
        && m.online()
            .and_then(|o| o.scene())
            .and_then(|s| s.driven_by(m.player_id))
            .is_none()
}

pub(super) fn candidate(selected: Option<Kind>, kind: Kind, blocked: Option<&str>) -> bool {
    selected == Some(kind)
        && blocked.is_none()
        && matches!(
            kind,
            Kind::Pump | Kind::Generator | Kind::Cable | Kind::WaterIntake | Kind::WaterPurifier
        )
}
