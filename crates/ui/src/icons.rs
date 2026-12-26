//! Shared drawing for HUD, slots and dragging. Callers handle hits, focus and item selection.
use crate::theme::{ACCENT, BORDER, DANGER, GOOD, INK, MUTED, PAPER};
use egui::{pos2, vec2, Color32, FontId, Painter, Rect, Shape, Stroke, StrokeKind};
use exa_client_runtime::inventory::Stack;

mod art;
mod catalog;
mod equipment;
mod goods;
mod scenery;
#[cfg(test)]
mod tests;
mod vehicle;

/// Never cache server strings, scale settings or per-slot screen positions.
pub(super) fn draw(p: &Painter, rect: Rect, id: &str, dim: bool) {
    let clip = rect.intersect(p.clip_rect());
    if !clip.is_positive() || !rect.is_finite() {
        return;
    }
    let mut mesh = catalog::mesh(id).clone();
    let scale = rect.width().min(rect.height()) / 36.;
    let center = rect.center();
    for vertex in &mut mesh.vertices {
        vertex.pos = center + vertex.pos.to_vec2() * scale;
        if dim {
            vertex.color = vertex.color.gamma_multiply(0.42);
        }
    }
    p.with_clip_rect(clip).add(Shape::mesh(mesh));
}

struct Layout {
    key: Rect,
    value: Rect,
    icon: Rect,
    name: Rect,
    bar: Rect,
}

impl Layout {
    fn new(rect: Rect) -> Self {
        let r = rect.shrink(3_f32.min(rect.width().min(rect.height()) * 0.08));
        // Leave room for five rounded glyph advances at 80% scale.
        let x = r.center().x + (r.width() * 0.04).min(2.5);
        let y = r.top() + r.height() * 0.62;
        let middle = (r.top() + y) * 0.5;
        let bottom = r.bottom() - (r.height() * 0.055).min(3.);
        Self {
            key: Rect::from_min_max(r.min, pos2(x, middle)),
            value: Rect::from_min_max(pos2(r.left(), middle), pos2(x, y)),
            icon: Rect::from_min_max(pos2(x, r.top()), pos2(r.right(), y)),
            name: Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), bottom)),
            bar: Rect::from_min_max(pos2(r.left(), bottom), r.max),
        }
    }
}

// Measure digits with the actual font. Recheck widths after shrinking because DPI rounding can change them.
fn reading(p: &Painter, rect: Rect, text: &str, color: Color32) {
    let width = rect.width() - 1.;
    if width < 1. || !rect.is_positive() || !p.clip_rect().intersects(rect) {
        return;
    }
    let mut size = (rect.height() * 0.82).min(14.);
    let mut galley = p.layout_no_wrap(text.into(), FontId::proportional(size), color);
    for _ in 0..2 {
        let fit = (width / galley.size().x).min(rect.height() / galley.size().y);
        if fit >= 1. || size <= 8. {
            break;
        }
        size = (size * fit - 0.5).max(8.);
        galley = p.layout_no_wrap(text.into(), FontId::proportional(size), color);
    }
    p.with_clip_rect(rect)
        .galley(rect.center() - galley.size() * 0.5, galley, color);
}

// Keep long names clear of readings and adjacent slots.
fn label(p: &Painter, rect: Rect, text: &str, color: Color32, size: f32) {
    let width = rect.width() - 1.;
    if width <= 0. || !rect.is_positive() || !p.clip_rect().intersects(rect) {
        return;
    }
    let size = size.min(rect.height() * 0.82).min(width * 0.9);
    crate::theme::fitted_line(p, rect, text, color, size, width);
}

pub(super) fn condition(s: &Stack<'_>) -> Color32 {
    let max = s.definition.and_then(|d| d.durability_max);
    match (s.entry.instance, max) {
        (Some(_), Some(_)) if s.worn() => DANGER,
        (Some(i), Some(n)) if i.durability <= n / 2 => ACCENT,
        (Some(_), Some(_)) => GOOD,
        _ => MUTED,
    }
}

