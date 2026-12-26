use super::*;
use egui::{Context, LayerId, Mesh, Pos2, RawInput};
use exa_client_session::session::Session;
use exa_protocol::{InventoryEntry, ItemDefinition, ItemInstance, CROWBAR};
use std::ptr;

fn demo() -> Session {
    let mut session = Session::default();
    session.load_demo();
    session
}

// Check CPU triangle coverage and colours. Window readback requires a separate test.
fn samples(mesh: &Mesh, side: usize, offset: egui::Vec2) -> Vec<Color32> {
    let mut pixels = vec![Color32::TRANSPARENT; side * side];
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
        let [p, q, r] = [a, b, c].map(|v| v.pos - offset);
        let lo = p.min(q).min(r);
        let hi = p.max(q).max(r);
        let cross = |p: egui::Vec2, q: egui::Vec2| p.x * q.y - p.y * q.x;
        let area = cross(q - p, r - p);
        assert!(area.abs() > 0.00001);
        for y in lo.y as usize..(hi.y.ceil() as usize).min(side) {
            for x in lo.x as usize..(hi.x.ceil() as usize).min(side) {
                let v = pos2(x as f32 + 0.5, y as f32 + 0.5) - p;
                let u = cross(v, r - p) / area;
                let w = cross(q - p, v) / area;
                if u >= 0. && w >= 0. && u + w <= 1. {
                    pixels[y * side + x] = a.color;
                }
            }
        }
    }
    pixels
}

#[test]
fn registry_sheet_has_distinct_designs_and_open_vehicle_silhouettes() {
    let session = demo();
    let registry = session.model.item_registry.as_ref().unwrap();
    let mut ids: Vec<_> = registry.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids.len(), 63);
    ids.push("missing");
    for side in [28, 40] {
        let size = side as f32;
        let tile = |i: usize| {
            let origin = pos2((i % 8) as f32 * size, (i / 8) as f32 * size);
            Rect::from_min_size(origin, vec2(size, size))
        };
        let ctx = Context::default();
        let raw = RawInput {
            screen_rect: Some(tile(0).union(tile(63))),
            ..Default::default()
        };
        let mut out = ctx.run_pass(raw, |ctx| {
            let p = ctx.layer_painter(LayerId::background());
            for (i, id) in ids.iter().enumerate() {
                draw(&p, tile(i), id, false);
            }
        });
        let shapes = std::mem::take(&mut out.shapes);
        out.drop_without_applying_deltas();
        assert_eq!(shapes.len(), ids.len());
        let mut seen: Vec<(&str, Vec<Color32>)> = Vec::new();
        for (i, shape) in shapes.iter().enumerate() {
            let id = ids[i];
            let Shape::Mesh(mesh) = &shape.shape else {
                panic!("missing icon {id}");
            };
            assert_eq!(shape.clip_rect, tile(i));
            assert!(mesh.is_valid() && mesh.indices.len() <= 2400);
            assert!(mesh.vertices.iter().all(|v| tile(i).contains(v.pos)));
            assert!(ptr::eq(catalog::mesh(id), catalog::mesh(id)));
            let colors = samples(mesh, side, tile(i).min.to_vec2());
            let visible = colors.iter().filter(|c| c.a() > 127).count();
            assert!(visible > side * side * 12 / 100, "{id} {side} {visible}");
            for (other, previous) in &seen {
                assert_ne!(
                    &colors, previous,
                    "Icons {id} and {other} match at size {side}"
                );
                if id.starts_with("exa:vehicle/") || other.starts_with("exa:vehicle/") {
                    assert!(
                        colors.iter().zip(previous).any(|(a, b)| a.a() != b.a()),
                        "{side} {id} has the same outline as {other}"
                    );
                }
            }
            seen.push((id, colors));
        }
        assert!(!ctx.tessellate(shapes, 1.).is_empty());
    }
}

