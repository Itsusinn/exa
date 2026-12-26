use super::{slots::Move, *};
use crate::input::{Command as Key, Direction};
use exa_protocol::{
    DressingView, Equipment, EquipmentKind, ItemInstance, RestView, BANDAGE, CHEST, CROWBAR, GRASS,
    RATION, WATER,
};
use Slot::{Chest as BoxSlot, Player};

const POS: Position = [-5, 3, 7];

fn stack(id: &str, n: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity: n,
        instance: None,
    }
}

fn host() -> Host {
    let mut h = Host::default();
    let m = &mut h.session.model;
    m.survival = Some(Box::new(exa_snapshot_fixtures::survival(1)));
    m.inventory.revision = 17;
    m.inventory.slots[5] = Some(stack(RATION, 5));
    m.inventory.slots[35] = Some(stack(BANDAGE, 2));
    h
}

fn storage() -> Host {
    let mut h = host();
    h.inventory.access = Access::Open(POS);
    h.session.model.container = Some(ContainerSnapshot {
        position: POS,
        revision: 23,
        items: vec![stack(RATION, 999)],
    });
    h
}

fn view(h: &Host) -> Inventory<'_> {
    h.items(View::default())
}

fn movement(h: &Host, slot: Slot, click: Click) -> Move {
    let v = view(h);
    let Operation::Move(source, target) = v.click(slot, click).unwrap().operation else {
        panic!()
    };
    v.movement(&source, target).unwrap()
}

#[test]
fn holes_drag_quantity_keyboard_and_quick_move() {
    let mut h = host();
    let v = view(&h);
    assert_eq!(v.player().len(), 36);
    assert!(v.player()[4].is_none());
    assert_eq!(v.player()[5].as_ref().unwrap().entry.quantity, 5);
    assert!(v.click(Player(36), Click::Left).is_none());
    assert!(v.click(Player(0), Click::Left).is_none());
    assert!(v.use_stack(0).is_none());
    assert_eq!(
        movement(&h, Player(5), Click::Quick),
        Move::Player(InventoryCommand::QuickMove {
            revision: 17,
            slot: 5
        })
    );
    let half = v.click(Player(5), Click::Right).unwrap();
    h.submit_inventory(half).unwrap();
    let focus = view(&h).navigate(Direction::Up);
    h.submit_inventory(focus).unwrap();
    h.refresh_inventory();
    let v = view(&h);
    assert_eq!(v.cursor(), Some(Player(27)));
    assert_eq!(v.held().unwrap().quantity(), 3);
    for (button, quantity) in [(Click::Left, 3), (Click::Right, 1)] {
        assert_eq!(
            movement(&h, Player(27), button),
            Move::Player(InventoryCommand::Move {
                revision: 17,
                from: 5,
                to: 27,
                quantity
            })
        );
    }
    let move_stack = v.click(Player(27), Click::Left).unwrap();
    assert_eq!(
        h.submit_inventory(move_stack.clone()),
        Err(CommandError::Unavailable)
    );
    assert_eq!(view(&h).click(Player(27), Click::Left), Some(move_stack));
    let cancel = view(&h).click(Player(5), Click::Left).unwrap();
    h.submit_inventory(cancel).unwrap();
    assert!(view(&h).held().is_none());
}

