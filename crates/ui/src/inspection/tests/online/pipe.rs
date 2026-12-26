//! Build a second line across a chunk boundary and reconnect to both explicit routes.
use super::circuit::*;
use super::*;
use crate::build::Hints;
use exa_client_runtime::industry::Operation;
use exa_protocol::MAX_PIPE_ROUTE;

type Cell = [i32; 3];
type Segment = (Cell, [u8; 2]);
const LEFT: Cell = [-21, 81, 16];
const RIGHT: Cell = [-10, 83, 16];
const PUMP: Cell = [-19, 81, 16];
const START: [f32; 3] = [-21., 81.5, 16.5];
const END: [f32; 3] = [-8., 83.5, 16.5];

fn pipes(g: &Controller) -> Vec<(u64, Segment)> {
    let mut parts = g
        .frame()
        .world
        .terrain
        .equipment
        .values()
        .filter(|v| v.kind == Kind::Pipe)
        .map(|v| (v.id, (v.origin, v.pipe_ends.unwrap())))
        .collect::<Vec<_>>();
    parts.sort_unstable();
    let rack = g
        .frame()
        .world
        .terrain
        .equipment
        .values()
        .find(|v| v.kind == Kind::PipeRack)
        .unwrap();
    assert!(parts
        .iter()
        .any(|(_, (cell, ends))| *cell == rack.origin && ends.iter().all(|face| face / 2 != 1)));
    parts
}

fn begin(g: &mut Controller) {
    teleport(g, [-23.5, 81., 16.5], |_| true);
    select(g, Kind::Pipe);
    assert_eq!(tap(g, Key::P, false).dispatch, Some(Ok(())));
    aim(g, START);
    let b = g.industry().unwrap();
    assert!(b.preview.is_none() && b.route.active);
    let anchor = b.route.target.unwrap();
    assert_eq!(anchor.position, START);
    assert_eq!(anchor.key.id, find(g, LEFT).id);
    assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
    let pending = g.industry().unwrap().route.pending.unwrap();
    assert_eq!(pending.operation, Operation::Begin);
    assert_eq!(
        press(g, input::Button::Right).dispatch,
        Some(Err(CommandError::Unavailable))
    );
    wait(g, |g| g.industry().unwrap().route.pending.is_none());
    let r = g.industry().unwrap().route;
    assert_eq!(r.start, Some(anchor));
    assert_eq!(r.receipt.unwrap().request, pending);
    assert_eq!(r.receipt.unwrap().retained, Some(anchor.key));
}

fn hud_plan(d: &mut Driver) {
    let mut hints = Hints::default();
    let _ = hints.update(&d.game, Panel::None, Duration::ZERO);
    let hint = hints
        .update(&d.game, Panel::None, Duration::from_secs(4))
        .unwrap();
    assert!(!hint.invalid);
    let r = d.game.industry().unwrap().route;
    let text = hint.text;
    assert!(
        text.contains("右键提交")
            && text.contains(&format!("需{}/有32", r.materials()))
            && text.contains(&format!("{}弯", r.elbows))
    );
    let mut view = hud::View::new(&d.game, Panel::None, &d.settings);
    view.hint = Some(hint);
    d.time += 1. / 30.;
    let mut raw = RawInput {
        time: Some(d.time),
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
        focused: true,
        ..Default::default()
    };
    let frame = d.game.frame();
    d.menu.sync(&frame);
    let mut overlay = d.hud.begin(&d.ctx, &frame, &mut raw, view);
    let out = d.menu.run_with(&d.ctx, raw, &frame, |ui| {
        let _ = overlay.show(ui);
    });
    let visible = out
        .full
        .shapes
        .iter()
        .filter(|shape| {
            let egui::Shape::Text(t) = &shape.shape else {
                return false;
            };
            let rect = t.galley.rect.translate(t.pos.to_vec2());
            t.galley.text() == text
                && !t.galley.elided
                && rect.is_positive()
                && shape.clip_rect.contains_rect(rect)
        })
        .count();
    out.full.drop_without_applying_deltas();
    assert!(!overlay.finish(&d.ctx).consumed);
    assert_eq!(visible, 1, "Expected one complete pipe route prompt");
}

fn plan(d: &mut Driver) -> Vec<Segment> {
    let g = &mut d.game;
    begin(g);
    teleport(g, [-6.5, 83., 19.5], |_| true);
    aim(g, END);
    wait(g, |g| g.industry().unwrap().route.can_submit());
    let route = g.industry().unwrap().route;
    assert_eq!(route.start.unwrap().position, START);
    let end = route.target.unwrap();
    assert_eq!(end.position, END);
    assert_eq!(end.key.id, find(g, RIGHT).id);
    assert_eq!(route.held, 32);
    assert!(route.materials() <= MAX_PIPE_ROUTE && route.elbows > 0);
    let revision = route.revision;
    let cells = route.cells.to_vec();
    assert_eq!(cells.first().unwrap().0, [-22, 81, 16]);
    assert_eq!(cells.last().unwrap().0, [-8, 83, 16]);
    assert!(cells
        .iter()
        .all(|([x, y, z], _)| *x != -13 || *y >= 86 || !(15..18).contains(z)));
    for _ in 0..8 {
        let _ = g.tick(0.);
        let r = g.industry().unwrap().route;
        assert_eq!(r.revision, revision);
        assert_eq!(r.cells, cells);
    }
    hud_plan(d);
    eprintln!(
        "Stable plan revision {revision}, {} segments across height and chunks",
        cells.len()
    );
    cells
}