#[test]
fn unknowns_share_one_fallback_and_do_not_borrow_a_known_icon() {
    let unknown = catalog::mesh("");
    for id in [
        "legacy:exa:pipe",
        "exa:Pipe",
        "管道",
        "exa:air",
        " exa:pipe",
    ] {
        assert!(ptr::eq(unknown, catalog::mesh(id)));
    }
    assert!(!ptr::eq(unknown, catalog::mesh("exa:pipe")));
}

fn stack<'a>(entry: &'a InventoryEntry, definition: Option<&'a ItemDefinition>) -> Stack<'a> {
    Stack {
        entry,
        definition,
        name: "同名物品".into(),
        limit: 64,
        mass_g: None,
        volume_ml: None,
    }
}

#[test]
fn condition_and_counts_keep_exact_details() {
    let session = demo();
    let registry = session.model.item_registry.as_ref().unwrap();
    let def = registry.get(CROWBAR).unwrap();
    let mut entry = InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: None,
    };
    assert_eq!(def.durability_max, Some(60));
    for (d, color) in [
        (0, DANGER),
        (12, DANGER),
        (13, ACCENT),
        (30, ACCENT),
        (31, GOOD),
    ] {
        entry.instance = Some(ItemInstance {
            uuid: [1; 16],
            durability: d,
        });
        let s = stack(&entry, Some(def));
        assert_eq!(condition(&s), color);
        assert!(
            detail(&s) == format!("耐久 {d}/60"),
            "Wrong durability label"
        );
        assert_eq!(condition(&stack(&entry, None)), MUTED);
    }
    entry.instance = None;
    entry.quantity = u32::MAX;
    assert_eq!(count(64), "×64");
    assert_eq!(count(999), "×999");
    assert_eq!(count(entry.quantity), "999+");
    assert_eq!(detail(&stack(&entry, None)), "×4294967295");
}

#[test]
fn same_name_cells_keep_distinct_meshes_and_readable_numbers() {
    let ctx = Context::default();
    check_cells(&ctx);
    #[cfg(target_os = "linux")]
    let installed = crate::theme::fonts::install_linux(&ctx);
    #[cfg(not(target_os = "linux"))]
    let installed = crate::theme::fonts::install_windows(&ctx);
    if installed.is_ok() {
        check_cells(&ctx);
    }
}

fn check_cells(ctx: &Context) {
    let session = demo();
    let registry = session.model.item_registry.as_ref().unwrap();
    let tool = InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [2; 16],
            durability: 60,
        }),
    };
    let old = InventoryEntry {
        item_id: "legacy:exa:crowbar".into(),
        quantity: u32::MAX,
        instance: None,
    };
    let tool = stack(&tool, registry.get(CROWBAR));
    let old = stack(&old, None);
    for scale in [0.8, 1., 1.1, 1.25, 1.5, 2.] {
        let mut raw = RawInput::default();
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let mut out = ctx.run_pass(raw, |ctx| {
            let p = ctx.layer_painter(LayerId::background());
            let size = vec2(610. / 9. - 2., 60.);
            for (x, s) in [(0., &tool), (68., &old)] {
                Cell {
                    key: "01",
                    selected: false,
                    dim: false,
                    held: None,
                }
                .paint(&p, Rect::from_min_size(pos2(x, 0.), size), Some(s));
            }
        });
        let shapes = std::mem::take(&mut out.shapes);
        out.drop_without_applying_deltas();
        let mut labels = Vec::new();
        let mut icons = Vec::new();
        for shape in &shapes {
            match &shape.shape {
                Shape::Mesh(mesh) => icons.push(&mesh.indices),
                Shape::Text(t) => {
                    let text = t.galley.text();
                    assert!(
                        !t.galley.elided,
                        "Elided icon label at scale {scale}, clip {:?}",
                        shape.clip_rect
                    );
                    let bounds = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        shape.clip_rect.expand(0.51).contains_rect(bounds),
                        "Icon label at scale {scale}, bounds {bounds:?}, clip {:?}",
                        shape.clip_rect
                    );
                    labels.push(text);
                }
                _ => {}
            }
        }
        assert_eq!(icons.len(), 2);
        assert_ne!(icons[0], icons[1]);
        assert_eq!(labels, ["01", "60/60", &tool.name, "01", "999+", &old.name]);
    }
}

