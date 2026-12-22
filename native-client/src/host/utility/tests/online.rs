use super::super::{Action, Controls, UtilityInventory::*, UtilityStatus};
use crate::{
    controller::{Effects, Ui},
    input::{Button, Capture, Edge, Event, Key, Mode, Panel},
    inventory::{Click, Slot},
    settings::Startup,
    Command, CommandError, Controller, Flow,
};
use exa_protocol::{Equipment, GameMode, UtilityAction};
use exa_simulation::EYE_HEIGHT;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

mod fixture;

fn wait(g: &mut Controller, ready: impl Fn(&mut Controller) -> bool) {
    let until = Instant::now() + Duration::from_secs(75);
    loop {
        let _ = g.tick(0.);
        if ready(g) {
            return;
        }
        let f = g.frame();
        assert!(
            Instant::now() < until
                && !f.local_error
                && !matches!(f.flow, Flow::Home | Flow::Exited),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn device(g: &Controller, id: u64) -> &Equipment {
    &g.frame().world.terrain.equipment[&id]
}

fn inspect(g: &mut Controller, id: u64) {
    let _ = g.set_ui(Ui::default());
    assert_eq!(click(g, Button::Left), Effects::default());
    assert_eq!(g.capture(), Capture::Captured);
    let pos = if id == 4 {
        [33., 111.5, 31.]
    } else {
        [28.5 + id as f32, 110.5, 30.5]
    };
    aim(g, pos);
    let intent = key(g, Key::E).intent.unwrap();
    let _ = g.open_inspection(&intent).unwrap();
    assert_eq!(g.capture(), Capture::Free);
    assert_eq!(g.utility_panel().unwrap().target.id, id);
}

fn controls(g: &mut Controller) -> Controls<'_> {
    g.utility_panel().unwrap().controls.unwrap()
}

fn send(g: &mut Controller, action: Action, request_id: u64) {
    let id = g.inspection_target().unwrap().id;
    g.apply_utility(action).unwrap();
    assert_eq!(
        g.utility_status(),
        &UtilityStatus::Pending { id, request_id }
    );
    assert!(g.utility_panel().unwrap().controls.is_none());
    assert!(g.apply_utility(action).is_err());
    wait(g, |g| {
        !matches!(g.utility_status(), UtilityStatus::Pending { .. })
    });
    let UtilityStatus::Finished(r) = g.utility_status() else {
        panic!("no matching receipt")
    };
    assert_eq!((r.id, r.request_id), (id, request_id));
    assert!(
        r.success && !r.message.is_empty(),
        "Expected success and a message for request #{request_id}"
    );
    eprintln!("Received request #{request_id} for device #{id}");
    // Device subscriptions and private receipts are independent. Turn to the tank immediately after generator startup to sample the initial balance.
    if request_id != 3 {
        let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
        let end = tick(g) + 7;
        wait(g, |g| tick(g) >= end);
    }
}

fn toggle(g: &mut Controller, n: u64) {
    let a = controls(g).toggle().unwrap();
    send(g, a, n);
}

fn review(g: &mut Controller) -> Action {
    let a = controls(g).review_loss().unwrap();
    g.apply_utility(a).unwrap();
    let p = g.utility_panel().unwrap();
    assert!(p.controls.is_none());
    let c = p.confirmation.unwrap();
    let confirm = c.confirm;
    eprintln!("awaiting confirmation {:?}", c.loss);
    if let UtilityAction::DrainWater {
        expected_moles,
        expected_internal_energy_j,
    } = c.loss
    {
        assert_eq!(expected_moles, device(g, 4).contents[0].moles);
        assert_eq!(expected_internal_energy_j, device(g, 4).internal_energy_j);
    }
    confirm
}

fn water(g: &Controller, liters: f64) {
    let d = device(g, 4);
    assert_eq!(d.contents.len(), 1);
    assert_eq!(d.contents[0].material, "icheme:water");
    assert!((d.contents[0].moles * 0.01801528 - liters).abs() < 1e-10);
    assert!((d.internal_energy_j - liters * 83600.).abs() < 1e-6);
    eprintln!(
        "raw water {liters} L, internal energy {} J, fuel {:?}, product {:?}",
        d.internal_energy_j,
        device(g, 1).utility,
        device(g, 3).utility
    );
}

fn load(g: &mut Controller) {
    inspect(g, 2);
    let p = g.utility_panel().unwrap();
    assert!(
        p.controls.is_none() && p.hints.unwrap().power.contains("发电机"),
        "Unexpected controls or missing generator hint"
    );
    inspect(g, 1);
    let c = controls(g);
    let fuels = c.fuels();
    assert_eq!(fuels.len(), 2);
    assert_eq!(
        (fuels[0].slot, fuels[0].entry.quantity, fuels[1].slot),
        (0, 2, 11)
    );
    assert!(fuels[0].summary.contains("240000000") && fuels[1].summary.contains("960000000"));
    let old = c.load(0).unwrap();
    let mut expected = g.frame().world.inventory.clone();
    let _ = g.set_ui(Ui {
        panel: Panel::Inventory,
        ..Default::default()
    });
    for (slot, button) in [(0, Click::Right), (35, Click::Left)] {
        let action = g
            .inventory()
            .unwrap()
            .click(Slot::Player(slot), button)
            .unwrap();
        assert_eq!(
            g.dispatch(g.frame().scope, Command::Inventory(action))
                .dispatch,
            Some(Ok(()))
        );
    }
    expected.slots[0].as_mut().unwrap().quantity = 1;
    expected.slots[35] = expected.slots[0].clone();
    expected.revision += 1;
    wait(g, |g| g.frame().world.inventory == expected);
    inspect(g, 1);
    assert!(g.apply_utility(old).is_err());
    assert_eq!(g.utility_status(), &UtilityStatus::Idle);
    let a = controls(g).load(35).unwrap();
    send(g, a, 1);
    expected.slots[35] = None;
    expected.revision += 1;
    wait(g, |g| {
        g.frame().world.inventory == expected && device(g, 1).utility == Some(Fuel(240_000_000))
    });
    let old = review(g);
    let cancel = g.utility_panel().unwrap().confirmation.unwrap().cancel;
    g.apply_utility(cancel).unwrap();
    assert!(g.apply_utility(old).is_err());
}
fn key(g: &mut Controller, k: Key) -> Effects<'static> {
    let event = |edge| Event::Key {
        physical: k,
        logical: k,
        edge,
        modifiers: Default::default(),
    };
    let out = g.event(event(Edge::Press), false);
    let _ = g.event(event(Edge::Release), false);
    out
}

fn click(g: &mut Controller, b: Button) -> Effects<'static> {
    let out = g.event(Event::Button(b, Edge::Press), false);
    let _ = g.event(Event::Button(b, Edge::Release), false);
    out
}

