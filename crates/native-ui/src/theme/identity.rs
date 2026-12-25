use super::{ACCENT, PAPER};
use egui::{pos2, vec2, Color32, Mesh, Painter, Rect, Sense, Shape, Stroke, Ui};

/// Reuse the 244 by 84 coordinate space and stroke widths of godot/materials/exa.svg.
pub fn logo(ui: &mut Ui) -> Rect {
    let scale = (ui.available_width() / 244.).min(1.);
    let (rect, _) = ui.allocate_exact_size(vec2(244., 84.) * scale, Sense::hover());
    let point = |x, y| rect.min + vec2(x, y) * scale;
    let pen = Stroke::new(12. * scale, PAPER);
    let p = ui.painter();
    // Reconstruct the large counterclockwise SVG arc from (66,61) to (72,42) using chord midpoint and radius.
    let offset = (32_f32.powi(2) / 397. - 0.25).sqrt();
    let center = vec2(69. - 19. * offset, 51.5 - 6. * offset);
    let angle = |x, y| (vec2(x, y) - center).angle();
    let start = angle(66., 61.);
    let end = angle(72., 42.) + std::f32::consts::TAU;
    let mut arc: Vec<_> = (0..=80)
        .map(|i| {
            let a = start + (end - start) * i as f32 / 80.;
            rect.min + (center + vec2(a.cos(), a.sin()) * 32.) * scale
        })
        .collect();
    arc.push(point(8., 42.));
    p.line(arc, pen);
    p.circle_stroke(point(203., 42.), 32. * scale, pen);
    p.line_segment([point(235., 10.), point(235., 74.)], pen);
    for (x, y, width, dx, dy, color) in [
        (86., 10., 16., 24., 28., PAPER),
        (120., 50., 16., 22., 24., PAPER),
        (82., 74., 17., 56., -64., ACCENT),
    ] {
        p.add(Shape::convex_polygon(
            vec![
                point(x, y),
                point(x + width, y),
                point(x + width + dx, y + dy),
                point(x + dx, y + dy),
            ],
            color,
            Stroke::NONE,
        ));
    }
    rect
}

/// Size the translucent mask to the actual column. Leave room on the right for world or menu scenery.
pub fn backdrop(painter: &Painter, screen: Rect, right: f32, in_game: bool) {
    let mut mesh = Mesh::default();
    for (x, alpha) in [
        (screen.left(), 245),
        (right, 214),
        (
            screen.right().min(right + screen.width() * 0.4),
            if in_game { 61 } else { 0 },
        ),
        (screen.right(), if in_game { 61 } else { 0 }),
    ] {
        for y in [screen.top(), screen.bottom()] {
            mesh.colored_vertex(
                pos2(x, y),
                Color32::from_rgba_unmultiplied(20, 28, 29, alpha),
            );
        }
    }
    for i in [0, 2, 4] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 2, i + 1, i + 3);
    }
    painter.add(Shape::mesh(mesh));
}