#[test]
fn storage_preserves_both_versions_and_never_retargets() {
    let mut h = storage();
    let v = view(&h);
    assert!(v.storage().unwrap()[23].is_none());
    assert_eq!(v.stack(BoxSlot(0)).unwrap().entry.quantity, 999);
    let transfer = |slot, target, quantity, deposit| {
        Move::Chest(ContainerCommand::Transfer {
            position: POS,
            revision: 23,
            inventory_revision: 17,
            slot,
            target,
            quantity,
            deposit,
        })
    };
    assert_eq!(
        movement(&h, BoxSlot(0), Click::Quick),
        transfer(0, None, 64, false)
    );
    assert_eq!(
        movement(&h, Player(5), Click::Quick),
        transfer(5, None, 5, true)
    );
    let half = v.click(BoxSlot(0), Click::Right).unwrap();
    h.submit_inventory(half).unwrap();
    assert_eq!(
        movement(&h, Player(10), Click::Left),
        transfer(0, Some(10), 32, false)
    );
    assert_eq!(
        movement(&h, Player(35), Click::Right),
        transfer(0, Some(35), 1, false)
    );
    let automatic = view(&h).transfer_held().unwrap();
    let drag = automatic.transfer().unwrap();
    assert_eq!(
        view(&h).movement(drag, None),
        Ok(transfer(0, None, 32, false))
    );
    // A rejected send must leave the same transfer available for retry.
    assert!(matches!(
        h.submit_inventory(automatic.clone()),
        Err(CommandError::NotSent(_))
    ));
    assert_eq!(view(&h).transfer_held().as_ref(), Some(&automatic));
    assert!(h.session.model.container_error.is_empty());
    let old = view(&h).click(Player(9), Click::Left).unwrap();
    h.session.model.container.as_mut().unwrap().revision += 1;
    assert_eq!(h.submit_inventory(old), Err(CommandError::Stale));
    assert_eq!(h.submit_inventory(automatic), Err(CommandError::Stale));
    assert!(view(&h).transfer_held().is_none());
    h.refresh_inventory();
    assert!(view(&h).held().is_none());
    let drag = view(&h).drag(BoxSlot(0)).unwrap();
    h.session.model.inventory.revision += 1;
    assert!(view(&h).drop_on(drag, Player(5)).is_none());
    let old = view(&h).click(BoxSlot(0), Click::Quick).unwrap();
    h.session.model.container.as_mut().unwrap().position = [0; 3];
    assert_eq!(h.submit_inventory(old), Err(CommandError::Stale));
    h.refresh_inventory();
    assert!(view(&h).chest().is_none());
    assert!(view(&h).storage().is_none());
}

#[test]
fn open_waits_for_new_matching_snapshot_and_expires_by_wall_clock() {
    let since = Instant::now();
    let mut a = Access::Waiting {
        position: POS,
        since,
        tick: Some(8),
    };
    assert!(a.update(Some(POS), Some(8), since));
    assert!(a.update(Some([1; 3]), Some(9), since));
    assert_eq!(a.chest(), Some(Chest::Waiting(POS)));
    let deadline = since + Duration::from_secs(3);
    assert!(!a.update(None, Some(10), deadline + Duration::from_millis(1)));
    assert!(a.update(Some(POS), Some(10), deadline));
    assert_eq!(a.chest(), Some(Chest::Open(POS)));
    assert!(a.update(Some(POS), Some(11), deadline + Duration::from_secs(30)));
    assert!(!a.update(None, Some(12), deadline));
}

#[test]
fn releasing_the_preview_cannot_cancel_interactive_access() {
    let mut h = storage();
    h.cancel_preview();
    assert_eq!(view(&h).chest(), Some(Chest::Open(POS)));
    assert!(view(&h).container().is_some());
    h.close_container();
    assert!(view(&h).chest().is_none() && h.session.model.container.is_none());
}

#[test]
fn full_portions_cannot_be_submitted_from_an_old_button() {
    let mut h = host();
    h.session.load_demo();
    h.session.model.survival = host().session.model.survival;
    h.session.model.inventory.slots[5] = Some(stack(RATION, 1));
    h.session.model.survival.as_mut().unwrap().needs.food = 9999;
    let old = view(&h).use_stack(5).unwrap();
    h.session.model.survival.as_mut().unwrap().needs.food = 10000;
    assert!(view(&h).use_stack(5).is_none());
    assert_eq!(h.submit_inventory(old), Err(CommandError::Stale));
}

#[test]
fn identity_life_scope_and_same_revision_item_substitution_invalidate_clicks() {
    let mut h = host();
    let m = &mut h.session.model;
    let mut tool = stack(CROWBAR, 1);
    tool.instance = Some(ItemInstance {
        uuid: [7; 16],
        durability: 6,
    });
    m.inventory.slots[0] = Some(tool);
    let v = view(&h);
    let drag = v.drag(Player(0)).unwrap();
    let claim = v.claim().unwrap();
    let use_item = v.use_stack(5).unwrap();
    let entry = h.session.model.inventory.slots[0].as_mut().unwrap();
    entry.instance.as_mut().unwrap().uuid = [9; 16];
    assert!(view(&h).drop_on(drag, Player(4)).is_none());
    h.session.model.inventory.slots[5] = Some(stack(BANDAGE, 5));
    assert_eq!(h.submit_inventory(use_item), Err(CommandError::Stale));
    h.session.model.survival.as_mut().unwrap().life.generation += 1;
    assert_eq!(h.submit_inventory(claim), Err(CommandError::Stale));
    let claim = view(&h).claim().unwrap();
    h.session.model.player_id += 1;
    assert_eq!(h.submit_inventory(claim), Err(CommandError::Stale));
    let claim = view(&h).claim().unwrap();
    h.release_controls();
    assert_eq!(h.submit_inventory(claim), Err(CommandError::Stale));
    assert!(h.inventory(View::default()).is_none());
}