fn aim(g: &mut Controller, pos: [f32; 3]) {
    let mut eye = g.frame().world.body.position;
    eye[1] += EYE_HEIGHT;
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| pos[i] - eye[i]);
    let view = g.camera().unwrap().view;
    let dx = f64::from(x.atan2(-z) - view.yaw) / 0.0025;
    let dy = f64::from(view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    let _ = g.event(Event::Motion { dx, dy }, false);
}

fn drinks(g: &Controller) -> u32 {
    g.frame()
        .world
        .inventory
        .iter()
        .filter(|i| i.item_id == "exa:drinking_water")
        .map(|i| i.quantity)
        .sum()
}

fn produce(g: &mut Controller) {
    inspect(g, 3);
    toggle(g, 2);
    wait(g, |g| {
        g.utility_panel()
            .unwrap()
            .hints
            .unwrap()
            .server_status
            .as_deref()
            .is_some_and(|s| s.contains("供电不足"))
    });
    assert!(device(g, 3).enabled && !device(g, 1).enabled);
    assert_eq!(device(g, 3).utility, Some(DrinkingWater(0)));
    assert_eq!(device(g, 1).utility, Some(Fuel(240_000_000)));
    water(g, 3.25);
    let bag = g.frame().world.inventory.clone();
    let too_many = controls(g).collect(64).unwrap();
    assert_eq!(g.apply_utility(too_many), Err(CommandError::Unavailable));
    assert!(
        g.utility_panel()
            .unwrap()
            .error
            .unwrap()
            .contains("饮用水不足"),
        "Missing drinking water shortage"
    );
    assert_eq!(g.frame().world.inventory, bag);
    assert_eq!(device(g, 3).utility, Some(DrinkingWater(0)));
    inspect(g, 1);
    toggle(g, 3);
    wait(g, |g| device(g, 1).enabled);
    assert!(controls(g).review_loss().is_none());
    inspect(g, 4);
    let before = device(g, 4).contents[0].moles;
    let old = review(g);
    wait(g, |g| g.utility_panel().unwrap().confirmation.is_none());
    assert!(device(g, 4).contents[0].moles < before);
    assert!(g.apply_utility(old).is_err());
    inspect(g, 3);
    wait(g, |g| {
        g.utility_panel()
            .unwrap()
            .hints
            .unwrap()
            .server_status
            .as_deref()
            == Some("净水中")
    });
    wait(g, |g| {
        matches!(device(g, 3).utility, Some(DrinkingWater(3..=5)))
    });
    // Retain the original button. Normal claims use preflight at click time.
    let batch = controls(g).collect(3).unwrap();
    wait(g, |g| {
        device(g, 3).utility == Some(DrinkingWater(6))
            && device(g, 1).utility == Some(Fuel(238_200_000))
    });
    water(g, 0.25);
    assert_eq!(g.frame().world.inventory, bag);
    assert_eq!(drinks(g), 0);
    send(g, batch, 4);
    wait(g, |g| {
        drinks(g) == 3 && device(g, 3).utility == Some(DrinkingWater(3))
    });
    assert_eq!(g.frame().world.inventory.revision, bag.revision + 1);
    toggle(g, 5);
    inspect(g, 1);
    toggle(g, 6);
    assert!(!device(g, 1).enabled && !device(g, 3).enabled);
    assert_eq!(device(g, 1).utility, Some(Fuel(238_200_000)));
    let discard = review(g);
    send(g, discard, 7);
    wait(g, |g| device(g, 1).utility == Some(Fuel(0)));
}