pub(super) fn detail(s: &Stack<'_>) -> String {
    if let Some(i) = s.entry.instance {
        let d = i.durability;
        let max = s.definition.and_then(|def| def.durability_max);
        max.map_or_else(|| format!("耐久 {d}"), |n| format!("耐久 {d}/{n}"))
    } else {
        format!("×{}", s.entry.quantity)
    }
}

fn count(n: u32) -> String {
    if n > 999 {
        "999+".into()
    } else {
        format!("×{n}")
    }
}

pub(super) struct Cell<'a> {
    pub key: &'a str,
    pub selected: bool,
    pub dim: bool,
    pub held: Option<u32>,
}

impl Cell<'_> {
    pub fn paint_slot(&self, p: &Painter, rect: Rect, stack: Option<&Stack<'_>>) {
        if rect.width() < 48. || rect.height() < 38. {
            // Tiny inventory pages show the name in the inspection strip.
            // Use the full lower row for the count instead of clipping digits.
            let r = rect.shrink(2.);
            let (top, bottom) = r.split_top_bottom_at_fraction(0.55);
            let (key, icon) = top.split_left_right_at_fraction(0.46);
            let (value, bar) = bottom.split_top_bottom_at_fraction(0.86);
            self.draw(
                p,
                Layout {
                    key,
                    value,
                    icon,
                    name: Rect::NOTHING,
                    bar,
                },
                stack,
            );
        } else {
            self.paint(p, rect, stack);
        }
    }

    pub fn paint(&self, p: &Painter, rect: Rect, stack: Option<&Stack<'_>>) {
        self.draw(p, Layout::new(rect), stack);
    }

    fn draw(&self, p: &Painter, layout: Layout, stack: Option<&Stack<'_>>) {
        let key_color = if self.selected { ACCENT } else { MUTED };
        reading(p, layout.key, self.key, key_color);
        let Some(s) = stack else { return };
        draw(p, layout.icon, &s.entry.item_id, self.dim);
        let tint = if self.dim { MUTED } else { PAPER };
        let (value, color) = if let Some(i) = s.entry.instance {
            let color = condition(s);
            let mut text = i.durability.to_string();
            if let Some(max) = s.definition.and_then(|d| d.durability_max) {
                let mut bar = layout.bar;
                p.rect_filled(bar, 1, BORDER);
                let ratio = (i.durability as f32 / max.max(1) as f32).min(1.);
                if ratio > 0. {
                    bar.max.x = bar.left() + (bar.width() * ratio).max(2.).min(bar.width());
                    p.rect_filled(bar, 1, color);
                }
                if max <= 99 && i.durability <= 99 && layout.value.width() >= 29. {
                    text.push_str(&format!("/{max}"));
                }
            }
            (text, color)
        } else if let Some(n) = self.held {
            (count(n), GOOD)
        } else {
            (count(s.entry.quantity), tint)
        };
        reading(p, layout.value, &value, color);
        label(p, layout.name, &s.name, tint, 14.);
    }
}

/// Prefer lower right of the pointer and flip at edges without covering the destination.
pub(super) fn badge(p: &Painter, area: Rect, pos: egui::Pos2, s: &Stack<'_>, quantity: u32) {
    let size = area.size().min(vec2(152., 48.));
    let mut origin = pos + vec2(12., 12.);
    if origin.x + size.x > area.right() {
        origin.x = pos.x - 12. - size.x;
    }
    if origin.y + size.y > area.bottom() {
        origin.y = pos.y - 12. - size.y;
    }
    let rect = Rect::from_min_size(origin.max(area.min).min(area.max - size), size);
    let p = p.with_clip_rect(rect);
    p.rect(rect, 5, INK, Stroke::new(2., GOOD), StrokeKind::Inside);
    let inner = rect.shrink(4.);
    let side = inner.height().min(inner.width() * 0.4);
    draw(
        &p,
        Rect::from_min_size(inner.min, vec2(side, side)),
        &s.entry.item_id,
        false,
    );
    let mut text = inner;
    text.min.x += side + 2.;
    text.max.y = rect.center().y;
    label(&p, text, &s.name, PAPER, 15.);
    let (value, tint) = if s.entry.instance.is_some() {
        (detail(s), condition(s))
    } else {
        (format!("×{quantity}"), GOOD)
    };
    reading(&p, text.translate(vec2(0., text.height())), &value, tint);
}