fn cancel(d: &mut Driver) {
    let g = &mut d.game;
    assert!(tap(g, Key::Escape, false).cancel_route);
    wait(g, |g| g.industry().unwrap().route.pending.is_none());
    let r = g.industry().unwrap().route;
    assert_eq!(r.receipt.unwrap().request.operation, Operation::Cancel);
    assert!(!r.active && r.start.is_none() && r.target.is_none() && r.cells.is_empty());
    capture(g);
    for _ in 0..3 {
        let _ = tap(g, Key::P, false);
        let b = g.industry().unwrap();
        assert!(b.route.active && b.preview.is_none());
        let _ = tap(g, Key::P, false);
        assert!(!g.industry().unwrap().route.active);
    }
    begin(g);
    let _ = g.focus(false);
    assert!(Hints::default()
        .update(g, Panel::None, Duration::ZERO)
        .is_none());
    let _ = g.focus(true);
    wait(g, |g| g.industry().unwrap().route.pending.is_none());
    let r = g.industry().unwrap().route;
    assert!(!r.active && r.start.is_none() && r.cells.is_empty());
}

fn construct(d: &mut Driver) {
    let g = &mut d.game;
    for expected in [16, 32] {
        thread::sleep(Duration::from_millis(600));
        assert_eq!(
            g.dispatch(g.frame().scope, Command::Chat("/industry kit".into()))
                .dispatch,
            Some(Ok(()))
        );
        wait(g, |g| {
            g.industry().is_some_and(|b| b.route.held == expected)
        });
    }
    let before = pipes(g);
    let count = g.frame().world.terrain.equipment.len();
    let first = plan(d);
    cancel(d);
    assert_eq!(pipes(&d.game), before);
    assert_eq!(d.game.frame().world.terrain.equipment.len(), count);
    let second = plan(d);
    assert_eq!(first, second);
    let g = &mut d.game;
    assert_eq!(press(g, input::Button::Right).dispatch, Some(Ok(())));
    let pending = g.industry().unwrap().route.pending.unwrap();
    assert_eq!(pending.operation, Operation::Lay);
    let left = 32 - first.len() as u32;
    wait(g, |g| {
        let r = g.industry().unwrap().route;
        r.pending.is_none()
            && r.held == left
            && g.frame().world.terrain.equipment.len() == count + first.len()
    });
    let r = g.industry().unwrap().route;
    assert_eq!(r.receipt.unwrap().request, pending);
    assert!(r.active && r.start.is_none() && r.cells.is_empty());
    let placed = pipes(g);
    assert_eq!(placed.len(), before.len() + first.len());
    assert!(before.iter().all(|old| placed.contains(old)));
    for cell in first {
        assert_eq!(placed.iter().filter(|(_, part)| *part == cell).count(), 1);
    }
    let _ = tap(g, Key::P, false);
    assert!(!g.industry().unwrap().route.active);
    eprintln!("Committed request {}, stock 32 -> {left}", pending.id);
    let _ = g.focus(false);
    let _ = g.focus(true);
}

#[test]
#[ignore = "Requires fresh EXA_PIPE_RUN from pipe::prepare and exclusive loopback"]
fn rising_route() {
    let mut saved = None;
    run("EXA_PIPE_RUN", "pipe", |d, restart, _| {
        teleport(&mut d.game, [-22., 81., 13.5], |g| {
            g.frame()
                .world
                .terrain
                .equipment
                .values()
                .any(|v| v.kind == Kind::PipeRack)
        });
        if !restart {
            construct(d);
        }
        inspect(
            d,
            Kind::Pump,
            PUMP,
            [-18.5, 81., 13.5],
            [-18.5, 81.5, 16.5],
            |g| find(g, PUMP).reading.is_some(),
        );
        if !restart {
            wait(&mut d.game, |g| {
                find(g, PUMP)
                    .reading
                    .as_ref()
                    .is_some_and(|r| r.flow_m3_s > 0. && r.status == "flowing")
            });
            d.idle();
            visible(d, "输送中");
            submit(d, "停止泵", model::Change::Pump(false));
            saved = Some(pipes(&d.game));
        } else {
            assert_eq!(pipes(&d.game), *saved.as_ref().unwrap());
            assert!(!d.game.industry().unwrap().route.active);
        }
        assert!(!find(&d.game, PUMP).enabled);
        close(d);
        [PUMP, LEFT, RIGHT].map(|origin| find(&d.game, origin).revision)
    });
}
