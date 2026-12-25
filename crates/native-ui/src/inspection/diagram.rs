//! Diagrams show geometry, settings and readings. Omit flow and level without samples.
use super::{
    readings::{channels, COLD, HOT},
    theme::{self, ACCENT, BORDER, GOOD, INK, MUTED, PAPER},
    Kind, View,
};
use egui::{
    vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};

pub(super) fn draw(ui: &mut Ui, view: &View<'_>) {
    let side = ui.available_width().min(136.);
    if side < 100. {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let g = ui.painter_at(rect);
    g.rect_filled(rect, 8, theme::SURFACE);
    let center = rect.center();
    let scale = side / 136.;
    let p = |x, y| center + vec2(x, y) * scale;
    let line = |a, b, color| g.line_segment([a, b], Stroke::new(3., color));
    let shell = |x, y, radius| {
        let r = Rect::from_center_size(center, vec2(x, y) * scale);
        g.rect(r, radius, INK, Stroke::new(2., MUTED), StrokeKind::Inside);
    };
    let text = |at, s: &str, color| {
        g.text(
            at,
            Align2::CENTER_CENTER,
            s,
            FontId::proportional(14.),
            color,
        );
    };
    let d = view.device;
    match d.kind {
        Kind::Tank | Kind::Vessel | Kind::Reboiler => {
            shell(78., 110., if d.kind == Kind::Tank { 3 } else { 20 });
            if let Some((volume, capacity)) = view.meters.liquid_m3 {
                let ratio = (volume / capacity) as f32;
                if ratio > 0. {
                    g.rect_filled(
                        Rect::from_min_max(p(-26., 45. - 90. * ratio), p(26., 45.)),
                        2,
                        GOOD,
                    );
                }
                for i in 0..=8 {
                    let y = -40. + i as f32 * 10.;
                    line(p(-34., y), p(-21., y), BORDER);
                }
            } else {
                text(center, "?", MUTED);
            }
            if d.kind == Kind::Reboiler {
                g.line(
                    vec![p(-56., 15.), p(20., 15.), p(-20., 28.), p(56., 28.)],
                    Stroke::new(4., HOT),
                );
            }
        }
        Kind::Column | Kind::RefluxColumn => {
            shell(38., 116., 5);
            if let Some(c) = &d.column_design {
                let height = d.size()[1] as f32;
                for i in 1..=c.spec.trays {
                    let y = -58. + 116. * (f32::from(i) + 0.5) / height;
                    line(
                        p(-16., y),
                        p(16., y),
                        if i == c.spec.feed_tray {
                            ACCENT
                        } else {
                            BORDER
                        },
                    );
                }
                for port in &view.ports {
                    let sign = (port.normal[0] + port.normal[2]) as f32;
                    let y = 58. - (port.position[1] - d.origin[1] as f32) * 116. / height;
                    let x = if port.normal[2] == 0 { 37. } else { 54. };
                    line(p(sign * 19., y), p(sign * (x - 7.), y), ACCENT);
                    text(p(sign * x, y), &port.id.to_string(), PAPER);
                }
            }
        }
        Kind::HeatExchanger | Kind::Condenser => {
            shell(84., 92., 6);
            for (i, (name, color)) in channels(d.kind).into_iter().enumerate() {
                let y = -13. + 42. * i as f32;
                text(p(0., y - 15.), name, color);
                let rate = view.meters.thermal.map(|t| t.flow_m3_s[i]);
                channel(&g, p(-56., y), p(56., y), color, rate);
            }
        }
        Kind::Pipe | Kind::Tee => {
            for port in &view.ports {
                let [x, y, z] = port.normal.map(|v| v as f32);
                let arm = vec2(x - z * 0.71, -y + z * 0.71) * scale;
                let end = center + arm * 43.;
                g.line_segment([center, end], Stroke::new(9., MUTED));
                text(center + arm * 56., &port.id.to_string(), PAPER);
                if let Some(rate) = view.meters.flow_m3_s {
                    channel(
                        &g,
                        center,
                        end,
                        INK,
                        Some(if port.id == 0 { -rate } else { rate }),
                    );
                }
            }
        }
        Kind::Valve | Kind::Pump => {
            channel(&g, p(-58., 0.), p(58., 0.), GOOD, view.meters.flow_m3_s);
            if d.kind == Kind::Pump {
                g.circle(center, 29. * scale, INK, Stroke::new(3., MUTED));
                let sign = if d.pump_reversed { -1. } else { 1. };
                g.arrow(
                    p(-17. * sign, 0.),
                    vec2(34. * scale * sign, 0.),
                    Stroke::new(3., ACCENT),
                );
                text(p(0., 43.), "设定泵向", ACCENT);
            } else {
                for x in [-26., 26.] {
                    g.line(
                        vec![center, p(x, -20.), p(x, 20.), center],
                        Stroke::new(3., MUTED),
                    );
                }
                line(p(0., -4.), p(0., -34.), ACCENT);
                line(p(-14., -34.), p(14., -34.), ACCENT);
            }
            text(p(-52., -18.), "0", MUTED);
            text(p(52., -18.), "1", MUTED);
        }
        Kind::PipeRack => {
            line(p(-40., -10.), p(40., -10.), MUTED);
            for x in [-30., 30.] {
                line(p(x, -10.), p(x, 44.), MUTED);
            }
            if view.supported {
                g.circle(p(0., -30.), 19. * scale, INK, Stroke::new(3., ACCENT));
            }
        }
        Kind::Generator | Kind::Cable => {
            if d.kind == Kind::Generator {
                shell(85., 80., 6);
            } else {
                for x in [-1., 1.] {
                    line(p(20. * x, 0.), p(52. * x, 0.), MUTED);
                    g.circle_filled(p(52. * x, 0.), 5., PAPER);
                }
            }
            g.line(
                vec![p(7., -27.), p(-13., 3.), p(12., -3.), p(-7., 27.)],
                Stroke::new(4., ACCENT),
            );
        }
        Kind::WaterIntake | Kind::WaterPurifier => {
            if d.kind == Kind::WaterPurifier {
                shell(68., 86., 6);
                for y in [-18., -6., 6., 18.] {
                    line(p(-23., y), p(23., y), GOOD);
                }
            } else {
                g.line(
                    vec![p(-12., 21.), p(-12., -32.), p(42., -32.)],
                    Stroke::new(7., MUTED),
                );
            }
            for y in [30., 42.] {
                line(p(-48., y), p(48., y), COLD);
            }
        }
    }
}

fn channel(g: &Painter, a: Pos2, b: Pos2, color: Color32, rate: Option<f64>) {
    let stroke = Stroke::new(3., color);
    match rate {
        Some(v) if v > 0. => g.arrow(a, b - a, stroke),
        Some(v) if v < 0. => g.arrow(b, a - b, stroke),
        _ => {
            g.line_segment([a, b], stroke);
        }
    }
}
