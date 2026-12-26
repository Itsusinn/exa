//! Walk every row with a virtual keyboard and inspect the visible pointer targets on each page.
use super::*;
use exa_client_runtime::settings::UiScale;
use grid::Filter;

fn hit(d: &Driver, control: Control) -> Rect {
    let mut hits = d.state.hits.iter().filter(|(c, _)| *c == control);
    let rect = hits.next().expect("Missing control").1;
    assert!(hits.next().is_none());
    let bounds = Rect::from_min_max(
        egui::pos2(0., 76.),
        egui::pos2(d.pixels[0] as f32, d.pixels[1] as f32) / d.scale,
    );
    assert!(
        bounds.contains_rect(rect) && rect.is_positive(),
        "Target {rect:?} outside {bounds:?}"
    );
    for (c, other) in &d.state.hits {
        if *c != control && other.is_positive() {
            assert!(
                !rect.intersect(*other).is_positive(),
                "Controls overlap {rect:?} {other:?}"
            );
        }
    }
    rect
}

fn grid(d: &mut Driver, chest: bool) {
    use Direction::{Down, Right};
    d.idle();
    let close = hit(d, Control::Page(Panel::None));
    assert!(close.height() >= 30.);
    for filter in [
        Filter::Block,
        Filter::Equipment,
        Filter::Tool,
        Filter::Supply,
        Filter::Stackable,
        Filter::All,
    ] {
        d.choose(Control::Filter(filter), Primary);
        assert!(d.state.filter == filter);
    }
    assert!(!d
        .state
        .hits
        .iter()
        .any(|(c, _)| matches!(c, Control::Filter(Filter::Unknown | Filter::Other))));
    let hotbar = std::array::from_fn::<_, 9, _>(|i| hit(d, Control::Cell(Player(i as u8))));
    if chest && d.pixels[0] as f32 / d.scale >= 920. {
        assert!(hit(d, Control::Cell(Stored(7))).right() < hit(d, Control::Cell(Player(9))).left());
        assert!(hit(d, Control::Cell(Stored(23))).bottom() < hotbar[0].top());
        assert!(hit(d, Control::Cell(Player(35))).bottom() < hotbar[0].top());
    }
    d.key(Key::Arrow(Right));
    let mut rows = vec![(Player(0), 9)];
    if chest {
        rows.extend([(Stored(0), 8), (Stored(8), 8), (Stored(16), 8)]);
    }
    rows.extend([(Player(9), 9), (Player(18), 9), (Player(27), 9)]);
    for (start, columns) in rows {
        let _ = d.game.tick(0.);
        for col in 0..columns {
            let slot = match start {
                Player(i) => Player(i + col),
                Stored(i) => Stored(i + col),
            };
            assert_eq!(d.game.inventory().unwrap().cursor(), Some(slot));
            d.idle();
            let control = Control::Cell(slot);
            let r = hit(d, control);
            assert!(
                r.height() >= 29. && r.width() >= 32.,
                "Clipped slot {slot:?} {r:?}"
            );
            for (i, bar) in hotbar.iter().enumerate() {
                assert_eq!(*bar, hit(d, Control::Cell(Player(i as u8))));
            }
            let output = d.send(vec![Event::PointerMoved(r.center())]);
            assert!(output.request.is_none() && output.ui.is_none());
            assert_eq!(r, hit(d, control));
            d.key(Key::Arrow(Right));
        }
        d.key(Key::Arrow(Down));
    }
    assert_eq!(d.game.inventory().unwrap().cursor(), Some(Player(0)));
}

fn body(d: &mut Driver) {
    use Direction::{Down, Right};
    d.key(Key::B);
    assert_eq!(d.panel, Panel::Body);
    for i in [0, 1, 3, 2, 4, 5] {
        let part = BodyPart::ALL[i];
        assert_eq!(d.game.inventory().unwrap().body().unwrap().selected, part);
        d.idle();
        let r = hit(d, Control::Part(part));
        assert!(r.height() >= 65., "Clipped body part {part:?} {r:?}");
        d.key(Key::Arrow(if matches!(i, 1 | 2 | 5) {
            Down
        } else {
            Right
        }));
    }
    d.key(Key::B);
    d.key(Key::Escape);
}

#[test]
#[ignore = "requires a system CJK font, isolated IPv4 loopback and EXA_HOST_TEST_DIR"]
fn panel_navigation() {
    let mut d = Driver::new(true);
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.wait(|f| f.world.ready && f.world.body.grounded);
    let bag = d.game.frame().world.inventory.clone();
    for pixels in [[800, 500], [1280, 720], [1280, 800], [2560, 1600]] {
        for scale in [
            UiScale::Auto,
            UiScale::Percent100,
            UiScale::Percent110,
            UiScale::Percent125,
        ] {
            d.pixels = pixels;
            d.scale = theme::pixels_per_point(scale, pixels, 1.);
            eprintln!("Checking panels {pixels:?} {scale:?}");
            d.key(Key::Tab);
            assert_eq!(d.panel, Panel::Inventory);
            grid(&mut d, false);
            body(&mut d);
            assert_eq!(d.panel, Panel::None);
            let _ = d.open_chest();
            grid(&mut d, true);
            d.key(Key::Escape);
            d.wait(|f| f.world.container.is_none());
            d.idle();
            assert_eq!(d.panel, Panel::None);
            assert_eq!(d.game.frame().world.inventory, bag);
        }
    }
    for (pixels, scale) in [([1280, 800], 1.875), ([430, 370], 1.25)] {
        d.pixels = pixels;
        d.scale = scale;
        d.key(Key::Tab);
        grid(&mut d, false);
        d.key(Key::Escape);
        d.open_chest();
        grid(&mut d, true);
        d.key(Key::Escape);
        d.wait(|f| f.world.container.is_none());
        d.idle();
        assert_eq!(d.game.frame().world.inventory, bag);
    }
    let _ = d.game.request_exit();
    d.wait(|f| f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending);
    eprintln!("Verified 18 layouts for all slots and 16 for all body parts");
}
