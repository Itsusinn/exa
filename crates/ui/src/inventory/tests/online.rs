//! Run exclusively on IPv4 TLS QUIC loopback. Route clicks and drags through egui.
mod aid;
mod pages;
mod scales;
mod target;

use super::*;
use exa_client_runtime::input::{Button, Direction};
use exa_protocol::{BANDAGE, CHEST, CROWBAR, DRINK};
use std::{
    thread,
    time::{Duration, Instant},
};
use PointerButton::{Primary, Secondary};
use Slot::{Chest as Stored, Player};

impl Driver {
    fn wait(&mut self, ready: impl Fn(&Frame<'_>) -> bool) {
        let until = Instant::now() + Duration::from_secs(45);
        loop {
            let _ = self.game.tick(0.);
            let f = self.game.frame();
            if ready(&f) {
                return;
            }
            assert!(
                Instant::now() < until
                    && !matches!(f.flow, Flow::Home | Flow::Exited)
                    && !f.world.dead(),
                "Session wait failed: {f:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn aim_chest(&mut self) -> [i32; 3] {
        for edge in [Edge::Press, Edge::Release] {
            let _ = self
                .game
                .event(input::Event::Button(Button::Left, edge), false);
        }
        let m = self.game.frame().world;
        let [x, y, z] = m.body.position.map(|n| n.floor() as i32);
        let target = (x - 3..=x + 3)
            .flat_map(|i| {
                (z - 3..=z + 3).flat_map(move |j| (y - 1..=y + 1).map(move |k| [i, k, j]))
            })
            .find(|&p| m.terrain.get(p) == CHEST)
            .expect("spawn area chest");
        self.aim_at(target);
        target
    }

    fn aim_at(&mut self, target: [i32; 3]) {
        let camera = self.game.camera().unwrap();
        let [dx, dy, dz]: [f32; 3] =
            std::array::from_fn(|i| target[i] as f32 + 0.5 - camera.eye[i]);
        let _ = self.game.event(
            input::Event::Motion {
                dx: f64::from(dx.atan2(-dz) - camera.view.yaw) / 0.0025,
                dy: f64::from(camera.view.pitch - dy.atan2(dx.hypot(dz))) / 0.0025,
            },
            false,
        );
    }

    fn open_chest(&mut self) -> [i32; 3] {
        let target = self.aim_chest();
        self.key(Key::E);
        assert_eq!(self.panel, Panel::RequestingChest);
        self.wait(|f| {
            f.world
                .container
                .as_ref()
                .is_some_and(|c| c.position == target)
        });
        self.idle();
        self.idle();
        assert_eq!(self.panel, Panel::Chest);
        target
    }

    fn choose(&mut self, control: Control, button: PointerButton) {
        let out = self.click(control, button);
        assert!(out.cue.is_some() && out.consumed);
        self.apply(out);
        self.idle();
    }
}

#[test]
#[ignore = "requires exclusive IPv4 loopback and a new EXA_HOST_TEST_DIR under this tree's target"]
fn survival_pointer_transfer_and_publication() {
    let mut d = Driver::new(true);
    d.wait(|f| f.world.ready && f.world.body.grounded);
    let tool = d.game.frame().world.inventory.slots[0].clone().unwrap();
    assert_eq!(tool.item_id, CROWBAR);
    assert!(tool.instance.is_some());
    d.pixels = [720, 520];
    d.scale = 1.5;
    d.key(Key::Tab);
    d.key(Key::Arrow(Direction::Right));
    assert_eq!(d.game.inventory().unwrap().cursor(), Some(Player(0)));
    d.key(Key::Arrow(Direction::Left));
    d.idle();
    let last = d.center(Control::Cell(Player(8)));
    assert!(last.x < 480. && last.y < 520. / 1.5);
    d.key(Key::Arrow(Direction::Right));
    d.key(Key::Enter);
    assert_eq!(
        d.game.inventory().unwrap().held().unwrap().source(),
        Player(0)
    );
    d.key(Key::Escape);
    d.pixels = [1400, 1040];
    d.scale = 1.;
    d.idle();
    d.key(Key::Space);
    assert!(d.game.inventory().unwrap().held().is_some());
    d.key(Key::Escape);
    assert_eq!(d.panel, Panel::Inventory);
    assert!(d.game.inventory().unwrap().held().is_none());
    let bandage = d
        .game
        .inventory()
        .unwrap()
        .body()
        .unwrap()
        .first_bandage
        .unwrap();
    d.choose(Control::Cell(Player(bandage)), Secondary);
    assert_eq!(d.game.inventory().unwrap().held().unwrap().quantity(), 1);
    d.choose(Control::Cell(Player(35)), Primary);
    d.wait(|f| {
        [bandage, 35].iter().all(|&i| {
            f.world.inventory.slots[usize::from(i)]
                .as_ref()
                .is_some_and(|s| s.item_id == BANDAGE && s.quantity == 1)
        })
    });
    d.idle();
    d.choose(Control::Cell(Player(35)), Primary);
    d.choose(Control::Cell(Player(bandage)), Secondary);
    d.wait(|f| {
        f.world.inventory.slots[35].is_none()
            && f.world.inventory.slots[usize::from(bandage)]
                .as_ref()
                .is_some_and(|s| s.item_id == BANDAGE && s.quantity == 2)
    });
    eprintln!("right-click split, left-click place, right-click one, bandages 2 to 1+1 to 2");
    d.idle();
    d.choose(Control::Page(Panel::Body), Primary);
    d.choose(Control::Part(BodyPart::LeftArm), Primary);
    assert_eq!(
        d.game.inventory().unwrap().body().unwrap().selected,
        BodyPart::LeftArm
    );
    d.key(Key::Arrow(Direction::Down));
    assert_eq!(
        d.game.inventory().unwrap().body().unwrap().selected,
        BodyPart::LeftLeg
    );
    assert_eq!(d.tap(Key::Enter).error, Some(CommandError::Unavailable));
    d.key(Key::B);
    d.wait(|f| f.world.survival.as_ref().unwrap().needs.water < 10_000);
    d.idle();
    let slot = d.game.inventory().unwrap().stack(Player(2)).unwrap();
    assert_eq!(slot.entry.item_id, DRINK);
    let bottles = slot.entry.quantity;
    d.choose(Control::Cell(Player(2)), Primary);
    d.choose(Control::Use(2), Primary);
    assert!(d.game.inventory().unwrap().provision_pending());
    let duplicate = d.click(Control::Use(2), Primary);
    assert!(duplicate.request.is_none() && duplicate.cue.is_none());
    d.wait(|f| {
        let needs = &f.world.survival.as_ref().unwrap().needs;
        needs.request_id == 1
            && !needs.feedback.is_empty()
            && f.world.inventory.slots[2]
                .as_ref()
                .is_some_and(|s| s.quantity == bottles - 1)
    });
    eprintln!(
        "Selected slot drinking receipt #1, revision {}",
        d.game.frame().world.inventory.revision
    );
    d.idle();
    d.key(Key::Escape);

    let position = d.open_chest();
    for slot in (0..24).map(Stored).chain((0..36).map(Player)) {
        let _ = d.center(Control::Cell(slot));
    }
    let before = d.game.frame().world.inventory.revision;
    let chest = d.game.inventory().unwrap().container().unwrap().revision;
    d.modifiers.shift = true;
    d.choose(Control::Cell(Player(0)), Primary);
    d.modifiers.shift = false;
    // Hold the previous slot after submission until publication invalidates the press.
    let source = d.center(Control::Cell(Player(0)));
    let _ = d.pointer(source, Primary, true);
    assert!(d.state.press.as_ref().is_some_and(|p| p.drag.is_some()));
    d.wait(|f| {
        let inv = &f.world.inventory;
        inv.revision > before
            && inv.slots[0].is_none()
            && f.world.container.as_ref().is_some_and(|c| {
                c.position == position && c.revision > chest && c.items.first() == Some(&tool)
            })
    });
    let target = d.center(Control::Cell(Player(12)));
    let _ = d.send(vec![Event::PointerMoved(target)]);
    let stale = d.pointer(target, Primary, false);
    assert!(stale.request.is_none() && d.game.inventory().unwrap().held().is_none());
    let stored = d.game.inventory().unwrap().container().unwrap().revision;
    let after = d.game.frame().world.inventory.revision;
    eprintln!("stored crowbar in chest {position:?}, inventory {before} to {after}, chest {chest} to {stored}");
    d.idle();
    d.choose(Control::Cell(Stored(0)), Secondary);
    assert_eq!(d.game.inventory().unwrap().held().unwrap().quantity(), 1);
    d.key(Key::Escape);
    let source = d.center(Control::Cell(Stored(0)));
    let target = d.center(Control::Cell(Player(12)));
    let _ = d.pointer(source, Primary, true);
    let _ = d.send(vec![Event::PointerMoved(target)]);
    let take = d.pointer(target, Primary, false);
    assert!(take.request.is_some());
    d.apply(take);
    d.wait(|f| {
        let inv = &f.world.inventory;
        inv.revision > after
            && inv.slots[12].as_ref() == Some(&tool)
            && f.world.container.as_ref().is_some_and(|c| {
                c.position == position && c.revision > stored && c.items.is_empty()
            })
    });
    eprintln!(
        "dragged into slot 13 with original UUID and durability, inventory {}, chest {}",
        d.game.frame().world.inventory.revision,
        d.game.inventory().unwrap().container().unwrap().revision
    );
    d.idle();
    let old = d.click(Control::Cell(Player(12)), Primary).request.unwrap();
    let _ = d.game.focus(false);
    let _ = d.game.focus(true);
    assert_eq!(
        old.dispatch(&mut d.state, &mut d.game).dispatch,
        Some(Err(CommandError::Stale))
    );
    d.idle();
    assert_eq!(d.panel, Panel::None);
    d.key(Key::Tab);
    d.key(Key::B);
    d.choose(Control::Claim, Primary);
    assert!(d.game.inventory().unwrap().provision_pending());
    assert!(d.click(Control::Claim, Primary).request.is_none());
    d.wait(|f| f.world.survival.as_ref().unwrap().needs.claim_in > 0);
    d.idle();
    assert!(!d.game.inventory().unwrap().provision_pending());
    let cooling = d.click(Control::Claim, Primary);
    assert!(cooling.request.is_none() && cooling.cue.is_none());
    let _ = d.game.request_exit();
    d.wait(|f| f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending);
}
