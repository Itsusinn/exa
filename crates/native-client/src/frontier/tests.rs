use super::*;
use exa_client::session::{Model, VehicleEffect};
use exa_protocol::{
    community::{Holder, Notice, Panel as Quote, Phase, Receipt, Resident, Supplies, Tracking},
    frontier::{private::PrivateSnapshot, PublicScene},
    vehicle::{
        VehicleAction as Car, VehicleCargo, VehicleOperation as Op, VehiclePart, VehicleResult,
        VehicleSlot, VehicleSnapshot,
    },
    InventoryEntry,
};
use fixture::{car, Scene, NPC, SOURCE};

mod fixture;
mod online;
mod streams;

fn stack(id: &str) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity: 3,
        instance: None,
    }
}

fn find(panel: &Panel, matches: impl Fn(Action) -> bool) -> Ticket {
    panel
        .actions
        .iter()
        .chain(&panel.pages)
        .find(|b| matches(b.action()))
        .unwrap()
        .ticket
}

fn stale(ui: &mut Frontier, scene: &Scene, ticket: Ticket) {
    assert!(matches!(
        ui.resolve(&scene.frame(), ticket),
        Err(CommandError::Stale)
    ));
}

fn open(ui: &mut Frontier, scene: &Scene, tab: Tab) {
    let ticket = find(&ui.panel(&scene.frame()).unwrap(), |a| {
        a == Action::Open(tab)
    });
    assert!(ui.resolve(&scene.frame(), ticket).unwrap().is_none());
    stale(ui, scene, ticket);
}

#[test]
fn gaze_and_placement_pin_target_rotation_inventory_and_scope() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    s.rotation[1] = -(exa_simulation::EYE_HEIGHT / 3.).atan();
    s.world.inventory.slots[35] = Some(InventoryEntry {
        quantity: 1,
        ..stack(VehiclePart::Frame.item_id())
    });
    let _ = s.publish();
    let panel = ui.panel(&s.frame()).unwrap();
    assert_eq!(panel.subject, Subject::Placement([5, 3, 6]));
    let place = panel.actions[0].ticket;
    assert!(matches!(
        place.action,
        Action::Vehicle(Car::PlaceFrame { source: 35, .. })
    ));
    s.world.inventory.revision += 1;
    stale(&mut ui, &s, place);

    s.rotation[1] = -0.25;
    let mut row = car();
    for i in 0..5 {
        s.state.scene = PublicScene::new(vec![row], vec![]).unwrap();
        let _ = s.publish();
        assert_eq!(hint(&s.frame()), Some(Target::Vehicle(row.target)));
        let inspect = ui.panel(&s.frame()).unwrap().actions[0].ticket;
        assert_eq!(
            inspect.action,
            Action::Vehicle(Car::Inspect { id: row.target.id })
        );
        match i {
            0 => row.target.id += 1,
            1 => row.target.revision += 1,
            2 => s.scope = Scope::default(),
            3 => s.rotation[1] -= 0.01,
            _ => ui.close(),
        }
        s.state.scene = PublicScene::new(vec![row], vec![]).unwrap();
        let _ = s.publish();
        stale(&mut ui, &s, inspect);
    }
}

#[test]
fn restored_private_access_between_draws_cannot_revive_discard() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    s.garage(car());
    open(&mut ui, &s, Tab::Service);
    let discard = Car::Operate {
        target: car().target,
        inventory_revision: s.world.inventory.revision,
        operation: Op::DiscardFuel {
            expected_millijoules: car().fuel_millijoules,
        },
    };
    open(&mut ui, &s, Tab::Confirm(discard));
    let old = find(&ui.panel(&s.frame()).unwrap(), |a| {
        a == Action::Vehicle(discard)
    });

    // Only authoritative frames and observe run between draws. The UI never cancels or changes pages here.
    s.private().selection = None;
    let _ = s.publish();
    ui.update(&s.frame(), FrontierEvents::default());
    s.garage(car());
    ui.update(&s.frame(), FrontierEvents::default());
    assert_eq!(ui.panel(&s.frame()).unwrap().tab, Tab::Home);
    open(&mut ui, &s, Tab::Service);
    open(&mut ui, &s, Tab::Confirm(discard));
    stale(&mut ui, &s, old);
    let fresh = find(&ui.panel(&s.frame()).unwrap(), |a| {
        a == Action::Vehicle(discard)
    });
    assert_ne!(fresh, old);
    assert!(matches!(
        ui.resolve(&s.frame(), fresh),
        Ok(Some((_, Command::Vehicle(_, _))))
    ));
}

#[test]
fn scope_change_closes_confirmation_after_both_groups_expire_between_draws() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    s.garage(car());
    open(&mut ui, &s, Tab::Service);
    let service = ui.panel(&s.frame()).unwrap();
    let confirm = find(&service, |a| matches!(a, Action::Open(Tab::Confirm(_))));
    assert!(ui.resolve(&s.frame(), confirm).unwrap().is_none());
    let panel = ui.panel(&s.frame()).unwrap();
    let discard = find(&panel, |a| matches!(a, Action::Vehicle(_)));
    let first = find(&panel, |a| matches!(a, Action::First(_)));

    let original = s.rotation;
    s.rotation[0] += 0.1;
    ui.update(&s.frame(), FrontierEvents::default());
    s.rotation = original;
    ui.update(&s.frame(), FrontierEvents::default());
    stale(&mut ui, &s, discard);
    stale(&mut ui, &s, first);
    s.scope = Scope::default();
    ui.update(&s.frame(), FrontierEvents::default());
    assert_eq!(ui.panel(&s.frame()).unwrap().tab, Tab::Home);
}