#[test]
fn death_successor_and_world_change_end_container_access() {
    for change in 0..3 {
        let mut h = storage();
        h.session.model.ready = true;
        let select = view(&h).click(BoxSlot(0), Click::Left).unwrap();
        h.submit_inventory(select).unwrap();
        let before = h.boundary();
        let drag = view(&h).held().unwrap().clone();
        let close = view(&h).close().unwrap();
        let life = &mut h.session.model.survival.as_mut().unwrap().life;
        match change {
            0 => life.died_at = Some(Default::default()),
            1 => life.generation += 1,
            _ => h.session.generation += 1,
        }
        h.advance(before, false, 0., None);
        assert!(view(&h).chest().is_none() && view(&h).held().is_none());
        assert!(view(&h).drop_on(drag, Player(3)).is_none());
        assert_eq!(h.submit_inventory(close), Err(CommandError::Stale));
    }
}

#[test]
fn body_wraps_and_cancels_only_the_displayed_action() {
    let mut h = host();
    assert!(view(&h).treat().is_none());
    let action = view(&h).navigate_part(Direction::Up);
    h.submit_inventory(action).unwrap();
    let action = view(&h).navigate_part(Direction::Right);
    h.submit_inventory(action).unwrap();
    h.session.model.survival.as_mut().unwrap().needs.wounds[5].bleeding = 2;
    let v = view(&h);
    assert_eq!(v.body().unwrap().bandages, 2);
    assert!(v.bandage(BodyPart::RightLeg, 5).is_none());
    assert_eq!(
        v.treat().unwrap().operation,
        Operation::Needs(NeedsAction::Bandage {
            part: BodyPart::RightLeg,
            slot: 35,
            item_id: BANDAGE.into(),
        })
    );
    let dressing = DressingView {
        action_id: 44,
        part: BodyPart::RightLeg,
        remaining: 15,
    };
    h.session.model.survival.as_mut().unwrap().needs.dressing = Some(dressing);
    let cancel = view(&h).treat().unwrap();
    assert_eq!(
        cancel.operation,
        Operation::Needs(NeedsAction::CancelBandage { action_id: 44 })
    );
    h.session.model.survival.as_mut().unwrap().needs.dressing = Some(DressingView {
        action_id: 45,
        ..dressing
    });
    assert_eq!(h.submit_inventory(cancel), Err(CommandError::Stale));
    let n = &mut h.session.model.survival.as_mut().unwrap().needs;
    n.dressing = None;
    n.rest = Some(RestView {
        action_id: 50,
        remaining_seconds: 10,
        healing_blocked: true,
        heal_in: 0,
    });
    assert!(view(&h).treat().is_none());
    let cancel = view(&h).rest().unwrap();
    assert_eq!(
        cancel.operation,
        Operation::Needs(NeedsAction::CancelRest { action_id: 50 })
    );
    h.session.model.survival.as_mut().unwrap().needs.rest = None;
    assert_eq!(h.submit_inventory(cancel), Err(CommandError::Stale));
}

#[test]
fn production_rays_preserve_gather_and_device_priority() {
    let mut h = host();
    let m = &mut h.session.model;
    m.ready = true;
    m.terrain = exa_simulation::grid::Grid::empty();
    m.body.position = [10.5, 1., 10.5];
    let p = [10, 2, 8];
    let aim = View { yaw: 0., pitch: 0. };
    m.terrain.set(p, WATER);
    assert_eq!(h.items(aim).gather_hint(), Some(Gather::Drink));
    let drink = h.items(aim).gather().unwrap();
    h.session.model.terrain.set(p, GRASS);
    assert_eq!(h.items(aim).gather_hint(), Some(Gather::Berries));
    assert_eq!(h.submit_inventory(drink), Err(CommandError::Stale));
    h.session.model.terrain.set(p, CHEST);
    let open = h.items(aim).open().unwrap();
    let id = (1 << 54) + 7;
    h.session.model.terrain.equipment.insert(
        id,
        Equipment {
            revision: 18,
            ..Equipment::empty(id, EquipmentKind::Pipe, [10, 2, 9])
        },
    );
    assert_eq!(
        h.items(aim).shortcut(Panel::None, Key::Interact),
        Some(Shortcut::Inspect { id, revision: 18 })
    );
    assert_eq!(h.submit_inventory(open), Err(CommandError::Stale));
}