fn drain(g: &mut Controller) {
    inspect(g, 4);
    let closed = review(g);
    let _ = g.set_ui(Ui::default());
    assert!(g.apply_utility(closed).is_err());
    inspect(g, 4);
    let start = Instant::now();
    let expired = review(g);
    assert!(g.apply_utility(closed).is_err());
    assert!(g.utility_panel().unwrap().confirmation.is_some());
    wait(g, |g| g.utility_panel().unwrap().confirmation.is_none());
    let elapsed = start.elapsed();
    eprintln!("drain confirmation expired at {elapsed:?}");
    assert!(elapsed >= Duration::from_secs(60));
    assert!(
        g.utility_panel().unwrap().error.unwrap().contains("过期"),
        "Missing ticket expiry"
    );
    assert!(g.apply_utility(expired).is_err());
    assert!(matches!(g.utility_status(),UtilityStatus::Finished(r) if r.request_id==7 && r.id==1));
    water(g, 0.25);
    let valid = review(g);
    send(g, valid, 8);
    wait(g, |g| device(g, 4).contents.is_empty());
}

fn settled(g: &Controller) {
    assert!(!device(g, 1).enabled && !device(g, 3).enabled);
    assert_eq!(device(g, 1).utility, Some(Fuel(0)));
    assert_eq!(device(g, 3).utility, Some(DrinkingWater(3)));
    assert_eq!(drinks(g), 3);
    assert!(device(g, 4).contents.is_empty());
    assert_eq!(device(g, 4).internal_energy_j, 0.);
    let slots = &g.frame().world.inventory.slots;
    assert_eq!(slots[0].as_ref().unwrap().quantity, 1);
    assert_eq!(slots[11].as_ref().unwrap().quantity, 2);
}

#[test]
#[ignore = "single-use survival fixture, live local session and 60-second confirmation expiry"]
fn survival_utility_tickets() {
    let fixture = fixture::Fixture::claim();
    let mut g = fixture.login();
    load(&mut g);
    produce(&mut g);
    let bag = g.frame().world.inventory.clone();
    drain(&mut g);
    settled(&g);
    assert_eq!(g.frame().world.inventory, bag);
    fixture.shutdown(g);
    let g = fixture.login();
    settled(&g);
    assert_eq!(g.frame().world.inventory.slots, bag.slots);
    fixture.shutdown(g);
}