#[test]
fn discard_never_rebinds_fuel_target_or_bag_even_between_confirm_and_press() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    for change in 0..5 {
        let mut row = car();
        s.garage(row);
        ui.close();
        open(&mut ui, &s, Tab::Service);
        let action = Car::Operate {
            target: row.target,
            inventory_revision: s.world.inventory.revision,
            operation: Op::DiscardFuel {
                expected_millijoules: 87,
            },
        };
        let service = ui.panel(&s.frame()).unwrap();
        assert!(!service
            .actions
            .iter()
            .any(|b| b.action() == Action::Vehicle(action)));
        open(&mut ui, &s, Tab::Confirm(action));
        let confirm = find(&ui.panel(&s.frame()).unwrap(), |a| {
            a == Action::Vehicle(action)
        });
        match change {
            0 => row.fuel_millijoules += 1,
            1 => row.target.id += 1,
            2 => row.target.revision += 1,
            3 => s.world.inventory.revision += 1,
            _ => {
                let Some((_, Command::Vehicle(SOURCE, click))) =
                    ui.resolve(&s.frame(), confirm).unwrap()
                else {
                    panic!()
                };
                assert_eq!(click.action, action);
                assert_eq!(click.rotation, s.rotation);
            }
        }
        s.garage(row);
        stale(&mut ui, &s, confirm);
        assert!(!matches!(
            ui.panel(&s.frame()).unwrap().tab,
            Tab::Confirm(_)
        ));
    }
}

#[test]
fn empty_ninth_slot_preserves_equal_stacks_and_withdrawals() {
    let mut s = Scene::new();
    let mut ui = Frontier::default();
    for slot in [0, 15] {
        s.world.inventory.slots[slot] = Some(stack("exa:plank"));
    }
    s.world.inventory.revision = 42;
    s.garage(car());
    open(&mut ui, &s, Tab::Cargo);
    let cargo = ui.panel(&s.frame()).unwrap();
    assert_eq!(cargo.actions.len(), 10);
    open(&mut ui, &s, Tab::Slot(8));
    let ops = |panel: Panel| {
        panel
            .actions
            .into_iter()
            .filter_map(|b| {
                if let Action::Vehicle(Car::Operate {
                    target,
                    inventory_revision: 42,
                    operation,
                }) = b.action()
                {
                    assert_eq!(target, car().target);
                    Some(operation)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ops(ui.panel(&s.frame()).unwrap()),
        [(0, 1), (0, 3), (15, 1), (15, 3)].map(|(from, quantity)| Op::Deposit {
            cargo_slot: 8,
            from,
            quantity
        })
    );
    let Some(Selection::Vehicle(cargo)) = &mut s.private().selection else {
        panic!()
    };
    cargo.slots.as_mut().unwrap()[8] = Some(stack("exa:stone"));
    let _ = s.publish();
    assert_eq!(
        ops(ui.panel(&s.frame()).unwrap()),
        [1, 3].map(|quantity| Op::Withdraw {
            cargo_slot: 8,
            target: None,
            quantity
        })
    );
}

#[test]
fn service_distinguishes_installs_repairs_removals_and_each_fuel_source() {
    let mut row = car();
    row.durability[0] = None;
    row.durability[1] = Some(85);
    let mut world = Model::default();
    for (i, item) in [
        VehicleSlot::FrontAxle.part().item_id(),
        "exa:craft/scrap",
        "exa:plank",
        "exa:pine_wood",
        "exa:coal_ore",
    ]
    .into_iter()
    .enumerate()
    {
        world.inventory.slots[i] = Some(stack(item));
    }
    let choices = |row: VehicleSnapshot| {
        let cargo = VehicleCargo {
            target: row.target,
            slots: None,
        };
        let mut group = Group::default();
        let mut buttons = Vec::new();
        let mut tab = Tab::Service;
        garage::panel(
            &world,
            &row,
            &cargo,
            &mut tab,
            &mut group.choices(Some(&mut buttons)),
        );
        buttons
            .into_iter()
            .filter_map(|button| match button.action() {
                Action::Vehicle(Car::Operate { operation, .. }) => Some(operation),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let ops = choices(row);
    assert!(ops.contains(&Op::Install {
        mount: VehicleSlot::FrontAxle,
        source: 0
    }));
    assert!(ops.contains(&Op::Repair {
        mount: VehicleSlot::RearAxle,
        source: 1
    }));
    assert!(ops.contains(&Op::Remove {
        mount: VehicleSlot::Engine
    }));
    for source in 2..=4 {
        assert!(ops.contains(&Op::LoadFuel { source }));
    }
    row.durability = [None; 5];
    row.fuel_millijoules = 0;
    assert!(choices(row).contains(&Op::RecoverFrame));
}
