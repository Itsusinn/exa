//! Shared typography, palette and controls for menus, HUD and domain panels.
use egui::{
    vec2, Align2, Color32, Context, CursorIcon, FontFamily, FontId, Response, Sense, Stroke,
    StrokeKind, TextStyle, Ui,
};
use exa_client_runtime::settings::UiScale;

pub mod fonts;
mod identity;
pub use identity::{backdrop, logo};

pub const INK: Color32 = Color32::from_rgb(20, 28, 29);
pub const SURFACE: Color32 = Color32::from_rgb(35, 46, 48);
pub const PAPER: Color32 = Color32::from_rgb(241, 240, 233);
pub const MUTED: Color32 = Color32::from_rgb(173, 188, 187);
pub const ACCENT: Color32 = Color32::from_rgb(226, 183, 114);
pub const GOOD: Color32 = Color32::from_rgb(138, 203, 174);
pub const DANGER: Color32 = Color32::from_rgb(250, 153, 132);
pub const BORDER: Color32 = Color32::from_rgb(70, 86, 84);
pub const HOVER: Color32 = Color32::from_rgb(49, 65, 63);

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("exa title".into()))
}

pub(crate) fn fitted_line(
    p: &egui::Painter,
    rect: egui::Rect,
    text: &str,
    color: Color32,
    mut size: f32,
    width: f32,
) {
    let layout = |size| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.into(),
            FontId::proportional(size),
            color,
        );
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.layout_job(job)
    };
    // A font's nominal size excludes some ascender, descender and line spacing.
    // Keep the measured line clear of the health or wear bar at the active DPI.
    let mut galley = layout(size);
    for _ in 0..2 {
        if galley.size().y <= rect.height() || size <= 8. {
            break;
        }
        size = (size * rect.height() / galley.size().y - 0.5).max(8.);
        galley = layout(size);
    }
    p.with_clip_rect(rect)
        .galley(rect.center() - galley.size() * 0.5, galley, color);
}

/// Compute before RawInput so pointer, client area and rendering use the same scale.
pub fn pixels_per_point(scale: UiScale, [width, height]: [u32; 2], dpi: f32) -> f32 {
    let fit = (width as f32 / 1280.).min(height as f32 / 800.);
    dpi.max(0.5) * fit.clamp(0.8, 1.) * scale.factor(width, height)
}

/// Apply layout and colours only for CPU interaction tests without fonts. Install Chinese fonts before window use.
pub fn style(ctx: &Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.global_style_mut(|s| {
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(16.));
        s.text_styles.insert(TextStyle::Button, display(16.));
        s.text_styles.insert(TextStyle::Heading, display(24.));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(14.));
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.interact_size.y = 32.;
        let v = &mut s.visuals;
        v.override_text_color = Some(PAPER);
        v.extreme_bg_color = INK;
        v.window_fill = SURFACE;
        v.selection.bg_fill = HOVER;
        v.selection.stroke = Stroke::new(1.5, ACCENT);
        v.widgets.inactive.bg_stroke = Stroke::new(1., BORDER);
        v.widgets.hovered.bg_fill = HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1., MUTED);
        v.widgets.active.bg_stroke = Stroke::new(2., ACCENT);
        v.widgets.active.fg_stroke = Stroke::new(2., ACCENT);
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Primary,
    Normal,
    Quiet,
}

/// The whole row is one target. Clicking the value also cycles options and switches.
pub fn button(ui: &mut Ui, label: &str, role: Role, value: Option<&str>) -> Response {
    let height = if value.is_some() { 38. } else { 46. };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let selected = response.has_focus();
    let primary = role == Role::Primary;
    let pressed = response.is_pointer_button_down_on();
    let (fill, text) = match (pressed, response.hovered(), role) {
        (true, _, _) => (GOOD, INK),
        (_, true, Role::Primary) => (PAPER, INK),
        (_, true, _) => (HOVER, PAPER),
        (_, _, Role::Primary) => (ACCENT, INK),
        (_, _, Role::Quiet) => (INK, MUTED),
        _ => (SURFACE, PAPER),
    };
    let edge = if selected && primary {
        PAPER
    } else if selected {
        ACCENT
    } else {
        BORDER
    };
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        5,
        fill,
        Stroke::new(if selected { 2. } else { 1. }, edge),
        StrokeKind::Inside,
    );
    let inset = if rect.width() < 260. { 9. } else { 16. };
    let font = if value.is_some() {
        FontId::proportional(16.)
    } else {
        display(18.)
    };
    painter.text(
        rect.left_center() + vec2(inset, 0.),
        Align2::LEFT_CENTER,
        label,
        font,
        text,
    );
    if let Some(value) = value {
        painter.text(
            rect.right_center() - vec2(inset, 0.),
            Align2::RIGHT_CENTER,
            value,
            display(16.),
            if pressed { INK } else { ACCENT },
        );
    } else if primary || selected || response.hovered() {
        let tip = rect.right_center() - vec2(inset, 0.);
        painter.line(
            vec![tip - vec2(5., 5.), tip, tip + vec2(-5., 5.)],
            Stroke::new(2., text),
        );
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .accessible_name(label)
}