#[test]
fn icon_and_held_badge_leave_clicks_and_focus_on_the_original_cell() {
    use egui::{Event, Id, Modifiers, PointerButton, Sense};

    let ctx = Context::default();
    let entry = InventoryEntry {
        item_id: "exa:vehicle/frame".into(),
        quantity: 6,
        instance: None,
    };
    let s = stack(&entry, None);
    let rect = Rect::from_min_size(pos2(40., 40.), vec2(76., 57.));
    let pos = Layout::new(rect).icon.center();
    let id = Id::unique("slot");
    let mut clicks = 0;
    for press in [None, Some(true), Some(false)] {
        let mut raw = RawInput::default();
        raw.events.push(Event::PointerMoved(pos));
        if let Some(pressed) = press {
            raw.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        let mut hit = None;
        let out = ctx.run_ui(raw, |ui| {
            let response = ui.interact(rect, id, Sense::click_and_drag());
            if press.is_none() {
                response.request_focus();
            }
            Cell {
                key: "01",
                selected: true,
                dim: true,
                held: Some(3),
            }
            .paint(ui.painter(), rect, Some(&s));
            if press == Some(true) {
                badge(ui.painter(), ui.clip_rect(), pos, &s, 3);
            }
            hit = Some((response.interact_rect, response.clicked()));
        });
        out.drop_without_applying_deltas();
        let (bounds, clicked) = hit.unwrap();
        assert_eq!(bounds, rect);
        assert!(ctx.memory(|m| m.has_focus(id)));
        clicks += usize::from(clicked);
    }
    assert_eq!(clicks, 1);
}

#[test]
fn compact_cells_clip_to_scroll_area_and_badge_avoids_pointer() {
    let ctx = Context::default();
    let entry = InventoryEntry {
        item_id: "exa:vehicle/axle".into(),
        quantity: 64,
        instance: None,
    };
    let s = stack(&entry, None);
    for (pixels, ratio) in [
        ([1280., 800.], 1.25),
        ([961., 601.], 1.),
        ([960., 600.], 2.),
    ] {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(pixels[0], pixels[1]) / ratio);
        let width = (screen.width() - 16.).min(610.) / 9. - 2.;
        for size in [vec2(width, 60.), vec2(76., 57.), vec2(86., 57.)] {
            let rect = Rect::from_min_size(pos2(24., 16.), size);
            let layout = Layout::new(rect);
            let parts = [
                layout.icon,
                layout.name,
                layout.value,
                layout.key,
                layout.bar,
            ];
            for (i, part) in parts.iter().enumerate() {
                assert!(part.is_positive() && rect.contains_rect(*part));
                for other in &parts[..i] {
                    assert!(!part.intersect(*other).is_positive());
                }
            }
            let mut raw = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&raw.viewport_id)
                .unwrap()
                .native_pixels_per_point = Some(ratio);
            let clip = Rect::from_min_max(rect.min, layout.icon.center());
            let pos = screen.max - vec2(2., 3.);
            let mut out = ctx.run_pass(raw, |ctx| {
                let p = ctx.layer_painter(LayerId::background());
                let cell = Cell {
                    key: "01",
                    selected: true,
                    dim: true,
                    held: Some(32),
                };
                cell.paint(&p, rect, None);
                cell.paint(&p.with_clip_rect(clip), rect, Some(&s));
                badge(&p, screen, pos, &s, 32);
                draw(&p, Rect::NOTHING, "exa:stone", false);
            });
            let shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
            let icons: Vec<_> = shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Mesh(m) => Some((shape.clip_rect, m)),
                    _ => None,
                })
                .collect();
            assert_eq!(icons.len(), 2);
            assert_eq!(icons[0].0, clip.intersect(layout.icon));
            assert!(icons[0].1.vertices.iter().all(|v| v.color.a() < 128));
            assert!(icons[1].1.vertices.iter().all(|v| v.color.a() == 255));
            assert!(screen.contains_rect(icons[1].0) && !icons[1].0.contains(pos));
        }
    }
}
